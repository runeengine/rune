//! The JSON Schema of `rmod.toml` for text editors, `rmod.schema.json`, against what reads the file. It must
//! never refuse what that takes.

use rmod_manifest::Manifest;
use serde_json::Value;

const SCHEMA: &str = include_str!("../rmod.schema.json");
const MOD: &str = "[mod]\nname = \"a\"\nversion = \"1.0.0\"\nentry = \"a.wasm\"\n";

fn fits(manifest: &str) -> bool {
    let schema: Value = serde_json::from_str(SCHEMA).unwrap();
    let schema = jsonschema::draft202012::new(&schema).unwrap();
    schema.is_valid(&toml::from_str(manifest).unwrap())
}

#[test]
fn it_is_valid() {
    let schema: Value = serde_json::from_str(SCHEMA).unwrap();
    jsonschema::draft202012::meta::validate(&schema).unwrap();
}

#[test]
fn it_takes_what_is_read() {
    let with = |more: &str| format!("{MOD}{more}");
    for manifest in [
        with(""),
        MOD.replace("\"a\"", "\"@a-b/a_-1\""),
        MOD.replace("1.0.0", "1.0.0-rc.1+build.5"),
        MOD.replace("a.wasm", "some dir/a.b/\u{e9}.wasm"),
        with("description = \"A mod\"\n[compat]\n[dependencies]\n"),
        with("[compat]\nrune = \">=0.1, <0.3\"\nOther_1 = \"*\"\n"),
        with("[runtime.rune]\n[runtime.other]\nany = [1, { a = 1.5 }]\n"),
        with("[config]\nschema = \"config.schema.json\"\n"),
        with("[components.a-b_1]\nschema = \"a.json\"\n[components.b]\nschema = \"b/b.json\"\n"),
        with("[components]\n"),
        with("[actions.a-b_1]\n[actions.b]\ndescription = \"B\"\n"),
        with(
            "[components.a]\nschema = \"a.json\"\nsignals.a-b_1 = {}\nactions.b.description = \"B\"\n",
        ),
        with("[dependencies]\na-b = \"@a/b@1.2\"\nb = \"@b/b@ >=1, <3\"\nc = \"1\"\nd = \"*\"\n"),
        with("[dependencies.b]\nversion = \"1\"\n"),
        with(
            "[config]\nschema = \"s.json\"\n[dependencies.b]\npackage = \"@b/b\"\nversion = \"1\"\n\
             config = { a.b = [1], c = 1979-05-27 }\n\
             bind = { d = true, e.f = \"g.\\\"h i\\\"\", e.j = {} }\n",
        ),
    ] {
        manifest.parse::<Manifest>().unwrap();
        assert!(fits(&manifest), "{manifest}");
    }
    // The version is taken from there before the manifest is read.
    for from in ["Cargo.toml", "../package.json"] {
        let version = format!("{{ from = \"{from}\" }}");
        assert!(fits(&MOD.replace("\"1.0.0\"", &version)), "{from}");
    }
}

#[test]
fn it_refuses_common_mistakes() {
    let with = |more: &str| format!("{MOD}{more}");
    for manifest in [
        String::new(),
        MOD.replace("version", "verison"),
        MOD.replace("entry = \"a.wasm\"", ""),
        MOD.replace("\"a\"", "\"My Mod\""),
        MOD.replace("\"a\"", "\"a/b\""),
        MOD.replace("1.0.0", "1.0"),
        MOD.replace("\"1.0.0\"", "{ from = \"pom.xml\" }"),
        MOD.replace("a.wasm", "/a.wasm"),
        MOD.replace("a.wasm", "a//b.wasm"),
        with("[depends]\n"),
        with("[compat]\nrune = 1\n"),
        with("[compat]\n\"a b\" = \"1\"\n"),
        with("[runtime]\nrune = 1\n"),
        with("[config]\n"),
        with("[components.a]\n"),
        with("[components]\na = \"a.json\"\n"),
        with("[components.A]\nschema = \"a.json\"\n"),
        with("[components.a]\nschema = \"a.json\"\nname = \"a\"\n"),
        with("[components.a]\nschema = \"a.json\"\nsignals = [\"b\"]\n"),
        with("[components.a]\nschema = \"a.json\"\nsignals.B = {}\n"),
        with("[components.a]\nschema = \"a.json\"\nactions.b = { name = \"b\" }\n"),
        with("[actions]\na = \"b\"\n"),
        with("[actions.A]\n"),
        with("[signals.a]\n"),
        with("[dependencies]\nb = \"@a/b\"\n"),
        with("[dependencies]\n\"@a/b\" = \"1\"\n"),
        with("[dependencies]\nb = {}\n"),
        with("[dependencies]\nb = { version = \"1\", path = \"b\" }\n"),
        with("[dependencies]\nb = { version = \"1\", package = \"@a/b@1\" }\n"),
        with(
            "[config]\nschema = \"s\"\n[dependencies]\nb = { version = \"1\", bind = { a = false } }\n",
        ),
        with(
            "[config]\nschema = \"s\"\n[dependencies]\nb = { version = \"1\", bind = { a.b = 1 } }\n",
        ),
    ] {
        assert!(!fits(&manifest), "{manifest}");
        manifest.parse::<Manifest>().unwrap_err();
    }
}
