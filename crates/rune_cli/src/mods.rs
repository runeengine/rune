//! Resolving a project's mods in the front, and handing them to the runtime as the contract's
//! mod list (see "Resolving mods" in `docs/design/toolchains.md`): runtimes never read
//! `rune.lock`, so its format can change with the front alone.

use crate::config::{Config, Purpose};
use crate::failures::Failures;
use crate::requires::Requires;
use rune_manifest::{LOCK_FILE_NAME, Manifest};
use rune_toolchain::{LaunchMod, ModList};
use scribe::ResolvedMod;
use scribe::output::Failure;
use semver::VersionReq;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The mods of a project, and what they are given.
#[derive(Debug)]
pub struct ProjectMods {
    /// Without the configs and scenes, which are only files once [`write_list`] writes them.
    pub list: ModList,
    /// By the ids of the mods: one for each mod that takes a config.
    configs: BTreeMap<String, Config>,
    /// The scenes as the runtime gets them, if the project has any.
    scenes: Option<Value>,
    /// What the mods require of the runtime.
    pub requires: Result<Requires, Failure>,
}

impl ProjectMods {
    /// Whether there is nothing to tell the runtime.
    pub fn is_empty(&self) -> bool {
        self.list.mods.is_empty() && self.scenes.is_none()
    }
}

/// Whether [`resolve`] builds the mods a project names by `path` and that are written in Rust.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Build {
    /// Their components are used as they are.
    Never,
    /// Without Cargo, components that are there are used as they are, with a warning.
    IfCargo,
    /// Not without Cargo either.
    Always,
}

/// The mods of the project in `project_dir`: as `rune.lock` pins them, from the project and
/// the mod store, each fitting the project's Rune requirement.
///
/// Unless `offline`, mods missing from the store are downloaded first, as `scribe install`
/// does: locked ones from the registry `rune.lock` names, new ones from [`REGISTRY_ENV`]'s
/// (see [`scribe::install`]). Nothing is fetched when the store has them all. `rune.lock` is
/// then written if it changed; a project that cannot be written to (such as an unpacked rpak)
/// still runs.
///
/// Mods of the project's own are then built, as `build` says; `offline` holds for Cargo too.
///
/// [`REGISTRY_ENV`]: scribe::cli::REGISTRY_ENV
pub fn resolve(
    project_dir: &Path,
    offline: bool,
    build: Build,
    purpose: Purpose,
) -> Result<ProjectMods, Failures> {
    let manifest = rune_manifest::read_manifest(project_dir)?;
    let requirement = rune_manifest::project_versions(&manifest)?;
    let resolved = find(&manifest, project_dir, offline, build)?;
    list(project_dir, requirement, resolved, purpose)
}

/// The mods of `manifest`, that of the project in `project_dir`, as [`resolve`] finds and builds them, but not
/// yet checked. The schemas for text editors are written.
pub fn find(
    manifest: &Manifest,
    project_dir: &Path,
    offline: bool,
    build: Build,
) -> Result<Vec<ResolvedMod>, Failures> {
    let resolved = if manifest.mods.is_empty() {
        Vec::new()
    } else {
        find_mods(manifest, project_dir, offline, build)?
    };
    if let Err(e) = crate::editor::write_schemas(project_dir, manifest, &resolved) {
        eprintln!("warning: could not write the schemas for text editors: {e}");
    }
    Ok(resolved)
}

/// [`find`], for a project that has any.
fn find_mods(
    manifest: &Manifest,
    project_dir: &Path,
    offline: bool,
    build: Build,
) -> Result<Vec<ResolvedMod>, Failures> {
    let store = scribe::RuneHome::from_env()?.mod_store();
    let lock = rune_manifest::read_lockfile(project_dir)?;
    let registry = std::env::var(scribe::cli::REGISTRY_ENV)
        .ok()
        .filter(|url| !url.trim().is_empty());
    let unresolved_hint = |e: scribe::Error| {
        let is_unresolved = matches!(e, scribe::Error::Unresolved(_));
        let failure = Failure::from(e);
        if is_unresolved && offline {
            failure.hint(
                "run without --offline (and RUNE_OFFLINE) to download missing mods, or \
                 `rune scribe install`",
            )
        } else if is_unresolved && registry.is_none() {
            failure.hint(format!(
                "set {} to the registry to download missing mods from",
                scribe::cli::REGISTRY_ENV
            ))
        } else {
            failure
        }
    };

    let lock = if offline {
        lock
    } else {
        let installed = scribe::install(
            manifest,
            project_dir,
            lock.as_ref(),
            &store,
            registry.as_deref(),
            |url: &str| rmod_client::Client::new(url),
        )
        .map_err(unresolved_hint)?;
        for module in &installed.downloaded {
            eprintln!(
                "downloaded mod {} {} from {}",
                module.name, module.version, module.source
            );
        }
        if lock.as_ref() != Some(&installed.lockfile)
            && let Err(e) = rune_manifest::write_lockfile(project_dir, &installed.lockfile)
        {
            eprintln!("warning: could not update {LOCK_FILE_NAME}: {e}");
        }
        Some(installed.lockfile)
    };
    if build != Build::Never {
        build_mods(manifest, project_dir, offline, build)?;
    }
    let resolved = scribe::resolve(manifest, project_dir, &store, lock.as_ref());
    Ok(resolved.map_err(unresolved_hint)?)
}

