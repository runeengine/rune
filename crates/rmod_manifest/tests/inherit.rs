//! Versions taken from the manifests of other package managers.

use rmod_manifest::{Manifest, inherit_version};
use std::fs;
use std::path::Path;

fn write(dir: &Path, file: &str, contents: &str) {
    let path = dir.join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
}

/// An `rmod.toml` whose `[mod]` has the line `version`.
fn manifest(version: &str) -> String {
    format!("[mod]\nname = \"ui\"\n{version}\nentry = \"ui.wasm\"\n")
}

/// The version of the mod in `dir`, or why it has none.
fn version(dir: &Path) -> Result<String, String> {
    Manifest::from_mod_dir(dir)
        .map(|manifest| manifest.module.version.to_string())
        .map_err(|e| e.to_string())
}

#[track_caller]
fn assert_fails(dir: &Path, message: &str) {
    let error = version(dir).unwrap_err();
    assert!(error.contains(message), "{error}");
}

#[test]
fn from_cargo() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = &tmp.path().join("mods/ui");
    write(
        dir,
        "rmod.toml",
        &manifest("version = { from = \"Cargo.toml\" }"),
    );
    assert_fails(dir, "Cargo.toml");

    write(dir, "Cargo.toml", "[package]\nversion = \"1.2.3-rc.1\"\n");
    assert_eq!(version(dir).unwrap(), "1.2.3-rc.1");
    write(dir, "Cargo.toml", "[package]\nname = \"ui\"\n");
    assert_fails(dir, "no version");

    let inherited = "[package]\nversion.workspace = true\n";
    let workspace = |version: &str| format!("[workspace.package]\nversion = \"{version}\"\n");
    write(dir, "Cargo.toml", inherited);
    write(tmp.path(), "Cargo.toml", &workspace("2.0.0"));
    assert_eq!(version(dir).unwrap(), "2.0.0");
    // A manifest between them that is of no workspace.
    write(
        tmp.path(),
        "mods/Cargo.toml",
        "[package]\nversion = \"9.0.0\"\n",
    );
    assert_eq!(version(dir).unwrap(), "2.0.0");
    write(tmp.path(), "other/Cargo.toml", &workspace("3.0.0"));
    let named = format!("{inherited}workspace = \"../../other\"\n");
    write(dir, "Cargo.toml", &named);
    assert_eq!(version(dir).unwrap(), "3.0.0");
    write(
        dir,
        "Cargo.toml",
        &format!("{inherited}{}", workspace("4.0.0")),
    );
    assert_eq!(version(dir).unwrap(), "4.0.0");
    write(dir, "Cargo.toml", &format!("{inherited}[workspace]\n"));
    assert_fails(dir, "[workspace.package]");
}

#[test]
fn from_npm() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = &tmp.path().join("mod");
    write(
        dir,
        "rmod.toml",
        &manifest("version = { from = \"../package.json\" }"),
    );
    write(
        tmp.path(),
        "package.json",
        r#"{ "name": "ui", "version": "1.2.3" }"#,
    );
    assert_eq!(version(dir).unwrap(), "1.2.3");
    write(tmp.path(), "package.json", r#"{ "private": true }"#);
    assert_fails(dir, "no version");
    write(tmp.path(), "package.json", r#"{ "version": "1.2" }"#);
    assert_fails(dir, "not a semantic version");
}

#[test]
fn from_nothing_else() {
    let tmp = tempfile::tempdir().unwrap();
    for (line, message) in [
        ("version = { from = \"go.mod\" }", "go.mod"),
        ("version = { from = \"/Cargo.toml\" }", "relative"),
        ("version = { from = 1 }", "must be a version"),
        (
            "version = { from = \"Cargo.toml\", x = 1 }",
            "must be a version",
        ),
        ("version = { workspace = true }", "must be a version"),
    ] {
        write(tmp.path(), "rmod.toml", &manifest(line));
        assert_fails(tmp.path(), message);
    }
    // Without the directory, as in an archive.
    let from_cargo = manifest("version = { from = \"Cargo.toml\" }");
    assert!(from_cargo.parse::<Manifest>().is_err());
}

#[test]
fn the_rest_of_the_manifest_is_kept() {
    let tmp = tempfile::tempdir().unwrap();
    write(tmp.path(), "Cargo.toml", "[package]\nversion = \"1.2.3\"\n");
    let inherit = |toml: &str| inherit_version(toml.to_owned(), tmp.path()).unwrap();

    let of = |version: &str| {
        format!("# A mod\n[mod]\nname = \"ui\"\nversion = {version} # its version\n\n[compat]\n")
    };
    assert_eq!(inherit(&of("{ from = \"Cargo.toml\" }")), of("\"1.2.3\""));
    // Not even its formatting is changed without need, which would make it another mod.
    for toml in [of("  '1.0.0'"), "not TOML".to_owned()] {
        assert_eq!(inherit(&toml), toml);
    }

    let dotted = inherit(&manifest("version.from = \"Cargo.toml\""));
    let table = "[mod]\nname = \"ui\"\nentry = \"ui.wasm\"\n[mod.version]\nfrom = \"Cargo.toml\"\n";
    for toml in [dotted, inherit(table)] {
        let manifest: Manifest = toml.parse().unwrap_or_else(|e| panic!("{e}\n{toml}"));
        assert_eq!(manifest.module.version.to_string(), "1.2.3");
    }
}
