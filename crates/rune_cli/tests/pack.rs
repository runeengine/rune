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
            "needs:   none (1 mod does not say what it needs)",
            "mods:    1",
            "  ui 0.2.0  9 B  not locked  rune: ^0.3  needs: not declared",
            "assets:  1 (3 B)",
        ]
    );

    let output = inspect(&path, &["--files"]);
    let shown = lines(&output);
    assert_eq!(shown[8], "files:");
    assert_eq!(shown[9], "  assets/img/a.png  3 B");
    assert_eq!(shown.len(), 13);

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
    assert!(shown[8].contains("registry+https://example.com/?[2K"));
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
            "$defs": { "image": { "type": "string", "x-rmod-asset": "image" } }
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
fn what_an_rpak_needs_is_what_all_its_mods_require() {
    let project = Project::new("game", "0.3");
    let module = |name: &str, entry: &str, more: &str| {
        format!("[mod]\nname = \"{name}\"\nversion = \"1.2.0\"\nentry = \"{entry}\"\n{more}")
    };
    let requires = |names: &str| format!("[runtime.rune]\nrequires = [{names}]\n");
    project.write(
        "paths/rmod.toml",
        &module("@bob/paths", "a.wasm", &requires("'audio'")),
    );
    project.write("paths/a.wasm", "component");
    let output = Command::new(env!("CARGO_BIN_EXE_rune"))
        .args(["scribe", "store", "add", "paths"])
        .current_dir(project.dir.path())
        .env("RUNE_HOME", project.path("home"))
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");

    let shown = |ui: &str| {
        let ui = format!("[dependencies]\npaths = \"@bob/paths@1\"\n{ui}");
        project.write("ui/rmod.toml", &module("ui", "ui.wasm", &ui));
        let output = project.pack(&["game"]);
        assert!(output.status.success(), "{output:?}");
        let output = inspect(&project.path("game-0.1.0.rpak"), &[]);
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    let needs = |shown: &str| {
        let line = shown.lines().find(|line| line.starts_with("needs: "));
        line.unwrap().to_owned()
    };
    let all = shown(&requires("'render3d', 'input'"));
    assert_eq!(needs(&all), "needs:   render, render3d, input, audio");
    assert!(all.contains("  needs: render, render3d, input\n"), "{all}");
    assert!(all.contains("  needs: audio\n"), "{all}");

    let all = shown("");
    let expected = "needs:   audio (1 mod does not say what it needs)";
    assert_eq!(needs(&all), expected);
    assert!(all.contains("  needs: not declared\n"), "{all}");

    let unknown = needs(&shown(&requires("'sound'")));
    assert!(unknown.starts_with("needs:   unknown (ui: "), "{unknown}");
    assert!(unknown.contains("\"sound\""), "{unknown}");

    // The scenes of the project need something too.
    project.write("game/scenes/main.toml", "[[entity]]\nrune.camera = {}\n");
    let all = needs(&shown(&requires("")));
    assert_eq!(all, "needs:   render, render2d, audio");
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

#[test]
fn mods_configure_those_they_depend_on() {
    let project = with_config(
        r##"{
            "$schema": "https://json-schema.org/draft/2020-12/schema",
            "type": "object",
            "properties": {
                "limit": { "type": "integer" },
                "icon": { "type": "string", "x-rmod-asset": "image" },
                "text": { "type": "string" }
            }
        }"##,
    );
    let manifest = |name: &str, more: &str| {
        format!(
            "[mod]\nname = \"{name}\"\nversion = \"0.2.0\"\nentry = \"ui.wasm\"\n\
             [config]\nschema = \"config.schema.json\"\n{more}"
        )
    };
    let paths = |more: &str| {
        let own = "[dependencies.paths]\npackage = \"@bob/paths\"\nversion = \"0.2\"\n";
        project.write(
            "ui/rmod.toml",
            &manifest("@alice/ui", &format!("{own}{more}")),
        );
    };
    project.write("paths/rmod.toml", &manifest("@bob/paths", ""));
    project.write("paths/ui.wasm", "component");
    project.write(
        "paths/config.schema.json",
        r##"{
            "$schema": "https://json-schema.org/draft/2020-12/schema",
            "type": "object",
            "additionalProperties": false,
            "required": ["max"],
            "properties": {
                "max": { "type": "integer", "maximum": 500 },
                "icon": { "type": "string", "x-rmod-asset": "image" },
                "smooth": { "type": "boolean" },
                "url": { "type": "string", "x-rmod-project-only": true }
            }
        }"##,
    );
    let output = Command::new(env!("CARGO_BIN_EXE_rune"))
        .args(["scribe", "store", "add", "paths"])
        .current_dir(project.dir.path())
        .env("RUNE_HOME", project.path("home"))
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    project.write("game/assets/a.png", "png");

    let config = |text: &str| project.write("game/config/ui.toml", text);
    let fails = |expected: &str| {
        let output = project.pack(&["game"]);
        assert_fails(&output, expected);
        let shown = String::from_utf8_lossy(&output.stderr);
        assert_eq!(shown.trim_end().lines().count(), 1, "{shown}");
    };
    // It is said of the item that the project wrote, not of one that it does not know.
    paths("bind = { max = \"limit\", icon = true }\n");
    config("limit = 800\n");
    fails(
        "config/ui.toml: `limit`: 800 is greater than the maximum of 500, for `@bob/paths`, which \
         gets it as `max` through `@alice/ui`",
    );
    config("");
    fails("config/ui.toml: `limit` is missing: \"max\" is a required property, for `@bob/paths`");
    config("limit = 5\nicon = 'b.png'\n");
    let output = project.pack(&["game"]);
    assert_fails(
        &output,
        "`icon`: there is no file `assets/b.png`, for `@alice/ui`",
    );
    assert_fails(
        &output,
        "`icon`: there is no file `assets/b.png`, for `@bob/paths`",
    );
    config("limit = 5\nicon = 'a.png'\n");
    let output = project.pack(&["game"]);
    assert!(output.status.success(), "{output:?}");

    config("");
    paths("config = { max = 900 }\n");
    fails("`@alice/ui` sets `max` of `@bob/paths`: 900 is greater than");
    paths("config = { max = 5, sped = 1 }\n");
    fails("`@alice/ui` sets `sped` of `@bob/paths`: ");
    for icon in ["a.png", "b.png"] {
        paths(&format!("config = {{ max = 5, icon = \"{icon}\" }}\n"));
        fails("`@alice/ui` sets `icon` of `@bob/paths`: a mod cannot name an asset");
    }
    paths("config = { smooth = true }\n");
    fails("`@bob/paths`, which another mod depends on, needs a config: \"max\" is");
    paths("bind.max = \"limits\"\n");
    // Anything could be there by the schema, but nothing says so.
    assert_fails(
        &project.pack(&["game"]),
        "it has no `limits`, which `bind` passes to `@bob/paths` as `max`",
    );

    paths("config = { max = 5, url = \"x\" }\n");
    fails("only the project can decide `url` of `@bob/paths`, but `@alice/ui` writes it");
    paths("config = { max = 5 }\nbind.url = \"text\"\n");
    config("text = 'x'\n");
    let output = project.pack(&["game"]);
    assert!(output.status.success(), "{output:?}");
    config("");

    // The project can write what the mod leaves.
    paths("config = { max = 5 }\n");
    let toml = fs::read_to_string(project.path("game/rune.toml")).unwrap();
    project.write(
        "game/rune.toml",
        &format!("{toml}paths = \"@bob/paths@0.2\"\n"),
    );
    project.write("game/config/paths.toml", "smooth = true\nurl = 'x'\n");
    let output = project.pack(&["game"]);
    assert!(output.status.success(), "{output:?}");
    project.write("game/config/paths.toml", "max = 5\n");
    fails("config/paths.toml: `max` is already written by `@alice/ui`");

    // Where all of that is from can be shown, also if it is not valid.
    let show = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_rune"))
            .args(["config", "show", "--project", "game", "--offline"])
            .args(args)
            .current_dir(project.dir.path())
            .env("RUNE_HOME", project.path("home"))
            .output()
            .unwrap()
    };
    paths("config = { smooth = true }\nbind = { max = \"limit\", icon = true }\n");
    config("limit = 800\n");
    project.write("game/config/paths.toml", "url = 'x'\n");
    let output = show(&[]);
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "# @bob/paths, which the project calls paths\n\
         max = 800      # config/ui.toml: limit, through @alice/ui\n\
         smooth = true  # @alice/ui\n\
         url = \"x\"      # config/paths.toml\n\
         \n\
         # @alice/ui, which the project calls ui\n\
         limit = 800  # config/ui.toml\n"
    );
    assert_fails(&output, "`limit`: 800 is greater than the maximum of 500");
    config("limit = 5\n");
    for name in ["ui", "@alice/ui"] {
        let output = show(&[name]);
        assert!(output.status.success(), "{output:?}");
        let shown = String::from_utf8_lossy(&output.stdout).into_owned();
        assert!(shown.ends_with("limit = 5  # config/ui.toml\n"), "{shown}");
        assert_eq!(shown.lines().count(), 2, "{shown}");
    }
    assert_fails(&show(&["other"]), "the project has no mod `other`");
}

