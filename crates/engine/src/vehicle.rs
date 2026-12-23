//! The drivable car's wheels (spec section 3.12, step 2): four ray-cast wheels with
//! suspension on rapier's vehicle controller, rear-wheel drive, front-wheel steering,
//! brakes, reverse and handbrake. The tunable driving values are data (`car_params`).
//!
//! The car body (rigid body and collider) belongs to `car`; this module only pushes on it.
//! No window, GPU or wall-clock dependency. Car frame: +x forward, +y up, +z right.

use glam::{Quat, Vec3};
use rapier3d::control::{DynamicRayCastVehicleController, WheelTuning};
use rapier3d::prelude::{PhysicsWorld, QueryFilter, Ray, RigidBodyHandle, Vector as RapierVec3};

use crate::car::{CAR_REST_HEIGHT, GRAVITY, Pose};
use crate::car_params::{CarParams, SuspensionParams};
use crate::sim::DT;

mod bump_stop;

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

/// See `Vehicle::tyre_slide`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TyreSlide {
    pub on_ground: u8,
    /// In m/s.
    pub speed: f32,
    /// In the world, where the fastest-sliding tyre touches the ground.
    pub position: Vec3,
}

// The wheels of the sedan model; a test of `car_model` keeps them equal.
pub const WHEEL_RADIUS: f32 = 0.32;
pub const WHEEL_WIDTH: f32 = 0.22;
/// Where the axles are along the car, and how far each wheel is from the centre line.
pub const FRONT_AXLE_X: f32 = 1.397;
pub const REAR_AXLE_X: f32 = -1.308;
pub const WHEEL_Z: f32 = 0.775;

/// The library hard-codes this share of the rolling moment of the side forces, which hides
/// the roll; `apply_body_roll` adds the rest up to `tyres.roll_influence`.
const LIBRARY_ROLL_INFLUENCE: f32 = 0.1;

fn is_front(wheel: usize) -> bool {
    wheel < 2
}

/// Height of the suspension's upper end in the car frame, chosen so that the car rests
/// with its centre at `CAR_REST_HEIGHT`.
fn connection_height(suspension: &SuspensionParams) -> f32 {
    WHEEL_RADIUS + suspension.rest_length_m
        - GRAVITY / (WHEEL_COUNT as f32 * suspension.stiffness_per_s2)
        - CAR_REST_HEIGHT
}

/// Upper end of a wheel's suspension in the car frame, at height `y`.
fn connection(wheel: usize, y: f32) -> Vec3 {
    let x = if is_front(wheel) {
        FRONT_AXLE_X
    } else {
        REAR_AXLE_X
    };
    let z = if wheel.is_multiple_of(2) {
        -WHEEL_Z
    } else {
        WHEEL_Z
    };
    Vec3::new(x, y, z)
}

/// What crash damage does to one wheel; the default is an undamaged one.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WheelDamage {
    /// Added to the wheel's steering angle (rad), positive to the left.
    pub toe: f32,
    /// Turned on top of `toe` in the wheel's pose only: what is drawn, and what fallen
    /// parts meet, is turned further than what steers.
    pub shown_toe: f32,
    /// Lean about the car's forward axis (rad), in the pose only.
    pub camber: f32,
    /// How far the mounting has moved along and across the car (m).
    pub shift: Vec3,
    /// Added to the wheel's brake limit (impulse per step): a misaligned wheel scrubs.
    /// The library ignores it while the wheel is driven.
    pub scrub: f32,
}

pub struct Vehicle {
    controller: DynamicRayCastVehicleController,
    /// Current front wheel angle; positive is to the left.
    steering: f32,
    /// Crash damage: share of the drive force left, and what happened to each wheel.
    power: f32,
    damage: [WheelDamage; WHEEL_COUNT],
    /// `connection_height` of the current suspension.
    connection_y: f32,
    /// See `bump_stop_impulses`.
    bump_stops: [f32; WHEEL_COUNT],
    /// Length of each suspension where the car stands after the last step, for drawing only
    /// (see `measure_shown`); 0 before the first step.
    shown_lengths: [f32; WHEEL_COUNT],
}

