//! Builds the systems that mods declare, and adds them to the schedules of a world.

use crate::assets::Loaded;
use crate::engine::Module;
use crate::event::{self, Cursor};
use crate::query::{self, Fetched, QueryFor};
use crate::resource::{self, ResourceFor};
use crate::world::{self, Context, Params, running};
use anyhow::Result;
use bevy::ecs::schedule::{InternedScheduleLabel, ScheduleLabel};
use bevy::ecs::system::{BoxedSystem, LocalBuilder, SystemParamBuilder};
use bevy::log::trace;
use bevy::prelude::*;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A system, as the `setup` of a mod declared it.
#[derive(Default, Deserialize)]
pub struct Declaration {
    /// What the mod is given to run it.
    pub id: u32,
    /// For logs. Others may have the same.
    pub name: String,
    pub params: Vec<ParamFor>,
    pub schedules: Vec<DeclaredSchedule>,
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
#[derive(Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DeclaredSchedule {
    Startup,
    PreUpdate,
    Update,
    PostUpdate,
    FixedPreUpdate,
    FixedUpdate,
    FixedPostUpdate,
}

impl DeclaredSchedule {
    /// That of Bevy. `None` for the start, which is not one that Bevy runs.
    fn label(self) -> Option<InternedScheduleLabel> {
        Some(match self {
            Self::Startup => return None,
            Self::PreUpdate => PreUpdate.intern(),
            Self::Update => Update.intern(),
            Self::PostUpdate => PostUpdate.intern(),
            Self::FixedPreUpdate => FixedPreUpdate.intern(),
            Self::FixedUpdate => FixedUpdate.intern(),
            Self::FixedPostUpdate => FixedPostUpdate.intern(),
        })
    }
}

/// Runs the systems for the start of the mods that were loaded at the same time. Each time is a new schedule.
#[derive(ScheduleLabel, Clone, Debug, PartialEq, Eq, Hash)]
pub struct ModStartup;

/// All systems of mods, in any schedule.
#[derive(SystemSet, Clone, Debug, PartialEq, Eq, Hash)]
pub struct ModSystems;

/// One system in one schedule, which others can be ordered against.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Placed(usize);

impl Placed {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

impl SystemSet for Placed {
    /// So that Bevy's errors name the system, and not this.
    fn is_anonymous(&self) -> bool {
        true
    }

    fn dyn_clone(&self) -> Box<dyn SystemSet> {
        Box::new(*self)
    }
}

/// Adds the `systems` of the mod `name` to the schedules of `world`, and those for the start to `startup`. Returns why
/// some are missing.
pub fn add(
    world: &mut World,
    startup: &mut Schedule,
    name: &str,
    module: &Arc<Module>,
    assets: &Arc<Loaded>,
    systems: &[Declaration],
) -> Vec<anyhow::Error> {
    let mut errors = Vec::new();
    let builder = Builder {
        name,
        module,
        assets,
    };
    for schedule in [
        DeclaredSchedule::Startup,
        DeclaredSchedule::PreUpdate,
        DeclaredSchedule::Update,
        DeclaredSchedule::PostUpdate,
        DeclaredSchedule::FixedPreUpdate,
        DeclaredSchedule::FixedUpdate,
        DeclaredSchedule::FixedPostUpdate,
    ] {
        // Of those in another schedule, nobody is before or after.
        let placed: Vec<_> = systems
            .iter()
            .map(|system| system.schedules.contains(&schedule).then(Placed::new))
            .collect();
        for (system, set) in systems.iter().zip(&placed) {
            let Some(set) = *set else {
                continue;
            };
            let built = match builder.build(system, world) {
                Ok(built) => built,
                Err(error) => {
                    errors.push(error);
                    continue;
                }
            };
            let mut config = built.in_set(set).in_set(ModSystems);
            for other in system.before.iter().filter_map(|index| placed[*index]) {
                config = config.before(other);
            }
            for other in system.after.iter().filter_map(|index| placed[*index]) {
                config = config.after(other);
            }
            match schedule.label() {
                Some(label) => {
                    world.resource_mut::<Schedules>().add_systems(label, config);
                }
                None => {
                    startup.add_systems(config);
                }
            }
        }
    }
    errors
}

/// Builds the systems of one mod.
struct Builder<'a> {
    name: &'a str,
    module: &'a Arc<Module>,
    /// Those of the mod, which its systems share.
    assets: &'a Arc<Loaded>,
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

impl Builder<'_> {
    fn build(&self, system: &Declaration, world: &mut World) -> Result<BoxedSystem> {
        self.try_build(system, world)
            .map_err(|error| error.context(format!("cannot build `{}`", system.name)))
    }

    fn try_build(&self, system: &Declaration, world: &mut World) -> Result<BoxedSystem> {
        let mut params = Vec::new();
        let mut queries = Vec::new();
        let mut builders = Vec::new();
        let mut cursors = HashMap::new();
        for param in &system.params {
            let index = queries.len();
            let (fetched, builder) = match param {
                ParamFor::Commands => {
                    params.push(Param::Commands);
                    continue;
                }
                ParamFor::Query(items) => {
                    params.push(Param::Query(index));
                    query::resolve(items, world)?
                }
                ParamFor::Resource(resource) => {
                    params.push(Param::Resource(index));
                    let (fetched, builder) = resource::resolve(resource, world)?;
                    (vec![fetched], builder)
                }
                ParamFor::EventReader(name) => {
                    params.push(Param::EventReader(index));
                    let (fetched, builder, cursor) = event::resolve(name, false, world)?;
                    cursors.insert(index, cursor);
                    (vec![fetched], builder)
                }
                ParamFor::EventWriter(name) => {
                    params.push(Param::EventWriter(index));
                    let (fetched, builder, _) = event::resolve(name, true, world)?;
                    (vec![fetched], builder)
                }
            };
            queries.push(fetched);
            builders.push(builder);
        }
        let input = Input {
            module: self.module.clone(),
            assets: self.assets.clone(),
            id: system.id,
            name: system.name.clone(),
            params,
            queries,
            cursors,
        };
        let built = (LocalBuilder(input), world::params(builders))
            .build_state(world)
            .build_system(run)
            .with_name(format!("mod_host[{}]::{}", self.name, system.name));
        Ok(Box::new(IntoSystem::into_system(built)))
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