#[test]
fn a_config_can_be_started_from_a_file() {
    let project = Project::new("game", "0.3");
    let new = |alias: &str| {
        Command::new(env!("CARGO_BIN_EXE_rune"))
            .args(["config", "new", alias, "--project", "game", "--offline"])
            .current_dir(project.dir.path())
            .env("RUNE_HOME", project.path("home"))
            .output()
            .unwrap()
    };
    assert_fails(&new("other"), "there is no mod `other`");
    assert_fails(&new("ui"), "takes no config");
    assert!(!project.path("game/config").exists());

    let manifest = fs::read_to_string(project.path("ui/rmod.toml")).unwrap();
    let config = "[config]\nschema = \"config.schema.json\"\n";
    project.write("ui/rmod.toml", &(manifest + config));
    let schema = r#"{
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "type": "object",
        "properties": { "speed": { "type": "number", "default": 0.5 } },
        "required": ["speed"]
    }"#;
    project.write("ui/config.schema.json", schema);
    // Also for a config that is not valid yet.
    let output = new("ui");
    assert!(output.status.success(), "{output:?}");
    let text = fs::read_to_string(project.path("game/config/ui.toml")).unwrap();
    let schema_path = text.lines().next().unwrap().strip_prefix("#:schema ");
    let schema_path = project.path("game/config").join(schema_path.unwrap());
    assert_eq!(fs::read_to_string(schema_path).unwrap(), schema);
    let ignored = fs::read_to_string(project.path("game/.rune/.gitignore")).unwrap();
    assert!(ignored.lines().any(|line| line == "*"), "{ignored}");

    assert_fails(&project.pack(&["game"]), "\"speed\" is a required property");
    project.write("game/config/ui.toml", &text.replace("#speed", "speed"));
    let output = project.pack(&["game"]);
    assert!(output.status.success(), "{output:?}");
    let packed = read(&project.path("game-0.1.0.rpak"));
    assert!(!packed.files().keys().any(|file| file.contains(".rune")));

    assert_fails(&new("ui"), "already exists");
}

