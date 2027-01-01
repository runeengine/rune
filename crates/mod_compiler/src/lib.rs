//! Compiles mods with the compiler of jco: to JavaScript, and core wasm that the browser compiles.
//! Only `../mod_host` can run what it makes.
//!
//! No crate depends on this one. `cargo xtask-web bundle` builds it as a wasm file of its own, `compiler` in
//! `pkg`, which `../rpak_web/ts/worker.ts` loads only when there is a mod to compile. As a module
//! of `runeengine_rpak_web` or `mod_host` it would be part of their wasm, which every run loads:
//! it is large, and only needed the first time a mod is run.

#![cfg(target_family = "wasm")]

use js_component_bindgen::{
    InstantiationMode, TranspileConfig, TranspileOpts, transpile_with_config,
};
use wasm_bindgen::prelude::*;

/// The version of `rmod:api` that the runtime has.
const API: &str = "0.1.0";

/// Compiles the component `wasm` to one file, for `load` in `../mod_host/ts/host.ts`.
#[wasm_bindgen]
pub fn compile(wasm: &[u8]) -> Result<Vec<u8>, JsError> {
    let options = TranspileOpts::builder()
        .name("mod".to_owned())
        .instantiation_mode(InstantiationMode::Sync)
        .no_typescript(true)
        .nodejs_compat_disabled(true)
        .build();
    let config = TranspileConfig::builder()
        .opts(options)
        // Mods are not asynchronous, and call the runtime for each component of each entity.
        .perf_sync_fast_path(true)
        .build();
    let files = transpile_with_config(wasm, config)
        .map_err(|e| JsError::new(&format!("{e:#}")))?
        .files;
    check(&files)?;
    Ok(pack(&files))
}

/// jco drops the versions of what a component imports, except from the names of functions.
fn check(files: &[(String, Vec<u8>)]) -> Result<(), JsError> {
    let js = files.iter().find(|(name, _)| name == "mod.js");
    let js = js
        .map(|(_, data)| String::from_utf8_lossy(data))
        .unwrap_or_default();
    for import in js.split("\"rmod:api/app@").skip(1) {
        let version = import.split(['"', '#']).next().unwrap_or_default();
        if version != API {
            return Err(JsError::new(&format!(
                "it needs rmod:api {version}, and this runtime has {API}: build it again"
            )));
        }
    }
    Ok(())
}

/// The length of the index (u32, little endian), the index as JSON, then the files.
fn pack(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let index: Vec<_> = files
        .iter()
        .map(|(name, data)| (name, data.len()))
        .collect();
    let index = serde_json::to_vec(&index).expect("names and numbers are JSON");
    let length = u32::try_from(index.len()).expect("a component has few modules");
    let mut packed = length.to_le_bytes().to_vec();
    packed.extend(index);
    for (_, data) in files {
        packed.extend(data);
    }
    packed
}
