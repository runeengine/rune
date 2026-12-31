use flate2::Compression;
use flate2::write::GzEncoder;
use rmod::{Checksum, Error, Limits, Package};
#[cfg(feature = "config")]
use std::collections::BTreeMap;
use std::path::Path;

const MANIFEST: &str = r#"
[mod]
name = "ui"
version = "1.2.3"
entry = "bin/ui.wasm"
"#;

const ENTRY: &[u8] = b"\0asm fake component";

/// Writes a mod directory with a nested entry and an unrelated file.
fn write_mod(dir: &Path) {
    std::fs::create_dir_all(dir.join("bin")).unwrap();
    std::fs::write(dir.join("rmod.toml"), MANIFEST).unwrap();
    std::fs::write(dir.join("bin/ui.wasm"), ENTRY).unwrap();
    std::fs::write(dir.join("notes.txt"), "not packaged").unwrap();
}

/// A gzip-compressed tar of `files`, written as given (no path checks), with each entry's
/// type.
fn raw_archive(files: &[(&str, tar::EntryType, &[u8])]) -> Vec<u8> {
    let mut tar = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::default()));
    for (path, kind, data) in files {
        let mut header = tar::Header::new_gnu();
        let name = &mut header.as_old_mut().name;
        name[..path.len()].copy_from_slice(path.as_bytes());
        header.set_entry_type(*kind);
        header.set_size(data.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        tar.append(&header, *data).unwrap();
    }
    tar.into_inner().unwrap().finish().unwrap()
}

fn regular<'a>(path: &'a str, data: &'a [u8]) -> (&'a str, tar::EntryType, &'a [u8]) {
    (path, tar::EntryType::Regular, data)
}

fn read(archive: &[u8]) -> Result<Package, Error> {
    Package::from_archive(archive, Limits::default())
}

#[test]
fn round_trips_through_archive() {
    let tmp = tempfile::tempdir().unwrap();
    write_mod(&tmp.path().join("src"));

    let package = Package::from_mod_dir(tmp.path().join("src")).unwrap();
    assert_eq!(package.manifest().module.name, "ui");
    assert_eq!(package.entry(), ENTRY);

    let unpacked = read(&package.to_archive()).unwrap();
    assert_eq!(unpacked, package);

    let out = tmp.path().join("out/ui/1.2.3");
    unpacked.unpack(&out).unwrap();
    assert_eq!(
        std::fs::read_to_string(out.join("rmod.toml")).unwrap(),
        MANIFEST
    );
    assert_eq!(std::fs::read(out.join("bin/ui.wasm")).unwrap(), ENTRY);
    // Only the manifest and the entry are packaged.
    assert!(!out.join("notes.txt").exists());
}

#[test]
fn packages_have_the_version_they_inherit() {
    let tmp = tempfile::tempdir().unwrap();
    write_mod(tmp.path());
    let inherited = MANIFEST.replace("\"1.2.3\"", "{ from = \"package.json\" }");
    std::fs::write(tmp.path().join("rmod.toml"), inherited).unwrap();
    std::fs::write(tmp.path().join("package.json"), r#"{ "version": "1.2.3" }"#).unwrap();

    let package = Package::from_mod_dir(tmp.path()).unwrap();
    assert_eq!(package.manifest_toml(), MANIFEST);
    assert_eq!(read(&package.to_archive()).unwrap(), package);
}

#[test]
fn archives_are_deterministic() {
    let tmp = tempfile::tempdir().unwrap();
    write_mod(&tmp.path().join("a"));
    std::thread::sleep(std::time::Duration::from_millis(1100));
    write_mod(&tmp.path().join("b"));

    let a = Package::from_mod_dir(tmp.path().join("a"))
        .unwrap()
        .to_archive();
    let b = Package::from_mod_dir(tmp.path().join("b"))
        .unwrap()
        .to_archive();
    assert_eq!(Checksum::of(&a), Checksum::of(&b));
}

#[test]
fn missing_entry_in_mod_dir() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("rmod.toml"), MANIFEST).unwrap();
    let err = Package::from_mod_dir(tmp.path()).unwrap_err();
    assert!(matches!(err, Error::MissingEntry { .. }), "{err}");
}

#[test]
fn unpack_refuses_existing_dir() {
    let tmp = tempfile::tempdir().unwrap();
    let package = Package::new(MANIFEST.to_owned(), ENTRY.to_vec()).unwrap();
    let err = package.unpack(tmp.path()).unwrap_err();
    assert!(matches!(err, Error::Io { .. }), "{err}");
}

#[test]
fn reads_archive_built_by_other_tools() {
    // Entry order and header format may differ from what `to_archive` writes.
    let archive = raw_archive(&[
        regular("bin/ui.wasm", ENTRY),
        regular("./rmod.toml", MANIFEST.as_bytes()),
    ]);
    assert_eq!(read(&archive).unwrap().entry(), ENTRY);
}

