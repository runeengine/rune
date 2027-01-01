//! Loading mods from their own directories.
//!
//! wasvy loads mods through the [`AssetServer`](bevy::asset::AssetServer), so each mod
//! directory is registered as an asset source named `rmod-<name>` and its entry is loaded
//! from there (`rmod-<name>://<entry>`). Mods therefore do not have to live in the project's
//! assets directory: they may be anywhere, such as the shared mod store.
//!
//! What the project configures of a mod is a component of an entity of its own, which the mod asks for
//! as for any other (see [`ModConfig`]). Those and the entities of the project's scene are there before any mod is
//! loaded.

use super::reader::{self, DirReader};
use super::scene::{self, Scenes};
use bevy::app::{App, Startup};
use bevy::asset::AssetApp;
use bevy::asset::io::{AssetSource, AssetSourceBuilder, AssetSourceId};
use bevy::ecs::reflect::AppTypeRegistry;
use bevy::ecs::resource::Resource;
use bevy::ecs::schedule::IntoScheduleConfigs;
use bevy::ecs::system::Res;
use bevy::log::error;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use wasvy::runtime as wasvy_runtime;
use wasvy_runtime::component::insert_component;
use wasvy_runtime::prelude::{Mods, RuntimeCommands};
use wasvy_runtime::serialize::CodecResource;

/// A mod to load at startup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModSource {
    /// Name of the mod. Must be usable in an asset source name, as rmod names are.
    pub name: String,
    /// Absolute path of the mod directory.
    pub dir: PathBuf,
    /// Wasm component to load, relative to `dir`.
    pub entry: PathBuf,
    /// What the project configures of it, if it takes a config.
    pub config: Option<ModConfig>,
}

/// The config that a project gives a mod.
///
/// Before any mod is loaded, it is the only component of an entity, `rune:config/<name>`. No Rust
/// type stands behind it: mods get the JSON as it is here, by a query for that path. It is not
/// checked, neither for being JSON nor by the mod's schema: whoever resolves the mods does that.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModConfig {
    /// The mod's own name, such as `@alice/physics`: [`ModSource::name`] is what the project calls
    /// it, which the mod cannot know.
    pub name: String,
    pub json: String,
}

impl ModConfig {
    /// What the component is called.
    fn type_path(&self) -> String {
        format!("rune:config/{}", self.name)
    }
}

impl ModSource {
    fn source_id(&self) -> String {
        format!("rmod-{}", self.name)
    }

    /// Asset path of the entry component, in the mod's own asset source.
    fn entry_asset_path(&self) -> String {
        let entry = self.entry.to_string_lossy().replace('\\', "/");
        format!("{}://{entry}", self.source_id())
    }
}

/// Asset paths of the mods to load at startup.
#[derive(Resource)]
struct ModEntries(Vec<String>);

/// Configs of the mods to load at startup.
#[derive(Resource)]
struct ModConfigs(Vec<ModConfig>);

/// Registers an asset source for each mod. Must run before `AssetPlugin` is added.
pub(crate) fn register_mod_sources(
    app: &mut App,
    mods: &[ModSource],
    reader: Option<&Arc<DirReader>>,
) {
    for module in mods {
        let id = AssetSourceId::new(Some(module.source_id()));
        if let Some(reader) = reader {
            app.register_asset_source(id, reader::source(reader, module.dir.clone()));
            continue;
        }
        let dir = module.dir.to_string_lossy().into_owned();
        // Read-only: mods are never written through the asset server.
        let source = AssetSourceBuilder::new(AssetSource::get_default_reader(dir.clone()))
            .with_watcher(AssetSource::get_default_watcher(
                dir,
                Duration::from_millis(300),
            ))
            .with_watch_warning(AssetSource::get_default_watch_warning());
        app.register_asset_source(id, source);
    }
}

/// Spawns the entities of the scene `main` and loads every mod at startup. Must run after the wasvy `ModLoaderPlugin` is added.
pub(crate) fn load_mods_at_startup(app: &mut App, mods: &[ModSource], scenes: &Scenes) {
    let entries = mods.iter().map(ModSource::entry_asset_path).collect();
    let configs = mods.iter().filter_map(|module| module.config.clone());
    app.insert_resource(ModEntries(entries))
        .insert_resource(ModConfigs(configs.collect()))
        .insert_resource(scenes.clone())
        .add_systems(
            Startup,
            (spawn_configs, scene::spawn_main, load_mods).chain(),
        );
}

fn spawn_configs(
    configs: Res<ModConfigs>,
    mut commands: RuntimeCommands,
    types: Res<AppTypeRegistry>,
    codec: Res<CodecResource>,
) {
    for config in &configs.0 {
        let entity = commands.spawn_empty().id();
        let (path, json) = (config.type_path(), config.json.clone().into_bytes());
        if let Err(e) = insert_component(&mut commands, &types, &codec, entity, path, json) {
            error!(
                "the config of the mod `{}` cannot be given to it: {e}",
                config.name
            );
        }
    }
}

fn load_mods(entries: Res<ModEntries>, mut mods: Mods) {
    for entry in &entries.0 {
        mods.load(entry.clone());
    }
}
