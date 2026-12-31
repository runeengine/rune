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
                "[project]\nname = \"{name}\"\nversion = \"0.1.0\"\n\n[compat]\nrune = \"0.3\"\n\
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
            "rpak.toml"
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
fn a_project_can_be_for_other_runtimes_too() {
    let project = Project::new("game", "0.3");
    let manifest = fs::read_to_string(project.path("game/rune.toml")).unwrap();
    let with = |compat: &str| {
        project.write(
            "game/rune.toml",
            &manifest.replace("rune = \"0.3\"\n", compat),
        );
        project.pack(&["game"])
    };
    assert_fails(
        &with("rnue = \"0.3\"\n"),
        "works with `rnue`, not with `rune`",
    );
    assert_fails(&with("rune = \"0.3\"\n[other]\na = 1\n"), "\"other\"");
    assert!(!project.path("game-0.1.0.rpak").exists());

    let output = with("rune = \"0.3\"\nother = \"1\"\n[runtime.other]\na = 1\n");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert!(stderr.contains("spelled: `other`"), "{stderr}");

    project.write(
        "ui/rmod.toml",
        "[mod]\nname = \"ui\"\nversion = \"0.2.0\"\nentry = \"ui.wasm\"\n\
         [compat]\nother = \"1\"\n",
    );
    assert_fails(
        &project.pack(&["game"]),
        "mod `ui` 0.2.0 works with `other`, not with `rune`",
    );
}

#[test]
fn the_file_is_named_as_the_project() {
    let project = Project::new("@alice/my_game", "0.3");
    let output = project.pack(&["game"]);
    assert!(output.status.success(), "{output:?}");
    let packed = project.path("alice-my_game-0.1.0.rpak");
    assert_eq!(read(&packed).manifest().project.name, "@alice/my_game");

    assert_fails(&project.pack(&["game", "-o", "game.zip"]), ".rpak");
    let output = project.pack(&["game", "-o", "game.rpak"]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(read(&project.path("game.rpak")).mods().count(), 1);

    assert_fails(&Project::new("../game", "0.3").pack(&["game"]), "`title`");
}

/// Runs `rune rpak inspect` without a Rune home, which it does not need.
fn inspect(path: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rune"))
        .args(["rpak", "inspect"])
        .arg(path)
        .args(args)
        .env_remove("RUNE_HOME")
        .env_remove("HOME")
        .output()
        .unwrap()
}

fn lines(output: &Output) -> Vec<&str> {
    assert!(output.status.success(), "{output:?}");
    let stdout = std::str::from_utf8(&output.stdout).unwrap();
    stdout.lines().collect()
}

#[test]
fn an_rpak_is_inspected() {
    let project = Project::new("game", "0.3");
    assert!(project.pack(&["game"]).status.success());
    let path = project.path("game-0.1.0.rpak");
    let output = inspect(&path, &[]);
    let shown = lines(&output);
    assert_eq!(shown[..2], ["game 0.1.0", "rune:    ^0.3"]);
    assert!(shown[2].starts_with("size:    "), "{shown:?}");
    assert_eq!(shown[3].len(), "sha256:  ".len() + 64);
    assert_eq!(
        shown[4..],
        [
            "mods:    1",
            "  ui 0.2.0  9 B  not locked  rune: ^0.3",
            "assets:  1 (3 B)",
        ]
    );

    let output = inspect(&path, &["--files"]);
    let shown = lines(&output);
    assert_eq!(shown[7], "files:");
    assert_eq!(shown[8], "  assets/img/a.png  3 B");
    assert_eq!(shown.len(), 12);

    fs::write(&path, "not an rpak").unwrap();
    assert_fails(&inspect(&path, &[]), "game-0.1.0.rpak: ");
    assert_fails(&inspect(&project.path("none.rpak"), &[]), "cannot read");
}

#[test]
fn an_inspected_rpak_cannot_command_the_terminal() {
    let module = rmod::Package::new(
        "[mod]\nname = \"ui\"\nversion = \"0.2.0\"\nentry = \"ui.wasm\"\n".to_owned(),
        b"component".to_vec(),
    )
    .unwrap();
    let lock = format!(
        "version = 1\n[[mod]]\nname = \"ui\"\nversion = \"0.2.0\"\n\
         source = \"registry+https://example.com/\\u001b[2K\"\ncontent_hash = \"{}\"\n",
        module.content_hash()
    );
    let manifest = "[project]\nname = \"a\"\ntitle = \"a\\u001b[2Jb\"\nversion = \"0.1.0\"\n\
                    description = \"one\\nrune: ^9\\u009b1m\"\n[mods]\nui = \"0.2\"\n";
    let package = |asset: &str| {
        Package::new(
            manifest.to_owned(),
            Some(lock.clone()),
            [(Some("ui".to_owned()), module.clone())],
            [(asset.to_owned(), Vec::new())].into(),
        )
    };
    // Paths cannot have any, and the error does not either.
    let error = package("a\u{1b}[1m").unwrap_err().to_string();
    assert!(!error.contains(char::is_control), "{error:?}");
    let package = package("a").unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.rpak");
    fs::write(&path, package.to_archive()).unwrap();

    let output = inspect(&path, &["--files"]);
    let shown = lines(&output);
    assert_eq!(shown[0], "a 0.1.0");
    assert_eq!(shown[1], "title:   a?[2Jb");
    assert_eq!(shown[2], "one?rune: ^9?1m");
    assert_eq!(shown[3], "rune:    any version (none is declared)");
    assert!(shown[7].contains("registry+https://example.com/?[2K"));
    assert!(shown.contains(&"  assets/a  0 B"));
    let controls = |line: &&str| line.contains(char::is_control);
    assert!(!shown.iter().any(controls), "{shown:?}");
}

const SCHEMA: &str = r#"{
    "$schema": "https://json-schema.org/draft/2020-12/schema",
    "type": "object",
    "additionalProperties": false,
    "required": ["text"],
    "properties": {
        "text": { "type": "string" },
        "speed": { "type": "number", "minimum": 0 }
    }
}"#;

