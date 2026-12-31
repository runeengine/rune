use rune_manifest::{Lockfile, Source};
use scribe::{Error, ModOrigin, ModStore, resolve_project};
use semver::{Version, VersionReq};
use std::fs;
use std::path::{Path, PathBuf};

/// Writes a mod directory with `rmod.toml` and a fake entry component.
fn write_mod(dir: &Path, name: &str, version: &str, dependencies: &str) -> PathBuf {
    let file = name.rsplit('/').next().unwrap();
    fs::create_dir_all(dir).unwrap();
    fs::write(
        dir.join("rmod.toml"),
        format!(
            "[mod]\nname = \"{name}\"\nversion = \"{version}\"\nentry = \"{file}.wasm\"\n\n\
             [dependencies]\n{dependencies}"
        ),
    )
    .unwrap();
    fs::write(dir.join(format!("{file}.wasm")), b"\0asm").unwrap();
    fs::write(dir.join("notes.txt"), "not part of the mod").unwrap();
    dir.to_path_buf()
}

fn write_project(dir: &Path, mods: &str) {
    fs::create_dir_all(dir).unwrap();
    fs::write(
        dir.join("rune.toml"),
        format!("[project]\nname = \"game\"\nversion = \"0.1.0\"\n\n[mods]\n{mods}"),
    )
    .unwrap();
}

fn unresolved_names(err: Error) -> Vec<String> {
    match err {
        Error::Unresolved(mods) => mods.into_iter().map(|m| m.name).collect(),
        other => panic!("expected unresolved mods, got {other}"),
    }
}

#[test]
fn store_adds_lists_finds_and_removes() {
    let tmp = tempfile::tempdir().unwrap();
    let store = ModStore::new(tmp.path().join("store"));

    assert!(store.list().unwrap().is_empty());
    for version in ["1.0.0", "1.2.0", "2.0.0"] {
        let src = write_mod(
            &tmp.path().join(format!("src-{version}")),
            "physics",
            version,
            "",
        );
        let stored = store.add(&src, false).unwrap();
        assert_eq!(stored.source, Source::Local);
        assert_eq!(
            stored.dir,
            store.mod_dir("physics", &stored.version, &stored.content_hash)
        );
    }

    // Only rmod.toml and the entry are copied, with the store's record.
    let dir = store
        .find("physics", &VersionReq::parse("=1.2.0").unwrap(), None)
        .unwrap()
        .unwrap()
        .dir;
    assert!(dir.join("rmod.toml").is_file());
    assert!(dir.join("physics.wasm").is_file());
    assert!(!dir.join("notes.txt").exists());

    let versions: Vec<String> = store
        .list()
        .unwrap()
        .iter()
        .map(|m| m.version.to_string())
        .collect();
    assert_eq!(versions, ["1.0.0", "1.2.0", "2.0.0"]);

    let found = store
        .find("physics", &VersionReq::parse("1").unwrap(), None)
        .unwrap()
        .unwrap();
    assert_eq!(found.version, Version::new(1, 2, 0));
    assert!(
        store
            .find("physics", &VersionReq::parse("3").unwrap(), None)
            .unwrap()
            .is_none()
    );

    store.remove("physics", &Version::new(1, 2, 0)).unwrap();
    assert_eq!(store.versions("physics").unwrap().len(), 2);
    assert!(matches!(
        store.remove("physics", &Version::new(1, 2, 0)),
        Err(Error::NotStored { .. })
    ));
}

#[test]
fn store_refuses_to_replace_unless_forced() {
    let tmp = tempfile::tempdir().unwrap();
    let store = ModStore::new(tmp.path().join("store"));
    let src = write_mod(&tmp.path().join("src"), "ui", "0.3.0", "");

    store.add(&src, false).unwrap();
    assert!(matches!(
        store.add(&src, false),
        Err(Error::AlreadyStored { .. })
    ));
    store.add(&src, true).unwrap();
}

#[test]
fn store_rejects_mod_without_entry_and_bad_names() {
    let tmp = tempfile::tempdir().unwrap();
    let store = ModStore::new(tmp.path().join("store"));
    let src = write_mod(&tmp.path().join("src"), "ui", "0.3.0", "");
    fs::remove_file(src.join("ui.wasm")).unwrap();

    assert!(matches!(
        store.add(&src, false),
        Err(Error::MissingEntry { .. })
    ));
    assert!(matches!(
        store.versions("../evil"),
        Err(Error::InvalidName(_))
    ));
}

