//! Finds the impacts of the engine's models, still and movable, in the contacts that the
//! physics step leaves. It reads the world only: no events or hooks are switched on, so a run
//! is the same with and without it.
//!
//! An impact is a new touch of two colliders, one of them a model's, that close in at speed.
//! The pair must not have touched for a while, so resting and sliding contacts make none. A
//! hit between two things that are no models, such as a module's body and a wall or the
//! ground, is none of the engine's: the module has its own effects for those.

use glam::Vec3;
use rapier3d::prelude::{ColliderHandle, ContactManifold, ContactPair};

use super::library::MIN_SPEED;
use crate::base::from_rapier;
use crate::world::{ObjectId, World};

/// A pair that touches again after fewer steps without than this is the same touch.
const QUIET_STEPS: u64 = 10;
/// The most impacts of one step.
const MOST: usize = 16;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Impact {
    pub at: Vec3,
    /// From the thing that stood firmer towards the other side, of length 1.
    pub out: Vec3,
    /// The velocity of the side that struck, before the step.
    pub carry: Vec3,
    /// The closing speed (m/s).
    pub speed: f32,
    /// Whether it may make sparks: not where a module's body strikes a still model, as the
    /// module has its own effects there.
    pub sparks: bool,
    /// The objects of the two sides that are models.
    pub models: [Option<ObjectId>; 2],
}

/// What a collider is, to tell which pairs are the engine's.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Owner {
    /// A module's body or anything else.
    Other,
    /// The ground or a prop.
    Prop,
    Still(ObjectId),
    Loose(ObjectId),
}

impl Owner {
    fn model(self) -> Option<ObjectId> {
        match self {
            Self::Still(id) | Self::Loose(id) => Some(id),
            Self::Other | Self::Prop => None,
        }
    }
}

#[derive(Clone, Copy)]
struct Motion {
    centre: Vec3,
    linear: Vec3,
    angular: Vec3,
}

impl Motion {
    fn at(&self, point: Vec3) -> Vec3 {
        self.linear + self.angular.cross(point - self.centre)
    }
}

struct Touch {
    pair: (ColliderHandle, ColliderHandle),
    /// The step in which it was last seen to press.
    last: u64,
}

#[derive(Default)]
pub(super) struct Impacts {
    /// Whether `before_step` has looked at the world of this step.
    ready: bool,
    /// By the index of the collider.
    owners: Vec<Owner>,
    /// By the index of the body, before the step; `None` for what stands.
    motions: Vec<Option<Motion>>,
    touches: Vec<Touch>,
    found: Vec<Impact>,
}

impl Impacts {
    pub(super) fn clear(&mut self) {
        self.ready = false;
        self.touches.clear();
        self.found.clear();
    }

    pub(super) fn found(&self) -> &[Impact] {
        &self.found
    }

    pub(super) fn before_step(&mut self, world: &World) {
        self.ready = !(world.solids().is_empty() && world.loose().is_empty());
        if !self.ready {
            self.found.clear();
            return;
        }
        self.motions.clear();
        for (handle, body) in world.physics.bodies.iter() {
            if body.is_fixed() {
                continue;
            }
            let index = handle.into_raw_parts().0 as usize;
            if index >= self.motions.len() {
                self.motions.resize(index + 1, None);
            }
            self.motions[index] = Some(Motion {
                centre: from_rapier(body.center_of_mass()),
                linear: from_rapier(body.linvel()),
                angular: from_rapier(body.angvel()),
            });
        }
    }

