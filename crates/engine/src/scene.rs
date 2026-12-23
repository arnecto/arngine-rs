//! The level that runs: the world with its ground, the layout of the engine's objects and
//! the props that follow it (`docs/PLAN_SCENE.md`). It needs no window, renderer or editor;
//! `SceneApp` is the program that shows and edits it.
//!
//! An object stands where the layout has it, until a game `put`s it elsewhere: the layout
//! is not told, so `reset` puts it back.

use glam::{Quat, Vec3};
use rapier3d::prelude::PhysicsHooks;

use crate::base::Pose;
use crate::hash::Fnv1a64;
use crate::level::{Level, LevelObject};
use crate::object::{Catalog, PropertyKind, Stands, Value};
use crate::obstacle;
use crate::placement::{clamped, free_spot};
use crate::world::{Events, ObjectId, PropLook, PropSpec, System, World};

mod app;
#[cfg(feature = "editor")]
mod edit;
mod objects;

pub use app::SceneApp;
pub use objects::{Layout, SceneObject};
use objects::{change_to, insert_prop, is_called, keep_only_ones, next_number, prop_spec};

/// The ground of every scene, a slab whose top face is the plane y = 0.
pub const GROUND: PropSpec = PropSpec {
    half_extents: Vec3::new(100.0, 0.5, 100.0),
    friction: 0.6,
    restitution: 0.1,
    look: PropLook {
        colour: [0.35, 0.36, 0.34],
        checker: 2.0,
    },
};
/// The middle of the ground.
pub const GROUND_CENTRE: Vec3 = Vec3::new(0.0, -0.5, 0.0);

/// What moves in a scene without modules: nothing.
struct Still;

impl System for Still {
    type Event = ();

    fn before_step(&mut self, _world: &mut World) {}

    fn contact_hooks(&self) -> &dyn PhysicsHooks {
        &()
    }

    fn after_step(&mut self, _world: &mut World, _events: &mut Events<()>) {}

    fn hash(&self, _world: &World, _hasher: &mut Fnv1a64) {}
}

/// See the module's description.
pub struct Scene {
    world: World,
    layout: Layout,
    /// The scene that the program starts with, whose ids stay its own.
    start: Layout,
    catalog: &'static Catalog,
    /// The objects that were `put` since the level began.
    moved: Vec<ObjectId>,
    events: Events<()>,
    restarts: u64,
    edits: u64,
}

impl Default for Scene {
    fn default() -> Self {
        Self::with_catalog(&obstacle::CATALOG)
    }
}

impl Scene {
    /// A scene with nothing but the ground, which holds the obstacles of
    /// `obstacle::CATALOG`.
    pub fn new() -> Self {
        Self::default()
    }

    /// A scene whose objects are those of `catalog`; a kind for which the engine has no
    /// body is left out of it.
    fn with_catalog(catalog: &'static Catalog) -> Self {
        Self {
            world: World::new(GROUND, GROUND_CENTRE),
            layout: Layout::default(),
            start: Layout::default(),
            catalog,
            moved: Vec::new(),
            events: Events::with_capacity(0),
            restarts: 0,
            edits: 0,
        }
    }

