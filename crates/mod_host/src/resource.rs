//! The resources that mods use: their own, the time, and those of Bevy.
//!
//! To Bevy, each is a component of an entity of its own, marked with [`IsResource`]. So a param for one is a query
//! for that component.

use crate::component::{ComponentRef, Json, register};
use crate::names::NamedResource;
use crate::query::{BoxedBuilder, Component, Fetched};
use anyhow::{Result, anyhow, bail};
use bevy::ecs::component::{ComponentId, StorageType};
use bevy::ecs::reflect::{ReflectComponent, ReflectResource};
use bevy::ecs::resource::{IS_RESOURCE, IsResource};
use bevy::ecs::system::QueryParamBuilder;
use bevy::prelude::*;
use bevy::ptr::OwningPtr;
use serde::Deserialize;
use std::collections::HashMap;

/// The `resource-for` of the interface: a resource, by its name, and whether the system changes it.
#[derive(Clone, Deserialize)]
#[serde(tag = "tag", content = "val", rename_all = "kebab-case")]
pub enum ResourceFor {
    Ref(String),
    Mut(String),
}

/// The resources that only mods know, by name. Each has a component whose value is a [`Json`].
///
/// Apart from the components of mods, so that one name can be both: what is a resource can be on one entity only.
#[derive(Resource, Default)]
struct OfMods(HashMap<String, ComponentId>);

/// The component for `name`, which is registered if it is new.
fn of_mods(world: &mut World, name: &str) -> ComponentId {
    if let Some(id) = world.get_resource_or_init::<OfMods>().0.get(name) {
        return *id;
    }
    let id = register::<Json>(world, name, StorageType::SparseSet);
    world.resource_mut::<OfMods>().0.insert(name.to_owned(), id);
    id
}

/// Makes the resource of mods `name`, or replaces its value.
pub fn insert(world: &mut World, name: &str, value: Vec<u8>) {
    let id = of_mods(world, name);
    // SAFETY: it was registered for this type.
    unsafe { insert_by_id(world, id, Json(value)) };
}

/// Makes the component `id` a resource with this value, or replaces its value.
///
/// # Safety
///
/// `id` has to be from [`register`] for the same `T`, in this world.
pub unsafe fn insert_by_id<T: Send + Sync + 'static>(world: &mut World, id: ComponentId, value: T) {
    let known = world.resource_entities().get(id);
    OwningPtr::make(value, |value| {
        let mut entity = match known {
            Some(entity) => world.entity_mut(entity),
            None => world.spawn_empty(),
        };
        // SAFETY: the caller says that the component is of this world, and has such values.
        unsafe { entity.insert_by_id(id, value) };
        if known.is_none() {
            entity.insert(IsResource::new(id));
        }
    });
}

/// Removes the resource of mods `name`, if it is there.
pub fn remove(world: &mut World, name: &str) {
    let id = of_mods(world, name);
    world.remove_resource_by_id(id);
}

/// What a param for `resource` gives, and the query for it.
pub fn resolve(resource: &ResourceFor, world: &mut World) -> Result<(Fetched, BoxedBuilder)> {
    let (ResourceFor::Ref(name) | ResourceFor::Mut(name)) = resource;
    let mutable = matches!(resource, ResourceFor::Mut(_));
    let types = world.resource::<AppTypeRegistry>().clone();
    let (id, component) = match NamedResource::parse(name.clone(), &types)? {
        NamedResource::Time if mutable => bail!("mods cannot change `{name}`"),
        NamedResource::Time => (world.register_component::<Time>(), Component::Time),
        NamedResource::OfMods(name) => {
            let id = of_mods(world, &name);
            (id, Component::OfMods(id))
        }
        NamedResource::OfBevy(path) => {
            let registration = types.read().get_with_type_path(&path).cloned();
            registration
                .filter(|types| types.data::<ReflectResource>().is_some())
                .filter(|types| types.data::<ReflectComponent>().is_some())
                .ok_or_else(|| anyhow!("`{path}` is no resource that mods can use"))?;
            let component = ComponentRef::new(world, &path)?;
            (component.id(), Component::Other(component))
        }
    };
    let builder = query(id, mutable);
    Ok((Fetched { component, mutable }, builder))
}

/// The query for the one entity that has the resource `id`.
pub fn query(id: ComponentId, mutable: bool) -> BoxedBuilder {
    QueryParamBuilder::new_box(move |builder| {
        if mutable {
            builder.mut_id(id);
        } else {
            builder.ref_id(id);
        }
        builder.with_id(IS_RESOURCE);
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::reflect::TypePath;

    fn read(world: &mut World, name: &str) -> Option<Vec<u8>> {
        let id = of_mods(world, name);
        // SAFETY: the values of this component are `Json`.
        let value = world.get_resource_by_id(id)?;
        Some(unsafe { value.deref::<Json>() }.0.clone())
    }

    #[test]
    fn there_is_one_value_for_each_name() {
        let mut world = World::new();
        let (score, turn) = ("rmod:resource/a/score", "rmod:resource/a/turn");
        assert_eq!(read(&mut world, score), None);
        insert(&mut world, score, b"1".to_vec());
        insert(&mut world, turn, b"2".to_vec());
        insert(&mut world, score, b"3".to_vec());
        assert_eq!(read(&mut world, score).unwrap(), b"3");
        assert_eq!(read(&mut world, turn).unwrap(), b"2");

        remove(&mut world, score);
        remove(&mut world, score);
        assert_eq!(read(&mut world, score), None);
        assert_eq!(read(&mut world, turn).unwrap(), b"2");
        insert(&mut world, score, b"4".to_vec());
        assert_eq!(read(&mut world, score).unwrap(), b"4");
    }

    #[test]
    fn what_is_no_resource_is_refused() {
        let mut world = World::new();
        world.init_resource::<AppTypeRegistry>();
        {
            let types = world.resource::<AppTypeRegistry>();
            types.write().register::<Transform>();
            types.write().register::<Time<Virtual>>();
        }
        let mut resolves = |resource: ResourceFor| resolve(&resource, &mut world).is_ok();
        let bevy = |path: &str| format!("rune:bevy/{path}");
        assert!(resolves(ResourceFor::Ref("rmod:time".to_owned())));
        assert!(!resolves(ResourceFor::Mut("rmod:time".to_owned())));
        // Not there in this world yet, but it could be.
        let time = bevy(Time::<Virtual>::type_path());
        assert!(resolves(ResourceFor::Mut(time)));
        assert!(!resolves(ResourceFor::Ref(bevy(Transform::type_path()))));
        assert!(!resolves(ResourceFor::Ref("rmod:transform".to_owned())));
    }
}
