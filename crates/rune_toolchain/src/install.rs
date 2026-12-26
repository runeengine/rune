//! Installing a toolchain from its archive.

use crate::{Archive, Dist, IndexVersion, TARGET, TrustedKeys};
use crate::{Error, Toolchain, Toolchains};
use semver::Version;
use std::path::{Component, Path, PathBuf};

/// The most an archive may unpack to. Runtimes are tens of MB; this only stops archives that
/// would fill the disk.
const MAX_UNPACKED_SIZE: u64 = 4 * 1024 * 1024 * 1024;

/// The result of [`Toolchains::install`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installation {
    pub toolchain: Toolchain,
    /// Whether it was installed before, in which case nothing was downloaded.
    pub already_installed: bool,
}

impl Toolchains {
    /// Installs `version` from `dist`, downloading `archive` (its archive for this target, as
    /// [`Index::select`](crate::Index::select) picks them). Does nothing if it is already
    /// installed.
    pub fn install(
        &self,
        dist: &Dist,
        version: &IndexVersion,
        archive: &Archive,
    ) -> Result<Installation, Error> {
        if let Some(toolchain) = self.get(&version.version)? {
            return Ok(Installation {
                toolchain,
                already_installed: true,
            });
        }
        let data = dist.download(&version.version, archive)?;
        let toolchain = self.install_archive(&version.version, &data, &archive.file)?;

        let mut contracts = version.contracts.clone();
        contracts.sort_unstable();
        contracts.dedup();
        if toolchain.contracts != contracts {
            // The archive was checked against the signed index, so this is a packaging
            // mistake rather than an attack; still, the index said something else.
            let _ = self.remove(&version.version);
            return Err(Error::Archive {
                file: archive.file.clone(),
                message: format!(
                    "its toolchain.toml lists contracts {:?}, the index {:?}",
                    toolchain.contracts, contracts
                ),
            });
        }
        Ok(Installation {
            toolchain,
            already_installed: false,
        })
    }

    /// Installs the archive `data` from local files, checked by its own `signature` (its
    /// `.minisig`) instead of an index, as on a machine without network access. The archive
    /// must be signed by one of `keys` for this target. Does nothing if its version is already
    /// installed. `file` and `signature_name` name them in errors.
    pub fn install_signed(
        &self,
        keys: &TrustedKeys,
        data: &[u8],
        file: &str,
        signature: &[u8],
        signature_name: &str,
    ) -> Result<Installation, Error> {
        let signed = keys.verify_archive(data, signature, signature_name)?;
        if signed.target != TARGET {
            return Err(Error::Archive {
                file: file.to_owned(),
                message: format!(
                    "it holds the runtime for {}, not for {TARGET}",
                    signed.target
                ),
            });
        }
        if let Some(toolchain) = self.get(&signed.version)? {
            return Ok(Installation {
                toolchain,
                already_installed: true,
            });
        }
        // Its toolchain.toml must describe the version it was signed as.
        let toolchain = self.install_archive(&signed.version, data, file)?;
        Ok(Installation {
            toolchain,
            already_installed: false,
        })
    }

    /// Unpacks `data`, a `.tar.gz` archive of the toolchain for `version` whose integrity has
    /// been checked, into `<root>/<version>/`.
    ///
    /// It is unpacked under a temporary name and renamed into place once its `toolchain.toml`
    /// has been read, so an interrupted install never looks like a toolchain. `file` names
    /// the archive in errors.
    pub fn install_archive(
        &self,
        version: &Version,
        data: &[u8],
        file: &str,
    ) -> Result<Toolchain, Error> {
        let root = self.root();
        std::fs::create_dir_all(root).map_err(|source| Error::Io {
            path: root.to_path_buf(),
            source,
        })?;
        // Starts with `.`, so it is never taken for a toolchain.
        let temp = TempDir(root.join(format!(".install-{version}-{}", std::process::id())));
        if temp.0.exists() {
            std::fs::remove_dir_all(&temp.0).map_err(|source| Error::Io {
                path: temp.0.clone(),
                source,
            })?;
        }
        std::fs::create_dir(&temp.0).map_err(|source| Error::Io {
            path: temp.0.clone(),
            source,
        })?;

        unpack(data, &temp.0).map_err(|message| Error::Archive {
            file: file.to_owned(),
            message,
        })?;
        let unpacked = Toolchain::from_dir(&temp.0, Some(version))?;
        if !unpacked.executable.is_file() {
            return Err(Error::Archive {
                file: file.to_owned(),
                message: format!(
                    "the executable `{}` named by toolchain.toml is missing",
                    unpacked.executable.display()
                ),
            });
        }
        make_executable(&unpacked.executable)?;

        let dir = self.dir(version);
        if let Err(source) = std::fs::rename(&temp.0, &dir) {
            // Installed meanwhile by another process: keep that one.
            if let Some(toolchain) = self.get(version)? {
                return Ok(toolchain);
            }
            return Err(Error::Io { path: dir, source });
        }
        std::mem::forget(temp);
        Toolchain::from_dir(&dir, Some(version))
    }
}

/// A directory removed when dropped, unless forgotten.
struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Unpacks the `.tar.gz` `data` into `dir`, accepting only regular files and directories at
/// relative paths, within [`MAX_UNPACKED_SIZE`].
fn unpack(data: &[u8], dir: &Path) -> Result<(), String> {
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(data));
    let mut total: u64 = 0;
    for entry in archive.entries().map_err(|e| e.to_string())? {
        let mut entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path().map_err(|e| e.to_string())?.into_owned();
        let inside = path.components().count() > 0
            && path
                .components()
                .all(|c| matches!(c, Component::Normal(_) | Component::CurDir));
        if !inside {
            return Err(format!(
                "`{}` is not a relative path inside it",
                path.display()
            ));
        }
        match entry.header().entry_type() {
            tar::EntryType::Regular | tar::EntryType::Directory => {}
            other => {
                return Err(format!(
                    "`{}` is a {other:?} entry; only files and directories are allowed",
                    path.display()
                ));
            }
        }
        total = total.saturating_add(entry.size());
        if total > MAX_UNPACKED_SIZE {
            return Err(format!("it unpacks to more than {MAX_UNPACKED_SIZE} bytes"));
        }
        let unpacked = entry.unpack_in(dir).map_err(|e| e.to_string())?;
        if !unpacked {
            return Err(format!("`{}` is outside the archive", path.display()));
        }
    }
    Ok(())
}

/// Makes sure the runtime can be started, whatever mode its archive recorded.
#[cfg(unix)]
fn make_executable(path: &Path) -> Result<(), Error> {
    use std::os::unix::fs::PermissionsExt;
    let io = |source| Error::Io {
        path: path.to_path_buf(),
        source,
    };
    let mut permissions = std::fs::metadata(path).map_err(io)?.permissions();
    permissions.set_mode(permissions.mode() | 0o755);
    std::fs::set_permissions(path, permissions).map_err(io)
}

#[cfg(not(unix))]
fn make_executable(_path: &Path) -> Result<(), Error> {
    Ok(())
}
