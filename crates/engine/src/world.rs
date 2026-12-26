//! The engine's world: the physics world, the things in it that never move (the ground, the
//! props and the solids), the ids of its objects, and its fixed step.
//!
//! The world knows nothing of what lives in it: a module brings that along as a `System`,
//! which the world calls before and after the physics step. World and system are held side by
//! side by whoever runs them, not in each other, so that the world can lend itself to the
//! system. There is no window, GPU or wall-clock dependency, so all of it runs headless.
//!
//! This is the module-author level of the engine: it shows `rapier` types and makes no
//! promise to games, which see none.

use std::time::{Duration, Instant};

use glam::{Quat, Vec3};
use rapier3d::prelude::{
    ColliderBuilder, ColliderHandle, ContactModificationContext, Group, IntegrationParameters,
    InteractionGroups, InteractionTestMode, PairFilterContext, PhysicsHooks, PhysicsWorld,
    RigidBodyBuilder, RigidBodyHandle, SharedShape, SolverFlags, Vector as RapierVec3,
};

use crate::base::{
    GRAVITY, Pose, from_rapier, integration_parameters, to_rapier, to_rapier_rotation,
};
use crate::hash::Fnv1a64;
use crate::level::{Passive, UnknownObjects};
use crate::time::DT;
use crate::zone::Zone;

mod character;
mod ground;

pub use character::{Character, CharacterSpec};
pub use ground::solved_at as solved_on_ground;

/// Group of the ground and the props, beside `Group::GROUP_1`, for what is to touch them
/// and little else.
pub const SCENE_GROUP: Group = Group::GROUP_3;

/// Names one object of a world, also through undo and in the worlds that follow on this one
/// (`ObjectIds::follow`): a plain number that `ObjectIds` never issues twice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ObjectId(u32);

impl ObjectId {
    /// The ground of every world.
    pub const GROUND: Self = Self(0);

    pub const fn from_raw(number: u32) -> Self {
        Self(number)
    }

    pub const fn raw(self) -> u32 {
        self.0
    }
}

/// Hands out the ids of a world in rising order.
#[derive(Clone, Copy, Debug, Default)]
pub struct ObjectIds {
    next: u32,
}

impl ObjectIds {
    /// A new id.
    pub fn issue(&mut self) -> ObjectId {
        let id = ObjectId(self.next);
        self.next += 1;
        id
    }

    /// Takes note of an id that is in use without having been issued here (a default scene,
    /// undo), so that it is not issued.
    pub fn use_up(&mut self, id: ObjectId) {
        self.next = self.next.max(id.0 + 1);
    }

    /// Takes over what `earlier` has issued: this world follows on another.
    pub fn follow(&mut self, earlier: Self) {
        self.next = self.next.max(earlier.next);
    }
}

/// How a prop looks. For whoever draws the world: no step reads it and no hash covers it, so
/// it may differ between players.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PropLook {
    pub colour: [f32; 3],
    /// The side of the squares of a checker on it (m), 0 for none. A prop with a checker is
    /// ground to look at: it also shows the soft shades of what stands on it.
    pub checker: f32,
}

impl PropLook {
    /// One colour all over.
    pub const fn plain(colour: [f32; 3]) -> Self {
        Self {
            colour,
            checker: 0.0,
        }
    }
}

/// Size, surface and looks of a static box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PropSpec {
    pub half_extents: Vec3,
    pub friction: f32,
    pub restitution: f32,
    pub look: PropLook,
}

/// A box of the world that nothing moves but `World::place_prop`. The ground is one too.
#[derive(Clone, Copy, Debug)]
pub struct Prop {
    id: ObjectId,
    pose: Pose,
    half_extents: Vec3,
    look: PropLook,
    body: RigidBodyHandle,
    collider: ColliderHandle,
}

impl Prop {
    pub fn id(&self) -> ObjectId {
        self.id
    }

    pub fn pose(&self) -> Pose {
        self.pose
    }

    pub fn half_extents(&self) -> Vec3 {
        self.half_extents
    }

    pub fn look(&self) -> PropLook {
        self.look
    }

    pub fn body(&self) -> RigidBodyHandle {
        self.body
    }

    pub fn collider(&self) -> ColliderHandle {
        self.collider
    }
}

/// What a solid is made of.
#[derive(Clone)]
pub struct SolidSpec {
    pub shape: SharedShape,
    /// Where the collider stands in the frame of the object.
    pub offset: Vec3,
    /// The box around it in that frame, as minimum and maximum corner.
    pub bounds: [Vec3; 2],
    /// Whether the shape fills that box.
    pub is_box: bool,
    pub friction: f32,
    pub restitution: f32,
    /// The mass (kg) of one that forces move; `None` for one that stands still.
    pub mass: Option<f32>,
}

