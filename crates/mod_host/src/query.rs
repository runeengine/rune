//! The queries of a mod's system.

use crate::names::Named;
use anyhow::{Result, anyhow, bail};
use bevy::ecs::component::ComponentId;
use bevy::ecs::query::FilteredAccess;
use bevy::ecs::system::QueryParamBuilder;
use bevy::ecs::world::FilteredEntityMut;
use bevy::prelude::*;
use serde::Deserialize;
use wasvy_runtime::component::{ComponentRef, get_component_id_for_filter};

pub type Queries<'w, 's> =
    ParamSet<'w, 's, Vec<Query<'static, 'static, FilteredEntityMut<'static, 'static>>>>;

pub type BoxedBuilder =
    QueryParamBuilder<Box<dyn FnOnce(&mut QueryBuilder<FilteredEntityMut<'static, 'static>>)>>;

/// The `query-for` of the interface: a component, by its name, and what the system does with it.
#[derive(Clone, Deserialize)]
#[serde(tag = "tag", content = "val", rename_all = "kebab-case")]
pub enum QueryFor {
    Ref(String),
    Mut(String),
    With(String),
    Without(String),
}

/// A component that a query gives, a resource, or an event. Filters are not among them.
pub struct Fetched {
    pub component: Component,
    pub mutable: bool,
}

#[derive(Clone)]
pub enum Component {
    Transform,
    Time,
    /// A resource that only mods know, whose value is a [`Json`](crate::resource::Json).
    OfMods(ComponentId),
    /// Events of mods, whose value is [`Messages`](bevy::ecs::message::Messages) of [`Event`](crate::event::Event).
    Events(ComponentId),
    Other(ComponentRef),
}

/// The components a query gives, by their index, and how to build it within `access`.
pub fn resolve(
    items: &[QueryFor],
    world: &mut World,
    access: FilteredAccess,
) -> Result<(Vec<Fetched>, BoxedBuilder)> {
    let types = world.resource::<AppTypeRegistry>().clone();
    let mut fetched = Vec::new();
    let mut ids: Vec<(ComponentId, bool)> = Vec::new();
    let mut with: Vec<ComponentId> = Vec::new();
    let mut without: Vec<ComponentId> = Vec::new();
    for item in items {
        match item {
            QueryFor::Ref(name) | QueryFor::Mut(name) => {
                let mutable = matches!(item, QueryFor::Mut(_));
                let (id, component) = match Named::parse(name.clone(), &types)? {
                    Named::Transform => (
                        world.register_component::<Transform>(),
                        Component::Transform,
                    ),
                    Named::Path(path) => {
                        let component = ComponentRef::new(&path, world)?;
                        (component.component_id(), Component::Other(component))
                    }
                };
                // Under two names it may be, such as `rmod:transform` and that of Bevy.
                if ids.iter().any(|(other, m)| *other == id && (*m || mutable)) {
                    bail!("a query asks twice for what `{name}` is, and to change it");
                }
                ids.push((id, mutable));
                fetched.push(Fetched { component, mutable });
            }
            QueryFor::With(name) => with.push(
                filter(name, world, &types)?.ok_or_else(|| anyhow!("{name} is not a component"))?,
            ),
            // No entity has what is not a component.
            QueryFor::Without(name) => without.extend(filter(name, world, &types)?),
        }
    }
    let builder: BoxedBuilder = QueryParamBuilder::new_box(move |builder| {
        builder.extend_access(access);
        for (id, mutable) in ids {
            if mutable {
                builder.mut_id(id);
            } else {
                builder.ref_id(id);
            }
        }
        for id in with {
            builder.with_id(id);
        }
        for id in without {
            builder.without_id(id);
        }
    });
    Ok((fetched, builder))
}

/// `None` if it is a type that is no component.
fn filter(name: &str, world: &mut World, types: &AppTypeRegistry) -> Result<Option<ComponentId>> {
    Ok(match Named::parse(name.to_owned(), types)? {
        Named::Transform => Some(world.register_component::<Transform>()),
        Named::Path(path) => get_component_id_for_filter(&path, world),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::reflect::TypePath;

    #[test]
    fn what_a_system_changes_is_only_asked_for_once() {
        let mut world = World::new();
        world.init_resource::<AppTypeRegistry>();
        world
            .resource::<AppTypeRegistry>()
            .write()
            .register::<Transform>();
        let common = || "rmod:transform".to_owned();
        let bevy = || format!("rune:bevy/{}", Transform::type_path());
        let mut resolves = |items: &[QueryFor]| {
            let access = FilteredAccess::default();
            resolve(items, &mut world, access).is_ok()
        };
        assert!(resolves(&[QueryFor::Ref(common()), QueryFor::Ref(bevy())]));
        assert!(!resolves(&[QueryFor::Ref(common()), QueryFor::Mut(bevy())]));
        assert!(!resolves(&[QueryFor::Mut(common()), QueryFor::Ref(bevy())]));
        assert!(!resolves(&[QueryFor::With("rmod:other".to_owned())]));
    }
}
