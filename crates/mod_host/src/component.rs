//! The components that mods name: types of Bevy, by their path, and those that only mods know, by any other name.
//!
//! What is called a path here can be either.

use anyhow::{Result, anyhow};
use bevy::ecs::component::{ComponentCloneBehavior, ComponentDescriptor, ComponentId, StorageType};
use bevy::ecs::reflect::{ReflectBundle, ReflectCommandExt, ReflectComponent};
use bevy::ecs::world::{FilteredEntityMut, FilteredEntityRef};
use bevy::prelude::*;
use bevy::ptr::OwningPtr;
use bevy::reflect::{PartialReflect, ReflectFromPtr, TypeRegistration, TypeRegistry};
use std::alloc::Layout;
use std::any::TypeId;
use std::collections::HashMap;
use std::sync::Arc;

/// Turns values of Bevy's types into the JSON that mods have, and back.
pub trait Codec: Send + Sync + 'static {
    fn encode(&self, value: &dyn PartialReflect, types: &TypeRegistry) -> Result<Vec<u8>>;

    /// A value of the type that `registration` is for.
    fn decode(
        &self,
        json: &[u8],
        registration: &TypeRegistration,
        types: &TypeRegistry,
    ) -> Result<Box<dyn PartialReflect>>;
}

/// The [`Codec`] that all mods have.
#[derive(Resource, Clone)]
pub struct CodecResource(pub Arc<dyn Codec>);

/// A value that only mods know.
pub struct Json(pub Vec<u8>);

/// The components that only mods know, by name. The values of each are [`Json`].
#[derive(Resource, Default)]
struct OfMods(HashMap<String, ComponentId>);

/// The component for `name`, which is registered if it is new.
fn of_mods(world: &mut World, name: &str) -> ComponentId {
    if let Some(id) = world.get_resource_or_init::<OfMods>().0.get(name) {
        return *id;
    }
    let id = register::<Json>(world, name, StorageType::Table);
    world.resource_mut::<OfMods>().0.insert(name.to_owned(), id);
    id
}

/// Registers a component called `name`, whose values are `T`. Each call makes another one.
pub(crate) fn register<T: Send + Sync + 'static>(
    world: &mut World,
    name: &str,
    storage: StorageType,
) -> ComponentId {
    // SAFETY: a `T` can be dropped like this, and sent and shared between threads.
    let descriptor = unsafe {
        ComponentDescriptor::new_with_layout(
            name.to_owned(),
            storage,
            Layout::new::<T>(),
            Some(|value| value.drop_as::<T>()),
            true,
            false,
            ComponentCloneBehavior::Ignore,
            None,
        )
    };
    world.register_component_with_descriptor(descriptor)
}

/// A component that a query can ask for.
#[derive(Clone)]
pub struct ComponentRef {
    id: ComponentId,
    /// Of Bevy's type. Without one, its values are [`Json`].
    type_id: Option<TypeId>,
}

impl ComponentRef {
    /// Fails if it is a type of Bevy that is no component.
    pub fn new(world: &mut World, path: &str) -> Result<Self> {
        let types = world.resource::<AppTypeRegistry>().clone();
        let Some(registration) = types.read().get_with_type_path(path).cloned() else {
            let id = of_mods(world, path);
            return Ok(Self { id, type_id: None });
        };
        let type_id = registration.type_id();
        let id = match registration.data::<ReflectComponent>() {
            Some(component) => Some(component.register_component(world)),
            None => world.components().get_id(type_id),
        };
        Ok(Self {
            id: id.ok_or_else(|| anyhow!("`{path}` is not a component"))?,
            type_id: Some(type_id),
        })
    }

    pub fn id(&self) -> ComponentId {
        self.id
    }

    /// Its value on `entity`, which has to be from a query that asks for it.
    pub fn get(
        &self,
        entity: &FilteredEntityRef,
        types: &AppTypeRegistry,
        codec: &CodecResource,
    ) -> Result<Vec<u8>> {
        let value = entity.get_by_id(self.id).ok_or_else(not_there)?;
        let Some(type_id) = self.type_id else {
            // SAFETY: the values of a component without a type are `Json`.
            return Ok(unsafe { value.deref::<Json>() }.0.clone());
        };
        let types = types.read();
        // SAFETY: the component is that of this type.
        let value = unsafe { from_ptr(&types, type_id)?.ptr_as_reflect(value) };
        codec.0.encode(value.as_partial_reflect(), &types)
    }