/// A project whose mod has the component `enemy`.
fn with_component() -> Project {
    let project = Project::new("game", "0.3");
    project.write(
        "ui/rmod.toml",
        "[mod]\nname = \"@alice/ui\"\nversion = \"0.2.0\"\nentry = \"ui.wasm\"\n\
         [components.enemy]\nschema = \"enemy.schema.json\"\n\
         signals.hit = {}\nactions.wake = { description = \"Wakes it\" }\n\
         [actions.add]\n",
    );
    project.write(
        "ui/enemy.schema.json",
        r#"{
            "$schema": "https://json-schema.org/draft/2020-12/schema",
            "type": "object",
            "additionalProperties": false,
            "required": ["speed"],
            "properties": {
                "speed": { "type": "number" },
                "image": { "type": "string", "x-rmod-asset": "image" }
            }
        }"#,
    );
    project
}

#[test]
fn scenes_are_checked_and_packed() {
    let project = with_component();
    let pack = |scene: &str| {
        project.write("game/scenes/main.toml", scene);
        project.pack(&["game"])
    };
    let output = pack(
        "[[entity]]\n[[entity]]\nname = 'boss'\nmods.ui.enemy = { speed = 'fast', image = 'a.png' }\n\
         rune.transform = { position = [1] }\n[[entity]]\nmods.ui.enemy = {}\n",
    );
    let boss = "scenes/main.toml: entity 2 (\"boss\"): ";
    for expected in [
        &format!(
            "{boss}`mods.ui.enemy.speed`: \"fast\" is not of type \"number\", for `@alice/ui`"
        ),
        &format!("{boss}`mods.ui.enemy.image`: there is no file `assets/a.png`"),
        &format!("{boss}`rune.transform.position`: "),
        "entity 3: `mods.ui.enemy`: \"speed\" is a required property",
    ] {
        assert_fails(&output, expected);
    }
    for (entity, expected) in [
        (
            "mods.iu.enemy = {}",
            "no such mod in [mods] of rune.toml, which has `ui`",
        ),
        (
            "mods.ui.foe = {}",
            "there is no `mods.ui.foe`: `@alice/ui` has `enemy`",
        ),
        (
            "rune.trans = {}",
            "Rune has `camera`, `sprite`, `transform`",
        ),
        (
            "rune.sprite = {}",
            "`rune.sprite`: \"image\" is a required property",
        ),
        (
            "rune.sprite.image = 'b.png'",
            "there is no file `assets/b.png`",
        ),
        ("rune.camera.zoom = 2", "`rune.camera`: "),
        ("scene = { name = 'camp' }", "`scene` must be a string"),
        (
            "scene = 'camp'",
            "`scene`: there is no scene `camp`, but `main`",
        ),
        ("rnue.camera = {}", "there is no `rnue`"),
        ("mods = 1", "`mods` must be a table"),
    ] {
        let output = pack(&format!("[[entity]]\n{entity}\n"));
        assert_fails(&output, "scenes/main.toml: entity 1: ");
        assert_fails(&output, expected);
    }
    // What is in all scenes is checked, not only in the first.
    project.write("game/scenes/camp.toml", "[[entity]]\nrune.a = {}\n");
    assert_fails(&pack("[[entity]]\n"), "scenes/camp.toml: entity 1: ");
    fs::remove_file(project.path("game/scenes/camp.toml")).unwrap();
    project.write("game/scenes/Camp.toml", "");
    assert_fails(&pack(""), "`scenes/Camp.toml` is not named");
    fs::remove_file(project.path("game/scenes/Camp.toml")).unwrap();
    assert!(!project.path("game-0.1.0.rpak").exists());

    project.write("game/assets/a.png", "png");
    let scene = "# Kept\n[[entity]]\nmods.ui.enemy = { speed = 1, image = 'a.png' }\nrune.camera = {}\n\
                 rune.transform = { position = [1, 2.5], rotation = 90, scale = [1, 2, 3] }\n";
    let output = pack(scene);
    assert!(output.status.success(), "{output:?}");
    let path = project.path("game-0.1.0.rpak");
    assert_eq!(read(&path).scenes()["main"], scene);
    assert!(lines(&inspect(&path, &[])).contains(&"scenes:  main"));
}

