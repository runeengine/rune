//! `rune new` and `rune init`.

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
    let manifest = rune_manifest::read_manifest(&project).unwrap();
    assert_eq!(manifest.project.name, "my_game");
    assert_eq!(manifest.project.version.to_string(), "0.1.0");
    assert_eq!(rune_manifest::project_versions(&manifest).unwrap(), None);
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
    let manifest = rune_manifest::read_manifest(dir.path().join("game")).unwrap();
    assert_eq!(
        rune_manifest::project_versions(&manifest).unwrap(),
        Some(&"0.3.10".parse().unwrap())
    );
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
    let manifest = rune_manifest::read_manifest(&project).unwrap();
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
fn a_name_is_written_as_that_of_a_mod() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["", "My Game", "a/b", "a\"b", "@alice", "a\nb"] {
        assert_fails(
            &rune(dir.path(), &["new", "game", "--name", name]),
            "--name",
        );
    }
    assert!(!dir.path().join("game").exists());

    // Nor does a directory name a project that cannot be called so.
    assert_fails(&rune(dir.path(), &["new", "My Game"]), "--name");
    assert!(!dir.path().join("My Game").exists());

    let name = "@alice/my_game";
    assert_succeeds(&rune(dir.path(), &["new", "game", "--name", name]));
    let manifest = rune_manifest::read_manifest(dir.path().join("game")).unwrap();
    assert_eq!(manifest.project.name, name);
}

/// Makes a Git repository in `dir` with `files`, tagged `v1`.
fn make_repository(dir: &Path, files: &[(&str, &str)]) {
    fs::create_dir_all(dir).unwrap();
    git(dir, &["init", "--quiet"]);
    for (path, contents) in files {
        let path = dir.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }
    git(dir, &["add", "."]);
    git(dir, &["commit", "--quiet", "-m", "Start"]);
    git(dir, &["tag", "v1"]);
}

/// Runs `git` in `dir`, whatever the settings of the user, and the hook the tests may run in.
#[track_caller]
fn git(dir: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(["-c", "user.name=test", "-c", "user.email=test@example.com"])
        .args(["-c", "commit.gpgSign=false", "-c", "tag.gpgSign=false"])
        .args(["-c", "core.hooksPath=none", "-c", "core.autocrlf=false"])
        .args(args)
        .current_dir(dir)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .output()
        .unwrap();
    assert_succeeds(&output);
}

const TEMPLATE_MANIFEST: &str = "[project]\nname = \"template\" # its name\n\
                                 version = \"0.2.0\"\n\n[compat]\nrune = \"0.1\"\n";

#[test]
fn a_template_is_copied_and_renamed() {
    let dir = tempfile::tempdir().unwrap();
    // Not what the template was made for.
    install_toolchain(dir.path(), "0.3.9");
    let template = dir.path().join("template");
    make_repository(
        &template,
        &[
            ("rune.toml", TEMPLATE_MANIFEST),
            ("assets/note.txt", "first"),
        ],
    );
    fs::write(template.join("assets/note.txt"), "second").unwrap();
    git(&template, &["commit", "--quiet", "-am", "Change"]);

    let new = |args: &[&str]| {
        let output = rune(
            dir.path(),
            &[&["new", "--template", "./template"], args].concat(),
        );
        assert_succeeds(&output);
    };
    let read = |path: &str| fs::read_to_string(dir.path().join(path)).unwrap();

    new(&["games/my_game"]);
    assert_eq!(read("games/my_game/assets/note.txt"), "second");
    let manifest = rune_manifest::read_manifest(dir.path().join("games/my_game")).unwrap();
    assert_eq!(manifest.project.name, "my_game");
    assert_eq!(manifest.project.version.to_string(), "0.2.0");
    assert_eq!(
        rune_manifest::project_versions(&manifest).unwrap(),
        Some(&"0.1".parse().unwrap())
    );
    assert!(read("games/my_game/rune.toml").contains("# its name"));
    assert!(!dir.path().join("games/my_game/.git").exists());

    new(&["old", "--tag", "v1", "--name", "@alice/old"]);
    assert_eq!(read("old/assets/note.txt"), "first");
    let manifest = rune_manifest::read_manifest(dir.path().join("old")).unwrap();
    assert_eq!(manifest.project.name, "@alice/old");
}

#[test]
fn a_template_that_cannot_be_used_leaves_nothing() {
    let dir = tempfile::tempdir().unwrap();
    make_repository(&dir.path().join("empty"), &[("README.md", "")]);
    make_repository(&dir.path().join("invalid"), &[("rune.toml", "[project]")]);
    make_repository(
        &dir.path().join("valid"),
        &[("rune.toml", TEMPLATE_MANIFEST)],
    );

    let fails = |args: &[&str], message: &str| {
        let output = rune(dir.path(), &[&["new", "game"], args].concat());
        assert_fails(&output, message);
        assert!(!dir.path().join("game").exists());
    };
    fails(&["--template", "./empty"], "not a Rune project");
    fails(&["--template", "./invalid"], "the template's rune.toml");
    fails(&["--template", "./none"], "could not clone");
    fails(&["--template", "./valid", "--tag", "v2"], "could not clone");
    fails(&["--template", "valid"], "OWNER/REPO");
    fails(&["--tag", "v1"], "--template");

    // What is there is not touched.
    let game = dir.path().join("game");
    fs::create_dir(&game).unwrap();
    fs::write(game.join("mine"), "").unwrap();
    assert_fails(
        &rune(dir.path(), &["new", "game", "--template", "./valid"]),
        "already exists",
    );
    assert!(game.join("mine").is_file());
}

#[test]
fn a_repository_can_have_several_templates() {
    let dir = tempfile::tempdir().unwrap();
    let outside = format!("{TEMPLATE_MANIFEST}[mods]\na = {{ path = \"../mods/a\" }}\n");
    let inside = format!("{TEMPLATE_MANIFEST}[mods]\na = {{ path = \"mods/a\" }}\n");
    make_repository(
        &dir.path().join("templates"),
        &[
            ("LICENSE", ""),
            ("2d/rune.toml", &inside),
            ("2d/mods/a/rmod.toml", ""),
            ("nested/3d/rune.toml", TEMPLATE_MANIFEST),
            ("outside/rune.toml", &outside),
        ],
    );
    let new = |args: &[&str]| {
        let command = ["new", "games/game", "--template", "./templates"];
        rune(dir.path(), &[&command, args].concat())
    };
    let games = dir.path().join("games");
    let game = games.join("game");
    let names = |dir: &Path| {
        let mut names: Vec<_> = fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    };

    for (args, message) in [
        (&[][..], "its templates are in: 2d, outside"),
        (&["--dir", "4d"], "no directory `4d`"),
        (&["--dir", "nested"], "no rune.toml in `nested`"),
        (&["--dir", "../templates/2d"], "is not a directory in"),
        (&["--dir", "outside"], "the mod `a` is outside"),
    ] {
        assert_fails(&new(args), message);
        assert!(!game.exists());
    }

    assert_succeeds(&new(&["--dir", "2d", "--tag", "v1"]));
    assert_eq!(names(&game), ["mods", "rune.toml"]);
    // Nothing is left beside it.
    assert_eq!(names(&games), ["game"]);
    let manifest = rune_manifest::read_manifest(&game).unwrap();
    assert_eq!(manifest.project.name, "game");

    fs::remove_dir_all(&game).unwrap();
    assert_succeeds(&new(&["--dir", "nested/3d"]));
    assert_eq!(names(&game), ["rune.toml"]);
}
