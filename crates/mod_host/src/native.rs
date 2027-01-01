//! Runs mods with wasmtime.

use crate::query::QueryFor;
use crate::system::{Declaration, Param, Schedule};
use crate::world;
use anyhow::{Result, anyhow};
use bevy::ecs::entity::Entity;
use bindings::wasvy::ecs::app;
use wasmtime::Store;
use wasmtime::component::{Component, InstancePre, Linker, Resource, ResourceAny, Val};
use wasmtime_wasi::{ResourceTable, WasiCtx, WasiCtxView, WasiView};

mod bindings {
    wasmtime::component::bindgen!({
        path: "wit",
        world: "host",
        imports: { default: trappable },
        with: {
            "wasvy:ecs/app.app": super::App,
            "wasvy:ecs/app.commands": super::Commands,
            "wasvy:ecs/app.component": super::ComponentOf,
            "wasvy:ecs/app.entity": super::EntityId,
            "wasvy:ecs/app.entity-commands": super::EntityCommands,
            "wasvy:ecs/app.query": super::Query,
            "wasvy:ecs/app.query-result": super::QueryResult,
            "wasvy:ecs/app.serialize": super::Serialize,
            "wasvy:ecs/app.system": super::System,
        },
    });
}

/// What mods import, and the compiler for them.
pub struct Engine(Linker<Host>);

impl Engine {
    pub fn new() -> Self {
        let mut linker = Linker::new(&wasmtime::Engine::default());
        wasmtime_wasi::p2::add_to_linker_sync(&mut linker).expect("nothing else is there yet");
        app::add_to_linker::<_, wasmtime::component::HasSelf<Host>>(&mut linker, |host| host)
            .expect("WASI has no such interface");
        Self(linker)
    }

    pub async fn load(&self, bytes: &[u8]) -> Result<Module> {
        let component = Component::from_binary(self.0.engine(), bytes)?;
        Ok(Module(self.0.instantiate_pre(&component)?))
    }
}

pub struct Module(InstancePre<Host>);

impl Module {
    /// The systems the mod declared, up to where its `setup` failed if it did.
    pub fn setup(&self) -> (Vec<Declaration>, Result<()>) {
        let mut store = self.store(Some(Vec::new()));
        let result =
            resource(&mut store, App).and_then(|app| self.call(&mut store, "setup", &[app]));
        (store.into_data().declared.unwrap_or_default(), result)
    }

    /// Runs a system in a new instance of the mod.
    pub fn run(&self, system: &str, params: &[Param]) -> Result<()> {
        let mut store = self.store(None);
        let params = params
            .iter()
            .map(|param| match param {
                Param::Commands => resource(&mut store, Commands),
                Param::Query(index) => resource(&mut store, Query::new(*index)),
            })
            .collect::<Result<Vec<_>>>()?;
        self.call(&mut store, system, &params)
    }

    fn store(&self, declared: Option<Vec<Declaration>>) -> Store<Host> {
        // Mods have no arguments, environment variables, files or network.
        let wasi = WasiCtx::builder().inherit_stdio().build();
        let host = Host {
            declared,
            table: ResourceTable::new(),
            wasi,
        };
        Store::new(self.0.engine(), host)
    }

    fn call(&self, store: &mut Store<Host>, name: &str, params: &[Val]) -> Result<()> {
        let instance = self.0.instantiate(&mut *store)?;
        let function = instance
            .get_func(&mut *store, name)
            .ok_or_else(|| anyhow!("Missing {name} function"))?;
        Ok(function.call(store, params, &mut [])?)
    }
}

/// Gives the mod `value`, as a parameter.
fn resource<T: Send + 'static>(store: &mut Store<Host>, value: T) -> Result<Val> {
    let resource = store.data_mut().table.push(value)?;
    Ok(Val::Resource(ResourceAny::try_from_resource(
        resource, store,
    )?))
}

/// What an instance of a mod has of its own.
struct Host {
    /// The systems the mod declares, while its `setup` runs.
    declared: Option<Vec<Declaration>>,
    /// The values behind the handles the mod has.
    table: ResourceTable,
    wasi: WasiCtx,
}

impl Host {
    fn declaring(&mut self) -> Result<&mut Vec<Declaration>> {
        self.declared
            .as_mut()
            .ok_or_else(|| anyhow!("Systems can only be modified in a setup function"))
    }

    fn declaration(&mut self, system: &Resource<System>) -> wasmtime::Result<&mut Declaration> {
        let System(index) = *self.table.get(system)?;
        Ok(&mut trap(self.declaring())?[index])
    }
}

impl WasiView for Host {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.wasi,
            table: &mut self.table,
        }
    }
}

/// An error ends the mod's instance, with what it says.
fn trap<T>(result: Result<T>) -> wasmtime::Result<T> {
    result.map_err(wasmtime::Error::from_anyhow)
}

