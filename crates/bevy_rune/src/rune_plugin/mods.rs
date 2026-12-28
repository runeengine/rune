//! Loading mods from their own directories.
//!
//! wasvy loads mods through the [`AssetServer`](bevy::asset::AssetServer), so each mod
//! directory is registered as an asset source named `rmod-<name>` and its entry is loaded
//! from there (`rmod-<name>://<entry>`). Mods therefore do not have to live in the project's
//! assets directory: they may be anywhere, such as the shared mod store.

use super::reader::{self, DirReader};
use bevy::app::{App, Startup};
use bevy::asset::AssetApp;
use bevy::asset::io::{AssetSource, AssetSourceBuilder, AssetSourceId};
use bevy::ecs::resource::Resource;
use bevy::ecs::system::Res;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use wasvy::prelude::Mods;
#[cfg(target_arch = "wasm32")]
use wasvy_runtime::prelude::Mods;

/// A mod to load at startup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModSource {
    /// Name of the mod. Must be usable in an asset source name, as rmod names are.
    pub name: String,
    /// Absolute path of the mod directory.
    pub dir: PathBuf,
    /// Wasm component to load, relative to `dir`.
    pub entry: PathBuf,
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

/// Loads every mod at startup. Must run after the wasvy `ModLoaderPlugin` is added.
pub(crate) fn load_mods_at_startup(app: &mut App, mods: &[ModSource]) {
    if mods.is_empty() {
        return;
    }
    let entries = mods.iter().map(ModSource::entry_asset_path).collect();
    app.insert_resource(ModEntries(entries))
        .add_systems(Startup, load_mods);
}

fn load_mods(entries: Res<ModEntries>, mut mods: Mods) {
    for entry in &entries.0 {
        mods.load(entry.clone());
    }
}
