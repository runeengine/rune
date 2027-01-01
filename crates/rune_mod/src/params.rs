//! What systems can take, but for queries, resources and events.

use crate::api::rmod::api::app::{self, Param};
use crate::api::rmod::api::{config as api_config, ecs};
use crate::{Component, Entity, Resource, from_json, to_json};
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::ops::Deref;

/// What the runtime runs a system with, in the order that it was declared.
pub type Params = std::vec::IntoIter<Param>;

/// What a system can take.
pub trait SystemParam: Sized {
    /// Asks for it, in `setup`.
    fn declare(system: &app::System);

    /// Takes what [`declare`](Self::declare) asked for. Without it, the system is not run this time.
    fn take(params: &mut Params) -> Option<Self>;
}

/// Spawns and changes entities, and makes resources. That happens once the system has run.
pub struct Commands(ecs::Commands);

impl SystemParam for Commands {
    fn declare(system: &app::System) {
        system.add_commands();
    }

    fn take(params: &mut Params) -> Option<Self> {
        match params.next() {
            Some(Param::Commands(commands)) => Some(Self(commands)),
            _ => unreachable!("the runtime gives what was asked for"),
        }
    }
}

impl Commands {
    pub fn spawn(&self, components: impl Bundle) -> EntityCommands {
        EntityCommands(self.0.spawn(&all(components)))
    }

    pub fn spawn_empty(&self) -> EntityCommands {
        EntityCommands(self.0.spawn_empty())
    }

    pub fn entity(&self, entity: &Entity) -> EntityCommands {
        EntityCommands(self.0.entity(entity))
    }

    /// Replaces the one that is there already. Only for resources of mods.
    pub fn insert_resource<R: Resource + Serialize>(&self, resource: R) {
        self.0
            .insert_resource(R::NAME, &to_json(R::NAME, &resource));
    }

    /// Does nothing if there is none. Only for resources of mods.
    pub fn remove_resource<R: Resource>(&self) {
        self.0.remove_resource(R::NAME);
    }
}

/// Changes one entity, as [`Commands`] do.
pub struct EntityCommands(ecs::EntityCommands);

impl EntityCommands {
    pub fn id(&self) -> Entity {
        self.0.id()
    }

    /// Replaces the components that are there already.
    pub fn insert(&self, components: impl Bundle) -> &Self {
        self.0.insert(&all(components));
        self
    }

    pub fn remove<C: Component>(&self) -> &Self {
        self.0.remove(&[C::NAME.to_owned()]);
        self
    }

    /// The runtime warns if the entity is gone.
    pub fn despawn(&self) {
        self.0.despawn();
    }

    pub fn try_despawn(&self) {
        self.0.try_despawn();
    }
}

/// Components to insert: one, or several as a tuple.
pub trait Bundle {
    /// Adds each to `components`, by its name.
    fn add(self, components: &mut Vec<(String, Vec<u8>)>);
}

impl<C: Component + Serialize> Bundle for C {
    fn add(self, components: &mut Vec<(String, Vec<u8>)>) {
        components.push((C::NAME.to_owned(), to_json(C::NAME, &self)));
    }
}

fn all(bundle: impl Bundle) -> Vec<(String, Vec<u8>)> {
    let mut components = Vec::new();
    bundle.add(&mut components);
    components
}

/// The config that the project gives this mod, as `T`. See [`config`].
pub struct Config<T>(T);

impl<T> Deref for Config<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T> Config<T> {
    pub fn into_inner(self) -> T {
        self.0
    }
}

impl<T: DeserializeOwned> SystemParam for Config<T> {
    fn declare(_: &app::System) {}

    fn take(_: &mut Params) -> Option<Self> {
        Some(Self(config()))
    }
}

/// The config that the project gives this mod. Also works in `setup`.
///
/// What the project leaves out is missing, also what has a `default` in the schema. So `T` needs the same defaults, as
/// by `#[serde(default)]`. A mod without a config gets `{}`.
pub fn config<T: DeserializeOwned>() -> T {
    from_json("the config", &api_config::get())
}
