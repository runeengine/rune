//! The mod store: mods installed once and shared by all projects.

use crate::Error;
use rmod::ContentHash;
use rune_manifest::{LockedMod, Source};
use semver::{Version, VersionReq};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// File in each stored mod's directory recording where it came from.
const INFO_FILE_NAME: &str = ".rune-store.toml";

/// Length of the content hash prefix naming a stored mod's directory.
const ID_LEN: usize = 16;

/// Mods kept in `<root>/<name>/<version>/<id>/`, each a mod directory holding `rmod.toml`,
/// its entry component and a record of its source and content hash.
///
/// `<id>` is the start of the mod's [`ContentHash`], so that different mods with the same
/// name and version (from two registries, or a registry and a local build) are kept apart,
/// and a lockfile picks exactly the one it names. The same files are the same mod wherever
/// they came from, and are stored once.
///
/// Stored mods are never modified in place: a mod is added whole and only replaced on
/// request. Edit a mod through a `path` dependency instead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModStore {
    root: PathBuf,
}

/// A mod in the store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredMod {
    pub name: String,
    pub version: Version,
    /// Content hash of `rmod.toml` and the entry.
    pub content_hash: ContentHash,
    pub source: Source,
    /// The mod directory.
    pub dir: PathBuf,
}

impl StoredMod {
    /// Rune versions the mod works with (`compat.rune` in its `rmod.toml`), if declared.
    /// `None` too when its `rmod.toml` cannot be read; resolving it reports that.
    pub fn rune_compat(&self) -> Option<VersionReq> {
        rmod::Manifest::from_mod_dir(&self.dir)
            .ok()
            .and_then(|manifest| manifest.compat.rune)
    }

    /// The lockfile entry for this mod.
    pub fn locked(&self) -> LockedMod {
        LockedMod {
            name: self.name.clone(),
            version: self.version.clone(),
            source: self.source.clone(),
            content_hash: self.content_hash,
        }
    }
}

/// Contents of [`INFO_FILE_NAME`].
#[derive(Serialize, Deserialize)]
struct StoredInfo {
    /// Missing in records written before content hashes, whose mods are skipped.
    content_hash: Option<ContentHash>,
    source: Source,
}

fn check_name(name: &str) -> Result<(), Error> {
    if rmod::is_valid_name(name) {
        Ok(())
    } else {
        Err(Error::InvalidName(name.to_owned()))
    }
}

fn io_error(path: &Path) -> impl FnOnce(std::io::Error) -> Error + '_ {
    move |source| Error::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// Entries of `dir` that are directories, by name. A missing `dir` has none.
fn subdirs(dir: &Path) -> Result<Vec<(String, PathBuf)>, Error> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(io_error(dir)(e)),
    };
    let mut dirs = Vec::new();
    for entry in entries {
        let entry = entry.map_err(io_error(dir))?;
        let path = entry.path();
        if let (true, Ok(name)) = (path.is_dir(), entry.file_name().into_string()) {
            dirs.push((name, path));
        }
    }
    dirs.sort();
    Ok(dirs)
}