#[test]
fn resolves_path_and_store_mods() {
    let tmp = tempfile::tempdir().unwrap();
    let store = ModStore::new(tmp.path().join("store"));
    store
        .add(
            write_mod(&tmp.path().join("src"), "physics", "1.2.0", ""),
            false,
        )
        .unwrap();

    let project = tmp.path().join("game");
    write_mod(
        &project.join("mods/local"),
        "local",
        "0.1.0",
        "physics = \"1\"\n",
    );
    write_project(
        &project,
        "physics = \"1.0\"\nlocal = { path = \"mods/local\" }\n",
    );

    let mods = resolve_project(&project, &store).unwrap();
    assert_eq!(mods.len(), 2);

    let local = mods.iter().find(|m| m.name == "local").unwrap();
    assert_eq!(local.origin, ModOrigin::Path);
    assert!(local.dir.is_absolute());
    assert_eq!(local.entry, local.dir.join("local.wasm"));

    let physics = mods.iter().find(|m| m.name == "physics").unwrap();
    assert_eq!(physics.origin, ModOrigin::Store);
    assert_eq!(physics.version, Version::new(1, 2, 0));
    let locked = physics.locked.as_ref().unwrap();
    assert_eq!(locked.source, Source::Local);
    assert_eq!(
        physics.dir,
        store.mod_dir("physics", &physics.version, &locked.content_hash)
    );
}

#[test]
fn store_keeps_same_version_from_different_sources_apart() {
    let tmp = tempfile::tempdir().unwrap();
    let store = ModStore::new(tmp.path().join("store"));
    let local = store
        .add(write_mod(&tmp.path().join("a"), "ui", "1.0.0", ""), false)
        .unwrap();
    // The same name and version with other contents, from a registry.
    let src = write_mod(&tmp.path().join("b"), "ui", "1.0.0", "");
    fs::write(src.join("ui.wasm"), b"\0asm other").unwrap();
    let package = rmod::Package::from_mod_dir(&src).unwrap();
    let registry = Source::registry("https://mods.example.com");
    let remote = store
        .add_package(&package, registry.clone(), false)
        .unwrap();

    assert_ne!(local.dir, remote.dir);
    assert_eq!(store.list().unwrap().len(), 2);
    assert_eq!(store.versions("ui").unwrap(), [Version::new(1, 0, 0)]);
    let any = VersionReq::STAR;
    let pick = |prefer: Option<&Source>| store.find("ui", &any, prefer).unwrap().unwrap();
    assert_eq!(pick(Some(&registry)), remote);
    assert_eq!(pick(Some(&Source::Local)), local);
    assert_eq!(store.find_locked(&local.locked()).unwrap(), Some(local));

    // Removing a version removes every copy of it.
    store.remove("ui", &Version::new(1, 0, 0)).unwrap();
    assert!(store.list().unwrap().is_empty());
}

#[test]
fn resolves_what_rune_lock_pins() {
    let tmp = tempfile::tempdir().unwrap();
    let store = ModStore::new(tmp.path().join("store"));
    let older = store
        .add(write_mod(&tmp.path().join("a"), "ui", "1.0.0", ""), false)
        .unwrap();
    store
        .add(write_mod(&tmp.path().join("b"), "ui", "1.1.0", ""), false)
        .unwrap();
    let project = tmp.path().join("game");
    write_project(&project, "ui = \"1\"\n");

    // Without a lockfile the newest is picked; with one, the pinned version.
    assert_eq!(
        resolve_project(&project, &store).unwrap()[0].version,
        Version::new(1, 1, 0)
    );
    let lock = Lockfile::new([older.locked()]).unwrap();
    rune_manifest::write_lockfile(&project, &lock).unwrap();
    assert_eq!(
        resolve_project(&project, &store).unwrap()[0].version,
        Version::new(1, 0, 0)
    );

    // A pinned mod missing from the store, or no longer matching rune.toml, is reported.
    store.remove("ui", &Version::new(1, 0, 0)).unwrap();
    let err = resolve_project(&project, &store).unwrap_err();
    assert!(err.to_string().contains("scribe install"), "{err}");
    write_project(&project, "ui = \"2\"\n");
    let err = resolve_project(&project, &store).unwrap_err();
    assert!(err.to_string().contains("does not match"), "{err}");
}

#[test]
fn reports_every_unresolved_mod() {
    let tmp = tempfile::tempdir().unwrap();
    let store = ModStore::new(tmp.path().join("store"));
    store
        .add(
            write_mod(&tmp.path().join("src"), "physics", "1.2.0", ""),
            false,
        )
        .unwrap();

    let project = tmp.path().join("game");
    write_mod(&project.join("mods/a"), "same", "0.1.0", "");
    write_mod(&project.join("mods/b"), "same", "0.2.0", "");
    write_mod(
        &project.join("mods/needs_ui"),
        "needs_ui",
        "0.1.0",
        "ui = \"0.3\"\n",
    );
    write_project(
        &project,
        "physics = \"2\"\n\
         missing = \"1\"\n\
         first = { path = \"mods/a\" }\n\
         second = { path = \"mods/b\" }\n\
         needs_ui = { path = \"mods/needs_ui\" }\n\
         gone = { path = \"mods/gone\" }\n",
    );

    let mut names = unresolved_names(resolve_project(&project, &store).unwrap_err());
    names.sort();
    assert_eq!(names, ["gone", "missing", "physics", "second", "ui"]);
}