/// A body of any shape, the collider of a model. Unlike a prop it is drawn by whoever owns
/// the object. A still one is moved by `World::place_solid` alone; a loose one, which has a
/// mass, by the physics too.
#[derive(Clone, Copy, Debug)]
pub struct Solid {
    id: ObjectId,
    pose: Pose,
    offset: Vec3,
    bounds: [Vec3; 2],
    is_box: bool,
    body: RigidBodyHandle,
    collider: ColliderHandle,
}

impl Solid {
    pub fn id(&self) -> ObjectId {
        self.id
    }

    /// Where the object was last put; `World::solid_pose` says where a loose one is now.
    pub fn pose(&self) -> Pose {
        self.pose
    }

    pub fn body(&self) -> RigidBodyHandle {
        self.body
    }

    pub fn collider(&self) -> ColliderHandle {
        self.collider
    }

    /// Whether its shape fills the box around it.
    pub(crate) fn fills_block(&self) -> bool {
        self.is_box
    }

    /// The box around it where it was last put: where its middle is, and its half extents.
    pub fn block(&self) -> (Pose, Vec3) {
        let [min, max] = self.bounds;
        (self.placed((min + max) * 0.5), (max - min) * 0.5)
    }

    /// `point` of the object's frame, turned as the object is, in the world.
    fn placed(&self, point: Vec3) -> Pose {
        Pose {
            position: self.pose.position + self.pose.rotation * point,
            rotation: self.pose.rotation,
        }
    }
}

/// The still things of a world, each with a number: the props (the ground is 0), then the
/// solids. A number holds until one of them is added, taken out or reordered.
#[derive(Clone, Copy)]
pub struct Still<'a> {
    pub props: &'a [Prop],
    pub solids: &'a [Solid],
}

impl Still<'_> {
    pub fn len(&self) -> usize {
        self.props.len() + self.solids.len()
    }

    /// Never: there is always the ground.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn solid(&self, at: usize) -> Option<&Solid> {
        at.checked_sub(self.props.len()).map(|at| &self.solids[at])
    }

    /// The number of the thing whose collider this is.
    pub fn find(&self, collider: ColliderHandle) -> Option<usize> {
        let props = self.props.iter().map(Prop::collider);
        let solids = self.solids.iter().map(Solid::collider);
        props.chain(solids).position(|other| other == collider)
    }

    pub fn collider(&self, at: usize) -> ColliderHandle {
        self.solid(at)
            .map_or_else(|| self.props[at].collider(), Solid::collider)
    }

    /// Where the collider stands, in whose frame its contacts are.
    pub fn frame(&self, at: usize) -> Pose {
        self.solid(at)
            .map_or_else(|| self.props[at].pose(), |s| s.placed(s.offset))
    }

    /// The box around it: where its middle is, and its half extents.
    pub fn block(&self, at: usize) -> (Pose, Vec3) {
        match self.solid(at) {
            Some(solid) => solid.block(),
            None => (self.props[at].pose(), self.props[at].half_extents()),
        }
    }

    /// Whether it fills its box.
    pub fn is_box(&self, at: usize) -> bool {
        self.solid(at).is_none_or(|solid| solid.is_box)
    }
}

/// The collision groups of everything that stands in the scene.
fn scene_groups() -> InteractionGroups {
    InteractionGroups::new(
        Group::GROUP_1 | SCENE_GROUP,
        Group::ALL,
        InteractionTestMode::And,
    )
}

/// What happened in the last step, as plain data of a system's own type, in the order in
/// which the system reported it, which is the same in every run. The system holds its events,
/// clears them in `System::before_step` and whoever listens reads them after the step.
#[derive(Debug)]
pub struct Events<E> {
    list: Vec<E>,
}

impl<E> Events<E> {
    /// Without events, but with room for `capacity` of them.
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            list: Vec::with_capacity(capacity),
        }
    }

    pub fn push(&mut self, event: E) {
        self.list.push(event);
    }

    /// Forgets the events; the room for them stays.
    pub fn clear(&mut self) {
        self.list.clear();
    }

    pub fn extend(&mut self, events: &[E])
    where
        E: Clone,
    {
        self.list.extend_from_slice(events);
    }

    /// The events of the last step; none before the first one.
    pub fn all(&self) -> &[E] {
        &self.list
    }
}

