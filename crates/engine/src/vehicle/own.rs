//! The engine's own wheel model (`WheelModel::Own`, spec section 3.12, "Own tyre model"):
//! a ray cast per wheel, the same suspension and bump stops as with the library, and the
//! tyres of `tyre`.
//!
//! Portable maths: `+ - * /`, square roots and rotations by the engine's `glam` (feature
//! `libm`), in a fixed order, so every system gets the same bits.

use glam::{Quat, Vec3};
use rapier3d::prelude::{
    PhysicsWorld, QueryFilter, Ray, RigidBody, RigidBodyHandle, Rotation, Vector,
};

use super::bump_stop::BumpStops;
use super::tyre::{self, Spinning, Torques, TyreState};
use super::{Pedal, WHEEL_COUNT, WHEEL_RADIUS, WheelState, is_front, to_vector};
use crate::car_params::{CarParams, OwnWheelParams, SuspensionParams};
use crate::sim::DT;

/// Smallest cosine between the ground's normal and the suspension that counts in full: on
/// steeper ground the spring does not push any harder.
const MIN_FACING: f32 = 0.1;
/// The furthest that a tyre reaches along its suspension (`radius`): on ground 37 degrees
/// away from square to it. On steeper ground it reaches no further.
pub(super) const MAX_RADIUS: f32 = WHEEL_RADIUS * 1.25;

/// What the driver asks of the wheels in a step, and what crash damage leaves of it.
pub(super) struct Demand {
    pub(super) pedal: Pedal,
    pub(super) handbrake: bool,
    /// Angle of each wheel, damage included (rad), positive to the left.
    pub(super) steering: [f32; WHEEL_COUNT],
    /// Share of the drive force left.
    pub(super) power: f32,
    /// Added brake limit of each wheel (N s per step).
    pub(super) scrub: [f32; WHEEL_COUNT],
}

/// How far the pedals are down, from 0 to 1: a key moves its pedal at a limited speed.
#[derive(Clone, Copy, Debug, Default)]
struct Pedals {
    /// Forwards, or below 0 in reverse.
    throttle: f32,
    brake: f32,
    handbrake: f32,
}

impl Pedals {
    /// Where the pedals are going.
    fn wanted(demand: &Demand) -> Self {
        Self {
            throttle: match demand.pedal {
                Pedal::Forwards => 1.0,
                Pedal::Backwards => -1.0,
                Pedal::Brake | Pedal::None => 0.0,
            },
            brake: f32::from(demand.pedal == Pedal::Brake),
            handbrake: f32::from(demand.handbrake),
        }
    }

    fn move_to(&mut self, wanted: Self, wheels: &OwnWheelParams) {
        let toward = |level: &mut f32, wanted: f32| {
            // Off the one side before on to the other.
            let on = wanted * *level >= 0.0 && wanted.abs() > level.abs();
            let time = if on {
                wheels.pedal_build_up_s
            } else {
                wheels.pedal_release_s
            };
            let most = if time > DT { DT / time } else { 1.0 };
            *level += (wanted - *level).clamp(-most, most);
        };
        toward(&mut self.throttle, wanted.throttle);
        toward(&mut self.brake, wanted.brake);
        toward(&mut self.handbrake, wanted.handbrake);
    }
}

/// What the model remembers from step to step besides `WheelState`.
pub(super) struct OwnWheels {
    tyres: [TyreState; WHEEL_COUNT],
    /// None: they are where the driver wants them in the next step.
    pedals: Option<Pedals>,
    /// The wheels take the speed of the ground under them at the start of the next step.
    roll_along: bool,
}

impl OwnWheels {
    /// Of a car that starts with nobody on the pedals.
    pub(super) fn new() -> Self {
        Self {
            tyres: [TyreState::default(); WHEEL_COUNT],
            pedals: Some(Pedals::default()),
            roll_along: true,
        }
    }

    /// Of a car that has been driving with another model.
    pub(super) fn taking_over() -> Self {
        Self {
            pedals: None,
            ..Self::new()
        }
    }

    /// The car has been given a new speed: its wheels roll along with it.
    pub(super) fn roll_along(&mut self) {
        self.roll_along = true;
    }

