//! Scribe: package manager for Rune mods.
//!
//! Mods installed from registries are kept once, in a store in the Rune home directory
//! (`~/.rune/mods`, see [`RuneHome`] and [`ModStore`]), and shared by every project. A
//! project only declares the mods it needs in `rune.toml`; [`install`] downloads those
//! missing from the store and pins what it picked in `rune.lock`, and [`resolve_project`]
//! finds the directory of each one, in the store or, for `path` dependencies, in the project
//! itself, without the network. `scribe login` keeps registry tokens in [`Credentials`].
//!
//! [`new_mod`] and [`init_mod`] start a mod, and [`build_mod`] builds it.

#[cfg(feature = "cli")]
mod browser;
mod build;
#[cfg(feature = "cli")]
pub mod cli;
mod compat;
mod create;
mod credentials;
mod fetch;
mod home;
#[cfg(feature = "cli")]
pub mod output;
mod pick;
#[cfg(feature = "cli")]
mod publish;
mod resolve;
mod store;

pub use build::build_mod;
pub use compat::{Incompatible, fits, incompatible_mods};
pub use create::{CreatedMod, init_mod, new_mod};
pub use credentials::Credentials;
pub use fetch::{Installed, ModSource, install};
pub use home::{RUNE_HOME_ENV, RuneHome};
pub use resolve::{ModOrigin, ResolvedMod, Unresolved, resolve, resolve_project};
pub use store::{ModStore, StoredMod};

use semver::{Version, VersionReq};
use std::fmt;
use std::path::PathBuf;

/// Error returned by scribe.
#[derive(Debug)]
pub enum Error {
    /// The user's home directory could not be determined; set `RUNE_HOME`.
    NoHomeDir,
    /// A file or directory could not be accessed.
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    /// A project's `rune.toml` could not be read.
    ProjectManifest(rune_manifest::Error),
    /// `rune.lock` could not be read, parsed or written.
    Lockfile(rune_manifest::LockError),
    /// A mod's `rmod.toml` could not be read.
    ModManifest(rmod::ManifestError),
    /// A mod name that cannot be used, such as one with path separators.
    InvalidName(String),
    /// A mod directory does not contain the entry its `rmod.toml` names.
    MissingEntry { path: PathBuf },
    /// There is something already where a mod was to be made: the directory itself, or an
    /// `rmod.toml` in it.
    AlreadyExists { path: PathBuf },
    /// The mod in `dir` could not be built.
    Build { dir: PathBuf, reason: String },
    /// The mod in `dir` could not be built, as there is no Cargo to build it with.
    NoCargo { dir: PathBuf },
    /// A mod package could not be read or written.
    Package(rmod::Error),
    /// A registry refused a request or could not be reached.
    Registry(rmod_client::Error),
    /// The store already holds this version of the mod.
    AlreadyStored { name: String, version: Version },
    /// The store does not hold this version of the mod.
    NotStored { name: String, version: Version },
    /// Changing a scope needs a valid token to manage scopes at `server`, which keeps them.
    NoAccountToken { server: String },
    /// No token was got from the browser.
    NoTokenFromBrowser { reason: String },
    /// The registry has no scope of this name, given without its `@`.
    NoScope { scope: String, registry: String },
    /// Some of a project's mods could not be resolved.
    Unresolved(Vec<Unresolved>),
    /// Whether the mods that a project needs fit together was not found out in the time there is for it.
    TooHard,
    /// The mods of a project cannot be given configs, such as if two write the same item of one.
    Configs(Vec<rmod::PassError>),
    /// What a mod writes in the configs of the mods it depends on does not fit them.
    Passed(Vec<String>),
    /// What a mod says to Rune, in `[runtime.rune]` of its `rmod.toml`, is not something that Rune knows.
    RuntimeTable(String),
    /// The project's `compat.rune` allows Rune versions some of its mods do not work
    /// with (their `compat.rune`). `None` allows any version.
    Incompatible {
        requirement: Option<VersionReq>,
        mods: Vec<Incompatible>,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoHomeDir => write!(
                f,
                "could not determine the home directory; set {RUNE_HOME_ENV}"
            ),
            Self::Io { path, source } => write!(f, "{}: {source}", path.display()),
            Self::ProjectManifest(source) => source.fmt(f),
            Self::ModManifest(source) => source.fmt(f),
            Self::Lockfile(source) => source.fmt(f),
            Self::Package(source) => source.fmt(f),
            Self::Registry(source) => source.fmt(f),
            Self::InvalidName(name) => write!(f, "invalid mod name `{name}`"),
            Self::MissingEntry { path } => write!(f, "mod entry {} does not exist", path.display()),
            Self::AlreadyExists { path } => write!(f, "{} already exists", path.display()),
            Self::Build { dir, reason } => {
                write!(f, "could not build the mod in {}: {reason}", dir.display())
            }
            Self::NoCargo { dir } => write!(
                f,
                "could not build the mod in {}: cargo, which comes with Rust \
                 (https://rustup.rs), was not found",
                dir.display()
            ),
            Self::AlreadyStored { name, version } => {
                write!(f, "`{name}` {version} is already in the store")
            }
            Self::NotStored { name, version } => {
                write!(f, "`{name}` {version} is not in the store")
            }
            Self::NoAccountToken { server } => write!(
                f,
                "changing scopes needs a valid token to manage scopes, created at {server}/account"
            ),
            Self::NoTokenFromBrowser { reason } => {
                write!(f, "got no token from the browser: {reason}")
            }
            Self::NoScope { scope, registry } => {
                write!(f, "{registry} has no scope named `@{scope}`")
            }
            Self::Unresolved(mods) => {
                write!(f, "could not resolve mods:")?;
                for module in mods {
                    write!(f, "\n  {module}")?;
                }
                Ok(())
            }
            Self::TooHard => f.write_str(
                "it takes too long to find versions of all mods that fit together; allow fewer \
                 versions in [mods] of rune.toml",
            ),
            Self::Configs(errors) => {
                f.write_str("the mods cannot be configured:")?;
                for error in errors {
                    write!(f, "\n  {error}")?;
                }
                Ok(())
            }
            Self::Passed(errors) => {
                f.write_str("what the mod gives the mods it depends on does not fit them:")?;
                for error in errors {
                    write!(f, "\n  {error}")?;
                }
                Ok(())
            }
            Self::RuntimeTable(message) => write!(f, "rmod.toml: {message}"),
            Self::Incompatible { requirement, mods } => {
                match requirement {
                    Some(requirement) => write!(
                        f,
                        "rune.toml allows Rune {requirement}, but not every such version works \
                         with these mods:"
                    )?,
                    None => write!(
                        f,
                        "rune.toml allows any Rune version (it has no `rune` in [compat]), but \
                         these mods work only with some:"
                    )?,
                }
                for module in mods {
                    write!(f, "\n  {module}")?;
                }
                Ok(())
            }
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::ProjectManifest(source) => Some(source),
            Self::ModManifest(source) => Some(source),
            Self::Lockfile(source) => Some(source),
            Self::Package(source) => Some(source),
            Self::Registry(source) => Some(source),
            _ => None,
        }
    }
}
