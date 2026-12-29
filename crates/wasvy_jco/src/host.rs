//! What mods can do to the world while one of their systems runs, called by `ts/host.ts`.

use crate::query::{BoxedBuilder, Fetched, Queries};
use anyhow::{Result, anyhow, bail};
use bevy::ecs::system::{ParamBuilder, ParamSetBuilder, SystemParam, SystemParamBuilder};
use bevy::prelude::*;
use std::cell::Cell;
use std::ptr::NonNull;
use wasm_bindgen::prelude::*;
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
    /// The system that is running, whose borrows cannot go through JavaScript.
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

/// Calls `f`, during which [`Host`] works on `params` and `queries`.
pub fn running<R>(params: &mut Params, queries: &[Vec<Fetched>], f: impl FnOnce() -> R) -> R {
    let mut running = Running { params, queries };
    let _restore = Restore(RUNNING.replace(Some(NonNull::from_mut(&mut running).cast())));
    f()
}

/// Calls `f` with the system that is running.
fn access<R>(f: impl FnOnce(&mut Running<'_, '_, '_>) -> Result<R>) -> Result<R, JsError> {
    // Taken for as long as it is borrowed, so that there cannot be a second borrow.
    let taken = RUNNING.take();
    let _restore = Restore(taken);
    let Some(mut running) = taken else {
        return Err(JsError::new("this is only accessible when running systems"));
    };
    // SAFETY: the pointer is only there during `running`, which has what it points to on its
    // stack and does not use it meanwhile, and `f` cannot keep anything of it: it has to work for
    // any lifetimes.
    f(unsafe { running.as_mut() }).map_err(|e| JsError::new(&format!("{e:#}")))
}

impl Running<'_, '_, '_> {
    fn fetched(&self, query: usize, index: usize) -> Result<&Fetched> {
        self.queries[query]
            .get(index)
            .ok_or_else(|| anyhow!("the query has no component {index}"))
    }
}

/// Entities are passed as their bits, and queries and components as their index.
#[wasm_bindgen]
pub struct Host;

#[wasm_bindgen]
impl Host {
    pub fn spawn(&self) -> Result<u64, JsError> {
        access(|r| Ok(r.params.commands.spawn_empty().id().to_bits()))
    }

    pub fn insert(&self, entity: u64, type_path: String, value: Vec<u8>) -> Result<(), JsError> {
        access(|r| {
            insert_component(
                &mut r.params.commands,
                &r.params.type_registry,
                &r.params.codec,
                Entity::from_bits(entity),
                type_path,
                value,
            )
        })
    }

    pub fn remove(&self, entity: u64, type_path: String) -> Result<(), JsError> {
        access(|r| {
            remove_component(
                &mut r.params.commands,
                &r.params.wasm_registry,
                Entity::from_bits(entity),
                type_path,
            );
            Ok(())
        })
    }

    pub fn despawn(&self, entity: u64) -> Result<(), JsError> {
        access(|r| {
            let entity = Entity::from_bits(entity);
            r.params.commands.entity(entity).despawn();
            Ok(())
        })
    }

    pub fn try_despawn(&self, entity: u64) -> Result<(), JsError> {
        access(|r| {
            let entity = Entity::from_bits(entity);
            r.params.commands.entity(entity).try_despawn();
            Ok(())
        })
    }

    /// The entities that `query` matches.
    pub fn entities(&self, query: usize) -> Result<Vec<u64>, JsError> {
        access(|r| {
            let query = r.params.queries.get_mut(query);
            Ok(query.iter().map(|entity| entity.id().to_bits()).collect())
        })
    }

    pub fn get(&self, query: usize, entity: u64, index: usize) -> Result<Vec<u8>, JsError> {
        access(|r| {
            let component = r.fetched(query, index)?.component.clone();
            let query = r.params.queries.get_mut(query);
            let entity = query.get(Entity::from_bits(entity))?;
            get_component(
                &entity,
                &component,
                &r.params.type_registry,
                &r.params.codec,
            )
        })
    }

    pub fn set(
        &self,
        query: usize,
        entity: u64,
        index: usize,
        value: Vec<u8>,
    ) -> Result<(), JsError> {
        access(|r| {
            let fetched = r.fetched(query, index)?;
            if !fetched.mutable {
                bail!("Component is not mutable!");
            }
            let component = fetched.component.clone();
            let mut query = r.params.queries.get_mut(query);
            let mut entity = query.get_mut(Entity::from_bits(entity))?;
            set_component(
                &mut entity,
                &component,
                value,
                &r.params.type_registry,
                &r.params.codec,
            )
        })
    }

    /// Calls a method that Bevy's reflection knows, with its arguments as JSON.
    pub fn invoke(
        &self,
        query: usize,
        entity: u64,
        index: usize,
        method: &str,
        params: &[u8],
    ) -> Result<Vec<u8>, JsError> {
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
            let entity = Entity::from_bits(entity);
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
    pub fn codec(&self) -> Result<String, JsError> {
        access(|r| Ok(r.params.codec.get_type()))
    }
}