    pub(super) fn after_step(&mut self, world: &World) -> &[Impact] {
        self.found.clear();
        if !self.ready {
            self.touches.clear();
            return &self.found;
        }
        self.sort_colliders(world);
        let tick = world.ticks();
        self.touches.retain(|t| tick - t.last <= QUIET_STEPS);
        for pair in world.physics.narrow_phase.contact_pairs() {
            let [a, b] = [pair.collider1, pair.collider2].map(|c| self.owner(c));
            if a.model().is_none() && b.model().is_none() {
                continue;
            }
            let Some(touch) = self.pressing(world, pair) else {
                continue;
            };
            let key = (pair.collider1, pair.collider2);
            match self.touches.iter_mut().find(|t| t.pair == key) {
                Some(known) => {
                    known.last = tick;
                    continue;
                }
                None => self.touches.push(Touch {
                    pair: key,
                    last: tick,
                }),
            }
            let [first, second] = touch.velocities;
            let speed = (first - second).dot(touch.normal);
            if speed < MIN_SPEED || self.found.len() >= MOST {
                continue;
            }
            // The side that moved less before the step is the one that was struck.
            let first_struck = first.length_squared() < second.length_squared();
            let (struck, striker, carry) = if first_struck {
                (a, b, second)
            } else {
                (b, a, first)
            };
            self.found.push(Impact {
                at: touch.at,
                // The normal points from the first to the second.
                out: if first_struck {
                    touch.normal
                } else {
                    -touch.normal
                },
                carry,
                speed,
                sparks: !(matches!(struck, Owner::Still(_)) && striker == Owner::Other),
                models: [a.model(), b.model()],
            });
        }
        &self.found
    }

    fn sort_colliders(&mut self, world: &World) {
        self.owners.clear();
        let owners = &mut self.owners;
        let mut set = |collider: ColliderHandle, owner| {
            let index = collider.into_raw_parts().0 as usize;
            if index >= owners.len() {
                owners.resize(index + 1, Owner::Other);
            }
            owners[index] = owner;
        };
        for prop in world.props() {
            set(prop.collider(), Owner::Prop);
        }
        for solid in world.solids() {
            set(solid.collider(), Owner::Still(solid.id()));
        }
        for solid in world.loose() {
            set(solid.collider(), Owner::Loose(solid.id()));
        }
    }

    fn owner(&self, collider: ColliderHandle) -> Owner {
        let index = collider.into_raw_parts().0 as usize;
        self.owners.get(index).copied().unwrap_or(Owner::Other)
    }

    /// Where the two of a pair press on each other, if they did in this step.
    fn pressing(&self, world: &World, pair: &ContactPair) -> Option<Pressing> {
        let manifold = pair
            .solver_manifolds()
            .iter()
            .filter(|m| pressed_with(m) > 0.0)
            .max_by(|x, y| pressed_with(x).total_cmp(&pressed_with(y)))?;
        let collider = world.physics.colliders.get(pair.collider1)?;
        let mut sum = Vec3::ZERO;
        for point in &manifold.points {
            let mut local = point.local_p1;
            if let Some(part) = manifold.subshape_pos1() {
                local = *part * local;
            }
            sum += from_rapier(*collider.position() * local);
        }
        let at = sum / manifold.points.len().max(1) as f32;
        let velocity = |collider: ColliderHandle| {
            let body = world.physics.colliders.get(collider)?.parent()?;
            let index = body.into_raw_parts().0 as usize;
            let motion = self.motions.get(index).copied().flatten();
            Some(motion.map_or(Vec3::ZERO, |m| m.at(at)))
        };
        Some(Pressing {
            at,
            normal: from_rapier(manifold.data.normal),
            velocities: [velocity(pair.collider1)?, velocity(pair.collider2)?],
        })
    }
}

/// The impulse with which a manifold pressed in this step. A point that the solver did not
/// take up still carries an older one, so only the points that it did count.
fn pressed_with(manifold: &ContactManifold) -> f32 {
    let solved = manifold.data.solver_contacts.iter();
    solved
        .filter_map(|c| manifold.points.get(c.contact_indices()[0] as usize))
        .map(|p| p.data.impulse.max(0.0))
        .sum()
}

/// Two colliders that press: where, the normal from the first to the second, and the velocity
/// of each there before the step.
struct Pressing {
    at: Vec3,
    normal: Vec3,
    velocities: [Vec3; 2],
}
