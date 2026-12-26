//! Finds the directory of every mod a project declares, without network access.

use crate::{Error, ModStore};
use rune_manifest::{LockedMod, Lockfile, Manifest, ModDependency};
use semver::{Version, VersionReq};
use std::fmt;
use std::path::{Path, PathBuf};

/// Where a resolved mod comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModOrigin {
    /// A `path` dependency: a mod directory of the project's own.
    Path,
    /// A version requirement, satisfied by a mod in the shared store.
    Store,
}

/// A mod ready to be loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedMod {
    pub name: String,
    pub version: Version,
    pub origin: ModOrigin,
    /// Absolute path of the mod directory.
    pub dir: PathBuf,
    /// Absolute path of the wasm component to load.
    pub entry: PathBuf,
    /// For a store mod, what pins it: its source and content hash.
    pub locked: Option<LockedMod>,
    /// Rune versions the mod works with (`compat.rune` in its `rmod.toml`), if declared.
    pub rune_compat: Option<VersionReq>,
}

/// A declared mod that could not be resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unresolved {
    pub name: String,
    pub reason: String,
}

impl fmt::Display for Unresolved {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "mod `{}`: {}", self.name, self.reason)
    }
}

/// Reads `rune.toml` and, if there is one, `rune.lock` in `project_dir`, and resolves the
/// mods they declare.
pub fn resolve_project(project_dir: &Path, store: &ModStore) -> Result<Vec<ResolvedMod>, Error> {
    let manifest = Manifest::from_project_dir(project_dir).map_err(Error::ProjectManifest)?;
    let lock = Lockfile::from_project_dir(project_dir).map_err(Error::Lockfile)?;
    resolve(&manifest, project_dir, store, lock.as_ref())
}

/// Resolves the mods declared in `manifest`, read from `project_dir`.
///
/// `path` dependencies are resolved against `project_dir`; others are looked up in `store`:
/// exactly the mod `lock` pins if it has the dependency, else the newest stored version that
/// matches and whose `compat.rune` contains the project's `rune` requirement, or failing that
/// the newest that matches. Nothing is downloaded: run [`install`](crate::install) first. Every mod that
/// cannot be resolved is reported together in [`Error::Unresolved`], as are mods whose own
/// dependencies are not among the resolved mods.
pub fn resolve(
    manifest: &Manifest,
    project_dir: &Path,
    store: &ModStore,
    lock: Option<&Lockfile>,
) -> Result<Vec<ResolvedMod>, Error> {
    let project_dir = std::path::absolute(project_dir).map_err(|source| Error::Io {
        path: project_dir.to_path_buf(),
        source,
    })?;

    let mut resolved = Vec::new();
    let mut manifests = Vec::new();
    let mut unresolved = Vec::new();
    for (name, dependency) in &manifest.mods {
        let pinned = lock.and_then(|lock| lock.get(name));
        let rune = manifest.project.rune.as_ref();
        match resolve_one(name, dependency, &project_dir, store, pinned, rune) {
            Ok((module, mod_manifest)) => {
                resolved.push(module);
                manifests.push(mod_manifest);
            }
            Err(reason) => unresolved.push(Unresolved {
                name: name.clone(),
                reason,
            }),
        }
    }

    // The resolver will pick versions for mods' own dependencies. Until then, they must be
    // declared by the project too.
    for (module, mod_manifest) in resolved.iter().zip(&manifests) {
        for (dependency, requirement) in &mod_manifest.dependencies {
            let satisfied = resolved
                .iter()
                .any(|other| &other.name == dependency && requirement.matches(&other.version));
            if !satisfied && !unresolved.iter().any(|u| &u.name == dependency) {
                unresolved.push(Unresolved {
                    name: dependency.clone(),
                    reason: format!(
                        "required by `{}` as `{requirement}`, but not declared in rune.toml",
                        module.name
                    ),
                });
            }
        }
    }

    if unresolved.is_empty() {
        Ok(resolved)
    } else {
        Err(Error::Unresolved(unresolved))
    }
}

fn resolve_one(
    name: &str,
    dependency: &ModDependency,
    project_dir: &Path,
    store: &ModStore,
    pinned: Option<&LockedMod>,
    rune: Option<&VersionReq>,
) -> Result<(ResolvedMod, rmod::Manifest), String> {
    let (dir, origin, locked) = match dependency.path() {
        Some(path) => (project_dir.join(path), ModOrigin::Path, None),
        None => {
            let requirement = dependency
                .version()
                .expect("rune.toml dependencies have a version or a path");
            let stored = match pinned {
                Some(pinned) if !requirement.matches(&pinned.version) => {
                    return Err(format!(
                        "{} pins {}, which does not match `{requirement}`; run `scribe install`",
                        rune_manifest::LOCK_FILE_NAME,
                        pinned.version
                    ));
                }
                Some(pinned) => store
                    .find_locked(pinned)
                    .map_err(|e| e.to_string())?
                    .ok_or_else(|| {
                        format!(
                            "{} {} ({}) pinned by {} is not in the store; run `scribe install`",
                            pinned.name,
                            pinned.version,
                            pinned.source,
                            rune_manifest::LOCK_FILE_NAME
                        )
                    })?,
                // Preferably a version that works with the project's Rune requirement; else,
                // as before such a check, the newest that matches (`scribe install` reports it).
                None => match store
                    .find_for_rune(name, requirement, rune, None)
                    .and_then(|found| match found {
                        Some(found) => Ok(Some(found)),
                        None => store.find(name, requirement, None),
                    })
                    .map_err(|e| e.to_string())?
                {
                    Some(stored) => stored,
                    None => return Err(not_stored(name, requirement, store)?),
                },
            };
            let locked = stored.locked();
            (stored.dir, ModOrigin::Store, Some(locked))
        }
    };
    resolve_dir(name, dependency, dir, origin, locked)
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
        "no version matching `{requirement}` in {} (stored: {stored})",
        store.root().display()
    ))
}

/// Reads the mod directory `dir` and checks it is the mod `dependency` declares.
fn resolve_dir(
    name: &str,
    dependency: &ModDependency,
    dir: PathBuf,
    origin: ModOrigin,
    locked: Option<LockedMod>,
) -> Result<(ResolvedMod, rmod::Manifest), String> {
    let mod_manifest = rmod::Manifest::from_mod_dir(&dir).map_err(|e| e.to_string())?;
    if mod_manifest.module.name != name {
        return Err(format!(
            "{} declares the name `{}`",
            dir.join(rmod::MANIFEST_FILE_NAME).display(),
            mod_manifest.module.name
        ));
    }
    let version = mod_manifest.module.version.clone();
    if let Some(requirement) = dependency.version()
        && !requirement.matches(&version)
    {
        return Err(format!(
            "{} is version {version}, which does not match `{requirement}`",
            dir.display()
        ));
    }
    let entry = dir.join(&mod_manifest.module.entry);
    if !entry.is_file() {
        return Err(format!("entry {} does not exist", entry.display()));
    }

    let module = ResolvedMod {
        name: name.to_owned(),
        version,
        origin,
        dir,
        entry,
        locked,
        rune_compat: mod_manifest.compat.rune.clone(),
    };
    Ok((module, mod_manifest))
}
