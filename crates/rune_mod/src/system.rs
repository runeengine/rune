//! Makes systems of functions, and finds them again when they are to run.

use crate::api::rmod::api::app::{self, Param};
use crate::api::rmod::api::ecs::{QueryFor, QueryResult};
use crate::{Bundle, Params, QueryFilter, QueryItem, Schedule, SystemParam};
use std::ptr::NonNull;

/// Takes the systems of the mod, in `setup`.
pub struct App(app::App);

impl App {
    #[doc(hidden)]
    pub fn new(app: app::App) -> Self {
        Self(app)
    }

    /// Runs `systems` in `schedule`: one, or several as a tuple, which run in any order unless they are
    /// [chained](IntoSystems::chain).
    pub fn add_systems<M>(
        &mut self,
        schedule: Schedule,
        systems: impl IntoSystems<M>,
    ) -> &mut Self {
        let systems = systems.into_systems();
        self.0
            .add_systems(schedule, &systems.iter().collect::<Vec<_>>());
        self
    }
}

/// A function that can be a system: all it takes is a [`SystemParam`], and it is no closure that captures something.
pub trait IntoSystem<Marker>: Copy + 'static {
    /// Asks for what it takes.
    fn declare(system: &app::System);

    /// Does nothing if something that it needs is not there.
    fn call(self, params: Params);

    fn into_system(self) -> app::System {
        const {
            assert!(
                size_of::<Self>() == 0,
                "a system cannot capture anything, nor be a function pointer"
            )
        };
        // Each run has a new instance of the mod, which knows nothing of this one. But a function has the same address
        // in all of them: its place in a table that is part of the file.
        let id = enter::<Self, Marker> as fn(Params) as usize as u32;
        let system = app::System::new(id, std::any::type_name::<Self>());
        Self::declare(&system);
        system
    }
}

/// Runs the system `S`. That it is known by the type alone is why it cannot capture anything.
fn enter<S: IntoSystem<Marker>, Marker>(params: Params) {
    // SAFETY: it has no size, so nothing is read, and there was one: `into_system` had it, and only that makes an
    // address of this function.
    let system = unsafe { NonNull::<S>::dangling().read() };
    system.call(params);
}

/// Runs the system that `into_system` gave this `id`.
#[doc(hidden)]
pub fn run(id: u32, params: Vec<Param>) {
    // SAFETY: the runtime only gives what `into_system` gave it, in another instance of the same mod. WebAssembly traps
    // if there is no function with this signature at the address.
    let enter = unsafe { std::mem::transmute::<usize, fn(Params)>(id as usize) };
    enter(params.into_iter());
}

/// One system, or several as a tuple.
pub trait IntoSystems<Marker>: Sized {
    fn into_systems(self) -> Vec<app::System>;

    /// Runs each after the one before it.
    fn chain(self) -> Chain<Self> {
        Chain(self)
    }
}

/// Made by [`IntoSystems::chain`].
pub struct Chain<S>(S);

#[doc(hidden)]
pub struct One;
#[doc(hidden)]
pub struct Several;
#[doc(hidden)]
pub struct Chained;

impl<Marker, S: IntoSystem<Marker>> IntoSystems<(One, Marker)> for S {
    fn into_systems(self) -> Vec<app::System> {
        vec![self.into_system()]
    }
}

impl<Marker, S: IntoSystems<Marker>> IntoSystems<(Chained, Marker)> for Chain<S> {
    fn into_systems(self) -> Vec<app::System> {
        let systems = self.0.into_systems();
        for pair in systems.windows(2) {
            pair[1].after(&pair[0]);
        }
        systems
    }
}

/// What a function can take, and what can be in a tuple.
macro_rules! tuples {
    ($($T:ident $M:ident),*) => {
        impl<Func, $($T),*> IntoSystem<fn($($T),*)> for Func
        where
            Func: Fn($($T),*) + Copy + 'static,
            $($T: SystemParam,)*
        {
            #[allow(unused_variables)]
            fn declare(system: &app::System) {
                $($T::declare(system);)*
            }

            #[allow(non_snake_case, unused_mut, unused_variables)]
            fn call(self, mut params: Params) {
                $(let Some($T) = $T::take(&mut params) else { return };)*
                self($($T),*);
            }
        }

        impl<$($T: QueryItem),*> QueryItem for ($($T,)*) {
            #[allow(unused_variables)]
            fn declare(items: &mut Vec<QueryFor>) {
                $($T::declare(items);)*
            }

            #[allow(unused_variables, clippy::unused_unit)]
            fn take(result: &QueryResult, index: &mut u8) -> Self {
                ($($T::take(result, index),)*)
            }
        }

        impl<$($T: QueryFilter),*> QueryFilter for ($($T,)*) {
            #[allow(unused_variables)]
            fn declare(items: &mut Vec<QueryFor>) {
                $($T::declare(items);)*
            }
        }

        impl<$($T: Bundle),*> Bundle for ($($T,)*) {
            #[allow(non_snake_case, unused_variables)]
            fn add(self, components: &mut Vec<(String, Vec<u8>)>) {
                let ($($T,)*) = self;
                $($T.add(components);)*
            }
        }

        impl<$($T: IntoSystems<$M>, $M),*> IntoSystems<(Several, $($M),*)> for ($($T,)*) {
            #[allow(non_snake_case)]
            fn into_systems(self) -> Vec<app::System> {
                let ($($T,)*) = self;
                let systems: Vec<Vec<app::System>> = vec![$($T.into_systems()),*];
                systems.into_iter().flatten().collect()
            }
        }
    };
}

tuples!();
tuples!(A MA);
tuples!(A MA, B MB);
tuples!(A MA, B MB, C MC);
tuples!(A MA, B MB, C MC, D MD);
tuples!(A MA, B MB, C MC, D MD, E ME);
tuples!(A MA, B MB, C MC, D MD, E ME, G MG);
tuples!(A MA, B MB, C MC, D MD, E ME, G MG, H MH);
tuples!(A MA, B MB, C MC, D MD, E ME, G MG, H MH, I MI);
