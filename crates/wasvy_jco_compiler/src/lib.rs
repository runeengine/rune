//! Compiles mods with the compiler of jco: to JavaScript, and core wasm that the browser compiles.
//! Only `../wasvy_jco` can run what it makes.
//!
//! No crate depends on this one. `cargo xtask-web bundle` builds it as a wasm file of its own, `compiler` in
//! `pkg`, which `../rpak_web/ts/worker.ts` loads only when there is a mod to compile. As a module
//! of `runeengine_rpak_web` or `wasvy_jco` it would be part of their wasm, which every run loads:
//! it is large, and only needed the first time a mod is run.

#![cfg(target_family = "wasm")]

use js_component_bindgen::{
    InstantiationMode, TranspileConfig, TranspileOpts, transpile_with_config,
};
use wasm_bindgen::prelude::*;
use wasmparser::{Parser, Payload};

/// The version of the interface the runtime implements.
const ECS: &str = "0.0.11";

/// Compiles the component `wasm` to one file, for `load` in `../wasvy_jco/ts/host.ts`.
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
    let wasm = lowercase_exports(wasm).map_err(|e| JsError::new(&format!("{e:#}")))?;
    let files = transpile_with_config(&wasm, config)
        .map_err(|e| JsError::new(&format!("{e:#}")))?
        .files;
    check(&files)?;
    Ok(pack(&files))
}

/// The component `wasm` with the names of the functions it exports in lowercase, as `exportName` in
/// `host.ts` expects them: jco panics on names with capitals, such as `my-HTTP-system`.
///
/// Two names of a component cannot differ only in case, so they stay apart.
fn lowercase_exports(wasm: &[u8]) -> wasmparser::Result<Vec<u8>> {
    let mut lowercase = wasm.to_vec();
    // How many modules and components the parser is in. Only the exports of the outermost count.
    let mut depth = 0;
    for payload in Parser::new(0).parse_all(wasm) {
        match payload? {
            Payload::Version { .. } => depth += 1,
            Payload::End(_) => depth -= 1,
            Payload::ComponentExportSection(exports) if depth == 1 => {
                for export in exports {
                    let name = export?.name.name;
                    // Those of interfaces, such as `wasi:cli/run`, stay.
                    if !name.contains(':') {
                        // `name` is a part of `wasm`.
                        let start = name.as_ptr().addr() - wasm.as_ptr().addr();
                        lowercase[start..start + name.len()].make_ascii_lowercase();
                    }
                }
            }
            _ => {}
        }
    }
    Ok(lowercase)
}

/// jco drops the versions of what a component imports, except from the names of functions.
fn check(files: &[(String, Vec<u8>)]) -> Result<(), JsError> {
    let js = files.iter().find(|(name, _)| name == "mod.js");
    let js = js
        .map(|(_, data)| String::from_utf8_lossy(data))
        .unwrap_or_default();
    for import in js.split("\"wasvy:ecs/app@").skip(1) {
        let version = import.split(['"', '#']).next().unwrap_or_default();
        if version != ECS {
            return Err(JsError::new(&format!(
                "it needs wasvy:ecs {version}, not {ECS}"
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
