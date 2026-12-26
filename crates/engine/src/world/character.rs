//! The characters of a world: upright capsules that walk where they are told, stand on what
//! is under them, fall, jump, go up small steps and slopes, and push what is loose.
//!
//! A character is a kinematic body: nothing pushes it but `World::walk` and `World::jump`,
//! and what it runs into only stops it. Before the physics step it looks how far it gets, by
//! casting its capsule through the colliders, and the physics then takes it there.
//!
//! This is done here and not by rapier's `KinematicCharacterController` (0.36.1), which was
//! tried first: in a test it was not up a flight of steps of 15 cm in the time that walking
//! takes, and by its source (read, not measured) it counts anything that is not quite a wall
//! as ground, is dragged along by a kinematic body beside it, and leaves an overlap only
//! while it wants to go nowhere.
//!
//! The casts go to a small tree of the colliders near the character, not to the broad phase,
//! which knows neither what was put into the world since the last step nor where it was
//! moved to.
//!
//! A world without characters does nothing here, so its runs are what they were.

use std::f32::consts::FRAC_PI_4;

use glam::{Quat, Vec3};
use rapier3d::math::{Pose as RapierPose, Rotation};
use rapier3d::parry::bounding_volume::BoundingVolume;
use rapier3d::parry::partitioning::Bvh;
use rapier3d::parry::query::{
    self, DefaultQueryDispatcher, Ray, ShapeCastOptions, ShapeCastStatus,
};
use rapier3d::prelude::{
    ColliderBuilder, ColliderHandle, ColliderSet, PhysicsWorld, QueryFilter, QueryPipeline,
    RigidBodyBuilder, RigidBodyHandle, RigidBodySet, SharedShape,
};

use super::{ObjectId, World, scene_groups};
use crate::base::{GRAVITY, Pose, from_rapier, to_rapier, to_rapier_rotation};
use crate::hash::Fnv1a64;
use crate::time::DT;

/// The gap that is kept between a character and everything else (m). It is below the feet
/// too, and the capsule is shorter by it, so that the feet are where the floor is.
const SKIN: f32 = 0.01;
/// How far from a floor a character still stands on it (m), beyond the gap.
const REACH: f32 = 0.03;
/// How much the horizontal velocity can change in the air (m/s^2).
const AIR_CONTROL: f32 = 12.0;
/// The fastest a character falls (m/s).
const MAX_FALL: f32 = 55.0;
/// A fall that gets less far than this part of its way is held up: by two steep sides, for
/// example, between which one stands though neither could be stood on.
const HELD: f32 = 0.05;
/// How far a movement is kept off what it slides along (m), so that rounding does not make it
/// run into the same thing again.
const NUDGE: f32 = 1.0e-4;
/// How far a way along one side may lead into another, as a sine: a cast gives the direction
/// of one and the same wall a little differently each time.
const SAME: f32 = 1.0e-3;
/// The most things that a movement slides along in one step.
const MOST_SLIDES: usize = 6;
/// Shorter movements are none (m).
const LEAST: f32 = 1.0e-5;
/// How much slimmer the capsule is that looks for the floor beside a wall.
const SLIM: f32 = 0.9;

/// The size of a character and what it can do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CharacterSpec {
    /// From the feet to the top of the head (m).
    pub height: f32,
    pub radius: f32,
    /// The highest step that it walks up and down without a jump (m).
    pub step: f32,
    /// The steepest slope that it stands on and walks up, in radians.
    pub slope: f32,
    /// The force with which it pushes loose things (N).
    pub push: f32,
}

/// One character. Its body has its origin at the feet and is turned about the vertical only.
#[derive(Clone)]
pub struct Character {
    id: ObjectId,
    spec: CharacterSpec,
    shape: SharedShape,
    /// `shape`, slimmer, with its lowest point at the same place.
    slim: SharedShape,
    body: RigidBodyHandle,
    collider: ColliderHandle,
    /// Where it is told to go (m/s, horizontal), until it is told otherwise.
    wish: Vec3,
    /// The speed with which it leaves the ground in the next step (m/s).
    jump: Option<f32>,
    /// As it moved in the last step; the vertical part is that of a jump or a fall.
    velocity: Vec3,
    on_ground: bool,
}

