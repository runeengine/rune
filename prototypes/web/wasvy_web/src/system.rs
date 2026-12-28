//! Finds the systems a mod declares, and builds them for a world.

use crate::host::{self, Params, running};
use crate::query::{Fetched, QueryFor, resolve};
use crate::{Module, js};
use anyhow::{Result, anyhow};
use bevy::ecs::system::{BoxedSystem, LocalBuilder, SystemParamBuilder};
use bevy::log::trace;
use bevy::prelude::*;
use serde::Deserialize;
use std::sync::Arc;
use wasvy_runtime::asset::ModDiscovery;
use wasvy_runtime::schedule::ModScheduleName;
use wasvy_runtime::system::{ModSystemBuild, ModSystemContext, ModSystemDefinition, ModSystemName};

/// What the `setup` of a mod declared, up to where it failed if it did.
#[derive(Deserialize)]
struct Setup {
    systems: Vec<Declaration>,
    error: Option<String>,
}

#[derive(Deserialize)]
struct Declaration {
    name: String,
    /// The items of a query, or `None` for commands.
    params: Vec<Option<Vec<QueryFor>>>,
    schedules: Vec<Schedule>,
    /// Indices of other systems.
    before: Vec<usize>,
    after: Vec<usize>,
}

/// The `schedule` of wasvy's interface.
#[derive(Clone, Deserialize)]
#[serde(tag = "tag", content = "val", rename_all = "kebab-case")]
enum Schedule {
    ModStartup,
    PreUpdate,
    Update,
    PostUpdate,
    FixedPreUpdate,
    FixedUpdate,
    FixedPostUpdate,
    Custom(String),
}

impl From<Schedule> for ModScheduleName {
    fn from(schedule: Schedule) -> Self {
        match schedule {
            Schedule::ModStartup => Self::ModStartup,
            Schedule::PreUpdate => Self::PreUpdate,
            Schedule::Update => Self::Update,
            Schedule::PostUpdate => Self::PostUpdate,
            Schedule::FixedPreUpdate => Self::FixedPreUpdate,
            Schedule::FixedUpdate => Self::FixedUpdate,
            Schedule::FixedPostUpdate => Self::FixedPostUpdate,
            Schedule::Custom(name) => Self::Custom(name),
        }
    }
}

pub fn discover(module: &Arc<Module>) -> Result<ModDiscovery> {
    let Setup { systems, error } = serde_json::from_str(&js::setup(module.0))?;
    let mut discovery = ModDiscovery::default();
    if let Some(error) = error {
        discovery.errors.push(anyhow!("setup failed: {error}"));
    }
    // Only systems that are in a schedule can be ordered against.
    let names = |indices: &[usize]| {
        indices
            .iter()
            .map(|index| &systems[*index])
            .filter(|system| !system.schedules.is_empty())
            .map(|system| ModSystemName::from(system.name.clone()))
            .collect()
    };
    for system in systems.iter().filter(|s| !s.schedules.is_empty()) {
        let factory = Factory {
            module: module.clone(),
            name: system.name.clone(),
            params: system.params.clone(),
        };
        let mut definition = ModSystemDefinition::new(system.name.clone(), factory)
            .in_schedules(system.schedules.iter().cloned().map(Into::into));
        definition.before = names(&system.before);
        definition.after = names(&system.after);
        discovery.systems.push(definition);
    }
    Ok(discovery)
}

struct Factory {
    module: Arc<Module>,
    name: String,
    params: Vec<Option<Vec<QueryFor>>>,
}

/// What a system keeps between its runs.
struct Input {
    module: Arc<Module>,
    name: String,
    /// The index of a query, or -1 for commands.
    params: Vec<i32>,
    queries: Vec<Vec<Fetched>>,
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
        for param in &self.params {
            let Some(items) = param else {
                params.push(-1);
                continue;
            };
            let (fetched, builder) = resolve(items, world, access.clone())?;
            params.push(queries.len() as i32);
            queries.push(fetched);
            builders.push(builder);
        }
        let input = Input {
            module: self.module.clone(),
            name: self.name.clone(),
            params,
            queries,
        };
        let system = (LocalBuilder(input), host::params(builders))
            .build_state(world)
            .build_system(run)
            .with_name(format!("wasvy_web[{mod_name}]::{}", self.name));
        Ok(Box::new(IntoSystem::into_system(system)))
    }
}

fn run(input: Local<Input>, mut params: Params) -> bevy::ecs::error::Result {
    trace!("Running system \"{}\"", input.name);
    running(&mut params, &input.queries, || {
        js::run(input.module.0, &input.name, &input.params)
    })
    .map_err(|e| js::error(e).context(format!("mod system `{}` failed", input.name)))?;
    Ok(())
}