    /// For the state hash.
    pub(super) fn state(&self) -> impl Iterator<Item = f32> + '_ {
        let pedals = self.pedals.unwrap_or_default();
        self.tyres.iter().flat_map(TyreState::values).chain([
            pedals.throttle,
            pedals.brake,
            pedals.handbrake,
        ])
    }

    /// What engine and brakes do to each wheel in the step.
    fn torques(
        &mut self,
        demand: &Demand,
        speeds: &[f32; WHEEL_COUNT],
        params: &CarParams,
    ) -> [Torques; WHEEL_COUNT] {
        let CarParams {
            engine,
            brakes,
            own_wheels,
            ..
        } = params;
        let wanted = Pedals::wanted(demand);
        let pedals = self.pedals.get_or_insert(wanted);
        pedals.move_to(wanted, own_wheels);
        // The engine feels the speed of the wheels that it turns, not that of the car.
        let [.., left, right] = speeds;
        let speed = (left + right) * 0.5;
        let fade = |top: f32| (1.0 - (speed / top) * (speed / top)).max(0.0);
        let force = if pedals.throttle > 0.0 {
            engine.drive_force_n * fade(engine.top_speed_mps)
        } else {
            engine.reverse_force_n * fade(engine.top_reverse_speed_mps)
        };
        std::array::from_fn(|i| {
            let (pedal, hand) = if is_front(i) {
                (brakes.front_impulse_ns_per_step, 0.0)
            } else {
                (brakes.rear_impulse_ns_per_step, pedals.handbrake)
            };
            let drive = if is_front(i) {
                0.0
            } else {
                // The handbrake opens the clutch.
                force * pedals.throttle * (1.0 - hand) * 0.5 * demand.power * DT
            };
            // The engine makes up for what its wheels lose by rolling and scrubbing.
            let loses = if is_front(i) {
                1.0
            } else {
                1.0 - pedals.throttle.abs()
            };
            let brake = (pedals.brake * pedal)
                .max(hand * own_wheels.handbrake_impulse_ns_per_step)
                .max(brakes.coast_impulse_ns_per_step * loses);
            Torques {
                drive,
                brake: brake + demand.scrub[i] * loses,
            }
        })
    }

    /// Applies the forces of all wheels for one step, writes what the wheels found to
    /// `wheels` and returns the pushes of the bump stops (N s). `mountings` are the upper
    /// ends of the suspension in the car frame.
    pub(super) fn update(
        &mut self,
        world: &mut PhysicsWorld,
        chassis: RigidBodyHandle,
        mountings: &[Vec3; WHEEL_COUNT],
        demand: &Demand,
        params: &CarParams,
        wheels: &mut [WheelState; WHEEL_COUNT],
    ) -> [f32; WHEEL_COUNT] {
        find_ground(
            world,
            chassis,
            mountings,
            &demand.steering,
            &params.suspension,
            wheels,
        );
        let gravity = world.gravity;
        let substeps = world.integration_parameters.num_solver_iterations.max(1) as f32;
        let body = &mut world.bodies[chassis];
        if std::mem::take(&mut self.roll_along) {
            for wheel in wheels.iter_mut() {
                wheel.spin = ground_speed(body, wheel) / WHEEL_RADIUS;
            }
        }
        let speeds = wheels.each_ref().map(|wheel| wheel.spin * WHEEL_RADIUS);

        // All springs see the body as it comes into the step.
        let mut loads: [f32; WHEEL_COUNT] =
            std::array::from_fn(|i| spring(body, &wheels[i], &params.suspension) * DT);
        for (wheel, &load) in wheels.iter().zip(&loads) {
            if load > 0.0 {
                body.apply_impulse_at_point(wheel.normal * load, wheel.contact, false);
            }
        }
        // Before the tyres: what a stop bears is part of the load on its tyre.
        let mut stops = BumpStops::find(body, wheels, gravity, &params.suspension);
        stops.push(body);
        for (load, stop) in loads.iter_mut().zip(stops.impulses()) {
            *load += stop;
        }

        // The solver adds the gravity in equal parts, one before each of its substeps, so
        // while the body moves through the step it has this share of it on average. With the
        // whole of it, a parked car would creep up a slope.
        let mean_gravity = gravity * (DT * (substeps + 1.0) / (2.0 * substeps));
        let mut spinning = Spinning {
            speeds,
            mass: params.own_wheels.inertia_kgm2 / (WHEEL_RADIUS * WHEEL_RADIUS),
            torques: self.torques(demand, &speeds, params),
            differential: params.own_wheels.differential_impulse_ns_per_step,
        };
        tyre::apply(
            body,
            wheels,
            &loads,
            mean_gravity,
            params,
            &mut self.tyres,
            &mut spinning,
        );
        // And once more after them: they tilt the body.
        stops.push(body);
        for (wheel, speed) in wheels.iter_mut().zip(spinning.speeds) {
            wheel.spin = speed / WHEEL_RADIUS;
            wheel.rotation += wheel.spin * DT;
        }
        stops.impulses()
    }
}

