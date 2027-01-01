//! The time, which every runtime has.

use crate::Resource;
use serde::Deserialize;

/// How time passes in the game, in seconds. Only to read, by [`Res`](crate::Res).
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct Time {
    /// Since the frame before, or in the schedules with `Fixed` in their name, the length of a step. What moves by a
    /// speed times this is as fast at any frame rate.
    pub delta: f32,
    /// Since the start. An `f32` would get coarse after some hours.
    pub elapsed: f64,
}

impl Resource for Time {
    const NAME: &'static str = "rmod:time";
}
