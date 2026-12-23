//! The bump stops (spec section 3.12, "Bump stop"): what keeps the tyres out of the ground
//! when the suspension is pushed to the end of its travel.
//!
//! The length of the spring is limited to the end of its travel, so its push no longer
//! grows there while the body sinks on. The stop works with the real length of the ray
//! instead. It is no spring: it limits how fast
//! the body may still close in on the ground at each wheel in the coming step, so that the
//! wheel comes to rest within the length of the rubber. All wheels hold one body, so their
//! impulses are solved for together. A stop bears a limited force; after a harder fall the
//! body comes down on the ground, as it did before there were stops.
//!
//! Only `+ - * /` and square roots, in a fixed order, so every system gets the same bits.

use rapier3d::prelude::{RigidBody, Vector};

use super::{WHEEL_COUNT, WheelState};
use crate::car_params::SuspensionParams;
use engine::module::time::DT;

/// Rounds over the wheels.
const ROUNDS: usize = 12;
/// The share of the depth beyond the end that is taken back per step, and the largest speed
/// (m/s) of doing so: the ray gets shorter at once where a wheel meets the edge of a block.
const TAKEN_BACK: f32 = 0.2;
const MAX_LIFT_SPEED: f32 = 0.5;
/// Smallest cosine between the ground's normal and the suspension: on anything steeper the
/// ray says little about how far the tyre is in it.
const MIN_FACING: f32 = 0.5;

/// A wheel near the end of its travel.
#[derive(Clone, Copy)]
struct Stop {
    point: Vector,
    /// From the centre of mass to `point`.
    arm: Vector,
    normal: Vector,
    /// Turning speed that a unit impulse gives the body.
    turn: Vector,
    /// Speed at the wheel that a unit impulse gives.
    response: f32,
    /// Largest speed of closing in on the ground during the coming step.
    limit: f32,
    /// So far, in this step.
    impulse: f32,
}

/// The stops of a car for one step.
pub(super) struct BumpStops {
    stops: [Option<Stop>; WHEEL_COUNT],
    /// Speed that gravity still adds in the step.
    fall: Vector,
    /// The most that a stop gives in the step (N s).
    most: f32,
}

impl BumpStops {
    /// Finds the wheels near the end of their travel and how fast each may close in, with
    /// `body` as it is before the stops push. `gravity` (m/s^2) still acts in the step.
    pub(super) fn find(
        body: &RigidBody,
        wheels: &[WheelState; WHEEL_COUNT],
        gravity: Vector,
        suspension: &SuspensionParams,
    ) -> Self {
        let fall = gravity * DT;
        let linear = body.linvel() + fall;
        Self {
            stops: std::array::from_fn(|i| near_end(body, &wheels[i], linear, suspension)),
            fall,
            most: suspension.bump_stop_max_force_n * DT,
        }
    }

    /// Gives `body` the impulses that it needs to keep to the limits. Called again after
    /// something else has pushed the body, it corrects them. Without a wheel that needs its
    /// stop, it leaves the body alone.
    pub(super) fn push(&mut self, body: &mut RigidBody) {
        let mut linear = body.linvel() + self.fall;
        let mut angular = body.angvel();
        let closing = |stop: &Stop, linear: Vector, angular: Vector| {
            -(linear + angular.cross(stop.arm)).dot(stop.normal)
        };
        let mut stops = self.stops.iter().flatten();
        if !stops.any(|stop| closing(stop, linear, angular) > stop.limit) {
            return;
        }
        let before = self.impulses();
        let inverse_mass = body.mass_properties().local_mprops.inv_mass;
        for _ in 0..ROUNDS {
            for stop in self.stops.iter_mut().flatten() {
                let closing = closing(stop, linear, angular);
                // The sum may only push; a single round may take some of it back.
                let sum = stop.impulse + (closing - stop.limit) / stop.response;
                let sum = sum.clamp(0.0, self.most);
                let change = sum - stop.impulse;
                stop.impulse = sum;
                linear += stop.normal * (inverse_mass * change);
                angular += stop.turn * change;
            }
        }
        for (stop, before) in self.stops.iter().zip(before) {
            if let Some(stop) = stop
                && stop.impulse != before
            {
                let change = stop.normal * (stop.impulse - before);
                body.apply_impulse_at_point(change, stop.point, false);
            }
        }
    }

    /// The impulses given in this step (N s), by wheel.
    pub(super) fn impulses(&self) -> [f32; WHEEL_COUNT] {
        self.stops.map(|stop| stop.map_or(0.0, |stop| stop.impulse))
    }
}

