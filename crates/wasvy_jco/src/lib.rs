//! Runs wasvy mods with the browser's own wasm engine: a replacement for `wasvy_wasm`, which
//! runs them with wasmtime.
//!
//! `../wasvy_jco_compiler` turns a mod into JavaScript and core wasm with jco. `ts/host.ts` runs
//! that and gives it wasvy's interface, for which it calls [`host::Host`] here.
//!
//! What mods can tell apart is kept as in `wasvy_wasm`, such as a new instance for each run of a
//! system, so that a mod works the same natively.

#![cfg(target_family = "wasm")]

mod host;
mod js;
mod query;
mod system;

use anyhow::Result;
use bevy::asset::{AssetLoader, LoadContext, io::Reader};
use bevy::prelude::*;
use js_sys::Uint8Array;
use std::sync::Arc;
use wasvy_runtime::asset::ModAsset;

/// Adds the loader of mods for [`wasvy_runtime`], whose plugin has to be added first.
pub struct JcoLoaderPlugin;

impl Plugin for JcoLoaderPlugin {
    fn build(&self, app: &mut App) {
        js::init(host::Host);
        app.register_asset_loader(JcoLoader);
    }
}

/// Loads what `../wasvy_jco_compiler` made of a mod. Anything else runs as part of the page.
#[derive(TypePath)]
struct JcoLoader;

impl AssetLoader for JcoLoader {
    type Asset = ModAsset;
    type Settings = ();
    type Error = anyhow::Error;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &(),
        _load_context: &mut LoadContext<'_>,
    ) -> Result<ModAsset> {
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).await?;
        let id = js::load(Uint8Array::from(&bytes[..]))
            .await
            .map_err(js::error)?;
        let module = Module(id.as_f64().expect("`load` returns a number") as u32);
        Ok(ModAsset::new(system::discover(&Arc::new(module))?))
    }

    fn extensions(&self) -> &[&str] {
        &["wasm"]
    }
}

/// A mod in `ts/host.ts`, by its id there.
struct Module(u32);

impl Drop for Module {
    fn drop(&mut self) {
        js::unload(self.0);
    }
}
