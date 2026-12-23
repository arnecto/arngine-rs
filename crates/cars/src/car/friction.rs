//! Friction where a body gives way (spec section 3.12, "Friction while crushing").
//!
//! The solver rubs a car against what it touches by up to the coefficient of friction times
//! the whole push. Where the structure does not bear that push, a part of it is handed back
//! to the car, and the friction that this part bore has to go with it, or a car that slides
//! along a wall while it crushes stops as if it were nailed to it.
//!
//! The physics library does not report the friction it applied, so it is read from the
//! momentum that the car has gained besides the pushes.

use glam::{Mat3, Vec3};

use super::Contact;

/// Works out the friction at each of the `contacts` (all that the car has) in the last
/// physics step. `gained` is the momentum (N s) that the step gave the car by them. To be
/// called before anything of the pushes is handed back.
///
/// With several contacts only the sum of their friction is known. It is shared out as if
/// the car slid the same way at all of them: each takes the part across its own push, by
/// its push and its coefficient.
pub(super) fn share_out(contacts: &mut [Contact], gained: Vec3) {
    let rubbed = contacts
        .iter()
        .fold(gained, |sum, c| sum + c.normal * c.impulse);
    let across = |c: &Contact| {
        let n = c.normal;
        (Mat3::IDENTITY - Mat3::from_cols(n * n.x, n * n.y, n * n.z)) * (c.grip * c.impulse)
    };
    let all = contacts.iter().fold(Mat3::ZERO, |sum, c| sum + across(c));
    let bears: f32 = contacts.iter().map(|c| c.grip * c.impulse).sum();
    // One push alone takes nothing along itself; the small part keeps that solvable.
    let slide = if bears > 0.0 {
        (all + Mat3::IDENTITY * (bears * 1e-4)).inverse() * rubbed
    } else {
        Vec3::ZERO
    };
    for c in contacts {
        c.friction = across(c) * slide;
    }
}

/// The part (N s) of the friction at `contact` that is more than it can bear once only the
/// share `stays` of its push is left.
pub(super) fn excess(contact: &Contact, stays: f32) -> Vec3 {
    let most = contact.grip * contact.impulse * stays;
    let friction = contact.friction;
    friction - friction.clamp_length_max(most)
}

