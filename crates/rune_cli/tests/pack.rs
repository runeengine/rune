//! `rune pack`, with projects whose mods are their own.

use rpak::{Limits, Package};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Project {
    dir: tempfile::TempDir,
}

impl Project {
    /// A project named `name`, with a mod for Rune `compat`.
    fn new(name: &str, compat: &str) -> Self {
        let project = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        project.write(
            "game/rune.toml",
            &format!(
                "[project]\nname = \"{name}\"\nversion = \"0.1.0\"\nrune = \"0.3\"\n\
                 [mods]\nui = {{ path = \"../ui\" }}\n"
            ),
        );
        project.write("game/assets/img/a.png", "png");
        project.write("game/notes.txt", "not packed");
        project.write(
            "ui/rmod.toml",
            &format!(
                "[mod]\nname = \"ui\"\nversion = \"0.2.0\"\nentry = \"ui.wasm\"\n\
                 [compat]\nrune = \"{compat}\"\n"
            ),
        );
        project.write("ui/ui.wasm", "component");
        project
    }

    fn path(&self, path: &str) -> PathBuf {
        self.dir.path().join(path)
    }

    fn write(&self, path: &str, contents: &str) {
        let path = self.path(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }

    /// Runs `rune pack` in the directory above the project.
    fn pack(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_rune"))
            .args(["pack", "--offline"])
            .args(args)
            .current_dir(self.dir.path())
            .env("RUNE_HOME", self.path("home"))
            .output()
            .unwrap()
    }
}

fn read(path: &Path) -> Package {
    Package::from_archive(&fs::read(path).unwrap(), Limits::default()).unwrap()
}

#[track_caller]
fn assert_fails(output: &Output, message: &str) {
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{stderr}");
    assert!(stderr.contains(message), "{stderr}");
}

#[test]
fn a_project_is_packed_with_its_mods_and_assets() {
    let project = Project::new("game", "0.3");
    let output = project.pack(&["game"]);
    assert!(output.status.success(), "{output:?}");
    let package = read(&project.path("game-0.1.0.rpak"));
    let files: Vec<_> = package.files().into_keys().collect();
    assert_eq!(
        files,
        [
            "assets/img/a.png",
            "mods/ui/rmod.toml",
            "mods/ui/ui.wasm",
            "rune.toml"
        ]
    );

    // Packed again, to a file that is there, it is the same.
    project.write("other.rpak", "something else");
    let output = project.pack(&["game", "--output", "other.rpak"]);
    assert!(output.status.success(), "{output:?}");
    let archives = ["game-0.1.0.rpak", "other.rpak"].map(|path| fs::read(project.path(path)));
    let [first, second] = archives.map(Result::unwrap);
    assert!(first == second);
}

#[test]
fn it_says_what_is_left_out() {
    let project = Project::new("game", "0.3");
    project.write("game/.rpakignore", "*.psd\n");
    project.write("game/assets/img/a.psd", "layers");
    let output = project.pack(&["game", "--debug"]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("left out of assets: 1 file (6 B)"),
        "{stdout}"
    );
    assert!(stdout.contains("assets/img/a.psd"), "{stdout}");
    let package = read(&project.path("game-0.1.0.rpak"));
    assert!(!package.files().keys().any(|path| path.ends_with(".psd")));
}

#[test]
fn a_project_that_could_not_run_is_not_packed() {
    let project = Project::new("game", "0.2");
    assert_fails(&project.pack(&["game"]), "ui");
    fs::remove_file(project.path("ui/ui.wasm")).unwrap();
    assert_fails(&project.pack(&["game"]), "ui.wasm");
    assert_fails(&project.pack(&["home"]), "rune.toml");
    assert!(!project.path("game-0.1.0.rpak").exists());
}

#[test]
fn the_file_has_a_name_that_works() {
    let project = Project::new("../game", "0.3");
    assert_fails(&project.pack(&["game"]), "--output");
    assert_fails(&project.pack(&["game", "-o", "game.zip"]), ".rpak");
    let output = project.pack(&["game", "-o", "game.rpak"]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(read(&project.path("game.rpak")).mods().count(), 1);
}