    /// What the scene can hold.
    pub fn catalog(&self) -> &'static Catalog {
        self.catalog
    }

    /// The world: physics, props and time.
    pub fn world(&self) -> &World {
        &self.world
    }

    /// Where `reset` puts everything.
    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    /// How often the world was built anew.
    pub fn restarts(&self) -> u64 {
        self.restarts
    }

    /// How often the layout was changed.
    pub fn edits(&self) -> u64 {
        self.edits
    }

    /// Replaces the scene with a level: its objects, unused and with new ids, its zones and
    /// the objects of unknown kinds. The sun is whoever draws the scene's.
    pub fn load(&mut self, level: &Level) {
        self.load_objects(&level.objects);
        self.world.load_passive(&level.zones, level.unknown.clone());
    }

    /// `load` for the objects alone; the zones stay. What is too many of a group is left
    /// out.
    fn load_objects(&mut self, objects: &[LevelObject]) {
        let mut own: Vec<SceneObject> = Vec::with_capacity(objects.len());
        for object in objects {
            let group = object.kind.group;
            let most = self.catalog.groups.get(group).map_or(0, |group| group.most);
            let taken = own.iter().filter(|o| o.object.kind.group == group).count();
            if prop_spec(object.kind).is_some() && taken < most {
                own.push(SceneObject {
                    id: self.world.ids.issue(),
                    object: object.clone(),
                });
            }
        }
        self.layout = Layout { own };
        self.edits += 1;
        self.reset();
    }

    /// The scene the program starts with, without zones.
    pub fn restore_default(&mut self) {
        self.layout = self.start.clone();
        self.world.passive = Default::default();
        self.edits += 1;
        self.reset();
    }

    /// Puts everything back to the layout, in a new world. The zones stay.
    pub fn reset(&mut self) {
        let mut world = World::new(GROUND, GROUND_CENTRE);
        world.ids.follow(self.world.ids);
        for (index, object) in self.layout.own.iter().enumerate() {
            world.ids.use_up(object.id);
            insert_prop(&mut world, index + 1, object);
        }
        world.passive = std::mem::take(&mut self.world.passive);
        self.world = world;
        self.moved.clear();
        self.restarts += 1;
    }

    /// Adds what the entry `addition` of the catalog's Add menu says. `at` is the point on
    /// the ground that the camera looks at and `facing` its view, of any length. `None` if
    /// there is no such entry or no room in its group.
    pub fn add(&mut self, addition: usize, at: Vec3, facing: Vec3) -> Option<ObjectId> {
        let entry = self.catalog.additions.get(addition)?;
        let kind = self.catalog.kind(entry.kind)?;
        prop_spec(kind)?;
        let most = self.catalog.groups.get(kind.group)?.most;
        let own = &self.layout.own;
        if own
            .iter()
            .filter(|o| o.object.kind.group == kind.group)
            .count()
            >= most
        {
            return None;
        }
        let values = objects::values_of(kind, entry.values);
        let bounds = (kind.bounds)(&values);
        let along = Vec3::new(facing.x, 0.0, facing.z).normalize_or(Vec3::X);
        let wanted = Pose {
            position: Vec3::new(at.x, 0.0, at.z),
            rotation: kind.stands.rotation(along),
        };
        let pose = match kind.stands {
            Stands::FreeSpot => {
                let others = own
                    .iter()
                    .map(|o| (o.object.pose, (o.object.kind.bounds)(&o.object.values)));
                free_spot(others, wanted, bounds)
            }
            Stands::AtPoint | Stands::Rising(_) => clamped(wanted, bounds),
        };
        let number = next_number(own, kind, &values);
        let object = SceneObject {
            id: self.world.ids.issue(),
            object: LevelObject {
                kind,
                number,
                pose,
                values,
            },
        };
        let id = object.id;
        insert_prop(&mut self.world, self.layout.own.len() + 1, &object);
        self.layout.own.push(object);
        keep_only_ones(&mut self.layout.own, kind);
        self.edits += 1;
        Some(id)
    }

    /// Takes an object out. Returns whether there was one. The props after it move up one
    /// place; what only one of its kind has goes to the first that is left.
    pub fn remove(&mut self, id: ObjectId) -> bool {
        let Some(index) = self.layout.own.iter().position(|o| o.id == id) else {
            return false;
        };
        let removed = self.layout.own.remove(index);
        self.world.remove_prop(id);
        self.moved.retain(|&other| other != id);
        keep_only_ones(&mut self.layout.own, removed.object.kind);
        self.edits += 1;
        true
    }

    /// Moves an object in the layout and in the world, as the editor does.
    pub fn place(&mut self, id: ObjectId, pose: Pose) {
        let Some(object) = self.layout.get_mut(id) else {
            return;
        };
        object.object.pose = pose;
        self.world.place_prop(id, pose);
        self.moved.retain(|&other| other != id);
        self.edits += 1;
    }

    /// Moves an object in the world alone, as a game does: `reset` puts it back. It jumps
    /// and pushes nothing, and is kept within the limits of `placement`. Returns whether it
    /// was moved: not without such an object, for a position that is not finite or for a
    /// rotation that is not of length 1.
    pub fn put(&mut self, id: ObjectId, pose: Pose) -> bool {
        let Some(object) = self.layout.get(id) else {
            return false;
        };
        if !pose.position.is_finite() || !pose.rotation.is_normalized() {
            return false;
        }
        let object = &object.object;
        let pose = clamped(pose, (object.kind.bounds)(&object.values));
        if !self.world.place_prop(id, pose) {
            return false;
        }
        if !self.moved.contains(&id) {
            self.moved.push(id);
        }
        true
    }

    /// Changes a property to a value within its limits; nothing for an object that has no
    /// such property. A property that only one object has is given by `Flag(true)` and
    /// cannot be taken away. An object that no longer fits where it stands is moved within
    /// the limits of `placement`.
    pub fn set_value(&mut self, id: ObjectId, property: &str, value: Value) {
        let Some(object) = self.layout.get(id) else {
            return;
        };
        let kind = object.object.kind;
        let Some(known) = kind.property(property) else {
            return;
        };
        let value = known.limited(value);
        if matches!(known.kind, PropertyKind::OnlyOne { .. }) {
            if value == Value::Flag(true) {
                objects::give_only_one(&mut self.layout.own, id, known.name);
                self.edits += 1;
            }
            return;
        }
        let Some(object) = self.layout.get_mut(id) else {
            return;
        };
        object.object.values.set(known.name, value);
        let pose = object.object.pose;
        let lifted = clamped(pose, (kind.bounds)(&object.object.values));
        self.edits += 1;
        if lifted != pose {
            self.place(id, lifted);
        }
    }

    /// The value of a property of an object; `None` if it has no such property.
    pub fn value(&self, id: ObjectId, property: &str) -> Option<Value> {
        self.layout.get(id)?.object.values.get(property)
    }

    /// The object that the user calls `name`, for example "wall 2".
    pub fn object(&self, name: &str) -> Option<ObjectId> {
        let mut all = self.layout.own.iter();
        all.find(|o| is_called(&o.object, name)).map(|o| o.id)
    }

    /// Where the object `id` is now.
    pub fn pose(&self, id: ObjectId) -> Option<Pose> {
        self.layout.get(id)?;
        self.world.prop(id).map(|prop| prop.pose())
    }

    /// The objects that were `put` since the level began, with where they are now, in the
    /// order of the layout.
    pub(crate) fn moved(&self) -> impl Iterator<Item = (ObjectId, Pose)> + '_ {
        let moved = self
            .layout
            .own
            .iter()
            .filter(|o| self.moved.contains(&o.id));
        moved.filter_map(|o| Some((o.id, self.world.prop(o.id)?.pose())))
    }

    /// The objects as a level file has them, where a reset puts them.
    pub fn capture(&self) -> Vec<LevelObject> {
        self.layout.own.iter().map(|o| o.object.clone()).collect()
    }

    /// Changes the scene to `layout` (undo and redo). What stays keeps its state.
    pub fn set_layout(&mut self, layout: &Layout) {
        change_to(&mut self.world, &mut self.layout, layout);
        self.moved.retain(|&id| layout.get(id).is_some());
        self.edits += 1;
    }

    /// Runs one fixed step.
    pub fn advance(&mut self) {
        self.world.step(&mut Still, &mut self.events);
    }

    /// The hash of the state: of the objects that were `put`, their place in the layout and
    /// their pose, in the order of the layout. Ids are not in it: a reload gives new ones.
    pub fn state_hash(&self) -> u64 {
        let mut hasher = Fnv1a64::new();
        for (index, object) in self.layout.own.iter().enumerate() {
            if !self.moved.contains(&object.id) {
                continue;
            }
            let Some(prop) = self.world.prop(object.id) else {
                continue;
            };
            let pose = prop.pose();
            // At most as many objects as their groups hold.
            hasher.write(&(index as u32).to_le_bytes());
            let rotation: Quat = pose.rotation;
            for value in pose
                .position
                .to_array()
                .into_iter()
                .chain(rotation.to_array())
            {
                hasher.write(&value.to_bits().to_le_bytes());
            }
        }
        hasher.finish()
    }
}

#[cfg(test)]
mod tests;
