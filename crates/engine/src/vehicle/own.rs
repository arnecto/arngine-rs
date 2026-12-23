//! The engine's own wheel model (`WheelModel::Own`, spec section 3.12, "Own tyre model"):
//! a ray cast per wheel, the same suspension and bump stops as with the library, and the
//! tyres of `tyre`.
//!
//! Portable maths: `+ - * /`, square roots and rotations by the engine's `glam` (feature
//! `libm`), in a fixed order, so every system gets the same bits.

use glam::{Quat, Vec3};
use rapier3d::prelude::{PhysicsWorld, QueryFilter, Ray, RigidBody, RigidBodyHandle, Vector};

use super::bump_stop::BumpStops;
use super::tyre::{self, TyreState};
use super::{WHEEL_COUNT, WHEEL_RADIUS, WheelCommand, WheelState, to_vector};
use crate::car_params::{CarParams, SuspensionParams};
use crate::sim::DT;

/// Smallest cosine between the ground's normal and the suspension that counts in full: on
/// steeper ground the spring does not push any harder.
const MIN_FACING: f32 = 0.1;
/// Share of its rolling speed that a wheel in the air keeps per step.
const SPIN_KEPT: f32 = 0.99;

/// What the model remembers from step to step besides `WheelState`.
#[derive(Default)]
pub(super) struct OwnWheels {
    tyres: [TyreState; WHEEL_COUNT],
}

impl OwnWheels {
    /// Applies the forces of all wheels for one step, writes what the wheels found to
    /// `wheels` and returns the pushes of the bump stops (N s). `mountings` are the upper
    /// ends of the suspension in the car frame.
    pub(super) fn update(
        &mut self,
        world: &mut PhysicsWorld,
        chassis: RigidBodyHandle,
        mountings: &[Vec3; WHEEL_COUNT],
        commands: &[WheelCommand; WHEEL_COUNT],
        params: &CarParams,
        wheels: &mut [WheelState; WHEEL_COUNT],
    ) -> [f32; WHEEL_COUNT] {
        find_ground(
            world,
            chassis,
            mountings,
            commands,
            &params.suspension,
            wheels,
        );
        let gravity = world.gravity;
        let substeps = world.integration_parameters.num_solver_iterations.max(1) as f32;
        let body = &mut world.bodies[chassis];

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
        tyre::apply(
            body,
            wheels,
            &loads,
            commands,
            mean_gravity,
            params,
            &mut self.tyres,
        );
        // And once more after them: they tilt the body.
        stops.push(body);
        for (wheel, command) in wheels.iter_mut().zip(commands) {
            roll(body, wheel, command.held);
        }
        stops.impulses()
    }
}

/// Casts the ray of each wheel from its mounting down to the lowest point that the tyre can
/// reach.
fn find_ground(
    world: &PhysicsWorld,
    chassis: RigidBodyHandle,
    mountings: &[Vec3; WHEEL_COUNT],
    commands: &[WheelCommand; WHEEL_COUNT],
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
    let reach = suspension.rest_length_m + WHEEL_RADIUS;
    let shortest = suspension.rest_length_m - suspension.travel_m;
    for ((wheel, &mounting), command) in wheels.iter_mut().zip(mountings).zip(commands) {
        let start = car * to_vector(mounting);
        let hit = queries.cast_ray_and_get_normal(&Ray::new(start, down), reach, true);
        let distance = hit.map_or(reach, |(_, hit)| hit.time_of_impact);
        wheel.on_ground = hit.is_some();
        wheel.mounting = start;
        wheel.down = down;
        wheel.contact = start + down * distance;
        // A ray that starts inside something has no normal.
        wheel.normal = match hit {
            Some((_, hit)) if hit.time_of_impact > 0.0 => hit.normal,
            _ => -down,
        };
        wheel.length = (distance - WHEEL_RADIUS).max(shortest);
        wheel.steering = command.steering;
        let axle = Quat::from_rotation_y(command.steering) * Vec3::Z;
        wheel.axle = car.rotation * to_vector(axle);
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

/// Turns a wheel for one step: over the ground as far as it goes, in the air on by itself,
/// and not at all while the handbrake holds it.
fn roll(body: &RigidBody, wheel: &mut WheelState, held: bool) {
    if held {
        wheel.rolled = 0.0;
    } else if wheel.on_ground {
        let forward = wheel.normal.cross(wheel.axle).normalize_or_zero();
        let speed = body.velocity_at_point(wheel.mounting).dot(forward);
        wheel.rolled = speed * DT / WHEEL_RADIUS;
    }
    wheel.rotation += wheel.rolled;
    if !wheel.on_ground {
        wheel.rolled *= SPIN_KEPT;
    }
}

#[cfg(test)]
mod tests {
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
            rotation: Quat::from_rotation_y(std::f32::consts::PI),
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
    fn a_car_held_by_its_handbrake_does_not_creep_down_a_slope() {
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
                let mut sim = scene(car_type, on_top, &[(ObstacleKind::Ramp, ramp)]);
                run(&mut sim, HANDBRAKE, 120);
                assert_eq!(sim.drive_status().wheels_on_ground, 4, "{heading}");
                let start = sim.car_pose();
                run(&mut sim, HANDBRAKE, 300);
                let moved = sim.car_pose().position.distance(start.position);
                println!("{car_type:?} {heading}: {:.4} mm in 5 s", moved * 1000.0);
                assert!(moved < 0.0005, "{car_type:?} {heading}: {moved} m in 5 s");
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
                        assert!((now.x - before.x).abs() < 0.12, "{name}: {before} {now}");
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
    /// keys and steers where the car is going.
    #[test]
    fn a_slide_can_be_caught_from_the_keyboard() {
        for car_type in CarType::ALL {
            for held in [30, 36] {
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
                assert!(straight > 30 && kmh > 10.0, "{straight} {kmh}");
            }
        }
    }

    #[test]
    fn a_wheel_held_by_the_handbrake_stands_still() {
        let mut sim = in_the_open(CarType::Sedan);
        launch(&mut sim, 50.0);
        run(&mut sim, NONE, 10);
        let turns = |sim: &CarSim| {
            let car = sim.car_pose().rotation.inverse();
            sim.wheel_poses().map(|wheel| car * wheel.rotation)
        };
        for _ in 0..30 {
            let before = turns(&sim);
            sim.step(HANDBRAKE);
            let after = turns(&sim);
            for i in 0..WHEEL_COUNT {
                let turned = before[i].angle_between(after[i]);
                assert_eq!(turned < 0.002, i >= 2, "wheel {i}: {turned}");
            }
        }
        // All of the grip is against the way it slides, so it holds no line.
        assert!(sim.drive_status().tyre_slide_speed > 5.0);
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
