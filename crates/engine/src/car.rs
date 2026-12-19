//! Car crash prototype, physics side (spec section 3.12, step 1): flat ground, one wall,
//! one pillar, gravity and one box-shaped placeholder car.
//!
//! Like `sim` and `physics`, this module has no window, GPU or wall-clock dependency, so
//! it runs headless. Units are metres, kilograms and seconds. As in `physics`, values
//! cross to rapier's own `glam` version as arrays.

use glam::{Quat, Vec3};
use rapier3d::prelude::{
    ColliderBuilder, IntegrationParameters, PhysicsWorld, RigidBodyBuilder, RigidBodyHandle,
    Rotation as RapierRotation, Vector as RapierVec3,
};

use crate::physics::integration_parameters;
use crate::sim::{DT, Fnv1a64};

/// Gravitational acceleration, downwards, in m/s^2.
pub const GRAVITY: f32 = 9.81;
/// Car box in its own frame: length (x, front is +x), height (y), width (z).
pub const CAR_SIZE: Vec3 = Vec3::new(4.5, 1.4, 1.8);
pub const CAR_MASS: f32 = 1500.0;
/// Height of the gap between the ground and the car at the start.
pub const CAR_DROP_HEIGHT: f32 = 0.5;
/// The car starts here, facing -x, towards the wall.
pub const CAR_START: Vec3 = Vec3::new(10.0, CAR_SIZE.y * 0.5 + CAR_DROP_HEIGHT, 0.0);
pub const CAR_START_VELOCITY: Vec3 = Vec3::new(-10.0, 0.0, 0.0);
/// Half a turn about +y, so the car's front (+x) points along world -x.
const CAR_START_ROTATION: Quat = Quat::from_xyzw(0.0, 1.0, 0.0, 0.0);

const FRICTION: f32 = 0.6;
const RESTITUTION: f32 = 0.1;

/// An immovable, axis-aligned box of the scene.
#[derive(Clone, Copy, Debug)]
pub struct StaticBox {
    pub centre: Vec3,
    pub half_extents: Vec3,
}

/// Ground slab; its top face is the plane y = 0.
pub const GROUND: StaticBox = StaticBox {
    centre: Vec3::new(0.0, -0.5, 0.0),
    half_extents: Vec3::new(100.0, 0.5, 100.0),
};
/// Wall across the car's path; the face towards the car is the plane x = 0.
pub const WALL: StaticBox = StaticBox {
    centre: Vec3::new(-0.5, 1.5, 0.0),
    half_extents: Vec3::new(0.5, 1.5, 8.0),
};
/// Square pillar beside the car's path.
pub const PILLAR: StaticBox = StaticBox {
    centre: Vec3::new(3.0, 2.0, -4.5),
    half_extents: Vec3::new(0.4, 2.0, 0.4),
};

/// Position and orientation of a body.
#[derive(Clone, Copy, Debug)]
pub struct Pose {
    pub position: Vec3,
    pub rotation: Quat,
}

/// The car scene's simulation state.
pub struct CarSim {
    world: PhysicsWorld,
    car: RigidBodyHandle,
    start_velocity: Vec3,
    ticks: u64,
}

impl Default for CarSim {
    fn default() -> Self {
        Self::new()
    }
}

impl CarSim {
    pub fn new() -> Self {
        Self::with_start_velocity(CAR_START_VELOCITY)
    }

    /// Same scene with a different initial car velocity (used to test fast impacts).
    pub fn with_start_velocity(start_velocity: Vec3) -> Self {
        let mut world = PhysicsWorld {
            gravity: RapierVec3::new(0.0, -GRAVITY, 0.0),
            // The sphere scene's settings, plus continuous collision detection.
            integration_parameters: IntegrationParameters {
                max_ccd_substeps: 1,
                ..integration_parameters()
            },
            ..PhysicsWorld::default()
        };
        for shape in [GROUND, WALL, PILLAR] {
            let body = RigidBodyBuilder::fixed().translation(to_rapier(shape.centre));
            let half = shape.half_extents;
            let collider = ColliderBuilder::cuboid(half.x, half.y, half.z)
                .friction(FRICTION)
                .restitution(RESTITUTION);
            world.insert(body, collider);
        }
        let mut body = RigidBodyBuilder::dynamic()
            .translation(to_rapier(CAR_START))
            .linvel(to_rapier(start_velocity))
            .ccd_enabled(true)
            .can_sleep(false)
            .build();
        body.set_rotation(
            RapierRotation::from_array(CAR_START_ROTATION.to_array()),
            false,
        );
        let half = CAR_SIZE * 0.5;
        let collider = ColliderBuilder::cuboid(half.x, half.y, half.z)
            .mass(CAR_MASS)
            .friction(FRICTION)
            .restitution(RESTITUTION);
        let (car, _) = world.insert(body, collider);
        Self {
            world,
            car,
            start_velocity,
            ticks: 0,
        }
    }

