//! The directory of installed toolchains.

use crate::{Error, METADATA_FILE_NAME, Toolchain};
use semver::Version;
use std::path::{Path, PathBuf};

/// Installed toolchains, kept in `<root>/<version>/`.
///
/// A directory whose name is not a version (such as one being installed under a temporary
/// name) or that has no `toolchain.toml` yet is not a toolchain and is ignored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Toolchains {
    root: PathBuf,
}

impl Toolchains {
    /// Toolchains kept in `root`, such as `~/.rune/toolchains`.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Directory of the toolchain for `version`, whether or not it is installed.
    pub fn dir(&self, version: &Version) -> PathBuf {
        self.root.join(version.to_string())
    }

    /// The installed toolchain for `version`, if any.
    pub fn get(&self, version: &Version) -> Result<Option<Toolchain>, Error> {
        let dir = self.dir(version);
        if !dir.join(METADATA_FILE_NAME).is_file() {
            return Ok(None);
        }
        Toolchain::from_dir(dir, Some(version)).map(Some)
    }

    /// Every installed toolchain, oldest first. A missing root has none.
    pub fn list(&self) -> Result<Vec<Toolchain>, Error> {
        let entries = match std::fs::read_dir(&self.root) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(source) => {
                return Err(Error::Io {
                    path: self.root.clone(),
                    source,
                });
            }
        };
        let mut toolchains = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|source| Error::Io {
                path: self.root.clone(),
                source,
            })?;
            // Only directories named exactly as a version, so that `0.3` or `v0.3.2` is
            // never mistaken for `0.3.2`.
            let Some(version) = entry
                .file_name()
                .to_str()
                .and_then(|name| Version::parse(name).ok().filter(|v| v.to_string() == name))
            else {
                continue;
            };
            if let Some(toolchain) = self.get(&version)? {
                toolchains.push(toolchain);
            }
        }
        toolchains.sort_by(|a, b| a.version.cmp(&b.version));
        Ok(toolchains)
    }

    /// Removes the toolchain for `version`. Returns whether it was installed.
    pub fn remove(&self, version: &Version) -> Result<bool, Error> {
        let dir = self.dir(version);
        match std::fs::remove_dir_all(&dir) {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(source) => Err(Error::Io { path: dir, source }),
        }
    }
}

/// Writes `data` to a temporary file next to `path`, in a directory that is there, then renames it
/// into place, so that nobody sees half of it.
pub fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let mut temp = path.as_os_str().to_owned();
    temp.push(format!(".{}.tmp", std::process::id()));
    let temp = PathBuf::from(temp);
    std::fs::write(&temp, data)?;
    std::fs::rename(&temp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&temp);
    })
}
