//! What a game gives and gets about objects, as plain data.

use glam::Vec3;

use crate::base::Pose;
use crate::model_collider::ColliderKind;
use crate::world::ObjectId;

/// How a model is spawned (`Tick::spawn`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModelSpawn {
    /// Where the origin of the model is and how it is turned. It is kept within the area
    /// and on or above the ground, as `Tick::place` does.
    pub pose: Pose,
    /// Size as a factor of the file's, from 0.1 to 10, in steps of 0.01.
    pub scale: f32,
    pub collider: ColliderKind,
    /// Whether forces move it, weighed by its size; else it stands still.
    pub movable: bool,
}

impl ModelSpawn {
    /// A still model at the size of its file, with the box around it as its collider.
    pub fn at(pose: Pose) -> Self {
        Self {
            pose,
            scale: 1.0,
            collider: ColliderKind::Box,
            movable: false,
        }
    }
}

/// The velocity of an object.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Velocity {
    /// Of its centre of mass (m/s).
    pub linear: Vec3,
    /// The axis it turns about, as long as the speed of turning (rad/s).
    pub angular: Vec3,
}

/// What `Tick::ray` hits first.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RayHit {
    /// `None` for the ground and whatever else has no id.
    pub object: Option<ObjectId>,
    pub point: Vec3,
    /// Out of the surface, of length 1; against the ray where it starts inside a thing.
    pub normal: Vec3,
    /// From the start of the ray (m).
    pub distance: f32,
}
