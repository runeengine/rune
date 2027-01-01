//! `rune check`, and what commands print with `--format`.

use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

const PROJECT: &str = "[project]\nname = \"game\"\nversion = \"0.1.0\"\n\n[compat]\nrune = \"0.0.3\"\n\n\
                       [mods]\nui = { path = \"mods/ui\" }\n";
const MOD: &str = "[mod]\nname = \"ui\"\nversion = \"0.1.0\"\nentry = \"ui.wasm\"\n\n\
                   [compat]\nrune = \"0.0.3\"\n\n[config]\nschema = \"config.schema.json\"\n\n\
                   [runtime.rune]\nrequires = [\"render2d\"]\n";
const SCHEMA: &str = r#"{
    "$schema": "https://json-schema.org/draft/2020-12/schema",
    "type": "object",
    "properties": { "speed": { "type": "number" } },
    "additionalProperties": false
}"#;

struct Setup(tempfile::TempDir);

impl Setup {
    /// A project in which nothing is wrong, and no toolchain.
    fn new() -> Self {
        let setup = Self(tempfile::tempdir().unwrap());
        setup.write("game/rune.toml", PROJECT);
        setup.write("game/mods/ui/rmod.toml", MOD);
        setup.write("game/mods/ui/ui.wasm", "component");
        setup.write("game/mods/ui/config.schema.json", SCHEMA);
        setup
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.path(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn path(&self, path: &str) -> PathBuf {
        self.0.path().join(path)
    }

    /// Installs a toolchain that has `features`.
    fn install(&self, features: &str) {
        let toml = format!(
            "version = \"0.0.3\"\ncontracts = [1]\nexecutable = \"rune-rt\"\nfeatures = [{features}]\n"
        );
        self.write("home/toolchains/0.0.3/toolchain.toml", &toml);
        self.write("home/toolchains/0.0.3/rune-rt", "");
    }

    fn rune(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_rune"))
            .args(args)
            .current_dir(self.path("game"))
            .env("RUNE_HOME", self.path("home"))
            .env("RUNE_OFFLINE", "1")
            .env_remove("RUNE_REGISTRY")
            .output()
            .unwrap()
    }

    /// What `args` prints as JSON, and its exit code. Nothing else can be on stdout.
    fn json(&self, args: &[&str]) -> (Value, i32) {
        let output = self.rune(&[args, &["--format", "json"]].concat());
        let value = serde_json::from_slice(&output.stdout).unwrap_or_else(|e| {
            panic!("{args:?}: {e}: {output:?}");
        });
        (value, output.status.code().unwrap())
    }
}

fn codes(checked: &Value) -> Vec<&str> {
    let problems = checked["problems"].as_array().unwrap().iter();
    problems.map(|p| p["code"].as_str().unwrap()).collect()
}

#[test]
fn a_project_is_checked_for_the_runtime_it_would_run_with() {
    let setup = Setup::new();
    // Without one, all else is still checked.
    let (checked, code) = setup.json(&["check"]);
    assert_eq!(
        (checked, code),
        (json!({ "runtime": null, "problems": [] }), 0)
    );
    let stderr = setup.rune(&["check"]).stderr;
    assert!(String::from_utf8_lossy(&stderr).contains("no installed runtime"));

    setup.install("\"render\", \"render2d\"");
    let (checked, code) = setup.json(&["check"]);
    assert_eq!(
        (checked, code),
        (json!({ "runtime": "0.0.3", "problems": [] }), 0)
    );
    setup.install("");
    let (checked, code) = setup.json(&["check"]);
    assert_eq!((codes(&checked), code), (vec!["missing-feature"], 1));
    // As `rune run`, with another if one is named.
    let (checked, code) = setup.json(&["+0.0.4", "check"]);
    assert_eq!((codes(&checked), code), (vec!["no-toolchain"], 1));
}

#[test]
fn all_problems_are_found_and_run_says_the_same() {
    let setup = Setup::new();
    setup.install("\"render\", \"render2d\"");
    setup.write("game/mods/ui/rmod.toml", &MOD.replace("0.0.3", "0.0.4"));
    setup.write("game/config/ui.toml", "speed = \"fast\"\nsped = 1\n");
    setup.write(
        "game/scenes/main.toml",
        "[[entity]]\nmods.nope.x = {}\n\n[[entity]]\nrune.nope = {}\n\n\
         [[entity]]\nscene = \"gone\"\n",
    );

    let (checked, code) = setup.json(&["check"]);
    assert_eq!(code, 1);
    assert_eq!(
        codes(&checked),
        [
            "incompatible-mods",
            "invalid-config",
            "invalid-config",
            "invalid-scene",
            "invalid-scene",
            "invalid-scene",
        ],
        "{checked:#}"
    );
    let problems = checked["problems"].as_array().unwrap();
    assert_eq!(problems[1]["file"], "config/ui.toml");
    assert_eq!(problems[5]["file"], "scenes/main.toml");

    let ran = setup.rune(&["run"]);
    assert_eq!(ran.status.code(), Some(1));
    // For what the project prints.
    assert!(ran.stdout.is_empty(), "{ran:?}");
    let told = setup.rune(&["check"]);
    let (ran, told) = (
        String::from_utf8_lossy(&ran.stderr),
        String::from_utf8_lossy(&told.stderr),
    );
    for problem in problems {
        let line = format!("error: {}", problem["message"].as_str().unwrap());
        assert!(ran.contains(&line) && told.contains(&line), "{line}: {ran}");
    }
}

#[test]
fn a_project_that_cannot_be_read_is_a_problem_too() {
    let setup = Setup::new();
    setup.write("game/rune.toml", "[project");
    let (checked, code) = setup.json(&["check"]);
    assert_eq!((codes(&checked), code), (vec!["invalid-project"], 1));
    assert_eq!(checked["problems"][0]["file"], "rune.toml");
    fs::remove_file(setup.path("game/rune.toml")).unwrap();
    assert_eq!(codes(&setup.json(&["check"]).0), ["no-project"]);
    assert_eq!(codes(&setup.json(&["check", "nope"]).0), ["no-project"]);
}

#[test]
fn what_commands_show_can_be_read_by_programs() {
    let setup = Setup::new();
    let (list, code) = setup.json(&["toolchain", "list"]);
    assert_eq!(code, 0);
    assert_eq!(
        list,
        json!({ "installed": [], "linked": [], "project": {
            "requirement": "^0.0.3", "toolchain": null, "not_for_rune": null,
        } })
    );
    setup.install("");
    let (list, _) = setup.json(&["toolchain", "list"]);
    assert_eq!(
        list["installed"],
        json!([{ "version": "0.0.3", "used": true, "yanked": false, "supported": true }])
    );

    assert_eq!(setup.json(&["rpak", "list"]).0["rpaks"], json!([]));
    let (stored, _) = setup.json(&["scribe", "store", "list"]);
    assert_eq!(stored["mods"], json!([]));

    setup.write("game/config/ui.toml", "speed = 2\n");
    let (shown, code) = setup.json(&["config", "show"]);
    assert_eq!(code, 0);
    assert_eq!(
        shown,
        json!({ "mods": [{ "alias": "ui", "name": "ui", "values": [
            { "item": "speed", "value": 2, "from": "config/ui.toml" },
        ] }], "problems": [] })
    );

    let rpak = setup.path("game.rpak");
    let rpak = rpak.to_str().unwrap();
    assert!(setup.rune(&["pack", "--output", rpak]).status.success());
    let (inspected, code) = setup.json(&["rpak", "inspect", rpak, "--files"]);
    assert_eq!(code, 0);
    assert_eq!(inspected["name"], "game");
    assert_eq!(inspected["needs"], "render, render2d");
    assert_eq!(inspected["mods"][0]["alias"], "ui");
    assert!(!inspected["files"].as_array().unwrap().is_empty());
}

#[test]
fn what_fails_is_told_in_the_format_too() {
    let setup = Setup::new();
    let (failed, code) = setup.json(&["rpak", "inspect", "nope.rpak"]);
    assert_eq!(code, 1);
    assert_eq!(failed["error"]["code"], "io");
    setup.write("game/nope.rpak", "not one");
    let (failed, _) = setup.json(&["rpak", "inspect", "nope.rpak"]);
    assert_eq!(failed["error"]["code"], "invalid-rpak");

    let output = setup.rune(&["rpak", "inspect", "missing", "--format", "toon"]);
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.starts_with("error:\n  code: io\n"), "{stdout}");
    assert!(output.stderr.is_empty());
}
