use flate2::Compression;
use flate2::write::GzEncoder;
use rpak::{Error, Limits, Package, ProjectFiles};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

/// What a runtime may call the files in its project directories.
const NAMES: ProjectFiles<'_> = ProjectFiles {
    manifest: "engine.toml",
    lock: "engine.lock",
};

const PROJECT: &str = r#"
[project]
name = "game"
version = "0.1.0"

[mods]
physics = "1.2"
ui = { path = "../anywhere/ui" }
"#;

fn module(name: &str, version: &str, extra: &str) -> rmod::Package {
    let toml = format!(
        "[mod]\nname = \"{name}\"\nversion = \"{version}\"\nentry = \"bin/{name}.wasm\"\n{extra}"
    );
    rmod::Package::new(toml, format!("{name} component").into_bytes()).unwrap()
}

/// `module`, under an alias that is its own name.
fn bundled(name: &str, version: &str, extra: &str) -> (Option<String>, rmod::Package) {
    (Some(name.to_owned()), module(name, version, extra))
}

fn mods() -> Vec<(Option<String>, rmod::Package)> {
    vec![
        bundled("ui", "0.1.0", "[dependencies]\nphysics = \"1\"\n"),
        bundled("physics", "1.2.3", ""),
    ]
}

fn assets() -> BTreeMap<String, Vec<u8>> {
    BTreeMap::from([("img/a.png".to_owned(), b"png".to_vec())])
}

fn package() -> Package {
    Package::new(PROJECT.to_owned(), None, mods(), assets()).unwrap()
}

fn lock(hash: rmod::ContentHash) -> String {
    format!(
        "version = 1\n[[mod]]\nname = \"physics\"\nversion = \"1.2.3\"\nsource = \"local\"\n\
         content_hash = \"{hash}\"\n"
    )
}

/// An archive of `files`, written as given, without the checks of `Package::new`.
fn raw_archive(files: &[(&str, tar::EntryType, &[u8])]) -> Vec<u8> {
    let mut tar = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::default()));
    for (path, kind, data) in files {
        let mut header = tar::Header::new_gnu();
        header.as_old_mut().name[..path.len()].copy_from_slice(path.as_bytes());
        header.set_entry_type(*kind);
        header.set_size(data.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        tar.append(&header, *data).unwrap();
    }
    tar.into_inner().unwrap().finish().unwrap()
}

/// The error of reading the archive of `package()` with `extra` files added to it.
fn error_with(extra: &[(&str, tar::EntryType, &[u8])]) -> String {
    let package = package();
    let files = package.files();
    let mut all: Vec<_> = files
        .iter()
        .map(|(path, data)| (path.as_str(), tar::EntryType::Regular, *data))
        .collect();
    all.extend_from_slice(extra);
    Package::from_archive(&raw_archive(&all), Limits::default())
        .unwrap_err()
        .to_string()
}

#[test]
fn round_trips_through_archive() {
    let package = package();
    let archive = package.to_archive();
    assert_eq!(archive, package.to_archive());
    let read = Package::from_archive(&archive, Limits::default()).unwrap();
    assert_eq!(read, package);
    let paths: Vec<String> = read.files().into_keys().collect();
    assert_eq!(
        paths,
        [
            "assets/img/a.png",
            "mods/physics/bin/physics.wasm",
            "mods/physics/rmod.toml",
            "mods/ui/bin/ui.wasm",
            "mods/ui/rmod.toml",
            "rpak.toml",
        ]
    );
}

#[test]
fn mods_must_be_those_declared() {
    let build = |mods| {
        Package::new(PROJECT.to_owned(), None, mods, BTreeMap::new())
            .unwrap_err()
            .to_string()
    };
    let missing = build(vec![bundled("physics", "1.2.3", "")]);
    assert!(missing.contains("`ui` is declared"), "{missing}");
    let old = build(vec![
        bundled("physics", "1.1.0", ""),
        bundled("ui", "0.1.0", ""),
    ]);
    assert!(old.contains("does not match"), "{old}");
    let mut extra = mods();
    extra.push(bundled("other", "1.0.0", ""));
    let extra = build(extra);
    assert!(extra.contains("`other` is bundled but not"), "{extra}");
    let needs = build(vec![
        bundled("physics", "1.2.3", ""),
        bundled("ui", "0.1.0", "[dependencies]\nphysics = \"2\"\n"),
    ]);
    assert!(needs.contains("needs `physics`"), "{needs}");
}