    /// Puts the scene back to its initial state.
    pub fn reset(&mut self) {
        *self = Self::with_start_velocity(self.start_velocity);
    }

    /// Runs one fixed step of `DT`.
    pub fn step(&mut self) {
        self.world.step();
        self.ticks += 1;
    }

    /// Simulation time in seconds since the start or the last reset.
    pub fn time(&self) -> f32 {
        self.ticks as f32 * DT
    }

    pub fn car_pose(&self) -> Pose {
        let body = &self.world.bodies[self.car];
        Pose {
            position: from_rapier(body.translation()),
            rotation: Quat::from_array(body.rotation().to_array()),
        }
    }

    /// Linear and angular velocity of the car.
    pub fn car_velocity(&self) -> (Vec3, Vec3) {
        let body = &self.world.bodies[self.car];
        (from_rapier(body.linvel()), from_rapier(body.angvel()))
    }

    /// FNV-1a 64-bit hash of the car's state: the little-endian bytes of the f32 bits of
    /// position x, y, z, rotation x, y, z, w, linear and angular velocity x, y, z. The
    /// static boxes never change and are left out.
    pub fn state_hash(&self) -> u64 {
        let pose = self.car_pose();
        let (linear, angular) = self.car_velocity();
        let mut hasher = Fnv1a64::new();
        for value in pose
            .position
            .to_array()
            .into_iter()
            .chain(pose.rotation.to_array())
            .chain(linear.to_array())
            .chain(angular.to_array())
        {
            hasher.write(&value.to_bits().to_le_bytes());
        }
        hasher.finish()
    }
}

fn to_rapier(v: Vec3) -> RapierVec3 {
    RapierVec3::from_array(v.to_array())
}

fn from_rapier(v: RapierVec3) -> Vec3 {
    Vec3::from_array(v.to_array())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(sim: &mut CarSim, ticks: u32) {
        for _ in 0..ticks {
            sim.step();
        }
    }

    /// Smallest world x among the car's eight corners.
    fn min_corner_x(pose: Pose) -> f32 {
        let half = CAR_SIZE * 0.5;
        (0..8)
            .map(|i| {
                let sign = |bit: u32| if i & bit == 0 { -1.0 } else { 1.0 };
                let corner = half * Vec3::new(sign(1), sign(2), sign(4));
                (pose.position + pose.rotation * corner).x
            })
            .fold(f32::MAX, f32::min)
    }

    #[test]
    fn starts_above_the_ground_facing_the_wall() {
        let pose = CarSim::new().car_pose();
        assert_eq!(pose.position, CAR_START);
        assert!((pose.rotation * Vec3::X - Vec3::NEG_X).length() < 1e-6);
    }

    #[test]
    fn car_comes_to_rest_on_the_ground() {
        let mut sim = CarSim::new();
        run(&mut sim, 900);
        let pose = sim.car_pose();
        let (linear, angular) = sim.car_velocity();
        assert!(linear.length() < 0.05, "linear {linear}");
        assert!(angular.length() < 0.05, "angular {angular}");
        assert!(
            (pose.position.y - CAR_SIZE.y * 0.5).abs() < 0.05,
            "height {}",
            pose.position.y
        );
    }

    /// Runs the crash; returns the smallest x any corner of the car reached (the wall
    /// face is at x = 0) and the final state.
    fn crash(speed: f32) -> (f32, CarSim) {
        let mut sim = CarSim::with_start_velocity(Vec3::new(-speed, 0.0, 0.0));
        let mut deepest = f32::MAX;
        for _ in 0..600 {
            sim.step();
            let pose = sim.car_pose();
            assert!(pose.position.is_finite() && pose.rotation.is_finite());
            let (linear, angular) = sim.car_velocity();
            assert!(linear.is_finite() && angular.is_finite());
            deepest = deepest.min(min_corner_x(pose));
        }
        (deepest, sim)
    }

    #[test]
    fn car_hits_the_wall_and_does_not_pass_through() {
        let (deepest, sim) = crash(-CAR_START_VELOCITY.x);
        assert!(deepest < 0.1, "never reached the wall: {deepest}");
        assert!(deepest > -0.25, "sank into the wall: {deepest}");
        assert!(sim.car_pose().position.x > 0.0);
    }

    #[test]
    fn fast_car_does_not_tunnel_through_the_wall() {
        for speed in [30.0, 80.0, 150.0] {
            let (_, sim) = crash(speed);
            let x = sim.car_pose().position.x;
            assert!(x > 0.0, "speed {speed}: ended at x {x}");
        }
    }

    #[test]
    fn same_hash_twice_and_after_reset() {
        let mut a = CarSim::new();
        let mut b = CarSim::new();
        run(&mut a, 300);
        run(&mut b, 300);
        assert_eq!(a.state_hash(), b.state_hash());
        b.reset();
        assert_eq!(b.state_hash(), CarSim::new().state_hash());
        run(&mut b, 300);
        assert_eq!(a.state_hash(), b.state_hash());
    }
}
