//! Finds the directory of every mod a project needs, without network access.

use crate::compat::compat_fits;
use crate::pick::{Picks, Project, Reasons};
use crate::store::StoredMod;
use crate::{Error, ModStore};
use rune_manifest::{LockedMod, Lockfile, Manifest};
use scribe_resolver::{Batch, Candidate, Dependencies, Source};
use semver::{Version, VersionReq};
use std::fmt;
use std::path::{Path, PathBuf};

/// Where a resolved mod comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModOrigin {
    /// A `path` dependency: a mod directory of the project's own.
    Path,
    /// A version requirement of the project or of another mod, satisfied by a mod in the shared store.
    Store,
}

/// A mod ready to be loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedMod {
    /// What the project calls the mod: its key in `rune.toml`. `None` for one that is not there, but
    /// that another mod depends on.
    pub alias: Option<String>,
    /// The mod's own name, from its `rmod.toml`.
    pub name: String,
    pub version: Version,
    pub origin: ModOrigin,
    /// Absolute path of the mod directory.
    pub dir: PathBuf,
    /// Absolute path of the wasm component to load.
    pub entry: PathBuf,
    /// Absolute path of the JSON Schema of the mod's config, if it takes one.
    pub config_schema: Option<PathBuf>,
    /// For a store mod, what pins it: its source and content hash.
    pub locked: Option<LockedMod>,
    /// The runtimes the mod works with, from its `rmod.toml`.
    pub compat: rmod::Compat,
    /// Settings for single runtimes, from its `rmod.toml`.
    pub runtime: rmod::RuntimeTables,
}

/// A mod that could not be resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unresolved {
    /// The mod's key in `rune.toml`, or its own name if it is not there but another mod needs it.
    pub name: String,
    pub reason: String,
}

impl fmt::Display for Unresolved {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "mod `{}`: {}", self.name, self.reason)
    }
}

/// Reads `rune.toml` and, if there is one, `rune.lock` in `project_dir`, and resolves the
/// mods that the project needs.
pub fn resolve_project(project_dir: &Path, store: &ModStore) -> Result<Vec<ResolvedMod>, Error> {
    let manifest = rune_manifest::read_manifest(project_dir).map_err(Error::ProjectManifest)?;
    let lock = rune_manifest::read_lockfile(project_dir).map_err(Error::Lockfile)?;
    resolve(&manifest, project_dir, store, lock.as_ref())
}

/// Resolves the mods that `manifest`, read from `project_dir`, declares, and those they depend on: first the
/// declared ones, by alias, then the others, by name.
///
/// `path` mods are resolved against `project_dir`; others are looked up in `store`: exactly the mod
/// `lock` pins if it has one of the name, else the newest stored version that fits what the project and all
/// mods require, preferably one whose `compat.rune` contains the project's `rune` requirement. Nothing is
/// downloaded: run [`install`](crate::install) first. Mods that cannot be resolved are reported together
/// in [`Error::Unresolved`].
pub fn resolve(
    manifest: &Manifest,
    project_dir: &Path,
    store: &ModStore,
    lock: Option<&Lockfile>,
) -> Result<Vec<ResolvedMod>, Error> {
    let project = Project::read(manifest, project_dir)?;
    let rune = rune_manifest::project_versions(manifest).map_err(Error::ProjectManifest)?;
    let Picks {
        picked,
        mut unresolved,
    } = project.pick(Stored { store, lock, rune })?;

    let mut resolved = Vec::new();
    let mut add =
        |name: &str, alias: Option<&str>, resolve: Result<ResolvedMod, String>| match resolve {
            Ok(module) => resolved.push(module),
            Err(reason) => unresolved.push(Unresolved {
                name: alias.unwrap_or(name).to_owned(),
                reason,
            }),
        };
    for module in &project.local {
        let alias = Some(module.alias.as_str());
        let dir = module.dir.clone();
        add(&module.fixed.name, alias, resolve_dir(alias, dir, None));
    }
    for module in picked {
        let alias = project.alias(&module.name);
        let stored = match module.id {
            Stock::Pinned(pinned) => find_pinned(&pinned, store),
            Stock::Any(stored) => Ok(stored),
        };
        let result = stored.and_then(|stored| {
            let locked = stored.locked();
            resolve_dir(alias, stored.dir, Some(locked))
        });
        add(&module.name, alias, result);
    }
    if !unresolved.is_empty() {
        return Err(Error::Unresolved(unresolved));
    }
    // `None` would be first.
    resolved.sort_by(|a, b| {
        let key = |module: &ResolvedMod| (module.alias.is_none(), module.alias.clone());
        key(a).cmp(&key(b)).then_with(|| a.name.cmp(&b.name))
    });
    Ok(resolved)
}

/// The mods in the store, and those that `rune.lock` pins, which are not looked for elsewhere.
struct Stored<'a> {
    store: &'a ModStore,
    lock: Option<&'a Lockfile>,
    rune: Option<&'a VersionReq>,
}

