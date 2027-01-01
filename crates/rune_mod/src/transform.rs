//! Components that every runtime has.

use crate::Component;
use serde::{Deserialize, Serialize};

/// Where an entity is, how it is turned, and how large it is.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Transform {
    /// `x` goes to the right, and `y` up.
    pub position: [f32; 3],
    /// A quaternion: `[x, y, z, w]`.
    pub rotation: [f32; 4],
    pub scale: [f32; 3],
}

impl Component for Transform {
    const NAME: &'static str = "rmod:transform";
}

impl Default for Transform {
    fn default() -> Self {
        Self {
            position: [0.0; 3],
            rotation: [0.0, 0.0, 0.0, 1.0],
            scale: [1.0; 3],
        }
    }
}

impl Transform {
    pub fn from_position(position: [f32; 3]) -> Self {
        Self {
            position,
            ..Self::default()
        }
    }

    /// Turns it by `angle`, in radians, as a picture is turned on a table: counterclockwise.
    pub fn rotate_z(&mut self, angle: f32) {
        let (sin, cos) = (angle / 2.0).sin_cos();
        let [x, y, z, w] = self.rotation;
        self.rotation = [
            cos * x - sin * y,
            cos * y + sin * x,
            cos * z + sin * w,
            cos * w - sin * z,
        ];
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::{FRAC_1_SQRT_2, FRAC_PI_4};

    #[test]
    fn turning_twice_adds_up() {
        let mut transform = Transform::from_position([1.0, 2.0, 3.0]);
        transform.rotate_z(FRAC_PI_4);
        transform.rotate_z(FRAC_PI_4);
        let expected = [0.0, 0.0, FRAC_1_SQRT_2, FRAC_1_SQRT_2];
        for (is, should) in transform.rotation.iter().zip(expected) {
            assert!((is - should).abs() < 1e-6, "{:?}", transform.rotation);
        }
        assert_eq!(transform.position, [1.0, 2.0, 3.0]);

        // It goes before what was there: half a turn about x, then about z, is one about y.
        transform.rotation = [1.0, 0.0, 0.0, 0.0];
        transform.rotate_z(std::f32::consts::PI);
        assert!((transform.rotation[1] - 1.0).abs() < 1e-6);
    }
}
