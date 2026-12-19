//! The drivable car's wheels (spec section 3.12, step 2): four ray-cast wheels with
//! suspension on rapier's vehicle controller, rear-wheel drive, front-wheel steering,
//! brakes, reverse and handbrake. All tunable driving values are the constants below.
//!
//! The car body (rigid body and collider) belongs to `car`; this module only pushes on it.
//! No window, GPU or wall-clock dependency. Car frame: +x forward, +y up, +z right.

use glam::{Quat, Vec3};
use rapier3d::control::{DynamicRayCastVehicleController, WheelTuning};
use rapier3d::prelude::{PhysicsWorld, QueryFilter, RigidBodyHandle, Vector as RapierVec3};

use crate::car::{CAR_REST_HEIGHT, GRAVITY, Pose};
use crate::sim::DT;

/// What the driver holds during one fixed step.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CarInput {
    /// Forwards; brakes while the car is rolling backwards.
    pub throttle: bool,
    /// Brakes while the car is rolling forwards, then reverses.
    pub reverse: bool,
    pub left: bool,
    pub right: bool,
    pub handbrake: bool,
}

/// Front left, front right, rear left, rear right.
pub const WHEEL_COUNT: usize = 4;
pub const WHEEL_RADIUS: f32 = 0.35;
pub const WHEEL_WIDTH: f32 = 0.26;
/// Distance of each axle from the car centre, and of each wheel from the centre line.
const AXLE_X: f32 = 1.4;
const WHEEL_Z: f32 = 0.8;

const SUSPENSION_REST_LENGTH: f32 = 0.55;
/// How far the suspension may move from the rest length.
const SUSPENSION_TRAVEL: f32 = 0.35;
/// Spring force per wheel = stiffness * compression * car mass. 12 gives about 1.1 Hz
/// and 0.2 m of sag at rest.
const SUSPENSION_STIFFNESS: f32 = 12.0;
const DAMPING_COMPRESSION: f32 = 1.4;
const DAMPING_RELAXATION: f32 = 2.0;
const MAX_SUSPENSION_FORCE: f32 = 25_000.0;
/// Height of the suspension's upper end in the car frame, chosen so that the car rests
/// with its centre at `CAR_REST_HEIGHT`.
const CONNECTION_Y: f32 = WHEEL_RADIUS + SUSPENSION_REST_LENGTH
    - GRAVITY / (WHEEL_COUNT as f32 * SUSPENSION_STIFFNESS)
    - CAR_REST_HEIGHT;

/// Tyre friction relative to the load on the wheel.
const FRONT_GRIP: f32 = 1.0;
const REAR_GRIP: f32 = 1.1;
const HANDBRAKE_REAR_GRIP: f32 = 0.7;
/// How much of the real lever arm a tyre's side force has for rolling the body (1 =
/// physical, which lets quick left-right steering lift two wheels far off the ground).
/// The library hard-codes `LIBRARY_ROLL_INFLUENCE`, which hides the roll.
const ROLL_INFLUENCE: f32 = 0.65;
const LIBRARY_ROLL_INFLUENCE: f32 = 0.1;

/// Total drive force on the rear wheels in N, fading out towards the top speed.
const ENGINE_FORCE: f32 = 6000.0;
const TOP_SPEED: f32 = 45.0;
const REVERSE_FORCE: f32 = 4000.0;
const TOP_REVERSE_SPEED: f32 = 8.0;
/// Below this forward speed (m/s) the pedal for the other direction drives instead of
/// braking.
const DIRECTION_CHANGE_SPEED: f32 = 0.5;

/// Brake limits per wheel, as impulse per step (N s).
const FRONT_BRAKE: f32 = 60.0;
const REAR_BRAKE: f32 = 40.0;
const HANDBRAKE: f32 = 80.0;
/// Engine braking and rolling resistance when no pedal is pressed.
const COAST_BRAKE: f32 = 4.0;

