//! Building and reading rpak archives.

use crate::configs::{self, CONFIG_DIR, config_path, read_configs};
use crate::ignore_file::read_assets;
use crate::{Error, Excluded, IGNORE_FILE_NAME};
use flate2::read::GzDecoder;
use flate2::{Compression, GzBuilder};
use rpak_manifest::{Lockfile, Manifest, ProjectFiles};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::io::{self, Read, Write};
use std::path::Path;

/// File extension of rpak archives, such as `my_game-1.2.0.rpak`.
pub const ARCHIVE_EXTENSION: &str = "rpak";

/// Directory of an archive that holds the bundled mods, each in a directory named by
/// the alias the manifest gives it.
pub const MODS_DIR: &str = "mods";

/// Directory of an archive that holds the project's assets, as in a project directory.
pub const ASSETS_DIR: &str = "assets";

/// The project's manifest in an archive, under a name that is the same whatever
/// runtime the rpak is for.
pub const MANIFEST_NAME: &str = "rpak.toml";

/// The project's lockfile in an archive.
pub const LOCK_NAME: &str = "rpak.lock";

/// Limits applied when reading an archive, which may come from anyone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Most bytes the archive may expand to once decompressed, headers included.
    pub max_unpacked_size: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_unpacked_size: 1024 * 1024 * 1024,
        }
    }
}

/// A packaged project held in memory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    manifest: Manifest,
    manifest_toml: String,
    lock: Option<Lockfile>,
    lock_toml: Option<String>,
    /// The bundled mods, by their aliases: exactly those the manifest declares.
    mods: BTreeMap<String, rmod::Package>,
    /// The configs of mods, in TOML, by the aliases of the mods.
    configs: BTreeMap<String, String>,
    /// The assets, by path inside [`ASSETS_DIR`].
    assets: BTreeMap<String, Vec<u8>>,
}

impl Package {
    /// Builds a package from the contents of the manifest and lockfile, the project's
    /// resolved mods by their aliases, and its assets by path inside the assets directory.
    pub fn new(
        manifest_toml: String,
        lock_toml: Option<String>,
        mods: impl IntoIterator<Item = (String, rmod::Package)>,
        assets: BTreeMap<String, Vec<u8>>,
    ) -> Result<Self, Error> {
        let manifest: Manifest = manifest_toml.parse().map_err(Error::Manifest)?;
        let lock = lock_toml
            .as_deref()
            .map(str::parse::<Lockfile>)
            .transpose()
            .map_err(Error::Lockfile)?;
        let mut by_alias = BTreeMap::new();
        for (alias, module) in mods {
            if by_alias.insert(alias.clone(), module).is_some() {
                return Err(Error::Mods(format!("mod `{alias}` is bundled twice")));
            }
        }
        check_mods(&manifest, lock.as_ref(), &by_alias)?;
        check_assets(&assets)?;
        Ok(Self {
            manifest,
            manifest_toml,
            lock,
            lock_toml,
            mods: by_alias,
            configs: BTreeMap::new(),
            assets,
        })
    }

    /// The package with `configs`, the contents of the files the project configures its mods with,
    /// by the aliases of the mods. All of them have to take a config; whether the files fit the
    /// schemas is not checked.
    pub fn with_configs(mut self, configs: BTreeMap<String, String>) -> Result<Self, Error> {
        let takes_config = takes_config(&self.mods);
        for alias in configs.keys() {
            configs::check_alias(alias, takes_config.get(alias.as_str()).copied())?;
        }
        self.configs = configs;
        Ok(self)
    }