impl ModStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Directory of `name` at `version` with `content_hash`, whether or not it is stored.
    pub fn mod_dir(&self, name: &str, version: &Version, content_hash: &ContentHash) -> PathBuf {
        let id = &content_hash.to_string()[..ID_LEN];
        self.root.join(name).join(version.to_string()).join(id)
    }

    /// Every stored copy of `name`, sorted by version, then by content hash.
    pub fn entries(&self, name: &str) -> Result<Vec<StoredMod>, Error> {
        check_name(name)?;
        let mut mods = Vec::new();
        for (version_dir, version_path) in subdirs(&self.root.join(name))? {
            let Ok(version) = Version::parse(&version_dir) else {
                continue;
            };
            for (_, dir) in subdirs(&version_path)? {
                // Directories without a record (such as from an older layout) are skipped,
                // as are those recorded by archive checksum, before content hashes.
                let info_path = dir.join(INFO_FILE_NAME);
                let Ok(info) = std::fs::read_to_string(&info_path) else {
                    continue;
                };
                let info: StoredInfo = toml::from_str(&info).map_err(|e| Error::Io {
                    path: info_path,
                    source: std::io::Error::new(std::io::ErrorKind::InvalidData, e),
                })?;
                let Some(content_hash) = info.content_hash else {
                    continue;
                };
                mods.push(StoredMod {
                    name: name.to_owned(),
                    version: version.clone(),
                    content_hash,
                    source: info.source,
                    dir,
                });
            }
        }
        mods.sort_by(|a, b| {
            a.version
                .cmp(&b.version)
                .then_with(|| a.content_hash.cmp(&b.content_hash))
        });
        Ok(mods)
    }

    /// Stored versions of `name`, oldest first, each once.
    pub fn versions(&self, name: &str) -> Result<Vec<Version>, Error> {
        let mut versions: Vec<Version> =
            self.entries(name)?.into_iter().map(|m| m.version).collect();
        versions.dedup();
        Ok(versions)
    }

    /// The newest stored version of `name` that matches `requirement`. If several sources
    /// provide that version, one from `prefer` is picked first.
    pub fn find(
        &self,
        name: &str,
        requirement: &VersionReq,
        prefer: Option<&Source>,
    ) -> Result<Option<StoredMod>, Error> {
        self.find_where(name, requirement, prefer, |_| true)
    }

    /// The newest stored version of `name` that matches `requirement` and works with every
    /// Rune version `rune` (a project's requirement) allows, per its `compat.rune` (see
    /// [`fits`](crate::fits)). If several sources provide that version, one from `prefer` is
    /// picked first.
    pub fn find_for_rune(
        &self,
        name: &str,
        requirement: &VersionReq,
        rune: Option<&VersionReq>,
        prefer: Option<&Source>,
    ) -> Result<Option<StoredMod>, Error> {
        self.find_where(name, requirement, prefer, |m| {
            crate::compat::compat_fits(rune, m.rune_compat().as_ref())
        })
    }

    fn find_where(
        &self,
        name: &str,
        requirement: &VersionReq,
        prefer: Option<&Source>,
        usable: impl Fn(&StoredMod) -> bool,
    ) -> Result<Option<StoredMod>, Error> {
        let matching: Vec<StoredMod> = self
            .entries(name)?
            .into_iter()
            .filter(|m| requirement.matches(&m.version) && usable(m))
            .collect();
        let Some(newest) = matching.last().map(|m| m.version.clone()) else {
            return Ok(None);
        };
        let candidates: Vec<StoredMod> = matching
            .into_iter()
            .filter(|m| m.version == newest)
            .collect();
        let preferred = candidates
            .iter()
            .position(|m| Some(&m.source) == prefer)
            .unwrap_or(0);
        Ok(candidates.into_iter().nth(preferred))
    }

    /// The stored copy of exactly `locked` (same version and content hash), if any,
    /// whatever source it was stored from.
    pub fn find_locked(&self, locked: &LockedMod) -> Result<Option<StoredMod>, Error> {
        self.find_exact(&locked.name, &locked.version, &locked.content_hash)
    }

    /// The stored copy of `name` at `version` with `content_hash`, if any, whatever source
    /// it was stored from.
    pub fn find_exact(
        &self,
        name: &str,
        version: &Version,
        content_hash: &ContentHash,
    ) -> Result<Option<StoredMod>, Error> {
        Ok(self
            .entries(name)?
            .into_iter()
            .find(|m| m.version == *version && m.content_hash == *content_hash))
    }

    /// Every stored mod, sorted by name, version and content hash.
    pub fn list(&self) -> Result<Vec<StoredMod>, Error> {
        let mut mods = Vec::new();
        for (dir, path) in subdirs(&self.root)? {
            // Mods in a scope are in a directory for the scope.
            let names = if dir.starts_with('@') {
                let mods = subdirs(&path)?.into_iter();
                mods.map(|(name, _)| format!("{dir}/{name}")).collect()
            } else {
                vec![dir]
            };
            for name in names.iter().filter(|name| rmod::is_valid_name(name)) {
                mods.extend(self.entries(name)?);
            }
        }
        Ok(mods)
    }

    /// Copies the mod directory `src` into the store as a [`Source::Local`] mod.
    ///
    /// Only `rmod.toml` and the entry component are copied. An already stored copy is an
    /// error unless `overwrite` is set.
    pub fn add(&self, src: impl AsRef<Path>, overwrite: bool) -> Result<StoredMod, Error> {
        let package = read_mod_dir(src)?;
        self.add_package(&package, Source::Local, overwrite)
    }

    /// Writes `package`, which came from `source`, into the store.
    ///
    /// An already stored copy (same name, version and content hash) is an error unless
    /// `overwrite` is set.
    pub fn add_package(
        &self,
        package: &rmod::Package,
        source: Source,
        overwrite: bool,
    ) -> Result<StoredMod, Error> {
        let content_hash = package.content_hash();
        let name = package.manifest().module.name.clone();
        let version = package.manifest().module.version.clone();
        if package.manifest().module.entry == Path::new(INFO_FILE_NAME) {
            return Err(Error::Package(rmod::Error::InvalidArchive(format!(
                "the entry must not be named `{INFO_FILE_NAME}`"
            ))));
        }
        let dest = self.mod_dir(&name, &version, &content_hash);
        if dest.exists() && !overwrite {
            return Err(Error::AlreadyStored { name, version });
        }

        // Write into a staging directory first so that the store never holds a partial mod.
        let staging = self.root.join(format!(
            ".staging-{}-{version}-{}",
            name.replace('/', "-"),
            std::process::id()
        ));
        let info = toml::to_string(&StoredInfo {
            content_hash: Some(content_hash),
            source: source.clone(),
        })
        .expect("the store record serializes");
        let write = || -> Result<(), Error> {
            let _ = std::fs::remove_dir_all(&staging);
            package.unpack(&staging).map_err(Error::Package)?;
            let info_path = staging.join(INFO_FILE_NAME);
            std::fs::write(&info_path, &info).map_err(io_error(&info_path))?;
            if dest.exists() {
                std::fs::remove_dir_all(&dest).map_err(io_error(&dest))?;
            }
            let parent = dest.parent().expect("mod directory has a parent");
            std::fs::create_dir_all(parent).map_err(io_error(parent))?;
            std::fs::rename(&staging, &dest).map_err(io_error(&dest))
        };
        let result = write();
        if result.is_err() {
            let _ = std::fs::remove_dir_all(&staging);
        }
        result?;

        Ok(StoredMod {
            name,
            version,
            content_hash,
            source,
            dir: dest,
        })
    }

    /// Removes every stored copy of `name` at `version`.
    pub fn remove(&self, name: &str, version: &Version) -> Result<(), Error> {
        check_name(name)?;
        if !self.entries(name)?.iter().any(|m| m.version == *version) {
            return Err(Error::NotStored {
                name: name.to_owned(),
                version: version.clone(),
            });
        }
        let dir = self.root.join(name).join(version.to_string());
        std::fs::remove_dir_all(&dir).map_err(io_error(&dir))?;
        // Drop the name's directory once its last version is gone, and then the scope's.
        let _ = std::fs::remove_dir(self.root.join(name));
        if let (Some(scope), _) = rmod::split_scope(name) {
            let _ = std::fs::remove_dir(self.root.join(format!("@{scope}")));
        }
        Ok(())
    }
}

/// The mod in the directory `dir`: its `rmod.toml` and the entry it names.
pub(crate) fn read_mod_dir(dir: impl AsRef<Path>) -> Result<rmod::Package, Error> {
    rmod::Package::from_mod_dir(dir).map_err(|e| match e {
        rmod::Error::Manifest(e) => Error::ModManifest(e),
        rmod::Error::MissingEntry { path } => Error::MissingEntry { path },
        rmod::Error::Io { path, source } => Error::Io { path, source },
        e => Error::Package(e),
    })
}