/// Largest front wheel angle in radians, at a standstill.
const MAX_STEERING: f32 = 0.6;
/// At this speed (m/s) the largest angle has halved.
const STEERING_HALVING_SPEED: f32 = 6.5;
/// Steering wheel speed towards a larger angle and back towards straight, in rad/s.
const STEERING_RATE: f32 = 1.2;
const STEERING_RETURN_RATE: f32 = 2.5;

fn is_front(wheel: usize) -> bool {
    wheel < 2
}

/// Upper end of a wheel's suspension in the car frame.
fn connection(wheel: usize) -> Vec3 {
    let x = if is_front(wheel) { AXLE_X } else { -AXLE_X };
    let z = if wheel.is_multiple_of(2) {
        -WHEEL_Z
    } else {
        WHEEL_Z
    };
    Vec3::new(x, CONNECTION_Y, z)
}

pub struct Vehicle {
    controller: DynamicRayCastVehicleController,
    /// Current front wheel angle; positive is to the left.
    steering: f32,
    /// Crash damage: share of the engine force left, and each wheel's bent toe (added to
    /// its steering angle) and camber (visible only). Undamaged: 1, 0 and 0.
    power: f32,
    toe: [f32; WHEEL_COUNT],
    camber: [f32; WHEEL_COUNT],
}

impl Vehicle {
    pub fn new(chassis: RigidBodyHandle) -> Self {
        let tuning = WheelTuning {
            suspension_stiffness: SUSPENSION_STIFFNESS,
            suspension_compression: DAMPING_COMPRESSION,
            suspension_damping: DAMPING_RELAXATION,
            max_suspension_travel: SUSPENSION_TRAVEL,
            max_suspension_force: MAX_SUSPENSION_FORCE,
            ..WheelTuning::default()
        };
        let mut controller = DynamicRayCastVehicleController::new(chassis);
        for wheel in 0..WHEEL_COUNT {
            controller.add_wheel(
                RapierVec3::from_array(connection(wheel).to_array()),
                -RapierVec3::Y,
                RapierVec3::Z,
                SUSPENSION_REST_LENGTH,
                WHEEL_RADIUS,
                &tuning,
            );
        }
        Self {
            controller,
            steering: 0.0,
            power: 1.0,
            toe: [0.0; WHEEL_COUNT],
            camber: [0.0; WHEEL_COUNT],
        }
    }

    /// Sets the crash damage that affects driving.
    pub fn set_damage(&mut self, power: f32, toe: [f32; WHEEL_COUNT], camber: [f32; WHEEL_COUNT]) {
        self.power = power;
        self.toe = toe;
        self.camber = camber;
    }

    /// Applies the driver's input and the wheel forces for one step. Call it right before
    /// stepping `world`.
    pub fn update(&mut self, input: CarInput, world: &mut PhysicsWorld) {
        let chassis = self.controller.chassis;
        let body = &world.bodies[chassis];
        let speed = body.linvel().dot(*body.rotation() * RapierVec3::X);
        self.update_steering(input, speed);
        self.apply_pedals(input, speed);

        let queries = world.broad_phase.as_query_pipeline_mut(
            world.narrow_phase.query_dispatcher(),
            &mut world.bodies,
            &mut world.colliders,
            // The wheels stand on the scene only: not on the car or on fallen parts.
            QueryFilter::only_fixed(),
        );
        self.controller.update_vehicle(DT, queries);
        self.apply_body_roll(world);
    }

    fn update_steering(&mut self, input: CarInput, speed: f32) {
        let ratio = speed / STEERING_HALVING_SPEED;
        let limit = MAX_STEERING / (1.0 + ratio * ratio);
        let direction = f32::from(i8::from(input.left) - i8::from(input.right));
        let target = direction * limit;
        let away = target.abs() > self.steering.abs() && target * self.steering >= 0.0;
        let rate = if away {
            STEERING_RATE
        } else {
            STEERING_RETURN_RATE
        };
        let change = (target - self.steering).clamp(-rate * DT, rate * DT);
        self.steering = (self.steering + change).clamp(-limit, limit);
    }