/// How far a tyre reaches from its hub along the suspension, which points `down`, to a
/// ground with `normal`. A wheel is a round disc across its `axle`: with the nose of the car
/// down, the ground under the hub is nearer than the ground along the suspension, so the
/// reach is longer than the radius. A car that only rolls tilts the disc as a whole, which
/// leaves the reach as it is.
pub(super) fn radius(normal: Vector, down: Vector, axle: Vector) -> f32 {
    let facing = -normal.dot(down);
    // Also where a ray that starts inside something has no normal.
    if facing <= 0.0 {
        return WHEEL_RADIUS;
    }
    let along = normal.dot(axle);
    let in_disc = (1.0 - along * along).max(0.0).sqrt();
    (WHEEL_RADIUS * in_disc / facing).min(MAX_RADIUS)
}

/// Unit vector along the axle of a wheel turned by `steering`, to the right of a car body
/// turned by `car`.
pub(super) fn axle(car: Rotation, steering: f32) -> Vector {
    car * to_vector(Quat::from_rotation_y(steering) * Vec3::Z)
}

/// Casts the ray of each wheel from its mounting down to the lowest point that the tyre can
/// reach.
fn find_ground(
    world: &PhysicsWorld,
    chassis: RigidBodyHandle,
    mountings: &[Vec3; WHEEL_COUNT],
    steering: &[f32; WHEEL_COUNT],
    suspension: &SuspensionParams,
    wheels: &mut [WheelState; WHEEL_COUNT],
) {
    let queries = world.broad_phase.as_query_pipeline(
        world.narrow_phase.query_dispatcher(),
        &world.bodies,
        &world.colliders,
        // The wheels stand on the scene only: not on the car or on fallen parts.
        QueryFilter::only_fixed(),
    );
    let car = *world.bodies[chassis].position();
    let down = car.rotation * -Vector::Y;
    let longest = suspension.rest_length_m;
    let shortest = suspension.rest_length_m - suspension.travel_m;
    for ((wheel, &mounting), &steering) in wheels.iter_mut().zip(mountings).zip(steering) {
        let start = car * to_vector(mounting);
        let ray = Ray::new(start, down);
        let axle = axle(car.rotation, steering);
        // The ground that the tyre reaches: how far away, its normal, the reach.
        let ground = queries
            .cast_ray_and_get_normal(&ray, longest + MAX_RADIUS, true)
            .map(|(_, hit)| {
                let distance = hit.time_of_impact;
                // A ray that starts inside something has no normal.
                let normal = if distance > 0.0 { hit.normal } else { -down };
                (distance, normal, radius(normal, down, axle))
            })
            .filter(|&(distance, _, radius)| distance <= longest + radius);
        wheel.on_ground = ground.is_some();
        let (distance, normal, radius) =
            ground.unwrap_or((longest + WHEEL_RADIUS, -down, WHEEL_RADIUS));
        wheel.mounting = start;
        wheel.down = down;
        wheel.contact = start + down * distance;
        wheel.normal = normal;
        wheel.radius = radius;
        wheel.length = (distance - radius).max(shortest);
        wheel.steering = steering;
        wheel.axle = axle;
    }
}

/// Push of the spring and damper of a wheel across the ground (N).
fn spring(body: &RigidBody, wheel: &WheelState, suspension: &SuspensionParams) -> f32 {
    if !wheel.on_ground {
        return 0.0;
    }
    let facing = -wheel.normal.dot(wheel.down);
    let rising = body.velocity_at_point(wheel.contact).dot(wheel.normal);
    let (steepness, speed) = if facing > MIN_FACING {
        (1.0 / facing, rising / facing)
    } else {
        (1.0 / MIN_FACING, 0.0)
    };
    let damping = if speed < 0.0 {
        suspension.damping_compression_per_s
    } else {
        suspension.damping_relaxation_per_s
    };
    let compression = suspension.rest_length_m - wheel.length;
    let push = suspension.stiffness_per_s2 * compression * steepness - damping * speed;
    (push * body.mass()).clamp(0.0, suspension.max_force_n)
}

