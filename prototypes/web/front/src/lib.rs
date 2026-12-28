//! The part of the front that is shared with native: reading an rpak and checking that this
//! runtime can run it. `www/worker.js` does the rest.

use js_sys::{Array, Object, Reflect, Uint8Array};
use rpak::{Limits, Package};
use semver::{Version, VersionReq};
use wasm_bindgen::prelude::*;

/// Reads the rpak `archive` and checks that Rune `version` can run it, if one is given.
///
/// Returns `{ name, files: [{ path, data }], mods: [{ name, hash, component }] }`. The mods are
/// in the order they are loaded, and their components, still to be compiled, not in `files`.
#[wasm_bindgen]
pub fn open(archive: &[u8], version: Option<String>) -> Result<Object, JsError> {
    let version: Option<Version> = version.map(|version| version.parse()).transpose()?;
    let package = Package::from_archive(archive, Limits::default())?;
    let project = &package.manifest().project;
    check("the project", project.rune.as_ref(), version.as_ref())?;

    let entries: Vec<String> = package.mods().map(Package::entry_path).collect();
    let files = Array::new();
    for (path, data) in package.files() {
        if !entries.contains(&path) {
            files.push(&object(&[
                ("path", path.into()),
                ("data", Uint8Array::from(data).into()),
            ]));
        }
    }

    let mods = Array::new();
    for module in package.mods() {
        let name = &module.manifest().module.name;
        let compat = module.manifest().compat.rune.as_ref();
        check(&format!("mod `{name}`"), compat, version.as_ref())?;
        mods.push(&object(&[
            ("name", name.into()),
            ("hash", module.content_hash().to_string().into()),
            ("component", Uint8Array::from(module.entry()).into()),
        ]));
    }
    Ok(object(&[
        ("name", (&project.name).into()),
        ("files", files.into()),
        ("mods", mods.into()),
    ]))
}

fn check(
    what: &str,
    requirement: Option<&VersionReq>,
    version: Option<&Version>,
) -> Result<(), JsError> {
    match requirement.zip(version) {
        Some((requirement, version)) if !requirement.matches(version) => Err(JsError::new(
            &format!("{what} needs Rune `{requirement}`, but this runtime is {version}"),
        )),
        _ => Ok(()),
    }
}

fn object(fields: &[(&str, JsValue)]) -> Object {
    let object = Object::new();
    for (key, value) in fields {
        Reflect::set(&object, &(*key).into(), value).expect("a new object takes any field");
    }
    object
}