#[test]
fn mods_are_kept_by_their_aliases() {
    let project = PROJECT.replace("\"1.2\"", "\"@alice/physics@1.2\"");
    let physics = |name: &str| {
        let toml = format!("[mod]\nname = \"{name}\"\nversion = \"1.2.3\"\nentry = \"a.wasm\"\n");
        rmod::Package::new(toml, b"component".to_vec()).unwrap()
    };
    // Its author gives `@alice/physics` another alias.
    let ui = |name: &str| {
        let toml = format!(
            "[mod]\nname = \"{name}\"\nversion = \"0.1.0\"\nentry = \"ui.wasm\"\n\
             [dependencies]\nworld = \"@alice/physics@1\"\n"
        );
        rmod::Package::new(toml, b"component".to_vec()).unwrap()
    };
    let build = |lock, own_physics: &str, own_ui: &str| {
        let mods = [
            (Some("physics".to_owned()), physics(own_physics)),
            (Some("ui".to_owned()), ui(own_ui)),
        ];
        Package::new(project.clone(), lock, mods, BTreeMap::new())
    };

    let good = physics("@alice/physics").content_hash();
    let lock = |hash| lock(hash).replace("\"physics\"", "\"@alice/physics\"");
    // A `path` mod may be called anything.
    let package = build(Some(lock(good)), "@alice/physics", "@bob/ui").unwrap();
    let paths: Vec<String> = package.files().into_keys().collect();
    assert_eq!(
        paths,
        [
            "mods/physics/a.wasm",
            "mods/physics/rmod.toml",
            "mods/ui/rmod.toml",
            "mods/ui/ui.wasm",
            "rpak.lock",
            "rpak.toml",
        ]
    );
    let read = Package::from_archive(&package.to_archive(), Limits::default()).unwrap();
    assert_eq!(read, package);

    let other = module("ui", "1.2.3", "").content_hash();
    for (lock, own_physics, own_ui, expected) in [
        (
            Some(lock(other)),
            "@alice/physics",
            "ui",
            "pinned by the lockfile",
        ),
        (None, "@bob/physics", "ui", "not `@alice/physics`"),
        (None, "@alice/physics", "@alice/physics", "are the same mod"),
    ] {
        let error = build(lock, own_physics, own_ui).unwrap_err().to_string();
        assert!(error.contains(expected), "{error}");
    }
}

#[test]
fn mods_must_be_those_locked() {
    let build = |lock| Package::new(PROJECT.to_owned(), Some(lock), mods(), assets());
    build(lock(module("physics", "1.2.3", "").content_hash())).unwrap();
    let err = build(lock(module("ui", "1.2.3", "").content_hash())).unwrap_err();
    assert!(err.to_string().contains("pinned by the lockfile"), "{err}");
}

#[test]
fn mods_that_only_others_need_are_kept_by_their_own_names() {
    let project = PROJECT.replace("physics = \"1.2\"\n", "");
    let ui = || {
        let needs = "[dependencies]\npaths = \"@bob/paths@1\"\n";
        bundled("ui", "0.1.0", needs)
    };
    // `@bob/paths` and `grid` need each other.
    let own = |name: &str, needs: &str| {
        let toml = format!(
            "[mod]\nname = \"{name}\"\nversion = \"1.2.3\"\nentry = \"a.wasm\"\n\
             [dependencies]\n{needs}"
        );
        (None, rmod::Package::new(toml, name.into()).unwrap())
    };
    let paths = || own("@bob/paths", "grid = \"1\"\n");
    let grid = || own("grid", "paths = \"@bob/paths@1\"\n");
    let build = |lock, mods| Package::new(project.clone(), lock, mods, BTreeMap::new());

    let package = build(None, vec![grid(), ui(), paths()]).unwrap();
    let archive = package.to_archive();
    assert_eq!(
        Package::from_archive(&archive, Limits::default()).unwrap(),
        package
    );
    let files: Vec<String> = package.files().into_keys().collect();
    assert_eq!(
        files,
        [
            "deps/@bob/paths/a.wasm",
            "deps/@bob/paths/rmod.toml",
            "deps/grid/a.wasm",
            "deps/grid/rmod.toml",
            "mods/ui/bin/ui.wasm",
            "mods/ui/rmod.toml",
            "rpak.toml",
        ]
    );
    let aliases: Vec<_> = package.mods().map(|(alias, _)| alias).collect();
    assert_eq!(aliases, [Some("ui"), None, None]);

    let locked = lock(module("other", "1.0.0", "").content_hash());
    let locked = locked.replace("\"physics\"", "\"grid\"");
    let unneeded = own("unneeded", "");
    let twice = (Some("ui".to_owned()), paths().1);
    for (lock, mods, expected) in [
        (None, vec![ui(), paths()], "needs `grid`"),
        (None, vec![ui(), paths(), grid(), unneeded], "nor needed"),
        (None, vec![ui(), paths(), grid(), grid()], "bundled twice"),
        (None, vec![twice, paths(), grid()], "are the same mod"),
        (
            Some(locked),
            vec![ui(), paths(), grid()],
            "`grid` is not the one pinned",
        ),
    ] {
        let error = build(lock, mods).unwrap_err().to_string();
        assert!(error.contains(expected), "{expected}: {error}");
    }

    // Each has to be in the directory of its name.
    let files = package.files();
    for (to, expected) in [
        ("deps/@bob/other/", "holds the mod `@bob/paths`"),
        ("deps/", "unexpected file"),
    ] {
        let moved: Vec<_> = files
            .iter()
            .map(|(path, data)| (path.replace("deps/@bob/paths/", to), *data))
            .collect();
        let moved: Vec<_> = moved
            .iter()
            .map(|(path, data)| (path.as_str(), tar::EntryType::Regular, *data))
            .collect();
        let error = Package::from_archive(&raw_archive(&moved), Limits::default()).unwrap_err();
        assert!(error.to_string().contains(expected), "{error}");
    }
}

