//! What mods can do to the world while one of their systems runs. The engines call this for the
//! functions that mods import.

use crate::assets::{File, Kind, Loaded, State};
use crate::event::{Cursor, Event};
use crate::names::{Named, NamedResource, time_to_json, transform_from_json, transform_to_json};
use crate::query::{BoxedBuilder, Component, Fetched, Queries};
use crate::resource::{self, Json};
use anyhow::{Result, anyhow, bail};
use bevy::ecs::component::ComponentId;
use bevy::ecs::message::Messages;
use bevy::ecs::system::{ParamBuilder, ParamSetBuilder, SystemParam, SystemParamBuilder};
use bevy::ecs::world::{FilteredEntityMut, FilteredEntityRef};
use bevy::prelude::*;
use std::cell::Cell;
use std::collections::HashMap;
use std::ptr::NonNull;
use wasvy_runtime::commands::RuntimeCommands;
use wasvy_runtime::component::{
    WasmComponentRegistry, get_component, insert_component, remove_component, set_component,
};
use wasvy_runtime::serialize::CodecResource;

/// The params of every mod's system.
#[derive(SystemParam)]
#[system_param(builder)]
pub struct Params<'w, 's> {
    pub commands: RuntimeCommands<'w, 's>,
    /// For resources, which stay when the mod is gone.
    pub resources: Commands<'w, 's>,
    pub type_registry: Res<'w, AppTypeRegistry>,
    pub codec: Res<'w, CodecResource>,
    pub wasm_registry: Res<'w, WasmComponentRegistry>,
    pub files: Res<'w, Assets<File>>,
    pub queries: Queries<'w, 's>,
}

/// Builds [`Params`] with these queries.
pub fn params(queries: Vec<BoxedBuilder>) -> impl SystemParamBuilder<Params<'static, 'static>> {
    ParamsBuilder {
        commands: ParamBuilder,
        resources: ParamBuilder,
        type_registry: ParamBuilder,
        codec: ParamBuilder,
        wasm_registry: ParamBuilder,
        files: ParamBuilder,
        queries: ParamSetBuilder(queries),
    }
}

struct Running<'a, 'w, 's> {
    params: &'a mut Params<'w, 's>,
    context: Context<'a>,
}

/// What a system has besides its [`Params`].
pub struct Context<'a> {
    /// What each of its queries gives.
    pub queries: &'a [Vec<Fetched>],
    /// How far it has read events, by the index of their queries.
    pub cursors: &'a mut HashMap<usize, Cursor>,
    /// Those of its mod.
    pub assets: &'a Loaded,
}

thread_local! {
    /// The system that is running, whose borrows cannot go through the engine.
    static RUNNING: Cell<Option<NonNull<Running<'static, 'static, 'static>>>> =
        const { Cell::new(None) };
}