/// What a module plugs into the fixed step of a `World`: everything of it that moves. What
/// it needs from outside for a step (a player's input) is given to it before the step.
///
/// The same state and input must give the same step to the last bit, on every run: no clock,
/// no random numbers but seeded ones, no order that a hash map gives.
pub trait System {
    /// Before the physics step: input, forces, and which colliders ask `contact_hooks`. The
    /// events of the step before are forgotten here.
    fn before_step(&mut self, world: &mut World);

    /// What the physics step asks about contacts, for the colliders on which the system has
    /// switched hooks on. The world has put those with the ground right by then. A hook
    /// changes the last bits of a run even if it does nothing (see `StepHooks`), so switch
    /// it on only where and while it is needed, and never off for the ground.
    fn contact_hooks(&self) -> &dyn PhysicsHooks {
        &()
    }

    /// After the physics step: what its contacts did, and what follows from it.
    fn after_step(&mut self, world: &mut World);

    /// Writes the state that has to be the same in every run. What only looks stays out.
    fn hash(&self, world: &World, hasher: &mut Fnv1a64);
}

/// See the module's description.
pub struct World {
    /// Bodies, colliders and joints. Whoever adds some takes them out again. The order in
    /// which they are added is part of a run.
    pub physics: PhysicsWorld,
    pub ids: ObjectIds,
    /// The zones and whatever else of a level no step touches. Not part of any hash.
    pub passive: Passive,
    /// The ground, then the other props.
    props: Vec<Prop>,
    solids: Vec<Solid>,
    /// The solids that have a mass, apart, as they are no still things.
    loose: Vec<Solid>,
    characters: character::Characters,
    ticks: u64,
    physics_time: Duration,
}

impl World {
    /// A world with nothing but the ground: a level box, its middle at `centre`. Contacts
    /// on its top are put right in every step (`world/ground.rs`).
    pub fn new(ground: PropSpec, centre: Vec3) -> Self {
        let mut world = Self {
            physics: PhysicsWorld {
                gravity: RapierVec3::new(0.0, -GRAVITY, 0.0),
                // Continuous collision detection for the bodies that ask for it.
                integration_parameters: IntegrationParameters {
                    max_ccd_substeps: 1,
                    ..integration_parameters()
                },
                ..PhysicsWorld::default()
            },
            ids: ObjectIds::default(),
            passive: Passive::default(),
            props: Vec::new(),
            solids: Vec::new(),
            loose: Vec::new(),
            characters: Default::default(),
            ticks: 0,
            physics_time: Duration::ZERO,
        };
        let pose = Pose {
            position: centre,
            rotation: Quat::IDENTITY,
        };
        let ground = world.add_box(ObjectId::GROUND, ground, pose);
        ground::watch(&mut world.physics, ground.collider);
        world.props.push(ground);
        world
    }

    fn add_box(&mut self, id: ObjectId, spec: PropSpec, pose: Pose) -> Prop {
        self.ids.use_up(id);
        let mut body = RigidBodyBuilder::fixed()
            .translation(to_rapier(pose.position))
            .build();
        body.set_rotation(to_rapier_rotation(pose.rotation), false);
        let half = spec.half_extents;
        let collider = ColliderBuilder::cuboid(half.x, half.y, half.z)
            .friction(spec.friction)
            .restitution(spec.restitution)
            .collision_groups(scene_groups());
        let (body, collider) = self.physics.insert(body, collider);
        Prop {
            id,
            pose,
            half_extents: half,
            look: spec.look,
            body,
            collider,
        }
    }

    /// Takes over the parts of a level that no step touches, in place of those there were.
    /// The zones get new ids.
    pub fn load_passive(&mut self, zones: &[Zone], unknown: UnknownObjects) {
        self.passive = Passive::new(zones, unknown, &mut self.ids);
    }

    /// The ground, then the other props in the order given to them.
    pub fn props(&self) -> &[Prop] {
        &self.props
    }

    /// The prop with this id; the ground is one too.
    pub fn prop(&self, id: ObjectId) -> Option<&Prop> {
        self.place_of(id).map(|place| &self.props[place])
    }

    /// The physics world to change and the still things to read, at the same time.
    pub fn lend(&mut self) -> (&mut PhysicsWorld, Still<'_>) {
        let still = Still {
            props: &self.props,
            solids: &self.solids,
        };
        (&mut self.physics, still)
    }

    /// The still solids, in the order given to them.
    pub fn solids(&self) -> &[Solid] {
        &self.solids
    }

    /// The loose solids, in the order given to them.
    pub fn loose(&self) -> &[Solid] {
        &self.loose
    }