#[test]
fn rejects_files_that_do_not_belong() {
    let regular = tar::EntryType::Regular;
    let cases: [(&str, tar::EntryType, &str); 11] = [
        ("run.sh", regular, "unexpected file"),
        // Named so in a project directory, not here.
        ("engine.toml", regular, "unexpected file"),
        ("mods/stray", regular, "unexpected file"),
        ("mods/ui/extra", regular, "unexpected file"),
        ("assets/../../up", regular, "relative path"),
        ("/abs", regular, "relative path"),
        ("assets/a\\b", regular, "separated with"),
        ("assets/a//b", regular, "relative path"),
        ("assets/IMG/A.png", regular, "differ only in case"),
        ("assets/img/a.png", regular, "duplicate file"),
        ("assets/link", tar::EntryType::Symlink, "entry type"),
    ];
    for (path, kind, expected) in cases {
        let err = error_with(&[(path, kind, b"")]);
        assert!(err.contains(expected), "{path}: {err}");
    }
}

#[test]
fn rejects_an_archive_that_expands_too_much() {
    let limits = Limits {
        max_unpacked_size: 1024,
    };
    let err = Package::from_archive(&package().to_archive(), limits).unwrap_err();
    assert!(matches!(err, Error::TooLarge { limit: 1024 }), "{err}");
}

#[test]
fn a_project_directory_is_packed_with_its_assets_and_lock() {
    let dir = tempfile::tempdir().unwrap();
    let missing = Package::from_project_dir(dir.path(), NAMES, mods()).unwrap_err();
    assert!(missing.to_string().contains("engine.toml"), "{missing}");

    std::fs::write(dir.path().join("engine.toml"), PROJECT).unwrap();
    std::fs::create_dir_all(dir.path().join("assets/img")).unwrap();
    std::fs::write(dir.path().join("assets/img/a.png"), "png").unwrap();
    // Not part of a package.
    std::fs::write(dir.path().join("notes.txt"), "notes").unwrap();
    let from_dir =
        || Package::from_project_dir(dir.path(), NAMES, mods()).map(|(package, _)| package);
    assert_eq!(from_dir().unwrap(), package());

    let lock = lock(module("physics", "1.2.3", "").content_hash());
    std::fs::write(dir.path().join("engine.lock"), &lock).unwrap();
    let locked = Package::new(PROJECT.to_owned(), Some(lock), mods(), assets()).unwrap();
    assert_eq!(from_dir().unwrap(), locked);
}