#[test]
fn mods_in_scopes_are_stored_apart() {
    let tmp = tempfile::tempdir().unwrap();
    let store = ModStore::new(tmp.path().join("store"));
    for (i, name) in ["ui", "@alice/ui", "@bob/ui", "@bob/physics"]
        .iter()
        .enumerate()
    {
        let src = write_mod(&tmp.path().join(i.to_string()), name, "1.0.0", "");
        let stored = store.add(&src, false).unwrap();
        assert!(stored.dir.starts_with(store.root().join(name)));
    }
    let names = || -> Vec<String> {
        let mods = store.list().unwrap().into_iter();
        mods.map(|m| m.name).collect()
    };
    assert_eq!(names(), ["@alice/ui", "@bob/physics", "@bob/ui", "ui"]);

    let version = Version::new(1, 0, 0);
    store.remove("@bob/ui", &version).unwrap();
    assert_eq!(names(), ["@alice/ui", "@bob/physics", "ui"]);
    store.remove("@bob/physics", &version).unwrap();
    assert!(!store.root().join("@bob").exists());
}

#[test]
fn projects_give_mods_aliases() {
    let tmp = tempfile::tempdir().unwrap();
    let store = ModStore::new(tmp.path().join("store"));
    let add = |dir: &str, name, version| {
        let src = write_mod(&tmp.path().join(dir), name, version, "");
        store.add(src, false).unwrap()
    };
    let locked = add("a", "@alice/physics", "1.2.0");
    add("b", "@alice/physics", "1.3.0");
    add("c", "@bob/physics", "1.5.0");

    let project = tmp.path().join("game");
    // It calls `@alice/physics` something else than the project does.
    let dependency = "world = \"@alice/physics@1\"\n";
    write_mod(
        &project.join("mods/mine"),
        "@carol/mine",
        "0.1.0",
        dependency,
    );
    let mods = "physics = \"@alice/physics@1.2\"\nphysics2 = \"@bob/physics@>=1.2, <2\"\n\
                my_mod = { path = \"mods/mine\" }\n";
    write_project(&project, mods);
    let lock = Lockfile::new([locked.locked()]).unwrap();
    rune_manifest::write_lockfile(&project, &lock).unwrap();

    let resolved: Vec<_> = resolve_project(&project, &store)
        .unwrap()
        .into_iter()
        .map(|m| format!("{} {} {}", m.alias.unwrap(), m.name, m.version))
        .collect();
    assert_eq!(
        resolved,
        [
            "my_mod @carol/mine 0.1.0",
            "physics @alice/physics 1.2.0",
            "physics2 @bob/physics 1.5.0",
        ]
    );

    // The mod a dependency is on, not one with the same alias. It need not be in `rune.toml`.
    write_project(
        &project,
        "world = \"@bob/physics@1\"\nmy_mod = { path = \"mods/mine\" }\n",
    );
    let resolved: Vec<_> = resolve_project(&project, &store)
        .unwrap()
        .into_iter()
        .map(|m| format!("{:?} {} {}", m.alias, m.name, m.version))
        .collect();
    assert_eq!(
        resolved,
        [
            "Some(\"my_mod\") @carol/mine 0.1.0",
            "Some(\"world\") @bob/physics 1.5.0",
            "None @alice/physics 1.2.0",
        ]
    );
}

#[test]
fn a_mod_of_the_project_is_the_one_that_others_depend_on() {
    let tmp = tempfile::tempdir().unwrap();
    let store = ModStore::new(tmp.path().join("store"));
    let src = write_mod(&tmp.path().join("a"), "ui", "1.5.0", "");
    store.add(src, false).unwrap();
    let project = tmp.path().join("game");
    write_mod(&project.join("mods/ui"), "ui", "1.0.0", "");
    let menu = project.join("mods/menu");
    let mods = "my_ui = { path = \"mods/ui\" }\nmenu = { path = \"mods/menu\" }\n";
    write_project(&project, mods);

    write_mod(&menu, "menu", "0.1.0", "ui = \"1\"\n");
    let resolved = resolve_project(&project, &store).unwrap();
    let origins: Vec<_> = resolved.iter().map(|m| (&*m.name, m.origin)).collect();
    assert_eq!(
        origins,
        [("menu", ModOrigin::Path), ("ui", ModOrigin::Path)]
    );

    write_mod(&menu, "menu", "0.1.0", "ui = \"1.5\"\n");
    let error = resolve_project(&project, &store).unwrap_err();
    let text = error.to_string();
    assert!(text.contains("1.0.0 in the project"), "{text}");
    assert!(text.contains("`^1.5` by `menu` 0.1.0"), "{text}");
    assert_eq!(unresolved_names(error), ["my_ui"]);
}

