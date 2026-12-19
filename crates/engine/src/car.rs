//! Car crash prototype, physics side (spec section 3.12): flat ground, one wall, one
//! pillar, gravity and one car with a box-shaped placeholder body on the wheels of
//! `vehicle`.
//!
//! Like `sim` and `physics`, this module has no window, GPU or wall-clock dependency, so
//! it runs headless. Units are metres, kilograms and seconds. As in `physics`, values
//! cross to rapier's own `glam` version as arrays.

use glam::{Quat, Vec3};
use rapier3d::prelude::{
    ColliderBuilder, IntegrationParameters, MassProperties, PhysicsWorld, RigidBodyBuilder,
    RigidBodyHandle, Rotation as RapierRotation, Vector as RapierVec3,
};

use crate::physics::integration_parameters;
use crate::sim::{DT, Fnv1a64};
use crate::vehicle::{CarInput, Vehicle, WHEEL_COUNT};

/// Gravitational acceleration, downwards, in m/s^2.
pub const GRAVITY: f32 = 9.81;
/// Car body box in its own frame: length (x, front is +x), height (y), width (z). With
/// the wheels below it the car is about 4.5 x 1.4 x 1.9 m.
pub const CAR_SIZE: Vec3 = Vec3::new(4.5, 1.05, 1.8);
pub const CAR_MASS: f32 = 1500.0;
/// Height of the body centre above flat ground when the car rests on its wheels.
pub const CAR_REST_HEIGHT: f32 = 0.875;
/// Height of the centre of mass above the ground at rest (below the body centre).
const CENTRE_OF_MASS_HEIGHT: f32 = 0.6;
/// Principal inertia about x (roll), y (yaw) and z (pitch): a solid 4.5 x 1.4 x 1.8 box.
const CAR_INERTIA: Vec3 = Vec3::new(650.0, 2936.0, 2776.0);
/// The car starts here at rest, facing -x, towards the wall.
pub const CAR_START: Vec3 = Vec3::new(50.0, CAR_REST_HEIGHT, 0.0);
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
    vehicle: Vehicle,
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
        Self::with_start_velocity(Vec3::ZERO)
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
        let centre_of_mass = RapierVec3::new(0.0, CENTRE_OF_MASS_HEIGHT - CAR_REST_HEIGHT, 0.0);
        let collider = ColliderBuilder::cuboid(half.x, half.y, half.z)
            .mass_properties(MassProperties::new(
                centre_of_mass,
                CAR_MASS,
                to_rapier(CAR_INERTIA),
            ))
            .friction(FRICTION)
            .restitution(RESTITUTION);
        let (car, _) = world.insert(body, collider);
        Self {
            world,
            car,
            vehicle: Vehicle::new(car),
            start_velocity,
            ticks: 0,
        }
    }

    /// Puts the scene back to its initial state.
    pub fn reset(&mut self) {
        *self = Self::with_start_velocity(self.start_velocity);
    }

    /// Runs one fixed step of `DT` with the driver holding `input`.
    pub fn step(&mut self, input: CarInput) {
        self.vehicle.update(input, &mut self.world);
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

    /// World poses of the four wheels (local z is the axle).
    pub fn wheel_poses(&self) -> [Pose; WHEEL_COUNT] {
        self.vehicle.wheel_poses(self.car_pose())
    }

    /// FNV-1a 64-bit hash of the car's state: the little-endian bytes of the f32 bits of
    /// position x, y, z, rotation x, y, z, w, linear and angular velocity x, y, z, then
    /// per wheel the suspension length, rolling angle and steering angle. The static boxes
    /// never change and are left out.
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
            .chain(self.vehicle.wheel_state())
        {
            hasher.write(&value.to_bits().to_le_bytes());
        }
        hasher.finish()
    }
}

