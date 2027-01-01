//! Queries: the entities that have some components.

use crate::api::rmod::api::app::{self, Param};
use crate::api::rmod::api::ecs::{self, QueryFor, QueryResult};
use crate::{Component, Entity, Params, SystemParam, from_json, to_json};
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::marker::PhantomData;
use std::ops::{Deref, DerefMut};

/// Goes through the entities that have all of `D` and fit `F`.
///
/// `D` is [`Ref`], [`Mut`], [`Entity`], or several as a tuple. `F` is [`With`], [`Without`], or several as a tuple.
pub struct Query<D, F = ()>(ecs::Query, PhantomData<fn() -> (D, F)>);

impl<D: QueryItem, F: QueryFilter> SystemParam for Query<D, F> {
    fn declare(system: &app::System) {
        let mut items = Vec::new();
        D::declare(&mut items);
        F::declare(&mut items);
        system.add_query(&items);
    }

    fn take(params: &mut Params) -> Option<Self> {
        match params.next() {
            Some(Param::Query(query)) => Some(Self(query, PhantomData)),
            _ => unreachable!("the runtime gives what was asked for"),
        }
    }
}

impl<D: QueryItem, F> Query<D, F> {
    /// What it gives of `entity`, such as one that an event is about. `None` if that does not fit, or is gone.
    pub fn get(&self, entity: &Entity) -> Option<D> {
        Some(D::take(&self.0.get(entity)?, &mut 0))
    }
}

impl<D: QueryItem, F> Iterator for Query<D, F> {
    type Item = D;

    fn next(&mut self) -> Option<D> {
        Some(D::take(&self.0.iter()?, &mut 0))
    }
}

/// What a [`Query`] gives of each entity.
pub trait QueryItem: Sized {
    /// Adds what it needs to `items`.
    fn declare(items: &mut Vec<QueryFor>);

    /// `index` is the place of its first component among those of `result`, and is moved past its last.
    fn take(result: &QueryResult, index: &mut u8) -> Self;
}

fn next_component(result: &QueryResult, index: &mut u8) -> ecs::Component {
    let component = result.component(*index);
    *index += 1;
    component
}

fn read<C: Component + DeserializeOwned>(component: &ecs::Component) -> C {
    from_json(&format!("`{}`", C::NAME), &component.get())
}

/// A component, to read.
pub struct Ref<C>(C);

impl<C> Ref<C> {
    pub fn into_inner(self) -> C {
        self.0
    }
}

impl<C> Deref for Ref<C> {
    type Target = C;

    fn deref(&self) -> &C {
        &self.0
    }
}

impl<C: Component + DeserializeOwned> QueryItem for Ref<C> {
    fn declare(items: &mut Vec<QueryFor>) {
        items.push(QueryFor::Ref(C::NAME.to_owned()));
    }

    fn take(result: &QueryResult, index: &mut u8) -> Self {
        Self(read(&next_component(result, index)))
    }
}

/// A component, to read and change. It is written back when this goes out of scope, if it was borrowed to change it.
pub struct Mut<C: Component + Serialize> {
    value: C,
    changed: bool,
    component: ecs::Component,
}

impl<C: Component + Serialize> Deref for Mut<C> {
    type Target = C;

    fn deref(&self) -> &C {
        &self.value
    }
}

impl<C: Component + Serialize> DerefMut for Mut<C> {
    fn deref_mut(&mut self) -> &mut C {
        self.changed = true;
        &mut self.value
    }
}

impl<C: Component + Serialize> Drop for Mut<C> {
    fn drop(&mut self) {
        if self.changed {
            self.component.set(&to_json(C::NAME, &self.value));
        }
    }
}

impl<C: Component + Serialize + DeserializeOwned> QueryItem for Mut<C> {
    fn declare(items: &mut Vec<QueryFor>) {
        items.push(QueryFor::Mut(C::NAME.to_owned()));
    }

    fn take(result: &QueryResult, index: &mut u8) -> Self {
        let component = next_component(result, index);
        Self {
            value: read(&component),
            changed: false,
            component,
        }
    }
}

impl QueryItem for Entity {
    fn declare(_: &mut Vec<QueryFor>) {}

    fn take(result: &QueryResult, _: &mut u8) -> Self {
        result.entity()
    }
}

/// What has to be so of the entities of a [`Query`], besides having what it gives.
pub trait QueryFilter {
    /// Adds it to `items`.
    fn declare(items: &mut Vec<QueryFor>);
}

/// Entities that have `C`.
pub struct With<C>(PhantomData<C>);

impl<C: Component> QueryFilter for With<C> {
    fn declare(items: &mut Vec<QueryFor>) {
        items.push(QueryFor::With(C::NAME.to_owned()));
    }
}

/// Entities that do not have `C`.
pub struct Without<C>(PhantomData<C>);

impl<C: Component> QueryFilter for Without<C> {
    fn declare(items: &mut Vec<QueryFor>) {
        items.push(QueryFor::Without(C::NAME.to_owned()));
    }
}