    /// The solid with this id, still or loose.
    pub fn solid(&self, id: ObjectId) -> Option<&Solid> {
        let mut all = self.solids.iter().chain(&self.loose);
        all.find(|solid| solid.id == id)
    }

    /// Where the solid or the character with this id is now.
    pub fn solid_pose(&self, id: ObjectId) -> Option<Pose> {
        if let Some(solid) = self.loose.iter().find(|solid| solid.id == id) {
            let body = &self.physics.bodies[solid.body];
            return Some(Pose {
                position: from_rapier(body.translation()),
                rotation: Quat::from_array(body.rotation().to_array()),
            });
        }
        let solid = self.solid(id).map(Solid::pose);
        solid.or_else(|| self.character_pose(id))
    }

    /// Adds a solid named `id` at `index` of `solids`, or of `loose` if it has a mass.
    pub fn insert_solid(&mut self, index: usize, id: ObjectId, spec: SolidSpec, pose: Pose) {
        self.ids.use_up(id);
        let builder = match spec.mass {
            // A fast car must not push it into the ground.
            Some(_) => RigidBodyBuilder::dynamic().ccd_enabled(true),
            None => RigidBodyBuilder::fixed(),
        };
        let mut body = builder.translation(to_rapier(pose.position)).build();
        body.set_rotation(to_rapier_rotation(pose.rotation), false);
        let mut collider = ColliderBuilder::new(spec.shape)
            .translation(to_rapier(spec.offset))
            .friction(spec.friction)
            .restitution(spec.restitution)
            .collision_groups(scene_groups());
        if let Some(mass) = spec.mass {
            collider = collider.mass(mass);
        }
        let (body, collider) = self.physics.insert(body, collider);
        let solid = Solid {
            id,
            pose,
            offset: spec.offset,
            bounds: spec.bounds,
            is_box: spec.is_box,
            body,
            collider,
        };
        let list = match spec.mass {
            Some(_) => &mut self.loose,
            None => &mut self.solids,
        };
        list.insert(index.min(list.len()), solid);
    }

    /// The list that has the solid `id`, and its place in it.
    fn find_solid(&mut self, id: ObjectId) -> Option<(&mut Vec<Solid>, usize)> {
        for list in [&mut self.solids, &mut self.loose] {
            if let Some(found) = list.iter().position(|solid| solid.id == id) {
                return Some((list, found));
            }
        }
        None
    }

    /// Moves a solid to `index` of its list, which leaves it where it stands. Returns
    /// whether there is such a solid.
    pub fn reorder_solid(&mut self, id: ObjectId, index: usize) -> bool {
        let Some((list, found)) = self.find_solid(id) else {
            return false;
        };
        let solid = list.remove(found);
        list.insert(index.min(list.len()), solid);
        true
    }

    /// Puts a solid somewhere else, at rest. Returns whether there is such a solid.
    pub fn place_solid(&mut self, id: ObjectId, pose: Pose) -> bool {
        let Some((list, found)) = self.find_solid(id) else {
            return false;
        };
        list[found].pose = pose;
        let handle = list[found].body;
        let body = &mut self.physics.bodies[handle];
        body.set_translation(to_rapier(pose.position), true);
        body.set_rotation(to_rapier_rotation(pose.rotation), true);
        if body.is_dynamic() {
            body.set_linvel(RapierVec3::ZERO, true);
            body.set_angvel(RapierVec3::ZERO, true);
        }
        true
    }

    /// Lets a still solid be hit and in the way, or not. Returns whether there is such a one:
    /// one with a mass would fall through the floor.
    pub fn enable_solid(&mut self, id: ObjectId, enabled: bool) -> bool {
        let Some(solid) = self.solids.iter().find(|solid| solid.id == id) else {
            return false;
        };
        self.physics.colliders[solid.collider].set_enabled(enabled);
        true
    }

    /// Takes a solid out of the world. Returns whether there was one.
    pub fn remove_solid(&mut self, id: ObjectId) -> bool {
        let Some((list, found)) = self.find_solid(id) else {
            return false;
        };
        let solid = list.remove(found);
        self.physics.remove_body(solid.body);
        true
    }

    fn place_of(&self, id: ObjectId) -> Option<usize> {
        self.props.iter().position(|prop| prop.id == id)
    }

    /// Adds a prop named `id` (`ids` issues new ones) at `index` of `props`. The ground
    /// keeps place 0.
    pub fn insert_prop(&mut self, index: usize, id: ObjectId, spec: PropSpec, pose: Pose) {
        let prop = self.add_box(id, spec, pose);
        self.props.insert(index.clamp(1, self.props.len()), prop);
    }