#[test]
fn what_scenes_join_is_checked() {
    let project = with_component();
    let button = "mods.ui.enemy = { speed = 1 }";
    for (joined, expected) in [
        (
            "hurt = [{ do = 'mods.ui.enemy.wake' }]",
            "`on.mods.ui.enemy.hurt`: `@alice/ui` has no such signal for `enemy`, but `hit`",
        ),
        (
            "hit = [{ do = 'mods.ui.enemy.walk' }]",
            "`on.mods.ui.enemy.hit`: `mods.ui.enemy.walk`: `@alice/ui` has no such action for `enemy`, but `wake`",
        ),
        (
            "hit = [{ do = 'mods.ui.ad' }]",
            "`on.mods.ui.enemy.hit`: `mods.ui.ad`: `@alice/ui` has no such action itself, but `add`",
        ),
        (
            "hit = [{ do = 'mods.iu.add' }]",
            "`mods.iu.add`: there is no such mod in [mods] of rune.toml, which has `ui`",
        ),
        (
            "hit = [{ to = 'b', do = 'mods.ui.enemy.wake' }]",
            "no entity in this scene is called \"b\"",
        ),
    ] {
        let scene = format!("[[entity]]\n{button}\non.mods.ui.enemy.{joined}\n");
        project.write("game/scenes/main.toml", &scene);
        let output = project.pack(&["game"]);
        assert_fails(&output, "scenes/main.toml: entity 1: ");
        assert_fails(&output, expected);
    }
}

#[test]
fn other_runtimes_that_the_project_names_can_have_components() {
    let project = with_component();
    project.write("game/scenes/main.toml", "[[entity]]\nother.light = {}\n");
    assert_fails(&project.pack(&["game"]), "there is no `other`");
    let manifest = fs::read_to_string(project.path("game/rune.toml")).unwrap();
    let named = manifest.replace("[compat]\n", "[compat]\nother = \"1\"\n");
    assert_ne!(named, manifest);
    project.write("game/rune.toml", &named);
    let output = project.pack(&["game"]);
    assert!(output.status.success(), "{output:?}");
}