impl Character {
    pub fn id(&self) -> ObjectId {
        self.id
    }

    pub fn collider(&self) -> ColliderHandle {
        self.collider
    }

    /// How it moved in the last step (m/s). Going up and down slopes and steps does not show
    /// in it; a jump and a fall do.
    pub fn velocity(&self) -> Vec3 {
        self.velocity
    }

    /// Whether it stood on something after the last step.
    pub fn on_ground(&self) -> bool {
        self.on_ground
    }

    /// From the feet to the middle of it.
    pub fn middle(&self) -> Vec3 {
        Vec3::Y * (self.spec.height * 0.5)
    }

    /// From the feet to the middle of the capsule.
    fn capsule_at(&self) -> Vec3 {
        Vec3::Y * ((self.spec.height + SKIN) * 0.5)
    }
}

/// All characters of a world, in the order in which they came.
#[derive(Default)]
pub(super) struct Characters {
    list: Vec<Character>,
    /// Kept to reuse the allocations.
    hits: Vec<Hit>,
    pushed: Vec<RigidBodyHandle>,
}

impl World {
    pub fn characters(&self) -> &[Character] {
        &self.characters.list
    }

    pub fn character(&self, id: ObjectId) -> Option<&Character> {
        self.characters.list.iter().find(|c| c.id == id)
    }

    fn character_mut(&mut self, id: ObjectId) -> Option<&mut Character> {
        self.characters.list.iter_mut().find(|c| c.id == id)
    }

    /// Adds a character named `id` whose feet are at `pose`, which has to be upright.
    pub fn add_character(&mut self, id: ObjectId, spec: CharacterSpec, pose: Pose) {
        self.ids.use_up(id);
        let half = (spec.height - SKIN) * 0.5;
        let capsule = |radius: f32| SharedShape::capsule_y((half - radius).max(0.0), radius);
        let shape = capsule(spec.radius);
        let mut character = Character {
            id,
            spec,
            shape: shape.clone(),
            slim: capsule(spec.radius * SLIM),
            body: RigidBodyHandle::invalid(),
            collider: ColliderHandle::invalid(),
            wish: Vec3::ZERO,
            jump: None,
            velocity: Vec3::ZERO,
            on_ground: false,
        };
        let mut body = RigidBodyBuilder::kinematic_position_based()
            .translation(to_rapier(pose.position))
            .build();
        body.set_rotation(to_rapier_rotation(pose.rotation), false);
        // Loose things slide along it.
        let collider = ColliderBuilder::new(shape)
            .translation(to_rapier(character.capsule_at()))
            .friction(0.2)
            .collision_groups(scene_groups());
        (character.body, character.collider) = self.physics.insert(body, collider);
        self.characters.list.push(character);
    }

    /// Takes a character out of the world. Returns whether there was one.
    pub fn remove_character(&mut self, id: ObjectId) -> bool {
        let list = &mut self.characters.list;
        let Some(found) = list.iter().position(|c| c.id == id) else {
            return false;
        };
        let character = list.remove(found);
        self.physics.remove_body(character.body);
        true
    }

    /// Lets a character go with this velocity (m/s), of which only the horizontal part
    /// counts, until it is told otherwise. Returns whether there is such a character.
    pub fn walk(&mut self, id: ObjectId, velocity: Vec3) -> bool {
        let character = self.character_mut(id);
        character
            .map(|c| c.wish = Vec3::new(velocity.x, 0.0, velocity.z))
            .is_some()
    }

    /// Lets a character jump in the next step, so high (m) if nothing is above it. Returns
    /// whether it does: only from the ground.
    pub fn jump(&mut self, id: ObjectId, height: f32) -> bool {
        let character = self.character_mut(id).filter(|c| c.on_ground);
        character
            .map(|c| c.jump = Some((2.0 * GRAVITY * height).sqrt()))
            .is_some()
    }

    /// Turns a character about the vertical. Returns whether there is one.
    pub fn turn_character(&mut self, id: ObjectId, rotation: Quat) -> bool {
        let Some(body) = self.character(id).map(|c| c.body) else {
            return false;
        };
        self.physics.bodies[body].set_rotation(to_rapier_rotation(rotation), true);
        true
    }