/// Builds the mods that `manifest`, of the project in `project_dir`, names by `path`, but those
/// without a `Cargo.toml`. Cargo sees by itself which have changed.
fn build_mods(
    manifest: &Manifest,
    project_dir: &Path,
    offline: bool,
    build: Build,
) -> Result<(), Failures> {
    let mut failures = Failures(Vec::new());
    let paths = manifest.mods.values().filter_map(|module| module.path());
    for dir in paths.map(|path| project_dir.join(path)) {
        if !dir.join("Cargo.toml").is_file() {
            continue;
        }
        let Err(e) = scribe::build_mod(&dir, offline) else {
            continue;
        };
        let is_built = rmod::Manifest::from_mod_dir(&dir)
            .is_ok_and(|manifest| dir.join(manifest.module.entry).is_file());
        match e {
            scribe::Error::NoCargo { .. } if is_built && build == Build::IfCargo => {
                eprintln!("warning: {e}; using the component that is there, which may be outdated");
            }
            scribe::Error::NoCargo { .. } | scribe::Error::Build { .. } if is_built => {
                failures.0.push(Failure::from(e).hint(
                    "to use the component that is there, which may be outdated, pass --no-build",
                ));
            }
            e => failures.0.push(e.into()),
        }
    }
    failures.or(())
}

/// The mods `resolved`, of the project in `project_dir` with `requirement`, if all of them fit it, and
/// the project's configs and scenes fit them, or else all that does not (see [`crate::config::read`] and [`crate::scenes::read`]).
pub fn list(
    project_dir: &Path,
    requirement: Option<&VersionReq>,
    resolved: Vec<ResolvedMod>,
    purpose: Purpose,
) -> Result<ProjectMods, Failures> {
    let mut failures = Failures(Vec::new());
    let incompatible = scribe::incompatible_mods(requirement, &resolved);
    if !incompatible.is_empty() {
        let error = scribe::Error::Incompatible {
            requirement: requirement.cloned(),
            mods: incompatible,
        };
        failures.0.push(error.into());
    }
    let requires = Requires::of(&resolved);
    let resolved = with_ids(resolved);
    let configs = failures.take(crate::config::read(project_dir, &resolved, purpose));
    let scenes = failures.take(crate::scenes::read(project_dir, &resolved, purpose));
    let (Some(configs), Some(scenes), []) = (configs, scenes, &failures.0[..]) else {
        // Packing does not look at it.
        if let (Purpose::Run, Err(e)) = (purpose, requires) {
            failures.0.push(e);
        }
        return Err(failures);
    };
    let mods = resolved
        .into_iter()
        .map(|(id, module)| LaunchMod {
            entry: module
                .entry
                .strip_prefix(&module.dir)
                .expect("a mod's entry is inside its directory")
                .to_path_buf(),
            id,
            name: None,
            version: module.version,
            dir: module.dir,
            config: None,
        })
        .collect();
    let list = ModList { scenes: None, mods };
    list.validate()
        .map_err(|e| Failure::new("invalid-mod", e))?;
    Ok(ProjectMods {
        list,
        configs,
        scenes,
        requires,
    })
}

/// All `mods` of a project, each with the id that runtimes get.
pub fn with_ids(mods: Vec<ResolvedMod>) -> Vec<(String, ResolvedMod)> {
    let names = mods.iter().map(|m| (m.alias.as_deref(), &*m.name));
    let ids = rune_manifest::mod_ids(names);
    ids.into_iter().zip(mods).collect()
}

/// Name of the mod list in a project's run directory.
const MOD_LIST_FILE_NAME: &str = "mods.toml";

/// Directory of the configs in a project's run directory, called `<id>.json`.
const CONFIG_DIR: &str = "config";

/// Name of the file of all scenes in a project's run directory.
const SCENES_FILE_NAME: &str = "scenes.json";

/// Writes the list of `mods`, their configs and the scenes, for the project in `project_dir` (absolute), and
/// returns the path of the list: a fixed path per project under the Rune home (see [`run_dir`]),
/// overwritten on every run and kept afterwards. Nothing is written in the project directory,
/// which may be read-only (an unpacked rpak), and nothing piles up when `rune` is stopped.
pub fn write_list(mods: ProjectMods, project_dir: &Path) -> Result<PathBuf, String> {
    let home = scribe::RuneHome::from_env().map_err(|e| e.to_string())?;
    write_to(mods, &run_dir(&home, project_dir))
}