    /// Turns the pedals into engine force and brake of each wheel.
    fn apply_pedals(&mut self, input: CarInput, speed: f32) {
        let fade = |top: f32| (1.0 - (speed / top) * (speed / top)).max(0.0);
        let (mut drive, mut braking) = (0.0, false);
        match (input.throttle, input.reverse) {
            (true, true) => braking = true,
            (true, false) if speed < -DIRECTION_CHANGE_SPEED => braking = true,
            (true, false) => drive = ENGINE_FORCE * fade(TOP_SPEED),
            (false, true) if speed > DIRECTION_CHANGE_SPEED => braking = true,
            (false, true) => drive = -REVERSE_FORCE * fade(TOP_REVERSE_SPEED),
            (false, false) => {}
        }
        for (index, wheel) in self.controller.wheels_mut().iter_mut().enumerate() {
            let front = is_front(index);
            let handbrake = input.handbrake && !front;
            wheel.steering = if front { self.steering } else { 0.0 };
            // Added only when bent, so an undamaged car keeps the sign of a zero.
            if self.toe[index] != 0.0 {
                wheel.steering += self.toe[index];
            }
            // The library ignores the brake of a wheel with a non-zero engine force.
            wheel.engine_force = if front || handbrake {
                0.0
            } else {
                drive * 0.5 * self.power
            };
            wheel.brake = if handbrake {
                HANDBRAKE
            } else if braking {
                if front { FRONT_BRAKE } else { REAR_BRAKE }
            } else {
                COAST_BRAKE
            };
            wheel.friction_slip = match (front, handbrake) {
                (true, _) => FRONT_GRIP,
                (false, false) => REAR_GRIP,
                (false, true) => HANDBRAKE_REAR_GRIP,
            };
        }
    }

    /// Adds the part of the tyres' rolling moment that the library leaves out.
    fn apply_body_roll(&self, world: &mut PhysicsWorld) {
        let body = &mut world.bodies[self.controller.chassis];
        let up = *body.rotation() * RapierVec3::Y;
        let centre = body.center_of_mass();
        let mut torque = RapierVec3::ZERO;
        for wheel in self.controller.wheels() {
            if wheel.side_impulse == 0.0 {
                continue;
            }
            let contact = wheel.raycast_info();
            let normal = contact.contact_normal_ws;
            let side = (wheel.axle() - normal * wheel.axle().dot(normal)).normalize_or_zero();
            let lever = up * up.dot(contact.contact_point_ws - centre);
            torque += (lever * (ROLL_INFLUENCE - LIBRARY_ROLL_INFLUENCE))
                .cross(side * wheel.side_impulse);
        }
        body.apply_torque_impulse(torque, false);
    }

    /// World poses of the wheels on a car body at `car`. A wheel's local z is its axle;
    /// it includes steering and rolling.
    pub fn wheel_poses(&self, car: Pose) -> [Pose; WHEEL_COUNT] {
        let wheels = self.controller.wheels();
        std::array::from_fn(|i| {
            let wheel = &wheels[i];
            // Before the first step (an edited or reset scene) the wheels hang as at rest.
            let length = match wheel.raycast_info().suspension_length {
                length if length > 0.0 => length,
                _ => CONNECTION_Y + CAR_REST_HEIGHT - WHEEL_RADIUS,
            };
            let local = connection(i) - Vec3::Y * length;
            Pose {
                position: car.position + car.rotation * local,
                rotation: car.rotation
                    * Quat::from_rotation_y(wheel.steering)
                    * Quat::from_rotation_x(self.camber[i])
                    * Quat::from_rotation_z(-wheel.rotation),
            }
        })
    }

    /// Suspension length, rolling angle and steering angle of each wheel, for the hash.
    pub fn wheel_state(&self) -> impl Iterator<Item = f32> + '_ {
        self.controller.wheels().iter().flat_map(|wheel| {
            [
                wheel.raycast_info().suspension_length,
                wheel.rotation,
                wheel.steering,
            ]
        })
    }
}
