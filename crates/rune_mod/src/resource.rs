//! Resources: values of which the world has one each.

use crate::api::rmod::api::app::{self, Param};
use crate::api::rmod::api::ecs::{self, ResourceFor};
use crate::{Params, SystemParam, from_json, to_json};
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::ops::{Deref, DerefMut};

/// A type of which the world has one value, or none. This is where a mod keeps what it has to remember.
///
/// To read it, it has to be `Deserialize`, and to insert or change it, `Serialize`. It stays when the mod is unloaded.
pub trait Resource: 'static {
    /// What all mods and the runtime call it:
    ///
    /// - `rmod:resource/<mod>/<name>` is a resource of a mod.
    /// - `rune:bevy/<type path>` is one of Bevy, which mods can change but not insert or remove. Mods with one only run
    ///   with Rune.
    /// - Any other, without `rmod:` or `rune:` before it, is one that mods have among themselves.
    const NAME: &'static str;
}

fn take_next(params: &mut Params) -> ecs::Res {
    match params.next() {
        Some(Param::Resource(resource)) => resource,
        _ => unreachable!("the runtime gives what was asked for"),
    }
}

fn read<R: Resource + DeserializeOwned>(resource: &ecs::Res) -> Option<R> {
    Some(from_json(&format!("`{}`", R::NAME), &resource.get()?))
}

/// A resource, to read.
///
/// The system is not run while there is none. It is if it takes an `Option<Res<R>>`.
pub struct Res<R>(R);

impl<R> Res<R> {
    pub fn into_inner(self) -> R {
        self.0
    }
}

impl<R> Deref for Res<R> {
    type Target = R;

    fn deref(&self) -> &R {
        &self.0
    }
}

/// A resource, to read and change. It is written back when this goes out of scope, if it was borrowed to change it.
///
/// The system is not run while there is none. It is if it takes an `Option<ResMut<R>>`.
pub struct ResMut<R: Resource + Serialize> {
    value: R,
    changed: bool,
    resource: ecs::Res,
}

impl<R: Resource + Serialize> Deref for ResMut<R> {
    type Target = R;

    fn deref(&self) -> &R {
        &self.value
    }
}

impl<R: Resource + Serialize> DerefMut for ResMut<R> {
    fn deref_mut(&mut self) -> &mut R {
        self.changed = true;
        &mut self.value
    }
}

impl<R: Resource + Serialize> Drop for ResMut<R> {
    fn drop(&mut self) {
        if self.changed {
            self.resource.set(&to_json(R::NAME, &self.value));
        }
    }
}

impl<R: Resource + DeserializeOwned> SystemParam for Option<Res<R>> {
    fn declare(system: &app::System) {
        system.add_resource(&ResourceFor::Ref(R::NAME.to_owned()));
    }

    fn take(params: &mut Params) -> Option<Self> {
        Some(read(&take_next(params)).map(Res))
    }
}

impl<R: Resource + Serialize + DeserializeOwned> SystemParam for Option<ResMut<R>> {
    fn declare(system: &app::System) {
        system.add_resource(&ResourceFor::Mut(R::NAME.to_owned()));
    }

    fn take(params: &mut Params) -> Option<Self> {
        let resource = take_next(params);
        Some(read(&resource).map(|value| ResMut {
            value,
            changed: false,
            resource,
        }))
    }
}

/// As with `Option` around it, but without the resource there is nothing to run the system with.
macro_rules! required {
    ($param:ident, $($bound:ident)+) => {
        impl<R: $($bound +)+> SystemParam for $param<R> {
            fn declare(system: &app::System) {
                Option::<Self>::declare(system);
            }

            fn take(params: &mut Params) -> Option<Self> {
                // Not the `take` that every `Option` has.
                <Option<Self> as SystemParam>::take(params)?
            }
        }
    };
}

required!(Res, Resource DeserializeOwned);
required!(ResMut, Resource Serialize DeserializeOwned);