    /// Puts a character somewhere else, at rest. Returns whether there is one.
    pub fn place_character(&mut self, id: ObjectId, pose: Pose) -> bool {
        let Some(character) = self.character_mut(id) else {
            return false;
        };
        (character.velocity, character.jump) = (Vec3::ZERO, None);
        character.on_ground = false;
        let body = character.body;
        let body = &mut self.physics.bodies[body];
        body.set_translation(to_rapier(pose.position), true);
        body.set_rotation(to_rapier_rotation(pose.rotation), true);
        true
    }

    /// Where the feet of a character are and how it is turned.
    pub(super) fn character_pose(&self, id: ObjectId) -> Option<Pose> {
        let body = &self.physics.bodies[self.character(id)?.body];
        Some(Pose {
            position: from_rapier(body.translation()),
            rotation: Quat::from_array(body.rotation().to_array()),
        })
    }

    /// Writes the state of the characters to a hash; nothing if there are none.
    pub fn hash_characters(&self, hasher: &mut Fnv1a64) {
        for character in self.characters() {
            let body = &self.physics.bodies[character.body];
            let state = [character.velocity, character.wish].map(|v| v.to_array());
            let place = body.translation().to_array();
            let values = place.into_iter().chain(body.rotation().to_array());
            for value in values.chain(state.into_iter().flatten()) {
                hasher.write(&value.to_bits().to_le_bytes());
            }
            hasher.write(&[u8::from(character.on_ground)]);
        }
    }

    /// Moves all characters by one step, in their order; the physics step takes them there.
    pub(super) fn step_characters(&mut self) {
        if self.characters.list.is_empty() {
            return;
        }
        let physics = &mut self.physics;
        // Where things were put since the last step.
        let bodies = &physics.bodies;
        bodies.propagate_modified_body_positions_to_colliders(&mut physics.colliders);
        let Characters { list, hits, pushed } = &mut self.characters;
        for character in list {
            character.step(physics, hits, pushed);
        }
        // They were moved on for those after them; the physics begins where they still are.
        for character in &self.characters.list {
            let feet = from_rapier(physics.bodies[character.body].translation());
            let at = placed(feet + character.capsule_at());
            physics.colliders[character.collider].set_position(at);
        }
    }
}

/// What a cast meets first.
#[derive(Clone, Copy)]
struct Hit {
    collider: ColliderHandle,
    /// How far the capsule gets (m), with the gap of `SKIN` left.
    way: f32,
    /// Out of the surface, of length 1.
    normal: Vec3,
    point: Vec3,
}

/// The colliders near a character: what it may meet in a step.
struct Near<'a> {
    tree: Bvh,
    colliders: &'a ColliderSet,
    /// None: the casts ask for no bodies.
    bodies: RigidBodySet,
}

impl Near<'_> {
    fn queries(&self) -> QueryPipeline<'_> {
        QueryPipeline {
            dispatcher: &DefaultQueryDispatcher,
            bvh: &self.tree,
            bodies: &self.bodies,
            colliders: self.colliders,
            filter: QueryFilter::default(),
        }
    }

    /// What `shape` at `from` meets on its way along `motion`. What it touches already but
    /// moves away from is none.
    fn cast(&self, shape: &SharedShape, from: Vec3, motion: Vec3) -> Option<Hit> {
        let length = motion.length();
        if length < LEAST {
            return None;
        }
        let options = ShapeCastOptions {
            max_time_of_impact: length,
            target_distance: SKIN,
            stop_at_penetration: false,
            compute_impact_geometry_on_penetration: true,
        };
        let along = to_rapier(motion / length);
        let (collider, hit) = self
            .queries()
            .cast_shape(&placed(from), along, &**shape, options)?;
        if hit.status == ShapeCastStatus::Failed && hit.time_of_impact >= length {
            return None;
        }
        Some(Hit {
            collider,
            way: hit.time_of_impact.clamp(0.0, length),
            normal: from_rapier(hit.normal1).try_normalize()?,
            point: from_rapier(hit.witness1),
        })
    }

    /// The direction out of the first surface under `from`, at most `depth` below it, and its
    /// height.
    fn below(&self, from: Vec3, depth: f32) -> Option<(Vec3, f32)> {
        let ray = Ray::new(to_rapier(from), to_rapier(Vec3::NEG_Y));
        let (_, hit) = self.queries().cast_ray_and_get_normal(&ray, depth, true)?;
        let normal = from_rapier(hit.normal).try_normalize()?;
        Some((normal, from.y - hit.time_of_impact))
    }
}