/// The stop of a wheel that is, or in the coming step gets, within the reach of its stop
/// with the body going at `linear`.
fn near_end(
    body: &RigidBody,
    wheel: &WheelState,
    linear: Vector,
    suspension: &SuspensionParams,
) -> Option<Stop> {
    if !wheel.on_ground {
        return None;
    }
    let ray = wheel.contact - wheel.mounting;
    let normal = wheel.normal;
    let distance = ray.dot(wheel.down);
    let facing = -normal.dot(wheel.down);
    // At distance 0 the ray starts inside something, as when the nose is crushed round an
    // obstacle.
    if distance <= 0.0 || facing < MIN_FACING {
        return None;
    }
    let end = suspension.rest_length_m - suspension.travel_m - suspension.bump_stop_give_m;
    // Across the ground, like the speeds.
    let room = (distance - wheel.radius - end) * facing;
    let reach = (suspension.bump_stop_length_m + suspension.bump_stop_give_m) * facing;
    let arm = wheel.contact - body.center_of_mass();
    let closing = -(linear + body.angvel().cross(arm)).dot(normal);
    if room - closing * DT >= reach {
        return None;
    }
    let properties = body.mass_properties();
    let turn = properties.effective_world_inv_inertia * arm.cross(normal);
    Some(Stop {
        point: wheel.contact,
        arm,
        normal,
        turn,
        response: properties.local_mprops.inv_mass + turn.cross(arm).dot(normal),
        limit: limit(closing, room, suspension.bump_stop_deceleration_mps2),
        impulse: 0.0,
    })
}

/// How fast (m/s) a wheel may close in during the coming step with `room` (m) left, if it
/// closes in at `closing` now. While `gentle` (m/s^2) is enough to stop it later, it may go
/// on as it is; otherwise it is slowed down evenly over the room that is left.
fn limit(closing: f32, room: f32, gentle: f32) -> f32 {
    if room <= 0.0 {
        return (room * TAKEN_BACK / DT).max(-MAX_LIFT_SPEED);
    }
    // The fastest that `gentle` can still stop from the next step on: with a loss of `a DT`
    // in every step, closing at v takes v^2 / 2a + v DT / 2 of room after this step's v DT.
    let change = gentle * DT;
    let free = 0.5 * ((change * change + 8.0 * gentle * room).sqrt() - change);
    let speed = if closing > free {
        // The same sum with the loss beginning in this step.
        closing * (2.0 * room / (2.0 * room + closing * DT))
    } else {
        free
    };
    speed.min(room / DT)
}

#[cfg(test)]
mod tests {
    use glam::{Quat, Vec3};
    use rapier3d::prelude::{ColliderBuilder, MassProperties, PhysicsWorld, RigidBodyBuilder};

    use super::*;
    use crate::car::launch::Launch;
    use crate::car::{CAR_REST_HEIGHT, CarSim};
    use crate::car_params::CarParams;
    use crate::car_type::CarType;
    use crate::vehicle::{CarInput, Vehicle, WHEEL_RADIUS};
    use engine::module::base::{GRAVITY, Pose};
    use engine::module::obstacle::ObstacleKind;

    const NONE: CarInput = CarInput {
        throttle: false,
        reverse: false,
        left: false,
        right: false,
        handbrake: false,
    };

    /// One car in the open, `height` above where it stands, and what else is there.
    fn scene(
        car_type: CarType,
        height: f32,
        rotation: Quat,
        obstacles: &[(ObstacleKind, Pose)],
    ) -> CarSim {
        let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets");
        let file = std::path::Path::new(file).join(car_type.data_file());
        let mut sim = CarSim::new();
        sim.set_kit(car_type, None, CarParams::load(&file).expect("loads"));
        let pose = Pose {
            position: Vec3::new(60.0, CAR_REST_HEIGHT + height, 0.0),
            rotation,
        };
        let obstacles: Vec<_> = (1..)
            .zip(obstacles)
            .map(|(number, &(kind, pose))| (kind, number, pose))
            .collect();
        sim.load(vec![(car_type, 1, pose, Launch::default())], 0, obstacles);
        assert_eq!(sim.car_type(), car_type);
        sim
    }

    fn pushed(sim: &CarSim) -> bool {
        sim.driven_car().bump_stop_impulses() != [0.0; WHEEL_COUNT]
    }

    #[derive(Debug, Default)]
    struct Landing {
        /// Deepest that a tyre was drawn in the ground (m).
        depth: f32,
        /// Highest speed upwards (m/s).
        up: f32,
        /// Hardest push upwards (g).
        load: f32,
        /// Steps with a wheel in the air after all four have been on the ground.
        in_air: u32,
        /// Steps with a push of a stop.
        pushes: u32,
        fastest_spin: f32,
    }

