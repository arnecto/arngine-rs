//! Questions about the colliders of the world: what a ray hits and which objects touch. They
//! read the world only, so a run is the same with and without them.

use glam::Vec3;
use rapier3d::parry::query::{Ray, RayCast};
use rapier3d::prelude::{Collider, ColliderHandle};

use super::Scene;
use crate::base::{from_rapier, to_rapier};
use crate::game::RayHit;
use crate::world::{ObjectId, Prop, World};

/// What a collider is part of.
#[derive(Clone, Copy, Default)]
struct Side {
    ground: bool,
    id: Option<ObjectId>,
    /// A movable model, a character or an object of a module.
    mover: bool,
}

impl Scene {
    /// The object of a module that `collider` belongs to.
    fn module_object(&self, collider: ColliderHandle) -> Option<ObjectId> {
        let mut modules = self.modules.0.iter();
        modules.find_map(|module| module.object_of(&self.world, collider))
    }

    /// The object that `collider` belongs to; `None` for the ground and what has no id.
    fn object_of(&self, collider: ColliderHandle) -> Option<ObjectId> {
        let props = self.world.props().iter().skip(1);
        let solids = self.world.solids().iter().chain(self.world.loose());
        let characters = self.world.characters().iter();
        let engine = props
            .map(|prop| (prop.collider(), prop.id()))
            .chain(solids.map(|solid| (solid.collider(), solid.id())))
            .chain(characters.map(|character| (character.collider(), character.id())))
            .find(|&(other, _)| other == collider);
        match engine {
            Some((_, id)) => Some(id),
            None if self.world.props().first().map(Prop::collider) == Some(collider) => None,
            None => self.module_object(collider),
        }
    }

    /// See `Tick::ray`. It tries every collider, and not the broad phase, which only knows
    /// the world of the last step.
    pub(crate) fn ray(
        &self,
        from: Vec3,
        direction: Vec3,
        max_distance: f32,
        ignore: Option<ObjectId>,
    ) -> Option<RayHit> {
        let direction = direction.try_normalize()?;
        if !from.is_finite() || max_distance.is_nan() || max_distance < 0.0 {
            return None;
        }
        let ray = Ray::new(to_rapier(from), to_rapier(direction));
        let mut best: Option<RayHit> = None;
        let mut reach = max_distance.min(f32::MAX);
        for (handle, collider) in self.world.physics.colliders.iter() {
            if collider.is_sensor() || !collider.is_enabled() {
                continue;
            }
            let position = position_now(&self.world, collider);
            let shape = collider.shape();
            let around = shape.compute_aabb(&position);
            if around.cast_local_ray(&ray, reach, true).is_none() {
                continue;
            }
            let Some(hit) = shape.cast_ray_and_get_normal(&position, &ray, reach, true) else {
                continue;
            };
            let distance = hit.time_of_impact;
            if best.is_some_and(|best| distance >= best.distance) {
                continue;
            }
            let object = self.object_of(handle);
            if ignore.is_some() && object == ignore {
                continue;
            }
            reach = distance;
            best = Some(RayHit {
                object,
                point: from + direction * distance,
                normal: from_rapier(hit.normal)
                    .try_normalize()
                    .unwrap_or(-direction),
                distance,
            });
        }
        best
    }
}

/// Where a collider is now: rapier moves those of a body that was put elsewhere only in the
/// next step.
fn position_now(world: &World, collider: &Collider) -> rapier3d::math::Pose {
    let body = collider
        .parent()
        .and_then(|body| world.physics.bodies.get(body));
    match (body, collider.position_wrt_parent()) {
        (Some(body), Some(local)) => *body.position() * *local,
        _ => *collider.position(),
    }
}

/// The pairs of objects that touch, from step to step. Allocates nothing once its lists are
/// large enough.
#[derive(Default)]
pub(crate) struct Contacts {
    /// By the index of the collider: the ground, props and solids.
    sides: Vec<Side>,
    /// Those of the last step and of this one, sorted.
    before: Vec<(ObjectId, Option<ObjectId>)>,
    now: Vec<(ObjectId, Option<ObjectId>)>,
}

impl Contacts {
    /// Forgets who touched.
    pub(crate) fn clear(&mut self) {
        self.before.clear();
        self.now.clear();
    }

    /// Looks at the contacts that the last step left, and tells of the pairs that ended and
    /// then of those that began, each in the order of the ids; the first argument of
    /// `tell` says which.
    pub(crate) fn update(
        &mut self,
        scene: &Scene,
        tell: &mut dyn FnMut(bool, ObjectId, Option<ObjectId>),
    ) {
        std::mem::swap(&mut self.before, &mut self.now);
        self.now.clear();
        self.sort_colliders(&scene.world);
        let narrow = &scene.world.physics.narrow_phase;
        for pair in narrow.contact_pairs() {
            if !pair.has_any_active_contact() {
                continue;
            }
            let [a, b] = [pair.collider1, pair.collider2].map(|c| self.side(c));
            if a.ground || b.ground {
                continue;
            }
            let [a, b] = [(a, pair.collider1), (b, pair.collider2)].map(|(side, collider)| {
                // What the engine did not list is a module's, or has no id.
                if side.id.is_some() {
                    return side;
                }
                let id = scene.module_object(collider);
                Side {
                    ground: false,
                    id,
                    mover: id.is_some(),
                }
            });
            if a.id == b.id {
                continue;
            }
            let first = match (a.mover, b.mover) {
                (true, true) if a.id < b.id => (a.id, b.id),
                (_, true) => (b.id, a.id),
                (true, false) => (a.id, b.id),
                (false, false) => continue,
            };
            if let (Some(object), other) = first {
                self.now.push((object, other));
            }
        }
        // A pair of objects can touch with several colliders.
        self.now.sort_unstable();
        self.now.dedup();
        for &(object, other) in &self.before {
            if self.now.binary_search(&(object, other)).is_err() {
                tell(false, object, other);
            }
        }
        for &(object, other) in &self.now {
            if self.before.binary_search(&(object, other)).is_err() {
                tell(true, object, other);
            }
        }
    }

    fn sort_colliders(&mut self, world: &World) {
        self.sides.clear();
        let sides = &mut self.sides;
        let mut set = |collider: ColliderHandle, side| {
            let index = collider.into_raw_parts().0 as usize;
            if index >= sides.len() {
                sides.resize(index + 1, Side::default());
            }
            sides[index] = side;
        };
        let still = |id| Side {
            ground: false,
            id: Some(id),
            mover: false,
        };
        for (index, prop) in world.props().iter().enumerate() {
            let side = Side {
                ground: index == 0,
                ..still(prop.id())
            };
            set(prop.collider(), side);
        }
        for solid in world.solids() {
            set(solid.collider(), still(solid.id()));
        }
        for solid in world.loose() {
            let side = Side {
                mover: true,
                ..still(solid.id())
            };
            set(solid.collider(), side);
        }
        for character in world.characters() {
            let side = Side {
                mover: true,
                ..still(character.id())
            };
            set(character.collider(), side);
        }
    }

    fn side(&self, collider: ColliderHandle) -> Side {
        let index = collider.into_raw_parts().0 as usize;
        self.sides.get(index).copied().unwrap_or_default()
    }
}
