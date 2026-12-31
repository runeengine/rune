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
    /// What the project calls the mod: its key in `rune.toml`.
    pub alias: String,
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
}

/// A declared mod that could not be resolved.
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
/// mods they declare.
pub fn resolve_project(project_dir: &Path, store: &ModStore) -> Result<Vec<ResolvedMod>, Error> {
    let manifest = rune_manifest::read_manifest(project_dir).map_err(Error::ProjectManifest)?;
    let lock = rune_manifest::read_lockfile(project_dir).map_err(Error::Lockfile)?;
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

    let rune = rune_manifest::project_versions(manifest).map_err(Error::ProjectManifest)?;
    let rune = rune.as_ref();
    let mut resolved = Vec::new();
    let mut manifests = Vec::new();
    let mut unresolved = Vec::new();
    for (alias, dependency) in &manifest.mods {
        let pinned = dependency
            .name(alias)
            .and_then(|name| lock.and_then(|lock| lock.get(name)));
        match resolve_one(alias, dependency, &project_dir, store, pinned, rune) {
            Ok((module, mod_manifest)) => {
                resolved.push(module);
                manifests.push(mod_manifest);
            }
            Err(reason) => unresolved.push(Unresolved {
                name: alias.clone(),
                reason,
            }),
        }
    }

    // `rune.toml` can only tell for those it names; what a `path` mod is called is known now.
    for (i, module) in resolved.iter().enumerate() {
        if let Some(other) = resolved[..i].iter().find(|m| m.name == module.name) {
            unresolved.push(Unresolved {
                name: module.alias.clone(),
                reason: format!("is the same mod as `{}`, `{}`", other.alias, module.name),
            });
        }
    }

    // The resolver will pick versions for mods' own dependencies. Until then, they must be
    // declared by the project too.
    for (module, mod_manifest) in resolved.iter().zip(&manifests) {
        for (dependency, requirement) in &mod_manifest.dependencies {
            let satisfied = resolved
                .iter()
                .any(|other| &other.name == dependency && requirement.matches(&other.version));
            // One that is declared but could not be resolved is reported already.
            let reported = unresolved.iter().any(|u| {
                let declared = manifest.mods.get(&u.name);
                declared.and_then(|d| d.name(&u.name)).unwrap_or(&u.name) == dependency
            });
            if !satisfied && !reported {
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
    alias: &str,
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
            let name = dependency
                .name(alias)
                .expect("mods that are not given by path are named");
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
    resolve_dir(alias, dependency, dir, origin, locked)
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

/// Reads the mod directory `dir` and checks it is the mod `dependency` declares.
fn resolve_dir(
    alias: &str,
    dependency: &ModDependency,
    dir: PathBuf,
    origin: ModOrigin,
    locked: Option<LockedMod>,
) -> Result<(ResolvedMod, rmod::Manifest), String> {
    let mod_manifest = rmod::Manifest::from_mod_dir(&dir).map_err(|e| e.to_string())?;
    let name = &mod_manifest.module.name;
    if dependency
        .name(alias)
        .is_some_and(|declared| declared != name)
    {
        return Err(format!(
            "{} declares the name `{name}`",
            dir.join(rmod::MANIFEST_FILE_NAME).display()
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
    let config_schema = mod_manifest
        .config
        .as_ref()
        .map(|config| dir.join(&config.schema));
    if let Some(schema) = config_schema.as_ref().filter(|schema| !schema.is_file()) {
        return Err(format!("config schema {} does not exist", schema.display()));
    }

    let module = ResolvedMod {
        alias: alias.to_owned(),
        name: name.clone(),
        version,
        origin,
        dir,
        entry,
        config_schema,
        locked,
        compat: mod_manifest.compat.clone(),
    };
    Ok((module, mod_manifest))
}