    fn land(sim: &mut CarSim) -> Landing {
        let mut landing = Landing::default();
        let mut landed = false;
        for _ in 0..300 {
            let fall = sim.car_velocity().0.y;
            sim.step(NONE);
            let (velocity, spin) = sim.car_velocity();
            for hub in sim.hub_poses() {
                landing.depth = landing.depth.max(WHEEL_RADIUS - hub.position.y);
            }
            landing.up = landing.up.max(velocity.y);
            landing.load = landing.load.max((velocity.y - fall) / DT / GRAVITY);
            landing.fastest_spin = landing.fastest_spin.max(spin.length());
            let all_down = sim.drive_status().wheels_on_ground == WHEEL_COUNT as u8;
            landing.in_air += u32::from(landed && !all_down);
            landed |= all_down;
            landing.pushes += u32::from(pushed(sim));
        }
        landing
    }

    fn assert_at_rest_on_the_wheels(sim: &CarSim, name: &str) {
        let (velocity, spin) = sim.car_velocity();
        assert!(velocity.length() < 0.1 && spin.length() < 0.05, "{name}");
        let up = sim.car_pose().rotation * Vec3::Y;
        assert!(up.y > 0.999, "{name}: {up}");
        assert!((sim.car_pose().position.y - CAR_REST_HEIGHT).abs() < 0.03);
    }

    #[test]
    fn a_falling_car_is_drawn_with_its_tyres_on_the_ground() {
        for car_type in CarType::all() {
            // Too low to reach the stops: only the drawing could put a tyre in the ground.
            let mut sim = scene(car_type, 0.3, Quat::IDENTITY, &[]);
            let landing = land(&mut sim);
            assert_eq!(landing.pushes, 0, "{car_type:?}");
            assert!(landing.depth < 0.001, "{car_type:?}: {}", landing.depth);
            for hub in sim.hub_poses() {
                assert!((hub.position.y - WHEEL_RADIUS).abs() < 0.001, "at rest");
            }
        }
    }

    #[test]
    fn tyres_stay_out_of_the_ground_after_drops_and_the_car_does_not_bounce() {
        for car_type in CarType::all() {
            for (height, most_load) in [(0.8, 5.0), (1.0, 5.0), (1.5, 8.0), (2.0, 10.0)] {
                let mut sim = scene(car_type, height, Quat::IDENTITY, &[]);
                let landing = land(&mut sim);
                let name = format!("{} {height} m: {landing:?}", car_type.name());
                println!("{name}");
                assert!(landing.pushes > 0 && landing.pushes < 20, "{name}");
                assert!(landing.depth < 0.03, "{name}");
                assert!(landing.up < 0.8, "{name}");
                assert!(landing.load < most_load, "{name}");
                assert_eq!(landing.in_air, 0, "{name}");
                assert_at_rest_on_the_wheels(&sim, &name);
                assert_eq!(sim.damage_version(), 0, "{name}");
            }
        }
    }

    /// Above what the stops bear, the wheels go deeper and the body takes the rest.
    #[test]
    fn a_stop_never_pushes_harder_than_it_bears() {
        let mut sim = scene(CarType::SEDAN, 8.0, Quat::IDENTITY, &[]);
        let most = sim.params().suspension.bump_stop_max_force_n * DT;
        let mut hardest = 0.0_f32;
        for _ in 0..300 {
            sim.step(NONE);
            let pushes = sim.driven_car().bump_stop_impulses();
            hardest = pushes.into_iter().fold(hardest, f32::max);
        }
        assert_eq!(hardest, most);
        assert_at_rest_on_the_wheels(&sim, "8 m");
    }

    #[test]
    fn a_landing_on_one_or_two_wheels_stays_stable() {
        let tilts = [
            ("nose", 0.0, -15.0),
            ("tail", 0.0, 15.0),
            ("left", 15.0, 0.0),
            ("right", -15.0, 0.0),
            ("front left", 12.0, -12.0),
            ("rear right", -12.0, 12.0),
        ];
        for car_type in CarType::all() {
            for (name, roll, pitch) in tilts {
                let rotation = Quat::from_rotation_z(f32::to_radians(pitch))
                    * Quat::from_rotation_x(f32::to_radians(roll));
                let mut sim = scene(car_type, 1.5, rotation, &[]);
                let landing = land(&mut sim);
                let name = format!("{} on {name}: {landing:?}", car_type.name());
                println!("{name}");
                assert!(landing.pushes > 0, "{name}");
                assert!(landing.up < 1.2, "{name}");
                assert!(landing.load < 10.0, "{name}");
                assert!(landing.fastest_spin < 4.0, "{name}");
                assert_at_rest_on_the_wheels(&sim, &name);
            }
        }
    }