/// Puts back what was in [`RUNNING`], also when unwinding.
struct Restore(Option<NonNull<Running<'static, 'static, 'static>>>);

impl Drop for Restore {
    fn drop(&mut self) {
        RUNNING.set(self.0);
    }
}

/// Calls `f`, during which the functions below work on `params` and `context`.
pub fn running<R>(params: &mut Params, context: Context<'_>, f: impl FnOnce() -> R) -> R {
    let mut running = Running { params, context };
    let _restore = Restore(RUNNING.replace(Some(NonNull::from_mut(&mut running).cast())));
    f()
}

/// Calls `f` with the system that is running.
fn access<R>(f: impl FnOnce(&mut Running<'_, '_, '_>) -> Result<R>) -> Result<R> {
    // Taken for as long as it is borrowed, so that there cannot be a second borrow.
    let taken = RUNNING.take();
    let _restore = Restore(taken);
    let Some(mut running) = taken else {
        bail!("this is only accessible when running systems");
    };
    // SAFETY: the pointer is only there during `running`, which has what it points to on its
    // stack and does not use it meanwhile, and `f` cannot keep anything of it: it has to work for
    // any lifetimes.
    f(unsafe { running.as_mut() })
}

impl Running<'_, '_, '_> {
    fn fetched(&self, query: usize, index: usize) -> Result<&Fetched> {
        self.context.queries[query]
            .get(index)
            .ok_or_else(|| anyhow!("the query has no component {index}"))
    }

    /// The same, if the system may change it.
    fn changeable(&self, query: usize, index: usize) -> Result<Component> {
        let fetched = self.fetched(query, index)?;
        if !fetched.mutable {
            bail!("the system did not ask to change this");
        }
        Ok(fetched.component.clone())
    }

    /// The component of the events that `query` is for.
    fn events(&self, query: usize) -> Result<ComponentId> {
        match self.fetched(query, 0)?.component {
            Component::Events(id) => Ok(id),
            _ => bail!("the system did not ask for events with this"),
        }
    }

    /// `name`, if mods can make and remove the resource.
    fn resource_of_mods(&self, name: String) -> Result<String> {
        match NamedResource::parse(name, &self.params.type_registry)? {
            NamedResource::OfMods(name) => Ok(name),
            // Bevy's own systems fail without some of them.
            _ => bail!("mods can only insert and remove resources of their own"),
        }
    }
}

pub fn spawn() -> Result<Entity> {
    access(|r| Ok(r.params.commands.spawn_empty().id()))
}

pub fn insert(entity: Entity, name: String, value: Vec<u8>) -> Result<()> {
    access(|r| {
        let params = &mut r.params;
        match Named::parse(name, &params.type_registry)? {
            Named::Transform => {
                let transform = transform_from_json(&value)?;
                params.commands.entity(entity).insert(transform);
                Ok(())
            }
            Named::Path(path) => insert_component(
                &mut params.commands,
                &params.type_registry,
                &params.codec,
                entity,
                path,
                value,
            ),
        }
    })
}

pub fn remove(entity: Entity, name: String) -> Result<()> {
    access(|r| {
        let params = &mut r.params;
        match Named::parse(name, &params.type_registry)? {
            Named::Transform => {
                params.commands.entity(entity).remove::<Transform>();
            }
            Named::Path(path) => {
                remove_component(&mut params.commands, &params.wasm_registry, entity, path);
            }
        }
        Ok(())
    })
}

pub fn despawn(entity: Entity) -> Result<()> {
    access(|r| {
        r.params.commands.entity(entity).despawn();
        Ok(())
    })
}

pub fn try_despawn(entity: Entity) -> Result<()> {
    access(|r| {
        r.params.commands.entity(entity).try_despawn();
        Ok(())
    })
}

/// The entities that `query` matches. All at once: that cannot change while the system runs.
pub fn entities(query: usize) -> Result<Vec<Entity>> {
    access(|r| {
        let query = r.params.queries.get_mut(query);
        Ok(query.iter().map(|entity| entity.id()).collect())
    })
}

pub fn get(query: usize, entity: Entity, index: usize) -> Result<Vec<u8>> {
    access(|r| {
        let component = r.fetched(query, index)?.component.clone();
        let query = r.params.queries.get_mut(query);
        let entity = query.get(entity)?;
        read(
            &entity,
            &component,
            &r.params.type_registry,
            &r.params.codec,
        )
    })
}

pub fn set(query: usize, entity: Entity, index: usize, value: Vec<u8>) -> Result<()> {
    access(|r| {
        let component = r.changeable(query, index)?;
        let mut query = r.params.queries.get_mut(query);
        let mut entity = query.get_mut(entity)?;
        write(
            &mut entity,
            &component,
            value,
            &r.params.type_registry,
            &r.params.codec,
        )
    })
}

/// The value of the resource that `query` is for, if there is one.
pub fn get_resource(query: usize) -> Result<Option<Vec<u8>>> {
    access(|r| {
        let component = r.fetched(query, 0)?.component.clone();
        let query = r.params.queries.get_mut(query);
        let entity = query.iter().next();
        let (types, codec) = (&r.params.type_registry, &r.params.codec);
        entity
            .map(|entity| read(&entity, &component, types, codec))
            .transpose()
    })
}

pub fn set_resource(query: usize, value: Vec<u8>) -> Result<()> {
    access(|r| {
        let component = r.changeable(query, 0)?;
        let mut query = r.params.queries.get_mut(query);
        let Some(mut entity) = query.iter_mut().next() else {
            bail!("there is no such resource now");
        };
        write(
            &mut entity,
            &component,
            value,
            &r.params.type_registry,
            &r.params.codec,
        )
    })
}

/// Makes the resource `name` once the system has run.
pub fn insert_resource(name: String, value: Vec<u8>) -> Result<()> {
    access(|r| {
        let name = r.resource_of_mods(name)?;
        let insert = move |world: &mut World| resource::insert(world, &name, value);
        r.params.resources.queue(insert);
        Ok(())
    })
}

/// Removes the resource `name` once the system has run.
pub fn remove_resource(name: String) -> Result<()> {
    access(|r| {
        let name = r.resource_of_mods(name)?;
        let remove = move |world: &mut World| resource::remove(world, &name);
        r.params.resources.queue(remove);
        Ok(())
    })
}

pub fn load_asset(path: String, kind: Kind) -> Result<State> {
    access(|r| Ok(r.context.assets.load(path, kind)))
}

pub fn unload_asset(path: String, kind: Kind) -> Result<()> {
    access(|r| {
        r.context.assets.unload(path, kind);
        Ok(())
    })
}

pub fn read_asset(path: String) -> Result<Option<Vec<u8>>> {
    access(|r| Ok(r.context.assets.read(path, &r.params.files)))
}

/// The events of `query` that the system has not read yet.
pub fn read_events(query: usize) -> Result<Vec<Event>> {
    access(|r| {
        let id = r.events(query)?;
        let Some(cursor) = r.context.cursors.get_mut(&query) else {
            bail!("the system did not ask to read this");
        };
        let query = r.params.queries.get_mut(query);
        let entity = query.iter().next().expect("nobody removes it");
        let messages = entity.get_by_id(id).expect("the query asks for it");
        // SAFETY: the values of such a component are `Messages<Event>`.
        let messages = unsafe { messages.deref::<Messages<Event>>() };
        Ok(cursor.read(messages).cloned().collect())
    })
}

pub fn write_event(query: usize, entity: Option<Entity>, value: Vec<u8>) -> Result<()> {
    access(|r| {
        r.changeable(query, 0)?;
        let id = r.events(query)?;
        let mut query = r.params.queries.get_mut(query);
        let mut of = query.iter_mut().next().expect("nobody removes it");
        let messages = of.get_mut_by_id(id).expect("the query asks for it");
        // SAFETY: the values of such a component are `Messages<Event>`.
        unsafe { messages.with_type::<Messages<Event>>() }.write(Event { entity, value });
        Ok(())
    })
}

fn read(
    entity: &FilteredEntityRef,
    component: &Component,
    types: &AppTypeRegistry,
    codec: &CodecResource,
) -> Result<Vec<u8>> {
    const ASKED: &str = "the query asks for it";
    match component {
        Component::Transform => transform_to_json(entity.get().expect(ASKED)),
        Component::Time => time_to_json(entity.get().expect(ASKED)),
        Component::OfMods(id) => {
            let value = entity.get_by_id(*id).expect(ASKED);
            // SAFETY: the values of such a component are `Json`.
            Ok(unsafe { value.deref::<Json>() }.0.clone())
        }
        Component::Events(_) => bail!("events are not read like this"),
        Component::Other(component) => get_component(entity, component, types, codec),
    }
}

fn write(
    entity: &mut FilteredEntityMut,
    component: &Component,
    value: Vec<u8>,
    types: &AppTypeRegistry,
    codec: &CodecResource,
) -> Result<()> {
    const ASKED: &str = "the query asks for it";
    match component {
        Component::Transform => {
            let transform = transform_from_json(&value)?;
            *entity.get_mut().expect(ASKED) = transform;
        }
        Component::Time => bail!("mods cannot change the time"),
        Component::OfMods(id) => {
            let mut old = entity.get_mut_by_id(*id).expect(ASKED);
            // SAFETY: the values of such a component are `Json`.
            unsafe { old.as_mut().deref_mut::<Json>() }.0 = value;
        }
        Component::Events(_) => bail!("events are not written like this"),
        Component::Other(component) => set_component(entity, component, value, types, codec)?,
    }
    Ok(())
}