    /// Builds a package from the project directory `dir`: its manifest and lockfile, called as `names` says,
    /// configs and assets, and `mods`, its resolved mods by their aliases. Also returns the assets that are
    /// left out (see [`IGNORE_FILE_NAME`]), sorted by path. The top level of the manifest may only
    /// have what the format does.
    pub fn from_project_dir(
        dir: impl AsRef<Path>,
        names: ProjectFiles<'_>,
        mods: impl IntoIterator<Item = (String, rmod::Package)>,
    ) -> Result<(Self, Vec<Excluded>), Error> {
        let dir = dir.as_ref();
        let read = |name| {
            let path = dir.join(name);
            std::fs::read_to_string(&path).map_err(|source| Error::Io { path, source })
        };
        let manifest_toml = read(names.manifest)?;
        rpak_manifest::check_top_level(&manifest_toml).map_err(Error::Manifest)?;
        let lock_toml = match read(names.lock) {
            Err(Error::Io { source, .. }) if source.kind() == io::ErrorKind::NotFound => None,
            lock => Some(lock?),
        };
        let (assets, excluded) = read_assets(dir)?;
        let package = Self::new(manifest_toml, lock_toml, mods, assets)?;
        let configs = read_configs(dir, &takes_config(&package.mods))?;
        let package = package.with_configs(configs)?;
        Ok((package, excluded))
    }

