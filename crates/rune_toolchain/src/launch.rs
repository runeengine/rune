//! The front to runtime contract: how the front starts a runtime and what it gives it.
//!
//! Fronts and runtimes come from different releases, so every runtime states the contract
//! versions it speaks in its `toolchain.toml`, and the front starts it with the newest one
//! both speak, given first on the command line.
//!
//! # Version 1
//!
//! ```text
//! rune-rt --contract 1 [--minimal] [--debug] [--mods <file>] -- <project dir> [<project arg>...]
//! ```
//!
//! - `<project dir>` is absolute: the project's assets are loaded from it.
//! - `--mods <file>` (absolute) lists the mods the front resolved for the project (see
//!   [`ModList`](crate::ModList)); without it, the project has none. The runtime resolves
//!   nothing itself: it never reads `rune.toml`'s mods, `rune.lock`, registries or the mod
//!   store.
//! - `--minimal` runs without a window or rendering, and with nothing else that mods can
//!   require; `--debug` turns on debug mode.
//! - Arguments after the project directory are the project's own (`rune run -- ...`), passed
//!   on as they are: the runtime does not read them as options.
//! - The runtime exits with 0 when the project ends normally, [`EXIT_FAILURE`] when the
//!   project cannot be run or fails (with a message on stderr), and [`EXIT_USAGE`] when it
//!   does not understand how it was started, such as a contract version it does not speak.

use crate::{SUPPORTED_CONTRACTS, Toolchain};
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::path::PathBuf;
use std::process::Command;

/// The argument naming the contract version, always first.
pub const CONTRACT_ARG: &str = "--contract";

/// The argument naming the file that lists the project's mods.
pub const MODS_ARG: &str = "--mods";

/// Exit code of a runtime whose project could not be run or failed.
pub const EXIT_FAILURE: u8 = 1;

/// Exit code of a runtime started in a way it does not understand.
pub const EXIT_USAGE: u8 = 2;

/// What the front asks a runtime to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    /// Absolute path of the project directory.
    pub project_dir: PathBuf,
    /// Run without a window or rendering.
    pub minimal: bool,
    /// Turn on debug mode.
    pub debug: bool,
    /// Arguments for the project itself, given after `rune run --`.
    pub args: Vec<OsString>,
    /// Absolute path of the file listing the project's mods (see [`ModList`](crate::ModList)),
    /// if it has any.
    pub mods: Option<PathBuf>,
}

impl Launch {
    /// The arguments that start a runtime with `contract`.
    pub fn args(&self, contract: u32) -> Vec<OsString> {
        let mut args: Vec<OsString> = vec![CONTRACT_ARG.into(), contract.to_string().into()];
        if self.minimal {
            args.push("--minimal".into());
        }
        if self.debug {
            args.push("--debug".into());
        }
        if let Some(mods) = &self.mods {
            args.push(MODS_ARG.into());
            args.push(mods.clone().into_os_string());
        }
        args.push("--".into());
        args.push(self.project_dir.clone().into_os_string());
        args.extend(self.args.iter().cloned());
        args
    }

    /// Reads the arguments a runtime was started with (without the program name), and the
    /// contract version they use.
    pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<(u32, Self), LaunchError> {
        let mut args = args.into_iter();

        if args.next().as_deref() != Some(OsStr::new(CONTRACT_ARG)) {
            return Err(LaunchError::NoContract);
        }
        let contract = args
            .next()
            .and_then(|value| value.to_str()?.parse::<u32>().ok())
            .ok_or(LaunchError::NoContract)?;
        if !SUPPORTED_CONTRACTS.contains(&contract) {
            return Err(LaunchError::UnsupportedContract(contract));
        }

        // Version 1.
        let mut minimal = false;
        let mut debug = false;
        let mut mods = None;
        let project_dir = loop {
            let arg = args.next().ok_or(LaunchError::NoProject)?;
            match arg.to_str() {
                Some("--minimal") => minimal = true,
                Some("--debug") => debug = true,
                Some(MODS_ARG) => {
                    let file = PathBuf::from(args.next().ok_or(LaunchError::NoModList)?);
                    if !file.is_absolute() {
                        return Err(LaunchError::RelativeModList(file));
                    }
                    mods = Some(file);
                }
                Some("--") => break PathBuf::from(args.next().ok_or(LaunchError::NoProject)?),
                _ => return Err(LaunchError::UnexpectedArgument(arg)),
            }
        };
        if !project_dir.is_absolute() {
            return Err(LaunchError::RelativeProject(project_dir));
        }

        Ok((
            contract,
            Self {
                project_dir,
                minimal,
                debug,
                args: args.collect(),
                mods,
            },
        ))
    }
}

impl Toolchain {
    /// The command that starts this toolchain's runtime for `launch`, with the newest
    /// contract both sides speak. `None` if there is none.
    pub fn command(&self, launch: &Launch) -> Option<Command> {
        let contract = self.contract()?;
        let mut command = Command::new(&self.executable);
        command.args(launch.args(contract));
        Some(command)
    }
}

/// Why a runtime does not understand how it was started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchError {
    /// The arguments do not start with `--contract <version>`.
    NoContract,
    /// The contract version is not one this runtime speaks.
    UnsupportedContract(u32),
    /// No project directory was given after `--`.
    NoProject,
    /// The project directory is relative.
    RelativeProject(PathBuf),
    /// `--mods` is not followed by a file.
    NoModList,
    /// The file listing the mods is given by a relative path.
    RelativeModList(PathBuf),
    /// An argument the contract does not have.
    UnexpectedArgument(OsString),
}

impl fmt::Display for LaunchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoContract => write!(f, "expected `{CONTRACT_ARG} <version>` first"),
            Self::UnsupportedContract(contract) => write!(
                f,
                "contract version {contract} is not supported (this runtime speaks {}..={})",
                SUPPORTED_CONTRACTS.start(),
                SUPPORTED_CONTRACTS.end()
            ),
            Self::NoProject => f.write_str("expected `-- <project dir>`"),
            Self::RelativeProject(path) => {
                write!(f, "project directory {} is not absolute", path.display())
            }
            Self::NoModList => write!(f, "expected a file after `{MODS_ARG}`"),
            Self::RelativeModList(path) => {
                write!(f, "mod list {} is not absolute", path.display())
            }
            Self::UnexpectedArgument(arg) => {
                write!(f, "unexpected argument `{}`", arg.to_string_lossy())
            }
        }
    }
}

impl std::error::Error for LaunchError {}