#[test]
fn editors_get_a_schema_of_scenes() {
    let project = with_component();
    let schema_path = project.path("game/.rune/scene.schema.json");
    assert!(project.pack(&["game"]).status.success());
    assert!(!schema_path.exists());

    let manifest = fs::read_to_string(project.path("game/rune.toml")).unwrap();
    let named = manifest.replace("[compat]\n", "[compat]\nother = \"1\"\n");
    project.write("game/rune.toml", &named);
    // Also for a scene that is not valid yet.
    project.write("game/scenes/main.toml", "[[entity]]\nrune.a = {}\n");
    assert!(!project.pack(&["game"]).status.success());
    let schema = fs::read_to_string(schema_path).unwrap();
    let schema = jsonschema::draft202012::new(&serde_json::from_str(&schema).unwrap()).unwrap();

    // It says the same as `rune` does.
    project.write("game/assets/a.png", "png");
    for (entity, is_valid) in [
        ("name = 'a'", true),
        ("mods.ui.enemy = { speed = 1, image = 'a.png' }", true),
        ("rune = { camera = {}, sprite.image = 'a.png' }", true),
        (
            "rune.transform = { position = [1, 2.5], scale = [1, 2, 3] }",
            true,
        ),
        ("other.light = { any = 1 }", true),
        (
            "name = 'a'\nmods.ui.enemy.speed = 1\n\
             on.mods.ui.enemy.hit = [{ do = 'mods.ui.enemy.wake' }, { to = 'a', do = 'mods.ui.enemy.wake' }]",
            true,
        ),
        ("mods.ui.enemy.speed = 1\non.mods.ui.enemy.hit = []", true),
        (
            "mods.ui.enemy.speed = 1\non.mods.ui.enemy.hit = [{ do = 'mods.ui.add' }]",
            true,
        ),
        (
            "mods.ui.enemy.speed = 1\non.mods.ui.enemy.hit = [{ do = 'mods.ui.ad' }]",
            false,
        ),
        (
            "mods.ui.enemy.speed = 1\non.mods.ui.enemy.hit = [{}]",
            false,
        ),
        ("mods.ui.enemy.speed = 1\non.mods.ui.enemy.hurt = []", false),
        (
            "mods.ui.enemy.speed = 1\non.mods.ui.enemy.hit = [{ do = 'mods.ui.enemy.walk' }]",
            false,
        ),
        ("on.rune.camera.on = []", false),
        ("name = 1", false),
        ("mods.ui.enemy = {}", false),
        ("mods.ui.foe = {}", false),
        ("mods.iu.enemy = {}", false),
        ("rune.transform.position = [1]", false),
        ("rune.transform.scale = [1]", false),
        ("rune.trans = {}", false),
        ("other.light = 1", false),
        ("rnue.camera = {}", false),
    ] {
        let scene = format!("[[entity]]\n{entity}\n");
        assert_eq!(
            schema.is_valid(&rpak::config_to_json(&scene).unwrap()),
            is_valid,
            "{entity}"
        );
        project.write("game/scenes/main.toml", &scene);
        let output = project.pack(&["game"]);
        assert_eq!(output.status.success(), is_valid, "{entity}: {output:?}");
    }
}

#[test]
fn a_project_without_mods_has_scenes_too() {
    let project = Project::new("game", "0.3");
    project.write(
        "game/rune.toml",
        "[project]\nname = \"game\"\nversion = \"0.1.0\"\n[compat]\nrune = \"0.3\"\n",
    );
    project.write("game/scenes/main.toml", "[[entity]]\nrune.camera = {}\n");
    let output = project.pack(&["game"]);
    assert!(output.status.success(), "{output:?}");
    assert!(project.path("game/.rune/scene.schema.json").is_file());
}

#[test]
fn a_scene_cannot_be_in_itself() {
    let project = with_component();
    let has = |names: &[&str]| {
        let entities = names
            .iter()
            .map(|name| format!("[[entity]]\nscene = '{name}'\n"));
        entities.collect::<String>()
    };
    project.write("game/scenes/main.toml", &has(&["camp", "tent", "camp"]));
    project.write("game/scenes/camp.toml", &has(&["tent", "tent"]));
    project.write("game/scenes/tent.toml", "[[entity]]\n");
    let output = project.pack(&["game"]);
    assert!(output.status.success(), "{output:?}");

    project.write("game/scenes/tent.toml", &has(&["tent"]));
    let itself = "scenes/tent.toml: entity 1: `scene`: `tent` would be in itself: it has `tent`";
    assert_fails(&project.pack(&["game"]), itself);
    // Also in those that `main` does not have: a mod can show them.
    project.write("game/scenes/main.toml", "");
    project.write("game/scenes/tent.toml", &has(&["bed"]));
    project.write("game/scenes/bed.toml", &has(&["camp"]));
    let output = project.pack(&["game"]);
    assert_fails(
        &output,
        "scenes/camp.toml: entity 2: `scene`: `camp` would be in itself: it has `tent`, which has `bed`, \
         which has `camp`",
    );
    assert_fails(&output, "scenes/bed.toml: entity 1: ");
}
