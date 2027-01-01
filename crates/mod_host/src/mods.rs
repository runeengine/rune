//! Loads mods, and starts each once it is there.

use crate::ModHostPlugin;
use crate::assets::{Loaded, Loader};
use crate::engine::{Engine, Module};
use crate::system::{self, Declaration};
use bevy::asset::io::Reader;
use bevy::asset::{AssetLoader, AssetPath, LoadContext};
use bevy::prelude::*;
use std::collections::HashMap;
use std::sync::Arc;

/// Mods that are to start, in this order. Each does in the frame after it was loaded, so one that takes longer starts
/// after those that come later here.
#[derive(Resource, Default)]
pub struct Mods(Vec<Handle<Mod>>);

impl Mods {
    /// Starts loading the mod at `path`. If that fails, the asset server says so, and nothing else happens.
    pub fn load<'a>(&mut self, server: &AssetServer, path: impl Into<AssetPath<'a>>) {
        self.0.push(server.load(path));
    }
}

/// A mod that was loaded, and what its `setup` declared.
#[derive(Asset, TypePath)]
pub(crate) struct Mod {
    /// Where it was loaded from, for logs.
    path: String,
    module: Arc<Module>,
    systems: Vec<Declaration>,
    /// Why `setup` failed, if it did. What it declared before that counts.
    error: Option<anyhow::Error>,
}

/// Loads mods: components, or in a browser, what `runeengine_mod_compiler` made of them.
#[derive(TypePath)]
struct ModLoader {
    engine: Engine,
    configs: HashMap<String, Arc<str>>,
}

impl AssetLoader for ModLoader {
    type Asset = Mod;
    type Settings = ();
    type Error = anyhow::Error;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &(),
        load_context: &mut LoadContext<'_>,
    ) -> anyhow::Result<Mod> {
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).await?;
        let source = load_context.path().source().as_str();
        let config = source.and_then(|source| self.configs.get(source));
        let config = config.cloned().unwrap_or_else(|| "{}".into());
        let module = self.engine.load(&bytes, config).await?;
        let (systems, result) = module.setup();
        Ok(Mod {
            path: load_context.path().to_string(),
            module: Arc::new(module),
            systems,
            error: result.err(),
        })
    }

    fn extensions(&self) -> &[&str] {
        &["wasm"]
    }
}

pub(crate) fn plugin(app: &mut App, host: &ModHostPlugin) {
    let configs = host.configs.iter();
    let configs = configs.map(|(source, json)| (source.clone(), json.as_str().into()));
    let loader = Loader {
        server: app.world().resource::<AssetServer>().clone(),
        image: host.image.clone(),
    };
    let start = move |world: &mut World| start_loaded(world, &loader);
    app.init_asset::<Mod>()
        .register_asset_loader(ModLoader {
            engine: Engine::new(),
            configs: configs.collect(),
        })
        .init_resource::<Mods>()
        .add_systems(First, start.run_if(|mods: Res<Mods>| !mods.0.is_empty()));
}

/// Adds the systems of the mods that are there by now, and runs those for the start.
fn start_loaded(world: &mut World, loader: &Loader) {
    let mut loaded = Vec::new();
    world.resource_scope(|world, mut mods: Mut<Mods>| {
        let mut assets = world.resource_mut::<Assets<Mod>>();
        mods.0.retain(|handle| match assets.remove(handle) {
            Some(module) => {
                loaded.push(module);
                false
            }
            None => true,
        });
    });
    if loaded.is_empty() {
        return;
    }
    let mut startup = Schedule::new(system::ModStartup);
    for module in loaded {
        let path = &module.path;
        if let Some(error) = module.error {
            error!("setup of the mod `{path}` failed: {error:#}");
        }
        let assets = Arc::new(Loaded::new(loader.clone()));
        let errors = system::add(
            world,
            &mut startup,
            path,
            &module.module,
            &assets,
            &module.systems,
        );
        for error in errors {
            error!("the mod `{path}` is without a system: {error:#}");
        }
        info!("Started the mod `{path}`");
    }
    startup.run(world);
}
