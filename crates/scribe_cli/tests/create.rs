//! `scribe new`, `scribe init` and `scribe build`.

use scribe::RuneHome;
use std::fs;
use std::path::Path;
use std::process::{Command, Output};

/// The mod of `examples` that the template of new mods is kept like.
const EXAMPLE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../examples/mods/minimal_mod"
);

/// Runs `scribe` in `dir`, with the Rune home `home` in it.
fn scribe(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_scribe"))
        .args(args)
        .current_dir(dir)
        .env("RUNE_HOME", dir.join("home"))
        // Kept between runs, so that only the first builds the dependencies of mods.
        .env(
            "CARGO_TARGET_DIR",
            Path::new(env!("CARGO_TARGET_TMPDIR")).join("mods"),
        )
        .output()
        .unwrap()
}

#[track_caller]
fn assert_succeeds(output: &Output) {
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
}

#[track_caller]
fn assert_fails(output: &Output, message: &str) {
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{stderr}");
    assert!(stderr.contains(message), "{stderr}");
}

/// Gives the crate `name` in `dir` the versions the example is locked to, so that its build does
/// not depend on what was released since, and the `rune_mod` of this repository.
fn lock_as_example(dir: &Path, name: &str) {
    let library = Path::new(env!("CARGO_MANIFEST_DIR")).join("../rune_mod");
    let library = library.canonicalize().unwrap();
    let config = format!(
        "patch.crates-io.runeengine_mod.path = '{}'\n",
        library.display()
    );
    fs::create_dir_all(dir.join(".cargo")).unwrap();
    fs::write(dir.join(".cargo/config.toml"), config).unwrap();
    let lock = fs::read_to_string(Path::new(EXAMPLE).join("Cargo.lock")).unwrap();
    let lock = lock.replace("name = \"minimal_mod\"", &format!("name = \"{name}\""));
    fs::write(dir.join("Cargo.lock"), lock).unwrap();
}

#[test]
fn a_new_mod_can_be_built_and_stored() {
    let dir = tempfile::tempdir().unwrap();
    assert_succeeds(&scribe(dir.path(), &["new", "mods/my-mod"]));
    let module = dir.path().join("mods/my-mod");
    lock_as_example(&module, "my-mod");

    let store = ["store", "add", "mods/my-mod"];
    assert_fails(&scribe(dir.path(), &store), "scribe build");
    assert_succeeds(&scribe(dir.path(), &["build", "mods/my-mod"]));
    // Named as the mod, though Cargo names it `my_mod.wasm`.
    let component = fs::read(module.join("my-mod.wasm")).unwrap();
    assert!(component.starts_with(b"\0asm"));
    assert_succeeds(&scribe(dir.path(), &store));
    let stored = RuneHome::new(dir.path().join("home"))
        .mod_store()
        .list()
        .unwrap();
    assert_eq!(stored[0].name, "my-mod");
}

#[test]
fn building_says_what_is_wrong() {
    let dir = tempfile::tempdir().unwrap();
    assert_fails(&scribe(dir.path(), &["build"]), "rmod.toml");

    assert_succeeds(&scribe(dir.path(), &["new", "broken"]));
    let module = dir.path().join("broken");
    lock_as_example(&module, "broken");
    fs::write(module.join("src/lib.rs"), "not Rust").unwrap();
    assert_fails(&scribe(&module, &["build"]), "cargo failed");
    assert!(!module.join("broken.wasm").exists());

    // Builds, but not to a component.
    fs::write(module.join("src/lib.rs"), "").unwrap();
    let manifest = fs::read_to_string(module.join("Cargo.toml")).unwrap();
    let manifest = manifest.replace("cdylib", "rlib");
    fs::write(module.join("Cargo.toml"), manifest).unwrap();
    assert_fails(&scribe(&module, &["build"]), "crate-type");

    fs::remove_file(module.join("Cargo.toml")).unwrap();
    assert_fails(&scribe(&module, &["build"]), "no Cargo.toml");
}

