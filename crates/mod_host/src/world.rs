//! What mods can do to the world while one of their systems runs. The engines call this for the
//! functions that mods import.

use crate::query::{BoxedBuilder, Fetched, Queries};
use anyhow::{Result, anyhow, bail};
use bevy::ecs::system::{ParamBuilder, ParamSetBuilder, SystemParam, SystemParamBuilder};
use bevy::prelude::*;
use std::cell::Cell;
use std::ptr::NonNull;
use wasvy_runtime::commands::RuntimeCommands;
use wasvy_runtime::component::{
    WasmComponentRegistry, get_component, insert_component, remove_component, set_component,
    with_component_mut, with_component_ref,
};
use wasvy_runtime::methods::MethodTarget;
use wasvy_runtime::prelude::FunctionIndex;
use wasvy_runtime::serialize::CodecResource;

/// The params of every mod's system.
#[derive(SystemParam)]
#[system_param(builder)]
pub struct Params<'w, 's> {
    pub commands: RuntimeCommands<'w, 's>,
    pub type_registry: Res<'w, AppTypeRegistry>,
    pub codec: Res<'w, CodecResource>,
    pub wasm_registry: Res<'w, WasmComponentRegistry>,
    pub function_index: Res<'w, FunctionIndex>,
    pub queries: Queries<'w, 's>,
}

/// Builds [`Params`] with these queries.
pub fn params(queries: Vec<BoxedBuilder>) -> impl SystemParamBuilder<Params<'static, 'static>> {
    ParamsBuilder {
        commands: ParamBuilder,
        type_registry: ParamBuilder,
        codec: ParamBuilder,
        wasm_registry: ParamBuilder,
        function_index: ParamBuilder,
        queries: ParamSetBuilder(queries),
    }
}

struct Running<'a, 'w, 's> {
    params: &'a mut Params<'w, 's>,
    queries: &'a [Vec<Fetched>],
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

/// Calls `f`, during which the functions below work on `params` and `queries`.
pub fn running<R>(params: &mut Params, queries: &[Vec<Fetched>], f: impl FnOnce() -> R) -> R {
    let mut running = Running { params, queries };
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
        self.queries[query]
            .get(index)
            .ok_or_else(|| anyhow!("the query has no component {index}"))
    }
}

pub fn spawn() -> Result<Entity> {
    access(|r| Ok(r.params.commands.spawn_empty().id()))
}

pub fn insert(entity: Entity, type_path: String, value: Vec<u8>) -> Result<()> {
    access(|r| {
        insert_component(
            &mut r.params.commands,
            &r.params.type_registry,
            &r.params.codec,
            entity,
            type_path,
            value,
        )
    })
}

pub fn remove(entity: Entity, type_path: String) -> Result<()> {
    access(|r| {
        remove_component(
            &mut r.params.commands,
            &r.params.wasm_registry,
            entity,
            type_path,
        );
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
        get_component(
            &query.get(entity)?,
            &component,
            &r.params.type_registry,
            &r.params.codec,
        )
    })
}

pub fn set(query: usize, entity: Entity, index: usize, value: Vec<u8>) -> Result<()> {
    access(|r| {
        let fetched = r.fetched(query, index)?;
        if !fetched.mutable {
            bail!("Component is not mutable!");
        }
        let component = fetched.component.clone();
        let mut query = r.params.queries.get_mut(query);
        set_component(
            &mut query.get_mut(entity)?,
            &component,
            value,
            &r.params.type_registry,
            &r.params.codec,
        )
    })
}

/// Calls a method that Bevy's reflection knows, with its arguments as JSON.
pub fn invoke(
    query: usize,
    entity: Entity,
    index: usize,
    method: &str,
    params: &[u8],
) -> Result<Vec<u8>> {
    access(|r| {
        let fetched = r.fetched(query, index)?;
        let (component, mutable) = (fetched.component.clone(), fetched.mutable);
        let registry = &r.params.type_registry;
        let call = |target: MethodTarget<'_>| {
            let (path, codec) = (component.type_path(), &r.params.codec);
            r.params
                .function_index
                .invoke(path, method, target, params, registry, codec)
        };
        let mut query = r.params.queries.get_mut(query);
        if mutable {
            let mut entity = query.get_mut(entity)?;
            with_component_mut(&mut entity, &component, registry, |value| {
                call(MethodTarget::Write(value))
            })
        } else {
            let entity = query.get(entity)?;
            with_component_ref(&entity, &component, registry, |value| {
                call(MethodTarget::Read(value))
            })
        }
    })
}

/// The name of the format that components are passed in.
pub fn codec() -> Result<String> {
    access(|r| Ok(r.params.codec.get_type()))
}
