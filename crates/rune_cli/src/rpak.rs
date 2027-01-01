//! Making an rpak of a project, looking into one, and running one: it is unpacked once under the
//! Rune home, by the hash of the archive, and then run as a project directory whose mods are those
//! it bundles.

use crate::config::Purpose;
use crate::mods::Build;
use crate::mods::ProjectMods;
use crate::size;
use rmod::Compat;
use rpak::{ARCHIVE_EXTENSION, ASSETS_DIR, DEPENDENCIES_DIR, Excluded, Limits, MODS_DIR, Package};
use rpak_site::Settings;
use rune_manifest::{
    Features, MANIFEST_FILE_NAME, PROJECT_FILES, RUNTIME_NAME, Scene, required_features,
    rune_versions, scene_features,
};
use rune_toolchain::ModList;
use scribe::{ModOrigin, ResolvedMod};
use semver::Version;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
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
    let for_html = crate::html::is_for(&project_dir);
    let mods = if for_html {
        crate::html::check_to_pack(&project_dir)?;
        Vec::new()
    } else {
        let mods = crate::mods::resolve(&project_dir, offline, build, Purpose::Pack)?.list;
        packages(&project_dir, mods)?
    };
    let (package, excluded) =
        Package::from_project_dir(&project_dir, PROJECT_FILES, mods).map_err(|e| e.to_string())?;
    let archive = package.to_archive();
    // As `rune run` will: it may be too large.
    Package::from_archive(&archive, Limits::default()).map_err(|e| e.to_string())?;

    let manifest = package.manifest();
    let project = &manifest.project;
    if !for_html
        && rune_manifest::project_versions(manifest)
            .map_err(|e| e.to_string())?
            .is_none()
    {
        eprintln!(
            "warning: {MANIFEST_FILE_NAME} does not say which Rune versions the project works \
             with (`rune` in [compat]), so the rpak may be run with any"
        );
    }
    let runtimes = manifest.compat.runtimes().map(|(name, _)| name);
    let others: Vec<&str> = runtimes
        .filter(|name| ![RUNTIME_NAME, rpak_site::RUNTIME_NAME].contains(name))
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

/// The mods in `list`, of the project in `project_dir`, as [`Package::new`] takes them.
fn packages(
    project_dir: &Path,
    list: ModList,
) -> Result<Vec<(Option<String>, rmod::Package)>, String> {
    let declared = rune_manifest::read_manifest(project_dir)
        .map_err(|e| e.to_string())?
        .mods;
    let mods = list.mods.into_iter().map(|module| {
        let package = rmod::Package::from_mod_dir(module.dir).map_err(|e| e.to_string())?;
        // The ids of the others differ from all aliases.
        Ok((
            Some(module.id).filter(|id| declared.contains_key(id)),
            package,
        ))
    });
    mods.collect()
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

/// Whether a web export says that it connects to other sites, by the `files` of its rpak.
fn goes_online(files: &BTreeMap<String, &[u8]>) -> &'static str {
    let settings = files
        .get(rpak::MANIFEST_NAME)
        .and_then(|toml| std::str::from_utf8(toml).ok())
        .and_then(|toml| Settings::from_manifest(toml).ok());
    match settings {
        Some(settings) if settings.network => "yes",
        Some(_) => "no",
        None => "unknown (its settings cannot be read)",
    }
}

