#![doc = include_str!("../README.md")]

mod event;
mod params;
mod query;
mod resource;
mod system;
mod time;
mod transform;

/// The interface between mods and the runtime, as it is, for what the rest of this crate does not cover.
pub mod api {
    wit_bindgen::generate!({
        path: "wit",
        world: "guest",
        pub_export_macro: true,
        generate_all,
    });
}

#[doc(hidden)]
pub use system::run;

pub use api::rmod::api::app::Schedule;
/// Loads assets of the project ahead, and reads files. Only works in systems.
///
/// ```no_run
/// use rune_mod::prelude::*;
///
/// fn read_level() {
///     // Can be called in every frame: only the first call starts it.
///     if let assets::State::Loaded = assets::load("levels/1.json", assets::Kind::File) {
///         let level = assets::read("levels/1.json").unwrap();
///         println!("{} bytes", level.len());
///     }
/// }
/// ```
pub use api::rmod::api::assets;
pub use api::rmod::api::ecs::Entity;
pub use event::{Event, EventReader, EventWriter};
pub use params::{Bundle, Commands, Config, EntityCommands, Params, SystemParam, config};
pub use query::{Mut, Query, QueryFilter, QueryItem, Ref, With, Without};
pub use resource::{Res, ResMut, Resource};
pub use system::{App, Chain, IntoSystem, IntoSystems};
pub use time::Time;
pub use transform::Transform;

/// What most mods use.
pub mod prelude {
    pub use crate::{
        App, Commands, Component, Config, Entity, Event, EventReader, EventWriter, IntoSystems,
        Mut, Query, Ref, Res, ResMut, Resource, Schedule, Time, Transform, With, Without, assets,
        config,
    };
}

use serde::Serialize;
use serde::de::DeserializeOwned;

/// A type that entities can have a value of.
///
/// To read it, it has to be `Deserialize`, and to insert or change it, `Serialize`. That has to fit what others make
/// of the same component: the schema in a mod's `rmod.toml`, or for a type of Bevy, its fields.
pub trait Component: 'static {
    /// What all mods and the runtime call it:
    ///
    /// - `rmod:component/<mod>/<name>` is a component that a mod describes in its `rmod.toml`.
    /// - `rune:bevy/<type path>` is a type of Bevy. Mods with one only run with Rune.
    /// - Any other, without `rmod:` or `rune:` before it, is one that mods have among themselves.
    const NAME: &'static str;
}

/// Makes `$setup`, a `fn(&mut App)`, what the runtime calls when it loads the mod. Each mod needs it once.
#[macro_export]
macro_rules! export {
    ($setup:path) => {
        struct Exported;

        impl $crate::api::Guest for Exported {
            fn setup(app: $crate::api::App) {
                let setup: fn(&mut $crate::App) = $setup;
                setup(&mut $crate::App::new(app));
            }

            fn run(id: u32, params: ::std::vec::Vec<$crate::api::Param>) {
                $crate::run(id, params);
            }
        }

        $crate::api::export!(Exported with_types_in $crate::api);
    };
}

fn from_json<T: DeserializeOwned>(what: &str, json: &[u8]) -> T {
    serde_json::from_slice(json)
        .unwrap_or_else(|e| panic!("{what} is not as this mod expects it: {e}"))
}

fn to_json<T: Serialize>(name: &str, value: &T) -> Vec<u8> {
    serde_json::to_vec(value).unwrap_or_else(|e| panic!("`{name}` cannot be written as JSON: {e}"))
}