#[test]
fn a_package_is_unpacked_as_a_project_directory() {
    let dir = tempfile::tempdir().unwrap();
    let unpacked = dir.path().join("rpaks/a");
    let lock = lock(module("physics", "1.2.3", "").content_hash());
    let package =
        || Package::new(PROJECT.to_owned(), Some(lock.clone()), mods(), assets()).unwrap();
    package().unpack(&unpacked, NAMES).unwrap();
    for (path, data) in package().files() {
        let path = path.replace("rpak.", "engine.");
        assert_eq!(std::fs::read(unpacked.join(&path)).unwrap(), data, "{path}");
    }
    assert!(!unpacked.join("rpak.toml").exists());
    let mods: Vec<_> = package()
        .mods()
        .map(|(alias, _)| {
            let module = rmod::Package::from_mod_dir(unpacked.join("mods").join(alias.unwrap()));
            (alias.map(str::to_owned), module.unwrap())
        })
        .collect();
    assert_eq!(
        Package::from_project_dir(&unpacked, NAMES, mods).unwrap().0,
        package()
    );

    // Not into a directory that has something else.
    package().unpack(&unpacked, NAMES).unwrap_err();
}

#[test]
fn only_the_formats_own_tables_are_packed() {
    let dir = tempfile::tempdir().unwrap();
    let project = "[project]\nname = \"game\"\nversion = \"0.1.0\"\n";
    let pack = |tables: &str| {
        std::fs::write(dir.path().join("engine.toml"), format!("{project}{tables}")).unwrap();
        Package::from_project_dir(dir.path(), NAMES, [])
    };
    let (package, _) = pack("[compat]\nother = \"1\"\n[runtime.other]\na = 1\n").unwrap();
    // As its author wrote it.
    assert!(package.files()["rpak.toml"].ends_with(b"[runtime.other]\na = 1\n"));
    let error = pack("[other]\na = 1\n").unwrap_err().to_string();
    assert!(error.contains("[runtime.<name>]"), "{error}");
}

/// The assets packed of a project that has `files` in its assets directory and `ignore` as its
/// `.rpakignore`, and those left out.
fn pack_assets(files: &[&str], ignore: Option<&str>) -> Result<(Vec<String>, Vec<String>), Error> {
    let dir = tempfile::tempdir().unwrap();
    let write = |path: &Path, data: &str| {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, data).unwrap();
    };
    let project = "[project]\nname = \"game\"\nversion = \"0.1.0\"\n";
    write(&dir.path().join("engine.toml"), project);
    for file in files {
        write(&dir.path().join("assets").join(file), "data");
    }
    if let Some(ignore) = ignore {
        write(&dir.path().join(".rpakignore"), ignore);
    }
    let (package, excluded) = Package::from_project_dir(dir.path(), NAMES, [])?;
    assert!(excluded.iter().all(|file| file.size == 4));
    let packed = package
        .files()
        .into_keys()
        .filter(|path| path != "rpak.toml");
    Ok((
        packed.collect(),
        excluded.into_iter().map(|file| file.path).collect(),
    ))
}

#[test]
fn hidden_and_system_files_are_left_out() {
    let files = ["a.png", ".env", ".git/config", "img/Thumbs.db", "img/b.png"];
    let (packed, excluded) = pack_assets(&files, None).unwrap();
    assert_eq!(packed, ["assets/a.png", "assets/img/b.png"]);
    assert_eq!(
        excluded,
        ["assets/.env", "assets/.git/config", "assets/img/Thumbs.db"]
    );
}

#[test]
fn rpakignore_works_as_gitignore() {
    let files = [
        ".keep",
        "a.png",
        "a.psd",
        "logo.psd",
        "raw/a.wav",
        "raw/keep.wav",
        "sound/raw/b.wav",
        "notes.txt",
        "sound/notes.txt",
    ];
    let ignore = "\u{feff}*.psd\r\n!logo.psd\r\n\n# Sources\n/assets/raw/\n!keep.wav\n!.keep\n/assets/*.txt\n";
    let (packed, excluded) = pack_assets(&files, Some(ignore)).unwrap();
    assert_eq!(
        packed,
        [
            "assets/.keep",
            "assets/a.png",
            "assets/logo.psd",
            "assets/sound/notes.txt",
            "assets/sound/raw/b.wav",
        ]
    );
    // `keep.wav` too: its directory is left out as a whole.
    assert_eq!(
        excluded,
        [
            "assets/a.psd",
            "assets/notes.txt",
            "assets/raw/a.wav",
            "assets/raw/keep.wav",
        ]
    );

    let (packed, excluded) = pack_assets(&["a", "b/c"], Some("assets/\n")).unwrap();
    assert!(packed.is_empty());
    assert_eq!(excluded, ["assets/a", "assets/b/c"]);

    let error = pack_assets(&[], Some("*.psd\n[z-a]\n")).unwrap_err();
    assert!(error.to_string().contains(".rpakignore: line 2"), "{error}");
}