/// How fast the ground goes by under a wheel, along it (m/s).
fn ground_speed(body: &RigidBody, wheel: &WheelState) -> f32 {
    let forward = wheel.normal.cross(wheel.axle).normalize_or_zero();
    body.velocity_at_point(wheel.contact).dot(forward)
}

#[cfg(test)]
mod tests {
    use std::f32::consts::PI;

    use super::*;
    use crate::car::{CAR_REST_HEIGHT, CarSim, ObstacleKind, Pose};
    use crate::car_params::WheelModel;
    use crate::car_type::CarType;
    use crate::editor::Launch;
    use crate::vehicle::CarInput;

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
    const LEFT: CarInput = CarInput { left: true, ..NONE };
    const HANDBRAKE: CarInput = CarInput {
        handbrake: true,
        ..NONE
    };

    const BRAKE: CarInput = CarInput {
        reverse: true,
        ..NONE
    };
    /// Both pedals: the brake at any speed.
    const BOTH: CarInput = CarInput {
        throttle: true,
        reverse: true,
        ..NONE
    };

    fn params(car_type: CarType, wheel_model: WheelModel) -> CarParams {
        let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets");
        let file = std::path::Path::new(file).join(car_type.data_file());
        CarParams {
            wheel_model,
            ..CarParams::load(&file).expect("loads")
        }
    }

    fn scene(car_type: CarType, pose: Pose, obstacles: &[(ObstacleKind, Pose)]) -> CarSim {
        let mut sim = CarSim::new();
        sim.set_kit(car_type, None, params(car_type, WheelModel::Own));
        let obstacles: Vec<_> = (1..)
            .zip(obstacles)
            .map(|(number, &(kind, pose))| (kind, number, pose))
            .collect();
        sim.load(vec![(car_type, 1, pose, Launch::default())], 0, obstacles);
        assert_eq!(sim.params().wheel_model, WheelModel::Own);
        sim
    }

    /// A car settled on open ground, facing -x with some 150 m before it.
    fn in_the_open(car_type: CarType) -> CarSim {
        let pose = Pose {
            position: Vec3::new(60.0, CAR_REST_HEIGHT, 0.0),
            rotation: Quat::from_rotation_y(PI),
        };
        let mut sim = scene(car_type, pose, &[]);
        run(&mut sim, NONE, 90);
        sim
    }

    fn run(sim: &mut CarSim, input: CarInput, steps: u32) {
        for _ in 0..steps {
            sim.step(input);
        }
    }

    fn launch(sim: &mut CarSim, kmh: f32) {
        let ahead = sim.car_pose().rotation * Vec3::X;
        sim.launch(ahead * (kmh / 3.6));
    }

    /// Forwards, up and to the right.
    fn own_velocity(sim: &CarSim) -> Vec3 {
        sim.car_pose().rotation.inverse() * sim.car_velocity().0
    }

    /// Between where the car points and where it goes (degrees).
    fn slip(sim: &CarSim) -> f32 {
        let velocity = own_velocity(sim);
        velocity.z.atan2(velocity.x).to_degrees().abs()
    }

    fn yaw_rate(sim: &CarSim) -> f32 {
        sim.car_velocity().1.y
    }

    /// The gravity at the end of a step is not a motion (see `OwnWheels::update`), so
    /// places are compared.
    #[test]
    fn a_car_held_by_its_brakes_does_not_creep_down_a_slope() {
        let degrees = 15.0_f32;
        for car_type in CarType::ALL {
            // Nose up, nose down and across.
            for heading in [0.0, 180.0, 90.0_f32] {
                let tilt = Quat::from_rotation_z(degrees.to_radians());
                let ramp = Pose {
                    position: Vec3::new(40.0, 2.5 * degrees.to_radians().sin() + 0.03, 0.0),
                    rotation: tilt,
                };
                let on_top = Pose {
                    position: ramp.position + tilt * Vec3::Y * (CAR_REST_HEIGHT + 0.03),
                    rotation: tilt * Quat::from_rotation_y(heading.to_radians()),
                };
                for brake in [HANDBRAKE, BOTH] {
                    let mut sim = scene(car_type, on_top, &[(ObstacleKind::Ramp, ramp)]);
                    run(&mut sim, brake, 120);
                    assert_eq!(sim.drive_status().wheels_on_ground, 4, "{heading}");
                    let start = sim.car_pose();
                    run(&mut sim, brake, 300);
                    let moved = sim.car_pose().position.distance(start.position);
                    println!("{car_type:?} {heading}: {:.4} mm in 5 s", moved * 1000.0);
                    assert!(moved < 0.0005, "{car_type:?} {heading}: {moved} m in 5 s");
                }
            }
        }
    }

