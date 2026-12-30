//! Building and reading rmod archives.

use crate::{ContentHash, Error, MANIFEST_FILE_NAME, Manifest, inherit_version};
use flate2::read::GzDecoder;
use flate2::{Compression, GzBuilder};
use std::cell::Cell;
use std::io::{self, Read};
use std::path::{Component, Path};

/// File extension of rmod archives, such as `physics-1.2.0.rmod`.
pub const ARCHIVE_EXTENSION: &str = "rmod";

/// Limits applied when reading an archive, which may come from anyone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Most bytes the archive may expand to once decompressed, headers included.
    pub max_unpacked_size: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_unpacked_size: 256 * 1024 * 1024,
        }
    }
}

/// A mod held in memory: its `rmod.toml` and the entry component it names.
///
/// An rmod archive is a gzip-compressed tar holding exactly these two files, at the paths
/// they have in a mod directory. Archives are built deterministically (sorted entries, no
/// timestamps or owners), so packing the same mod twice with the same build of this crate
/// gives the same bytes. Another compressor may give other bytes for the same files, which
/// is why a mod is identified by its [`ContentHash`] rather than by its archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    manifest: Manifest,
    manifest_toml: String,
    entry: Vec<u8>,
}

impl Package {
    /// Builds a package from the contents of `rmod.toml` and of the entry component.
    pub fn new(manifest_toml: String, entry: Vec<u8>) -> Result<Self, Error> {
        let manifest = manifest_toml.parse().map_err(Error::Manifest)?;
        Ok(Self {
            manifest,
            manifest_toml,
            entry,
        })
    }

