//! Mods are built with copies of the interface that this crate implements.

use std::fs;
use std::path::Path;

#[test]
fn new_mods_get_the_same_interface() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let read = |path: &str| fs::read_to_string(crates.join(path)).unwrap();
    assert_eq!(
        read("mod_host/wit/wasvy-ecs.wit"),
        read("scribe/template/wit/deps/wasvy-ecs.wit")
    );
}