    #[test]
    fn a_car_stays_put_at_rest_and_is_calm_at_walking_speed() {
        for car_type in CarType::ALL {
            let mut sim = in_the_open(car_type);
            run(&mut sim, NONE, 300);
            let start = sim.car_pose().position;
            for _ in 0..600 {
                sim.step(NONE);
                assert!(sim.car_pose().position.distance(start) < 1e-4);
                assert!(sim.car_velocity().1.length() < 1e-3);
            }
            // Very slow, straight and turning: it rolls to a stop without a jerk, a swing
            // or going faster than it was.
            for kmh in [0.2, 1.0, 3.0] {
                for input in [NONE, LEFT, HANDBRAKE] {
                    launch(&mut sim, kmh);
                    let mut before = own_velocity(&sim);
                    for step in 0..400 {
                        sim.step(input);
                        let now = own_velocity(&sim);
                        let name = format!("{car_type:?} {kmh} km/h {input:?} step {step}");
                        assert!(now.x.abs() < kmh / 3.6 + 0.01, "{name}: {now}");
                        assert!(now.z.abs() < 0.25 * kmh / 3.6 + 0.01, "{name}: {now}");
                        // The rear tyres hold it with 7.5 m/s^2 at most.
                        assert!((now.x - before.x).abs() < 0.13, "{name}: {before} {now}");
                        before = now;
                    }
                    assert!(before.x.abs() < 0.01 && before.z.abs() < 0.01, "{before}");
                }
            }
        }
    }

    #[test]
    fn full_steering_alone_never_spins_the_car_and_the_turn_ends_softly() {
        for car_type in CarType::ALL {
            for kmh in [20.0, 40.0, 60.0, 80.0, 100.0, 120.0] {
                for pedal in [NONE, THROTTLE] {
                    let mut sim = in_the_open(car_type);
                    launch(&mut sim, kmh);
                    for step in 0..180 {
                        sim.step(CarInput {
                            left: true,
                            ..pedal
                        });
                        let slip = slip(&sim);
                        // At walking speed the rear follows a tight circle: that is no slide.
                        assert!(slip < 18.0, "{car_type:?} {kmh} {pedal:?} {step}: {slip}");
                        assert!((sim.car_pose().rotation * Vec3::Y).y > 0.95);
                    }
                }
            }
            for kmh in [50.0, 80.0, 110.0] {
                let mut sim = in_the_open(car_type);
                launch(&mut sim, kmh);
                run(&mut sim, LEFT, 90);
                assert!(yaw_rate(&sim) > 0.2);
                let steps = (0..60).take_while(|_| {
                    sim.step(NONE);
                    yaw_rate(&sim).abs() > 0.05
                });
                let time = (steps.count() + 1) as f32 * DT;
                println!("{car_type:?} {kmh} km/h: straight after {time:.2} s");
                assert!((0.15..0.45).contains(&time), "{car_type:?} {kmh}: {time}");
            }
        }
    }

    #[test]
    fn quick_steering_both_ways_does_not_roll_the_car_over() {
        for car_type in CarType::ALL {
            for kmh in [50.0, 90.0, 130.0] {
                for steps in [15, 30, 45] {
                    let mut sim = in_the_open(car_type);
                    launch(&mut sim, kmh);
                    for step in 0..200 {
                        let left = (step / steps) % 2 == 0;
                        sim.step(CarInput {
                            left,
                            right: !left,
                            ..NONE
                        });
                        let up = (sim.car_pose().rotation * Vec3::Y).y;
                        assert!(up > 0.93, "{car_type:?} {kmh} {steps}: {up}");
                    }
                }
            }
        }
    }

