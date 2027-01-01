#![doc = include_str!("../README.md")]

mod assets;
pub mod component;
#[cfg_attr(target_family = "wasm", path = "browser.rs")]
#[cfg_attr(not(target_family = "wasm"), path = "native.rs")]
mod engine;
pub mod event;
mod mods;
mod names;
mod query;
mod resource;
mod system;
mod world;

use bevy::prelude::*;
use component::{Codec, CodecResource};
use std::collections::HashMap;
use std::sync::Arc;

pub use assets::LoadImage;
pub use mods::Mods;
pub use system::ModSystems;

/// Runs the mods that [`Mods`] is told to load. The plugin of assets has to be added first.
pub struct ModHostPlugin {
    /// The JSON of each mod's config, by the name of the asset source that the mod is loaded from. It is
    /// not checked. A mod without one gets `{}`.
    pub configs: HashMap<String, String>,
    /// How mods load images. Without it, they cannot.
    pub image: Option<LoadImage>,
    /// What the values of Bevy's types are to mods.
    pub codec: Arc<dyn Codec>,
}

impl Plugin for ModHostPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(CodecResource(self.codec.clone()))
            .add_plugins((event::plugin, assets::plugin));
        mods::plugin(app, self);
    }
}
