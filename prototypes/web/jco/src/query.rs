//! The queries of a mod's system.

use anyhow::{Result, anyhow};
use bevy::ecs::component::ComponentId;
use bevy::ecs::query::FilteredAccess;
use bevy::ecs::system::QueryParamBuilder;
use bevy::ecs::world::FilteredEntityMut;
use bevy::prelude::*;
use serde::Deserialize;
use wasvy_runtime::component::{ComponentRef, get_component_id_for_filter};

pub type Queries<'w, 's> =
    ParamSet<'w, 's, Vec<Query<'static, 'static, FilteredEntityMut<'static, 'static>>>>;

pub type BoxedBuilder =
    QueryParamBuilder<Box<dyn FnOnce(&mut QueryBuilder<FilteredEntityMut<'static, 'static>>)>>;

/// The `query-for` of wasvy's interface: a type, by its path, and what the system does with it.
#[derive(Clone, Deserialize)]
#[serde(tag = "tag", content = "val", rename_all = "kebab-case")]
pub enum QueryFor {
    Ref(String),
    Mut(String),
    With(String),
    Without(String),
}

/// A component that a query gives. Filters are not among them.
pub struct Fetched {
    pub component: ComponentRef,
    pub mutable: bool,
}

/// The components a query gives, by their index, and how to build it within `access`.
pub fn resolve(
    items: &[QueryFor],
    world: &mut World,
    access: FilteredAccess,
) -> Result<(Vec<Fetched>, BoxedBuilder)> {
    let mut fetched = Vec::new();
    let mut with: Vec<ComponentId> = Vec::new();
    let mut without: Vec<ComponentId> = Vec::new();
    for item in items {
        match item {
            QueryFor::Ref(path) | QueryFor::Mut(path) => fetched.push(Fetched {
                component: ComponentRef::new(path, world)?,
                mutable: matches!(item, QueryFor::Mut(_)),
            }),
            QueryFor::With(path) => with.push(
                get_component_id_for_filter(path, world)
                    .ok_or_else(|| anyhow!("{path} is not a component"))?,
            ),
            // No entity has what is not a component.
            QueryFor::Without(path) => without.extend(get_component_id_for_filter(path, world)),
        }
    }
    let ids: Vec<_> = fetched
        .iter()
        .map(|f| (f.component.component_id(), f.mutable))
        .collect();
    let builder: BoxedBuilder = QueryParamBuilder::new_box(move |builder| {
        builder.extend_access(access);
        for (id, mutable) in ids {
            if mutable {
                builder.mut_id(id);
            } else {
                builder.ref_id(id);
            }
        }
        for id in with {
            builder.with_id(id);
        }
        for id in without {
            builder.without_id(id);
        }
    });
    Ok((fetched, builder))
}
