//! Making an rpak of a project, looking into one, and running one: it is unpacked once under the
//! Rune home, by the hash of the archive, and then run as a project directory whose mods are those
//! it bundles.

use crate::mods::Build;
use crate::size;
use rmod::Compat;
use rpak::{ARCHIVE_EXTENSION, ASSETS_DIR, Excluded, Limits, MODS_DIR, Package, ProjectFiles};
use rune_manifest::{LOCK_FILE_NAME, MANIFEST_FILE_NAME, Manifest, RUNTIME_NAME, rune_versions};
use rune_toolchain::ModList;
use scribe::{ModOrigin, ResolvedMod};
use semver::Version;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// What Rune calls the files of the format in a project directory.
const PROJECT_FILES: ProjectFiles<'_> = ProjectFiles {
    manifest: MANIFEST_FILE_NAME,
    lock: LOCK_FILE_NAME,
};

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
pub fn pack(
    project_dir: &Path,
    output: Option<&Path>,
    offline: bool,
    build: Build,
) -> Result<Packed, String> {
    if let Some(output) = output.filter(|output| !is_rpak(output)) {
        return Err(format!(
            "{} does not end in .{ARCHIVE_EXTENSION}, which `rune run` knows rpaks by",
            output.display()
        ));
    }
    let project_dir = std::path::absolute(project_dir)
        .map_err(|e| format!("invalid path {}: {e}", project_dir.display()))?;
    let offline = offline || crate::pick::offline_from_env();
    let mods = crate::mods::resolve(&project_dir, offline, build)?
        .mods
        .into_iter()
        .map(|module| Ok((module.id, rmod::Package::from_mod_dir(module.dir)?)))
        .collect::<Result<Vec<_>, rmod::Error>>()
        .map_err(|e| e.to_string())?;
    let (package, excluded) =
        Package::from_project_dir(&project_dir, PROJECT_FILES, mods).map_err(|e| e.to_string())?;
    let archive = package.to_archive();
    // As `rune run` will: it may be too large.
    Package::from_archive(&archive, Limits::default()).map_err(|e| e.to_string())?;

    let manifest = package.manifest();
    let project = &manifest.project;
    if manifest.rune().map_err(|e| e.to_string())?.is_none() {
        eprintln!(
            "warning: {MANIFEST_FILE_NAME} does not say which Rune versions the project works \
             with (`rune` in [compat]), so the rpak may be run with any"
        );
    }
    let others: Vec<&str> = manifest
        .compat
        .runtimes()
        .filter(|name| *name != RUNTIME_NAME)
        .collect();
    if !others.is_empty() {
        eprintln!(
            "warning: [compat] in {MANIFEST_FILE_NAME} has runtimes that `rune` knows nothing of, \
             so check how they are spelled: `{}`",
            others.join("`, `")
        );
    }
    let output = match output {
        Some(output) => output.to_path_buf(),
        None => default_name(&project.name, &project.version).into(),
    };
    std::fs::write(&output, &archive)
        .map_err(|e| format!("cannot write {}: {e}", output.display()))?;
    Ok(Packed {
        path: output,
        size: archive.len() as u64,
        excluded,
    })
}

/// The file name of an rpak: `my_game-0.1.0.rpak`, or `alice-my_game-0.1.0.rpak` for a project in a
/// scope.
fn default_name(project: &str, version: &Version) -> String {
    let name = match rmod::split_scope(project) {
        (Some(scope), bare) => format!("{scope}-{bare}"),
        (None, bare) => bare.to_owned(),
    };
    format!("{name}-{version}.{ARCHIVE_EXTENSION}")
}

/// The archive at `path`, and its SHA-256.
fn read(path: &Path) -> Result<(Vec<u8>, String), String> {
    let archive =
        std::fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let hash = Sha256::digest(&archive)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    Ok((archive, hash))
}

