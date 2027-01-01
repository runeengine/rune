#![doc = include_str!("../README.md")]

#[cfg_attr(target_family = "wasm", path = "browser.rs")]
#[cfg_attr(not(target_family = "wasm"), path = "native.rs")]
mod engine;
mod event;
mod names;
mod query;
mod resource;
mod system;
mod world;

use bevy::asset::{AssetLoader, LoadContext, io::Reader};
use bevy::prelude::*;
use engine::Engine;
use std::collections::HashMap;
use std::sync::Arc;
use wasvy_runtime::asset::ModAsset;

/// Adds the loader of mods for [`wasvy_runtime`], whose plugin has to be added first.
#[derive(Default)]
pub struct ModHostPlugin {
    /// The JSON of each mod's config, by the name of the asset source that the mod is loaded from. It is
    /// not checked. A mod without one gets `{}`.
    pub configs: HashMap<String, String>,
}

impl Plugin for ModHostPlugin {
    fn build(&self, app: &mut App) {
        let configs = self.configs.iter();
        app.add_plugins(event::plugin);
        app.register_asset_loader(ModLoader {
            engine: Engine::new(),
            configs: configs
                .map(|(source, json)| (source.clone(), json.as_str().into()))
                .collect(),
        });
    }
}

/// Loads mods: components, or in a browser, what `wasvy_jco_compiler` made of them.
#[derive(TypePath)]
struct ModLoader {
    engine: Engine,
    configs: HashMap<String, Arc<str>>,
}

impl AssetLoader for ModLoader {
    type Asset = ModAsset;
    type Settings = ();
    type Error = anyhow::Error;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &(),
        load_context: &mut LoadContext<'_>,
    ) -> anyhow::Result<ModAsset> {
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).await?;
        let source = load_context.path().source().as_str();
        let config = source.and_then(|source| self.configs.get(source));
        let config = config.cloned().unwrap_or_else(|| "{}".into());
        let module = self.engine.load(&bytes, config).await?;
        Ok(ModAsset::new(system::discover(module)))
    }

    fn extensions(&self) -> &[&str] {
        &["wasm"]
    }
}