/// A project whose mod takes a config, by the schema `schema`.
fn with_config(schema: &str) -> Project {
    let project = Project::new("game", "0.3");
    project.write(
        "ui/rmod.toml",
        "[mod]\nname = \"@alice/ui\"\nversion = \"0.2.0\"\nentry = \"ui.wasm\"\n\
         [config]\nschema = \"config.schema.json\"\n",
    );
    project.write("ui/config.schema.json", schema);
    project
}

#[test]
fn configs_are_checked_and_packed() {
    let project = with_config(SCHEMA);
    assert_fails(
        &project.pack(&["game"]),
        "config/ui.toml is missing: \"text\" is a required property, for `@alice/ui`",
    );

    project.write("game/config/ui.toml", "text = 1\nspeed = -1\n");
    let output = project.pack(&["game"]);
    assert_fails(&output, "config/ui.toml: `text`: 1 is not of type");
    assert_fails(&output, "config/ui.toml: `speed`: -1 is less than");
    project.write("game/config/ui.toml", "text = \n");
    assert_fails(&project.pack(&["game"]), "config/ui.toml: ");
    project.write("game/config/ui.toml", "text = \"a\"\nspeed = nan\n");
    assert_fails(&project.pack(&["game"]), "no such number");

    let config = "# Kept as it is written\ntext = \"a\"\n";
    project.write("game/config/ui.toml", config);
    project.write("game/config/iu.toml", "");
    assert_fails(&project.pack(&["game"]), "`iu` is not in [mods]");
    fs::remove_file(project.path("game/config/iu.toml")).unwrap();
    assert!(!project.path("game-0.1.0.rpak").exists());

    let output = project.pack(&["game"]);
    assert!(output.status.success(), "{output:?}");
    let package = read(&project.path("game-0.1.0.rpak"));
    assert_eq!(package.configs()["ui"], config);
    assert!(package.files().contains_key("mods/ui/config.schema.json"));
}