#[test]
fn rejects_invalid_archives() {
    let manifest = regular("rmod.toml", MANIFEST.as_bytes());
    let entry = regular("bin/ui.wasm", ENTRY);
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("not gzip", b"plain bytes".to_vec()),
        ("missing manifest", raw_archive(&[entry])),
        ("missing entry", raw_archive(&[manifest])),
        (
            "extra file",
            raw_archive(&[manifest, entry, regular("notes.txt", b"x")]),
        ),
        ("duplicate", raw_archive(&[manifest, entry, entry])),
        (
            "parent dir",
            raw_archive(&[manifest, entry, regular("../evil", b"x")]),
        ),
        (
            "absolute",
            raw_archive(&[manifest, entry, regular("/evil", b"x")]),
        ),
        (
            "symlink",
            raw_archive(&[manifest, ("bin/ui.wasm", tar::EntryType::Symlink, b"")]),
        ),
        (
            "directory",
            raw_archive(&[("bin/", tar::EntryType::Directory, b""), manifest, entry]),
        ),
    ];
    for (case, archive) in cases {
        let err = read(&archive).unwrap_err();
        assert!(matches!(err, Error::InvalidArchive(_)), "{case}: {err}");
    }

    let bad_manifest = raw_archive(&[regular("rmod.toml", b"[mod]\nname = \"ui\""), entry]);
    let err = read(&bad_manifest).unwrap_err();
    assert!(matches!(err, Error::Manifest(_)), "{err}");
}

#[test]
fn enforces_size_limit() {
    let big = vec![0u8; 1024 * 1024];
    let archive = Package::new(MANIFEST.to_owned(), big).unwrap().to_archive();
    // Highly compressible, so the archive is far smaller than what it expands to.
    assert!(archive.len() < 64 * 1024);

    let limits = Limits {
        max_unpacked_size: 512 * 1024,
    };
    let err = Package::from_archive(&archive, limits).unwrap_err();
    assert!(matches!(err, Error::TooLarge { .. }), "{err}");

    let limits = Limits {
        max_unpacked_size: 2 * 1024 * 1024,
    };
    Package::from_archive(&archive, limits).unwrap();
}

#[test]
fn content_hash_does_not_depend_on_the_archive() {
    let package = Package::new(MANIFEST.to_owned(), ENTRY.to_vec()).unwrap();
    // Same files, archived with other headers and in another order.
    let other = raw_archive(&[
        regular("bin/ui.wasm", ENTRY),
        regular("rmod.toml", MANIFEST.as_bytes()),
    ]);
    assert_ne!(Checksum::of(&other), Checksum::of(&package.to_archive()));
    assert_eq!(read(&other).unwrap().content_hash(), package.content_hash());

    let changed = Package::new(MANIFEST.to_owned(), b"\0asm other".to_vec()).unwrap();
    assert_ne!(changed.content_hash(), package.content_hash());
}

const SCHEMA: &str = r#"{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "type": "object"
}
"#;

fn with_config() -> String {
    format!("{MANIFEST}\n[config]\nschema = \"schemas/config.json\"\n")
}

#[test]
fn a_config_schema_is_part_of_the_package() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("src");
    write_mod(&dir);
    std::fs::write(dir.join("rmod.toml"), with_config()).unwrap();
    let err = Package::from_mod_dir(&dir).unwrap_err();
    assert!(matches!(err, Error::MissingSchema { .. }), "{err}");

    std::fs::create_dir(dir.join("schemas")).unwrap();
    std::fs::write(dir.join("schemas/config.json"), SCHEMA).unwrap();
    let package = Package::from_mod_dir(&dir).unwrap();
    assert_eq!(package.config_schema(), Some(SCHEMA));
    let paths: Vec<_> = package.files().into_keys().collect();
    assert_eq!(paths, ["bin/ui.wasm", "rmod.toml", "schemas/config.json"]);
    assert_eq!(read(&package.to_archive()).unwrap(), package);

    let out = tmp.path().join("out");
    package.unpack(&out).unwrap();
    assert!(!out.join("notes.txt").exists());
    assert_eq!(Package::from_mod_dir(&out).unwrap(), package);

    std::fs::write(out.join("schemas/config.json"), format!("{SCHEMA} ")).unwrap();
    let changed = Package::from_mod_dir(&out).unwrap();
    assert_ne!(changed.content_hash(), package.content_hash());
}

#[test]
fn mods_without_a_config_keep_their_hash() {
    // printf 'a' > ui.wasm, and the manifest below as rmod.toml, then:
    // sha256sum rmod.toml ui.wasm | sort -k 2 | sha256sum
    let manifest = "[mod]\nname = \"ui\"\nversion = \"1.0.0\"\nentry = \"ui.wasm\"\n";
    let package = Package::new(manifest.to_owned(), b"a".to_vec()).unwrap();
    assert_eq!(package.config_schema(), None);
    assert_eq!(
        package.content_hash().to_string(),
        "3d540dbfaa251d5ba5993eb86569a8bbc781b552b10e41468b8e27462906dd6a"
    );
}