    /// Adds a prop after all others.
    pub fn add_prop(&mut self, id: ObjectId, spec: PropSpec, pose: Pose) {
        self.insert_prop(self.props.len(), id, spec, pose);
    }

    /// Moves a prop of the list to `index` of `props`, which leaves it where it stands in
    /// the world. The ground keeps place 0. Returns whether there is such a prop.
    pub fn reorder_prop(&mut self, id: ObjectId, index: usize) -> bool {
        let Some(found) = self.place_of(id).filter(|&found| found > 0) else {
            return false;
        };
        let prop = self.props.remove(found);
        self.props.insert(index.clamp(1, self.props.len()), prop);
        true
    }

    /// Puts a prop somewhere else; not the ground, which has to be level. Returns whether
    /// there is such a prop.
    pub fn place_prop(&mut self, id: ObjectId, pose: Pose) -> bool {
        let Some(found) = self.place_of(id).filter(|&found| found > 0) else {
            return false;
        };
        let prop = &mut self.props[found];
        prop.pose = pose;
        let body = &mut self.physics.bodies[prop.body];
        body.set_translation(to_rapier(pose.position), true);
        body.set_rotation(to_rapier_rotation(pose.rotation), true);
        true
    }

    /// Takes a prop out of the world; not the ground. Returns whether there was one.
    pub fn remove_prop(&mut self, id: ObjectId) -> bool {
        let Some(found) = self.place_of(id).filter(|&found| found > 0) else {
            return false;
        };
        let prop = self.props.remove(found);
        self.physics.remove_body(prop.body);
        true
    }

    /// Runs one fixed step of `time::DT` with `system` in it. The characters move after
    /// `System::before_step` and before the physics.
    pub fn step(&mut self, system: &mut dyn System) {
        system.before_step(self);
        self.step_characters();
        let hooks = StepHooks {
            ground: ground::UprightGround::new(&self.props[0]),
            system: system.contact_hooks(),
        };
        let start = Instant::now();
        self.physics.step_with_events(&hooks, &());
        self.physics_time = start.elapsed();
        self.ticks += 1;
        system.after_step(self);
    }

    /// FNV-1a 64-bit hash of the state of `system`. The world itself adds nothing: its props
    /// do not move by themselves, and characters have `hash_characters`.
    pub fn state_hash<S>(&self, system: &S) -> u64
    where
        S: System + ?Sized,
    {
        let mut hasher = Fnv1a64::new();
        system.hash(self, &mut hasher);
        hasher.finish()
    }

    /// How many steps this world has run.
    pub fn ticks(&self) -> u64 {
        self.ticks
    }

    /// Simulation time in seconds.
    pub fn time(&self) -> f32 {
        self.ticks as f32 * DT
    }

    /// Wall-clock time the physics library took in the last step. Measured only: nothing in
    /// a simulation may read it.
    pub fn physics_time(&self) -> Duration {
        self.physics_time
    }
}

/// The physics library takes one hook object per step: this one puts the ground's contacts
/// right and then asks the system. It switches no hook on. A collider without hooks is
/// solved as if there were none, and must stay so: a hook, even one that changes nothing,
/// keeps the library from reusing the contacts of the step before, which changes the last
/// bits of a run (spec section 3.12, "Ground contacts").
struct StepHooks<'a> {
    ground: ground::UprightGround,
    system: &'a dyn PhysicsHooks,
}

