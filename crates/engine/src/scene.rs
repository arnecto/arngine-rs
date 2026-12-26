//! The level that runs: the world with its ground, the layout of its objects, the props
//! that follow the engine's and the modules that make the rest (`docs/PLAN_SCENE.md`). It
//! needs no window, renderer or editor; `SceneApp` is the program that shows and edits it.
//!
//! An object stands where the layout has it, until a game `put`s it elsewhere: the layout
//! is not told, so `reset` puts it back.
//!
//! The order of the bodies, which is part of every hash: the ground, the engine's objects
//! in the order of the layout, its models, then each module's, in the order of the modules.

use std::any::Any;
use std::path::PathBuf;

use glam::{Quat, Vec3};

use crate::base::Pose;
use crate::effects::{BuiltinEffect, Effects, Impact};
use crate::game::{Context, ContextMut, ModuleEvent};
use crate::hash::Fnv1a64;
use crate::hierarchy::{Parents, zone_key};
use crate::hot_reload::FileSet;
#[cfg(feature = "editor")]
use crate::level::Passive;
use crate::level::{Level, LevelObject};
use crate::model_library::ModelLibrary;
use crate::model_object;
use crate::object::{self, Catalog, ModelRef, ObjectKind, PropertyKind, Stands, Value, Values};
use crate::placement::{clamped, floor_height, free_spot, heading};
use crate::time::DT;
use crate::world::{ObjectId, PropLook, PropSpec, System, World};

mod animation;
mod app;
mod attach;
mod character;
#[cfg(feature = "editor")]
mod edit;
mod modules;
mod objects;
mod queries;
mod runtime;
mod seen;

#[cfg(feature = "editor")]
pub use app::AfterUpdate;
#[cfg(feature = "editor")]
pub(crate) use app::LevelMark;
pub use app::SceneApp;
pub(crate) use attach::Attachments;
use modules::Modules;
pub use modules::{FrameEnd, KeyAction, KeyContext, LayerFrame, MAX_MODULES, SceneModule};
pub use objects::{Layout, SceneObject};
use objects::{
    change_models, change_to, insert_model, insert_prop, is_called, is_model, keep_only_ones,
    next_number, prop_spec, rank,
};
pub(crate) use queries::Contacts;
use runtime::Runtime;
pub(crate) use seen::Seen;
pub use seen::SeenIn;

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

/// See the module's description.
pub struct Scene {
    world: World,
    layout: Layout,
    /// The scene that the program starts with, whose ids stay its own.
    start: Layout,
    catalog: &'static Catalog,
    /// What a game has spawned and removed since the level began.
    runtime: Runtime,
    /// The objects that were `put` since the level began.
    moved: Vec<ObjectId>,
    /// What moves in the scene.
    modules: Modules,
    /// The model files, for the colliders and the pictures of the models.
    pub(crate) library: ModelLibrary,
    /// Particles and their switches. They only look: no step or hash reads them.
    effects: Effects,
    restarts: u64,
    edits: u64,
    /// The clips of the level as the editor shows them.
    #[cfg(feature = "editor")]
    preview: animation::Preview,
}

impl Default for Scene {
    fn default() -> Self {
        Self::with_catalog(&model_object::CATALOG)
    }
}