#[test]
fn archives_have_the_schema_exactly_if_the_manifest_names_it() {
    let config = with_config();
    let named = regular("rmod.toml", config.as_bytes());
    let not_named = regular("rmod.toml", MANIFEST.as_bytes());
    let entry = regular("bin/ui.wasm", ENTRY);
    let schema = regular("schemas/config.json", SCHEMA.as_bytes());
    read(&raw_archive(&[named, entry, schema])).unwrap();
    for (files, expected) in [
        (vec![named, entry], "missing config schema"),
        (vec![not_named, entry, schema], "unexpected file"),
        (
            vec![named, entry, regular("schemas/config.json", b"\xff")],
            "not UTF-8",
        ),
    ] {
        let err = read(&raw_archive(&files)).unwrap_err().to_string();
        assert!(err.contains(expected), "{err}");
    }

    let err = Package::new(config, ENTRY.to_vec()).unwrap_err();
    assert!(err.to_string().contains("missing config schema"), "{err}");
}

#[test]
fn schemas_of_components_are_part_of_the_package() {
    let manifest = format!(
        "{MANIFEST}\n[components.enemy]\nschema = \"enemy.json\"\n\
         [components.solid]\nschema = \"schemas/solid.json\"\n"
    );
    let named = regular("rmod.toml", manifest.as_bytes());
    let entry = regular("bin/ui.wasm", ENTRY);
    let enemy = regular("enemy.json", SCHEMA.as_bytes());
    let solid = regular("schemas/solid.json", b"{}");
    let package = read(&raw_archive(&[named, entry, enemy, solid])).unwrap();
    assert_eq!(
        package.component_schemas(),
        [("enemy", SCHEMA), ("solid", "{}")].into()
    );
    assert_eq!(package.config_schema(), None);
    assert_eq!(read(&package.to_archive()).unwrap(), package);

    let err = read(&raw_archive(&[named, entry, enemy])).unwrap_err();
    let expected = "missing schema of component `solid` `schemas/solid.json`";
    assert!(err.to_string().contains(expected), "{err}");

    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("ui");
    package.unpack(&dir).unwrap();
    assert_eq!(Package::from_mod_dir(&dir).unwrap(), package);
    std::fs::remove_file(dir.join("enemy.json")).unwrap();
    let err = Package::from_mod_dir(&dir).unwrap_err();
    assert!(matches!(err, Error::MissingSchema { .. }), "{err}");
}

#[cfg(feature = "config")]
#[test]
fn schemas_of_components_are_checked_together() {
    let schema = |more: &str| {
        format!(
            "{{ \"$schema\": \"https://json-schema.org/draft/2020-12/schema\", \"type\": \"object\"{more} }}"
        )
    };
    let check = |schemas: &[String]| {
        let mut manifest = MANIFEST.to_owned();
        let mut files = BTreeMap::from([("bin/ui.wasm".to_owned(), ENTRY.to_vec())]);
        for (i, schema) in schemas.iter().enumerate() {
            manifest += &format!("\n[components.c{i}]\nschema = \"c{i}.json\"\n");
            files.insert(format!("c{i}.json"), schema.clone().into_bytes());
        }
        files.insert("rmod.toml".to_owned(), manifest.into_bytes());
        let package = Package::from_files(files).unwrap();
        let checked = package.check_schemas(rmod::Keywords::default());
        checked.map_err(|e| e.to_string())
    };
    let refused = |schemas: &[String], expected: &str| {
        let err = check(schemas).unwrap_err();
        assert!(err.contains(expected), "{err}");
    };

    check(&[schema(""), schema("")]).unwrap();
    refused(
        &[schema(""), "{}".to_owned()],
        "invalid schema of component `c1` `c1.json`: it must have",
    );
    let project_only = r#", "properties": { "a": { "x-rmod-project-only": true } }"#;
    refused(&[schema(project_only)], "is for configs");

    let patterns = |n: usize| {
        let items: Vec<_> = (0..n).map(|i| format!("\"a{i}\": true")).collect();
        schema(&format!(
            ", \"patternProperties\": {{ {} }}",
            items.join(", ")
        ))
    };
    check(&[patterns(128), patterns(128)]).unwrap();
    refused(&[patterns(128), patterns(129)], "256 patterns");
    let large = |n: usize| schema(&format!(", \"title\": \"{}\"", "a".repeat(n)));
    check(&[large(100 * 1024), large(100 * 1024)]).unwrap();
    refused(&[large(130 * 1024), large(130 * 1024)], "256 KiB");
}