impl Vehicle {
    pub fn new(chassis: RigidBodyHandle, suspension: &SuspensionParams) -> Self {
        let tuning = WheelTuning {
            suspension_stiffness: suspension.stiffness_per_s2,
            suspension_compression: suspension.damping_compression_per_s,
            suspension_damping: suspension.damping_relaxation_per_s,
            max_suspension_travel: suspension.travel_m,
            max_suspension_force: suspension.max_force_n,
            ..WheelTuning::default()
        };
        let connection_y = connection_height(suspension);
        let mut controller = DynamicRayCastVehicleController::new(chassis);
        for wheel in 0..WHEEL_COUNT {
            controller.add_wheel(
                RapierVec3::from_array(connection(wheel, connection_y).to_array()),
                -RapierVec3::Y,
                RapierVec3::Z,
                suspension.rest_length_m,
                WHEEL_RADIUS,
                &tuning,
            );
        }
        Self {
            controller,
            steering: 0.0,
            power: 1.0,
            damage: [WheelDamage::default(); WHEEL_COUNT],
            connection_y,
            bump_stops: [0.0; WHEEL_COUNT],
            shown_lengths: [0.0; WHEEL_COUNT],
        }
    }

    /// Changes the suspension of the running vehicle.
    pub fn set_suspension(&mut self, suspension: &SuspensionParams) {
        self.connection_y = connection_height(suspension);
        self.place_mountings();
        for wheel in self.controller.wheels_mut() {
            wheel.suspension_rest_length = suspension.rest_length_m;
            wheel.max_suspension_travel = suspension.travel_m;
            wheel.suspension_stiffness = suspension.stiffness_per_s2;
            wheel.damping_compression = suspension.damping_compression_per_s;
            wheel.damping_relaxation = suspension.damping_relaxation_per_s;
            wheel.max_suspension_force = suspension.max_force_n;
        }
    }

    /// Sets the crash damage that affects driving.
    pub fn set_damage(&mut self, power: f32, wheels: [WheelDamage; WHEEL_COUNT]) {
        self.power = power;
        self.damage = wheels;
        self.place_mountings();
    }

    /// Upper end of a wheel's suspension in the car frame, moved as the damage says.
    fn mounting(&self, wheel: usize) -> Vec3 {
        connection(wheel, self.connection_y) + self.damage[wheel].shift
    }

    fn place_mountings(&mut self) {
        let mountings: [Vec3; WHEEL_COUNT] = std::array::from_fn(|i| self.mounting(i));
        for (wheel, upper) in self.controller.wheels_mut().iter_mut().zip(mountings) {
            wheel.chassis_connection_point_cs = RapierVec3::from_array(upper.to_array());
        }
    }

    /// Applies the driver's input and the wheel forces for one step. Call it right before
    /// stepping `world`.
    pub fn update(&mut self, input: CarInput, world: &mut PhysicsWorld, params: &CarParams) {
        let chassis = self.controller.chassis;
        let body = &world.bodies[chassis];
        let speed = body.linvel().dot(*body.rotation() * RapierVec3::X);
        self.update_steering(input, speed, params);
        self.apply_pedals(input, speed, params);

        let queries = world.broad_phase.as_query_pipeline_mut(
            world.narrow_phase.query_dispatcher(),
            &mut world.bodies,
            &mut world.colliders,
            // The wheels stand on the scene only: not on the car or on fallen parts.
            QueryFilter::only_fixed(),
        );
        self.controller.update_vehicle(DT, queries);
        self.apply_body_roll(world, params.tyres.roll_influence);
        // Last, as it has to know all that the wheels do to the body.
        self.bump_stops = bump_stop::apply(
            &mut world.bodies[self.controller.chassis],
            self.controller.wheels(),
            world.gravity,
            &params.suspension,
        );
    }

    /// Push of each wheel's bump stop in the last update (N s); 0 while the suspension is
    /// clear of the end of its travel.
    pub fn bump_stop_impulses(&self) -> [f32; WHEEL_COUNT] {
        self.bump_stops
    }