#[derive(Clone)]
enum Stock {
    Pinned(LockedMod),
    Any(StoredMod),
}

impl Source for Stored<'_> {
    type Id = Stock;
    type Error = String;

    fn candidates(&self, name: &str, batch: usize) -> Result<Batch<Stock>, String> {
        if let Some(pinned) = self.lock.and_then(|lock| lock.get(name)) {
            return Ok((batch == 0).then(|| {
                vec![Candidate {
                    version: pinned.version.clone(),
                    id: Stock::Pinned(pinned.clone()),
                }]
            }));
        }
        // Preferably a version that works with the project's Rune requirement; else, one that does not,
        // so that it is said which mods do not.
        let wanted = match batch {
            0 => true,
            1 => false,
            _ => return Ok(None),
        };
        let stored = self.store.entries(name).map_err(|e| e.to_string())?;
        let mut candidates: Vec<_> = stored
            .into_iter()
            .filter(|stored| compat_fits(self.rune, &stored.compat()) == wanted)
            .map(|stored| Candidate {
                version: stored.version.clone(),
                id: Stock::Any(stored),
            })
            .collect();
        // Those with the same version stay in order, as with `ModStore::find`.
        candidates.sort_by(|a, b| b.version.cmp(&a.version));
        Ok(Some(candidates))
    }

    fn dependencies(&self, _: &str, id: &Stock) -> Result<Option<Dependencies>, String> {
        match id {
            Stock::Pinned(pinned) => find_pinned(pinned, self.store)?.dependencies(),
            Stock::Any(stored) => stored.dependencies(),
        }
        .map(Some)
    }
}

impl Reasons for Stored<'_> {
    fn why_none(&self, name: &str, requirement: &VersionReq) -> Result<String, String> {
        match self.lock.and_then(|lock| lock.get(name)) {
            Some(pinned) => Ok(format!(
                "{} pins {}, which does not match `{requirement}`; run `scribe install`",
                rune_manifest::LOCK_FILE_NAME,
                pinned.version
            )),
            None => not_stored(name, requirement, self.store),
        }
    }
}

/// The stored mod that `pinned`, of `rune.lock`, names.
fn find_pinned(pinned: &LockedMod, store: &ModStore) -> Result<StoredMod, String> {
    let stored = store.find_locked(pinned).map_err(|e| e.to_string())?;
    stored.ok_or_else(|| {
        format!(
            "{} {} ({}) pinned by {} is not in the store; run `scribe install`",
            pinned.name,
            pinned.version,
            pinned.source,
            rune_manifest::LOCK_FILE_NAME
        )
    })
}

/// Why no stored mod matches `requirement`.
fn not_stored(name: &str, requirement: &VersionReq, store: &ModStore) -> Result<String, String> {
    let stored = store.versions(name).map_err(|e| e.to_string())?;
    let stored = if stored.is_empty() {
        "none".to_owned()
    } else {
        stored
            .iter()
            .map(Version::to_string)
            .collect::<Vec<_>>()
            .join(", ")
    };
    Ok(format!(
        "no version matching `{requirement}` in {} (stored: {stored}){}",
        store.root().display(),
        scope_hint(name, requirement)
    ))
}

/// What to add to an error about the missing mod `name`: how to write a mod of a registry, if it
/// has a bare name, which only mods in the store have.
pub(crate) fn scope_hint(name: &str, requirement: &VersionReq) -> String {
    if rmod::is_valid_bare_name(name) {
        format!("; a mod of a registry is written `{name} = \"@scope/{name}@{requirement}\"`")
    } else {
        String::new()
    }
}

/// Reads the mod directory `dir`, which is in the store if it is `locked`, and checks that the files it names
/// are there.
fn resolve_dir(
    alias: Option<&str>,
    dir: PathBuf,
    locked: Option<LockedMod>,
) -> Result<ResolvedMod, String> {
    let manifest = rmod::Manifest::from_mod_dir(&dir).map_err(|e| e.to_string())?;
    if let Some(locked) = locked.as_ref().filter(|l| l.name != manifest.module.name) {
        return Err(format!(
            "{} declares the name `{}`, not `{}`",
            dir.join(rmod::MANIFEST_FILE_NAME).display(),
            manifest.module.name,
            locked.name
        ));
    }
    let entry = dir.join(&manifest.module.entry);
    if !entry.is_file() {
        return Err(format!("entry {} does not exist", entry.display()));
    }
    let config_schema = manifest
        .config
        .as_ref()
        .map(|config| dir.join(&config.schema));
    for (of, path) in manifest.schemas() {
        let schema = dir.join(path);
        if !schema.is_file() {
            return Err(format!("{of} {} does not exist", schema.display()));
        }
    }
    Ok(ResolvedMod {
        alias: alias.map(str::to_owned),
        name: manifest.module.name,
        version: manifest.module.version,
        origin: match locked {
            Some(_) => ModOrigin::Store,
            None => ModOrigin::Path,
        },
        dir,
        entry,
        config_schema,
        locked,
        compat: manifest.compat,
        runtime: manifest.runtime,
    })
}
