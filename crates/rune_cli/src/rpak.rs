//! Running an rpak: it is unpacked once under the Rune home, by the hash of the archive, and then
//! run as a project directory whose mods are those it bundles.

use rpak::{ARCHIVE_EXTENSION, Limits, MODS_DIR, Package};
use rune_manifest::Manifest;
use rune_toolchain::ModList;
use scribe::{ModOrigin, ResolvedMod};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// Whether `path` is named as an rpak.
pub fn is_rpak(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case(ARCHIVE_EXTENSION))
}

/// Unpacks the rpak at `path`, checking it, unless it already is, and returns its directory.
pub fn unpack(path: &Path) -> Result<PathBuf, String> {
    let archive =
        std::fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let hash: String = Sha256::digest(&archive)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let rpaks = scribe::RuneHome::from_env()
        .map_err(|e| e.to_string())?
        .rpaks_dir();
    let dir = rpaks.join(&hash);
    if dir.is_dir() {
        return Ok(dir);
    }

    let package = Package::from_archive(&archive, Limits::default())
        .map_err(|e| format!("{}: {e}", path.display()))?;
    // Under another name first, so that a directory by its hash always has everything.
    let staging = rpaks.join(format!(".{hash}-{}", std::process::id()));
    let unpacked = package
        .unpack(&staging)
        .map_err(|e| e.to_string())
        .and_then(|()| match std::fs::rename(&staging, &dir) {
            // Another `rune` was faster.
            Err(_) if dir.is_dir() => Ok(()),
            renamed => renamed.map_err(|e| format!("cannot create {}: {e}", dir.display())),
        });
    // Gone already, unless something went wrong.
    let _ = std::fs::remove_dir_all(&staging);
    unpacked.map(|()| dir)
}

/// The mods the rpak unpacked in `dir` bundles, each fitting its Rune requirement. Neither the
/// mod store nor a registry is used, nor the `path` a mod had where the rpak was made.
pub fn mods(dir: &Path) -> Result<ModList, String> {
    let manifest = Manifest::from_project_dir(dir).map_err(|e| e.to_string())?;
    let mods = manifest
        .mods
        .keys()
        .map(|name| {
            let dir = dir.join(MODS_DIR).join(name);
            let package = rmod::Package::from_mod_dir(&dir).map_err(|e| e.to_string())?;
            let manifest = package.manifest();
            Ok(ResolvedMod {
                name: name.clone(),
                version: manifest.module.version.clone(),
                origin: ModOrigin::Path,
                entry: dir.join(&manifest.module.entry),
                dir,
                locked: None,
                rune_compat: manifest.compat.rune.clone(),
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    crate::mods::list(manifest.project.rune.as_ref(), mods)
}
