//! `rune run` and `rune pack`, which build the mods of the project's own that are written in Rust.

use rpak::{Limits, Package};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// What is in place of the component before the mod is built.
const OUTDATED: &str = "outdated";

struct Project {
    dir: tempfile::TempDir,
}

impl Project {
    /// A project with a mod that has nothing to download, and whose component is outdated.
    fn new() -> Self {
        let project = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        project.write(
            "rune.toml",
            "[project]\nname = \"game\"\nversion = \"0.1.0\"\n\n[compat]\nrune = \"0.3\"\n\
             [mods]\nui = { path = \"mods/ui\" }\n",
        );
        project.write(
            "mods/ui/rmod.toml",
            "[mod]\nname = \"ui\"\nversion = \"0.2.0\"\nentry = \"ui.wasm\"\n",
        );
        project.write(
            "mods/ui/Cargo.toml",
            "[package]\nname = \"ui\"\nversion = \"0.2.0\"\nedition = \"2024\"\n\
             [lib]\ncrate-type = [\"cdylib\"]\n[workspace]\n",
        );
        project.write("mods/ui/src/lib.rs", "");
        project.write("mods/ui/ui.wasm", OUTDATED);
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

    fn component(&self) -> Vec<u8> {
        fs::read(self.path("mods/ui/ui.wasm")).unwrap()
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_rune"));
        command
            .args(args)
            .arg("--offline")
            .current_dir(self.dir.path())
            .env("RUNE_HOME", self.path("home"))
            .env_remove("CARGO_TARGET_DIR");
        command
    }

    fn rune(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    /// The same where there is no Cargo.
    fn rune_without_cargo(&self, args: &[&str]) -> Output {
        self.command(args)
            .env("PATH", self.path("nothing"))
            .output()
            .unwrap()
    }

    fn packed_component(&self) -> Vec<u8> {
        let archive = fs::read(self.path("game-0.1.0.rpak")).unwrap();
        let package = Package::from_archive(&archive, Limits::default()).unwrap();
        package.mods().next().unwrap().1.entry().to_vec()
    }
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[track_caller]
fn assert_succeeds(output: &Output) {
    assert!(output.status.success(), "{}", stderr(output));
}

#[track_caller]
fn assert_fails(output: &Output, message: &str) {
    let stderr = stderr(output);
    assert!(!output.status.success(), "{stderr}");
    assert!(stderr.contains(message), "{stderr}");
}

/// That `rune run` got as far as looking for a runtime, of which there is none.
#[track_caller]
fn assert_resolved(project: &Project, output: &Output) {
    assert!(!output.status.success());
    let runs = project.path("home/cache/runs");
    assert!(Path::new(&runs).is_dir(), "{}", stderr(output));
    fs::remove_dir_all(runs).unwrap();
}

#[test]
fn mods_are_built_before_they_are_packed() {
    let project = Project::new();
    assert_succeeds(&project.rune(&["pack"]));
    let first = project.packed_component();
    assert!(first.starts_with(b"\0asm"));
    assert_eq!(first, project.component());

    // Again after a change, though there is a component.
    project.write(
        "mods/ui/src/lib.rs",
        "#[unsafe(no_mangle)]\npub static CHANGED: [u8; 7] = *b\"changed\";\n",
    );
    assert_succeeds(&project.rune(&["pack"]));
    assert_ne!(first, project.packed_component());

    // Not with an outdated component if it cannot be built, unless told to.
    let built = project.component();
    fs::remove_file(project.path("game-0.1.0.rpak")).unwrap();
    project.write("mods/ui/src/lib.rs", "not Rust");
    assert_fails(&project.rune(&["pack"]), "--no-build");
    assert!(!project.path("game-0.1.0.rpak").exists());
    assert_succeeds(&project.rune(&["pack", "--no-build"]));
    assert_eq!(project.packed_component(), built);
}

#[test]
fn mods_are_built_before_they_are_run() {
    let project = Project::new();
    assert_resolved(&project, &project.rune(&["run", "--no-build"]));
    assert_eq!(project.component(), OUTDATED.as_bytes());

    fs::remove_file(project.path("mods/ui/ui.wasm")).unwrap();
    assert_fails(&project.rune(&["run", "--no-build"]), "does not exist");
    assert_resolved(&project, &project.rune(&["run"]));
    assert!(project.component().starts_with(b"\0asm"));

    project.write("mods/ui/src/lib.rs", "not Rust");
    assert_fails(&project.rune(&["run"]), "could not build the mod");
    assert!(!project.path("home/cache/runs").exists());
}

#[test]
fn without_cargo_components_can_be_run_but_not_packed() {
    let project = Project::new();
    let output = project.rune_without_cargo(&["run"]);
    assert_resolved(&project, &output);
    assert!(stderr(&output).contains("warning: "), "{}", stderr(&output));
    assert_fails(&project.rune_without_cargo(&["pack"]), "https://rustup.rs");
    assert_succeeds(&project.rune_without_cargo(&["pack", "--no-build"]));
    assert_eq!(project.packed_component(), OUTDATED.as_bytes());

    fs::remove_file(project.path("mods/ui/ui.wasm")).unwrap();
    let output = project.rune_without_cargo(&["run"]);
    assert_fails(&output, "https://rustup.rs");
}

#[test]
fn a_config_schema_is_made_of_the_code() {
    let project = Project::new();
    let example = |schema: &str| {
        let code = format!("fn main() {{ print!(\"{{}}\", r##\"{schema}\"##); }}");
        project.write("mods/ui/examples/config_schema.rs", &code);
    };
    let schema = r#"{
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "type": "object",
        "properties": { "speed": { "type": "number", "maximum": 3, "default": 0.5 } },
        "additionalProperties": false
    }"#;
    example(schema);
    assert_fails(&project.rune(&["pack"]), "under [config]");

    project.write(
        "mods/ui/rmod.toml",
        "[mod]\nname = \"ui\"\nversion = \"0.2.0\"\nentry = \"ui.wasm\"\n\
         [config]\nschema = \"made/config.schema.json\"\n",
    );
    example("{}");
    assert_fails(&project.rune(&["pack"]), "prints no config schema");
    assert!(!project.path("mods/ui/made").exists());

    // Projects are checked by it at once, and editors get it.
    example(schema);
    project.write("config/ui.toml", "speed = 4");
    assert_fails(&project.rune(&["pack"]), "4 is greater than the maximum");
    for path in ["mods/ui/made/config.schema.json", ".rune/schemas/ui.json"] {
        assert_eq!(fs::read_to_string(project.path(path)).unwrap(), schema);
    }
    project.write("config/ui.toml", "speed = 3");
    assert_succeeds(&project.rune(&["pack"]));
}

#[test]
fn component_schemas_are_made_of_the_code() {
    let project = Project::new();
    let example = |schemas: &str| {
        let code = format!("fn main() {{ print!(\"{{}}\", r##\"{schemas}\"##); }}");
        project.write("mods/ui/examples/component_schemas.rs", &code);
    };
    let schema = |fields: &str| {
        format!(
            "{{\n  \"$schema\": \"https://json-schema.org/draft/2020-12/schema\",\n{fields}\n}}\n"
        )
    };
    let enemy =
        schema("  \"type\": \"object\",\n  \"properties\": { \"speed\": { \"maximum\": 3 } }");
    let inner = enemy.trim_end().replace('\n', "\n  ");
    let both = format!("{{\n  \"enemy\": {inner},\n  \"wall\": {inner}\n}}\n");
    example(&both);
    assert_fails(&project.rune(&["pack"]), "a table [components.<name>]");

    let manifest = "[mod]\nname = \"ui\"\nversion = \"0.2.0\"\nentry = \"ui.wasm\"\n\
                    [components]\nenemy.schema = \"made/enemy.json\"\nwall.schema = \"made/wall.json\"\n";
    project.write("mods/ui/rmod.toml", manifest);
    example("[]");
    assert_fails(&project.rune(&["pack"]), "prints no JSON object of schemas");
    example(&format!("{{ \"enemy\": {inner}, \"wall\": {{}} }}"));
    assert_fails(&project.rune(&["pack"]), "prints no schema of `wall`");
    assert!(!project.path("mods/ui/made").exists());

    // Scenes are checked by them at once.
    example(&both);
    project.write("scenes/main.toml", "[[entity]]\nmods.ui.enemy.speed = 4\n");
    assert_fails(&project.rune(&["pack"]), "4 is greater than the maximum");
    for name in ["enemy", "wall"] {
        let path = project.path(&format!("mods/ui/made/{name}.json"));
        assert_eq!(fs::read_to_string(path).unwrap(), enemy);
    }
    project.write("scenes/main.toml", "[[entity]]\nmods.ui.enemy.speed = 3\n");
    assert_succeeds(&project.rune(&["pack"]));
}