/// `v` without its vertical part.
fn flat(v: Vec3) -> Vec3 {
    Vec3::new(v.x, 0.0, v.z)
}

impl Character {
    /// What it may meet within `reach` metres, itself left out.
    fn near<'a>(&self, colliders: &'a ColliderSet, at: Vec3, reach: f32) -> Near<'a> {
        let around = self.shape.compute_aabb(&placed(at)).loosened(reach);
        let mut tree = Bvh::new();
        for (handle, other) in colliders.iter() {
            if handle == self.collider || other.is_sensor() || !other.is_enabled() {
                continue;
            }
            if !scene_groups().test(other.collision_groups()) {
                continue;
            }
            let aabb = other.compute_aabb();
            if aabb.intersects(&around) {
                tree.insert(aabb, handle.into_raw_parts().0);
            }
        }
        Near {
            tree,
            colliders,
            bodies: RigidBodySet::new(),
        }
    }

    /// The horizontal velocity that it now wants: on the ground at once, in the air a little
    /// at a time.
    fn wanted(&self) -> Vec3 {
        if self.on_ground {
            return self.wish;
        }
        let now = flat(self.velocity);
        now + (self.wish - now).clamp_length_max(AIR_CONTROL * DT)
    }

    /// Whether a surface with this normal can be stood on.
    fn walkable(&self, normal: Vec3) -> bool {
        normal.y >= self.spec.slope.cos() - 1.0e-3
    }

    fn step(
        &mut self,
        physics: &mut PhysicsWorld,
        hits: &mut Vec<Hit>,
        pushed: &mut Vec<RigidBodyHandle>,
    ) {
        let feet = from_rapier(physics.bodies[self.body].translation());
        let start = feet + self.capsule_at();
        let wanted = self.wanted();
        let jump = self.jump.take();
        let walks = self.on_ground && jump.is_none();
        let speed = jump.unwrap_or(self.velocity.y);
        // The exact parabola, whatever the step.
        let rise = (speed - 0.5 * GRAVITY * DT) * DT;
        let way = wanted * DT;
        // Down a step or a slope without a fall.
        let snap = (way.length() * self.spec.slope.tan() + REACH).clamp(self.spec.step, 1.0);
        let reach = way.length() + rise.abs() + 2.0 * snap + 0.1;
        let near = self.near(&physics.colliders, start, reach);

        hits.clear();
        let from = self.freed(&near, start);
        let mut end = if walks {
            self.walked(&near, from, way, hits)
        } else {
            self.flown(&near, from, way + Vec3::Y * rise, hits)
        };
        if walks {
            let down = Vec3::NEG_Y * snap;
            if let Some(hit) = near.cast(&self.shape, end, down) {
                let lower = end + Vec3::NEG_Y * hit.way;
                if self.stands(&near, lower) {
                    end = lower;
                }
            }
        }
        let moved = end - from;
        let held = !walks && rise < 0.0 && moved.length() < -rise * HELD;
        self.on_ground = (walks || rise <= 0.0) && (held || self.stands(&near, end));
        let fall = if walks || self.on_ground || (rise > 0.0 && moved.y < rise * 0.5) {
            // The last: its head is against something.
            0.0
        } else {
            (speed - GRAVITY * DT).max(-MAX_FALL)
        };
        // Sliding down something makes nobody faster.
        let went = (flat(moved) / DT).clamp_length_max(wanted.length());
        self.velocity = went + Vec3::Y * fall;

        self.push(physics, wanted, hits, pushed);
        let turned = physics.bodies[self.body].position().rotation;
        let next = RapierPose::from_parts(to_rapier(end - self.capsule_at()), turned);
        physics.bodies[self.body].set_next_kinematic_position(next);
        // For the characters after this one, so that two do not take the same place.
        physics.colliders[self.collider].set_position(placed(end));
    }

    /// Out of what has come into it, but at most a quarter of its height.
    fn freed(&self, near: &Near, from: Vec3) -> Vec3 {
        let mut at = from;
        let mut left = self.spec.height * 0.25;
        // Out of one thing may be into another.
        for _ in 0..4 {
            let mut free = true;
            let around = self.shape.compute_aabb(&placed(at));
            for (_, other) in near.queries().intersect_aabb_conservative(around) {
                let touch = query::contact(
                    &placed(at),
                    &*self.shape,
                    other.position(),
                    other.shape(),
                    0.0,
                );
                // Shapes that parry does not know touch nowhere.
                let Ok(Some(touch)) = touch else { continue };
                if touch.dist < -NUDGE {
                    let out = (SKIN - touch.dist).min(left);
                    at -= from_rapier(touch.normal1) * out;
                    left -= out;
                    free = false;
                }
            }
            if free || left <= 0.0 {
                break;
            }
        }
        at
    }

    /// Where it gets on its feet along the horizontal `way`: up slopes, along walls and up a
    /// step.
    fn walked(&self, near: &Near, from: Vec3, way: Vec3, hits: &mut Vec<Hit>) -> Vec3 {
        let (straight, blocked) = self.slid(near, from, way, Some(hits));
        if !blocked || self.spec.step <= 0.0 {
            return straight;
        }
        // Once more from as high as a step, and down again.
        let up = Vec3::Y * self.spec.step;
        let up = near
            .cast(&self.shape, from, up)
            .map_or(up, |hit| Vec3::Y * hit.way);
        let (over, _) = self.slid(near, from + up, way, None);
        let Some(hit) = near.cast(&self.shape, over, -up) else {
            return straight;
        };
        let farther = |end: Vec3| flat(end - from).dot(way);
        let gains = farther(over) > farther(straight) + NUDGE * way.length();
        // Its round foot could roll over an edge that is higher than a step.
        let highest = from.y - self.capsule_at().y + self.spec.step + SKIN;
        let low = hit.point.y <= highest;
        if gains && low && (self.walkable(hit.normal) || self.is_edge(near, &hit)) {
            over + Vec3::NEG_Y * hit.way
        } else {
            straight
        }
    }

    /// Where the horizontal `way` leads along walls and up slopes, and whether something too
    /// steep was in it.
    fn slid(
        &self,
        near: &Near,
        from: Vec3,
        way: Vec3,
        mut hits: Option<&mut Vec<Hit>>,
    ) -> (Vec3, bool) {
        let mut at = from;
        let mut left = way;
        let mut slope: Option<Vec3> = None;
        let mut walls: [Vec3; MOST_SLIDES] = Default::default();
        let mut count = 0;
        for _ in 0..MOST_SLIDES {
            // As far as before, and as high as the slope has it.
            let height = slope.map_or(0.0, |n| (-n.dot(left) / n.y).max(0.0));
            let motion = left + Vec3::Y * height;
            let Some(hit) = near.cast(&self.shape, at, motion) else {
                at += motion;
                break;
            };
            let part = hit.way / motion.length();
            at += motion * part + hit.normal * NUDGE;
            left *= 1.0 - part;
            if let Some(hits) = &mut hits {
                hits.push(hit);
            }
            if self.walkable(hit.normal) {
                slope = Some(hit.normal);
                continue;
            }
            let Some(wall) = flat(hit.normal).try_normalize() else {
                // Straight against a ceiling.
                break;
            };
            walls[count] = wall;
            count += 1;
            left -= wall * left.dot(wall).min(0.0);
            // Out of a corner there is no way on, nor back.
            let least = -SAME * left.length();
            let inside = walls[..count].iter().any(|wall| left.dot(*wall) < least);
            if inside || left.dot(way) <= 0.0 {
                break;
            }
        }
        (at, count > 0)
    }

    /// Where a jump or a fall along `motion` leads.
    fn flown(&self, near: &Near, from: Vec3, motion: Vec3, hits: &mut Vec<Hit>) -> Vec3 {
        let mut at = from;
        let mut left = motion;
        let mut sides: [Vec3; MOST_SLIDES] = Default::default();
        for count in 1..=MOST_SLIDES {
            let Some(hit) = near.cast(&self.shape, at, left) else {
                return at + left;
            };
            let part = hit.way / left.length();
            at += left * part + hit.normal * NUDGE;
            left *= 1.0 - part;
            hits.push(hit);
            sides[count - 1] = hit.normal;
            let sides = &sides[..count];
            left = self.deflected(left, sides);
            if left.length() < LEAST {
                break;
            }
        }
        at
    }

    /// `left` along the last of `sides`, or along the edge between it and an earlier one.
    fn deflected(&self, left: Vec3, sides: &[Vec3]) -> Vec3 {
        let Some((&side, earlier)) = sides.split_last() else {
            return left;
        };
        let mut left = left;
        if !self.walkable(side) {
            // Whoever runs against a steep slope does not go up it.
            let wall = flat(side).normalize_or_zero();
            left -= wall * left.dot(wall).min(0.0);
        }
        let along = left - side * left.dot(side).min(0.0);
        let inside = |v: Vec3, side: &&Vec3| v.dot(**side) < -SAME * v.length();
        let Some(other) = earlier.iter().find(|side| inside(along, side)) else {
            return along;
        };
        let edge = side.cross(*other).normalize_or_zero();
        let along = edge * left.dot(edge);
        if earlier.iter().any(|side| inside(along, &side)) || along.y > left.y.max(0.0) {
            return Vec3::ZERO;
        }
        along
    }

    /// Whether the capsule at `at` is on something that it can stand on.
    fn stands(&self, near: &Near, at: Vec3) -> bool {
        // The slim one finds the floor beside a wall or a steep slope.
        [&self.shape, &self.slim].into_iter().any(|shape| {
            let Some(hit) = near.cast(shape, at, Vec3::NEG_Y * REACH) else {
                return false;
            };
            // On the edge of a step, with the floor no lower than a step under the middle.
            let floor = || {
                let depth = self.spec.height * 0.5 + self.spec.step + REACH;
                let lowest = hit.point.y - self.spec.step - SKIN;
                let below = near.below(at, depth);
                below.is_some_and(|(normal, y)| self.walkable(normal) && y >= lowest)
            };
            self.walkable(hit.normal) || (self.is_edge(near, &hit) && floor())
        })
    }

    /// Whether what was hit is the edge of something that can be stood on, and not a steep
    /// slope.
    fn is_edge(&self, near: &Near, hit: &Hit) -> bool {
        const ASIDE: f32 = 0.02;
        let Some(out) = flat(hit.normal).try_normalize() else {
            return false;
        };
        let above = hit.point - out * ASIDE + Vec3::Y * ASIDE;
        let below = near.below(above, 3.0 * ASIDE);
        below.is_some_and(|(normal, _)| self.walkable(normal))
    }

    /// Pushes the loose things that it ran into, going at `wanted`, with a limited force and
    /// never faster than it goes itself. The push is at the height of their centre of mass,
    /// so it can turn them but does not tip them over.
    fn push(
        &self,
        physics: &mut PhysicsWorld,
        wanted: Vec3,
        hits: &[Hit],
        pushed: &mut Vec<RigidBodyHandle>,
    ) {
        pushed.clear();
        let mut left = self.spec.push * DT;
        for hit in hits {
            let Some(collider) = physics.colliders.get(hit.collider) else {
                continue;
            };
            // What it stands on stays.
            let Some(handle) = collider.parent().filter(|_| !self.walkable(hit.normal)) else {
                continue;
            };
            let body = &mut physics.bodies[handle];
            if !body.is_dynamic() || pushed.contains(&handle) {
                continue;
            }
            let into = -flat(hit.normal).normalize_or_zero();
            let slower = wanted.dot(into) - from_rapier(body.linvel()).dot(into);
            let impulse = (slower * body.mass()).min(left);
            if impulse <= 0.0 {
                continue;
            }
            left -= impulse;
            pushed.push(handle);
            let at = Vec3::new(hit.point.x, body.center_of_mass().y, hit.point.z);
            body.apply_impulse_at_point(to_rapier(into * impulse), to_rapier(at), true);
        }
    }
}

/// A capsule, which looks the same however it is turned about the vertical.
fn placed(at: Vec3) -> RapierPose {
    RapierPose::from_parts(to_rapier(at), Rotation::IDENTITY)
}

impl Default for CharacterSpec {
    /// A grown-up.
    fn default() -> Self {
        Self {
            height: 1.8,
            radius: 0.3,
            step: 0.35,
            slope: FRAC_PI_4,
            push: 1000.0,
        }
    }
}

#[cfg(test)]
mod tests;
