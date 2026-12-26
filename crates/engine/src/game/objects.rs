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

/// How a character is spawned (`Tick::spawn_character`): its place, its size and what it can
/// do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CharacterSpawn {
    /// Where its feet are.
    pub position: Vec3,
    /// How it is turned, in degrees, as `Tick::direction` counts them.
    pub yaw: f32,
    /// From the feet to the top of the head, from 0.5 to 3 m.
    pub height: f32,
    /// Half of its width, from 0.1 to 1 m, at most half of the height.
    pub radius: f32,
    /// The highest step that it walks up without a jump, from 0 to 1 m, at most half of the
    /// height.
    pub step: f32,
    /// The steepest slope that it stands on and walks up, from 0 to 80 degrees.
    pub slope: f32,
    /// The force with which it pushes movable models out of its way, from 0 to 10,000 N. With
    /// 1,000 a crate of 1 m goes along, one of 2 m stays.
    pub push: f32,
}

impl CharacterSpawn {
    /// A grown-up of 1.8 m who goes up steps of 35 cm and slopes of 45 degrees.
    pub fn at(position: Vec3) -> Self {
        Self {
            position,
            yaw: 0.0,
            height: 1.8,
            radius: 0.3,
            step: 0.35,
            slope: 45.0,
            push: 1000.0,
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