    /// A slide begun with the handbrake at 60 km/h is caught by a driver who has only the
    /// keys and steers where the car is going. The longer pull is 0.8 s.
    #[test]
    fn a_slide_can_be_caught_from_the_keyboard() {
        for car_type in CarType::ALL {
            for held in [30, 48] {
                let mut sim = in_the_open(car_type);
                launch(&mut sim, 60.0);
                let provoke = CarInput {
                    left: true,
                    ..HANDBRAKE
                };
                run(&mut sim, provoke, held);
                let (mut most, mut straight) = (0.0_f32, 0);
                for _ in 0..200 {
                    let velocity = own_velocity(&sim);
                    let wanted = -velocity.z / velocity.x.abs().max(1.0) - 0.15 * yaw_rate(&sim);
                    sim.step(CarInput {
                        left: wanted > 0.03,
                        right: wanted < -0.03,
                        ..NONE
                    });
                    most = most.max(slip(&sim));
                    let calm = slip(&sim) < 3.0 && yaw_rate(&sim).abs() < 0.1;
                    straight = if calm { straight + 1 } else { 0 };
                }
                let kmh = own_velocity(&sim).x * 3.6;
                println!("{car_type:?} {held} steps: {most:.0} degrees, then {kmh:.0} km/h");
                assert!(most > 10.0 && most < 60.0, "{car_type:?} {held}: {most}");
                assert!(straight > 30 && kmh > 5.0, "{straight} {kmh}");
            }
        }
    }

    /// How far each wheel turns in the next step (rad), forwards positive.
    fn turned(sim: &mut CarSim, input: CarInput) -> [f32; WHEEL_COUNT] {
        let turns = |sim: &CarSim| {
            let hubs = sim.hub_poses();
            let wheels = sim.wheel_poses();
            std::array::from_fn(|i| hubs[i].rotation.inverse() * wheels[i].rotation)
        };
        let before: [Quat; WHEEL_COUNT] = turns(sim);
        sim.step(input);
        let after: [Quat; WHEEL_COUNT] = turns(sim);
        std::array::from_fn(|i| {
            let turn = before[i].inverse() * after[i];
            let angle = -2.0 * turn.z.atan2(turn.w);
            (angle + PI).rem_euclid(2.0 * PI) - PI
        })
    }

    #[test]
    fn the_handbrake_locks_the_rear_wheels_until_it_is_let_go() {
        for car_type in CarType::ALL {
            let mut sim = in_the_open(car_type);
            launch(&mut sim, 50.0);
            run(&mut sim, NONE, 10);
            assert!(sim.drive_status().tyre_slide_speed < 0.1);
            for step in 0..60 {
                let turned = turned(&mut sim, HANDBRAKE);
                let rolling = own_velocity(&sim).x * DT / WHEEL_RADIUS;
                for i in 0..WHEEL_COUNT {
                    if i < 2 {
                        assert!((turned[i] / rolling - 1.0).abs() < 0.1, "{turned:?}");
                    } else if step >= 12 {
                        assert!(turned[i].abs() < 1e-4, "{car_type:?} {step}: {turned:?}");
                    }
                }
            }
            // It squeals at the speed of the car.
            let speed = own_velocity(&sim).x;
            let slide = sim.drive_status().tyre_slide_speed;
            assert!(speed > 5.0 && (slide / speed - 1.0).abs() < 0.05, "{slide}");
            run(&mut sim, NONE, 15);
            let turned = turned(&mut sim, NONE);
            let rolling = own_velocity(&sim).x * DT / WHEEL_RADIUS;
            assert!((turned[2] / rolling - 1.0).abs() < 0.05, "{turned:?}");
            assert!(sim.drive_status().tyre_slide_speed < 0.1);
        }
    }

    /// The shipped brakes stay below the grip, stronger ones lock the front wheels.
    #[test]
    fn the_foot_brake_locks_a_wheel_only_if_it_is_too_strong() {
        for (strength, locks) in [(1.0, false), (3.0, true)] {
            let mut sim = in_the_open(CarType::Sedan);
            let mut params = params(CarType::Sedan, WheelModel::Own);
            params.brakes.front_impulse_ns_per_step *= strength;
            sim.set_params(params);
            launch(&mut sim, 80.0);
            run(&mut sim, BRAKE, 40);
            let turned = turned(&mut sim, BRAKE);
            let rolling = own_velocity(&sim).x * DT / WHEEL_RADIUS;
            if locks {
                assert_eq!(turned[0], 0.0);
            } else {
                assert!(turned[0] > 0.9 * rolling && turned[2] > 0.9 * rolling);
            }
            assert_eq!(sim.drive_status().tyre_slide_speed > 5.0, locks);
        }
    }

