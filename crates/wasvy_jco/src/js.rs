//! `ts/host.ts`, which `cargo xtask-web bundle` builds to where it is next to the runtime.

use crate::host::Host;
use js_sys::Uint8Array;
use wasm_bindgen::prelude::*;

#[wasm_bindgen(raw_module = "./wasvy_jco/js/host.js")]
extern "C" {
    pub fn init(host: Host);

    #[wasm_bindgen(catch)]
    pub async fn load(packed: Uint8Array) -> Result<JsValue, JsValue>;

    pub fn unload(id: u32);

    pub fn setup(id: u32) -> String;

    #[wasm_bindgen(catch)]
    pub fn run(id: u32, system: &str, params: &[i32]) -> Result<(), JsValue>;
}

pub fn error(e: JsValue) -> anyhow::Error {
    match e.dyn_ref::<js_sys::Error>() {
        Some(e) => anyhow::anyhow!("{}", String::from(e.message())),
        None => anyhow::anyhow!("{e:?}"),
    }
}