#[test]
fn versions_of_the_mod_and_its_crate_have_to_agree() {
    let dir = tempfile::tempdir().unwrap();
    assert_succeeds(&scribe(dir.path(), &["new", "my_mod"]));
    let module = dir.path().join("my_mod");
    // Fails to build, which shows whether the versions were accepted.
    fs::write(module.join("src/lib.rs"), "not Rust").unwrap();
    lock_as_example(&module, "my_mod");
    let original = fs::read_to_string(module.join("Cargo.toml")).unwrap();
    let build_with = |version: &str, workspace: &str| {
        let manifest = original.replace("version = \"0.1.0\"\n", version);
        let manifest = manifest.replace("[workspace]", &format!("[workspace]\n{workspace}"));
        fs::write(module.join("Cargo.toml"), manifest).unwrap();
        scribe(&module, &["build"])
    };

    let differ = "0.1.0 in rmod.toml, but 0.2.0 in Cargo.toml";
    assert_fails(&build_with("version = \"0.2.0\"\n", ""), differ);
    let inherited = "version.workspace = true\n";
    let workspace = |version: &str| format!("[workspace.package]\nversion = \"{version}\"\n");
    assert_fails(&build_with(inherited, &workspace("0.2.0")), differ);

    assert_fails(
        &build_with(inherited, &workspace("0.1.0")),
        "could not compile",
    );
    // A crate does not need a version.
    assert_fails(&build_with("", ""), "could not compile");
}

#[test]
fn new_mods_are_kept_like_the_example() {
    let dir = tempfile::tempdir().unwrap();
    assert_succeeds(&scribe(dir.path(), &["new", "minimal_mod"]));
    let module = dir.path().join("minimal_mod");
    let example = Path::new(EXAMPLE);

    let compat = |dir: &Path| rmod::Manifest::from_mod_dir(dir).unwrap().compat;
    assert_eq!(compat(&module), compat(example));
    let dependency = |dir: &Path| {
        let manifest = fs::read_to_string(dir.join("Cargo.toml")).unwrap();
        let line = manifest.lines().find(|line| line.starts_with("rune_mod"));
        let (_, version) = line.unwrap().split_once("version = \"").unwrap();
        version.split_once('"').unwrap().0.to_owned()
    };
    assert_eq!(dependency(&module), dependency(example));
}

#[test]
fn init_keeps_files() {
    let dir = tempfile::tempdir().unwrap();
    let module = dir.path().join("my_mod");
    fs::create_dir(&module).unwrap();
    fs::write(module.join("Cargo.toml"), "mine").unwrap();

    let output = scribe(&module, &["init"]);
    assert_succeeds(&output);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("kept Cargo.toml"), "{stderr}");
    assert_eq!(
        fs::read_to_string(module.join("Cargo.toml")).unwrap(),
        "mine"
    );
    assert!(module.join("src/lib.rs").is_file());
    let manifest = rmod::Manifest::from_mod_dir(&module).unwrap();
    assert_eq!(manifest.module.name, "my_mod");

    assert_fails(&scribe(&module, &["init"]), "already exists");
}

#[test]
fn mods_are_not_made_where_they_cannot_be() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("there")).unwrap();
    assert_fails(&scribe(dir.path(), &["new", "there"]), "scribe init");
    assert_fails(&scribe(dir.path(), &["init", "missing"]), "missing");

    assert_fails(&scribe(dir.path(), &["new", "My Mod"]), "--name");
    assert!(!dir.path().join("My Mod").exists());
    assert_succeeds(&scribe(dir.path(), &["new", "My Mod", "--name", "2d"]));
    let cargo = fs::read_to_string(dir.path().join("My Mod/Cargo.toml")).unwrap();
    assert!(cargo.contains("name = \"mod_2d\""), "{cargo}");
}

#[test]
fn a_new_mod_can_be_in_a_scope() {
    let dir = tempfile::tempdir().unwrap();
    assert_succeeds(&scribe(
        dir.path(),
        &["new", "ui", "--name", "@alice/my-ui"],
    ));
    let manifest = rmod::Manifest::from_mod_dir(dir.path().join("ui")).unwrap();
    assert_eq!(manifest.module.name, "@alice/my-ui");
    assert_eq!(manifest.module.entry, Path::new("my-ui.wasm"));
    let cargo = fs::read_to_string(dir.path().join("ui/Cargo.toml")).unwrap();
    assert!(cargo.contains("name = \"my-ui\""), "{cargo}");
    assert_fails(
        &scribe(dir.path(), &["new", "x", "--name", "@alice"]),
        "@scope/name",
    );
}
