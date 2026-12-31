//! Building and reading rmod archives.

use crate::{ContentHash, Error, MANIFEST_FILE_NAME, Manifest, inherit_version};
use flate2::read::GzDecoder;
use flate2::{Compression, GzBuilder};
use std::cell::Cell;
use std::collections::BTreeMap;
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

/// A mod held in memory: its `rmod.toml`, the entry component it names, and the schema of its
/// config if it takes one.
///
/// An rmod archive is a gzip-compressed tar holding exactly these files, at the paths they have
/// in a mod directory. Archives are built deterministically (sorted entries, no
/// timestamps or owners), so packing the same mod twice with the same build of this crate
/// gives the same bytes. Another compressor may give other bytes for the same files, which
/// is why a mod is identified by its [`ContentHash`] rather than by its archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    manifest: Manifest,
    manifest_toml: String,
    entry: Vec<u8>,
    /// There if the manifest names one.
    config_schema: Option<String>,
}

impl Package {
    /// Builds the package of a mod that takes no config, from the contents of `rmod.toml` and of
    /// the entry component. For others there is [`from_files`](Self::from_files).
    pub fn new(manifest_toml: String, entry: Vec<u8>) -> Result<Self, Error> {
        let manifest: Manifest = manifest_toml.parse().map_err(Error::Manifest)?;
        if let Some(path) = schema_archive_path(&manifest) {
            return Err(Error::InvalidArchive(format!(
                "missing config schema `{path}`"
            )));
        }
        Ok(Self {
            manifest,
            manifest_toml,
            entry,
            config_schema: None,
        })
    }

    /// Builds a package from its files, by their paths inside the mod directory (components
    /// joined with `/`), checking that they are exactly a valid `rmod.toml` and those it names.
    pub fn from_files(mut files: BTreeMap<String, Vec<u8>>) -> Result<Self, Error> {
        let manifest_toml = files
            .remove(MANIFEST_FILE_NAME)
            .ok_or_else(|| Error::InvalidArchive(format!("missing `{MANIFEST_FILE_NAME}`")))
            .and_then(|data| utf8(MANIFEST_FILE_NAME, data))?;
        let manifest: Manifest = manifest_toml.parse().map_err(Error::Manifest)?;
        let entry_path = entry_archive_path(&manifest);
        let entry = files
            .remove(&entry_path)
            .ok_or_else(|| Error::InvalidArchive(format!("missing entry `{entry_path}`")))?;
        let config_schema = schema_archive_path(&manifest)
            .map(|path| {
                files
                    .remove(&path)
                    .ok_or_else(|| Error::InvalidArchive(format!("missing config schema `{path}`")))
                    .and_then(|data| utf8(&path, data))
            })
            .transpose()?;
        if let Some(path) = files.keys().next() {
            return Err(Error::InvalidArchive(format!("unexpected file `{path}`")));
        }
        Ok(Self {
            manifest,
            manifest_toml,
            entry,
            config_schema,
        })
    }

    /// Reads the mod directory `dir`: its `rmod.toml` and the files it names.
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
        let config_schema = match &manifest.config {
            None => None,
            Some(config) => {
                let path = dir.join(&config.schema);
                match std::fs::read_to_string(&path) {
                    Ok(schema) => Some(schema),
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {
                        return Err(Error::MissingConfigSchema { path });
                    }
                    Err(source) => return Err(Error::Io { path, source }),
                }
            }
        };
        Ok(Self {
            manifest,
            manifest_toml,
            entry,
            config_schema,
        })
    }

    /// Reads an rmod archive, checking that it holds exactly a valid `rmod.toml` and the
    /// files it names, as regular files, within `limits`.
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

        let mut files = BTreeMap::new();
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
            if files.contains_key(&path) {
                return Err(Error::InvalidArchive(format!("duplicate file `{path}`")));
            }
            let mut data = Vec::new();
            entry.read_to_end(&mut data).map_err(invalid)?;
            files.insert(path, data);
        }

        Self::from_files(files)
    }

    /// Builds the package's archive.
    pub fn to_archive(&self) -> Vec<u8> {
        let gzip = GzBuilder::new()
            .mtime(0)
            // "Unknown", so the archive is the same whatever system builds it.
            .operating_system(255)
            .write(Vec::new(), Compression::default());
        let mut tar = tar::Builder::new(gzip);
        for (path, data) in self.files() {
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
        for (file, data) in self.files() {
            let path = dir.join(file);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(io_error(parent))?;
            }
            std::fs::write(&path, data).map_err(io_error(&path))?;
        }
        Ok(())
    }

    /// Every file of the package, by its path inside the mod directory (components joined with
    /// `/`), sorted.
    pub fn files(&self) -> BTreeMap<String, &[u8]> {
        let mut files = BTreeMap::from([
            (MANIFEST_FILE_NAME.to_owned(), self.manifest_toml.as_bytes()),
            (entry_archive_path(&self.manifest), self.entry.as_slice()),
        ]);
        if let (Some(path), Some(schema)) =
            (schema_archive_path(&self.manifest), &self.config_schema)
        {
            files.insert(path, schema.as_bytes());
        }
        files
    }

    /// The hash of the package's [files](Self::files), which identifies the mod.
    pub fn content_hash(&self) -> ContentHash {
        let files = self.files();
        ContentHash::of_files(files.iter().map(|(path, data)| (path.as_str(), *data)))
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

    /// The JSON Schema of the mod's config, if it takes one, as its author wrote it. Reading a
    /// package does not check it: see `check_config_schema`, with the feature `config`.
    pub fn config_schema(&self) -> Option<&str> {
        self.config_schema.as_deref()
    }

    /// Checks that the schema of the mod's config, if it takes one, is
    /// [one that can be published](https://github.com/runeengine/rune/blob/main/spec/rmod.md#config-schemas),
    /// without keywords that start with one of `reserved` (see
    /// [`ConfigSchema::parse`](crate::ConfigSchema::parse)). What publishes a mod does this, so that
    /// no version with another is ever published.
    #[cfg(feature = "config")]
    pub fn check_config_schema(&self, reserved: &[&str]) -> Result<(), Error> {
        let (Some(schema), Some(config)) = (&self.config_schema, &self.manifest.config) else {
            return Ok(());
        };
        match crate::config_schema::check(schema, reserved) {
            Ok(_) => Ok(()),
            Err(reason) => Err(Error::InvalidConfigSchema {
                path: config.schema.clone(),
                reason,
            }),
        }
    }
}

fn entry_archive_path(manifest: &Manifest) -> String {
    archive_path(&manifest.module.entry)
        .expect("the manifest checks that its entry is inside the mod directory")
}

fn schema_archive_path(manifest: &Manifest) -> Option<String> {
    let config = manifest.config.as_ref()?;
    let path = archive_path(&config.schema);
    Some(path.expect("the manifest checks that its schema is inside the mod directory"))
}

fn utf8(path: &str, data: Vec<u8>) -> Result<String, Error> {
    String::from_utf8(data).map_err(|_| Error::InvalidArchive(format!("`{path}` is not UTF-8")))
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
