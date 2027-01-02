//! The Rune home directory, where data shared by all projects is kept.

use crate::{Error, ModStore};
use std::path::{Path, PathBuf};

/// Environment variable that overrides the location of the Rune home directory.
pub const RUNE_HOME_ENV: &str = "RUNE_HOME";

/// Name of the Rune home directory inside the user's home directory.
const DEFAULT_DIR_NAME: &str = ".rune";

/// The Rune home directory: `$RUNE_HOME`, or `~/.rune` by default.
///
/// ```text
/// ~/.rune/
/// ├── mods/<name>/<version>/<id>/   mods installed from registries, shared by all projects
/// ├── toolchains/                  runtimes of each Rune version (see `rune_toolchain`)
/// ├── cache/runs/<project>/         what `rune run` last gave the runtime for each project
/// ├── cache/rpaks/<hash>/           rpaks `rune run` ran, unpacked
/// ├── html/                        saves of web exports, and which an rpak has
/// └── credentials.toml             API tokens of registries, written by `scribe login`
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuneHome {
    root: PathBuf,
}

impl RuneHome {
    /// Uses `root` as the Rune home directory.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// Locates the Rune home directory from `$RUNE_HOME`, falling back to `~/.rune`.
    ///
    /// A relative `$RUNE_HOME` is resolved against the current directory.
    pub fn from_env() -> Result<Self, Error> {
        if let Some(root) = std::env::var_os(RUNE_HOME_ENV).filter(|root| !root.is_empty()) {
            let root = PathBuf::from(root);
            let root =
                std::path::absolute(&root).map_err(|source| Error::Io { path: root, source })?;
            return Ok(Self::new(root));
        }
        let home = std::env::home_dir().ok_or(Error::NoHomeDir)?;
        Ok(Self::new(home.join(DEFAULT_DIR_NAME)))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Directory of the mod store.
    pub fn mods_dir(&self) -> PathBuf {
        self.root.join("mods")
    }

    /// Directory of the runtimes installed or linked for each Rune version.
    pub fn toolchains_dir(&self) -> PathBuf {
        self.root.join("toolchains")
    }

    /// Directory where `rune run` keeps, per project, what it last gave the runtime, such as
    /// the resolved mod list. Rewritten on every run; safe to delete.
    pub fn runs_dir(&self) -> PathBuf {
        self.root.join("cache").join("runs")
    }

    /// Directory where `rune run` unpacks rpaks, each by the hash of its archive. Safe to delete
    /// while none is running.
    pub fn rpaks_dir(&self) -> PathBuf {
        self.root.join("cache").join("rpaks")
    }

    /// Directory where `rune run` remembers which saves it gave to rpaks that are web exports of other
    /// engines. It has the saves themselves too, each game's in a directory, unless the game is run in
    /// the user's browser.
    pub fn html_dir(&self) -> PathBuf {
        self.root.join("html")
    }

    /// The API tokens saved by `scribe login`.
    pub fn credentials(&self) -> Result<crate::Credentials, Error> {
        crate::Credentials::load(self.root.join("credentials.toml"))
    }

    /// The store of mods shared by all projects.
    pub fn mod_store(&self) -> ModStore {
        ModStore::new(self.mods_dir())
    }
}