    /// Reads an rpak archive, checking that it holds a valid [`MANIFEST_NAME`], the mods it
    /// declares and nothing that does not belong in an rpak, within `limits`.
    pub fn from_archive(archive: &[u8], limits: Limits) -> Result<Self, Error> {
        let mut files = read_files(archive, limits)?;

        let manifest_toml = files
            .remove(MANIFEST_NAME)
            .ok_or_else(|| Error::InvalidArchive(format!("missing `{MANIFEST_NAME}`")))
            .and_then(|data| utf8(MANIFEST_NAME, data))?;
        let lock_toml = files
            .remove(LOCK_NAME)
            .map(|data| utf8(LOCK_NAME, data))
            .transpose()?;

        let mut assets = BTreeMap::new();
        let mut configs = BTreeMap::new();
        let mut mod_files: BTreeMap<String, BTreeMap<String, Vec<u8>>> = BTreeMap::new();
        for (path, data) in files {
            match path.split_once('/') {
                Some((ASSETS_DIR, inner)) => {
                    assets.insert(inner.to_owned(), data);
                }
                Some((CONFIG_DIR, inner)) => {
                    let data = utf8(&path, data)?;
                    configs.insert(configs::alias(inner)?.to_owned(), data);
                }
                Some((MODS_DIR, inner)) if inner.contains('/') => {
                    let (name, inner) = inner.split_once('/').expect("it holds a `/`");
                    mod_files
                        .entry(name.to_owned())
                        .or_default()
                        .insert(inner.to_owned(), data);
                }
                _ => return Err(Error::InvalidArchive(format!("unexpected file `{path}`"))),
            }
        }
        let mods = mod_files
            .into_iter()
            .map(|(alias, files)| match rmod::Package::from_files(files) {
                Ok(module) => Ok((alias, module)),
                Err(source) => Err(Error::Mod {
                    name: alias,
                    source,
                }),
            })
            .collect::<Result<Vec<_>, _>>()?;
        Self::new(manifest_toml, lock_toml, mods, assets)?.with_configs(configs)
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

    /// Every file of the package, by its path in an archive (components joined with `/`),
    /// sorted. [Unpacked](Self::unpack), they are laid out the same way but for two names.
    pub fn files(&self) -> BTreeMap<String, &[u8]> {
        let mut files = BTreeMap::new();
        files.insert(MANIFEST_NAME.to_owned(), self.manifest_toml.as_bytes());
        if let Some(lock) = &self.lock_toml {
            files.insert(LOCK_NAME.to_owned(), lock.as_bytes());
        }
        for (name, module) in &self.mods {
            for (path, data) in module.files() {
                files.insert(format!("{MODS_DIR}/{name}/{path}"), data);
            }
        }
        for (alias, config) in &self.configs {
            files.insert(config_path(alias), config.as_bytes());
        }
        for (path, data) in &self.assets {
            files.insert(format!("{ASSETS_DIR}/{path}"), data);
        }
        files
    }

    /// Writes the files of the package to `dir`, which is created and must not exist yet, laid
    /// out as in an archive, but with the manifest and lockfile named as `names` says: a
    /// project directory with its mods in [`MODS_DIR`]. An [`IGNORE_FILE_NAME`] is added, so that packing it again leaves out nothing.
    pub fn unpack(&self, dir: impl AsRef<Path>, names: ProjectFiles<'_>) -> Result<(), Error> {
        let dir = dir.as_ref();
        let error = |path: &Path, source| Error::Io {
            path: path.to_owned(),
            source,
        };
        if let Some(parent) = dir.parent() {
            std::fs::create_dir_all(parent).map_err(|e| error(parent, e))?;
        }
        std::fs::create_dir(dir).map_err(|e| error(dir, e))?;
        for (path, data) in self.files() {
            let path = dir.join(match path.as_str() {
                MANIFEST_NAME => names.manifest,
                LOCK_NAME => names.lock,
                path => path,
            });
            let parent = path.parent().expect("it is inside `dir`");
            std::fs::create_dir_all(parent).map_err(|e| error(parent, e))?;
            // Never over another: where case does not tell names apart, two may be one file.
            std::fs::File::create_new(&path)
                .and_then(|mut file| file.write_all(data))
                .map_err(|e| error(&path, e))?;
        }
        let ignore = dir.join(IGNORE_FILE_NAME);
        std::fs::write(
            &ignore,
            "# Unpacked from an rpak: everything is part of it.\n!*\n",
        )
        .map_err(|e| error(&ignore, e))
    }

    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// The parsed lockfile, if there is one. The bundled mods are checked against it, but where
    /// it says they came from is the word of whoever made the package.
    pub fn lock(&self) -> Option<&Lockfile> {
        self.lock.as_ref()
    }

    /// The bundled mods and their aliases, in the order they are loaded.
    pub fn mods(&self) -> impl Iterator<Item = (&str, &rmod::Package)> {
        self.mods
            .iter()
            .map(|(alias, module)| (alias.as_str(), module))
    }

    /// The configs the project gives its mods, in TOML, by the aliases of the mods.
    pub fn configs(&self) -> &BTreeMap<String, String> {
        &self.configs
    }

    /// Path in the archive of the entry component of `module`, which a package has under `alias`.
    pub fn entry_path(alias: &str, module: &rmod::Package) -> String {
        let info = &module.manifest().module;
        let entry = info.entry.to_str().expect("TOML is UTF-8");
        format!("{MODS_DIR}/{alias}/{entry}")
    }
}

/// The aliases of `mods`, and whether each takes a config.
fn takes_config(mods: &BTreeMap<String, rmod::Package>) -> BTreeMap<&str, bool> {
    mods.iter()
        .map(|(alias, module)| (alias.as_str(), module.config_schema().is_some()))
        .collect()
}

/// Checks that `mods` are exactly those `manifest` declares, at versions that fit it, `lock`
/// and each other.
fn check_mods(
    manifest: &Manifest,
    lock: Option<&Lockfile>,
    mods: &BTreeMap<String, rmod::Package>,
) -> Result<(), Error> {
    if let Some(name) = mods.keys().find(|name| !manifest.mods.contains_key(*name)) {
        return Err(Error::Mods(format!(
            "mod `{name}` is bundled but not declared in the manifest"
        )));
    }
    let mut by_name = BTreeMap::new();
    for (alias, module) in mods {
        let name = module.manifest().module.name.as_str();
        if let Some((other, _)) = by_name.insert(name, (alias, module)) {
            return Err(Error::Mods(format!(
                "`{other}` and `{alias}` are the same mod, `{name}`"
            )));
        }
    }
    for (name, dependency) in &manifest.mods {
        let Some(module) = mods.get(name) else {
            return Err(Error::Mods(format!(
                "mod `{name}` is declared in the manifest but not bundled"
            )));
        };
        let own_name = &module.manifest().module.name;
        // What a `path` mod is called is not in the manifest.
        if let Some(declared) = dependency
            .name(name)
            .filter(|declared| declared != own_name)
        {
            return Err(Error::Mods(format!(
                "mod `{name}` is `{own_name}`, not `{declared}` as in the manifest"
            )));
        }
        let version = &module.manifest().module.version;
        if let Some(requirement) = dependency.version().filter(|r| !r.matches(version)) {
            return Err(Error::Mods(format!(
                "mod `{name}` {version} does not match `{requirement}` in the manifest"
            )));
        }
        // `path` mods are not locked: they are the project's own files.
        let locked = lock
            .filter(|_| dependency.path().is_none())
            .and_then(|lock| lock.get(own_name));
        if locked.is_some_and(|locked| locked.content_hash != module.content_hash()) {
            return Err(Error::Mods(format!(
                "mod `{name}` is not the one pinned by the lockfile"
            )));
        }
        for (needed, requirement) in &module.manifest().dependencies {
            let satisfied = by_name
                .get(needed.as_str())
                .is_some_and(|(_, m)| requirement.matches(&m.manifest().module.version));
            if !satisfied {
                return Err(Error::Mods(format!(
                    "mod `{name}` needs `{needed}` `{requirement}`, which is not bundled"
                )));
            }
        }
    }
    Ok(())
}

fn utf8(path: &str, data: Vec<u8>) -> Result<String, Error> {
    String::from_utf8(data).map_err(|_| Error::InvalidArchive(format!("`{path}` is not UTF-8")))
}

/// The regular files of a gzip-compressed tar, by path.
fn read_files(archive: &[u8], limits: Limits) -> Result<BTreeMap<String, Vec<u8>>, Error> {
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
        let kind = entry.header().entry_type();
        if kind != tar::EntryType::Regular {
            return Err(Error::InvalidArchive(format!(
                "unsupported entry type {kind:?}"
            )));
        }
        let path = archive_path(&entry.path_bytes())?;
        let mut data = Vec::new();
        entry.read_to_end(&mut data).map_err(invalid)?;
        if files.insert(path.clone(), data).is_some() {
            return Err(Error::InvalidArchive(format!("duplicate file `{path}`")));
        }
    }
    Ok(files)
}

