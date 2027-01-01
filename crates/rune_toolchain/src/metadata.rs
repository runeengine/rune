//! `toolchain.toml`, which describes a runtime.

use crate::Error;
use semver::Version;
use serde::{Deserialize, Serialize};
use std::ops::RangeInclusive;
use std::path::{Component, Path, PathBuf};

/// File name of the metadata inside a toolchain directory.
pub const METADATA_FILE_NAME: &str = "toolchain.toml";

/// Versions of the front to runtime contract (see [`Launch`](crate::Launch)) that this build
/// speaks, as the front starting a runtime or as the runtime being started.
pub const SUPPORTED_CONTRACTS: RangeInclusive<u32> = 1..=1;

/// The argument that makes a runtime print its own `toolchain.toml` and exit.
///
/// Like `--version`, it is outside the contract and never changes, so that any front can ask
/// any runtime what it is: when linking a local build, or when packaging a toolchain.
pub const METADATA_ARG: &str = "--toolchain-metadata";

/// What runtimes built with this crate have for mods that require it, by the names of `requires` in `[runtime.rune]`
/// of `rmod.toml`: a runtime is always built with the default features of the engine.
pub const RUNTIME_FEATURES: [&str; 7] = [
    "render", "render2d", "render3d", "window", "input", "audio", "ui",
];

/// Contents of `toolchain.toml`.
///
/// Unknown fields are allowed: a runtime may be newer than the front that reads it.
#[derive(Serialize, Deserialize)]
struct Metadata {
    version: Version,
    contracts: Vec<u32>,
    executable: PathBuf,
    #[serde(default)]
    features: Vec<String>,
}

/// The `toolchain.toml` of a runtime of `version`, built with this crate, whose executable is
/// `executable` (relative to the toolchain directory). What a runtime prints for
/// [`METADATA_ARG`].
pub fn runtime_metadata(version: &Version, executable: impl Into<PathBuf>) -> String {
    let metadata = Metadata {
        version: version.clone(),
        contracts: SUPPORTED_CONTRACTS.collect(),
        executable: executable.into(),
        features: RUNTIME_FEATURES.map(str::to_owned).to_vec(),
    };
    toml::to_string(&metadata).expect("toolchain metadata serializes to TOML")
}

/// A runtime the front can start: installed, or linked from a local build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Toolchain {
    pub version: Version,
    /// Versions of the front to runtime contract the runtime speaks, sorted, each once.
    pub contracts: Vec<u32>,
    /// The toolchain directory.
    pub dir: PathBuf,
    /// The runtime's executable, inside [`Self::dir`].
    pub executable: PathBuf,
    /// What it has for mods that require it, unless it runs with `--minimal`, where it has nothing of it. A newer
    /// runtime can have some that this front does not know. None if it does not say.
    pub features: Vec<String>,
    /// The name of the link, for a linked toolchain (see [`Toolchains::link`]).
    ///
    /// [`Toolchains::link`]: crate::Toolchains::link
    pub link: Option<String>,
}

impl Toolchain {
    /// Reads the installed toolchain in `dir`, whose `toolchain.toml` must describe `expected`
    /// if given.
    pub fn from_dir(dir: impl AsRef<Path>, expected: Option<&Version>) -> Result<Self, Error> {
        let dir = dir.as_ref();
        let path = dir.join(METADATA_FILE_NAME);
        let contents = std::fs::read_to_string(&path).map_err(|source| Error::Io {
            path: path.clone(),
            source,
        })?;
        let toolchain = Self::from_metadata(&contents, dir, &path)?;
        if let Some(expected) = expected
            && toolchain.version != *expected
        {
            return Err(Error::Invalid {
                path,
                message: format!(
                    "describes version {}, but is installed as {expected}",
                    toolchain.version
                ),
            });
        }
        Ok(toolchain)
    }

    /// The toolchain in `dir` described by `contents`, which came from `origin` (the file
    /// it was read from, or the runtime that printed it), named in errors.
    pub(crate) fn from_metadata(contents: &str, dir: &Path, origin: &Path) -> Result<Self, Error> {
        let metadata: Metadata = toml::from_str(contents).map_err(|source| Error::Parse {
            path: origin.to_path_buf(),
            source,
        })?;
        let invalid = |message: String| Error::Invalid {
            path: origin.to_path_buf(),
            message,
        };

        let executable = &metadata.executable;
        let inside = executable.components().count() > 0
            && executable
                .components()
                .all(|c| matches!(c, Component::Normal(_)));
        if !inside {
            return Err(invalid(format!(
                "executable `{}` must be a relative path inside the toolchain directory",
                executable.display()
            )));
        }
        let mut contracts = metadata.contracts;
        contracts.sort_unstable();
        contracts.dedup();
        if contracts.is_empty() {
            return Err(invalid("`contracts` must list at least one version".into()));
        }

        Ok(Self {
            version: metadata.version,
            contracts,
            executable: dir.join(executable),
            dir: dir.to_path_buf(),
            features: metadata.features,
            link: None,
        })
    }

    /// The newest contract version both this front and the runtime speak, if any. A runtime
    /// without one cannot be started by this front.
    pub fn contract(&self) -> Option<u32> {
        self.contracts
            .iter()
            .rev()
            .copied()
            .find(|contract| SUPPORTED_CONTRACTS.contains(contract))
    }
}
