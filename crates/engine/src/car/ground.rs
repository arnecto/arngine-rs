//! The contacts of car bodies and loose parts with the flat ground (spec section 3.12,
//! "Ground contacts").
//!
//! The physics library finds the direction of a contact between two convex shapes by an
//! iteration (GJK) that ends with the vector between the two bodies, made a unit vector.
//! When a corner touches the ground at a distance of about 0.00001 m, that vector is
//! shorter than the rounding of the coordinates it is computed from: the ground is a box
//! 200 m wide, its corners are part of the sum, and `f32` numbers near 100 are 0.000008
//! apart. What comes out is a direction made of rounding errors. The library takes it for
//! the contact's, because it regards everything closer than about 0.1 % of the size of the
//! shapes (0.15 m here) as touching when the iteration stalls. The solver then stops the
//! car along that direction, which can be nearly level, as a wall would, or throws it up.
//!
//! The direction from the top of the ground is known, so it is put right here, in every
//! step and for every body. Obstacles and other cars are 10 to 100 times smaller, and their
//! contacts are left as the library finds them.

use glam::Vec3;
use rapier3d::prelude::{
    ActiveHooks, ColliderHandle, ContactModificationContext, PhysicsHooks, PhysicsWorld,
    SolverContact,
};

use super::GROUND;
use crate::base::{from_rapier, to_rapier};

/// Nearer than this (m) to the edges of the ground a contact may push sideways, and is left
/// alone.
const EDGE_M: f32 = 1.0;
/// Below this upward part of its direction a contact is not only turned upright: its points
/// were chosen for the wrong faces.
const UP: f32 = 0.99;

/// Makes the physics step ask `UprightGround` about the contacts of the collider `ground`.
pub(super) fn watch(world: &mut PhysicsWorld, ground: ColliderHandle) {
    if let Some(collider) = world.colliders.get_mut(ground) {
        collider.set_active_hooks(ActiveHooks::MODIFY_SOLVER_CONTACTS);
    }
}

/// Turns the contacts on the top face of the ground (its collider) upright.
pub(super) struct UprightGround(pub(super) ColliderHandle);

impl PhysicsHooks for UprightGround {
    fn modify_solver_contacts(&self, context: &mut ContactModificationContext) {
        // The direction of a contact is from the first collider to the second.
        let (ground_first, body) = if context.collider1 == self.0 {
            (true, context.collider2)
        } else if context.collider2 == self.0 {
            (false, context.collider1)
        } else {
            return;
        };
        let body = context.colliders.get(body);
        let Some(contact) = context.rigid_mut() else {
            return;
        };
        let inside = GROUND.half_extents - EDGE_M;
        let on_top = contact.solver_contacts.iter().all(|c| {
            let at = from_rapier(if ground_first { c.anchor1 } else { c.anchor2 });
            at.x.abs() < inside.x && at.z.abs() < inside.z && at.y > GROUND.centre.y
        });
        if !on_top {
            return;
        }
        let up = if ground_first { Vec3::Y } else { Vec3::NEG_Y };
        let tilted = from_rapier(*contact.normal).dot(up) < UP;
        *contact.normal = to_rapier(up);
        // The body's lowest point touches first.
        let lowest = body.filter(|_| tilted).and_then(|body| {
            let shape = body.shape().as_support_map()?;
            Some(shape.support_point(body.position(), to_rapier(Vec3::NEG_Y)))
        });
        if let Some(lowest) = lowest {
            contact.solver_contacts.truncate(1);
            for c in contact.solver_contacts.iter_mut() {
                (c.anchor1, c.anchor2) = (lowest, lowest);
            }
        }
        // The point of the ground below the body's point, and how far apart they are.
        let top = GROUND.centre.y + GROUND.half_extents.y;
        for c in contact.solver_contacts.iter_mut() {
            let (on_ground, on_body) = if ground_first {
                (&mut c.anchor1, c.anchor2)
            } else {
                (&mut c.anchor2, c.anchor1)
            };
            *on_ground = on_body;
            on_ground.y = top;
            c.dist = on_body.y - top;
        }
    }
}

/// Where the solver took up the contact `contact` of a body with the ground: the point of
/// the body, in the frame of the body, whose centre of mass is at `centre` in it, and the
/// point of the ground in the world. The points that the library lists beside it are those
/// it found itself, before `UprightGround`.
pub(super) fn solved_at(contact: &SolverContact, body_first: bool, centre: Vec3) -> (Vec3, Vec3) {
    // The library keeps the side of a moving body from its centre of mass, and that of a
    // fixed one in the world.
    let (on_body, on_ground) = if body_first {
        (contact.anchor1, contact.anchor2)
    } else {
        (contact.anchor2, contact.anchor1)
    };
    (from_rapier(on_body) + centre, from_rapier(on_ground))
}

#[cfg(test)]
mod tests {
    use glam::Quat;
    use rapier3d::prelude::ColliderHandle;

    use super::super::*;
    use crate::car_type::CarType;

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
        let mut layout = Layout::default();
        layout.obstacles.clear();
        layout.cars[0].car_type = car_type;
        let mut sim = CarSim::new();
        sim.set_layout(&layout);
        let rotation =
            Quat::from_rotation_y(yaw.to_radians()) * Quat::from_rotation_x(roll.to_radians());
        let body = &mut sim.world.bodies[sim.cars[0].car];
        body.set_translation(to_rapier(Vec3::Y * (CAR_REST_HEIGHT + above)), true);
        body.set_rotation(to_rapier_rotation(rotation), true);
        body.set_linvel(to_rapier(Vec3::NEG_X * speed), true);
        body.set_angvel(to_rapier(rotation * Vec3::X * spin), true);
        sim
    }

    /// The least upward part of the directions in which the ground pushed in the last step.
    fn least_upright(sim: &CarSim, ground: ColliderHandle) -> f32 {
        sim.world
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
                        let mut sim = thrown(CarType::Sedan, [yaw, roll], 0.6, speed, spin);
                        let (_, ground) = sim.boxes[0];
                        let mass = sim.cars[0].params.mass.mass_kg;
                        let mut worst = (0.0, 0, Vec3::ZERO);
                        let mut upright = 1.0_f32;
                        for step in 0..180 {
                            sim.step(NONE);
                            // After the tyres and the air, which act before the physics step.
                            let before = sim.cars[0].carry.linear;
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
        for car_type in CarType::ALL {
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
        let mut sim = thrown(CarType::Sedan, [0.0, 180.0], 0.0, 15.0, 0.0);
        let start = Vec3::new(5.0 - GROUND.half_extents.x, CAR_REST_HEIGHT, 0.0);
        let body = &mut sim.world.bodies[sim.cars[0].car];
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
