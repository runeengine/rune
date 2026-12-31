//! Resolving a project's mods in the front, and handing them to the runtime as the contract's
//! mod list (see "Resolving mods" in `docs/design/toolchains.md`): runtimes never read
//! `rune.lock`, so its format can change with the front alone.

use rune_manifest::{LOCK_FILE_NAME, Manifest};
use rune_toolchain::{LaunchMod, ModList};
use scribe::ResolvedMod;
use semver::VersionReq;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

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
pub fn resolve(project_dir: &Path, offline: bool, build: Build) -> Result<ModList, String> {
    let manifest = rune_manifest::read_manifest(project_dir).map_err(|e| e.to_string())?;
    let requirement = rune_manifest::project_versions(&manifest).map_err(|e| e.to_string())?;
    if manifest.mods.is_empty() {
        return list(project_dir, requirement.as_ref(), Vec::new());
    }
    let store = scribe::RuneHome::from_env()
        .map_err(|e| e.to_string())?
        .mod_store();
    let lock = rune_manifest::read_lockfile(project_dir).map_err(|e| e.to_string())?;
    let registry = std::env::var(scribe::cli::REGISTRY_ENV)
        .ok()
        .filter(|url| !url.trim().is_empty());
    let unresolved_hint = |e: scribe::Error| match e {
        scribe::Error::Unresolved(_) if offline => format!(
            "{e}\nrun without --offline (and RUNE_OFFLINE) to download missing mods, or \
             `rune scribe install`"
        ),
        scribe::Error::Unresolved(_) if registry.is_none() => format!(
            "{e}\nset {} to the registry to download missing mods from",
            scribe::cli::REGISTRY_ENV
        ),
        e => e.to_string(),
    };

    let lock = if offline {
        lock
    } else {
        let installed = scribe::install(
            &manifest,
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
        build_mods(&manifest, project_dir, offline, build)?;
    }
    let resolved =
        scribe::resolve(&manifest, project_dir, &store, lock.as_ref()).map_err(unresolved_hint)?;
    list(project_dir, requirement.as_ref(), resolved)
}

/// Builds the mods that `manifest`, of the project in `project_dir`, names by `path`, but those
/// without a `Cargo.toml`. Cargo sees by itself which have changed.
fn build_mods(
    manifest: &Manifest,
    project_dir: &Path,
    offline: bool,
    build: Build,
) -> Result<(), String> {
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
                return Err(format!(
                    "{e}\nto use the component that is there, which may be outdated, pass \
                     --no-build"
                ));
            }
            e => return Err(e.to_string()),
        }
    }
    Ok(())
}

/// The mod list of `resolved`, the mods of the project in `project_dir` with `requirement`, if all
/// of them fit it, and the project's configs fit them.
pub fn list(
    project_dir: &Path,
    requirement: Option<&VersionReq>,
    resolved: Vec<ResolvedMod>,
) -> Result<ModList, String> {
    let incompatible = scribe::incompatible_mods(requirement, &resolved);
    if !incompatible.is_empty() {
        return Err(scribe::Error::Incompatible {
            requirement: requirement.cloned(),
            mods: incompatible,
        }
        .to_string());
    }
    crate::config::check(project_dir, &resolved)?;
    let mods = resolved
        .into_iter()
        .map(|module| LaunchMod {
            entry: module
                .entry
                .strip_prefix(&module.dir)
                .expect("a mod's entry is inside its directory")
                .to_path_buf(),
            id: module.alias,
            version: module.version,
            dir: module.dir,
        })
        .collect();
    let list = ModList { mods };
    list.validate()?;
    Ok(list)
}

/// Name of the mod list in a project's run directory.
const MOD_LIST_FILE_NAME: &str = "mods.toml";

/// Writes `list` for the project in `project_dir` (absolute) and returns its path: a fixed
/// path per project under the Rune home (see [`run_dir`]), overwritten on every run and kept
/// afterwards. Nothing is written in the project directory, which may be read-only (an
/// unpacked rpak), and nothing piles up when `rune` is stopped.
pub fn write_list(list: &ModList, project_dir: &Path) -> Result<PathBuf, String> {
    let home = scribe::RuneHome::from_env().map_err(|e| e.to_string())?;
    let path = run_dir(&home, project_dir).join(MOD_LIST_FILE_NAME);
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

    #[test]
    fn each_project_has_its_own_run_dir() {
        let home = scribe::RuneHome::new(std::env::temp_dir().join("home"));
        let a = std::env::temp_dir().join("games").join("a");
        let b = std::env::temp_dir().join("games").join("b");
        assert_eq!(run_dir(&home, &a), run_dir(&home, &a));
        assert_ne!(run_dir(&home, &a), run_dir(&home, &b));
        assert!(run_dir(&home, &a).starts_with(home.runs_dir()));
    }
}
