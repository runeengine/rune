//! Runs mods with wasmtime.

use crate::assets::{Kind, State};
use crate::query::QueryFor;
use crate::resource::ResourceFor;
use crate::system::{Declaration, DeclaredSchedule, Param, ParamFor};
use crate::world;
use anyhow::{Result, anyhow, bail};
use bevy::ecs::entity::Entity;
use bindings::rmod::api::{app, assets, config, ecs, events, types};
use bindings::{Guest, GuestPre};
use std::sync::Arc;
use wasmtime::Store;
use wasmtime::component::{Component, HasSelf, Linker, Resource};
use wasmtime_wasi::{ResourceTable, WasiCtx, WasiCtxView, WasiView};

mod bindings {
    wasmtime::component::bindgen!({
        path: "wit",
        world: "guest",
        imports: { default: trappable },
        with: {
            "rmod:api/app.app": super::App,
            "rmod:api/app.system": super::System,
            "rmod:api/ecs.commands": super::Commands,
            "rmod:api/ecs.component": super::ComponentOf,
            "rmod:api/ecs.entity": super::EntityId,
            "rmod:api/ecs.entity-commands": super::EntityCommands,
            "rmod:api/ecs.query": super::Query,
            "rmod:api/ecs.query-result": super::QueryResult,
            "rmod:api/ecs.res": super::Res,
            "rmod:api/events.event-reader": super::EventReader,
            "rmod:api/events.event-writer": super::EventWriter,
        },
    });
}

/// The version of the interface, as in `wit`.
const API: &str = "0.1.0";

/// What mods import, and the compiler for them.
pub struct Engine(Linker<Host>);

impl Engine {
    pub fn new() -> Self {
        let mut linker = Linker::new(&wasmtime::Engine::default());
        wasmtime_wasi::p2::add_to_linker_sync(&mut linker).expect("nothing else is there yet");
        Guest::add_to_linker::<_, HasSelf<Host>>(&mut linker, |host| host)
            .expect("WASI has no such interfaces");
        Self(linker)
    }

    /// `config` is the JSON that the mod gets.
    pub async fn load(&self, bytes: &[u8], config: Arc<str>) -> Result<Module> {
        let engine = self.0.engine();
        let component = Component::from_binary(engine, bytes)?;
        check_imports(
            component
                .component_type()
                .imports(engine)
                .map(|(name, _)| name),
        )?;
        let pre = self.0.instantiate_pre(&component)?;
        let pre = GuestPre::new(pre)
            .map_err(|e| anyhow!("it does not export what a mod has to: {e:#}"))?;
        Ok(Module { pre, config })
    }
}

/// Refuses mods made for another version of the interface, or for wasvy's, with an error that says so.
fn check_imports<'a>(names: impl Iterator<Item = &'a str>) -> Result<()> {
    for name in names {
        if let Some(version) = name
            .strip_prefix("rmod:api/")
            .and_then(|name| name.split_once('@'))
            .map(|(_, version)| version)
            .filter(|version| *version != API)
        {
            bail!("it needs rmod:api {version}, and this runtime has {API}: build it again");
        }
        if name.starts_with("wasvy:ecs/") {
            bail!(
                "it was made for an earlier runtime, with wasvy, and this one has rmod:api {API}"
            );
        }
    }
    Ok(())
}

pub struct Module {
    pre: GuestPre<Host>,
    config: Arc<str>,
}

impl Module {
    /// The systems the mod declared, up to where its `setup` failed if it did.
    pub fn setup(&self) -> (Vec<Declaration>, Result<()>) {
        let mut store = self.store(Some(Vec::new()));
        let result = self.call_setup(&mut store);
        (store.into_data().declared.unwrap_or_default(), result)
    }

    fn call_setup(&self, store: &mut Store<Host>) -> Result<()> {
        let app = store.data_mut().table.push(App)?;
        let guest = self.pre.instantiate(&mut *store)?;
        Ok(guest.call_setup(store, app)?)
    }