/// The fixed input of `--ticks <n> --headless-hash --car`, by tick: 1 s nothing, 3 s
/// throttle, 1 s throttle and left, 1 s throttle and right, 4 s brake / reverse, 1 s
/// handbrake with throttle and left, then nothing.
pub fn scripted_input(tick: u64) -> CarInput {
    let none = CarInput::default();
    let throttle = CarInput {
        throttle: true,
        ..none
    };
    match tick {
        60..240 => throttle,
        240..300 => CarInput {
            left: true,
            ..throttle
        },
        300..360 => CarInput {
            right: true,
            ..throttle
        },
        360..600 => CarInput {
            reverse: true,
            ..none
        },
        600..660 => CarInput {
            left: true,
            handbrake: true,
            ..throttle
        },
        _ => none,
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

    const NONE: CarInput = CarInput {
        throttle: false,
        reverse: false,
        left: false,
        right: false,
        handbrake: false,
    };
    const THROTTLE: CarInput = CarInput {
        throttle: true,
        ..NONE
    };
    const REVERSE: CarInput = CarInput {
        reverse: true,
        ..NONE
    };

    fn run(sim: &mut CarSim, input: CarInput, ticks: u32) {
        for _ in 0..ticks {
            sim.step(input);
            let pose = sim.car_pose();
            assert!(pose.position.is_finite() && pose.rotation.is_finite());
            let (linear, angular) = sim.car_velocity();
            assert!(linear.is_finite() && angular.is_finite());
        }
    }

    /// Speed along the car's own front direction.
    fn forward_speed(sim: &CarSim) -> f32 {
        sim.car_velocity().0.dot(sim.car_pose().rotation * Vec3::X)
    }

    fn up(sim: &CarSim) -> Vec3 {
        sim.car_pose().rotation * Vec3::Y
    }

    /// A car that has settled on its suspension.
    fn settled() -> CarSim {
        let mut sim = CarSim::new();
        run(&mut sim, NONE, 180);
        sim
    }

    /// Checks that the car neither moves nor turns over one second. Positions are compared
    /// because the velocity read after a step is not zero for a car resting on its
    /// suspension: the wheel impulses come before the solver adds gravity.
    fn assert_still(sim: &mut CarSim) {
        let before = sim.car_pose();
        run(sim, CarInput::default(), 60);
        let after = sim.car_pose();
        let moved = after.position.distance(before.position);
        assert!(moved < 0.01, "moved {moved} m");
        assert!(after.rotation.angle_between(before.rotation) < 0.005);
    }

    /// Smallest world x among the body's eight corners.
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
    fn starts_at_rest_facing_the_wall() {
        let sim = CarSim::new();
        let pose = sim.car_pose();
        assert_eq!(pose.position, CAR_START);
        assert!((pose.rotation * Vec3::X - Vec3::NEG_X).length() < 1e-6);
        assert_eq!(sim.car_velocity(), (Vec3::ZERO, Vec3::ZERO));
    }

    #[test]
    fn settles_on_its_suspension_without_drifting() {
        let mut sim = CarSim::new();
        run(&mut sim, NONE, 900);
        assert_still(&mut sim);
        let pose = sim.car_pose();
        assert!(
            (pose.position.y - CAR_REST_HEIGHT).abs() < 0.03,
            "height {}",
            pose.position.y
        );
        let drift = (pose.position - CAR_START) * Vec3::new(1.0, 0.0, 1.0);
        assert!(drift.length() < 0.1, "drift {drift}");
        assert!(up(&sim).y > 0.9999);
        for wheel in sim.wheel_poses() {
            assert!(
                (wheel.position.y - crate::vehicle::WHEEL_RADIUS).abs() < 0.03,
                "wheel centre {}",
                wheel.position.y
            );
        }
    }

    #[test]
    fn throttle_passes_50_km_h_within_5_seconds() {
        let mut sim = settled();
        run(&mut sim, THROTTLE, 300);
        assert!(forward_speed(&sim) > 50.0 / 3.6, "{}", forward_speed(&sim));
        let pose = sim.car_pose();
        assert!(pose.position.x < CAR_START.x - 30.0, "{}", pose.position);
        assert!(pose.position.z.abs() < 0.5, "{}", pose.position);
    }

    #[test]
    fn steering_turns_the_expected_way() {
        // Facing -x, the driver's left is +z.
        for (left, sign) in [(true, 1.0), (false, -1.0)] {
            let mut sim = settled();
            run(&mut sim, THROTTLE, 90);
            let turn = CarInput {
                left,
                right: !left,
                ..THROTTLE
            };
            run(&mut sim, turn, 90);
            let pose = sim.car_pose();
            assert!(pose.position.z * sign > 0.5, "{}", pose.position);
            assert!((pose.rotation * Vec3::X).z * sign > 0.2);
            // The body leans to the outside of the turn and stays on its wheels.
            assert!(up(&sim).z * sign < -0.03, "up {}", up(&sim));
            assert!(up(&sim).y > 0.9);
        }
    }

    #[test]
    fn hard_turns_at_speed_do_not_roll_the_car_over() {
        let mut sim = settled();
        run(&mut sim, THROTTLE, 120);
        for i in 0..6 {
            let turn = CarInput {
                left: i % 2 == 0,
                right: i % 2 != 0,
                ..THROTTLE
            };
            for _ in 0..60 {
                run(&mut sim, turn, 1);
                assert!(up(&sim).y > 0.9, "up {}", up(&sim));
            }
        }
    }

    #[test]
    fn brakes_stop_the_car() {
        let mut sim = settled();
        run(&mut sim, THROTTLE, 180);
        let start = sim.car_pose().position;
        let fast = forward_speed(&sim);
        assert!(fast > 8.0, "{fast}");
        // Braking ends when the speed is low enough for reverse to take over.
        let mut ticks = 0;
        while forward_speed(&sim) > 0.5 {
            run(&mut sim, REVERSE, 1);
            ticks += 1;
            assert!(ticks < 180, "still {} m/s", forward_speed(&sim));
        }
        let distance = sim.car_pose().position.distance(start);
        assert!(distance < fast * fast / 8.0, "{distance} m from {fast} m/s");
        run(&mut sim, NONE, 300);
        assert_still(&mut sim);
    }

    #[test]
    fn handbrake_stops_the_car() {
        let mut sim = settled();
        run(&mut sim, THROTTLE, 120);
        let handbrake = CarInput {
            handbrake: true,
            ..NONE
        };
        run(&mut sim, handbrake, 300);
        assert!(forward_speed(&sim).abs() < 0.1, "{}", forward_speed(&sim));
    }

    #[test]
    fn reverse_drives_backwards_and_throttle_brakes_it() {
        let mut sim = settled();
        run(&mut sim, REVERSE, 180);
        let speed = forward_speed(&sim);
        assert!((-9.0..-3.0).contains(&speed), "{speed}");
        assert!(sim.car_pose().position.x > CAR_START.x + 4.0);
        run(&mut sim, THROTTLE, 120);
        assert!(forward_speed(&sim) > 0.0);
    }

    /// Runs `input` for 600 ticks; returns the smallest x any corner of the body reached
    /// (the wall face is at x = 0).
    fn deepest_x(sim: &mut CarSim, input: CarInput) -> f32 {
        let mut deepest = f32::MAX;
        for _ in 0..600 {
            run(sim, input, 1);
            deepest = deepest.min(min_corner_x(sim.car_pose()));
        }
        deepest
    }

    #[test]
    fn driving_into_the_wall_does_not_pass_through() {
        let mut sim = CarSim::new();
        let deepest = deepest_x(&mut sim, THROTTLE);
        assert!(deepest < 0.1, "never reached the wall: {deepest}");
        assert!(deepest > -0.25, "sank into the wall: {deepest}");
        assert!(sim.car_pose().position.x > 0.0);
    }

    #[test]
    fn fast_car_does_not_tunnel_through_the_wall() {
        for speed in [30.0, 80.0, 150.0] {
            let mut sim = CarSim::with_start_velocity(Vec3::new(-speed, 0.0, 0.0));
            // No throttle: after the bounce a driven car would circle round the wall.
            let deepest = deepest_x(&mut sim, NONE);
            assert!(deepest < 0.1, "speed {speed}: never reached the wall");
            let x = sim.car_pose().position.x;
            assert!(x > 0.0, "speed {speed}: ended at x {x}");
        }
    }

    #[test]
    fn same_hash_twice_and_after_reset() {
        let drive = |sim: &mut CarSim| {
            for tick in 0..700 {
                sim.step(scripted_input(tick));
            }
        };
        let mut a = CarSim::new();
        let mut b = CarSim::new();
        drive(&mut a);
        drive(&mut b);
        assert_eq!(a.state_hash(), b.state_hash());
        b.reset();
        assert_eq!(b.state_hash(), CarSim::new().state_hash());
        drive(&mut b);
        assert_eq!(a.state_hash(), b.state_hash());
    }
}
