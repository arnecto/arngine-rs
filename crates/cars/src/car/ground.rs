//! How cars and their loose parts behave on the flat ground, whose contacts the engine puts
//! right (`world`; spec section 3.12, "Ground contacts").

mod tests {
    use glam::Quat;
    use rapier3d::prelude::ColliderHandle;

    use super::super::*;
    use crate::car_type::CarType;
    use engine::module::base::GRAVITY;

    const NONE: CarInput = CarInput {
        throttle: false,
        reverse: false,
        left: false,
        right: false,
        handbrake: false,
    };

    /// One car alone on the ground, its centre `above` its height at rest, yawed and then
    /// rolled by degrees, moving along -x and turning about its length axis.
    fn thrown(
        car_type: CarType,
        [yaw, roll]: [f32; 2],
        above: f32,
        speed: f32,
        spin: f32,
    ) -> CarSim {
        let mut layout = Layout {
            obstacles: Default::default(),
            ..Layout::default()
        };
        layout.cars[0].car_type = car_type;
        let mut sim = CarSim::new();
        sim.set_layout(&layout);
        let rotation =
            Quat::from_rotation_y(yaw.to_radians()) * Quat::from_rotation_x(roll.to_radians());
        let body = &mut sim.world.physics.bodies[sim.system.cars[0].car];
        body.set_translation(to_rapier(Vec3::Y * (CAR_REST_HEIGHT + above)), true);
        body.set_rotation(to_rapier_rotation(rotation), true);
        body.set_linvel(to_rapier(Vec3::NEG_X * speed), true);
        body.set_angvel(to_rapier(rotation * Vec3::X * spin), true);
        sim
    }

    /// The least upward part of the directions in which the ground pushed in the last step.
    fn least_upright(sim: &CarSim, ground: ColliderHandle) -> f32 {
        sim.world
            .physics
            .contact_pairs_with(ground)
            .flat_map(|pair| {
                let up = if pair.collider1 == ground { 1.0 } else { -1.0 };
                let manifolds = pair.solver_manifolds().iter();
                manifolds
                    .filter(|m| !m.data.solver_contacts.is_empty())
                    .map(move |m| m.data.normal.y * up)
            })
            .fold(1.0, f32::min)
    }

    /// The library gave corners that just touched the ground a sideways direction in half
    /// of these runs: a car sliding on its roof at 105 km/h lost 21 m/s of 29 in one step.
    /// Flat ground can only push up and rub, by no more than the load on it times the
    /// friction, also in the steps in which the body gives way.
    #[test]
    fn flat_ground_does_not_stop_a_sliding_or_rolling_car_like_a_wall() {
        let mut faults = Vec::new();
        for yaw in [0.0, 30.0, 60.0, 90.0] {
            for roll in [0.0, 60.0, 90.0, 120.0, 180.0] {
                for speed in [10.0, 20.0, 35.0] {
                    for spin in [0.0, 3.0] {
                        let mut sim = thrown(CarType::SEDAN, [yaw, roll], 0.6, speed, spin);
                        let ground = sim.world.props()[0].collider();
                        let mass = sim.system.cars[0].params.mass.mass_kg;
                        let mut worst = (0.0, 0, Vec3::ZERO);
                        let mut upright = 1.0_f32;
                        for step in 0..180 {
                            sim.step(NONE);
                            // After the tyres and the air, which act before the physics step.
                            let before = sim.system.cars[0].carry.linear;
                            let change = (sim.car_velocity().0 - before) * mass;
                            let load = change.y + mass * GRAVITY * DT;
                            let most = FRICTION * load.max(0.0);
                            // Loose parts pull a little by their hinges.
                            let over = change.with_y(0.0).length() - 1.1 * most - 50.0;
                            if over > worst.0 {
                                worst = (over, step, change / mass);
                            }
                            upright = upright.min(least_upright(&sim, ground));
                        }
                        if worst.0 > 0.0 || upright < 0.9999 {
                            faults.push(format!(
                                "yaw {yaw}, roll {roll}, {speed} m/s, spin {spin}: least upright {upright:.2}, step {}: {:.2} m/s",
                                worst.1, worst.2
                            ));
                        }
                    }
                }
            }
        }
        assert!(
            faults.is_empty(),
            "{} runs:\n{}",
            faults.len(),
            faults.join("\n")
        );
    }

    /// A car that has come to rest on its roof or a side lies still: the contacts put right
    /// hold it as well as the library's own.
    #[test]
    fn a_car_on_its_roof_or_side_lies_still() {
        for car_type in CarType::all() {
            for roll in [90.0, -90.0, 180.0] {
                let mut sim = thrown(car_type, [20.0, roll], 0.4, 2.0, 0.0);
                for _ in 0..480 {
                    sim.step(NONE);
                }
                let name = format!("{} at {roll}", car_type.name());
                let before = sim.car_pose();
                assert!((before.rotation * Vec3::Y).y < 0.9, "{name}: on its wheels");
                for _ in 0..600 {
                    sim.step(NONE);
                }
                let now = sim.car_pose();
                assert!(
                    now.position.distance(before.position) < 0.01,
                    "{name}: moved"
                );
                assert!(
                    now.rotation.angle_between(before.rotation) < 0.01,
                    "{name}: turned"
                );
                assert!(sim.car_velocity().0.length() < 0.02, "{name}: moves");
            }
        }
    }

    /// The correction ends before the edge: a car that slides over it falls off.
    #[test]
    fn a_car_still_falls_off_the_edge_of_the_ground() {
        let mut sim = thrown(CarType::SEDAN, [0.0, 180.0], 0.0, 15.0, 0.0);
        let start = Vec3::new(5.0 - GROUND.half_extents.x, CAR_REST_HEIGHT, 0.0);
        let body = &mut sim.world.physics.bodies[sim.system.cars[0].car];
        body.set_translation(to_rapier(start), true);
        for _ in 0..180 {
            sim.step(NONE);
        }
        assert!(
            sim.car_pose().position.y < -3.0,
            "{}",
            sim.car_pose().position
        );
    }
}