    /// Changes its value on `entity`, which has to be from a query that asks to change it.
    pub fn set(
        &self,
        entity: &mut FilteredEntityMut,
        json: Vec<u8>,
        types: &AppTypeRegistry,
        codec: &CodecResource,
    ) -> Result<()> {
        let Some(type_id) = self.type_id else {
            let mut value = entity.get_mut_by_id(self.id).ok_or_else(not_there)?;
            // SAFETY: the values of a component without a type are `Json`.
            unsafe { value.as_mut().deref_mut::<Json>() }.0 = json;
            return Ok(());
        };
        let types = types.read();
        let registration = types.get(type_id).ok_or_else(not_there)?;
        // First, so that what cannot be read does not count as a change.
        let new = codec.0.decode(&json, registration, &types)?;
        let from_ptr = from_ptr(&types, type_id)?;
        let mut value = entity.get_mut_by_id(self.id).ok_or_else(not_there)?;
        // SAFETY: the component is that of this type.
        let value = unsafe { from_ptr.ptr_as_reflect_mut(value.as_mut()) };
        value.try_apply(new.as_partial_reflect())?;
        Ok(())
    }
}

fn not_there() -> anyhow::Error {
    anyhow!("the entity does not have the component")
}

fn from_ptr(types: &TypeRegistry, type_id: TypeId) -> Result<&ReflectFromPtr> {
    types
        .get_type_data(type_id)
        .ok_or_else(|| anyhow!("mods cannot use the values of this component"))
}

/// The component that a filter names. `None` if it is a type of Bevy that is no component.
pub(crate) fn for_filter(world: &mut World, path: &str) -> Option<ComponentId> {
    ComponentRef::new(world, path).ok().map(|c| c.id)
}

/// Gives `entity` the component at `path` once `commands` are applied. Fails at once if `json` does not fit.
pub fn insert(
    commands: &mut Commands,
    types: &AppTypeRegistry,
    codec: &CodecResource,
    entity: Entity,
    path: &str,
    json: Vec<u8>,
) -> Result<()> {
    let types = types.read();
    if let Some(registration) = types.get_with_type_path(path) {
        // Bevy would panic.
        if !registration.contains::<ReflectComponent>() && !registration.contains::<ReflectBundle>()
        {
            return Err(anyhow!("`{path}` is not a component"));
        }
        let value = codec.0.decode(&json, registration, &types)?;
        commands.entity(entity).insert_reflect(value);
        return Ok(());
    }
    let path = path.to_owned();
    commands
        .entity(entity)
        .queue(move |mut entity: EntityWorldMut| {
            let id = entity.world_scope(|world| of_mods(world, &path));
            OwningPtr::make(Json(json), |json| {
                // SAFETY: the component is of this world, and its values are `Json`.
                unsafe { entity.insert_by_id(id, json) };
            });
        });
    Ok(())
}