#[test]
fn a_missing_bare_mod_says_how_to_write_one_of_a_registry() {
    let tmp = tempfile::tempdir().unwrap();
    let store = ModStore::new(tmp.path().join("store"));
    let error = |mods: &str| {
        write_project(tmp.path(), mods);
        resolve_project(tmp.path(), &store).unwrap_err().to_string()
    };
    let bare = error("physics = \"1.2\"\n");
    assert!(bare.contains("\"@scope/physics@^1.2\""), "{bare}");
    let scoped = error("physics = \"@alice/physics@1.2\"\n");
    assert!(!scoped.contains("@scope"), "{scoped}");
}

#[test]
fn finds_mods_whose_compat_does_not_contain_the_project_requirement() {
    let tmp = tempfile::tempdir().unwrap();
    let store = ModStore::new(tmp.path().join("store"));
    let project = tmp.path().join("game");
    // `compat` follows `[dependencies]`, which is empty here.
    write_mod(
        &project.join("mods/old"),
        "old",
        "1.0.0",
        "\n[compat]\nrune = \"0.2\"\n",
    );
    write_mod(
        &project.join("mods/wide"),
        "wide",
        "1.0.0",
        "\n[compat]\nrune = \">=0.2, <0.5\"\n",
    );
    write_mod(&project.join("mods/any"), "any", "1.0.0", "");
    write_project(
        &project,
        "old = { path = \"mods/old\" }\nwide = { path = \"mods/wide\" }\n\
         any = { path = \"mods/any\" }\n",
    );

    let mods = resolve_project(&project, &store).unwrap();
    let wide = mods.iter().find(|m| m.name == "wide").unwrap();
    assert_eq!(
        rune_manifest::rune_versions(&wide.compat),
        Ok(Some(&VersionReq::parse(">=0.2, <0.5").unwrap()))
    );

    let names = |requirement: Option<&str>| -> Vec<String> {
        let requirement = requirement.map(|r| VersionReq::parse(r).unwrap());
        scribe::incompatible_mods(requirement.as_ref(), &mods)
            .into_iter()
            .map(|m| m.name)
            .collect()
    };
    assert_eq!(names(Some("0.2")), Vec::<String>::new());
    assert_eq!(names(Some("0.3")), ["old"]);
    assert_eq!(names(Some(">=0.3")), ["old", "wide"]);
    // A project without a requirement may run with any version.
    assert_eq!(names(None), ["old", "wide"]);
}

#[test]
fn schemas_are_stored_and_have_to_be_there() {
    let tmp = tempfile::tempdir().unwrap();
    let store = ModStore::new(tmp.path().join("store"));
    let src = write_mod(&tmp.path().join("ui"), "ui", "0.3.0", "");
    let manifest = fs::read_to_string(src.join("rmod.toml")).unwrap();
    let name_schema = |file: &str| {
        let manifest = format!("{manifest}\n[config]\nschema = \"{file}\"\n");
        fs::write(src.join("rmod.toml"), manifest).unwrap();
    };
    name_schema("config.schema.json");

    let project = tmp.path().join("project");
    write_project(&project, "ui = { path = \"../ui\" }\n");
    assert_eq!(
        unresolved_names(resolve_project(&project, &store).unwrap_err()),
        ["ui"]
    );
    let error = store.add(&src, false).unwrap_err().to_string();
    assert!(
        error.contains("config.schema.json does not exist"),
        "{error}"
    );

    fs::write(src.join("config.schema.json"), "{}").unwrap();
    resolve_project(&project, &store).unwrap();
    let stored = store.add(&src, false).unwrap();
    let schema = fs::read_to_string(stored.dir.join("config.schema.json")).unwrap();
    assert_eq!(schema, "{}");

    let components = "[components.enemy]\nschema = \"enemy.json\"\n";
    fs::write(src.join("rmod.toml"), format!("{manifest}\n{components}")).unwrap();
    let error = resolve_project(&project, &store).unwrap_err().to_string();
    assert!(error.contains("schema of component `enemy`"), "{error}");
    fs::write(src.join("enemy.json"), "{}").unwrap();
    resolve_project(&project, &store).unwrap();
    let stored = store.add(&src, true).unwrap();
    assert!(stored.dir.join("enemy.json").is_file());

    // The store's own record is in the same directory.
    name_schema(".rune-store.toml");
    fs::write(src.join(".rune-store.toml"), "{}").unwrap();
    let error = store.add(&src, true).unwrap_err().to_string();
    assert!(error.contains("can be named"), "{error}");
}
