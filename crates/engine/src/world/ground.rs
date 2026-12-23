//! The contacts of bodies with the flat ground (spec section 3.12, "Ground contacts").
//!
//! The physics library finds the direction of a contact between two convex shapes by an
//! iteration (GJK) that ends with the vector between the two bodies, made a unit vector.
//! When a corner touches the ground at a distance of about 0.00001 m, that vector is
//! shorter than the rounding of the coordinates it is computed from: the ground is a box
//! 200 m wide, its corners are part of the sum, and `f32` numbers near 100 are 0.000008
//! apart. What comes out is a direction made of rounding errors. The library takes it for
//! the contact's, because it regards everything closer than about 0.1 % of the size of the
//! shapes (0.15 m here) as touching when the iteration stalls. The solver then stops the
//! body along that direction, which can be nearly level, as a wall would, or throws it up.
//!
//! The direction from the top of the ground is known, so it is put right here, in every
//! step and for every body. Props and moving bodies are 10 to 100 times smaller, and their
//! contacts are left as the library finds them.

use glam::Vec3;
use rapier3d::prelude::{
    ActiveHooks, ColliderHandle, ContactModificationContext, PhysicsHooks, PhysicsWorld,
    SolverContact,
};

use super::Prop;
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

/// Turns the contacts on the top face of the ground upright.
pub(super) struct UprightGround {
    collider: ColliderHandle,
    centre: Vec3,
    half_extents: Vec3,
}

impl UprightGround {
    pub(super) fn new(ground: &Prop) -> Self {
        Self {
            collider: ground.collider,
            centre: ground.pose.position,
            half_extents: ground.half_extents,
        }
    }
}

impl PhysicsHooks for UprightGround {
    fn modify_solver_contacts(&self, context: &mut ContactModificationContext) {
        // The direction of a contact is from the first collider to the second.
        let (ground_first, body) = if context.collider1 == self.collider {
            (true, context.collider2)
        } else if context.collider2 == self.collider {
            (false, context.collider1)
        } else {
            return;
        };
        let body = context.colliders.get(body);
        let Some(contact) = context.rigid_mut() else {
            return;
        };
        let inside = self.half_extents - EDGE_M;
        let on_top = contact.solver_contacts.iter().all(|c| {
            let at = from_rapier(if ground_first { c.anchor1 } else { c.anchor2 });
            let from_middle = at - self.centre;
            from_middle.x.abs() < inside.x && from_middle.z.abs() < inside.z && at.y > self.centre.y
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
        let top = self.centre.y + self.half_extents.y;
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
/// it found itself, before they were put right.
pub fn solved_at(contact: &SolverContact, body_first: bool, centre: Vec3) -> (Vec3, Vec3) {
    // The library keeps the side of a moving body from its centre of mass, and that of a
    // fixed one in the world.
    let (on_body, on_ground) = if body_first {
        (contact.anchor1, contact.anchor2)
    } else {
        (contact.anchor2, contact.anchor1)
    };
    (from_rapier(on_body) + centre, from_rapier(on_ground))
}