// The resources of the interface. A mod only gets handles of them, so it cannot make up an entity
// or a query.

pub struct App;
pub struct Commands;
pub struct EntityCommands(Entity);
pub struct EntityId(Entity);
pub struct Serialize;
/// By its index among those declared.
pub struct System(usize);

pub struct Query {
    index: usize,
    /// What is left of the entities it matches, once the mod has asked for the first.
    entities: Option<std::vec::IntoIter<Entity>>,
}

impl Query {
    fn new(index: usize) -> Self {
        Self {
            index,
            entities: None,
        }
    }
}

#[derive(Clone, Copy)]
pub struct QueryResult {
    query: usize,
    entity: Entity,
}

#[derive(Clone, Copy)]
pub struct ComponentOf {
    of: QueryResult,
    index: usize,
}

impl app::Host for Host {}

impl app::HostApp for Host {
    fn add_systems(
        &mut self,
        _: Resource<App>,
        schedule: app::Schedule,
        systems: Vec<Resource<System>>,
    ) -> wasmtime::Result<()> {
        let schedule = Schedule::from(schedule);
        for system in &systems {
            self.declaration(system)?.schedules.push(schedule.clone());
        }
        Ok(())
    }

    fn drop(&mut self, app: Resource<App>) -> wasmtime::Result<()> {
        self.table.delete(app)?;
        Ok(())
    }
}

impl app::HostSystem for Host {
    fn new(&mut self, name: String) -> wasmtime::Result<Resource<System>> {
        let declared = trap(self.declaring())?;
        let system = System(declared.len());
        declared.push(Declaration {
            name,
            ..Default::default()
        });
        Ok(self.table.push(system)?)
    }

    fn add_commands(&mut self, system: Resource<System>) -> wasmtime::Result<()> {
        self.declaration(&system)?.params.push(None);
        Ok(())
    }

    fn add_query(
        &mut self,
        system: Resource<System>,
        query: Vec<app::QueryFor>,
    ) -> wasmtime::Result<()> {
        let items = query.into_iter().map(QueryFor::from).collect();
        self.declaration(&system)?.params.push(Some(items));
        Ok(())
    }

    fn after(&mut self, system: Resource<System>, other: Resource<System>) -> wasmtime::Result<()> {
        let System(other) = *self.table.get(&other)?;
        self.declaration(&system)?.after.push(other);
        Ok(())
    }

    fn before(
        &mut self,
        system: Resource<System>,
        other: Resource<System>,
    ) -> wasmtime::Result<()> {
        let System(other) = *self.table.get(&other)?;
        self.declaration(&system)?.before.push(other);
        Ok(())
    }

    fn drop(&mut self, system: Resource<System>) -> wasmtime::Result<()> {
        self.table.delete(system)?;
        Ok(())
    }
}

impl app::HostCommands for Host {
    fn spawn_empty(&mut self, _: Resource<Commands>) -> wasmtime::Result<Resource<EntityCommands>> {
        Ok(self.table.push(EntityCommands(trap(world::spawn())?))?)
    }

    fn spawn(
        &mut self,
        commands: Resource<Commands>,
        bundle: app::Bundle,
    ) -> wasmtime::Result<Resource<EntityCommands>> {
        let spawned = self.spawn_empty(commands)?;
        let EntityCommands(entity) = *self.table.get(&spawned)?;
        trap(insert(entity, bundle))?;
        Ok(spawned)
    }

    fn entity(
        &mut self,
        _: Resource<Commands>,
        entity: Resource<EntityId>,
    ) -> wasmtime::Result<Resource<EntityCommands>> {
        let EntityId(entity) = *self.table.get(&entity)?;
        Ok(self.table.push(EntityCommands(entity))?)
    }

    fn drop(&mut self, commands: Resource<Commands>) -> wasmtime::Result<()> {
        self.table.delete(commands)?;
        Ok(())
    }
}

fn insert(entity: Entity, bundle: app::Bundle) -> Result<()> {
    for (type_path, value) in bundle {
        world::insert(entity, type_path, value)?;
    }
    Ok(())
}

impl app::HostEntityCommands for Host {
    fn id(&mut self, commands: Resource<EntityCommands>) -> wasmtime::Result<Resource<EntityId>> {
        let EntityCommands(entity) = *self.table.get(&commands)?;
        Ok(self.table.push(EntityId(entity))?)
    }

    fn insert(
        &mut self,
        commands: Resource<EntityCommands>,
        bundle: app::Bundle,
    ) -> wasmtime::Result<()> {
        let EntityCommands(entity) = *self.table.get(&commands)?;
        trap(insert(entity, bundle))
    }

    fn remove(
        &mut self,
        commands: Resource<EntityCommands>,
        types: app::BundleTypes,
    ) -> wasmtime::Result<()> {
        let EntityCommands(entity) = *self.table.get(&commands)?;
        for type_path in types {
            trap(world::remove(entity, type_path))?;
        }
        Ok(())
    }