/// What the project in `package` requires of Rune: all that its mods, those that other mods depend on included, and
/// its scenes do. With it, how many mods do not say what they require.
///
/// Fails if a mod requires what this `rune` does not know.
fn features(package: &Package) -> Result<(Features, usize), String> {
    let mut all = Features::default();
    let mut silent = 0;
    for (_, module) in package.mods() {
        let info = module.manifest();
        match required_features(&info.runtime) {
            Ok(Some(required)) => all.add(&required),
            Ok(None) => silent += 1,
            Err(e) => return Err(format!("{}: {e}", info.module.name)),
        }
    }
    for (name, text) in package.scenes() {
        // It was checked with the package.
        let scene = Scene::parse(text).map_err(|e| format!("scene `{name}`: {}", e.join("; ")))?;
        all.add(&scene_features(&scene));
    }
    Ok((all, silent))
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
    if manifest.compat.is_empty() {
        lines.push(format!("rune:    {}", rune(&manifest.compat)));
    }
    for (runtime, versions) in manifest.compat.runtimes() {
        lines.push(format!("{:<8} {versions}", format!("{runtime}:")));
        if runtime == rpak_site::RUNTIME_NAME {
            lines.push(format!("online:  {}", goes_online(&contents)));
        }
    }
    lines.push(format!(
        "size:    {}, {} unpacked",
        size(archive.len() as u64),
        size(total(""))
    ));
    lines.push(format!("sha256:  {hash}"));

    if rune_versions(&manifest.compat).is_ok() {
        lines.push(match features(&package) {
            Ok((all, 0)) => format!("needs:   {all}"),
            Ok((all, 1)) => format!("needs:   {all} (1 mod does not say what it needs)"),
            Ok((all, n)) => format!("needs:   {all} ({n} mods do not say what they need)"),
            Err(e) => format!("needs:   unknown ({})", printable(&e)),
        });
    }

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
        let called = match alias {
            Some(alias) if alias != name => format!("{alias}: {name}"),
            Some(_) => name.clone(),
            None => format!("{name} (needed by another mod)"),
        };
        let needs = match required_features(&info.runtime) {
            Ok(Some(required)) => required.to_string(),
            Ok(None) => "not declared".to_owned(),
            Err(_) => "unknown".to_owned(),
        };
        lines.push(format!(
            "  {called} {}  {}  {source}  rune: {}  needs: {needs}",
            info.module.version,
            size(module.entry().len() as u64),
            rune(&info.compat)
        ));
    }

    let scenes: Vec<_> = package.scenes().keys().map(String::as_str).collect();
    if !scenes.is_empty() {
        lines.push(format!("scenes:  {}", scenes.join(", ")));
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
pub fn mods(dir: &Path, purpose: Purpose) -> Result<ProjectMods, String> {
    let manifest = rune_manifest::read_manifest(dir).map_err(|e| e.to_string())?;
    let requirement = rune_manifest::project_versions(&manifest).map_err(|e| e.to_string())?;
    let mut mods = Vec::new();
    let mut left = Vec::new();
    for alias in manifest.mods.keys() {
        let (module, dependencies) = bundled(Some(alias), dir.join(MODS_DIR).join(alias))?;
        mods.push(module);
        left.extend(dependencies);
    }
    // All mods that these depend on, which were there when the rpak was unpacked.
    while let Some(name) = left.pop() {
        if !mods.iter().any(|module| module.name == name) {
            let (module, dependencies) = bundled(None, dir.join(DEPENDENCIES_DIR).join(name))?;
            mods.push(module);
            left.extend(dependencies);
        }
    }
    mods[manifest.mods.len()..].sort_by(|a, b| a.name.cmp(&b.name));
    crate::mods::list(dir, requirement, mods, purpose)
}

/// The mod in `dir` of an unpacked rpak, and the names of those it depends on.
fn bundled(alias: Option<&str>, dir: PathBuf) -> Result<(ResolvedMod, Vec<String>), String> {
    let package = rmod::Package::from_mod_dir(&dir).map_err(|e| e.to_string())?;
    let manifest = package.manifest();
    let module = ResolvedMod {
        alias: alias.map(str::to_owned),
        name: manifest.module.name.clone(),
        version: manifest.module.version.clone(),
        origin: ModOrigin::Path,
        entry: dir.join(&manifest.module.entry),
        config_schema: manifest.config.as_ref().map(|c| dir.join(&c.schema)),
        dir,
        locked: None,
        compat: manifest.compat.clone(),
        runtime: manifest.runtime.clone(),
    };
    Ok((module, manifest.dependencies.keys().cloned().collect()))
}