#[test]
fn an_unpacked_package_packs_the_same_with_what_was_taken_back() {
    let project = "[project]\nname = \"game\"\nversion = \"0.1.0\"\n";
    let assets = [".hidden", ".dir/Thumbs.db", "a.psd"];
    let assets = assets.map(|path| (path.to_owned(), b"data".to_vec()));
    let package = Package::new(project.to_owned(), None, [], assets.into()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let unpacked = dir.path().join("rpak");
    package.unpack(&unpacked, NAMES).unwrap();
    let (again, excluded) = Package::from_project_dir(&unpacked, NAMES, []).unwrap();
    assert_eq!(again, package);
    assert!(excluded.is_empty());
}

#[test]
fn mods_have_the_schemas_of_their_configs() {
    let toml = "[mod]\nname = \"ui\"\nversion = \"0.1.0\"\nentry = \"ui.wasm\"\n\n\
                [config]\nschema = \"config.schema.json\"\n";
    let files = [
        ("rmod.toml", toml),
        ("ui.wasm", "component"),
        ("config.schema.json", "{}"),
    ];
    let ui = rmod::Package::from_files(
        files
            .map(|(path, data)| (path.to_owned(), data.as_bytes().to_vec()))
            .into(),
    )
    .unwrap();
    let project = "[project]\nname = \"game\"\nversion = \"0.1.0\"\n\n\
                   [mods]\nui = { path = \"ui\" }\n";
    let mods = [(Some("ui".to_owned()), ui)];
    let package = Package::new(project.to_owned(), None, mods, BTreeMap::new()).unwrap();
    assert_eq!(package.files()["mods/ui/config.schema.json"], b"{}");
    let read = Package::from_archive(&package.to_archive(), Limits::default()).unwrap();
    assert_eq!(read, package);

    let without: Vec<_> = package
        .files()
        .into_iter()
        .filter(|(path, _)| !path.ends_with(".json"))
        .collect();
    let without: Vec<_> = without
        .iter()
        .map(|(path, data)| (path.as_str(), tar::EntryType::Regular, *data))
        .collect();
    let error = Package::from_archive(&raw_archive(&without), Limits::default()).unwrap_err();
    let error = error.to_string();
    assert!(error.contains("missing config schema"), "{error}");
}

/// A project with `ui`, which takes a config, and `physics`, which does not.
fn with_config(configs: &[(&str, &str)]) -> Result<Package, Error> {
    let toml = "[mod]\nname = \"ui\"\nversion = \"0.1.0\"\nentry = \"ui.wasm\"\n\n\
                [config]\nschema = \"config.schema.json\"\n";
    let files = [
        ("rmod.toml", toml),
        ("ui.wasm", "component"),
        ("config.schema.json", "{}"),
    ];
    let files = files.map(|(path, data)| (path.to_owned(), data.as_bytes().to_vec()));
    let ui = rmod::Package::from_files(files.into()).unwrap();
    let mods = vec![(Some("ui".to_owned()), ui), bundled("physics", "1.2.3", "")];
    let configs = configs
        .iter()
        .map(|(alias, config)| ((*alias).to_owned(), (*config).to_owned()))
        .collect();
    Package::new(PROJECT.to_owned(), None, mods, assets())?.with_configs(configs)
}

#[test]
fn configs_are_packed_for_mods_that_take_one() {
    let package = with_config(&[("ui", "text = \"a\"\n")]).unwrap();
    assert_eq!(package.files()["config/ui.toml"], b"text = \"a\"\n");
    let read = Package::from_archive(&package.to_archive(), Limits::default()).unwrap();
    assert_eq!(read, package);
    assert_eq!(read.configs()["ui"], "text = \"a\"\n");

    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path().join("a");
    package.unpack(&dir, NAMES).unwrap();
    let mods = || {
        ["ui", "physics"].map(|alias| {
            let module = rmod::Package::from_mod_dir(dir.join("mods").join(alias));
            (Some(alias.to_owned()), module.unwrap())
        })
    };
    assert_eq!(
        Package::from_project_dir(&dir, NAMES, mods()).unwrap().0,
        package
    );
    // Left behind by a system, rather than mistyped.
    std::fs::write(dir.join("config/.DS_Store"), "").unwrap();
    assert_eq!(
        Package::from_project_dir(&dir, NAMES, mods()).unwrap().0,
        package
    );

    for (name, expected) in [
        ("physics.toml", "takes no config"),
        ("iu.toml", "not in [mods]"),
        ("ui.yaml", "is not named"),
        ("ui", "is not named"),
    ] {
        let path = dir.join("config").join(name);
        std::fs::write(&path, "").unwrap();
        let error = Package::from_project_dir(&dir, NAMES, mods()).unwrap_err();
        assert!(error.to_string().contains(expected), "{name}: {error}");
        std::fs::remove_file(path).unwrap();

        let path = format!("config/{name}");
        let files = package.files();
        let mut files: Vec<_> = files
            .iter()
            .map(|(path, data)| (path.as_str(), tar::EntryType::Regular, *data))
            .collect();
        files.push((path.as_str(), tar::EntryType::Regular, b""));
        let error = Package::from_archive(&raw_archive(&files), Limits::default()).unwrap_err();
        assert!(error.to_string().contains(expected), "{name}: {error}");
    }
    let error = with_config(&[("physics", "")]).unwrap_err().to_string();
    assert!(error.contains("takes no config"), "{error}");
}

#[test]
fn assets_have_paths_that_every_system_can_have() {
    let pack = |paths: &[&str]| {
        let assets = paths.iter().map(|path| ((*path).to_owned(), Vec::new()));
        Package::new(PROJECT.to_owned(), None, mods(), assets.collect())
    };
    // Directories can be merged.
    pack(&["img/a", "IMG/b", "imgs", "\u{f6}"]).unwrap();
    for (paths, expected) in [
        (&["a\\b"][..], "separated with"),
        (&["C:/a"], "separated with"),
        (&["a\nb"], "control characters"),
        (&["../a"], "relative path"),
        (&["img/a", "img/A"], "differ only in case"),
        (&["\u{f6}", "\u{d6}"], "differ only in case"),
        (&["img", "IMG/a"], "is a file"),
        (&["img", "img/b/a", "img-2"], "is a file"),
    ] {
        let error = pack(paths).unwrap_err();
        assert!(matches!(error, Error::Asset(_)), "{paths:?}: {error}");
        assert!(error.to_string().contains(expected), "{paths:?}: {error}");
    }
}

#[test]
fn scenes_are_packed_as_they_are() {
    let project = "[project]\nname = \"game\"\nversion = \"0.1.0\"\n";
    let with = |name: &str, scene: &str| {
        Package::new(project.to_owned(), None, [], BTreeMap::new())
            .unwrap()
            .with_scenes([(name.to_owned(), scene.to_owned())].into())
    };
    let scene = "# Kept\n[[entity]]\n";
    let package = with("main", scene).unwrap();
    assert_eq!(package.files()["scenes/main.toml"], scene.as_bytes());
    let read = Package::from_archive(&package.to_archive(), Limits::default()).unwrap();
    assert_eq!(read, package);
    assert_eq!(read.scenes()["main"], scene);
    for name in ["", "Main", "a/b", "a.b"] {
        let error = with(name, scene).unwrap_err();
        assert!(matches!(error, Error::Scene(_)), "{name}: {error}");
    }

    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("a");
    package.unpack(&dir, NAMES).unwrap();
    // Left there by a system or an editor.
    fs::write(dir.join("scenes/.main.toml.swp"), "").unwrap();
    let (again, _) = Package::from_project_dir(&dir, NAMES, []).unwrap();
    assert_eq!(again, package);
    for name in ["main.json", "Main 2.toml", ".toml.txt~"] {
        let path = dir.join("scenes").join(name.trim_start_matches('.'));
        fs::write(&path, "").unwrap();
        let error = Package::from_project_dir(&dir, NAMES, []).unwrap_err();
        assert!(error.to_string().contains("is not named"), "{error}");
        fs::remove_file(path).unwrap();
    }

    let file = |path| (path, tar::EntryType::Regular, &b""[..]);
    let manifest = ("rpak.toml", tar::EntryType::Regular, project.as_bytes());
    for path in ["scenes/a/b.toml", "scenes/main.json"] {
        let archive = raw_archive(&[manifest, file(path)]);
        let error = Package::from_archive(&archive, Limits::default()).unwrap_err();
        assert!(error.to_string().contains("is not named"), "{error}");
    }
}