    /// Steering, accelerating and braking on dry ground does not make the tyres squeal
    /// (the sound starts at 1.5 m/s).
    #[test]
    fn normal_driving_is_silent() {
        for car_type in CarType::ALL {
            let mut sim = in_the_open(car_type);
            let mut loudest = 0.0_f32;
            for (input, steps) in [(THROTTLE, 240), (LEFT, 60), (NONE, 60), (BRAKE, 90)] {
                for _ in 0..steps {
                    sim.step(input);
                    loudest = loudest.max(sim.drive_status().tyre_slide_speed);
                }
            }
            println!("{car_type:?}: {loudest:.2} m/s");
            assert!(loudest < 1.0, "{car_type:?}: {loudest}");
        }
    }

    #[test]
    fn pedals_take_time_to_go_down_and_up() {
        let wheels = CarParams::default().own_wheels;
        let demand = |pedal, handbrake| Demand {
            pedal,
            handbrake,
            steering: [0.0; WHEEL_COUNT],
            power: 1.0,
            scrub: [0.0; WHEEL_COUNT],
        };
        let count = |pedals: &mut Pedals, demand: Demand| {
            let wanted = Pedals::wanted(&demand);
            let mut steps = 0;
            while (pedals.throttle, pedals.brake, pedals.handbrake)
                != (wanted.throttle, wanted.brake, wanted.handbrake)
            {
                pedals.move_to(wanted, &wheels);
                steps += 1;
                assert!(steps < 60);
            }
            steps
        };
        let mut pedals = Pedals::default();
        // 0.15 s down, 0.1 s up, from one side to the other both of it.
        assert_eq!(count(&mut pedals, demand(Pedal::Forwards, false)), 9);
        assert_eq!(count(&mut pedals, demand(Pedal::None, false)), 6);
        assert_eq!(count(&mut pedals, demand(Pedal::Brake, true)), 9);
        assert_eq!(count(&mut pedals, demand(Pedal::Forwards, false)), 9);
        let turn = count(&mut pedals, demand(Pedal::Backwards, false));
        assert!((15..=16).contains(&turn), "{turn}");
        // At once with times of 0.
        let at_once = OwnWheelParams {
            pedal_build_up_s: 0.0,
            pedal_release_s: 0.0,
            ..wheels
        };
        let wanted = Pedals::wanted(&demand(Pedal::Brake, true));
        pedals.move_to(wanted, &at_once);
        assert_eq!((pedals.throttle, pedals.brake), (0.0, 1.0));
    }

    /// The car stops, moves back by no more than springs and tyres give (5 cm of it is the
    /// body rocking on its springs, as with the library), and stands.
    #[test]
    fn braking_ends_in_a_calm_stop() {
        for car_type in CarType::ALL {
            for input in [HANDBRAKE, BOTH] {
                for kmh in [5.0, 50.0] {
                    let mut sim = in_the_open(car_type);
                    launch(&mut sim, kmh);
                    let (mut steps, mut fastest_back) = (0, 0.0_f32);
                    let (mut furthest, start) = (0.0_f32, sim.car_pose().position);
                    let way = |sim: &CarSim| sim.car_pose().position.distance(start);
                    while steps < 360 {
                        sim.step(input);
                        steps += 1;
                        fastest_back = fastest_back.max(-own_velocity(&sim).x);
                        furthest = furthest.max(way(&sim));
                    }
                    let back = furthest - way(&sim);
                    let name = format!("{car_type:?} {input:?} {kmh}: {fastest_back} {back}");
                    println!("{name}");
                    assert!(fastest_back < 0.2 && back < 0.07, "{name}");
                    let stand = sim.car_pose().position;
                    run(&mut sim, input, 120);
                    assert!(sim.car_pose().position.distance(stand) < 1e-4, "{name}");
                }
            }
        }
    }