    #[test]
    fn ordinary_driving_never_uses_the_stops() {
        let throttle = CarInput {
            throttle: true,
            ..NONE
        };
        for car_type in CarType::all() {
            let west = Quat::from_rotation_y(std::f32::consts::PI);
            let plank = (
                ObstacleKind::Ramp,
                Pose {
                    position: Vec3::new(35.0, 0.03, 0.0),
                    rotation: Quat::IDENTITY,
                },
            );
            let mut sim = scene(car_type, 0.5, west, &[plank]);
            let drive = |sim: &mut CarSim, input: CarInput, steps: u32| {
                for step in 0..steps {
                    sim.step(input);
                    assert!(!pushed(sim), "{} {input:?} {step}", car_type.name());
                }
                sim.car_velocity().0.length() * 3.6
            };
            // Falls onto its wheels, goes over the plank, turns both ways at over 80 km/h and
            // brakes to a stop.
            drive(&mut sim, NONE, 60);
            sim.launch(Vec3::NEG_X * (80.0 / 3.6));
            assert!(drive(&mut sim, throttle, 90) > 75.0);
            assert!(sim.car_pose().position.x < 30.0, "over the plank");
            for left in [true, false] {
                let turn = CarInput {
                    left,
                    right: !left,
                    ..NONE
                };
                drive(&mut sim, turn, 60);
                drive(&mut sim, NONE, 40);
            }
            let braking = CarInput {
                throttle: true,
                reverse: true,
                ..NONE
            };
            let left = drive(&mut sim, braking, 240);
            assert!(left < 1.0, "{left} km/h at {}", sim.car_pose().position);
            assert_eq!(sim.drive_status().wheels_on_ground, WHEEL_COUNT as u8);
        }
    }

    /// A body without a shape, 0.4 m above the top of a large block (its height at rest is
    /// 0.845 m) or `inside` it, falling at 3 m/s: the pushes of its stops.
    fn falling_onto_a_block(inside: f32) -> [f32; WHEEL_COUNT] {
        let params = CarParams::default();
        let mut world = PhysicsWorld::new();
        world.gravity = Vector::new(0.0, -GRAVITY, 0.0);
        world.insert_collider(ColliderBuilder::cuboid(5.0, 5.0, 5.0), None);
        let mass = &params.mass;
        let inertia = Vector::new(
            mass.inertia_roll_kgm2,
            mass.inertia_yaw_kgm2,
            mass.inertia_pitch_kgm2,
        );
        let body = RigidBodyBuilder::dynamic()
            .translation(Vector::new(0.0, 5.65 - inside, 0.0))
            .linvel(Vector::new(0.0, -3.0, 0.0))
            .additional_mass_properties(MassProperties::new(Vector::ZERO, mass.mass_kg, inertia));
        let body = world.insert_body(body);
        // The wheels find what the last step has seen.
        world.step();
        let mut vehicle = Vehicle::new(body, &params);
        vehicle.update(NONE, &mut world, &params);
        assert_eq!(vehicle.wheels_on_ground(), WHEEL_COUNT);
        vehicle.bump_stop_impulses()
    }

    #[test]
    fn a_wheel_whose_ray_starts_inside_something_gets_no_push() {
        let above = falling_onto_a_block(0.0);
        assert!(above.iter().all(|&push| push > 100.0), "{above:?}");
        assert_eq!(falling_onto_a_block(1.5), [0.0; WHEEL_COUNT]);
    }

    #[test]
    fn the_limit_stops_a_wheel_evenly_and_lifts_it_slowly() {
        let gentle = 30.0;
        // Slow, or far from the end: as it is.
        for (closing, room) in [(-1.0, 0.05), (0.0, 0.0001), (0.5, 0.05), (3.0, 0.3)] {
            assert!(limit(closing, room, gentle) >= closing, "{closing} {room}");
        }
        // Stopped within the room, with nearly the same loss of speed in every step.
        for start in [2.0, 4.0, 6.0] {
            let (mut closing, mut room) = (start, 0.12);
            let even = (start - limit(start, room, gentle)).max(gentle * DT);
            for _ in 0..30 {
                let next = limit(closing, room, gentle).min(closing);
                assert!(closing - next < even * 1.2, "{start}: {closing}");
                closing = next;
                room -= closing * DT;
                assert!(room > -1e-6, "{start}: {room}");
            }
            assert!(closing < 0.02, "{start}: {closing}");
        }
        // Too deep, as on the edge of a block: out again, but never fast.
        assert_eq!(limit(2.0, -0.4, gentle), -MAX_LIFT_SPEED);
        assert!(limit(2.0, -0.01, gentle) > -0.13);
    }
}