    fn update_steering(&mut self, input: CarInput, speed: f32, params: &CarParams) {
        let steering = &params.steering;
        let ratio = speed / steering.halving_speed_mps;
        let limit = steering.max_angle_rad / (1.0 + ratio * ratio);
        let direction = f32::from(i8::from(input.left) - i8::from(input.right));
        let target = direction * limit;
        let away = target.abs() > self.steering.abs() && target * self.steering >= 0.0;
        let rate = if away {
            steering.rate_radps
        } else {
            steering.return_rate_radps
        };
        let change = (target - self.steering).clamp(-rate * DT, rate * DT);
        self.steering = (self.steering + change).clamp(-limit, limit);
    }

    /// Turns the pedals into engine force and brake of each wheel.
    fn apply_pedals(&mut self, input: CarInput, speed: f32, params: &CarParams) {
        let CarParams {
            engine,
            brakes,
            tyres,
            ..
        } = params;
        let change_speed = brakes.direction_change_speed_mps;
        let fade = |top: f32| (1.0 - (speed / top) * (speed / top)).max(0.0);
        let (mut drive, mut braking) = (0.0, false);
        match (input.throttle, input.reverse) {
            (true, true) => braking = true,
            (true, false) if speed < -change_speed => braking = true,
            (true, false) => drive = engine.drive_force_n * fade(engine.top_speed_mps),
            (false, true) if speed > change_speed => braking = true,
            (false, true) => {
                drive = -engine.reverse_force_n * fade(engine.top_reverse_speed_mps);
            }
            (false, false) => {}
        }
        for (index, wheel) in self.controller.wheels_mut().iter_mut().enumerate() {
            let front = is_front(index);
            let handbrake = input.handbrake && !front;
            wheel.steering = if front { self.steering } else { 0.0 };
            // Added only when bent, so an undamaged car keeps the sign of a zero.
            let damage = &self.damage[index];
            if damage.toe != 0.0 {
                wheel.steering += damage.toe;
            }
            // The library ignores the brake of a wheel with a non-zero engine force.
            wheel.engine_force = if front || handbrake {
                0.0
            } else {
                drive * 0.5 * self.power
            };
            wheel.brake = if handbrake {
                brakes.handbrake_impulse_ns_per_step
            } else if braking {
                if front {
                    brakes.front_impulse_ns_per_step
                } else {
                    brakes.rear_impulse_ns_per_step
                }
            } else {
                brakes.coast_impulse_ns_per_step
            };
            wheel.brake += damage.scrub;
            wheel.friction_slip = match (front, handbrake) {
                (true, _) => tyres.front_grip,
                (false, false) => tyres.rear_grip,
                (false, true) => tyres.handbrake_rear_grip,
            };
        }
    }

