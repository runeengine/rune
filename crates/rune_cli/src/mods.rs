//! Resolving a project's mods in the front, and handing them to the runtime as the contract's
//! mod list (see "Resolving mods" in `docs/design/toolchains.md`): runtimes never read
//! `rune.lock`, so its format can change with the front alone.

use rune_manifest::{LOCK_FILE_NAME, Lockfile, Manifest};
use rune_toolchain::{LaunchMod, ModList};
use scribe::ResolvedMod;
use semver::VersionReq;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// The mods of the project in `project_dir`: as `rune.lock` pins them, from the project and
/// the mod store, each fitting the project's Rune requirement.
///
/// Unless `offline`, mods missing from the store are downloaded first, as `scribe install`
/// does: locked ones from the registry `rune.lock` names, new ones from [`REGISTRY_ENV`]'s
/// (see [`scribe::install`]). Nothing is fetched when the store has them all. `rune.lock` is
/// then written if it changed; a project that cannot be written to (such as an unpacked rpak)
/// still runs.
///
/// [`REGISTRY_ENV`]: scribe::cli::REGISTRY_ENV
pub fn resolve(project_dir: &Path, offline: bool) -> Result<ModList, String> {
    let manifest = Manifest::from_project_dir(project_dir).map_err(|e| e.to_string())?;
    if manifest.mods.is_empty() {
        return Ok(ModList::default());
    }
    let store = scribe::RuneHome::from_env()
        .map_err(|e| e.to_string())?
        .mod_store();
    let lock = Lockfile::from_project_dir(project_dir).map_err(|e| e.to_string())?;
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
            && let Err(e) = installed.lockfile.write_to_project_dir(project_dir)
        {
            eprintln!("warning: could not update {LOCK_FILE_NAME}: {e}");
        }
        Some(installed.lockfile)
    };
    let resolved =
        scribe::resolve(&manifest, project_dir, &store, lock.as_ref()).map_err(unresolved_hint)?;
    list(manifest.project.rune.as_ref(), resolved)
}

/// The mod list of `resolved`, the mods of a project with `requirement`, if all of them fit it.
pub fn list(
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
    let mods = resolved
        .into_iter()
        .map(|module| LaunchMod {
            entry: module
                .entry
                .strip_prefix(&module.dir)
                .expect("a mod's entry is inside its directory")
                .to_path_buf(),
            id: module.name,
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
