//! The events that mods write and read.
//!
//! Each is a resource, whose value is Bevy's [`Messages`]: one Rust type, under a name for each event. So two systems
//! that write different events can run at the same time.

use crate::component::register;
use crate::names::event_name;
use crate::query::{BoxedBuilder, Component, Fetched};
use crate::resource;
use anyhow::Result;
use bevy::ecs::component::{ComponentId, StorageType};
use bevy::ecs::message::{
    Message, MessageCursor, MessageUpdateSystems, Messages, message_update_condition,
};
use bevy::prelude::*;
use std::collections::HashMap;

/// What a mod wrote.
#[derive(Message, Clone, Debug, PartialEq)]
pub struct Event {
    pub entity: Option<Entity>,
    /// JSON.
    pub value: Vec<u8>,
}

/// How far a system has read.
pub(crate) type Cursor = MessageCursor<Event>;

const THERE: &str = "nobody removes it";

/// The events, by name. Each has a component whose value is [`Messages`] of [`Event`].
#[derive(Resource, Default)]
struct Events(HashMap<String, ComponentId>);

/// Drops events that were there for two updates, when Bevy drops its own.
pub(crate) fn plugin(app: &mut App) {
    let system = update
        .run_if(message_update_condition)
        // That is what makes the condition false again.
        .before(MessageUpdateSystems);
    app.init_resource::<Events>().add_systems(First, system);
}

fn update(world: &mut World) {
    let ids: Vec<_> = world.resource::<Events>().0.values().copied().collect();
    for id in ids {
        if let Some(messages) = world.get_resource_mut_by_id(id) {
            // SAFETY: the values of this component are `Messages<Event>`.
            unsafe { messages.with_type::<Messages<Event>>() }.update();
        }
    }
}

/// The component for `name`, which is made with an empty value if it is new.
fn component(world: &mut World, name: &str) -> ComponentId {
    if let Some(id) = world.get_resource_or_init::<Events>().0.get(name) {
        return *id;
    }
    let id = register::<Messages<Event>>(world, name, StorageType::SparseSet);
    // SAFETY: it was registered for this type.
    unsafe { resource::insert_by_id(world, id, Messages::<Event>::default()) };
    world.resource_mut::<Events>().0.insert(name.to_owned(), id);
    id
}

/// Reads the events of one name, for the runtime itself. What was before it is made is not among them.
pub struct Reader {
    id: ComponentId,
    cursor: Cursor,
}

impl Reader {
    pub fn new(world: &mut World, name: &str) -> Self {
        let id = component(world, name);
        let cursor = messages(world, id).get_cursor_current();
        Self { id, cursor }
    }

    /// Those since the last time, oldest first.
    pub fn read(&mut self, world: &World) -> Vec<Event> {
        self.cursor
            .read(messages(world, self.id))
            .cloned()
            .collect()
    }
}

/// Writes an event called `name`, for the runtime itself.
pub fn write(world: &mut World, name: &str, event: Event) {
    let id = component(world, name);
    let messages = world.get_resource_mut_by_id(id).expect(THERE);
    // SAFETY: the values of this component are `Messages<Event>`.
    unsafe { messages.with_type::<Messages<Event>>() }.write(event);
}

/// The events of `id`, which [`component`] gave.
fn messages(world: &World, id: ComponentId) -> &Messages<Event> {
    let messages = world.get_resource_by_id(id).expect(THERE);
    // SAFETY: the values of this component are `Messages<Event>`.
    unsafe { messages.deref::<Messages<Event>>() }
}

/// What a param for the event `name` gives, the query for it, and where to start reading: a mod that
/// is loaded later misses what was before.
pub(crate) fn resolve(
    name: &str,
    writes: bool,
    world: &mut World,
) -> Result<(Fetched, BoxedBuilder, Cursor)> {
    let types = world.resource::<AppTypeRegistry>().clone();
    let id = component(world, event_name(name, &types)?);
    let cursor = messages(world, id).get_cursor_current();
    let fetched = Fetched {
        component: Component::Events(id),
        mutable: writes,
    };
    Ok((fetched, resource::query(id, writes), cursor))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(world: &mut World, name: &str, value: &str) {
        let (entity, value) = (None, value.into());
        super::write(world, name, Event { entity, value });
    }

    fn read(world: &mut World, reader: &mut Reader) -> Vec<String> {
        let events = reader.read(world).into_iter();
        events
            .map(|event| String::from_utf8(event.value).unwrap())
            .collect()
    }

    #[test]
    fn each_reader_gets_each_event_once_until_it_is_old() {
        let mut app = App::new();
        app.init_resource::<AppTypeRegistry>().add_plugins(plugin);
        let world = app.world_mut();
        write(world, "hit", "0");
        let mut first = Reader::new(world, "hit");
        let mut second = Reader::new(world, "hit");
        let mut other = Reader::new(world, "over");
        write(world, "hit", "1");
        write(world, "hit", "2");
        assert_eq!(read(world, &mut first), ["1", "2"]);
        assert!(read(world, &mut first).is_empty());
        assert!(read(world, &mut other).is_empty());

        app.update();
        write(app.world_mut(), "hit", "3");
        assert_eq!(read(app.world_mut(), &mut first), ["3"]);
        assert_eq!(read(app.world_mut(), &mut second), ["1", "2", "3"]);

        // It is not asked for two updates.
        write(app.world_mut(), "hit", "4");
        app.update();
        app.update();
        write(app.world_mut(), "hit", "5");
        assert_eq!(read(app.world_mut(), &mut second), ["5"]);
    }

    /// As with Bevy's own, or systems in `FixedUpdate` would miss some.
    #[test]
    fn events_wait_for_a_fixed_step() {
        let mut app = App::new();
        // Time does not pass.
        app.init_resource::<AppTypeRegistry>()
            .add_plugins((bevy::time::TimePlugin, plugin))
            .insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
                std::time::Duration::ZERO,
            ));
        let mut cursor = Reader::new(app.world_mut(), "hit");
        write(app.world_mut(), "hit", "1");
        for _ in 0..5 {
            app.update();
        }
        assert_eq!(read(app.world_mut(), &mut cursor), ["1"]);
    }
}
