//! Finds the systems a mod declares, and builds them for a world.

use crate::assets::{Loaded, Loader};
use crate::engine::Module;
use crate::event::{self, Cursor};
use crate::query::{self, Fetched, QueryFor};
use crate::resource::{self, ResourceFor};
use crate::world::{self, Context, Params, running};
use anyhow::{Result, anyhow};
use bevy::ecs::system::{BoxedSystem, LocalBuilder, SystemParamBuilder};
use bevy::log::trace;
use bevy::prelude::*;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::Arc;
use wasvy_runtime::asset::ModDiscovery;
use wasvy_runtime::schedule::ModScheduleName;
use wasvy_runtime::system::{ModSystemBuild, ModSystemContext, ModSystemDefinition, ModSystemName};

/// A system, as the `setup` of a mod declared it.
#[derive(Default, Deserialize)]
pub struct Declaration {
    /// What the mod is given to run it.
    pub id: u32,
    /// For logs. Others may have the same.
    pub name: String,
    pub params: Vec<ParamFor>,
    pub schedules: Vec<Schedule>,
    /// Indices of other systems.
    pub before: Vec<usize>,
    pub after: Vec<usize>,
}

/// What a system asks for.
#[derive(Clone, Deserialize)]
#[serde(tag = "tag", content = "val", rename_all = "kebab-case")]
pub enum ParamFor {
    Commands,
    Query(Vec<QueryFor>),
    Resource(ResourceFor),
    EventReader(String),
    EventWriter(String),
}

/// What a system is called with. All but commands are by their index among the queries of the system.
#[derive(Clone, Copy)]
pub enum Param {
    Commands,
    Query(usize),
    Resource(usize),
    EventReader(usize),
    EventWriter(usize),
}

/// The `schedule` of the interface.
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Schedule {
    Startup,
    PreUpdate,
    Update,
    PostUpdate,
    FixedPreUpdate,
    FixedUpdate,
    FixedPostUpdate,
}

impl From<Schedule> for ModScheduleName {
    fn from(schedule: Schedule) -> Self {
        match schedule {
            Schedule::Startup => Self::ModStartup,
            Schedule::PreUpdate => Self::PreUpdate,
            Schedule::Update => Self::Update,
            Schedule::PostUpdate => Self::PostUpdate,
            Schedule::FixedPreUpdate => Self::FixedPreUpdate,
            Schedule::FixedUpdate => Self::FixedUpdate,
            Schedule::FixedPostUpdate => Self::FixedPostUpdate,
        }
    }
}

/// Runs the `setup` of `module`. What it declared before it failed, if it did, is kept. Its systems load assets with
/// `loader`.
pub fn discover(module: Module, loader: Loader) -> ModDiscovery {
    let module = Arc::new(module);
    let assets = Arc::new(Loaded::new(loader));
    let (systems, result) = module.setup();
    let mut discovery = ModDiscovery::default();
    if let Err(error) = result {
        // In one message: only the outermost of an error is shown.
        discovery.errors.push(anyhow!("setup failed: {error:#}"));
    }
    // Only systems that are in a schedule can be ordered against.
    let names = |indices: &[usize]| {
        indices
            .iter()
            .filter(|index| !systems[**index].schedules.is_empty())
            .map(|index| unique_name(&systems, *index))
            .collect()
    };
    for (index, system) in systems.iter().enumerate() {
        if system.schedules.is_empty() {
            continue;
        }
        let factory = Factory {
            module: module.clone(),
            assets: assets.clone(),
            id: system.id,
            name: system.name.clone(),
            params: system.params.clone(),
        };
        let mut definition = ModSystemDefinition::new(unique_name(&systems, index), factory)
            .in_schedules(system.schedules.iter().copied().map(Into::into));
        definition.before = names(&system.before);
        definition.after = names(&system.after);
        discovery.systems.push(definition);
    }
    discovery
}

/// `wasvy_runtime` refuses two systems of a mod with the same name.
fn unique_name(systems: &[Declaration], index: usize) -> ModSystemName {
    ModSystemName::from(format!("{}#{index}", systems[index].name))
}

struct Factory {
    module: Arc<Module>,
    assets: Arc<Loaded>,
    id: u32,
    name: String,
    params: Vec<ParamFor>,
}

/// What a system keeps between its runs.
struct Input {
    module: Arc<Module>,
    /// Those of the mod, which its systems share.
    assets: Arc<Loaded>,
    id: u32,
    name: String,
    params: Vec<Param>,
    queries: Vec<Vec<Fetched>>,
    /// How far it has read the events it asks for, by the index of their queries.
    cursors: HashMap<usize, Cursor>,
}

impl FromWorld for Input {
    fn from_world(_: &mut World) -> Self {
        unreachable!("it is always given to the builder")
    }
}

impl ModSystemBuild for Factory {
    fn build(&self, context: ModSystemContext<'_>) -> Result<BoxedSystem> {
        let ModSystemContext {
            world,
            mod_name,
            access,
        } = context;
        let mut params = Vec::new();
        let mut queries = Vec::new();
        let mut builders = Vec::new();
        let mut cursors = HashMap::new();
        for param in &self.params {
            let index = queries.len();
            let access = access.clone();
            let (fetched, builder) = match param {
                ParamFor::Commands => {
                    params.push(Param::Commands);
                    continue;
                }
                ParamFor::Query(items) => {
                    params.push(Param::Query(index));
                    query::resolve(items, world, access)?
                }
                ParamFor::Resource(resource) => {
                    params.push(Param::Resource(index));
                    let (fetched, builder) = resource::resolve(resource, world, access)?;
                    (vec![fetched], builder)
                }
                ParamFor::EventReader(name) => {
                    params.push(Param::EventReader(index));
                    let (fetched, builder, cursor) = event::resolve(name, false, world, access)?;
                    cursors.insert(index, cursor);
                    (vec![fetched], builder)
                }
                ParamFor::EventWriter(name) => {
                    params.push(Param::EventWriter(index));
                    let (fetched, builder, _) = event::resolve(name, true, world, access)?;
                    (vec![fetched], builder)
                }
            };
            queries.push(fetched);
            builders.push(builder);
        }
        let input = Input {
            module: self.module.clone(),
            assets: self.assets.clone(),
            id: self.id,
            name: self.name.clone(),
            params,
            queries,
            cursors,
        };
        let system = (LocalBuilder(input), world::params(builders))
            .build_state(world)
            .build_system(run)
            .with_name(format!("mod_host[{mod_name}]::{}", self.name));
        Ok(Box::new(IntoSystem::into_system(system)))
    }
}

fn run(mut input: Local<Input>, mut params: Params) -> bevy::ecs::error::Result {
    let input = &mut *input;
    trace!("Running system \"{}\"", input.name);
    let context = Context {
        queries: &input.queries,
        cursors: &mut input.cursors,
        assets: &input.assets,
    };
    let result = running(&mut params, context, || {
        input.module.run(input.id, &input.params)
    });
    result.map_err(|e| e.context(format!("mod system `{}` failed", input.name)))?;
    Ok(())
}