    /// Adds the part of the tyres' rolling moment that the library leaves out.
    fn apply_body_roll(&self, world: &mut PhysicsWorld, roll_influence: f32) {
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
            torque += (lever * (roll_influence - LIBRARY_ROLL_INFLUENCE))
                .cross(side * wheel.side_impulse);
        }
        body.apply_torque_impulse(torque, false);
    }

    /// Measures how far down the wheels hang with the car at `car`, where the last step has
    /// brought it. The controller measured before that step; drawn with its lengths, the
    /// wheels of a falling car would dip into the ground. Looks only: the simulation goes on
    /// with the lengths of the controller.
    pub fn measure_shown(&mut self, car: Pose, world: &PhysicsWorld) {
        // What the wheels stand on, as in `update`.
        let queries = world.broad_phase.as_query_pipeline(
            world.narrow_phase.query_dispatcher(),
            &world.bodies,
            &world.colliders,
            QueryFilter::only_fixed(),
        );
        let down = RapierVec3::from_array((car.rotation * -Vec3::Y).to_array());
        let mountings: [Vec3; WHEEL_COUNT] = std::array::from_fn(|i| self.mounting(i));
        let wheels = self.controller.wheels().iter().zip(mountings);
        for (shown, (wheel, mounting)) in self.shown_lengths.iter_mut().zip(wheels) {
            let upper = car.position + car.rotation * mounting;
            let ray = Ray::new(RapierVec3::from_array(upper.to_array()), down);
            let longest = wheel.suspension_rest_length;
            let reach = longest + wheel.radius;
            *shown = queries
                .cast_ray(&ray, reach, true)
                .map_or(longest, |(_, distance)| distance - wheel.radius)
                .max(longest - wheel.max_suspension_travel);
        }
    }

    /// World poses of the wheels on a car body at `car`, as drawn. A wheel's local z is its axle;
    /// it includes steering and rolling.
    pub fn wheel_poses(&self, car: Pose) -> [Pose; WHEEL_COUNT] {
        let mut poses = self.hub_poses(car);
        for (pose, wheel) in poses.iter_mut().zip(self.controller.wheels()) {
            pose.rotation *= Quat::from_rotation_z(-wheel.rotation);
        }
        poses
    }

    /// The same without the rolling: the poses of what turns and travels with a wheel but
    /// stands still while it spins, as a brake caliper.
    pub fn hub_poses(&self, car: Pose) -> [Pose; WHEEL_COUNT] {
        self.hubs_at(car, self.shown_lengths)
    }

    /// `hub_poses` with the lengths that the simulation uses, measured before the last step.
    pub(crate) fn simulated_hub_poses(&self, car: Pose) -> [Pose; WHEEL_COUNT] {
        let wheels = self.controller.wheels();
        let lengths = std::array::from_fn(|i| wheels[i].raycast_info().suspension_length);
        self.hubs_at(car, lengths)
    }

    fn hubs_at(&self, car: Pose, lengths: [f32; WHEEL_COUNT]) -> [Pose; WHEEL_COUNT] {
        let wheels = self.controller.wheels();
        std::array::from_fn(|i| {
            let wheel = &wheels[i];
            // Before the first step (an edited or reset scene) the wheels hang as at rest.
            let length = match lengths[i] {
                length if length > 0.0 => length,
                _ => self.connection_y + CAR_REST_HEIGHT - WHEEL_RADIUS,
            };
            let damage = &self.damage[i];
            let local = self.mounting(i) - Vec3::Y * length;
            Pose {
                position: car.position + car.rotation * local,
                rotation: car.rotation
                    * Quat::from_rotation_y(wheel.steering + damage.shown_toe)
                    * Quat::from_rotation_x(damage.camber),
            }
        })
    }

    /// The wheels on the ground and the tyre that slides fastest over it, after the last
    /// step. A tyre slides sideways; a rear wheel that the handbrake holds is taken as
    /// locked, so it slides at its full ground speed. Reads only.
    pub fn tyre_slide(&self, world: &PhysicsWorld, handbrake: bool) -> TyreSlide {
        let Some(body) = world.bodies.get(self.controller.chassis) else {
            return TyreSlide::default();
        };
        let mut slide = TyreSlide::default();
        for (index, wheel) in self.controller.wheels().iter().enumerate() {
            let contact = wheel.raycast_info();
            if !contact.is_in_contact {
                continue;
            }
            slide.on_ground += 1;
            let point = contact.contact_point_ws;
            let velocity = Vec3::from_array(body.velocity_at_point(point).to_array());
            let normal = Vec3::from_array(contact.contact_normal_ws.to_array());
            let on_ground = velocity - normal * velocity.dot(normal);
            let speed = if handbrake && !is_front(index) {
                on_ground.length()
            } else {
                on_ground
                    .dot(Vec3::from_array(wheel.axle().to_array()))
                    .abs()
            };
            if speed > slide.speed {
                slide.speed = speed;
                slide.position = Vec3::from_array(point.to_array());
            }
        }
        slide
    }

    /// How many wheels touched the ground in the last update.
    pub fn wheels_on_ground(&self) -> usize {
        self.controller
            .wheels()
            .iter()
            .filter(|wheel| wheel.raycast_info().is_in_contact)
            .count()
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
