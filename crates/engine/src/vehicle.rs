//! The drivable car's wheels (spec section 3.12, step 2): four ray-cast wheels with
//! suspension, rear-wheel drive, front-wheel steering, brakes, reverse and handbrake. The
//! tunable driving values are data (`car_params`).
//!
//! There are two models of the wheels, named by the car data (`WheelModel`): rapier's
//! vehicle controller (`library`) and the engine's own one (`own`, `tyre`). Steering,
//! pedals, damage, bump stops and poses are shared, and what the wheels are doing is kept
//! here (`WheelState`), so a running car can change from one to the other.
//!
//! The car body (rigid body and collider) belongs to `car`; this module only pushes on it.
//! No window, GPU or wall-clock dependency. Car frame: +x forward, +y up, +z right.

use glam::{Quat, Vec3};
use rapier3d::prelude::{
    PhysicsWorld, QueryFilter, Ray, RigidBodyHandle, Rotation, Vector as RapierVec3,
};

use crate::car::{CAR_REST_HEIGHT, GRAVITY, Pose};
use crate::car_params::{CarParams, SuspensionParams, WheelModel};
use crate::sim::DT;

mod bump_stop;
mod library;
mod own;
mod tyre;

use bump_stop::BumpStops;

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
    /// It does not count while the wheel is driven.
    pub scrub: f32,
}

/// What the driver's foot does, as the way the car goes says what a key means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pedal {
    None,
    Brake,
    Forwards,
    Backwards,
}

/// What a wheel of the library's model is told to do in one step.
#[derive(Clone, Copy, Debug, Default)]
struct WheelCommand {
    /// Angle of the wheel, damage included (rad), positive to the left.
    steering: f32,
    /// Drive force (N), positive forwards.
    drive_n: f32,
    /// The most that the brake takes off in a step (N s); without effect while the wheel
    /// is driven.
    brake_ns: f32,
    /// Held by the handbrake.
    held: bool,
}

/// What a wheel is doing, whichever model moves it: the ray cast of the last update (in the
/// world) and the wheel's angles.
#[derive(Clone, Copy, Debug, Default)]
struct WheelState {
    on_ground: bool,
    /// Upper end of the suspension, where the ray starts.
    mounting: RapierVec3,
    /// Where the ray meets the ground, or its end.
    contact: RapierVec3,
    normal: RapierVec3,
    /// Unit vector along the suspension.
    down: RapierVec3,
    /// Unit vector along the axle, to the car's right.
    axle: RapierVec3,
    /// How far the tyre reaches from its hub along the suspension (m).
    radius: f32,
    /// Of the suspension (m); 0 before the first update.
    length: f32,
    /// Rolling angle (rad), forwards positive.
    rotation: f32,
    /// Its speed (rad/s). Of the own model only: the library keeps none.
    spin: f32,
    /// Angle of the wheel in the last update, damage included (rad), positive to the left.
    steering: f32,
}

/// The wheel models and what each of them keeps to itself.
enum Model {
    Library(library::LibraryWheels),
    Own(own::OwnWheels),
}

pub struct Vehicle {
    chassis: RigidBodyHandle,
    model: Model,
    wheels: [WheelState; WHEEL_COUNT],
    /// Current front wheel angle; positive is to the left.
    steering: f32,
    /// Crash damage: share of the drive force left, and what happened to each wheel.
    power: f32,
    damage: [WheelDamage; WHEEL_COUNT],
    suspension: SuspensionParams,
    /// `connection_height` of the current suspension.
    connection_y: f32,
    /// See `bump_stop_impulses`.
    bump_stops: [f32; WHEEL_COUNT],
    /// Length of each suspension where the car stands after the last step, for drawing only
    /// (see `measure_shown`); 0 before the first step.
    shown_lengths: [f32; WHEEL_COUNT],
    /// Slip (as a ratio) up to which a tyre counts as gripping, front and rear (see
    /// `tyre_slide`); 0 with the library.
    gripping_slip: [f32; 2],
}

impl Vehicle {
    pub fn new(chassis: RigidBodyHandle, params: &CarParams) -> Self {
        let mut vehicle = Self {
            chassis,
            model: Model::Own(own::OwnWheels::new()),
            wheels: [WheelState::default(); WHEEL_COUNT],
            steering: 0.0,
            power: 1.0,
            damage: [WheelDamage::default(); WHEEL_COUNT],
            suspension: params.suspension,
            connection_y: 0.0,
            bump_stops: [0.0; WHEEL_COUNT],
            shown_lengths: [0.0; WHEEL_COUNT],
            gripping_slip: [0.0; 2],
        };
        vehicle.set_params(params);
        vehicle
    }

