//! Passing on the signals that entities give, as the actions that the project joined them to.
//!
//! Both are events of mods, about an entity, or an action about none if it is of a whole mod. See `docs/design/connecting.md`.

use bevy::app::{App, First};
use bevy::ecs::component::Component;
use bevy::ecs::entity::{Entity, EntityHashMap};
use bevy::ecs::lifecycle::HookContext;
use bevy::ecs::message::MessageUpdateSystems;
use bevy::ecs::resource::Resource;
use bevy::ecs::schedule::IntoScheduleConfigs;
use bevy::ecs::world::{DeferredWorld, Mut, World};
use bevy::log::warn;
use mod_host::event::{self, Event, Reader};
use std::collections::HashMap;

/// What happens when its entity gives signals: by the event of each, the entities that are told to do something, or none
/// for a mod itself, with the event of that.
#[derive(Component, Debug, Clone, Default)]
#[component(on_remove = keep)]
pub(crate) struct Connected(HashMap<String, Vec<(Option<Entity>, String)>>);

impl Connected {
    pub(crate) fn add(&mut self, signal: &str, to: Option<Entity>, action: &str) {
        let actions = self.0.entry(signal.to_owned()).or_default();
        actions.push((to, action.to_owned()));
    }
}

/// The [`Connected`] of entities that are gone since signals were last passed on. Their last ones still count, such as
/// that of a coin that is taken.
#[derive(Resource, Default)]
struct Gone(EntityHashMap<Connected>);

fn keep(mut world: DeferredWorld, context: HookContext) {
    let connected = world.get::<Connected>(context.entity).cloned();
    if let (Some(connected), Some(mut gone)) = (connected, world.get_resource_mut::<Gone>()) {
        gone.0.insert(context.entity, connected);
    }
}

/// The signals that the project joins to anything, by their events.
#[derive(Resource)]
struct Signals(Vec<(String, Reader)>);

/// Passes on `signals`, by their events, as [`Connected`] says.
pub(crate) fn add_connections<'a>(app: &mut App, signals: impl IntoIterator<Item = &'a String>) {
    let world = app.world_mut();
    let signals = signals.into_iter();
    let signals: Vec<_> = signals
        .map(|signal| (signal.clone(), Reader::new(world, signal)))
        .collect();
    if signals.is_empty() {
        return;
    }
    // Before any mod runs in a frame, so that they all see the actions in the same one, and always the next.
    app.insert_resource(Signals(signals))
        .init_resource::<Gone>()
        .add_systems(First, pass_on.after(MessageUpdateSystems));
}

