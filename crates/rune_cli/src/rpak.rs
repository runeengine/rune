//! Making an rpak of a project, and running one: it is unpacked once under the Rune home, by the hash of the archive, and then
//! run as a project directory whose mods are those it bundles.

use rpak::{ARCHIVE_EXTENSION, Excluded, Limits, MODS_DIR, Package};
use rune_manifest::{MANIFEST_FILE_NAME, Manifest};
use rune_toolchain::ModList;
use scribe::{ModOrigin, ResolvedMod};
use semver::Version;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// Whether `path` is named as an rpak.
pub fn is_rpak(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case(ARCHIVE_EXTENSION))
}

/// An rpak that was made.
pub struct Packed {
    pub path: PathBuf,
    pub size: u64,
    /// The assets left out of it.
    pub excluded: Vec<Excluded>,
}

/// Packs the project in `project_dir`, with its mods resolved as `rune run` does, into the file
/// `output`: by default, named after the project and its version, in the current directory.
pub fn pack(project_dir: &Path, output: Option<&Path>, offline: bool) -> Result<Packed, String> {
    if let Some(output) = output.filter(|output| !is_rpak(output)) {
        return Err(format!(
            "{} does not end in .{ARCHIVE_EXTENSION}, which `rune run` knows rpaks by",
            output.display()
        ));
    }
    let project_dir = std::path::absolute(project_dir)
        .map_err(|e| format!("invalid path {}: {e}", project_dir.display()))?;
    let offline = offline || crate::pick::offline_from_env();
    let mods = crate::mods::resolve(&project_dir, offline)?
        .mods
        .into_iter()
        .map(|module| rmod::Package::from_mod_dir(module.dir))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    let (package, excluded) =
        Package::from_project_dir(&project_dir, mods).map_err(|e| e.to_string())?;
    let archive = package.to_archive();
    // As `rune run` will: it may be too large.
    Package::from_archive(&archive, Limits::default()).map_err(|e| e.to_string())?;

    let project = &package.manifest().project;
    if project.rune.is_none() {
        eprintln!(
            "warning: {MANIFEST_FILE_NAME} does not say which Rune versions the project works \
             with (`rune` in [project]), so the rpak may be run with any"
        );
    }
    let output = match output {
        Some(output) => output.to_path_buf(),
        None => default_name(&project.name, &project.version)?.into(),
    };
    std::fs::write(&output, &archive)
        .map_err(|e| format!("cannot write {}: {e}", output.display()))?;
    Ok(Packed {
        path: output,
        size: archive.len() as u64,
        excluded,
    })
}

/// The file name of an rpak. Project names can have any character, file names cannot.
fn default_name(project: &str, version: &Version) -> Result<String, String> {
    if project.contains(|c: char| c.is_control() || r#"/\:*?"<>|"#.contains(c)) {
        return Err(format!(
            "the project's name, `{project}`, cannot be part of a file name: name the rpak with \
             --output"
        ));
    }
    Ok(format!("{project}-{version}.{ARCHIVE_EXTENSION}"))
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