/// Checks the paths of `assets`: that each is one on every system, and that together they can be the
/// files of one directory, also where upper and lower case are the same.
fn check_assets(assets: &BTreeMap<String, Vec<u8>>) -> Result<(), Error> {
    let mut by_lowercase = BTreeMap::new();
    for path in assets.keys() {
        rmod::check_path(path)
            .map_err(|reason| Error::Asset(format!("{ASSETS_DIR}/{path:?} {reason}")))?;
        if let Some(other) = by_lowercase.insert(path.to_lowercase(), path) {
            return Err(Error::Asset(format!(
                "`{ASSETS_DIR}/{other}` and `{ASSETS_DIR}/{path}` differ only in case, which not \
                 every system tells apart"
            )));
        }
    }
    for (lowercase, path) in &by_lowercase {
        for (end, _) in lowercase.match_indices('/') {
            if let Some(file) = by_lowercase.get(&lowercase[..end]) {
                return Err(Error::Asset(format!(
                    "`{ASSETS_DIR}/{file}` is a file, and cannot be the directory of \
                     `{ASSETS_DIR}/{path}` on every system"
                )));
            }
        }
    }
    Ok(())
}

/// The path `bytes` of an entry of an archive, if it can be that of a file in a package. Tools that make
/// archives of a directory may start it with `./`.
fn archive_path(bytes: &[u8]) -> Result<String, Error> {
    let shown = || String::from_utf8_lossy(bytes).into_owned();
    let invalid = |reason| Error::InvalidArchive(format!("path {:?} {reason}", shown()));
    let path = std::str::from_utf8(bytes).map_err(|_| invalid("is not UTF-8"))?;
    let parts: Vec<_> = path.split('/').filter(|part| *part != ".").collect();
    let path = parts.join("/");
    rmod::check_path(&path).map_err(invalid)?;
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
