//! What the engine's physics users share: poses, gravity, the integration parameters and
//! the conversions to rapier's own `glam`.
//!
//! rapier3d 0.36 uses its own `glam` (0.33, through `glamx`), which is a different crate
//! version from ours (0.34). Values cross the boundary as arrays.

use glam::{Quat, Vec3};
use rapier3d::prelude::{IntegrationParameters, Rotation as RapierRotation, Vector as RapierVec3};

use crate::time::DT;

/// Gravitational acceleration, downwards, in m/s^2.
pub const GRAVITY: f32 = 9.81;

/// Position and orientation of a body.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub position: Vec3,
    pub rotation: Quat,
}

/// Integration parameters used for every physics world, set explicitly so that a rapier
/// upgrade that changes its defaults does not silently change the simulation.
pub fn integration_parameters() -> IntegrationParameters {
    IntegrationParameters {
        dt: DT,
        num_solver_iterations: 4,
        num_internal_pgs_iterations: 1,
        num_internal_stabilization_iterations: 1,
        warmstart_coefficient: 1.0,
        length_unit: 1.0,
        normalized_allowed_linear_error: 0.005,
        normalized_max_corrective_velocity: 3.0,
        normalized_prediction_distance: 0.02,
        normalized_max_linear_velocity: 400.0,
        // CCD is not needed: the fastest initial body moves about 0.14 per step, far less
        // than the smallest radius (0.5) and the wall thickness. `0` switches all CCD off.
        max_ccd_substeps: 0,
        ..IntegrationParameters::default()
    }
}

pub(crate) fn to_rapier(v: Vec3) -> RapierVec3 {
    RapierVec3::from_array(v.to_array())
}

pub(crate) fn to_rapier_rotation(q: Quat) -> RapierRotation {
    RapierRotation::from_array(q.to_array())
}

pub(crate) fn from_rapier(v: RapierVec3) -> Vec3 {
    Vec3::from_array(v.to_array())
}