    /// Reads the mod directory `dir`: its `rmod.toml` and the entry component it names.
    /// Other files in the directory are not part of the package, so a version that `rmod.toml`
    /// takes from one of them is written into the package's.
    pub fn from_mod_dir(dir: impl AsRef<Path>) -> Result<Self, Error> {
        let dir = dir.as_ref();
        let manifest_path = dir.join(MANIFEST_FILE_NAME);
        let manifest_toml =
            std::fs::read_to_string(&manifest_path).map_err(|source| Error::Io {
                path: manifest_path,
                source,
            })?;
        let manifest_toml = inherit_version(manifest_toml, dir).map_err(Error::Manifest)?;
        let manifest: Manifest = manifest_toml.parse().map_err(Error::Manifest)?;
        let entry_path = dir.join(&manifest.module.entry);
        let entry = match std::fs::read(&entry_path) {
            Ok(entry) => entry,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return Err(Error::MissingEntry { path: entry_path });
            }
            Err(source) => {
                return Err(Error::Io {
                    path: entry_path,
                    source,
                });
            }
        };
        Ok(Self {
            manifest,
            manifest_toml,
            entry,
        })
    }

    /// Reads an rmod archive, checking that it holds exactly a valid `rmod.toml` and the
    /// entry it names, as regular files, within `limits`.
    pub fn from_archive(archive: &[u8], limits: Limits) -> Result<Self, Error> {
        let exceeded = Cell::new(false);
        let reader = LimitedReader {
            inner: GzDecoder::new(archive),
            remaining: limits.max_unpacked_size,
            exceeded: &exceeded,
        };
        let invalid = |e: io::Error| {
            if exceeded.get() {
                Error::TooLarge {
                    limit: limits.max_unpacked_size,
                }
            } else {
                Error::InvalidArchive(e.to_string())
            }
        };

        let mut files: Vec<(String, Vec<u8>)> = Vec::new();
        let mut tar = tar::Archive::new(reader);
        for entry in tar.entries().map_err(invalid)? {
            let mut entry = entry.map_err(invalid)?;
            if entry.header().entry_type() != tar::EntryType::Regular {
                return Err(Error::InvalidArchive(format!(
                    "unsupported entry type {:?}",
                    entry.header().entry_type()
                )));
            }
            let path = entry.path().map_err(invalid)?;
            let path = archive_path(&path).ok_or_else(|| {
                Error::InvalidArchive(format!(
                    "path `{}` is not a relative path inside the mod directory",
                    path.display()
                ))
            })?;
            if files.iter().any(|(p, _)| *p == path) {
                return Err(Error::InvalidArchive(format!("duplicate file `{path}`")));
            }
            let mut data = Vec::new();
            entry.read_to_end(&mut data).map_err(invalid)?;
            files.push((path, data));
        }

        let mut take = |path: &str| {
            let index = files.iter().position(|(p, _)| p == path)?;
            Some(files.swap_remove(index).1)
        };
        let manifest_toml = take(MANIFEST_FILE_NAME)
            .ok_or_else(|| Error::InvalidArchive(format!("missing `{MANIFEST_FILE_NAME}`")))?;
        let manifest_toml = String::from_utf8(manifest_toml)
            .map_err(|_| Error::InvalidArchive(format!("`{MANIFEST_FILE_NAME}` is not UTF-8")))?;
        let package_manifest: Manifest = manifest_toml.parse().map_err(Error::Manifest)?;
        let entry_path = archive_path(&package_manifest.module.entry)
            .expect("the manifest checks that its entry is inside the mod directory");
        let entry = take(&entry_path)
            .ok_or_else(|| Error::InvalidArchive(format!("missing entry `{entry_path}`")))?;
        if let Some((path, _)) = files.first() {
            return Err(Error::InvalidArchive(format!("unexpected file `{path}`")));
        }
        Ok(Self {
            manifest: package_manifest,
            manifest_toml,
            entry,
        })
    }

    /// Builds the package's archive.
    pub fn to_archive(&self) -> Vec<u8> {
        let gzip = GzBuilder::new()
            .mtime(0)
            // "Unknown", so the archive is the same whatever system builds it.
            .operating_system(255)
            .write(Vec::new(), Compression::default());
        let mut tar = tar::Builder::new(gzip);
        let mut files = [
            (MANIFEST_FILE_NAME.to_owned(), self.manifest_toml.as_bytes()),
            (self.entry_archive_path(), self.entry.as_slice()),
        ];
        files.sort();
        for (path, data) in files {
            let mut header = tar::Header::new_ustar();
            header.set_entry_type(tar::EntryType::Regular);
            header.set_size(data.len() as u64);
            header.set_mode(0o644);
            header.set_mtime(0);
            header.set_uid(0);
            header.set_gid(0);
            tar.append_data(&mut header, &path, data)
                .expect("writing to memory does not fail");
        }
        tar.into_inner()
            .and_then(|gzip| gzip.finish())
            .expect("writing to memory does not fail")
    }

    /// Writes the package as a mod directory at `dir`, which must not exist yet.
    pub fn unpack(&self, dir: impl AsRef<Path>) -> Result<(), Error> {
        let dir = dir.as_ref();
        let io_error = |path: &Path| {
            let path = path.to_path_buf();
            move |source| Error::Io { path, source }
        };
        if let Some(parent) = dir.parent() {
            std::fs::create_dir_all(parent).map_err(io_error(parent))?;
        }
        std::fs::create_dir(dir).map_err(io_error(dir))?;
        for (file, data) in [
            (Path::new(MANIFEST_FILE_NAME), self.manifest_toml.as_bytes()),
            (self.manifest.module.entry.as_path(), self.entry.as_slice()),
        ] {
            let path = dir.join(file);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(io_error(parent))?;
            }
            std::fs::write(&path, data).map_err(io_error(&path))?;
        }
        Ok(())
    }

    /// The hash of `rmod.toml` and the entry, which identifies the mod.
    pub fn content_hash(&self) -> ContentHash {
        ContentHash::of_files([
            (MANIFEST_FILE_NAME, self.manifest_toml.as_bytes()),
            (self.entry_archive_path().as_str(), self.entry.as_slice()),
        ])
    }

    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// The contents of `rmod.toml`, as written by the mod's author but for an inherited version.
    pub fn manifest_toml(&self) -> &str {
        &self.manifest_toml
    }

    /// The entry component.
    pub fn entry(&self) -> &[u8] {
        &self.entry
    }

    fn entry_archive_path(&self) -> String {
        archive_path(&self.manifest.module.entry)
            .expect("the manifest checks that its entry is inside the mod directory")
    }
}

/// `path` as stored in an archive (components joined with `/`), if it is a relative path
/// that stays inside the mod directory.
fn archive_path(path: &Path) -> Option<String> {
    let mut parts = Vec::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => parts.push(part.to_str()?),
            Component::CurDir => {}
            _ => return None,
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// Reader that fails once more than `remaining` bytes have been read, recording it in
/// `exceeded` so that the error can be told apart from a malformed archive.
struct LimitedReader<'a, R> {
    inner: R,
    remaining: u64,
    exceeded: &'a Cell<bool>,
}

impl<R: Read> Read for LimitedReader<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        // Ask for one byte more than allowed, to notice an archive that goes over.
        let max = usize::try_from(self.remaining.saturating_add(1)).unwrap_or(usize::MAX);
        let len = buf.len().min(max);
        let n = self.inner.read(&mut buf[..len])?;
        if n as u64 > self.remaining {
            self.exceeded.set(true);
            return Err(io::Error::other("archive is too large"));
        }
        self.remaining -= n as u64;
        Ok(n)
    }
}