impl PhysicsHooks for StepHooks<'_> {
    fn filter_contact_pair(&self, context: &PairFilterContext) -> Option<SolverFlags> {
        self.system.filter_contact_pair(context)
    }

    fn filter_intersection_pair(&self, context: &PairFilterContext) -> bool {
        self.system.filter_intersection_pair(context)
    }

    fn modify_solver_contacts(&self, context: &mut ContactModificationContext) {
        self.ground.modify_solver_contacts(context);
        self.system.modify_solver_contacts(context);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use rapier3d::prelude::{ActiveHooks, SharedShape};

    use super::*;

    const GROUND: PropSpec = PropSpec {
        half_extents: Vec3::new(100.0, 0.5, 100.0),
        friction: 0.6,
        restitution: 0.1,
        look: PropLook {
            colour: [0.3; 3],
            checker: 2.0,
        },
    };
    const BLOCK: PropSpec = PropSpec {
        half_extents: Vec3::new(1.0, 0.5, 2.0),
        friction: 0.5,
        restitution: 0.0,
        look: PropLook::plain([0.8, 0.2, 0.1]),
    };

    /// A world whose ground has its top at y = 0.
    fn world() -> World {
        World::new(GROUND, Vec3::new(0.0, -0.5, 0.0))
    }

    fn at(x: f32, y: f32, z: f32) -> Pose {
        Pose {
            position: Vec3::new(x, y, z),
            rotation: Quat::IDENTITY,
        }
    }

    /// Adds a moving body of 4 m by 1.8 m, whose shape is a convex hull.
    fn throw(world: &mut World, pose: Pose, velocity: Vec3) -> (RigidBodyHandle, ColliderHandle) {
        let half = Vec3::new(2.0, 0.5, 0.9);
        let corners: Vec<_> = (0..8)
            .map(|i| {
                let side = |bit: u32| if i & bit == 0 { -1.0 } else { 1.0 };
                to_rapier(half * Vec3::new(side(1), side(2), side(4)))
            })
            .collect();
        let hull = SharedShape::convex_hull(&corners).expect("a box has a volume");
        let mut body = RigidBodyBuilder::dynamic()
            .translation(to_rapier(pose.position))
            .linvel(to_rapier(velocity))
            .can_sleep(false)
            .build();
        body.set_rotation(to_rapier_rotation(pose.rotation), false);
        world
            .physics
            .insert(body, ColliderBuilder::new(hull).friction(0.6))
    }

    fn position(world: &World, body: RigidBodyHandle) -> Vec3 {
        from_rapier(world.physics.bodies[body].translation())
    }

    /// The least a system can be: its bodies, which it leaves to the physics.
    #[derive(Default)]
    struct Bodies(Vec<RigidBodyHandle>);

    impl System for Bodies {
        fn before_step(&mut self, _world: &mut World) {}

        fn after_step(&mut self, _world: &mut World) {}

        fn hash(&self, world: &World, hasher: &mut Fnv1a64) {
            for &body in &self.0 {
                for value in position(world, body).to_array() {
                    hasher.write(&value.to_bits().to_le_bytes());
                }
            }
        }
    }

    fn run(world: &mut World, steps: u32) {
        for _ in 0..steps {
            world.step(&mut Bodies::default());
        }
    }

    #[test]
    fn ids_rise_and_are_not_issued_twice() {
        let mut ids = world().ids;
        // The ground has the first one.
        assert_eq!(ids.issue().raw(), 1);
        ids.use_up(ObjectId::from_raw(7));
        ids.use_up(ObjectId::from_raw(3));
        assert_eq!(ids.issue().raw(), 8);
        let mut next = world().ids;
        next.follow(ids);
        assert_eq!(next.issue().raw(), 9);
    }

    #[test]
    fn props_keep_their_order_ids_and_places() {
        let mut world = world();
        let [a, b, c] = [(); 3].map(|()| world.ids.issue());
        world.add_prop(a, BLOCK, at(1.0, 0.5, 0.0));
        world.add_prop(b, BLOCK, at(2.0, 0.5, 0.0));
        // The ground keeps place 0, whatever is asked.
        world.insert_prop(0, c, BLOCK, at(3.0, 0.5, 0.0));
        let ids = |world: &World| world.props().iter().map(Prop::id).collect::<Vec<_>>();
        assert_eq!(ids(&world), [ObjectId::GROUND, c, a, b]);
        assert!(world.reorder_prop(c, 3));
        assert_eq!(ids(&world), [ObjectId::GROUND, a, b, c]);

        let turned = Pose {
            position: Vec3::new(5.0, 1.0, 5.0),
            rotation: Quat::from_rotation_y(1.0),
        };
        assert!(world.place_prop(b, turned));
        let prop = world.props()[2];
        assert_eq!(
            (prop.pose(), prop.half_extents(), prop.look()),
            (turned, BLOCK.half_extents, BLOCK.look)
        );
        assert_eq!(position(&world, prop.body()), turned.position);

        assert!(world.remove_prop(a));
        assert_eq!(ids(&world), [ObjectId::GROUND, b, c]);
        assert_eq!(world.physics.bodies.len(), 3);
        assert_eq!(world.physics.colliders.len(), 3);
        // What is gone, and the ground, cannot be touched.
        assert!(!world.remove_prop(a) && !world.place_prop(a, turned) && !world.reorder_prop(a, 1));
        let ground = ObjectId::GROUND;
        assert!(!world.remove_prop(ground) && !world.place_prop(ground, turned));
        assert!(!world.reorder_prop(ground, 2));
        // An id is not issued again.
        assert!(!ids(&world).contains(&world.ids.issue()));
    }

    /// The handles of a run come from the order in which things are added: the ground first,
    /// then the props as they are given.
    #[test]
    fn the_ground_is_added_first_and_then_the_props() {
        let mut world = world();
        for x in 1..4 {
            let id = world.ids.issue();
            world.add_prop(id, BLOCK, at(x as f32 * 5.0, 0.5, 0.0));
        }
        for (index, prop) in (0..).zip(world.props()) {
            assert_eq!(prop.id().raw(), index);
            assert_eq!(prop.body().into_raw_parts().0, index);
            assert_eq!(prop.collider().into_raw_parts().0, index);
        }
    }

    #[test]
    fn a_body_falls_on_the_ground_or_a_prop_and_rests() {
        let mut world = world();
        let id = world.ids.issue();
        world.add_prop(id, BLOCK, at(20.0, 0.5, 0.0));
        let (low, _) = throw(&mut world, at(0.0, 2.0, 0.0), Vec3::ZERO);
        let (high, _) = throw(&mut world, at(20.0, 3.0, 0.0), Vec3::ZERO);
        run(&mut world, 180);
        assert_eq!(world.ticks(), 180);
        assert_eq!(world.time(), 180.0 * DT);
        for (body, height) in [(low, 0.5), (high, 1.5)] {
            let y = position(&world, body).y;
            assert!((y - height).abs() < 0.02, "{y}, not {height}");
        }
    }

    /// The least upward part of the directions in which the ground pushes a body that is
    /// thrown on it turned in many ways.
    fn least_upright(corrected: bool) -> f32 {
        let mut least = 1.0_f32;
        for yaw in [0.0, 30.0, 60.0, 90.0_f32] {
            for roll in [0.0, 60.0, 90.0, 120.0, 180.0_f32] {
                let mut world = world();
                let ground = world.props()[0].collider();
                if !corrected {
                    world.physics.colliders[ground].set_active_hooks(ActiveHooks::empty());
                }
                let rotation = Quat::from_rotation_y(yaw.to_radians())
                    * Quat::from_rotation_x(roll.to_radians());
                let pose = Pose {
                    position: Vec3::Y * 1.6,
                    rotation,
                };
                throw(&mut world, pose, Vec3::NEG_X * 20.0);
                for _ in 0..120 {
                    run(&mut world, 1);
                    for pair in world.physics.contact_pairs_with(ground) {
                        let up = if pair.collider1 == ground { 1.0 } else { -1.0 };
                        for manifold in pair.solver_manifolds() {
                            if !manifold.data.solver_contacts.is_empty() {
                                least = least.min(manifold.data.normal.y * up);
                            }
                        }
                    }
                }
            }
        }
        least
    }

    /// The library alone gives some contacts with the wide ground a slanted direction.
    #[test]
    fn flat_ground_pushes_straight_up() {
        assert!(least_upright(false) < 0.99, "the fault is not shown");
        assert_eq!(least_upright(true), 1.0);
    }

    /// A step is `before_step`, the physics, `after_step`; the events are those of one step.
    #[test]
    fn a_step_calls_the_system_around_the_physics() {
        /// Pushes its body up in every step and reports what it saw.
        struct Rocket {
            body: RigidBodyHandle,
            speed_before: f32,
            events: Events<(u64, f32)>,
        }
        impl System for Rocket {
            fn before_step(&mut self, world: &mut World) {
                self.events.clear();
                let body = &mut world.physics.bodies[self.body];
                self.speed_before = body.linvel().y;
                let impulse = body.mass() * 1.0;
                body.apply_impulse(to_rapier(Vec3::Y * impulse), true);
            }

            fn after_step(&mut self, world: &mut World) {
                let speed = world.physics.bodies[self.body].linvel().y;
                self.events.push((world.ticks(), speed - self.speed_before));
                self.events.extend(&[(0, 0.0)]);
            }

            fn hash(&self, _world: &World, _hasher: &mut Fnv1a64) {}
        }
        let mut world = world();
        let (body, _) = throw(&mut world, at(0.0, 10.0, 0.0), Vec3::ZERO);
        let mut rocket = Rocket {
            body,
            speed_before: 0.0,
            events: Events::with_capacity(2),
        };
        assert!(rocket.events.all().is_empty());
        for tick in 1..=3 {
            world.step(&mut rocket);
            let [(seen, gained), (0, 0.0)] = *rocket.events.all() else {
                panic!("the events of one step: {:?}", rocket.events.all());
            };
            assert_eq!(seen, tick);
            assert!((gained - (1.0 - GRAVITY * DT)).abs() < 1e-4, "{gained}");
        }
    }

    #[test]
    fn the_state_hash_is_that_of_the_system_in_its_order() {
        let falling = || {
            let mut world = world();
            let id = world.ids.issue();
            world.add_prop(id, BLOCK, at(0.0, 0.5, 0.0));
            let turned = Pose {
                rotation: Quat::from_rotation_x(0.7),
                ..at(0.5, 3.0, 0.2)
            };
            let (a, _) = throw(&mut world, turned, Vec3::X);
            let (b, _) = throw(&mut world, at(9.0, 2.0, 0.0), Vec3::ZERO);
            run(&mut world, 120);
            (world, a, b)
        };
        let (world, a, b) = falling();
        let hash = world.state_hash(&Bodies(vec![a, b]));
        let mut by_hand = Fnv1a64::new();
        for body in [a, b] {
            for value in position(&world, body).to_array() {
                by_hand.write(&value.to_bits().to_le_bytes());
            }
        }
        assert_eq!(hash, by_hand.finish());
        assert_ne!(hash, world.state_hash(&Bodies(vec![b, a])));
        // The world adds nothing of its own.
        let nothing = Fnv1a64::new().finish();
        assert_eq!(world.state_hash(&Bodies::default()), nothing);
        // The same run again gives the same state.
        let (again, a, b) = falling();
        assert_eq!(again.state_hash(&Bodies(vec![a, b])), hash);
    }

    /// Two players may see the same props in other colours.
    #[test]
    fn looks_change_neither_a_run_nor_its_hash() {
        let hash = |look| {
            let mut world = World::new(PropSpec { look, ..GROUND }, Vec3::NEG_Y * 0.5);
            let id = world.ids.issue();
            world.add_prop(id, PropSpec { look, ..BLOCK }, at(0.0, 0.5, 0.0));
            assert!(world.props().iter().all(|prop| prop.look() == look));
            let (body, _) = throw(&mut world, at(0.5, 3.0, 0.2), Vec3::X);
            run(&mut world, 60);
            world.state_hash(&Bodies(vec![body]))
        };
        assert_eq!(hash(GROUND.look), hash(BLOCK.look));
    }

    /// Notes the pairs it is asked about and how far up the contact points then.
    #[derive(Default)]
    struct Asked(Mutex<Vec<(ColliderHandle, ColliderHandle, f32)>>);

    impl PhysicsHooks for Asked {
        fn modify_solver_contacts(&self, context: &mut ContactModificationContext) {
            let (first, second) = (context.collider1, context.collider2);
            if let Some(contact) = context.rigid()
                && !contact.solver_contacts.is_empty()
            {
                let mut asked = self.0.lock().expect("no test thread has panicked");
                asked.push((first, second, contact.normal.y.abs()));
            }
        }
    }

    impl System for Asked {
        fn before_step(&mut self, _world: &mut World) {}

        fn contact_hooks(&self) -> &dyn PhysicsHooks {
            self
        }

        fn after_step(&mut self, _world: &mut World) {}

        fn hash(&self, _world: &World, _hasher: &mut Fnv1a64) {}
    }

    #[test]
    fn a_system_is_asked_after_the_ground_and_only_about_hooked_colliders() {
        let mut world = world();
        let [plain, hooked] = [(); 2].map(|()| world.ids.issue());
        world.add_prop(plain, BLOCK, at(20.0, 0.5, 0.0));
        world.add_prop(hooked, BLOCK, at(40.0, 0.5, 0.0));
        let [ground, plain, hooked] = [0, 1, 2].map(|i| world.props()[i].collider());
        let hooks = |world: &World, c: ColliderHandle| world.physics.colliders[c].active_hooks();
        // The world hooks nothing but the ground.
        assert_eq!(hooks(&world, ground), ActiveHooks::MODIFY_SOLVER_CONTACTS);
        assert_eq!(hooks(&world, plain), ActiveHooks::empty());
        world.physics.colliders[hooked].set_active_hooks(ActiveHooks::MODIFY_SOLVER_CONTACTS);
        for x in [0.0, 20.0, 40.0] {
            throw(&mut world, at(x, 1.55, 0.0), Vec3::ZERO);
        }
        let mut asked = Asked::default();
        for _ in 0..90 {
            world.step(&mut asked);
        }
        let asked = asked.0.into_inner().expect("no test thread has panicked");
        let about = |c| asked.iter().filter(move |a| a.0 == c || a.1 == c);
        assert!(about(ground).count() > 0 && about(hooked).count() > 0);
        assert_eq!(about(plain).count(), 0);
        assert!(about(ground).all(|a| a.2 == 1.0));
        assert_eq!(hooks(&world, plain), ActiveHooks::empty());
    }
}
