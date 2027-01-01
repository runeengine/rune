//! Making an rpak of a project, looking into one, and running one: it is unpacked once under the
//! Rune home, by the hash of the archive, and then run as a project directory whose mods are those
//! it bundles.

use crate::config::Purpose;
use crate::failures::Failures;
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
use scribe::output::Failure;
use scribe::{ModOrigin, ResolvedMod};
use semver::Version;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fmt;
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
fn read(path: &Path) -> Result<(Vec<u8>, String), Failure> {
    let archive = std::fs::read(path)
        .map_err(|e| Failure::new("io", format!("cannot read {}: {e}", path.display())))?;
    let hash = Sha256::digest(&archive)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    Ok((archive, hash))
}

/// The rpak that `archive`, read from `path`, is.
fn check(path: &Path, archive: &[u8]) -> Result<Package, Failure> {
    Package::from_archive(archive, Limits::default())
        .map_err(|e| Failure::new("invalid-rpak", format!("{}: {e}", path.display())))
}

/// `text` from an rpak on one line. Whoever made the rpak wrote it: it is not to be read as
/// commands by a terminal.
pub fn printable(text: &str) -> String {
    text.trim().replace(char::is_control, "?")
}

/// Whether a web export says that it connects to other sites, by the `files` of its rpak.
///
/// `None` if its settings cannot be read.
fn goes_online(files: &BTreeMap<String, &[u8]>) -> Option<bool> {
    let settings = files
        .get(rpak::MANIFEST_NAME)
        .and_then(|toml| std::str::from_utf8(toml).ok())
        .and_then(|toml| Settings::from_manifest(toml).ok());
    settings.map(|settings| settings.network)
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

/// What is in an rpak. All text of whoever made it is [`printable`].
#[derive(Serialize)]
pub struct Inspected {
    name: String,
    version: Version,
    title: Option<String>,
    description: Option<String>,
    runtimes: Vec<Runtime>,
    /// Of the archive, and of all files in it.
    size: u64,
    unpacked_size: u64,
    sha256: String,
    /// What it requires of Rune; `None` if it is not for Rune, or not known.
    needs: Option<String>,
    /// Why that is not known.
    needs_unknown: Option<String>,
    /// How many mods do not say what they need.
    silent_mods: usize,
    mods: Vec<InspectedMod>,
    scenes: Vec<String>,
    assets: usize,
    assets_size: u64,
    /// All files, when asked for.
    files: Option<Vec<InspectedFile>>,
    /// Which versions of Rune it works with, for people.
    #[serde(skip)]
    rune: String,
    #[serde(skip)]
    is_for_rune: bool,
}

/// A runtime that the project works with.
#[derive(Serialize)]
struct Runtime {
    name: String,
    versions: String,
    /// Whether the game says that it connects to other sites; only web exports do.
    online: Option<bool>,
}

#[derive(Serialize)]
struct InspectedMod {
    /// What the project calls it; `None` if only other mods need it.
    alias: Option<String>,
    name: String,
    version: Version,
    size: u64,
    /// Where it came from, by the lockfile.
    source: Option<String>,
    rune: String,
    needs: String,
}

#[derive(Serialize)]
struct InspectedFile {
    path: String,
    size: u64,
}

/// Describes the rpak at `path`, and every file in it if `files`. It is checked as `rune run`
/// does, but neither unpacked nor run.
pub fn inspect(path: &Path, files: bool) -> Result<Inspected, Failure> {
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
    let runtimes = manifest.compat.runtimes().map(|(name, versions)| Runtime {
        name: name.to_owned(),
        versions: versions.to_string(),
        online: (name == rpak_site::RUNTIME_NAME)
            .then(|| goes_online(&contents))
            .flatten(),
    });
    let is_for_rune = rune_versions(&manifest.compat).is_ok();
    let (needs, needs_unknown, silent_mods) = match is_for_rune.then(|| features(&package)) {
        Some(Ok((all, silent))) => (Some(all.to_string()), None, silent),
        Some(Err(e)) => (None, Some(printable(&e)), 0),
        None => (None, None, 0),
    };
    let lock = package.lock();
    let mods = package.mods().map(|(alias, module)| {
        let info = module.manifest();
        let name = &info.module.name;
        InspectedMod {
            alias: alias.map(ToString::to_string),
            name: name.clone(),
            version: info.module.version.clone(),
            size: module.entry().len() as u64,
            // The lockfile's word: the files are checked against it, where they came from cannot be.
            source: lock
                .and_then(|lock| lock.get(name))
                .map(|locked| printable(&locked.source.to_string())),
            rune: rune(&info.compat),
            needs: match required_features(&info.runtime) {
                Ok(Some(required)) => required.to_string(),
                Ok(None) => "not declared".to_owned(),
                Err(_) => "unknown".to_owned(),
            },
        }
    });
    let assets = format!("{ASSETS_DIR}/");
    Ok(Inspected {
        name: printable(&project.name),
        version: project.version.clone(),
        title: project.title.as_deref().map(printable),
        description: project.description.as_deref().map(printable),
        runtimes: runtimes.collect(),
        size: archive.len() as u64,
        unpacked_size: total(""),
        sha256: hash,
        needs,
        needs_unknown,
        silent_mods,
        mods: mods.collect(),
        scenes: package.scenes().keys().cloned().collect(),
        assets: contents
            .keys()
            .filter(|path| path.starts_with(&assets))
            .count(),
        assets_size: total(&assets),
        files: files.then(|| {
            let files = contents.iter().map(|(path, data)| InspectedFile {
                path: printable(path),
                size: data.len() as u64,
            });
            files.collect()
        }),
        rune: rune(&manifest.compat),
        is_for_rune,
    })
}

/// For people.
impl fmt::Display for Inspected {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut lines = vec![format!("{} {}", self.name, self.version)];
        if let Some(title) = &self.title {
            lines.push(format!("title:   {title}"));
        }
        lines.extend(self.description.clone());
        if self.runtimes.is_empty() {
            lines.push(format!("rune:    {}", self.rune));
        }
        for runtime in &self.runtimes {
            let name = format!("{}:", runtime.name);
            lines.push(format!("{name:<8} {}", runtime.versions));
            if runtime.name == rpak_site::RUNTIME_NAME {
                let online = match runtime.online {
                    Some(true) => "yes",
                    Some(false) => "no",
                    None => "unknown (its settings cannot be read)",
                };
                lines.push(format!("online:  {online}"));
            }
        }
        lines.push(format!(
            "size:    {}, {} unpacked",
            size(self.size),
            size(self.unpacked_size)
        ));
        lines.push(format!("sha256:  {}", self.sha256));
        if self.is_for_rune {
            let needs = match (&self.needs, self.silent_mods) {
                (Some(all), 0) => all.clone(),
                (Some(all), 1) => format!("{all} (1 mod does not say what it needs)"),
                (Some(all), n) => format!("{all} ({n} mods do not say what they need)"),
                (None, _) => {
                    let why = self.needs_unknown.as_deref().unwrap_or_default();
                    format!("unknown ({why})")
                }
            };
            lines.push(format!("needs:   {needs}"));
        }
        lines.push(format!("mods:    {}", self.mods.len()));
        for module in &self.mods {
            let name = &module.name;
            let called = match &module.alias {
                Some(alias) if alias != name => format!("{alias}: {name}"),
                Some(_) => name.clone(),
                None => format!("{name} (needed by another mod)"),
            };
            lines.push(format!(
                "  {called} {}  {}  {}  rune: {}  needs: {}",
                module.version,
                size(module.size),
                module.source.as_deref().unwrap_or("not locked"),
                module.rune,
                module.needs
            ));
        }
        if !self.scenes.is_empty() {
            lines.push(format!("scenes:  {}", self.scenes.join(", ")));
        }
        lines.push(format!(
            "assets:  {} ({})",
            self.assets,
            size(self.assets_size)
        ));
        if let Some(files) = &self.files {
            lines.push("files:".to_owned());
            for file in files {
                lines.push(format!("  {}  {}", file.path, size(file.size)));
            }
        }
        f.write_str(&lines.join("\n"))
    }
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
pub fn mods(dir: &Path, purpose: Purpose) -> Result<ProjectMods, Failures> {
    let manifest = rune_manifest::read_manifest(dir)?;
    let requirement = rune_manifest::project_versions(&manifest)?;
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
fn bundled(alias: Option<&str>, dir: PathBuf) -> Result<(ResolvedMod, Vec<String>), Failure> {
    let package = rmod::Package::from_mod_dir(&dir).map_err(scribe::Error::Package)?;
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
