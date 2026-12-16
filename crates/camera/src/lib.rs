//! Game-independent camera. Right-handed, Y up, local -Z forward, seconds and radians.
//! Backends convert to their game's basis and supply normalized orientations.
pub use glam::{Mat3, Quat, UVec2, Vec2, Vec3};
use serde::{Deserialize, Serialize};

mod backend;
mod controller;
mod curve;
mod input;
mod overlay;
mod path;
mod share;
mod tool;
pub use backend::*;
pub use controller::*;
pub use curve::*;
pub use input::*;
pub use overlay::*;
pub use path::*;
pub use share::*;
pub use tool::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Transform {
    pub position: Vec3,
    pub orientation: Quat,
}

impl Transform {
    pub fn apply(self, pose: Pose) -> Pose {
        Pose {
            position: self.position + self.orientation * pose.position,
            orientation: (self.orientation * pose.orientation).normalize(),
            ..pose
        }
    }

    pub fn relative(self, pose: Pose) -> Pose {
        let inverse = self.orientation.conjugate();
        Pose {
            position: inverse * (pose.position - self.position),
            orientation: (inverse * pose.orientation).normalize(),
            ..pose
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pose {
    pub position: Vec3,
    pub orientation: Quat,
    /// Vertical field of view, in radians.
    pub fov: f32,
}

impl Default for Pose {
    fn default() -> Self {
        Self {
            position: Vec3::ZERO,
            orientation: Quat::IDENTITY,
            fov: std::f32::consts::FRAC_PI_3,
        }
    }
}

#[cfg(test)]
mod tests;