    /// Runs the system that the mod calls `id`, in a new instance of the mod.
    pub fn run(&self, id: u32, params: &[Param]) -> Result<()> {
        let mut store = self.store(None);
        let table = &mut store.data_mut().table;
        let params = params
            .iter()
            .map(|param| {
                Ok(match param {
                    Param::Commands => app::Param::Commands(table.push(Commands)?),
                    Param::Query(index) => app::Param::Query(table.push(Query::new(*index))?),
                    Param::Resource(index) => app::Param::Resource(table.push(Res(*index))?),
                    Param::EventReader(index) => {
                        app::Param::EventReader(table.push(EventReader(*index))?)
                    }
                    Param::EventWriter(index) => {
                        app::Param::EventWriter(table.push(EventWriter(*index))?)
                    }
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let guest = self.pre.instantiate(&mut store)?;
        Ok(guest.call_run(&mut store, id, &params)?)
    }

    fn store(&self, declared: Option<Vec<Declaration>>) -> Store<Host> {
        // Mods have no arguments, environment variables, files or network.
        let wasi = WasiCtx::builder().inherit_stdio().build();
        let host = Host {
            declared,
            config: self.config.clone(),
            table: ResourceTable::new(),
            wasi,
        };
        Store::new(self.pre.engine(), host)
    }
}

/// What an instance of a mod has of its own.
struct Host {
    /// The systems the mod declares, while its `setup` runs.
    declared: Option<Vec<Declaration>>,
    config: Arc<str>,
    /// The values behind the handles the mod has.
    table: ResourceTable,
    wasi: WasiCtx,
}

impl Host {
    fn declaring(&mut self) -> Result<&mut Vec<Declaration>> {
        self.declared
            .as_mut()
            .ok_or_else(|| anyhow!("systems can only be declared in `setup`"))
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
/// By its index among those declared.
pub struct System(usize);

/// By its index among the queries.
pub struct Res(usize);

/// By its index among the queries.
pub struct EventReader(usize);

/// By its index among the queries.
pub struct EventWriter(usize);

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

impl types::Host for Host {}
impl app::Host for Host {}
impl ecs::Host for Host {}
impl events::Host for Host {}

impl assets::Host for Host {
    fn load(&mut self, path: String, kind: assets::Kind) -> wasmtime::Result<assets::State> {
        Ok(match trap(world::load_asset(path, kind.into()))? {
            State::Loading => assets::State::Loading,
            State::Loaded => assets::State::Loaded,
            State::Failed(error) => assets::State::Failed(error),
        })
    }

    fn unload(&mut self, path: String, kind: assets::Kind) -> wasmtime::Result<()> {
        trap(world::unload_asset(path, kind.into()))
    }

    fn read(&mut self, path: String) -> wasmtime::Result<Option<Vec<u8>>> {
        trap(world::read_asset(path))
    }
}

impl From<assets::Kind> for Kind {
    fn from(kind: assets::Kind) -> Self {
        match kind {
            assets::Kind::Image => Self::Image,
            assets::Kind::File => Self::File,
        }
    }
}

impl config::Host for Host {
    fn get(&mut self) -> wasmtime::Result<types::Json> {
        Ok(self.config.as_bytes().to_vec())
    }
}

impl app::HostApp for Host {
    fn add_systems(
        &mut self,
        _: Resource<App>,
        schedule: app::Schedule,
        systems: Vec<Resource<System>>,
    ) -> wasmtime::Result<()> {
        let schedule = DeclaredSchedule::from(schedule);
        for system in &systems {
            self.declaration(system)?.schedules.push(schedule);
        }
        Ok(())
    }

    fn drop(&mut self, app: Resource<App>) -> wasmtime::Result<()> {
        self.table.delete(app)?;
        Ok(())
    }
}

impl app::HostSystem for Host {
    fn new(&mut self, id: u32, name: String) -> wasmtime::Result<Resource<System>> {
        let declared = trap(self.declaring())?;
        let system = System(declared.len());
        declared.push(Declaration {
            id,
            name,
            ..Default::default()
        });
        Ok(self.table.push(system)?)
    }

    fn add_commands(&mut self, system: Resource<System>) -> wasmtime::Result<()> {
        self.declaration(&system)?.params.push(ParamFor::Commands);
        Ok(())
    }

    fn add_query(
        &mut self,
        system: Resource<System>,
        query: Vec<ecs::QueryFor>,
    ) -> wasmtime::Result<()> {
        let items = query.into_iter().map(QueryFor::from).collect();
        self.declaration(&system)?
            .params
            .push(ParamFor::Query(items));
        Ok(())
    }

    fn add_resource(
        &mut self,
        system: Resource<System>,
        access: ecs::ResourceFor,
    ) -> wasmtime::Result<()> {
        let access = match access {
            ecs::ResourceFor::Ref(name) => ResourceFor::Ref(name),
            ecs::ResourceFor::Mut(name) => ResourceFor::Mut(name),
        };
        let params = &mut self.declaration(&system)?.params;
        params.push(ParamFor::Resource(access));
        Ok(())
    }

    fn add_event_reader(
        &mut self,
        system: Resource<System>,
        event: types::Name,
    ) -> wasmtime::Result<()> {
        let params = &mut self.declaration(&system)?.params;
        params.push(ParamFor::EventReader(event));
        Ok(())
    }

    fn add_event_writer(
        &mut self,
        system: Resource<System>,
        event: types::Name,
    ) -> wasmtime::Result<()> {
        let params = &mut self.declaration(&system)?.params;
        params.push(ParamFor::EventWriter(event));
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

impl ecs::HostCommands for Host {
    fn spawn_empty(&mut self, _: Resource<Commands>) -> wasmtime::Result<Resource<EntityCommands>> {
        Ok(self.table.push(EntityCommands(trap(world::spawn())?))?)
    }

    fn spawn(
        &mut self,
        commands: Resource<Commands>,
        components: ecs::Components,
    ) -> wasmtime::Result<Resource<EntityCommands>> {
        let spawned = self.spawn_empty(commands)?;
        let EntityCommands(entity) = *self.table.get(&spawned)?;
        trap(insert(entity, components))?;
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

    fn insert_resource(
        &mut self,
        _: Resource<Commands>,
        name: types::Name,
        value: types::Json,
    ) -> wasmtime::Result<()> {
        trap(world::insert_resource(name, value))
    }

    fn remove_resource(
        &mut self,
        _: Resource<Commands>,
        name: types::Name,
    ) -> wasmtime::Result<()> {
        trap(world::remove_resource(name))
    }

    fn drop(&mut self, commands: Resource<Commands>) -> wasmtime::Result<()> {
        self.table.delete(commands)?;
        Ok(())
    }
}

fn insert(entity: Entity, components: ecs::Components) -> Result<()> {
    for (name, value) in components {
        world::insert(entity, name, value)?;
    }
    Ok(())
}

impl ecs::HostEntityCommands for Host {
    fn id(&mut self, commands: Resource<EntityCommands>) -> wasmtime::Result<Resource<EntityId>> {
        let EntityCommands(entity) = *self.table.get(&commands)?;
        Ok(self.table.push(EntityId(entity))?)
    }

    fn insert(
        &mut self,
        commands: Resource<EntityCommands>,
        components: ecs::Components,
    ) -> wasmtime::Result<()> {
        let EntityCommands(entity) = *self.table.get(&commands)?;
        trap(insert(entity, components))
    }

    fn remove(
        &mut self,
        commands: Resource<EntityCommands>,
        names: Vec<types::Name>,
    ) -> wasmtime::Result<()> {
        let EntityCommands(entity) = *self.table.get(&commands)?;
        for name in names {
            trap(world::remove(entity, name))?;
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

impl ecs::HostEntity for Host {
    fn drop(&mut self, entity: Resource<EntityId>) -> wasmtime::Result<()> {
        self.table.delete(entity)?;
        Ok(())
    }
}

impl ecs::HostQuery for Host {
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

    fn get(
        &mut self,
        query: Resource<Query>,
        entity: Resource<EntityId>,
    ) -> wasmtime::Result<Option<Resource<QueryResult>>> {
        let Query { index: query, .. } = *self.table.get(&query)?;
        let EntityId(entity) = *self.table.get(&entity)?;
        if !trap(world::matches(query, entity))? {
            return Ok(None);
        }
        Ok(Some(self.table.push(QueryResult { query, entity })?))
    }

    fn drop(&mut self, query: Resource<Query>) -> wasmtime::Result<()> {
        self.table.delete(query)?;
        Ok(())
    }
}

impl ecs::HostRes for Host {
    fn get(&mut self, resource: Resource<Res>) -> wasmtime::Result<Option<types::Json>> {
        let Res(query) = *self.table.get(&resource)?;
        trap(world::get_resource(query))
    }

    fn set(&mut self, resource: Resource<Res>, value: types::Json) -> wasmtime::Result<()> {
        let Res(query) = *self.table.get(&resource)?;
        trap(world::set_resource(query, value))
    }

    fn drop(&mut self, resource: Resource<Res>) -> wasmtime::Result<()> {
        self.table.delete(resource)?;
        Ok(())
    }
}

impl events::HostEventReader for Host {
    fn read(&mut self, reader: Resource<EventReader>) -> wasmtime::Result<Vec<events::Event>> {
        let EventReader(query) = *self.table.get(&reader)?;
        let mut read = Vec::new();
        for event in trap(world::read_events(query))? {
            let entity = event.entity;
            let entity = entity.map(|entity| self.table.push(EntityId(entity)));
            read.push(events::Event {
                entity: entity.transpose()?,
                value: event.value,
            });
        }
        Ok(read)
    }

    fn drop(&mut self, reader: Resource<EventReader>) -> wasmtime::Result<()> {
        self.table.delete(reader)?;
        Ok(())
    }
}

impl events::HostEventWriter for Host {
    fn write(
        &mut self,
        writer: Resource<EventWriter>,
        entity: Option<Resource<EntityId>>,
        value: types::Json,
    ) -> wasmtime::Result<()> {
        let EventWriter(query) = *self.table.get(&writer)?;
        let entity = match entity {
            Some(entity) => Some(self.table.get(&entity)?.0),
            None => None,
        };
        trap(world::write_event(query, entity, value))
    }

    fn drop(&mut self, writer: Resource<EventWriter>) -> wasmtime::Result<()> {
        self.table.delete(writer)?;
        Ok(())
    }
}

impl ecs::HostQueryResult for Host {
    fn entity(&mut self, result: Resource<QueryResult>) -> wasmtime::Result<Resource<EntityId>> {
        let QueryResult { entity, .. } = *self.table.get(&result)?;
        Ok(self.table.push(EntityId(entity))?)
    }

    fn component(
        &mut self,
        result: Resource<QueryResult>,
        index: u8,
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

impl ecs::HostComponent for Host {
    fn get(&mut self, component: Resource<ComponentOf>) -> wasmtime::Result<types::Json> {
        let ComponentOf { of, index } = *self.table.get(&component)?;
        trap(world::get(of.query, of.entity, index))
    }

    fn set(
        &mut self,
        component: Resource<ComponentOf>,
        value: types::Json,
    ) -> wasmtime::Result<()> {
        let ComponentOf { of, index } = *self.table.get(&component)?;
        trap(world::set(of.query, of.entity, index, value))
    }

    fn drop(&mut self, component: Resource<ComponentOf>) -> wasmtime::Result<()> {
        self.table.delete(component)?;
        Ok(())
    }
}

impl From<ecs::QueryFor> for QueryFor {
    fn from(item: ecs::QueryFor) -> Self {
        match item {
            ecs::QueryFor::Ref(path) => Self::Ref(path),
            ecs::QueryFor::Mut(path) => Self::Mut(path),
            ecs::QueryFor::With(path) => Self::With(path),
            ecs::QueryFor::Without(path) => Self::Without(path),
        }
    }
}

impl From<app::Schedule> for DeclaredSchedule {
    fn from(schedule: app::Schedule) -> Self {
        match schedule {
            app::Schedule::Startup => Self::Startup,
            app::Schedule::PreUpdate => Self::PreUpdate,
            app::Schedule::Update => Self::Update,
            app::Schedule::PostUpdate => Self::PostUpdate,
            app::Schedule::FixedPreUpdate => Self::FixedPreUpdate,
            app::Schedule::FixedUpdate => Self::FixedUpdate,
            app::Schedule::FixedPostUpdate => Self::FixedPostUpdate,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mods_for_another_interface_are_told_so() {
        let check = |names: &[&str]| check_imports(names.iter().copied());
        check(&["wasi:cli/environment@0.2.6", "rmod:api/app@0.1.0"]).unwrap();
        let newer = check(&["rmod:api/app@0.2.0"]).unwrap_err().to_string();
        assert!(
            newer.contains("0.2.0") && newer.contains("0.1.0"),
            "{newer}"
        );
        assert!(check(&["wasvy:ecs/app@0.0.11"]).is_err());
    }
}
