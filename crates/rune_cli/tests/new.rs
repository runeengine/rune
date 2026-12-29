//! `rune new` and `rune init`.

use rune_manifest::Manifest;
use std::fs;
use std::path::Path;
use std::process::{Command, Output};

/// Runs `rune` in `dir`, with the Rune home `home` in it.
fn rune(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rune"))
        .args(args)
        .current_dir(dir)
        .env("RUNE_HOME", dir.join("home"))
        .output()
        .unwrap()
}

#[track_caller]
fn assert_succeeds(output: &Output) {
    assert!(output.status.success(), "{output:?}");
}

#[track_caller]
fn assert_fails(output: &Output, message: &str) {
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{stderr}");
    assert!(stderr.contains(message), "{stderr}");
}

fn install_toolchain(dir: &Path, version: &str) {
    let toolchain = dir.join("home/toolchains").join(version);
    fs::create_dir_all(&toolchain).unwrap();
    fs::write(
        toolchain.join("toolchain.toml"),
        format!("version = \"{version}\"\ncontracts = [1]\nexecutable = \"rune-rt\"\n"),
    )
    .unwrap();
}

#[test]
fn a_new_project_can_be_packed() {
    let dir = tempfile::tempdir().unwrap();
    let output = rune(dir.path(), &["new", "games/my_game"]);
    assert_succeeds(&output);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("rune toolchain install"), "{stderr}");

    let project = dir.path().join("games/my_game");
    let manifest = Manifest::from_project_dir(&project).unwrap();
    assert_eq!(manifest.project.name, "my_game");
    assert_eq!(manifest.project.version.to_string(), "0.1.0");
    assert_eq!(manifest.project.rune, None);
    assert!(manifest.mods.is_empty());
    assert!(project.join("assets").is_dir());
    assert!(project.join(".gitignore").is_file());

    assert_succeeds(&rune(dir.path(), &["pack", "--offline", "games/my_game"]));
    assert!(dir.path().join("my_game-0.1.0.rpak").is_file());
}

#[test]
fn it_works_with_the_newest_installed_runtime() {
    let dir = tempfile::tempdir().unwrap();
    install_toolchain(dir.path(), "0.3.9");
    install_toolchain(dir.path(), "0.3.10");
    let output = rune(dir.path(), &["new", "game"]);
    assert_succeeds(&output);
    assert!(output.stderr.is_empty(), "{output:?}");
    let manifest = Manifest::from_project_dir(dir.path().join("game")).unwrap();
    assert_eq!(manifest.project.rune, Some("0.3.10".parse().unwrap()));
}

#[test]
fn new_refuses_a_path_that_is_there() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("game")).unwrap();
    assert_fails(&rune(dir.path(), &["new", "game"]), "rune init");
    assert_eq!(fs::read_dir(dir.path().join("game")).unwrap().count(), 0);
}

#[test]
fn init_keeps_the_files_that_are_there() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("game");
    fs::create_dir_all(project.join("assets")).unwrap();
    fs::write(project.join("assets/a.png"), "png").unwrap();
    fs::write(project.join(".gitignore"), "/mine\n").unwrap();

    // In the current directory by default, whose name it takes.
    assert_succeeds(&rune(&project, &["init"]));
    let manifest = Manifest::from_project_dir(&project).unwrap();
    assert_eq!(manifest.project.name, "game");
    let read = |path: &str| fs::read_to_string(project.join(path)).unwrap();
    assert_eq!(read("assets/a.png"), "png");
    assert_eq!(read(".gitignore"), "/mine\n");

    let before = read("rune.toml");
    assert_fails(
        &rune(&project, &["init", "--name", "other"]),
        "already exists",
    );
    assert_eq!(read("rune.toml"), before);

    assert_fails(&rune(dir.path(), &["init", "none"]), "rune new");
}

#[test]
fn a_name_has_to_fit_a_file_name() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["", " ", "a/b", "a\"b", "a\\b", "a\nb"] {
        assert_fails(
            &rune(dir.path(), &["new", "game", "--name", name]),
            "--name",
        );
    }
    assert!(!dir.path().join("game").exists());

    let name = "J\u{f6}rmungandr's game";
    assert_succeeds(&rune(dir.path(), &["new", "game", "--name", name]));
    let manifest = Manifest::from_project_dir(dir.path().join("game")).unwrap();
    assert_eq!(manifest.project.name, name);
}