/// The rpak that `archive`, read from `path`, is.
fn check(path: &Path, archive: &[u8]) -> Result<Package, String> {
    Package::from_archive(archive, Limits::default())
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// `text` from an rpak on one line. Whoever made the rpak wrote it: it is not to be read as
/// commands by a terminal.
pub fn printable(text: &str) -> String {
    text.trim().replace(char::is_control, "?")
}

/// Describes the rpak at `path`, and every file in it if `files`. It is checked as `rune run`
/// does, but neither unpacked nor run.
pub fn inspect(path: &Path, files: bool) -> Result<String, String> {
    let (archive, hash) = read(path)?;
    let package = check(path, &archive)?;
    let manifest = package.manifest();
    let project = &manifest.project;
    let contents = package.files();
    let total = |prefix: &str| {
        let sizes = contents.iter().filter(|(path, _)| path.starts_with(prefix));
        sizes.map(|(_, data)| data.len() as u64).sum::<u64>()
    };
    let rune = |compat: &Compat| match rune_versions(compat) {
        Ok(Some(requirement)) => requirement.to_string(),
        Ok(None) => "any version (none is declared)".to_owned(),
        Err(e) => e.to_string(),
    };

    let mut lines = vec![format!("{} {}", printable(&project.name), project.version)];
    if let Some(title) = &project.title {
        lines.push(format!("title:   {}", printable(title)));
    }
    if let Some(description) = &project.description {
        lines.push(printable(description));
    }
    lines.push(format!("rune:    {}", rune(&manifest.compat)));
    lines.push(format!(
        "size:    {}, {} unpacked",
        size(archive.len() as u64),
        size(total(""))
    ));
    lines.push(format!("sha256:  {hash}"));

    let lock = package.lock();
    lines.push(format!("mods:    {}", package.mods().count()));
    for (alias, module) in package.mods() {
        let info = module.manifest();
        let name = &info.module.name;
        // The lockfile's word: the files are checked against it, where they came from cannot be.
        let source = match lock.and_then(|lock| lock.get(name)) {
            Some(locked) => printable(&locked.source.to_string()),
            None => "not locked".to_owned(),
        };
        let called = if alias == name {
            name.clone()
        } else {
            format!("{alias}: {name}")
        };
        lines.push(format!(
            "  {called} {}  {}  {source}  rune: {}",
            info.module.version,
            size(module.entry().len() as u64),
            rune(&info.compat)
        ));
    }

    let assets = format!("{ASSETS_DIR}/");
    let count = contents.keys().filter(|path| path.starts_with(&assets));
    lines.push(format!(
        "assets:  {} ({})",
        count.count(),
        size(total(&assets))
    ));
    if files {
        lines.push("files:".to_owned());
        for (path, data) in &contents {
            lines.push(format!(
                "  {}  {}",
                printable(path),
                size(data.len() as u64)
            ));
        }
    }
    Ok(lines.join("\n"))
}

/// Unpacks the rpak at `path`, checking it, unless it already is, and returns its directory.
pub fn unpack(path: &Path) -> Result<PathBuf, String> {
    let (archive, hash) = read(path)?;
    let rpaks = scribe::RuneHome::from_env()
        .map_err(|e| e.to_string())?
        .rpaks_dir();
    let dir = rpaks.join(&hash);
    if dir.is_dir() {
        return Ok(dir);
    }

    let package = check(path, &archive)?;
    // Under another name first, so that a directory by its hash always has everything.
    let staging = rpaks.join(format!(".{hash}-{}", std::process::id()));
    let unpacked = package
        .unpack(&staging, PROJECT_FILES)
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
    let requirement = manifest.rune().map_err(|e| e.to_string())?;
    let mods = manifest
        .mods
        .keys()
        .map(|alias| {
            let dir = dir.join(MODS_DIR).join(alias);
            let package = rmod::Package::from_mod_dir(&dir).map_err(|e| e.to_string())?;
            let manifest = package.manifest();
            Ok(ResolvedMod {
                alias: alias.clone(),
                name: manifest.module.name.clone(),
                version: manifest.module.version.clone(),
                origin: ModOrigin::Path,
                entry: dir.join(&manifest.module.entry),
                config_schema: manifest.config.as_ref().map(|c| dir.join(&c.schema)),
                dir,
                locked: None,
                compat: manifest.compat.clone(),
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    crate::mods::list(dir, requirement.as_ref(), mods)
}