fn pass_on(world: &mut World) {
    world.resource_scope(|world, mut signals: Mut<Signals>| {
        for (signal, reader) in &mut signals.0 {
            for event in reader.read(world) {
                let Some(from) = event.entity else {
                    warn!("a mod gave `{signal}` without the entity that it is about");
                    continue;
                };
                let gone = || world.resource::<Gone>().0.get(&from);
                let connected = world.get::<Connected>(from).or_else(gone);
                let actions = connected.and_then(|connected| connected.0.get(signal));
                for (to, action) in actions.cloned().unwrap_or_default() {
                    if to.is_none_or(|to| world.get_entity(to).is_ok()) {
                        let (entity, value) = (to, b"{}".to_vec());
                        event::write(world, &action, Event { entity, value });
                    }
                }
            }
        }
    });
    world.resource_mut::<Gone>().0.clear();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{RunePlugin, Scenes};
    use bevy::ecs::hierarchy::Children;
    use bevy::ecs::name::Name;
    use serde_json::{Value, json};

    const PRESSED: &str = "rmod:signal/ui/button/pressed";
    const OPEN: &str = "rmod:action/castle/door/open";
    const ADD: &str = "rmod:action/score/add";
    const HIDE: &str = "rmod:action/ui/button/hide";

    fn started(scenes: &Value) -> App {
        let scenes = Scenes::from_json(&scenes.to_string()).unwrap();
        let mut app = App::new();
        app.add_plugins(RunePlugin::builder().minimal(true).scenes(scenes).build());
        app.finish();
        app.cleanup();
        app.update();
        app
    }

    /// A button that opens the gate of its scene, and hides.
    fn with_gate() -> Value {
        json!([
            { "name": "button", "on": { PRESSED: [{ "to": 1, "do": OPEN }, { "to": 0, "do": HIDE }, { "do": ADD }] } },
            { "name": "gate" }
        ])
    }

    fn named(app: &mut App, name: &str) -> Vec<Entity> {
        let world = app.world_mut();
        let mut all = world.query::<(Entity, &Name)>();
        let all = all.iter(world).filter(|(_, n)| n.as_str() == name);
        all.map(|(entity, _)| entity).collect()
    }

    fn press(app: &mut App, entity: Option<Entity>) {
        let value = b"{}".to_vec();
        event::write(app.world_mut(), PRESSED, Event { entity, value });
    }

    /// The entities that were told to.
    fn told(app: &App, reader: &mut Reader) -> Vec<Entity> {
        let events = reader.read(app.world()).into_iter();
        events
            .map(|event| {
                assert_eq!(event.value, b"{}");
                event.entity.unwrap()
            })
            .collect()
    }

    #[test]
    fn a_signal_is_an_action_in_the_next_frame() {
        let mut app = started(&json!({ "main": with_gate() }));
        let (button, gate) = (named(&mut app, "button")[0], named(&mut app, "gate")[0]);
        let mut open = Reader::new(app.world_mut(), OPEN);
        let mut hide = Reader::new(app.world_mut(), HIDE);
        let mut add = Reader::new(app.world_mut(), ADD);
        press(&mut app, Some(button));
        press(&mut app, Some(button));
        // That of what is joined to nothing, and of nobody.
        press(&mut app, Some(gate));
        press(&mut app, None);
        assert!(told(&app, &mut open).is_empty());
        app.update();
        assert_eq!(told(&app, &mut open), [gate, gate]);
        assert_eq!(told(&app, &mut hide), [button, button]);
        let added: Vec<_> = add.read(app.world());
        assert_eq!(added.len(), 2);
        assert!(added.iter().all(|event| event.entity.is_none()));
        app.update();
        assert!(told(&app, &mut open).is_empty());
    }

    #[test]
    fn each_button_opens_the_gate_that_was_placed_with_it() {
        let camps = json!([{ "scene": "camp" }, { "scene": "camp" }]);
        let mut app = started(&json!({ "main": camps, "camp": with_gate() }));
        let mut open = Reader::new(app.world_mut(), OPEN);
        let buttons = named(&mut app, "button");
        assert_eq!(buttons.len(), 2);
        for button in buttons {
            press(&mut app, Some(button));
            app.update();
            let world = app.world_mut();
            let mut camps = world.query::<&Children>();
            let camp = camps.iter(world).find(|camp| camp.contains(&button));
            let mut camp = camp.unwrap().iter().copied();
            let gate = camp.find(|entity| *entity != button).unwrap();
            assert_eq!(told(&app, &mut open), [gate]);
        }
    }

    /// As when a coin says that it is taken, and is removed.
    #[test]
    fn the_last_signal_of_what_is_gone_counts() {
        let mut app = started(&json!({ "main": with_gate() }));
        let (button, gate) = (named(&mut app, "button")[0], named(&mut app, "gate")[0]);
        let mut open = Reader::new(app.world_mut(), OPEN);
        let mut hide = Reader::new(app.world_mut(), HIDE);
        press(&mut app, Some(button));
        app.world_mut().entity_mut(button).despawn();
        app.update();
        assert_eq!(told(&app, &mut open), [gate]);
        // It is gone itself.
        assert!(told(&app, &mut hide).is_empty());
        assert!(app.world().resource::<Gone>().0.is_empty());
    }
}