fn write_to(mods: ProjectMods, dir: &Path) -> Result<PathBuf, String> {
    let ProjectMods {
        mut list,
        configs,
        scenes,
        requires: _,
    } = mods;
    let config_dir = dir.join(CONFIG_DIR);
    if !configs.is_empty() {
        std::fs::create_dir_all(&config_dir)
            .map_err(|e| format!("{}: {e}", config_dir.display()))?;
    }
    for module in &mut list.mods {
        // Runtimes that know no configs refuse a list with one, so only mods that take one have it.
        let Some(config) = configs.get(&module.id) else {
            continue;
        };
        let path = config_dir.join(format!("{}.json", module.id));
        rune_toolchain::write_atomic(&path, config.value.to_string().as_bytes())
            .map_err(|e| format!("{}: {e}", path.display()))?;
        module.name = Some(config.name.clone());
        module.config = Some(path);
    }
    // As with configs, runtimes that know no scenes refuse a list with them.
    if let Some(scenes) = scenes {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let path = dir.join(SCENES_FILE_NAME);
        rune_toolchain::write_atomic(&path, scenes.to_string().as_bytes())
            .map_err(|e| format!("{}: {e}", path.display()))?;
        list.scenes = Some(path);
    }
    let path = dir.join(MOD_LIST_FILE_NAME);
    list.write(&path).map_err(|e| e.to_string())?;
    Ok(path)
}

/// The directory where `rune run` keeps what it gave the runtime for the project in
/// `project_dir`: `<home>/cache/runs/<hash>`, the hash being of the project's absolute path.
pub fn run_dir(home: &scribe::RuneHome, project_dir: &Path) -> PathBuf {
    let digest = Sha256::digest(project_dir.as_os_str().as_encoded_bytes());
    let hash: String = digest[..8].iter().map(|b| format!("{b:02x}")).collect();
    home.runs_dir().join(hash)
}

#[cfg(test)]
mod tests {
    use super::*;
    use semver::Version;

    #[test]
    fn each_project_has_its_own_run_dir() {
        let home = scribe::RuneHome::new(std::env::temp_dir().join("home"));
        let a = std::env::temp_dir().join("games").join("a");
        let b = std::env::temp_dir().join("games").join("b");
        assert_eq!(run_dir(&home, &a), run_dir(&home, &a));
        assert_ne!(run_dir(&home, &a), run_dir(&home, &b));
        assert!(run_dir(&home, &a).starts_with(home.runs_dir()));
    }

    #[test]
    fn only_mods_that_take_a_config_are_listed_with_one() {
        let temp = tempfile::tempdir().unwrap();
        let module = |id: &str| LaunchMod {
            id: id.to_owned(),
            name: None,
            version: Version::new(1, 0, 0),
            dir: temp.path().join(id),
            entry: "mod.wasm".into(),
            config: None,
        };
        let config = |speed: u32| ProjectMods {
            requires: Ok(Requires::default()),
            list: ModList {
                scenes: None,
                mods: vec![module("plain"), module("ui")],
            },
            scenes: None,
            configs: BTreeMap::from([(
                "ui".to_owned(),
                Config {
                    name: "@alice/ui".to_owned(),
                    value: serde_json::json!({ "speed": speed }),
                },
            )]),
        };
        let dir = temp.path().join("run");
        for speed in [1, 2] {
            let path = write_to(config(speed), &dir).unwrap();
            let list = ModList::read(&path).unwrap();
            assert_eq!(list.mods[0], module("plain"));
            assert_eq!(list.mods[1].name.as_deref(), Some("@alice/ui"));
            let json = std::fs::read_to_string(list.mods[1].config.as_ref().unwrap()).unwrap();
            assert_eq!(json, format!("{{\"speed\":{speed}}}"));
            assert_eq!(list.scenes, None);
        }
    }

    #[test]
    fn scenes_are_given_to_the_runtime_without_any_mod_too() {
        let temp = tempfile::tempdir().unwrap();
        let mods = ProjectMods {
            list: ModList::default(),
            configs: BTreeMap::new(),
            scenes: Some(serde_json::json!({ "main": [{}] })),
            requires: Ok(Requires::default()),
        };
        assert!(!mods.is_empty());
        let list = ModList::read(&write_to(mods, &temp.path().join("run")).unwrap()).unwrap();
        let json = std::fs::read_to_string(list.scenes.unwrap()).unwrap();
        assert_eq!(json, r#"{"main":[{}]}"#);
    }
}
