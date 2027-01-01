//! What is written more than once of the interface that this crate implements.

use std::fs;
use std::path::Path;

fn read(path: &str) -> String {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    fs::read_to_string(crates.join(path)).unwrap()
}

/// Each crate has to be whole when it is published, so there is a copy.
#[test]
fn the_library_has_the_same_interface() {
    assert_eq!(
        read("mod_host/wit/rmod-api.wit"),
        read("rune_mod/wit/rmod-api.wit")
    );
}

#[test]
fn its_version_is_the_same_everywhere() {
    let wit = read("mod_host/wit/rmod-api.wit");
    let version = wit.split_once("package rmod:api@").unwrap().1;
    let version = version.split_once(';').unwrap().0;
    let written = format!("const API: &str = \"{version}\";");
    for file in ["mod_host/src/native.rs", "wasvy_jco_compiler/src/lib.rs"] {
        assert!(read(file).contains(&written), "{file}");
    }
}
