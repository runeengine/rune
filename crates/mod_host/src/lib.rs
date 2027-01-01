#![doc = include_str!("../README.md")]

#[cfg_attr(target_family = "wasm", path = "browser.rs")]
#[cfg_attr(not(target_family = "wasm"), path = "native.rs")]
mod engine;
mod query;
mod system;
mod world;

use bevy::asset::{AssetLoader, LoadContext, io::Reader};
use bevy::prelude::*;
use engine::Engine;
use wasvy_runtime::asset::ModAsset;

/// Adds the loader of mods for [`wasvy_runtime`], whose plugin has to be added first.
pub struct ModHostPlugin;

impl Plugin for ModHostPlugin {
    fn build(&self, app: &mut App) {
        app.register_asset_loader(ModLoader(Engine::new()));
    }
}

/// Loads mods: components, or in a browser, what `wasvy_jco_compiler` made of them.
#[derive(TypePath)]
struct ModLoader(Engine);

impl AssetLoader for ModLoader {
    type Asset = ModAsset;
    type Settings = ();
    type Error = anyhow::Error;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &(),
        _load_context: &mut LoadContext<'_>,
    ) -> anyhow::Result<ModAsset> {
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).await?;
        let module = self.0.load(&bytes).await?;
        Ok(ModAsset::new(system::discover(module)))
    }

    fn extensions(&self) -> &[&str] {
        &["wasm"]
    }
}