impl Scene {
    /// A scene with nothing but the ground, which holds obstacles and models.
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
            runtime: Runtime::default(),
            moved: Vec::new(),
            modules: Modules::default(),
            library: ModelLibrary::default(),
            effects: Effects::default(),
            restarts: 0,
            edits: 0,
            #[cfg(feature = "editor")]
            preview: Default::default(),
        }
    }

    /// A scene with these modules, in this order, which is part of a run. Its catalog is
    /// theirs joined with the engine's; an error if they cannot be joined, or if there are
    /// more modules than `MAX_MODULES` or more files to watch than `FileSet::MAX`. It
    /// begins with the objects of the modules' `start`.
    pub fn with_modules(modules: Vec<Box<dyn SceneModule>>) -> Result<Self, String> {
        if modules.len() > MAX_MODULES {
            return Err(format!("there can be {MAX_MODULES} modules at most"));
        }
        let files: usize = modules.iter().map(|m| m.watch_list().files.len()).sum();
        if files > FileSet::MAX {
            let most = FileSet::MAX;
            return Err(format!(
                "the modules watch {files} files; {most} can be watched"
            ));
        }
        let mut parts: Vec<&'static Catalog> = modules.iter().map(|m| m.catalog()).collect();
        parts.push(&model_object::CATALOG);
        let mut scene = Self::with_catalog(object::join(&parts)?);
        let objects: Vec<LevelObject> = modules
            .iter()
            .filter_map(|module| module.start())
            .flat_map(|level| level.objects)
            .collect();
        let mut first = false;
        let firsts: Vec<LevelObject> = modules
            .iter()
            .filter_map(|module| {
                let level = module.first();
                first |= level.is_some();
                level.or_else(|| module.start())
            })
            .flat_map(|level| level.objects)
            .collect();
        scene.modules = Modules(modules);
        scene.start = scene.layout_of(&objects);
        scene.layout = if first {
            scene.layout_of(&firsts)
        } else {
            scene.start.clone()
        };
        scene.build();
        Ok(scene)
    }

    /// Says where the `assets` folder is, from which the colliders of models come. Without
    /// it they are boxes.
    pub fn set_assets(&mut self, assets: Option<PathBuf>) {
        self.effects.load(assets.as_deref());
        #[cfg(feature = "editor")]
        self.end_preview();
        self.library = ModelLibrary::new(assets);
        if !self.layout.models.is_empty() {
            self.build();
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
        if !level.parents.is_empty() {
            let objects = self.layout.all().map(|o| (o.id, o.object.name()));
            let zones = self.world.passive.zones.iter();
            let zones = zones.map(|(id, zone)| (id, zone_key(&zone.name)));
            let named: Vec<(ObjectId, String)> = objects.chain(zones).collect();
            self.world.passive.parents = Parents::resolve(&level.parents, &named);
        }
    }

    /// `load` for the objects alone; the zones stay. What is too many of a group, or of a
    /// kind that nothing here has, is left out; what a group lacks of its `least` is taken
    /// from the start scene.
    fn load_objects(&mut self, objects: &[LevelObject]) {
        let mut layout = self.layout_of(objects);
        for object in self.start.all() {
            let kind = object.object.kind;
            let least = self.catalog.groups.get(kind.group).map_or(0, |g| g.least);
            if count_of(&layout, kind.group) < least
                && let Some(owner) = self.owner(kind)
            {
                layout.list_of(kind, owner).push(SceneObject {
                    id: self.world.ids.issue(),
                    object: object.object.clone(),
                });
            }
        }
        self.layout = layout;
        self.edits += 1;
        self.reset();
    }

    /// Who makes the bodies of a kind: a module (`Some`) or the engine; `None` if nobody.
    fn owner(&self, kind: &ObjectKind) -> Option<Option<usize>> {
        let mut modules = self.modules.0.iter();
        match modules.position(|module| module.catalog().kind(kind.name).is_some()) {
            Some(index) => Some(Some(index)),
            None => (is_model(kind) || prop_spec(kind).is_some()).then_some(None),
        }
    }

    /// A layout with these objects, with new ids in their order.
    fn layout_of(&mut self, objects: &[LevelObject]) -> Layout {
        let mut layout = Layout {
            own: Vec::new(),
            models: Vec::new(),
            modules: self.modules.0.iter().map(|_| Vec::new()).collect(),
        };
        for object in objects {
            let Some(kind) = self.catalog.kind(object.kind.name) else {
                continue;
            };
            let Some(owner) = self.owner(kind) else {
                continue;
            };
            let most = self.catalog.groups.get(kind.group).map_or(0, |g| g.most);
            if count_of(&layout, kind.group) >= most {
                continue;
            }
            layout.list_of(kind, owner).push(SceneObject {
                id: self.world.ids.issue(),
                object: LevelObject {
                    kind,
                    ..object.clone()
                },
            });
        }
        // Exactly one of a kind has what only one has.
        for kind in self.catalog.kinds {
            for list in std::iter::once(&mut layout.own).chain(&mut layout.modules) {
                keep_only_ones(list, kind);
            }
        }
        layout
    }

    /// The scene the program starts with, without zones.
    pub fn restore_default(&mut self) {
        self.layout = self.start.clone();
        self.world.passive = Default::default();
        self.edits += 1;
        self.reset();
    }

    /// Brings back a layout and what no step touches, as they were, in a new world. The ids
    /// are those that they had.
    #[cfg(feature = "editor")]
    fn put_back(&mut self, layout: Layout, passive: Passive) {
        self.layout = layout;
        self.world.passive = passive;
        self.edits += 1;
        self.effects.forget_game();
        self.reset();
    }

    /// Puts everything back to the layout, in a new world. The zones stay.
    pub fn reset(&mut self) {
        self.build();
        self.restarts += 1;
    }

    /// Makes the world of the layout anew.
    fn build(&mut self) {
        let mut world = World::new(GROUND, GROUND_CENTRE);
        world.ids.follow(self.world.ids);
        for object in self.layout.all() {
            world.ids.use_up(object.id);
        }
        for (index, object) in self.layout.own.iter().enumerate() {
            insert_prop(&mut world, index + 1, object);
        }
        for (index, object) in self.layout.models.iter().enumerate() {
            let place = rank(&self.layout.models, index);
            insert_model(&mut world, &mut self.library, place, object);
        }
        for (module, objects) in self.modules.0.iter_mut().zip(&self.layout.modules) {
            module.build(&mut world, objects);
        }
        world.passive = std::mem::take(&mut self.world.passive);
        self.world = world;
        self.runtime.clear();
        self.start_level_clips();
        self.moved.clear();
        self.effects.clear();
    }

    /// Tells a module that its objects have changed.
    fn change_module(&mut self, index: usize) {
        self.modules.0[index].change(&mut self.world, &self.layout.modules[index]);
    }

    fn props_changed(&mut self) {
        for module in &mut self.modules.0 {
            module.props_changed();
        }
    }

    /// Adds what the entry `addition` of the catalog's Add menu says. `at` is the point on
    /// the ground that the camera looks at and `facing` its view, of any length. `None` if
    /// there is no such entry or no room in its group.
    pub fn add(&mut self, addition: usize, at: Vec3, facing: Vec3) -> Option<ObjectId> {
        self.drop_runtime();
        let entry = self.catalog.additions.get(addition)?;
        let kind = self.catalog.kind(entry.kind)?;
        let owner = self.owner(kind)?;
        let most = self.catalog.groups.get(kind.group)?.most;
        if count_of(&self.layout, kind.group) >= most {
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
                let others = self
                    .layout
                    .all()
                    .map(|o| (o.object.pose, (o.object.kind.bounds)(&o.object.values)));
                free_spot(others, wanted, bounds)
            }
            Stands::AtPoint => clamped(wanted, bounds),
            // Along the heading of what the camera follows, so that it can drive up.
            Stands::Rising(_) => {
                let subject = self.subject().and_then(|id| self.pose(id));
                let along = subject.map_or(along, |pose| heading(pose.rotation));
                let rotation = kind.stands.rotation(along);
                clamped(Pose { rotation, ..wanted }, bounds)
            }
        };
        Some(self.insert(owner, kind, values, pose))
    }

    /// Adds an object of the kind called `kind` at exactly `pose`, with the defaults of the
    /// kind and `values`, as a game or a program does. `None` without such a kind or
    /// without room in its group.
    pub fn add_object(
        &mut self,
        kind: &str,
        values: &[(&'static str, Value)],
        pose: Pose,
    ) -> Option<ObjectId> {
        self.drop_runtime();
        // A model needs its file: `add_model`.
        let kind = self.catalog.kind(kind).filter(|kind| !is_model(kind))?;
        let owner = self.owner(kind)?;
        let most = self.catalog.groups.get(kind.group)?.most;
        if count_of(&self.layout, kind.group) >= most {
            return None;
        }
        Some(self.insert(owner, kind, objects::values_of(kind, values), pose))
    }

    /// Adds a model, resting with the bottom of its box on the ground at `at`. `None`
    /// without room for one more, or for a path or a box that a level cannot hold.
    pub fn add_model(&mut self, model: ModelRef, at: Vec3) -> Option<ObjectId> {
        model_object::check(&model).ok()?;
        self.drop_runtime();
        let kind = self.catalog.kind(model_object::KIND_NAME)?;
        let most = self.catalog.groups.get(kind.group)?.most;
        if count_of(&self.layout, kind.group) >= most {
            return None;
        }
        let values = objects::values_of(kind, &[]).with_model(Some(model));
        let bounds = (kind.bounds)(&values);
        let mut pose = clamped(
            Pose {
                position: Vec3::new(at.x, 0.0, at.z),
                rotation: Quat::IDENTITY,
            },
            bounds,
        );
        // The box stands on the ground also where the origin is below it.
        pose.position.y = floor_height(pose.rotation, bounds);
        Some(self.insert(None, kind, values, pose))
    }

    /// The object that shows the file at `path`, the first of several.
    #[cfg(feature = "editor")]
    pub(crate) fn map_of(&self, path: &str) -> Option<ObjectId> {
        let shows = |o: &&SceneObject| o.object.values.model().is_some_and(|m| &*m.path == path);
        self.layout.models.iter().find(shows).map(|o| o.id)
    }

    /// Where a map of the file `model` stands, and its scale: in the middle, or where its
    /// object `there` is; as high as in the file, unless its lowest point would be less than
    /// `lift` above the ground.
    #[cfg(feature = "editor")]
    pub(crate) fn map_place(
        &self,
        there: Option<ObjectId>,
        model: &ModelRef,
        lift: f32,
    ) -> (Pose, f32) {
        let object = there.and_then(|id| self.layout.get(id));
        let (mut pose, scale) = object.map_or(
            (
                Pose {
                    position: Vec3::ZERO,
                    rotation: Quat::IDENTITY,
                },
                1.0,
            ),
            |object| {
                let scale = model_object::scale(&object.object.values);
                (object.object.pose, scale)
            },
        );
        let bounds = model.bounds.map(|corner| corner * scale);
        pose.position.y = (floor_height(pose.rotation, bounds) + lift).max(0.0);
        (pose, scale)
    }

    /// Puts a map at `pose`: a still model with a mesh collider, which is the object `there`
    /// if there is one, else a new one. `None` without room for it.
    #[cfg(feature = "editor")]
    pub(crate) fn put_map(
        &mut self,
        there: Option<ObjectId>,
        model: ModelRef,
        pose: Pose,
    ) -> Option<ObjectId> {
        self.drop_runtime();
        let solid = [
            (model_object::COLLIDER, Value::Choice(2)),
            (model_object::MOTION, Value::Choice(0)),
        ];
        if let Some(id) = there {
            let object = &mut self.layout.get_mut(id)?.object;
            // The same file keeps its clip.
            let mut model = model;
            if let Some(old) = object.values.model().filter(|old| old.path == model.path) {
                model.animation.clone_from(&old.animation);
            }
            let mut values = object.values.clone().with_model(Some(model));
            for (name, value) in solid {
                values.set(name, value);
            }
            (object.values, object.pose) = (values, pose);
            self.edits += 1;
            self.remake_model(id);
            return Some(id);
        }
        model_object::check(&model).ok()?;
        let kind = self.catalog.kind(model_object::KIND_NAME)?;
        let most = self.catalog.groups.get(kind.group)?.most;
        if count_of(&self.layout, kind.group) >= most {
            return None;
        }
        let values = objects::values_of(kind, &solid).with_model(Some(model));
        Some(self.insert(None, kind, values, pose))
    }

    /// Adds an object like `object`, at its pose, with a number of its own. What only one
    /// object of a kind can have stays where it is. `None` for a kind that nothing here has
    /// or without room in its group.
    #[cfg(feature = "editor")]
    pub(crate) fn insert_copy(&mut self, object: &LevelObject) -> Option<ObjectId> {
        self.drop_runtime();
        let kind = self.catalog.kind(object.kind.name)?;
        let owner = self.owner(kind)?;
        let most = self.catalog.groups.get(kind.group)?.most;
        if count_of(&self.layout, kind.group) >= most {
            return None;
        }
        let mut values = object.values.clone();
        for property in kind.properties() {
            if matches!(property.kind, PropertyKind::OnlyOne { .. }) {
                values.set(property.name, Value::Flag(false));
            }
        }
        Some(self.insert(owner, kind, values, object.pose))
    }

    /// The object as a level file has it, posed where it is now.
    #[cfg(feature = "editor")]
    pub(crate) fn object_copy(&self, id: ObjectId) -> Option<LevelObject> {
        let pose = self.pose(id)?;
        let object = &self.layout.get(id)?.object;
        Some(LevelObject {
            pose,
            ..object.clone()
        })
    }

    /// Puts a new object, for which there is room, into the layout and the world.
    fn insert(
        &mut self,
        owner: Option<usize>,
        kind: &'static ObjectKind,
        values: Values,
        pose: Pose,
    ) -> ObjectId {
        let number = next_number(self.layout.all(), kind, &values);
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
        if owner.is_none() && !is_model(kind) {
            let place = self.layout.own.len() + 1;
            insert_prop(&mut self.world, place, &object);
        }
        if is_model(kind) {
            // After all others.
            insert_model(&mut self.world, &mut self.library, usize::MAX, &object);
        }
        let list = self.layout.list_of(kind, owner);
        list.push(object);
        keep_only_ones(list, kind);
        if is_model(kind) {
            self.start_level_clip(id);
        }
        match owner {
            Some(index) => self.change_module(index),
            // Boxes of a module that stood there, or solids, have moved up.
            None if self.world.props().len() > self.layout.own.len() + 1
                || !self.world.solids().is_empty() =>
            {
                self.props_changed();
            }
            None => {}
        }
        self.edits += 1;
        id
    }

    /// Takes an object out. Returns whether there was one that could go: not one of the
    /// last that its group needs. The props after it move up one place; what only one of
    /// its kind has goes to the one now in its place, else to the last.
    pub fn remove(&mut self, id: ObjectId) -> bool {
        self.drop_runtime();
        let Some(kind) = self.layout.get(id).map(|o| o.object.kind) else {
            return false;
        };
        let least = self.catalog.groups.get(kind.group).map_or(0, |g| g.least);
        if count_of(&self.layout, kind.group) <= least {
            return false;
        }
        let owner = self.layout.module_of(id);
        let list = self.layout.list_of(kind, owner);
        let place = list
            .iter()
            .filter(|o| o.object.kind == kind)
            .position(|o| o.id == id);
        list.retain(|o| o.id != id);
        objects::hand_on_only_ones(list, kind, place.unwrap_or(0));
        match owner {
            Some(index) => self.change_module(index),
            None => {
                if is_model(kind) {
                    self.world.remove_solid(id);
                    self.runtime.animations.remove(id);
                } else {
                    self.world.remove_prop(id);
                }
                self.moved.retain(|&other| other != id);
                self.props_changed();
            }
        }
        self.edits += 1;
        true
    }

    /// Moves an object in the layout and in the world, as the editor does. An object of a
    /// module that the layout already has there, but that has moved away since, is only
    /// `put` back.
    pub fn place(&mut self, id: ObjectId, pose: Pose) {
        self.drop_runtime();
        let owner = self.layout.module_of(id);
        let Some(object) = self.layout.get_mut(id) else {
            return;
        };
        let changed = object.object.pose != pose;
        object.object.pose = pose;
        match owner {
            Some(index) if changed => self.change_module(index),
            Some(index) => self.modules.0[index].put(&mut self.world, id, pose),
            None => {
                // The one or the other has it.
                if !self.world.place_prop(id, pose) {
                    self.world.place_solid(id, pose);
                }
                self.moved.retain(|&other| other != id);
            }
        }
        self.edits += 1;
    }

    /// Moves an object in the world alone, as a game does: `reset` puts it back. It jumps
    /// and pushes nothing, and is kept within the limits of `placement`. Returns whether it
    /// was moved: not without such an object, for a position that is not finite or for a
    /// rotation that is not of length 1.
    pub fn put(&mut self, id: ObjectId, pose: Pose) -> bool {
        let Some(object) = self.find(id) else {
            return false;
        };
        if !pose.position.is_finite() || !pose.rotation.is_normalized() {
            return false;
        }
        let object = &object.object;
        let pose = clamped(pose, (object.kind.bounds)(&object.values));
        if self.world.character(id).is_some() {
            return self.put_character(id, pose);
        }
        if let Some(index) = self.layout.module_of(id) {
            let module = &mut self.modules.0[index];
            module.put(&mut self.world, id, pose);
            return module.pose(&self.world, id).is_some();
        }
        if !self.world.place_prop(id, pose) && !self.world.place_solid(id, pose) {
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
        self.drop_runtime();
        let Some(object) = self.layout.get(id) else {
            return;
        };
        let kind = object.object.kind;
        let Some(known) = kind.property(property) else {
            return;
        };
        let value = known.limited(value);
        let owner = self.layout.module_of(id);
        if matches!(known.kind, PropertyKind::OnlyOne { .. }) {
            if value == Value::Flag(true) {
                objects::give_only_one(self.layout.list_mut(owner), id, known.name);
                if let Some(index) = owner {
                    self.change_module(index);
                }
                self.edits += 1;
            }
            return;
        }
        let mut values = object.object.values.clone();
        values.set(known.name, value);
        // Another name: the number after those of that name.
        let renumbered = ((kind.called)(&values) != (kind.called)(&object.object.values))
            .then(|| next_number(self.layout.all().filter(|o| o.id != id), kind, &values));
        let Some(object) = self.layout.get_mut(id) else {
            return;
        };
        let before = std::mem::replace(&mut object.object.values, values);
        if let Some(number) = renumbered {
            object.object.number = number;
        }
        let mut pose = object.object.pose;
        let bounds = (kind.bounds)(&object.object.values);
        // A model keeps the height of its bottom when its size changes.
        if is_model(kind) {
            pose.position.y += floor_height(pose.rotation, bounds)
                - floor_height(pose.rotation, (kind.bounds)(&before));
        }
        let lifted = clamped(pose, bounds);
        self.edits += 1;
        if is_model(kind) {
            object.object.pose = lifted;
            self.remake_model(id);
            return;
        }
        match owner {
            // One change for both.
            Some(index) => {
                object.object.pose = lifted;
                self.change_module(index);
            }
            None if lifted != object.object.pose => self.place(id, lifted),
            None => {}
        }
    }

    /// Gives the model `id` the body that its values now ask for, where it stands.
    fn remake_model(&mut self, id: ObjectId) {
        let Some(index) = self.layout.models.iter().position(|o| o.id == id) else {
            return;
        };
        let object = &self.layout.models[index];
        let place = rank(&self.layout.models, index);
        self.world.remove_solid(id);
        insert_model(&mut self.world, &mut self.library, place, object);
        self.moved.retain(|&other| other != id);
        self.props_changed();
        self.start_level_clip(id);
    }

    /// Gives a model of the level the clip that it loops from the beginning, or none; the
    /// clip begins anew. Whether that changed something: not for another object or a name
    /// that a level cannot hold. Whether the file has the clip is not asked.
    pub fn set_animation(&mut self, id: ObjectId, clip: Option<&str>) -> bool {
        self.drop_runtime();
        if !clip.is_none_or(model_object::is_clip_name) {
            return false;
        }
        let Some(object) = self.layout.get_mut(id) else {
            return false;
        };
        let values = &mut object.object.values;
        if values
            .model()
            .is_none_or(|model| model.animation.as_deref() == clip)
        {
            return false;
        }
        values.set_animation(clip.map(Into::into));
        self.edits += 1;
        self.start_level_clip(id);
        true
    }

    /// The value of a property of an object; `None` if it has no such property.
    pub fn value(&self, id: ObjectId, property: &str) -> Option<Value> {
        self.layout.get(id)?.object.values.get(property)
    }

    /// The object that the user calls `name`, for example "wall 2".
    pub fn object(&self, name: &str) -> Option<ObjectId> {
        let mut all = self.live();
        all.find(|o| is_called(&o.object, name)).map(|o| o.id)
    }

    /// Where the object `id` is now.
    pub fn pose(&self, id: ObjectId) -> Option<Pose> {
        self.find(id)?;
        match self.layout.module_of(id) {
            Some(index) => self.modules.0[index].pose(&self.world, id),
            None => self.still_pose(id),
        }
    }

    /// Where the engine's object `id` is: a prop or a solid.
    fn still_pose(&self, id: ObjectId) -> Option<Pose> {
        let prop = self.world.prop(id).map(|prop| prop.pose());
        prop.or_else(|| self.world.solid_pose(id))
    }

    /// The engine's objects that were `put` since the level began, with where they are now,
    /// in the order of the layout.
    fn moved(&self) -> impl Iterator<Item = (ObjectId, Pose)> + '_ {
        let all = self.layout.own.iter().chain(&self.layout.models);
        let all = all.chain(self.runtime.spawned());
        // The loose ones are apart: they move by themselves.
        let moved = all.filter(|o| self.moved.contains(&o.id) && !self.is_loose(o.id));
        moved.filter_map(|o| Some((o.id, self.still_pose(o.id)?)))
    }

    fn is_loose(&self, id: ObjectId) -> bool {
        self.world.loose().iter().any(|solid| solid.id() == id)
    }

    /// Gives `each` the objects that move, with the middle of each: those of the modules,
    /// then those that were `put`, then the loose models, then the characters.
    pub(crate) fn movers(&self, each: &mut dyn FnMut(ObjectId, Vec3)) {
        for module in &self.modules.0 {
            module.movers(&self.world, each);
        }
        for (id, pose) in self.moved() {
            each(id, pose.position);
        }
        for solid in self.world.loose() {
            if let Some(pose) = self.world.solid_pose(solid.id()) {
                each(solid.id(), pose.position);
            }
        }
        for character in self.world.characters() {
            if let Some(pose) = self.world.solid_pose(character.id()) {
                each(character.id(), pose.position + character.middle());
            }
        }
    }

    /// Gives `each` what the modules say of the last step, in their order.
    pub(crate) fn events(&self, each: &mut dyn FnMut(ModuleEvent)) {
        for module in &self.modules.0 {
            module.events(each);
        }
    }

    /// The first object that a module has for the camera to follow.
    pub(crate) fn subject(&self) -> Option<ObjectId> {
        self.modules.0.iter().find_map(|module| module.subject())
    }

    /// Sets the modules' things in motion (Enter, a loaded level).
    pub fn begin(&mut self) {
        for module in &mut self.modules.0 {
            module.begin(&mut self.world);
        }
    }

    /// The module of type `M`, with the world.
    pub fn module<M: SceneModule>(&self) -> Option<(&M, &World)> {
        let module = self.modules.0.iter().find_map(|module| {
            let module: &dyn Any = &**module;
            module.downcast_ref::<M>()
        })?;
        Some((module, &self.world))
    }

    /// `module`, to change it.
    pub fn module_mut<M: SceneModule>(&mut self) -> Option<(&mut M, &mut World)> {
        let module = self.modules.0.iter_mut().find_map(|module| {
            let module: &mut dyn Any = &mut **module;
            module.downcast_mut::<M>()
        })?;
        Some((module, &mut self.world))
    }

    /// The objects as a level file has them, where a reset puts them.
    pub fn capture(&self) -> Vec<LevelObject> {
        self.layout.all().map(|o| o.object.clone()).collect()
    }

    /// Changes the scene to `layout` (undo and redo). What stays keeps its state.
    pub fn set_layout(&mut self, layout: &Layout) {
        self.drop_runtime();
        // The modules first, as their things may leave places that the props take.
        for (module, objects) in self.modules.0.iter_mut().zip(&layout.modules) {
            module.change(&mut self.world, objects);
        }
        self.layout.modules.clone_from(&layout.modules);
        change_models(
            &mut self.world,
            &mut self.library,
            &mut self.layout.models,
            &layout.models,
        );
        change_to(&mut self.world, &mut self.layout, layout);
        self.start_level_clips();
        self.props_changed();
        self.moved.retain(|&id| layout.get(id).is_some());
        self.edits += 1;
    }

    /// Runs one fixed step, with the clips of the characters, and after it the particles.
    pub fn advance(&mut self) {
        self.effects.before_step(&self.world);
        self.world.step(&mut self.modules);
        self.step_animations();
        let mut effects = std::mem::take(&mut self.effects);
        effects.run_emitters(DT, |id| {
            let zone = || self.world.passive.zones.get(id).map(|zone| zone.pose);
            self.pose(id).or_else(zone)
        });
        self.effects = effects;
        let (layout, runtime) = (&self.layout, &self.runtime);
        let model = |id| Some(&*runtime.find(layout, id)?.object.values.model()?.path);
        self.effects.after_step(&self.world, DT, model);
    }

    pub(crate) fn effects(&self) -> &Effects {
        &self.effects
    }

    /// For what a game asks of the effects; no part of a run.
    pub(crate) fn effects_mut(&mut self) -> &mut Effects {
        &mut self.effects
    }

    /// The impacts of models in the last step.
    pub(crate) fn impacts(&self) -> &[Impact] {
        self.effects.impacts()
    }

    /// Reads the effect files again (`effects`); a run is the same before and after.
    pub(crate) fn reload_effects(&mut self) {
        self.effects.load(self.library.assets());
    }

    /// Switches all effects (`effects`), which are on at first. A restart keeps the switch.
    pub fn set_effects(&mut self, on: bool) {
        self.effects.set_all(on);
    }

    /// Switches one of the engine's effects, which are on at first.
    pub fn set_effect(&mut self, effect: BuiltinEffect, on: bool) {
        self.effects.set(effect, on);
    }

    /// The hash of the state: that of the modules, then of the engine's objects that were
    /// `put`, their place in the layout and their pose, in the order of the layout, then of
    /// the loose models, with their velocities. Ids are not in it: a reload gives new ones.
    /// Spawned models and characters come after those of the layout, in the order of their
    /// spawning. Then the walking state of the characters, and last those that play
    /// something, with what they play.
    pub fn state_hash(&self) -> u64 {
        let mut hasher = Fnv1a64::new();
        self.modules.hash(&self.world, &mut hasher);
        let engine = self.layout.own.iter().chain(&self.layout.models);
        let engine = engine.chain(self.runtime.spawned());
        // At most as many objects as their groups hold.
        for (index, object) in (0_u32..).zip(engine) {
            if !self.moved.contains(&object.id) || self.is_loose(object.id) {
                continue;
            }
            if let Some(pose) = self.still_pose(object.id) {
                hash_pose(&mut hasher, index, pose);
            }
        }
        let first = self.layout.own.len() as u32;
        let models = self.layout.models.iter().chain(self.runtime.spawned());
        for (index, object) in (first..).zip(models) {
            let loose = self.world.loose().iter().find(|s| s.id() == object.id);
            let (Some(solid), Some(pose)) = (loose, self.world.solid_pose(object.id)) else {
                continue;
            };
            hash_pose(&mut hasher, index, pose);
            let body = &self.world.physics.bodies[solid.body()];
            for velocity in [body.linvel(), body.angvel()] {
                for value in velocity.to_array() {
                    hasher.write(&value.to_bits().to_le_bytes());
                }
            }
        }
        self.world.hash_characters(&mut hasher);
        let models = self.layout.models.iter().chain(self.runtime.spawned());
        for (index, object) in (first..).zip(models) {
            self.runtime.animations.hash(object.id, index, &mut hasher);
        }
        hasher.finish()
    }
}

/// Writes an object of the engine's to a hash: its place in the layout and its pose.
fn hash_pose(hasher: &mut Fnv1a64, index: u32, pose: Pose) {
    hasher.write(&index.to_le_bytes());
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

/// How many objects of the group there are.
fn count_of(layout: &Layout, group: usize) -> usize {
    layout
        .all()
        .filter(|o| o.object.kind.group == group)
        .count()
}

/// The module of type `M` of the scene that the game runs on, with its world; `None` if it
/// runs on no such module. For the queries that a module adds to the contexts of a game.
pub fn module<M: SceneModule>(context: &impl Context) -> Option<(&M, &World)> {
    context.app().scene().module()
}

/// `module`, to change it, for a module's commands.
pub fn module_mut<M: SceneModule>(context: &mut impl ContextMut) -> Option<(&mut M, &mut World)> {
    context.app_mut().scene_mut().module_mut()
}

#[cfg(test)]
mod level_clip_tests;
#[cfg(all(test, feature = "editor"))]
mod module_tests;
#[cfg(test)]
mod tests;