/// Takes the component at `path` from `entity` once `commands` are applied.
pub(crate) fn remove(
    commands: &mut Commands,
    types: &AppTypeRegistry,
    entity: Entity,
    path: String,
) {
    let mut commands = commands.entity(entity);
    if types.read().get_with_type_path(&path).is_some() {
        commands.remove_reflect(path);
        return;
    }
    commands.queue(move |mut entity: EntityWorldMut| {
        let id = entity.world_scope(|world| of_mods(world, &path));
        entity.remove_by_id(id);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::ecs::system::RunSystemOnce;
    use bevy::reflect::TypePath;

    /// Knows one value of a [`Transform`].
    struct One;

    impl Codec for One {
        fn encode(&self, value: &dyn PartialReflect, _: &TypeRegistry) -> Result<Vec<u8>> {
            let transform: &Transform = value.try_downcast_ref().expect("the only type here");
            Ok(transform.translation.x.to_string().into_bytes())
        }

        fn decode(
            &self,
            json: &[u8],
            _: &TypeRegistration,
            _: &TypeRegistry,
        ) -> Result<Box<dyn PartialReflect>> {
            let x = std::str::from_utf8(json)?.parse()?;
            Ok(Box::new(Transform::from_xyz(x, 0.0, 0.0)))
        }
    }

    fn world() -> World {
        let mut world = World::new();
        let types = AppTypeRegistry::default();
        types.write().register::<Transform>();
        types.write().register::<Vec3>();
        world.insert_resource(types);
        world.insert_resource(CodecResource(Arc::new(One)));
        world
    }

    fn try_insert(world: &mut World, entity: Entity, path: &str, json: &str) -> Result<()> {
        let (path, json) = (path.to_owned(), json.as_bytes().to_vec());
        let insert = move |mut commands: Commands,
                           types: Res<AppTypeRegistry>,
                           codec: Res<CodecResource>| {
            insert(&mut commands, &types, &codec, entity, &path, json.clone())
        };
        world.run_system_once(insert).unwrap()
    }

    /// Its value, if `entity` has it.
    fn get(world: &mut World, entity: Entity, path: &str) -> Option<String> {
        let component = ComponentRef::new(world, path).unwrap();
        let mut query = QueryBuilder::<FilteredEntityRef>::new(world)
            .ref_id(component.id())
            .build();
        let (types, codec) = (world.resource(), world.resource());
        let json = component.get(&query.get(world, entity).ok()?, types, codec);
        Some(String::from_utf8(json.unwrap()).unwrap())
    }

    fn set(world: &mut World, entity: Entity, path: &str, json: &str) -> Result<()> {
        let component = ComponentRef::new(world, path).unwrap();
        let mut query = QueryBuilder::<FilteredEntityMut>::new(world)
            .mut_id(component.id())
            .build();
        let types = world.resource::<AppTypeRegistry>().clone();
        let codec = world.resource::<CodecResource>().clone();
        let mut entity = query.get_mut(world, entity)?;
        component.set(&mut entity, json.as_bytes().to_vec(), &types, &codec)
    }

    #[test]
    fn components_of_mods_and_of_bevy_are_used_alike() {
        let mut world = world();
        let entity = world.spawn_empty().id();
        for path in ["rmod:component/a/speed", Transform::type_path()] {
            assert_eq!(get(&mut world, entity, path), None);
            try_insert(&mut world, entity, path, "1").unwrap();
            assert_eq!(get(&mut world, entity, path).unwrap(), "1");
            try_insert(&mut world, entity, path, "2").unwrap();
            assert_eq!(get(&mut world, entity, path).unwrap(), "2");
            set(&mut world, entity, path, "3").unwrap();
            assert_eq!(get(&mut world, entity, path).unwrap(), "3");
        }
        let transform = world.get::<Transform>(entity).unwrap();
        assert_eq!(transform.translation.x, 3.0);
        for path in ["rmod:component/a/speed", Transform::type_path()] {
            let remove = move |mut commands: Commands, types: Res<AppTypeRegistry>| {
                remove(&mut commands, &types, entity, path.to_owned());
                // A second time does nothing.
                remove(&mut commands, &types, entity, path.to_owned());
            };
            world.run_system_once(remove).unwrap();
            assert_eq!(get(&mut world, entity, path), None);
        }
    }

    #[test]
    fn what_does_not_fit_is_refused_and_changes_nothing() {
        let mut world = world();
        let entity = world.spawn(Transform::from_xyz(1.0, 0.0, 0.0)).id();
        world.clear_trackers();
        let transform = Transform::type_path();
        assert!(try_insert(&mut world, entity, transform, "no").is_err());
        assert!(set(&mut world, entity, transform, "no").is_err());
        let changed = world.entity(entity).get_ref::<Transform>().unwrap();
        assert!(!changed.is_changed());
        // A type that is no component.
        assert!(try_insert(&mut world, entity, Vec3::type_path(), "1").is_err());
        assert!(ComponentRef::new(&mut world, Vec3::type_path()).is_err());
        assert_eq!(for_filter(&mut world, Vec3::type_path()), None);
    }
}