#[test]
fn a_config_needs_a_mod_with_a_good_schema() {
    let project = with_config("{}");
    assert_fails(&project.pack(&["game"]), "invalid config schema");

    let project = Project::new("game", "0.3");
    project.write("game/config/ui.toml", "");
    assert_fails(&project.pack(&["game"]), "`ui` takes no config");
    project.write(
        "game/rune.toml",
        "[project]\nname = \"game\"\nversion = \"0.1.0\"\n",
    );
    assert_fails(&project.pack(&["game"]), "`ui` is not in [mods]");
}

#[test]
fn configs_name_assets_that_are_there() {
    let project = with_config(
        r##"{
            "$schema": "https://json-schema.org/draft/2020-12/schema",
            "type": "object",
            "properties": {
                "enemies": { "items": { "properties": { "image": { "$ref": "#/$defs/image" } } } }
            },
            "$defs": { "image": { "type": "string", "x-rune-asset": "image" } }
        }"##,
    );
    project.write("game/assets/img/a.png", "png");
    project.write("game/assets/raw/b.png", "png");
    project.write("game/assets/c.txt", "text");
    project.write("game/.rpakignore", "/assets/raw/\n");
    let pack = |image: &str| {
        let config = format!("[[enemies]]\n[[enemies]]\nimage = '{image}'\n");
        project.write("game/config/ui.toml", &config);
        project.pack(&["game"])
    };
    for (image, expected) in [
        ("img/b.png", "there is no file `assets/img/b.png`"),
        ("raw/b.png", "`assets/raw/b.png` is left out of rpaks"),
        ("c.txt", "`c.txt` is not an image"),
        ("../game/assets/img/a.png", "must be a relative path"),
        ("rmod-ui://a.png", "must not contain"),
    ] {
        let output = pack(image);
        assert_fails(&output, "config/ui.toml: `enemies[1].image`: ");
        assert_fails(&output, expected);
    }
    let output = pack("img/a.png");
    assert!(output.status.success(), "{output:?}");
}

#[test]
fn mods_that_only_others_need_are_packed_too() {
    let project = Project::new("game", "0.3");
    let module = |name: &str, more: &str| {
        format!("[mod]\nname = \"{name}\"\nversion = \"1.2.0\"\nentry = \"a.wasm\"\n{more}")
    };
    project.write(
        "ui/rmod.toml",
        &module("ui", "[dependencies]\npaths = \"@bob/paths@1\"\n").replace("a.wasm", "ui.wasm"),
    );
    assert_fails(
        &project.pack(&["game"]),
        "mod `@bob/paths`: required by `ui`",
    );

    let paths = module("@bob/paths", "");
    project.write("paths/rmod.toml", &paths);
    project.write("paths/a.wasm", "component");
    let store = |args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_rune"))
            .args(["scribe", "store"])
            .args(args)
            .current_dir(project.dir.path())
            .env("RUNE_HOME", project.path("home"))
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    };
    store(&["add", "paths"]);
    let output = project.pack(&["game"]);
    assert!(output.status.success(), "{output:?}");
    let package = read(&project.path("game-0.1.0.rpak"));
    assert!(package.files().contains_key("deps/@bob/paths/a.wasm"));
    let output = inspect(&project.path("game-0.1.0.rpak"), &[]);
    let shown = String::from_utf8_lossy(&output.stdout);
    assert!(
        shown.contains("@bob/paths (needed by another mod) 1.2.0"),
        "{shown}"
    );

    // One that needs a config has to be named by the project, which can write it then.
    store(&["remove", "@bob/paths", "1.2.0"]);
    project.write(
        "paths/rmod.toml",
        &format!("{paths}[config]\nschema = \"schema.json\"\n"),
    );
    project.write("paths/schema.json", SCHEMA);
    store(&["add", "paths"]);
    assert_fails(
        &project.pack(&["game"]),
        "add the mod to [mods] in rune.toml",
    );
    let manifest = fs::read_to_string(project.path("game/rune.toml")).unwrap();
    project.write(
        "game/rune.toml",
        &format!("{manifest}paths = \"@bob/paths@1\"\n"),
    );
    project.write("game/config/paths.toml", "text = 'a'\n");
    let output = project.pack(&["game"]);
    assert!(output.status.success(), "{output:?}");
    let package = read(&project.path("game-0.1.0.rpak"));
    assert!(package.files().contains_key("mods/paths/a.wasm"));
}
