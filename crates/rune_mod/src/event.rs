//! Events: what happened, for systems of any mod that want to know.

use crate::api::rmod::api::app::{self, Param};
use crate::api::rmod::api::events;
use crate::{Entity, Params, SystemParam, from_json, to_json};
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::marker::PhantomData;

/// A type that systems can tell each other, also across mods.
///
/// To read it, it has to be `Deserialize`, and to write it, `Serialize`.
pub trait Event: 'static {
    /// What all mods call it:
    ///
    /// - `rmod:event/<mod>/<name>` is an event of a mod.
    /// - `rmod:signal/<mod>/<component>/<name>` says what has happened to an entity with a component of the mod, and
    ///   `rmod:action/<mod>/<component>/<name>` tells one what to do, or
    ///   `rmod:action/<mod>/<name>` the mod itself, about no entity. A project joins them. Write signals with
    ///   [`EventWriter::write_about`]. The value is an object, such as a struct with braces: `struct Open {}`.
    /// - Any other, without `rmod:` or `rune:` before it, is one that mods have among themselves.
    const NAME: &'static str;
}

/// Reads the events `E`. Each system that has one gets each event once.
pub struct EventReader<E>(events::EventReader, PhantomData<fn() -> E>);

impl<E: Event + DeserializeOwned> SystemParam for EventReader<E> {
    fn declare(system: &app::System) {
        system.add_event_reader(E::NAME);
    }

    fn take(params: &mut Params) -> Option<Self> {
        match params.next() {
            Some(Param::EventReader(reader)) => Some(Self(reader, PhantomData)),
            _ => unreachable!("the runtime gives what was asked for"),
        }
    }
}

impl<E: Event + DeserializeOwned> EventReader<E> {
    /// The events since this system last read them, oldest first, each with the entity that it is about if there is
    /// one. That may be gone by now.
    ///
    /// Those that it does not read are dropped after two frames, or two fixed steps if those are further apart.
    pub fn read(&self) -> impl Iterator<Item = (Option<Entity>, E)> + use<E> {
        let events = self.0.read().into_iter();
        events.map(|event| {
            let value = from_json(&format!("`{}`", E::NAME), &event.value);
            (event.entity, value)
        })
    }
}

/// Writes the events `E`. Systems that run later in the same frame get them in that, and others in the next one.
pub struct EventWriter<E>(events::EventWriter, PhantomData<fn(E)>);

impl<E: Event + Serialize> SystemParam for EventWriter<E> {
    fn declare(system: &app::System) {
        system.add_event_writer(E::NAME);
    }

    fn take(params: &mut Params) -> Option<Self> {
        match params.next() {
            Some(Param::EventWriter(writer)) => Some(Self(writer, PhantomData)),
            _ => unreachable!("the runtime gives what was asked for"),
        }
    }
}

impl<E: Event + Serialize> EventWriter<E> {
    pub fn write(&self, event: E) {
        self.0.write(None, &to_json(E::NAME, &event));
    }

    /// Says which entity it is about, such as the button that was pressed.
    pub fn write_about(&self, entity: &Entity, event: E) {
        self.0.write(Some(entity), &to_json(E::NAME, &event));
    }
}