    /// Changes the suspension and the wheel model of the running vehicle. A new model goes
    /// on with the steering, the suspension lengths and the rolling angles as they are.
    pub fn set_params(&mut self, params: &CarParams) {
        self.suspension = params.suspension;
        self.connection_y = connection_height(&params.suspension);
        self.gripping_slip = match params.wheel_model {
            WheelModel::Library => [0.0; 2],
            WheelModel::Own => [
                params.own_tyres.front_peak_slip,
                params.own_tyres.rear_peak_slip,
            ],
        };
        match (&mut self.model, params.wheel_model) {
            (Model::Library(library), WheelModel::Library) => {
                library.set_suspension(&params.suspension);
                self.place_mountings();
            }
            (Model::Own(_), WheelModel::Own) => {}
            (_, WheelModel::Own) => self.model = Model::Own(own::OwnWheels::taking_over()),
            (_, WheelModel::Library) => {
                self.model = Model::Library(library::LibraryWheels::new(
                    self.chassis,
                    &params.suspension,
                    &self.mountings(),
                    &self.wheels,
                ));
            }
        }
    }

    /// Lets the wheels roll with the car, which has been given a new speed.
    pub fn roll_along(&mut self) {
        if let Model::Own(own) = &mut self.model {
            own.roll_along();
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

    fn mountings(&self) -> [Vec3; WHEEL_COUNT] {
        std::array::from_fn(|i| self.mounting(i))
    }

    fn place_mountings(&mut self) {
        let mountings = self.mountings();
        if let Model::Library(library) = &mut self.model {
            library.set_mountings(&mountings);
        }
    }

    /// Applies the driver's input and the wheel forces for one step. Call it right before
    /// stepping `world`.
    pub fn update(&mut self, input: CarInput, world: &mut PhysicsWorld, params: &CarParams) {
        let body = &world.bodies[self.chassis];
        let speed = body.linvel().dot(*body.rotation() * RapierVec3::X);
        self.update_steering(input, speed, params);
        let pedal = pedal(input, speed, params);
        let commands = self.commands(input, pedal, speed, params);
        let demand = own::Demand {
            pedal,
            handbrake: input.handbrake,
            steering: commands.map(|command| command.steering),
            power: self.power,
            scrub: self.damage.map(|damage| damage.scrub),
        };
        let mountings = self.mountings();
        self.bump_stops = match &mut self.model {
            Model::Library(library) => {
                library.update(world, &commands, &params.tyres, &mut self.wheels);
                // Last, as it has to know all that the wheels do to the body.
                let gravity = world.gravity;
                let body = &mut world.bodies[self.chassis];
                let mut stops = BumpStops::find(body, &self.wheels, gravity, &params.suspension);
                stops.push(body);
                stops.impulses()
            }
            Model::Own(own) => own.update(
                world,
                self.chassis,
                &mountings,
                &demand,
                params,
                &mut self.wheels,
            ),
        };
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

    /// Engine force and brake of each wheel of the library's model.
    fn commands(
        &self,
        input: CarInput,
        pedal: Pedal,
        speed: f32,
        params: &CarParams,
    ) -> [WheelCommand; WHEEL_COUNT] {
        let CarParams { engine, brakes, .. } = params;
        let fade = |top: f32| (1.0 - (speed / top) * (speed / top)).max(0.0);
        let drive = match pedal {
            Pedal::Forwards => engine.drive_force_n * fade(engine.top_speed_mps),
            Pedal::Backwards => -engine.reverse_force_n * fade(engine.top_reverse_speed_mps),
            Pedal::Brake | Pedal::None => 0.0,
        };
        std::array::from_fn(|index| {
            let front = is_front(index);
            let held = input.handbrake && !front;
            let mut steering = if front { self.steering } else { 0.0 };
            // Added only when bent, so an undamaged car keeps the sign of a zero.
            let damage = &self.damage[index];
            if damage.toe != 0.0 {
                steering += damage.toe;
            }
            let brake = if held {
                brakes.handbrake_impulse_ns_per_step
            } else if pedal == Pedal::Brake {
                if front {
                    brakes.front_impulse_ns_per_step
                } else {
                    brakes.rear_impulse_ns_per_step
                }
            } else {
                brakes.coast_impulse_ns_per_step
            };
            WheelCommand {
                steering,
                drive_n: if front || held {
                    0.0
                } else {
                    drive * 0.5 * self.power
                },
                brake_ns: brake + damage.scrub,
                held,
            }
        })
    }

    /// Measures how far down the wheels hang with the car at `car`, where the last step has
    /// brought it. The simulation measured before that step; drawn with its lengths, the
    /// wheels of a falling car would dip into the ground. Looks only: the simulation goes on
    /// with its own lengths.
    pub fn measure_shown(&mut self, car: Pose, world: &PhysicsWorld) {
        // What the wheels stand on, as in `update`.
        let queries = world.broad_phase.as_query_pipeline(
            world.narrow_phase.query_dispatcher(),
            &world.bodies,
            &world.colliders,
            QueryFilter::only_fixed(),
        );
        let down = RapierVec3::from_array((car.rotation * -Vec3::Y).to_array());
        let mountings = self.mountings();
        let longest = self.suspension.rest_length_m;
        let own = matches!(self.model, Model::Own(_));
        let reach = longest + if own { own::MAX_RADIUS } else { WHEEL_RADIUS };
        let rotation = Rotation::from_array(car.rotation.to_array());
        let shown = self.shown_lengths.iter_mut().zip(&self.wheels);
        for ((shown, wheel), mounting) in shown.zip(mountings) {
            let upper = car.position + car.rotation * mounting;
            let ray = Ray::new(RapierVec3::from_array(upper.to_array()), down);
            let hub =
                queries
                    .cast_ray_and_get_normal(&ray, reach, true)
                    .map_or(longest, |(_, hit)| {
                        let radius = if own {
                            let axle = own::axle(rotation, wheel.steering);
                            own::radius(hit.normal, down, axle)
                        } else {
                            WHEEL_RADIUS
                        };
                        hit.time_of_impact - radius
                    });
            *shown = hub.clamp(longest - self.suspension.travel_m, longest);
        }
    }

    /// World poses of the wheels on a car body at `car`, as drawn. A wheel's local z is its axle;
    /// it includes steering and rolling.
    pub fn wheel_poses(&self, car: Pose) -> [Pose; WHEEL_COUNT] {
        let mut poses = self.hub_poses(car);
        for (pose, wheel) in poses.iter_mut().zip(&self.wheels) {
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
        self.hubs_at(car, self.wheels.map(|wheel| wheel.length))
    }

    fn hubs_at(&self, car: Pose, lengths: [f32; WHEEL_COUNT]) -> [Pose; WHEEL_COUNT] {
        std::array::from_fn(|i| {
            let wheel = &self.wheels[i];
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
    /// step. With the own model that is the speed of the tyre's surface over the ground, as
    /// far as it is beyond the slip that the tyre needs for its best grip. The library knows
    /// no spin: there a tyre slides sideways only, and a rear wheel that the handbrake holds
    /// is taken as locked, so it slides at its full ground speed. Reads only.
    pub fn tyre_slide(&self, world: &PhysicsWorld, handbrake: bool) -> TyreSlide {
        let Some(body) = world.bodies.get(self.chassis) else {
            return TyreSlide::default();
        };
        let mut slide = TyreSlide::default();
        for (index, wheel) in self.wheels.iter().enumerate() {
            if !wheel.on_ground {
                continue;
            }
            slide.on_ground += 1;
            let point = wheel.contact;
            let velocity = Vec3::from_array(body.velocity_at_point(point).to_array());
            let normal = Vec3::from_array(wheel.normal.to_array());
            let on_ground = velocity - normal * velocity.dot(normal);
            let axle = Vec3::from_array(wheel.axle.to_array());
            let gripping = self.gripping_slip[usize::from(!is_front(index))];
            let speed = if gripping > 0.0 {
                let surface = wheel.spin * WHEEL_RADIUS;
                let sliding = on_ground - normal.cross(axle).normalize_or_zero() * surface;
                (sliding.length() - gripping * surface.abs()).max(0.0)
            } else if handbrake && !is_front(index) {
                on_ground.length()
            } else {
                on_ground.dot(axle).abs()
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
        self.wheels.iter().filter(|wheel| wheel.on_ground).count()
    }

    /// Suspension length, rolling angle and steering angle of each wheel, for the hash. The
    /// own model adds the spin of each wheel, the bend of its rubber and the pedals.
    pub fn wheel_state(&self) -> impl Iterator<Item = f32> + '_ {
        let own = match &self.model {
            Model::Own(own) => Some(own),
            Model::Library(_) => None,
        };
        let spins = self.wheels.iter().map(|wheel| wheel.spin);
        self.wheels
            .iter()
            .flat_map(|wheel| [wheel.length, wheel.rotation, wheel.steering])
            .chain(
                own.into_iter()
                    .flat_map(move |own| spins.clone().chain(own.state())),
            )
    }
}

/// What the keys for driving ask for at `speed` (m/s, forwards): the one against the way
/// the car goes brakes.
fn pedal(input: CarInput, speed: f32, params: &CarParams) -> Pedal {
    let change_speed = params.brakes.direction_change_speed_mps;
    match (input.throttle, input.reverse) {
        (true, true) => Pedal::Brake,
        (true, false) if speed < -change_speed => Pedal::Brake,
        (true, false) => Pedal::Forwards,
        (false, true) if speed > change_speed => Pedal::Brake,
        (false, true) => Pedal::Backwards,
        (false, false) => Pedal::None,
    }
}

fn to_vector(v: Vec3) -> RapierVec3 {
    RapierVec3::from_array(v.to_array())
}