    fn despawn(&mut self, commands: Resource<EntityCommands>) -> wasmtime::Result<()> {
        let EntityCommands(entity) = *self.table.get(&commands)?;
        trap(world::despawn(entity))
    }

    fn try_despawn(&mut self, commands: Resource<EntityCommands>) -> wasmtime::Result<()> {
        let EntityCommands(entity) = *self.table.get(&commands)?;
        trap(world::try_despawn(entity))
    }

    fn drop(&mut self, commands: Resource<EntityCommands>) -> wasmtime::Result<()> {
        self.table.delete(commands)?;
        Ok(())
    }
}

impl app::HostEntity for Host {
    fn drop(&mut self, entity: Resource<EntityId>) -> wasmtime::Result<()> {
        self.table.delete(entity)?;
        Ok(())
    }
}

impl app::HostQuery for Host {
    fn iter(&mut self, query: Resource<Query>) -> wasmtime::Result<Option<Resource<QueryResult>>> {
        let Query { index, entities } = self.table.get_mut(&query)?;
        let query = *index;
        let entities = match entities {
            Some(entities) => entities,
            None => entities.insert(trap(world::entities(query))?.into_iter()),
        };
        let Some(entity) = entities.next() else {
            return Ok(None);
        };
        Ok(Some(self.table.push(QueryResult { query, entity })?))
    }

    fn drop(&mut self, query: Resource<Query>) -> wasmtime::Result<()> {
        self.table.delete(query)?;
        Ok(())
    }
}

impl app::HostQueryResult for Host {
    fn entity(&mut self, result: Resource<QueryResult>) -> wasmtime::Result<Resource<EntityId>> {
        let QueryResult { entity, .. } = *self.table.get(&result)?;
        Ok(self.table.push(EntityId(entity))?)
    }

    fn component(
        &mut self,
        result: Resource<QueryResult>,
        index: app::ComponentIndex,
    ) -> wasmtime::Result<Resource<ComponentOf>> {
        let of = *self.table.get(&result)?;
        let index = index.into();
        Ok(self.table.push(ComponentOf { of, index })?)
    }

    fn drop(&mut self, result: Resource<QueryResult>) -> wasmtime::Result<()> {
        self.table.delete(result)?;
        Ok(())
    }
}

impl app::HostComponent for Host {
    fn get(
        &mut self,
        component: Resource<ComponentOf>,
    ) -> wasmtime::Result<app::SerializedComponent> {
        let ComponentOf { of, index } = *self.table.get(&component)?;
        trap(world::get(of.query, of.entity, index))
    }

    fn set(
        &mut self,
        component: Resource<ComponentOf>,
        value: app::SerializedComponent,
    ) -> wasmtime::Result<()> {
        let ComponentOf { of, index } = *self.table.get(&component)?;
        trap(world::set(of.query, of.entity, index, value))
    }

    fn invoke(
        &mut self,
        component: Resource<ComponentOf>,
        method: String,
        params: app::SerializedComponent,
    ) -> wasmtime::Result<app::SerializedComponent> {
        let ComponentOf { of, index } = *self.table.get(&component)?;
        trap(world::invoke(of.query, of.entity, index, &method, &params))
    }

    fn drop(&mut self, component: Resource<ComponentOf>) -> wasmtime::Result<()> {
        self.table.delete(component)?;
        Ok(())
    }
}

impl app::HostSerialize for Host {
    fn new(&mut self) -> wasmtime::Result<Resource<Serialize>> {
        Ok(self.table.push(Serialize)?)
    }

    fn get_type(&mut self, _: Resource<Serialize>) -> wasmtime::Result<String> {
        trap(world::codec())
    }

    fn drop(&mut self, serialize: Resource<Serialize>) -> wasmtime::Result<()> {
        self.table.delete(serialize)?;
        Ok(())
    }
}

impl From<app::QueryFor> for QueryFor {
    fn from(item: app::QueryFor) -> Self {
        match item {
            app::QueryFor::Ref(path) => Self::Ref(path),
            app::QueryFor::Mut(path) => Self::Mut(path),
            app::QueryFor::With(path) => Self::With(path),
            app::QueryFor::Without(path) => Self::Without(path),
        }
    }
}

impl From<app::Schedule> for Schedule {
    fn from(schedule: app::Schedule) -> Self {
        match schedule {
            app::Schedule::ModStartup => Self::ModStartup,
            app::Schedule::PreUpdate => Self::PreUpdate,
            app::Schedule::Update => Self::Update,
            app::Schedule::PostUpdate => Self::PostUpdate,
            app::Schedule::FixedPreUpdate => Self::FixedPreUpdate,
            app::Schedule::FixedUpdate => Self::FixedUpdate,
            app::Schedule::FixedPostUpdate => Self::FixedPostUpdate,
            app::Schedule::Custom(name) => Self::Custom(name),
        }
    }
}
