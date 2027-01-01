//! Building and reading rmod archives.

use crate::{ContentHash, Error, MANIFEST_FILE_NAME, Manifest, check_path, inherit_version};
use flate2::read::GzDecoder;
use flate2::{Compression, GzBuilder};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::io::{self, Read};
use std::path::Path;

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

/// A mod held in memory: its `rmod.toml`, the entry component it names, and the schemas it names, of its
/// config and components.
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
    /// Exactly those the manifest names, by their paths.
    schemas: BTreeMap<String, String>,
}

impl Package {
    /// Builds the package of a mod that names no schemas, from the contents of `rmod.toml` and of
    /// the entry component. For others there is [`from_files`](Self::from_files).
    pub fn new(manifest_toml: String, entry: Vec<u8>) -> Result<Self, Error> {
        let manifest: Manifest = manifest_toml.parse().map_err(Error::Manifest)?;
        if let Some((of, path)) = manifest.schemas().next() {
            let path = path.display();
            return Err(Error::InvalidArchive(format!("missing {of} `{path}`")));
        }
        Ok(Self {
            manifest,
            manifest_toml,
            entry,
            schemas: BTreeMap::new(),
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
        let mut schemas = BTreeMap::new();
        for (of, path) in manifest.schemas() {
            let path = archived_path(path);
            let schema = files
                .remove(&path)
                .ok_or_else(|| Error::InvalidArchive(format!("missing {of} `{path}`")))
                .and_then(|data| utf8(&path, data))?;
            schemas.insert(path, schema);
        }
        if let Some(path) = files.keys().next() {
            return Err(Error::InvalidArchive(format!("unexpected file `{path}`")));
        }
        Ok(Self {
            manifest,
            manifest_toml,
            entry,
            schemas,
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
        let mut schemas = BTreeMap::new();
        for (of, schema) in manifest.schemas() {
            let path = dir.join(schema);
            let text = std::fs::read_to_string(&path).map_err(|source| match source.kind() {
                io::ErrorKind::NotFound => Error::MissingSchema { of, path },
                _ => Error::Io { path, source },
            })?;
            schemas.insert(archived_path(schema), text);
        }
        Ok(Self {
            manifest,
            manifest_toml,
            entry,
            schemas,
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
            let path = archive_path(&entry.path_bytes())?;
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
        let schemas = self.schemas.iter();
        files.extend(schemas.map(|(path, schema)| (path.clone(), schema.as_bytes())));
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
    /// package does not check it: see `check_schemas`, with the feature `config`.
    pub fn config_schema(&self) -> Option<&str> {
        let config = self.manifest.config.as_ref()?;
        Some(self.schema(&config.schema))
    }

    /// The JSON Schemas of the mod's components, by their names, as `config_schema` gives that of its config.
    pub fn component_schemas(&self) -> BTreeMap<&str, &str> {
        let components = self.manifest.components.iter();
        components
            .map(|(name, component)| (name.as_str(), self.schema(&component.schema)))
            .collect()
    }

    fn schema(&self, path: &Path) -> &str {
        &self.schemas[&archived_path(path)]
    }

    /// Checks that the schemas of the mod are
    /// [ones that can be published](https://github.com/runeengine/rune/blob/main/docs/spec/rmod.md#config-schemas),
    /// by the `keywords` of a runtime, and that of its config has the items that the mod passes on. What publishes a
    /// mod does this, so that no version with others is ever published.
    #[cfg(feature = "config")]
    pub fn check_schemas(&self, keywords: crate::Keywords<'_>) -> Result<(), Error> {
        use crate::{SchemaOf, config_schema};

        let invalid = |of, path: &Path, reason| Error::InvalidSchema {
            of,
            path: path.to_path_buf(),
            reason,
        };
        let mut left = config_schema::ComponentLimits::default();
        for (of, path) in self.manifest.schemas() {
            let schema = self.schema(path);
            let checked = match &of {
                SchemaOf::Config => config_schema::check(schema, keywords)
                    .and_then(|schema| crate::fit::check_bound(&self.manifest, &schema)),
                SchemaOf::Component(_) => {
                    config_schema::check_component(schema, keywords, &mut left).map(|_| ())
                }
            };
            checked.map_err(|reason| invalid(of, path, reason))?;
        }
        Ok(())
    }
}

fn entry_archive_path(manifest: &Manifest) -> String {
    archived_path(&manifest.module.entry)
}

/// `path`, which a manifest names, as it is in an archive: the same, by what manifests check.
fn archived_path(path: &Path) -> String {
    path.to_str().expect("TOML is UTF-8").to_owned()
}

fn utf8(path: &str, data: Vec<u8>) -> Result<String, Error> {
    String::from_utf8(data).map_err(|_| Error::InvalidArchive(format!("`{path}` is not UTF-8")))
}

/// The path `bytes` of an entry of an archive, if it can be that of a file in a mod. Tools that make
/// archives of a directory may start it with `./`.
fn archive_path(bytes: &[u8]) -> Result<String, Error> {
    let shown = || String::from_utf8_lossy(bytes).into_owned();
    let invalid = |reason| Error::InvalidArchive(format!("path {:?} {reason}", shown()));
    let path = std::str::from_utf8(bytes).map_err(|_| invalid("is not UTF-8"))?;
    let parts: Vec<_> = path.split('/').filter(|part| *part != ".").collect();
    let path = parts.join("/");
    check_path(&path).map_err(invalid)?;
    Ok(path)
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
