//! Compiles mods to Pulley bytecode, which the runtime interprets.
//!
//! Apart from the runtime because the compiler is large and only needed the first time a mod is
//! run: what it gives is kept.

use cranelift_codegen::timing::{Pass, Profiler, set_thread_profiler};
use std::any::Any;
use wasm_bindgen::prelude::*;

/// Measures nothing: the default one asks std for the time, which panics here.
struct NoProfiler;

impl Profiler for NoProfiler {
    fn start_pass(&self, _pass: Pass) -> Box<dyn Any> {
        Box::new(())
    }
}

/// Compiles the component `wasm` for a runtime with the same [`engine::config`].
#[wasm_bindgen]
pub fn compile(wasm: &[u8]) -> Result<Vec<u8>, JsError> {
    set_thread_profiler(Box::new(NoProfiler));
    wasmtime::Engine::new(&engine::config())
        .and_then(|engine| engine.precompile_component(wasm))
        .map_err(|e| JsError::new(&format!("{e:#}")))
}