/// How much (N s) of the push along `normal`, the direction of all pushes of an obstacle
/// together, the friction at `contact` cancelled by driving the car on into the obstacle.
///
/// That happens where a car is wedged round a narrow obstacle: the solver pushes it out, and
/// the friction on both sides of the wedge holds it in. That part of the push never slowed
/// the car. Handed back with the rest it would make the car faster than it came.
pub(super) fn against_push(contact: &Contact, normal: Vec3) -> f32 {
    let along = contact.friction.dot(normal);
    // Friction is across its own push; with all pushes the same way the rest is rounding.
    if along > 0.01 * contact.friction.length() {
        along
    } else {
        0.0
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::sync::{Arc, OnceLock};

    use glam::{Quat, Vec3};

    use super::super::*;
    use crate::car_model::{self, CarModel};
    use crate::car_type::CarType;
    use crate::parts::PartState;
    use engine::module::base::GRAVITY;

    pub(in crate::car) const NONE: CarInput = CarInput {
        throttle: false,
        reverse: false,
        left: false,
        right: false,
        handbrake: false,
    };

    fn model(car_type: CarType) -> Arc<CarModel> {
        static MODELS: OnceLock<Vec<Arc<CarModel>>> = OnceLock::new();
        let models = MODELS.get_or_init(|| {
            let load = |t| car_model::load(&car_model::shipped_for(t), t).expect("loads");
            CarType::all().map(|t| Arc::new(load(t))).collect()
        });
        Arc::clone(&models[car_type.index()])
    }

    /// One car at `pose` that moves by `velocity`, and at most one obstacle, upright at the
    /// origin (the wall behind it, with its face at x = 0).
    fn start(car_type: CarType, kind: Option<ObstacleKind>, pose: Pose, velocity: Vec3) -> CarSim {
        let mut layout = Layout {
            obstacles: Default::default(),
            ..Layout::default()
        };
        layout.cars[0].car_type = car_type;
        layout.cars[0].pose = pose;
        let params = CarParams::default();
        let mut sim = CarSim::build(layout, velocity, Some(model(car_type)), params);
        if let Some(kind) = kind {
            let half = kind.half_extents();
            let x = if kind == ObstacleKind::Wall {
                -half.x
            } else {
                0.0
            };
            let at = Pose {
                position: Vec3::new(x, half.y, 0.0),
                rotation: Quat::IDENTITY,
            };
            assert!(sim.add_obstacle(kind, at).is_some());
        }
        sim
    }

    /// A car that drives (or slides, with its nose `yaw` degrees off its way) at `kmh` to
    /// the origin, on a way `angle` degrees off the x axis.
    pub(in crate::car) fn towards(
        car_type: CarType,
        kind: ObstacleKind,
        [angle, yaw]: [f32; 2],
        aside: f32,
        kmh: f32,
    ) -> CarSim {
        let way = Quat::from_rotation_y((180.0 + angle).to_radians());
        let pose = Pose {
            position: way * Vec3::new(-6.0, 0.0, aside) + Vec3::Y * CAR_REST_HEIGHT,
            rotation: way * Quat::from_rotation_y(yaw.to_radians()),
        };
        start(car_type, Some(kind), pose, way * Vec3::X * (kmh / 3.6))
    }

    /// A car rolled by `roll` degrees that falls from `height` m above its height at rest
    /// and moves at `speed` m/s along its length.
    fn thrown(car_type: CarType, roll: f32, height: f32, speed: f32) -> CarSim {
        let pose = Pose {
            position: Vec3::new(30.0, CAR_REST_HEIGHT + height, 0.0),
            rotation: Quat::from_rotation_x(roll.to_radians()),
        };
        start(car_type, None, pose, Vec3::NEG_X * speed)
    }

    /// How hard the last step rubbed the only thing that the car touched, over how hard it
    /// pushed in the end, and that push (N s). `None` where the car touched nothing, more
    /// than one thing, or one in different directions, so that the pushes cannot be told
    /// from friction.
    fn rubbing(sim: &CarSim) -> Option<(f32, f32)> {
        let car = &sim.system.cars[0];
        let mut pushing = car.contacts.iter().filter(|c| c.impulse > 0.0);
        let first = pushing.next()?;
        let same = |c: &Contact| match (c.other, first.other) {
            (Other::Box(a), Other::Box(b)) => a == b && c.normal.dot(first.normal) > 0.999,
            _ => false,
        };
        if !pushing.all(same) {
            return None;
        }
        // After the tyres and the air, which act before the physics step.
        let change = car.velocity(&sim.world.physics).0 - car.carry.linear + Vec3::Y * GRAVITY * DT;
        let felt = change * car.params.mass.mass_kg;
        let push = -felt.dot(first.normal);
        Some((
            felt.reject_from_normalized(first.normal).length() / push,
            push,
        ))
    }

    /// While the body gives way, it rubs by the push that is left and not by the whole of
    /// it. Before, friction reached 6.5 times the push that stayed, at a coefficient of 0.6.
    #[test]
    fn a_crushing_car_rubs_no_more_than_its_friction() {
        let wall =
            |car_type, angle, kmh| towards(car_type, ObstacleKind::Wall, [angle, 0.0], 0.0, kmh);
        let mut faults = Vec::new();
        for (name, mut sim) in [
            ("50 at 30 degrees", wall(CarType::SEDAN, 30.0, 50.0)),
            ("50 at 45 degrees", wall(CarType::SEDAN, 45.0, 50.0)),
            ("80 at -45 degrees", wall(CarType::SEDAN, -45.0, 80.0)),
            ("80 at 60 degrees", wall(CarType::CROSSOVER, 60.0, 80.0)),
            (
                "roof from 1 m at 10 m/s",
                thrown(CarType::SEDAN, 180.0, 1.0, 10.0),
            ),
            (
                "roof from 2 m at 20 m/s",
                thrown(CarType::CROSSOVER, 180.0, 2.0, 20.0),
            ),
            (
                "side from 1 m at 20 m/s",
                thrown(CarType::SEDAN, 90.0, 1.0, 20.0),
            ),
        ] {
            let mut slid = 0;
            for step in 0..180 {
                // Loose parts pull at the car by their hinges, which the measure takes for
                // friction or push.
                let parts = sim.detachable_parts();
                let loose = parts.iter().any(|p| p.state() == PartState::Loose);
                sim.step(NONE);
                let crushed = sim.system.cars[0].carry.crushed;
                let slack = if loose { 0.08 } else { 0.01 };
                if let Some((ratio, push)) = rubbing(&sim).filter(|r| crushed && r.1 > 500.0) {
                    println!("{name}, step {step}: {ratio:.3} of {push:.0} N s");
                    if ratio > FRICTION + slack {
                        faults.push(format!("{name}, step {step}: {ratio:.2} of {push:.0} N s"));
                    }
                    slid += usize::from(ratio > FRICTION - 0.01);
                }
            }
            // Neither has the friction gone: where the car slides it is all used.
            assert!(slid > 0, "{name}: never slid at the full friction");
        }
        assert!(faults.is_empty(), "{}", faults.join("\n"));
    }

    /// A nose wedged round a narrow obstacle is pushed out by the solver and held by the
    /// friction of its sides, so the push is far more than what slows the car. Handed back
    /// by its share it threw the car on: the first of these came at 8.3 m/s and reached 14.8.
    #[test]
    fn no_hit_makes_a_car_faster_than_it_came() {
        use ObstacleKind::{NarrowBarrier, Pillar, ThinPillar};
        let mut faults = Vec::new();
        for (car_type, kind, yaw, kmh) in [
            (CarType::CROSSOVER, NarrowBarrier, 0.0, 30.0),
            (CarType::CROSSOVER, NarrowBarrier, 180.0, 45.0),
            (CarType::CROSSOVER, NarrowBarrier, 180.0, 50.0),
            (CarType::SEDAN, NarrowBarrier, 180.0, 45.0),
            (CarType::SEDAN, Pillar, 0.0, 80.0),
            (CarType::CROSSOVER, ThinPillar, 0.0, 130.0),
        ] {
            let mut sim = towards(car_type, kind, [0.0, yaw], 0.0, kmh);
            let came = sim.car_velocity().0.length();
            let mut fastest = 0.0_f32;
            for _ in 0..240 {
                sim.step(NONE);
                fastest = fastest.max(sim.car_velocity().0.length());
            }
            assert!(sim.damage_version() > 0, "it did not hit");
            println!("{car_type:?} {kind:?} {yaw} {kmh}: {came:.2}, at most {fastest:.2} m/s");
            if fastest > came + 0.05 {
                faults.push(format!(
                    "{car_type:?} on {kind:?}, turned {yaw}, {kmh} km/h: {came:.2} to {fastest:.2} m/s"
                ));
            }
        }
        assert!(faults.is_empty(), "{}", faults.join("\n"));
    }
}