    /// With the nose down the tyres reach the ground as round things.
    #[test]
    fn a_landing_on_the_nose_leaves_the_tyres_on_the_ground() {
        let tilt = Quat::from_rotation_y(PI) * Quat::from_rotation_z(15.0_f32.to_radians());
        let ramp = Pose {
            position: Vec3::new(55.0, 2.5 * 15.0_f32.to_radians().sin() + 0.03, 0.0),
            rotation: tilt,
        };
        let start = Pose {
            position: Vec3::new(70.0, CAR_REST_HEIGHT, 0.0),
            rotation: Quat::from_rotation_y(PI),
        };
        for car_type in CarType::ALL {
            for kmh in [35.0, 40.0, 50.0, 60.0, 70.0] {
                let mut sim = scene(car_type, start, &[(ObstacleKind::Ramp, ramp)]);
                run(&mut sim, NONE, 60);
                launch(&mut sim, kmh);
                let mut deepest = 0.0_f32;
                for _ in 0..240 {
                    sim.step(NONE);
                    if sim.car_pose().position.x < 50.0 {
                        for hub in sim.hub_poses() {
                            deepest = deepest.max(WHEEL_RADIUS - hub.position.y);
                        }
                    }
                }
                assert!(deepest < 0.022, "{car_type:?} {kmh}: {deepest}");
            }
        }
    }

    #[test]
    fn a_tyre_reaches_further_only_when_the_car_tilts_along_its_wheels() {
        let up = Vector::Y;
        for steering in [0.0, 0.5] {
            for angle in [0.0_f32, 0.2, 0.5, -0.5] {
                let reach = |car: Quat| {
                    let car = Rotation::from_xyzw(car.x, car.y, car.z, car.w);
                    radius(up, car * -up, axle(car, steering))
                };
                // About the wheel's axle, wherever it is steered to, and across it.
                let axis = Quat::from_rotation_y(steering) * Vec3::Z;
                let nose_down = reach(Quat::from_axis_angle(axis, -angle));
                assert!((nose_down - WHEEL_RADIUS / angle.cos()).abs() < 1e-6);
                let across = Quat::from_rotation_y(steering) * Vec3::X;
                let rolled = reach(Quat::from_axis_angle(across, angle));
                assert!((rolled - WHEEL_RADIUS).abs() < 1e-6, "{rolled}");
            }
        }
        assert_eq!(radius(Vector::ZERO, -up, Vector::Z), WHEEL_RADIUS);
        assert_eq!(
            radius(-Vector::X, (Vector::X - up).normalize(), Vector::Z),
            MAX_RADIUS
        );
    }

    #[test]
    fn changing_the_model_while_driving_goes_on_without_a_jump() {
        for (from, to) in [
            (WheelModel::Library, WheelModel::Own),
            (WheelModel::Own, WheelModel::Library),
        ] {
            let turn = CarInput {
                left: true,
                ..THROTTLE
            };
            let [mut sim, mut always] = [from, to].map(|model| {
                let mut sim = in_the_open(CarType::Sedan);
                sim.set_params(params(CarType::Sedan, model));
                launch(&mut sim, 50.0);
                run(&mut sim, turn, 60);
                sim
            });
            let (wheels, hubs) = (sim.wheel_poses(), sim.hub_poses());
            let (pose, motion) = (sim.car_pose(), sim.car_velocity());
            sim.set_params(params(CarType::Sedan, to));
            assert_eq!(sim.params().wheel_model, to);
            assert_eq!((sim.wheel_poses(), sim.hub_poses()), (wheels, hubs));
            assert_eq!((sim.car_pose(), sim.car_velocity()), (pose, motion));
            let mut before = motion.0;
            for step in 0..60 {
                sim.step(turn);
                let (now, _) = sim.car_velocity();
                // No harder than the tyres can push.
                let change = (now - before).length() / DT;
                assert!(change < 16.0, "{from:?} to {to:?}, {step}: {change} m/s^2");
                before = now;
                assert!((sim.car_pose().position.y - CAR_REST_HEIGHT).abs() < 0.04);
            }
            // It now turns like a car that had the new model all along (the models themselves
            // differ by more than this under full throttle).
            run(&mut always, turn, 60);
            let (now, expected) = (yaw_rate(&sim), yaw_rate(&always));
            assert!((now / expected - 1.0).abs() < 0.02, "{now} {expected}");
            assert_eq!(sim.drive_status().wheels_on_ground, 4);
        }
    }
}
