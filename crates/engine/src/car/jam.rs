//! Cars that are jammed on an obstacle (spec section 3.12, "Jammed cars").
//!
//! A narrow obstacle that has crushed its way into a car can stand inside two of its
//! collision parts at once. They push the car in different directions, and no movement
//! satisfies both. The physics library takes an overlap back at up to 3 m/s, so it then
//! presses the car out sideways like a wet bar of soap, at 15 m/s and more. Nothing in the
//! hit has that speed to give.
//!
//! While an obstacle pushes a car in different directions, the overlap is therefore taken
//! back gently. The obstacle still stops every movement of the car into it. The library
//! has a softness only for the whole world, but it lets a hook change the overlap that a
//! contact is solved with. The hook is on only for obstacles that a car is jammed on: every
//! other contact, also with the ground, between cars and of loose parts, is solved exactly
//! as without this module.

use rapier3d::prelude::{
    ActiveHooks, ColliderHandle, ContactModificationContext, PhysicsHooks, PhysicsWorld,
};

use super::ground::UprightGround;
use super::{Car, Other};

/// Two pushes of one obstacle whose directions are further apart than this (cosine, about
/// 45 degrees) jam a car.
const APART: f32 = 0.7;
/// The part of the overlap with an obstacle that a jammed car is solved with: how fast it
/// is pushed out, compared with any other car.
const PUSH_OUT: f32 = 0.05;

/// A car (its index) that is jammed on an obstacle.
pub(super) struct Jam {
    car: usize,
    obstacle: ColliderHandle,
}

/// Finds the cars that the obstacles (`boxes` without the ground) jammed in the last step,
/// and makes the next one ask `Hooks` about the contacts of just those obstacles.
pub(super) fn find(
    jams: &mut Vec<Jam>,
    world: &mut PhysicsWorld,
    cars: &[Car],
    obstacles: impl Iterator<Item = (usize, ColliderHandle)>,
) {
    jams.clear();
    for (at, obstacle) in obstacles {
        let before = jams.len();
        for (car, body) in cars.iter().enumerate() {
            if is_jammed(body, at) {
                jams.push(Jam { car, obstacle });
            }
        }
        let hooks = if jams.len() > before {
            ActiveHooks::MODIFY_SOLVER_CONTACTS
        } else {
            ActiveHooks::empty()
        };
        // Only a change is written: the library looks again at every collider it lends out.
        let changed = world
            .colliders
            .get(obstacle)
            .is_some_and(|c| c.active_hooks() != hooks);
        if changed && let Some(collider) = world.colliders.get_mut(obstacle) {
            collider.set_active_hooks(hooks);
        }
    }
}

/// Whether the box `at` pushed `car` in different directions in the last step.
fn is_jammed(car: &Car, at: usize) -> bool {
    let pushes = || {
        car.contacts
            .iter()
            .filter(move |c| c.impulse > 0.0 && matches!(c.other, Other::Box(b) if b == at))
    };
    pushes().any(|a| pushes().any(|b| a.normal.dot(b.normal) < APART))
}

/// What the physics step asks about contacts: the ground's go to `UprightGround`, those of
/// jammed cars with their obstacles are made gentle.
pub(super) struct Hooks<'a> {
    pub(super) ground: UprightGround,
    pub(super) jams: &'a [Jam],
    /// The collision parts of all cars (collider, car, part).
    pub(super) hulls: &'a [(ColliderHandle, usize, usize)],
}

impl Hooks<'_> {
    /// Whether `body` is a part of a car that is jammed on `obstacle`.
    fn jammed(&self, obstacle: ColliderHandle, body: ColliderHandle) -> bool {
        self.jams.iter().any(|jam| {
            jam.obstacle == obstacle
                && self
                    .hulls
                    .iter()
                    .any(|&(hull, car, _)| hull == body && car == jam.car)
        })
    }
}

impl PhysicsHooks for Hooks<'_> {
    fn modify_solver_contacts(&self, context: &mut ContactModificationContext) {
        let (first, second) = (context.collider1, context.collider2);
        if !self.jammed(first, second) && !self.jammed(second, first) {
            self.ground.modify_solver_contacts(context);
            return;
        }
        let Some(contact) = context.rigid_mut() else {
            return;
        };
        for c in contact.solver_contacts.iter_mut() {
            if c.dist < 0.0 {
                c.dist *= PUSH_OUT;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use rapier3d::prelude::ActiveHooks;

    use super::super::friction::tests::{NONE, towards};
    use super::super::*;
    use crate::car_type::CarType::{Crossover, Sedan};

    /// Whether the physics step asks about the contacts of the only obstacle.
    fn is_hooked(sim: &CarSim) -> bool {
        let (_, obstacle) = sim.boxes[1];
        sim.world.colliders[obstacle].active_hooks() != ActiveHooks::empty()
    }

    /// A pole inside two hull parts at once used to throw the car out sideways after it had
    /// nearly stopped: these gained 12 to 30 m/s again.
    #[test]
    fn a_car_jammed_on_a_pole_is_not_thrown_out() {
        let mut faults = Vec::new();
        for (car_type, yaw, aside, kmh) in [
            (Crossover, 0.0, 0.2, 55.0),
            (Crossover, 0.0, 0.4, 115.0),
            (Crossover, 0.0, 0.0, 130.0),
            (Sedan, 0.0, 0.6, 115.0),
            (Sedan, 180.0, 0.4, 90.0),
            (Sedan, 180.0, 0.2, 120.0),
        ] {
            let name = format!("{car_type:?}, turned {yaw}, {aside} m aside, {kmh} km/h");
            let mut sim = towards(car_type, ObstacleKind::ThinPillar, [0.0, yaw], aside, kmh);
            let (mut slowest, mut regained) = (f32::MAX, 0.0_f32);
            let mut jammed = 0;
            for _ in 0..240 {
                sim.step(NONE);
                assert_eq!(is_hooked(&sim), !sim.jams.is_empty(), "{name}");
                jammed += usize::from(!sim.jams.is_empty());
                if sim.damage_version() > 0 {
                    let speed = sim.car_velocity().0.length();
                    slowest = slowest.min(speed);
                    regained = regained.max(speed - slowest);
                }
            }
            println!("{name}: regained {regained:.2} m/s, jammed for {jammed} steps");
            if regained > 6.0 || jammed == 0 {
                faults.push(format!("{name}: {regained:.2} m/s, {jammed} steps"));
            }
        }
        assert!(faults.is_empty(), "{}", faults.join("\n"));
    }

    /// A hit that pushes the car one way never gets to the hook, so the library solves it
    /// as it would without this module.
    #[test]
    fn a_hit_on_a_wall_is_left_alone() {
        for (car_type, angle, kmh) in [(Sedan, 0.0, 50.0), (Crossover, 30.0, 80.0)] {
            let mut sim = towards(car_type, ObstacleKind::Wall, [angle, 0.0], 0.0, kmh);
            for step in 0..180 {
                sim.step(NONE);
                assert!(
                    sim.jams.is_empty() && !is_hooked(&sim),
                    "{car_type:?} {step}"
                );
            }
            assert!(sim.damage_version() > 0, "it did not hit");
        }
    }
}
