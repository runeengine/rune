//! Loading mods from their own directories.
//!
//! Mods are loaded through the [`AssetServer`], so each mod
//! directory is registered as an asset source named `rmod-<name>` and its entry is loaded
//! from there (`rmod-<name>://<entry>`). Mods therefore do not have to live in the project's
//! assets directory: they may be anywhere, such as the shared mod store.
//!
//! What the project configures of a mod is given to it by the name of that source. The entities of the project's scene
//! are there before any mod is loaded.

use super::reader::{self, DirReader};
use super::scene::{self, Scenes};
use bevy::app::{App, Startup};
use bevy::asset::io::{AssetSource, AssetSourceBuilder, AssetSourceId};
use bevy::asset::{AssetApp, AssetServer};
use bevy::ecs::resource::Resource;
use bevy::ecs::schedule::IntoScheduleConfigs;
use bevy::ecs::system::{Res, ResMut};
use mod_host::Mods;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// A mod to load at startup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModSource {
    /// Name of the mod. Must be usable in an asset source name, as rmod names are.
    pub name: String,
    /// Absolute path of the mod directory.
    pub dir: PathBuf,
    /// Wasm component to load, relative to `dir`.
    pub entry: PathBuf,
    /// The JSON of what the project configures of it, if it takes a config. It is not checked, neither for being JSON
    /// nor by the mod's schema: whoever resolves the mods does that.
    pub config: Option<String>,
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

/// The configs of `mods`, by the asset source of each.
pub(crate) fn configs(mods: &[ModSource]) -> HashMap<String, String> {
    let configs = mods.iter();
    configs
        .filter_map(|module| Some((module.source_id(), module.config.clone()?)))
        .collect()
}

/// Spawns the entities of the scene `main` and loads every mod at startup. Must run after `ModHostPlugin` is added.
pub(crate) fn load_mods_at_startup(app: &mut App, mods: &[ModSource], scenes: &Scenes) {
    let entries = mods.iter().map(ModSource::entry_asset_path).collect();
    app.insert_resource(ModEntries(entries))
        .insert_resource(scenes.clone())
        .add_systems(Startup, (scene::spawn_main, load_mods).chain());
}

fn load_mods(entries: Res<ModEntries>, server: Res<AssetServer>, mut mods: ResMut<Mods>) {
    for entry in &entries.0 {
        mods.load(&server, entry);
    }
}
