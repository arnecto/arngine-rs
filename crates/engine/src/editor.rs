//! The editor's base: selection, picking with the cursor, dragging on the horizontal plane,
//! raising and turning objects, adding and deleting them, changing their properties, undo and
//! redo. It works on any scene that is an `EditScene`; what objects there are, what they are
//! called and what properties they have is the scene's (`object::Catalog`). Zones are the
//! world's, so the editor has them in every scene. No window, GPU or UI types: the window's
//! program and `editor_ui` translate input into the calls here. Object frame: +x forward, +y
//! up, +z right.

use std::collections::VecDeque;
use std::f32::consts::PI;
use std::fmt;
use std::sync::Arc;

use glam::{Quat, Vec3};

use crate::base::Pose;
use crate::hierarchy::{Parents, zone_key};
use crate::level::{Level, LevelObject, Passive};
use crate::log;
use crate::object::{Catalog, Group, ModelRef, Property, Section, Turns, Value};
use crate::placement::{clamped, euler_degrees, rotation_from_degrees};
use crate::sun::Sun;
use crate::world::{ObjectId, World};
use crate::zone;

mod clipboard;
pub(crate) mod gizmo;
pub(crate) mod keys;
mod parents;
mod set;
#[cfg(test)]
pub(crate) mod toy;
pub(crate) mod zone_edit;

use clipboard::Copied;
use gizmo::{Drag, GizmoView, Tool};
use set::{Marquee, Member};

/// Height step of one key press, in metres.
const HEIGHT_STEP: f32 = 0.25;
/// Turn of one key press.
const ANGLE_STEP: f32 = PI / 12.0;
/// Cursor positions farther than this from the eye do not move a dragged object (the
/// drag plane runs off to the horizon).
const MAX_DRAG_DISTANCE: f32 = 150.0;
/// A left press on empty space that moves less than this (pixels) is a click.
const CLICK_SLOP: f64 = 4.0;
/// The most undo steps that are kept.
const HISTORY_LIMIT: usize = 100;
/// How far ahead a new object is placed when the camera does not look at the ground.
const SPAWN_DISTANCE: f32 = 20.0;

/// Where a new object goes.
#[derive(Clone, Copy, Debug)]
pub struct Spawn {
    /// The point on the ground that the camera looks at.
    pub at: Vec3,
    /// The camera's view, of any length.
    pub facing: Vec3,
}

/// What an object is called.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Name<'a> {
    /// By what it is and a number, for example "wall 2".
    Numbered(&'static str, u32),
    Own(&'a str),
}

impl fmt::Display for Name<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Numbered(called, number) => write!(f, "{called} {number}"),
            Self::Own(name) => f.write_str(name),
        }
    }
}

/// An object as the editor sees it now.
#[derive(Clone, Copy, Debug)]
pub struct ObjectView<'a> {
    pub id: ObjectId,
    pub name: Name<'a>,
    /// One of the catalog's, or `zone::GROUP`.
    pub group: &'static Group,
    pub turns: Turns,
    /// Its properties, by the section of the inspector that shows them.
    pub sections: &'static [Section],
    /// Where it is now, which in a scene that has run is not where the layout has it.
    pub pose: Pose,
    /// Minimum and maximum corner in its own frame.
    pub bounds: [Vec3; 2],
}

impl ObjectView<'_> {
    fn property(&self, name: &str) -> Option<&'static Property> {
        let mut all = self.sections.iter().flat_map(|section| section.properties);
        all.find(|property| property.name == name)
    }
}

/// A scene that the editor can change: a world, and a module's objects in it.
///
/// Every change of an object is one of the layout too, so that a reset keeps it. The order
/// of the objects is part of a run: `set_layout` and `load` have to add them to the world in
/// the order they were in.
pub trait EditScene {
    /// Where everything stands when the scene is reset, as plain data with the objects'
    /// ids: what undo brings back. Without the zones, which the world has.
    type Layout: Clone + PartialEq + fmt::Debug;

    /// What the scene can hold.
    fn catalog(&self) -> &'static Catalog;

    fn world(&self) -> &World;

    /// For the zones and the ids; the objects have methods here.
    fn world_mut(&mut self) -> &mut World;

    fn layout(&self) -> &Self::Layout;

    /// Changes the scene to `layout` (undo and redo). What stays keeps its state.
    fn set_layout(&mut self, layout: &Self::Layout);

    /// The objects in the order of the object list, those of a group in one row.
    fn objects(&self) -> impl Iterator<Item = ObjectView<'_>>;

    fn object(&self, id: ObjectId) -> Option<ObjectView<'_>> {
        self.objects().find(|object| object.id == id)
    }

    /// The value of a property of an object; `None` if it has no such property.
    fn value(&self, id: ObjectId, property: &str) -> Option<Value>;

    /// Changes a property to a value within its limits. An object that no longer fits where
    /// it stands is moved within the limits of `placement`.
    fn set_value(&mut self, id: ObjectId, property: &str, value: Value);

    /// The clips that the level can loop on an object (`set_animation`); `None` for an
    /// object that has none to choose.
    fn clips(&mut self, _id: ObjectId) -> Option<Clips> {
        None
    }

    /// Gives an object the clip that the level loops on it, or none.
    fn set_animation(&mut self, _id: ObjectId, _clip: Option<&str>) {}

    /// Moves an object, which then rests.
    fn place(&mut self, id: ObjectId, pose: Pose);

    /// Adds what the entry `addition` of the catalog's Add menu says, near `spawn`.
    fn add(&mut self, addition: usize, spawn: Spawn) -> Option<ObjectId>;

    /// Adds a model on the ground at `at`; `None` if the scene holds no models or has no
    /// room for one more.
    fn add_model(&mut self, _model: ModelRef, _at: Vec3) -> Option<ObjectId> {
        None
    }

    /// Whether an object stands around the others, as a map does. The view takes such a one
    /// only where there is nothing else, and by a click alone: a drag there is one on empty
    /// space.
    fn is_around(&self, _id: ObjectId) -> bool {
        false
    }

    /// The file that an object shows, relative to `assets`; `None` if it shows none.
    fn model_path(&self, _id: ObjectId) -> Option<&str> {
        None
    }

    /// The object as a level file has it, posed where it is now.
    fn object_copy(&self, id: ObjectId) -> Option<LevelObject>;

    /// Adds an object with the kind, values and pose of `object` and a number of its own.
    /// What only one object can have stays where it is. `None` if there is no room.
    fn insert_copy(&mut self, object: &LevelObject) -> Option<ObjectId>;

    /// Takes an object out. Returns whether there was one.
    fn remove(&mut self, id: ObjectId) -> bool;

    /// The objects as a level file has them, in the order they are to be loaded in.
    fn capture(&self) -> Vec<LevelObject>;

    /// Replaces all objects with those of a level, unused and with new ids. The zones are
    /// not its concern.
    fn load(&mut self, objects: &[LevelObject]);

    /// The scene the program starts with, without zones.
    fn restore_default(&mut self);

    /// Back to the layout.
    fn reset(&mut self);

    /// Sets the scene in motion, from where it is (Enter).
    fn begin(&mut self);

    /// What the camera centres on when nothing is selected.
    fn centre(&self) -> Vec3;

    /// What the scene adds to the status line, starting with a separator.
    fn status(&self, editing: bool, selected: Option<ObjectId>) -> String;
}

/// See `EditScene::clips`.
#[derive(Debug)]
pub struct Clips {
    /// What the object has now, which the file may no longer have.
    pub current: Option<Arc<str>>,
    /// Those of its file.
    pub names: Vec<String>,
}

/// The object or zone `id`.
pub(crate) fn view<S: EditScene>(scene: &S, id: ObjectId) -> Option<ObjectView<'_>> {
    scene
        .object(id)
        .or_else(|| zones(scene).find(|zone| zone.id == id))
}

/// The zones of a scene, in their order.
pub(crate) fn zones<S: EditScene>(scene: &S) -> impl Iterator<Item = ObjectView<'_>> {
    let zones = scene.world().passive.zones.iter();
    zones.map(|(id, zone)| ObjectView {
        id,
        name: Name::Own(&zone.name),
        group: &zone::GROUP,
        turns: Turns::Yaw,
        sections: &[],
        pose: zone.pose,
        bounds: zone.bounds(),
    })
}

/// How many objects of `group` the scene holds.
pub(crate) fn count<S: EditScene>(scene: &S, group: &'static Group) -> usize {
    let same = |object: &ObjectView| std::ptr::eq(object.group, group);
    scene.objects().chain(zones(scene)).filter(same).count()
}

/// The scene as a level file: its objects where a reset puts them, its zones and unknown
/// objects, and `sun`.
pub fn capture<S: EditScene>(scene: &S, sun: Sun) -> Level {
    let passive = &scene.world().passive;
    Level {
        objects: scene.capture(),
        unknown: passive.unknown.clone(),
        zones: passive.zones.iter().map(|(_, zone)| zone.clone()).collect(),
        parents: if passive.parents.is_empty() {
            Vec::new()
        } else {
            passive.parents.links(&names(scene))
        },
        sun,
    }
}

/// Every object and zone with the name a level file has for it.
fn names<S: EditScene>(scene: &S) -> Vec<(ObjectId, String)> {
    let objects = scene.objects();
    let objects = objects.map(|object| (object.id, object.name.to_string()));
    let zones = scene.world().passive.zones.iter();
    objects
        .chain(zones.map(|(id, zone)| (id, zone_key(&zone.name))))
        .collect()
}

fn place<S: EditScene>(scene: &mut S, id: ObjectId, pose: Pose) {
    if !scene.world_mut().passive.zones.place(id, pose) {
        scene.place(id, pose);
    }
}

/// What one undo step brings back.
#[derive(Debug, PartialEq)]
struct Snapshot<L> {
    layout: L,
    passive: Passive,
    /// Only in a step that also changed the sun or the light and sky; other steps leave them
    /// alone.
    sun: Option<Sun>,
}

#[derive(Debug)]
struct History<L> {
    /// The states before each step, oldest first.
    undo: VecDeque<Snapshot<L>>,
    redo: Vec<Snapshot<L>>,
    /// Further changes belong to the newest step (a drag in progress).
    merging: bool,
}

impl<L> History<L> {
    fn push(&mut self, before: Snapshot<L>) {
        if self.undo.len() == HISTORY_LIMIT {
            self.undo.pop_front();
        }
        self.undo.push_back(before);
    }
}

/// A key command of the editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Raise,
    Lower,
    YawLeft,
    YawRight,
    RollLeft,
    RollRight,
    PitchUp,
    PitchDown,
}

/// A half-line from the camera through a pixel.
#[derive(Clone, Copy, Debug)]
pub struct Ray {
    pub origin: Vec3,
    /// Unit length.
    pub direction: Vec3,
}

impl Ray {
    /// The ray through pixel `cursor` of a `size` window seen by a perspective camera at
    /// `eye` looking at `target` with the world's +y up.
    pub fn through_cursor(
        eye: Vec3,
        target: Vec3,
        fov_y: f32,
        size: (f32, f32),
        cursor: (f64, f64),
    ) -> Self {
        let (width, height) = (size.0.max(1.0), size.1.max(1.0));
        let forward = (target - eye).normalize_or(Vec3::X);
        let right = forward.cross(Vec3::Y).normalize_or(Vec3::Z);
        let up = right.cross(forward);
        let x = 2.0 * cursor.0 as f32 / width - 1.0;
        let y = 1.0 - 2.0 * cursor.1 as f32 / height;
        let half = (fov_y * 0.5).tan();
        Self {
            origin: eye,
            direction: (forward + right * (x * half * width / height) + up * (y * half))
                .normalize(),
        }
    }

    /// Distance to the box of `bounds` posed by `pose`, if the ray hits it.
    fn hit_box(&self, pose: Pose, bounds: [Vec3; 2]) -> Option<f32> {
        let inverse = pose.rotation.inverse();
        let origin = inverse * (self.origin - pose.position);
        let direction = inverse * self.direction;
        let (mut near, mut far) = (0.0_f32, f32::MAX);
        for axis in 0..3 {
            if direction[axis].abs() < 1e-8 {
                if origin[axis] < bounds[0][axis] || origin[axis] > bounds[1][axis] {
                    return None;
                }
                continue;
            }
            let [a, b] = bounds.map(|corner| (corner[axis] - origin[axis]) / direction[axis]);
            near = near.max(a.min(b));
            far = far.min(a.max(b));
        }
        (near <= far).then_some(near)
    }

    /// Where the ray meets the ground, within reach of a drag.
    pub(crate) fn ground(&self) -> Option<Vec3> {
        self.on_plane(0.0)
    }

    /// Where the ray meets the horizontal plane at `height`, within reach of a drag.
    fn on_plane(&self, height: f32) -> Option<Vec3> {
        if self.direction.y.abs() < 1e-4 {
            return None;
        }
        let distance = (height - self.origin.y) / self.direction.y;
        (0.0..MAX_DRAG_DISTANCE)
            .contains(&distance)
            .then(|| self.origin + self.direction * distance)
    }
}

/// The nearest object under the ray, with the distance to it, without those that stand
/// around the others. Zones are not found: a ray goes through them (`Editor::zone_at` finds
/// one by its edges and label).
pub fn pick<S: EditScene>(scene: &S, ray: &Ray) -> Option<(ObjectId, f32)> {
    pick_of(scene, ray, false)
}

/// The nearest object under the ray that stands around the others (`EditScene::is_around`).
fn pick_around<S: EditScene>(scene: &S, ray: &Ray) -> Option<ObjectId> {
    pick_of(scene, ray, true).map(|(id, _)| id)
}

fn pick_of<S: EditScene>(scene: &S, ray: &Ray, around: bool) -> Option<(ObjectId, f32)> {
    scene
        .objects()
        .filter(|object| scene.is_around(object.id) == around)
        .filter_map(|object| {
            ray.hit_box(object.pose, object.bounds)
                .map(|distance| (object.id, distance))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
}

/// The point on the ground that a camera at `eye` looking at `target` sees in the middle
/// of the picture, or a point ahead of it when that is the sky or too far.
pub fn look_point(eye: Vec3, target: Vec3) -> Vec3 {
    let ray = Ray {
        origin: eye,
        direction: (target - eye).normalize_or(Vec3::X),
    };
    let ground = Vec3::new(1.0, 0.0, 1.0);
    ray.on_plane(0.0).map_or_else(
        || eye * ground + (ray.direction * ground).normalize_or(Vec3::X) * SPAWN_DISTANCE,
        |point| point * ground,
    )
}

/// The pose after one press of a moving or turning command; `None` for a turn that the
/// object does not make.
fn transformed(object: &ObjectView, command: Command) -> Option<Pose> {
    let mut new = object.pose;
    let free = object.turns == Turns::Free;
    let step = ANGLE_STEP;
    match command {
        Command::Raise => new.position.y += HEIGHT_STEP,
        Command::Lower => new.position.y -= HEIGHT_STEP,
        // Yaw about the world's vertical, roll and pitch about the object's own axes.
        Command::YawLeft => new.rotation = Quat::from_rotation_y(step) * new.rotation,
        Command::YawRight => new.rotation = Quat::from_rotation_y(-step) * new.rotation,
        Command::RollLeft if free => new.rotation *= Quat::from_rotation_x(-step),
        Command::RollRight if free => new.rotation *= Quat::from_rotation_x(step),
        Command::PitchUp if free => new.rotation *= Quat::from_rotation_z(step),
        Command::PitchDown if free => new.rotation *= Quat::from_rotation_z(-step),
        _ => return None,
    }
    new.rotation = new.rotation.normalize();
    Some(clamped(new, object.bounds))
}

/// An object being dragged, with the rest of the selection if it is part of one.
#[derive(Debug)]
struct Grab {
    object: ObjectId,
    /// Height of the grabbed point, so that it stays under the cursor.
    height: f32,
    /// From the grabbed point to the object's origin, horizontal.
    offset: Vec3,
    /// The whole selection as it was, if more than this object is dragged; else empty.
    members: Vec<Member>,
    /// Where the press was: without a movement it selects this object alone.
    press: (f64, f64),
}

/// How edit mode was to be left, for a program that decides itself what runs then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Leaving {
    /// E: goes on from where everything is.
    Resume,
    /// Enter or Play.
    Start,
}

/// The editor's state. It is inactive while the simulation runs.
pub struct Editor<S: EditScene> {
    active: bool,
    /// Whether edit mode is not left but only asked to be (`take_leaving`).
    pub(crate) asks: bool,
    leaving: Option<Leaving>,
    /// The key that comes back to edit mode, for the hints.
    pub(crate) back: &'static str,
    /// What is selected, in the order of choosing; the fields and the gizmo show the last.
    selected: Vec<ObjectId>,
    /// Where a Shift range starts.
    anchor: Option<ObjectId>,
    marquee: Option<Marquee>,
    /// What Ctrl+C kept, for Ctrl+V.
    clipboard: Vec<Copied>,
    grab: Option<Grab>,
    /// Where a left press on empty space happened.
    empty_press: Option<(f64, f64)>,
    /// What stands around the others there, for a click.
    pressed_around: Option<ObjectId>,
    history: History<S::Layout>,
    /// The gizmo tool in use.
    pub tool: Tool,
    /// What the panels show of the gizmo.
    gizmo: GizmoView,
    /// The gizmo handle being dragged; boxed to keep the editor small.
    handle: Option<Box<Drag>>,
}

impl<S: EditScene> Default for Editor<S> {
    fn default() -> Self {
        Self {
            active: false,
            asks: false,
            leaving: None,
            back: "E",
            selected: Vec::new(),
            anchor: None,
            marquee: None,
            clipboard: Vec::new(),
            grab: None,
            empty_press: None,
            pressed_around: None,
            history: History {
                undo: VecDeque::new(),
                redo: Vec::new(),
                merging: false,
            },
            tool: Tool::default(),
            gizmo: GizmoView::default(),
            handle: None,
        }
    }
}

impl<S: EditScene> Editor<S> {
    /// Whether edit mode is on; the simulation is paused then.
    pub fn active(&self) -> bool {
        self.active
    }

    /// The selected objects, to highlight; none outside edit mode.
    pub fn selection(&self) -> &[ObjectId] {
        if self.active { &self.selected } else { &[] }
    }

    /// The last chosen of the selected objects, which the fields show; `None` outside edit
    /// mode.
    pub fn selected(&self) -> Option<ObjectId> {
        self.selection().last().copied()
    }

    /// Whether `id` is selected, in edit mode.
    pub fn is_selected(&self, id: ObjectId) -> bool {
        self.selection().contains(&id)
    }

    /// Enters or leaves edit mode. Nothing in the scene changes.
    pub fn toggle(&mut self) {
        self.end_step();
        if self.active && self.asks {
            self.leaving = Some(Leaving::Resume);
            return;
        }
        self.active = !self.active;
    }

    /// How edit mode was asked to be left since the last call, once (`asks`).
    pub(crate) fn take_leaving(&mut self) -> Option<Leaving> {
        self.leaving.take()
    }

    /// An editor of the same program with nothing done in it, as for another scene.
    pub(crate) fn afresh(&self) -> Self {
        Self {
            asks: self.asks,
            back: self.back,
            ..Self::default()
        }
    }

    /// Edit mode begins or ends, whatever `asks` says. The selection and the history stay.
    pub(crate) fn set_active(&mut self, active: bool) {
        self.end_step();
        self.leaving = None;
        self.active = active;
    }

    /// Selects an object, or nothing; a drag in progress ends.
    pub fn select(&mut self, object: Option<ObjectId>) {
        self.end_step();
        self.choose_only(object);
    }

    fn choose_only(&mut self, object: Option<ObjectId>) {
        self.selected.clear();
        self.selected.extend(object);
        self.anchor = object;
    }

    fn snapshot(&self, scene: &S) -> Snapshot<S::Layout> {
        Snapshot {
            layout: scene.layout().clone(),
            passive: scene.world().passive.clone(),
            sun: None,
        }
    }

    /// Makes a change and records it for undo. Until `commit`, further changes join the
    /// same step (and need no further copy of the layout).
    fn edit(&mut self, scene: &mut S, change: impl FnOnce(&mut Self, &mut S)) {
        let before = (!self.history.merging).then(|| self.snapshot(scene));
        change(self, scene);
        if let Some(before) = before
            && (before.layout != *scene.layout() || before.passive != scene.world().passive)
        {
            self.history.push(before);
            self.history.redo.clear();
            self.history.merging = true;
        }
    }

    /// Makes a change of the scene as an undo step of its own.
    pub(crate) fn step(&mut self, scene: &mut S, change: impl FnOnce(&mut S)) {
        self.end_step();
        self.edit(scene, |_, scene| change(scene));
        self.commit();
    }

    /// Changes the sun, light and sky to `new`, as part of the current undo step (so that
    /// one drag of a control is one step). Does nothing outside edit mode.
    pub fn set_sun(&mut self, scene: &S, sun: &mut Sun, new: Sun) {
        if !self.active || *sun == new {
            return;
        }
        if !self.history.merging {
            let before = self.snapshot(scene);
            self.history.push(before);
            self.history.redo.clear();
            self.history.merging = true;
        }
        if let Some(step) = self.history.undo.back_mut() {
            step.sun.get_or_insert(*sun);
        }
        *sun = new;
    }

    /// Ends the current undo step, unless an object is being dragged.
    pub fn commit(&mut self) {
        if self.grab.is_none() && self.handle.is_none() {
            self.history.merging = false;
        }
    }

    /// Ends a drag and the current undo step, before an action of its own.
    fn end_step(&mut self) {
        self.release(None);
        self.commit();
    }

    pub fn can_undo(&self) -> bool {
        !self.history.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.history.redo.is_empty()
    }

    /// Takes back the last change of the scene or of the sun.
    /// Only in edit mode.
    pub fn undo(&mut self, scene: &mut S, sun: &mut Sun) {
        if !self.active {
            return;
        }
        self.end_step();
        let mut current = self.snapshot(scene);
        // A drag that ended where it began leaves a step that changes nothing.
        while let Some(previous) = self.history.undo.pop_back() {
            // A step holds the sun only if it changed it.
            let same_sun = previous.sun.is_none_or(|earlier| earlier == *sun);
            if previous.layout != current.layout || previous.passive != current.passive || !same_sun
            {
                if let Some(earlier) = previous.sun {
                    current.sun = Some(*sun);
                    *sun = earlier;
                }
                self.apply(scene, &previous);
                self.history.redo.push(current);
                break;
            }
        }
    }

    /// Does again what `undo` took back. Only in edit mode.
    pub fn redo(&mut self, scene: &mut S, sun: &mut Sun) {
        if !self.active {
            return;
        }
        self.end_step();
        if let Some(next) = self.history.redo.pop() {
            let mut current = self.snapshot(scene);
            if let Some(later) = next.sun {
                current.sun = Some(*sun);
                *sun = later;
            }
            self.apply(scene, &next);
            self.history.push(current);
        }
    }

    fn apply(&mut self, scene: &mut S, snapshot: &Snapshot<S::Layout>) {
        scene.set_layout(&snapshot.layout);
        scene.world_mut().passive.clone_from(&snapshot.passive);
        self.selected.retain(|&id| view(scene, id).is_some());
    }

    /// Replaces the scene with a level: objects (unused), zones and sun; nothing is
    /// selected. One undo step, which also brings the sun back.
    pub fn load_level(&mut self, scene: &mut S, level: &Level, sun: &mut Sun) {
        self.end_step();
        let mut before = self.snapshot(scene);
        before.sun = Some(*sun);
        scene.load(&level.objects);
        let world = scene.world_mut();
        world.load_passive(&level.zones, level.unknown.clone());
        if !level.parents.is_empty() {
            let parents = Parents::resolve(&level.parents, &names(scene));
            scene.world_mut().passive.parents = parents;
        }
        *sun = level.sun;
        self.choose_only(None);
        self.history.push(before);
        self.history.redo.clear();
    }

    /// Adds what the entry `addition` of the Add menu says and selects it. Does nothing
    /// outside edit mode or when there is no room for one more of its group. One undo step.
    pub fn add(&mut self, scene: &mut S, addition: usize, spawn: Spawn) {
        if !self.active || !can_add(scene, addition) {
            return;
        }
        self.end_step();
        self.edit(scene, |editor, scene| {
            if let Some(id) = scene.add(addition, spawn) {
                editor.choose_only(Some(id));
            }
        });
        self.commit();
    }

    /// Adds a model on the ground at `at` and selects it. Does nothing outside edit mode.
    /// One undo step; returns whether it was added.
    pub fn add_model(&mut self, scene: &mut S, model: ModelRef, at: Vec3) -> bool {
        if !self.active {
            return false;
        }
        self.end_step();
        let mut added = false;
        self.edit(scene, |editor, scene| {
            if let Some(id) = scene.add_model(model, at) {
                editor.choose_only(Some(id));
                added = true;
            }
        });
        self.commit();
        added
    }

    /// The group that would have fewer than it needs without the selection.
    fn short_after_delete(&self, scene: &S) -> Option<&'static Group> {
        let selected = self.selection();
        let groups = selected.iter().filter_map(|&id| view(scene, id));
        groups.map(|object| object.group).find(|group| {
            let same = selected.iter().filter(|&&id| {
                view(scene, id).is_some_and(|other| std::ptr::eq(other.group, *group))
            });
            count(scene, group) < group.least + same.count()
        })
    }

    /// Why `delete` would not remove the selection, if a group would have too few.
    pub(crate) fn delete_refusal(&self, scene: &S) -> Option<&'static str> {
        self.short_after_delete(scene).map(|group| group.needed)
    }

    /// Whether `delete` would remove the selection: not if a group would have too few.
    pub fn can_delete(&self, scene: &S) -> bool {
        !self.selection().is_empty() && self.short_after_delete(scene).is_none()
    }

    /// Deletes the selected objects, all or, if `can_delete` says no, none. Only in edit
    /// mode. One undo step.
    pub fn delete(&mut self, scene: &mut S) {
        if !self.can_delete(scene) {
            if let Some(why) = self.delete_refusal(scene) {
                log::warning("editor", format_args!("nothing deleted: {why}"));
            }
            return;
        }
        self.end_step();
        self.edit(scene, |editor, scene| {
            let mut removed = Vec::new();
            editor.selected.retain(|&id| {
                let gone = scene.world_mut().passive.zones.remove(id) || scene.remove(id);
                if gone {
                    removed.push(id);
                }
                !gone
            });
            // What was under them goes to what they were under.
            scene.world_mut().passive.parents.forget(&removed);
        });
        self.commit();
    }

    /// Moves the selected object to `position`, within the limits of the other edits; of
    /// several, their common centre. Does nothing outside edit mode. Part of the current
    /// undo step (see `commit`).
    pub fn set_position(&mut self, scene: &mut S, position: Vec3) {
        if self.selection().len() > 1 || self.leads(scene) {
            let members = set::members(scene, &self.moving(scene));
            if let Some(centre) = self.selection_centre(scene) {
                self.transform_set(scene, &members, centre, Quat::IDENTITY, position - centre);
            }
            return;
        }
        if let Some(object) = self.selected().and_then(|id| view(scene, id)) {
            let pose = Pose {
                position,
                ..object.pose
            };
            let (id, pose) = (object.id, clamped(pose, object.bounds));
            self.edit(scene, |_, scene| place(scene, id, pose));
        }
    }

    /// Turns the selected object to yaw, pitch and roll in degrees (see
    /// `placement::euler_degrees`), lifting it if it would reach into the ground. One that
    /// only turns about the vertical gets the yaw, and keeps a tilt that it has from a level
    /// file. Does nothing outside edit mode or with several objects, which are turned about
    /// their centre by the keys and the gizmo. Part of the current undo step.
    pub fn set_angles(&mut self, scene: &mut S, angles: [f32; 3]) {
        if self.selection().len() > 1 {
            return;
        }
        let leads = self.leads(scene);
        // What moves with it may only turn about the vertical.
        let free = !leads || self.all_free(scene);
        if let Some(object) = self.selected().and_then(|id| view(scene, id)) {
            let old = object.pose.rotation;
            let turns = if free { object.turns } else { Turns::Yaw };
            let rotation = match turns {
                Turns::Free => rotation_from_degrees(angles),
                Turns::Yaw => {
                    let [yaw, ..] = euler_degrees(old);
                    (Quat::from_rotation_y((angles[0] - yaw).to_radians()) * old).normalize()
                }
            };
            if leads {
                let turn = (rotation * old.inverse()).normalize();
                let centre = object.pose.position;
                let members = set::members(scene, &self.moving(scene));
                self.transform_set(scene, &members, centre, turn, Vec3::ZERO);
                return;
            }
            let pose = Pose {
                rotation,
                ..object.pose
            };
            let (id, pose) = (object.id, clamped(pose, object.bounds));
            self.edit(scene, |_, scene| place(scene, id, pose));
        }
    }

    /// Changes a property of an object, limited as its description says, in any mode. Part
    /// of the current undo step.
    pub fn set_value(&mut self, scene: &mut S, id: ObjectId, property: &str, value: Value) {
        let known = scene
            .object(id)
            .and_then(|object| object.property(property));
        let Some(value) = known.map(|property| property.limited(value)) else {
            return;
        };
        if scene.value(id, property) != Some(value) {
            self.edit(scene, |_, scene| scene.set_value(id, property, value));
        }
    }

    /// `set_value` as an undo step of its own, only in edit mode.
    pub fn choose(&mut self, scene: &mut S, id: ObjectId, property: &str, value: Value) {
        if !self.active {
            return;
        }
        self.end_step();
        self.set_value(scene, id, property, value);
        self.commit();
    }

    /// Gives an object the clip that the level loops on it, or none, as an undo step of its
    /// own, only in edit mode.
    pub fn choose_animation(&mut self, scene: &mut S, id: ObjectId, clip: Option<&str>) {
        if !self.active {
            return;
        }
        self.end_step();
        self.edit(scene, |_, scene| scene.set_animation(id, clip));
        self.commit();
    }

    /// What C centres the camera on: the selected objects, or else what the scene says.
    pub fn centre(&self, scene: &S) -> Vec3 {
        let selected = self.selected.iter().filter_map(|&id| view(scene, id));
        let centre = set::centre_of(selected.map(|object| object.pose.position));
        centre.unwrap_or_else(|| scene.centre())
    }

    /// The left button went down at `cursor`. Returns whether an object was grabbed;
    /// otherwise the button is free to orbit the camera.
    pub fn press(&mut self, scene: &S, ray: &Ray, cursor: (f64, f64)) -> bool {
        if !self.active {
            return false;
        }
        self.commit();
        let Some((object, distance)) = pick(scene, ray) else {
            self.empty_press = Some(cursor);
            self.pressed_around = pick_around(scene, ray);
            return false;
        };
        let point = ray.origin + ray.direction * distance;
        let Some(pose) = scene.object(object).map(|object| object.pose) else {
            return false;
        };
        let offset = (pose.position - point) * Vec3::new(1.0, 0.0, 1.0);
        // A press on one of several keeps them, to drag them all.
        if self.selected.len() > 1 && self.selected.contains(&object) {
            self.selected.retain(|&other| other != object);
            self.selected.push(object);
            self.anchor = Some(object);
        } else {
            self.choose_only(Some(object));
        }
        let moving = self.moving(scene);
        let members = if moving.len() > 1 {
            set::members(scene, &moving)
        } else {
            Vec::new()
        };
        self.grab = Some(Grab {
            object,
            height: point.y,
            offset,
            members,
            press: cursor,
        });
        true
    }

    /// Moves the grabbed object with the cursor.
    pub fn drag(&mut self, scene: &mut S, ray: &Ray) {
        let Some(grab) = self.grab.take() else {
            return;
        };
        self.drag_grabbed(scene, &grab, ray);
        self.grab = Some(grab);
    }

    fn drag_grabbed(&mut self, scene: &mut S, grab: &Grab, ray: &Ray) {
        let Some(point) = ray.on_plane(grab.height) else {
            return;
        };
        let Some(object) = view(scene, grab.object) else {
            return;
        };
        let (pose, target) = (object.pose, point + grab.offset);
        if let Some(start) = grab.members.iter().find(|m| m.id == grab.object) {
            let start = start.start.position;
            let by = Vec3::new(target.x - start.x, 0.0, target.z - start.z);
            let turn = Quat::IDENTITY;
            self.transform_set(scene, &grab.members, Vec3::ZERO, turn, by);
            return;
        }
        let moved = clamped(
            Pose {
                position: Vec3::new(target.x, pose.position.y, target.z),
                ..pose
            },
            object.bounds,
        );
        // Placing stops the object, so a grab without a movement must place nothing.
        if moved.position.distance(pose.position) > 1e-4 {
            self.edit(scene, |_, scene| place(scene, grab.object, moved));
        }
    }

    /// The left button went up (at `cursor`), or the drag has to end without one.
    pub fn release(&mut self, cursor: Option<(f64, f64)>) {
        // A drag is one undo step; a field being edited ends its own (see `editor_ui`).
        let grab = self.grab.take();
        if self.handle.take().is_some() || grab.is_some() {
            self.history.merging = false;
        }
        self.marquee = None;
        if let (Some(grab), Some((x, y))) = (&grab, cursor)
            && !grab.members.is_empty()
            && (grab.press.0 - x).hypot(grab.press.1 - y) < CLICK_SLOP
        {
            self.choose_only(Some(grab.object));
        }
        if let (Some((x, y)), Some((now_x, now_y))) = (self.empty_press.take(), cursor)
            && (now_x - x).hypot(now_y - y) < CLICK_SLOP
        {
            self.selected.clear();
            self.selected.extend(self.pressed_around);
        }
        self.pressed_around = None;
    }

    /// R: back to the edited layout.
    pub fn reset(&mut self, scene: &mut S) {
        self.end_step();
        scene.reset();
    }

    /// Carries out a key command on the selection; several turn about their common centre,
    /// about the axes of the last chosen. Only in edit mode.
    pub fn command(&mut self, scene: &mut S, command: Command) {
        self.commit();
        if self.selection().len() > 1 || self.leads(scene) {
            self.command_set(scene, command);
        } else if let Some(object) = self.selected().and_then(|id| view(scene, id))
            && let Some(pose) = transformed(&object, command)
        {
            let id = object.id;
            self.edit(scene, |_, scene| place(scene, id, pose));
        }
        self.commit();
    }

    fn command_set(&mut self, scene: &mut S, command: Command) {
        let Some(last) = self.selected().and_then(|id| view(scene, id)) else {
            return;
        };
        let free = self.all_free(scene);
        let own = last.pose.rotation;
        let about = |axis: Vec3, angle| Quat::from_axis_angle((own * axis).normalize(), angle);
        let (mut turn, mut by) = (Quat::IDENTITY, Vec3::ZERO);
        match command {
            Command::Raise => by.y = HEIGHT_STEP,
            Command::Lower => by.y = -HEIGHT_STEP,
            Command::YawLeft => turn = Quat::from_rotation_y(ANGLE_STEP),
            Command::YawRight => turn = Quat::from_rotation_y(-ANGLE_STEP),
            Command::RollLeft if free => turn = about(Vec3::X, -ANGLE_STEP),
            Command::RollRight if free => turn = about(Vec3::X, ANGLE_STEP),
            Command::PitchUp if free => turn = about(Vec3::Z, ANGLE_STEP),
            Command::PitchDown if free => turn = about(Vec3::Z, -ANGLE_STEP),
            _ => return,
        }
        let members = set::members(scene, &self.moving(scene));
        if let Some(centre) = self.selection_centre(scene) {
            self.transform_set(scene, &members, centre, turn, by);
        }
    }

    /// Enter: from edit mode, runs what is on screen; while running, goes back to the
    /// edited layout and runs that again. Either way the scene is set in motion.
    pub fn start(&mut self, scene: &mut S) {
        self.end_step();
        if self.active && self.asks {
            self.leaving = Some(Leaving::Start);
            return;
        }
        if self.active {
            self.toggle();
        } else {
            scene.reset();
        }
        scene.begin();
        log::info("editor", self.status(scene));
    }

    /// Backspace: the default scene, with nothing selected. Can be undone.
    pub fn restore_default(&mut self, scene: &mut S) {
        self.end_step();
        self.edit(scene, |editor, scene| {
            scene.restore_default();
            editor.selected.clear();
        });
        self.commit();
    }

    /// Mode, selection and what the scene adds, in one line.
    pub fn status(&self, scene: &S) -> String {
        let more = scene.status(self.active, self.selected());
        if !self.active {
            return format!("RUN (E edit, Enter replay, R restore, Backspace default){more}");
        }
        let selected = self.selected().and_then(|id| view(scene, id));
        let name = selected.map_or(Name::Own("nothing"), |object| object.name);
        let keys = if self.asks {
            "Enter or F1 play"
        } else {
            "E resume, Enter start"
        };
        let several = self.selection().len();
        if several > 1 {
            return format!("EDIT ({keys}) | selected: {several} objects{more}");
        }
        format!("EDIT ({keys}) | selected: {name}{more}")
    }
}

/// Whether the scene has room for what the entry `addition` of the Add menu adds.
pub(crate) fn can_add<S: EditScene>(scene: &S, addition: usize) -> bool {
    let catalog = scene.catalog();
    let entry = catalog.additions.get(addition);
    let group = entry.and_then(|entry| catalog.groups.get(catalog.group_of(entry)?));
    group.is_some_and(|group| count(scene, group) < group.most)
}

#[cfg(test)]
mod tests {
    use glam::{Mat4, camera};

    use super::toy::{
        ADD_BLOCK, ADD_LARGE, ADD_POST, ADD_SMALL, BLOCK, BLOCK_HALF, MOST_BLOCKS, MOST_ROBOTS,
        POST, ROBOT, Toy,
    };
    use super::*;
    use crate::placement::{AREA, MAX_HEIGHT, footprints_overlap};
    use crate::zone::{Zone, ZoneShape};

    /// The height of a robot on the ground.
    const REST: f32 = 0.8;

    /// A ray straight down onto (x, z).
    fn down(x: f32, z: f32) -> Ray {
        Ray {
            origin: Vec3::new(x, 30.0, z),
            direction: Vec3::NEG_Y,
        }
    }

    fn editing() -> Editor<Toy> {
        let mut editor = Editor::default();
        editor.toggle();
        editor
    }

    fn pose_of(scene: &Toy, id: ObjectId) -> Pose {
        view(scene, id).expect("the object exists").pose
    }

    fn robot(scene: &Toy) -> Pose {
        pose_of(scene, ROBOT)
    }

    fn block(scene: &Toy) -> Pose {
        pose_of(scene, BLOCK)
    }

    fn select(editor: &mut Editor<Toy>, scene: &Toy, id: ObjectId) {
        let at = pose_of(scene, id).position;
        assert!(editor.press(scene, &down(at.x, at.z), (0.0, 0.0)));
        editor.release(Some((0.0, 0.0)));
        assert_eq!(editor.selection(), [id]);
    }

    fn press(editor: &mut Editor<Toy>, scene: &mut Toy, command: Command, times: u32) {
        for _ in 0..times {
            editor.command(scene, command);
        }
    }

    fn at(x: f32, y: f32, z: f32) -> Spawn {
        Spawn {
            at: Vec3::new(x, y, z),
            facing: Vec3::X,
        }
    }

    fn names(scene: &Toy) -> Vec<String> {
        let all = scene.objects().chain(zones(scene));
        all.map(|object| object.name.to_string()).collect()
    }

    #[test]
    fn cursor_ray_matches_the_projection() {
        let (eye, target) = (Vec3::new(8.0, 5.0, -3.0), Vec3::new(0.0, 1.0, 1.0));
        let fov = 60.0_f32.to_radians();
        let ray = Ray::through_cursor(eye, target, fov, (1280.0, 720.0), (1000.0, 200.0));
        let view_projection: Mat4 =
            camera::rh::proj::directx::perspective(fov, 1280.0 / 720.0, 0.1, 500.0)
                * camera::rh::view::look_at_mat4(eye, target, Vec3::Y);
        let ndc = view_projection.project_point3(eye + ray.direction * 7.0);
        let pixel = ((ndc.x + 1.0) * 640.0, (1.0 - ndc.y) * 360.0);
        assert!((pixel.0 - 1000.0).abs() < 0.01 && (pixel.1 - 200.0).abs() < 0.01);
    }

    #[test]
    fn picking_takes_the_nearest_object_and_follows_its_turn() {
        let mut scene = Toy::default();
        let object = |ray: Ray, scene: &Toy| pick(scene, &ray).map(|(object, _)| object);
        assert_eq!(object(down(50.0, 0.0), &scene), Some(ROBOT));
        assert_eq!(object(down(-0.5, 7.0), &scene), Some(BLOCK));
        assert_eq!(object(down(3.0, -4.5), &scene), Some(POST));
        assert_eq!(object(down(20.0, 20.0), &scene), None);
        // Along the ground towards -x: the robot hides the block.
        let level = Ray {
            origin: Vec3::new(60.0, 1.0, 0.0),
            direction: Vec3::NEG_X,
        };
        assert_eq!(object(level, &scene), Some(ROBOT));
        // A quarter turn swaps the block's long and short sides.
        let mut turned = block(&scene);
        turned.rotation = Quat::from_rotation_y(PI * 0.5);
        scene.place(BLOCK, turned);
        assert_eq!(object(down(-0.5, 7.0), &scene), None);
        assert_eq!(object(down(6.0, 0.0), &scene), Some(BLOCK));
    }

    #[test]
    fn dragging_keeps_the_grabbed_point_under_the_cursor() {
        let mut scene = Toy::default();
        let mut editor = editing();
        let eye = Vec3::new(60.0, 10.0, 8.0);
        let towards = |point: Vec3| Ray {
            origin: eye,
            direction: (point - eye).normalize(),
        };
        let start = robot(&scene).position;
        // A point on its top, off its centre.
        let ray = towards(start + Vec3::new(1.0, 0.56, 0.3));
        assert!(editor.press(&scene, &ray, (0.0, 0.0)));
        let (_, distance) = pick(&scene, &ray).expect("hit");
        let point = ray.origin + ray.direction * distance;
        editor.drag(&mut scene, &ray);
        assert_eq!(scene.placed, 0, "no jump");
        let moved = point + Vec3::new(-20.0, 0.0, 5.0);
        editor.drag(&mut scene, &towards(moved));
        let now = robot(&scene).position;
        assert!(
            now.distance(start + Vec3::new(-20.0, 0.0, 5.0)) < 1e-3,
            "{now}"
        );
        // Above the horizon: stays.
        editor.drag(&mut scene, &towards(eye + Vec3::new(-1.0, 0.5, 0.0)));
        assert_eq!(robot(&scene).position, now);
        editor.release(None);
        editor.drag(&mut scene, &towards(point));
        assert_eq!(robot(&scene).position, now);
    }

    #[test]
    fn a_click_on_empty_ground_deselects_and_an_orbit_drag_does_not() {
        let scene = Toy::default();
        let mut editor = editing();
        select(&mut editor, &scene, POST);
        assert!(!editor.press(&scene, &down(30.0, 30.0), (10.0, 10.0)));
        editor.release(Some((90.0, 10.0)));
        assert_eq!(editor.selected(), Some(POST));
        assert!(!editor.press(&scene, &down(30.0, 30.0), (10.0, 10.0)));
        editor.release(Some((11.0, 10.0)));
        assert_eq!(editor.selected(), None);
    }

    #[test]
    fn keys_move_and_turn_above_the_ground() {
        let mut scene = Toy::default();
        let mut editor = editing();
        select(&mut editor, &scene, ROBOT);
        press(&mut editor, &mut scene, Command::Lower, 10);
        assert!((robot(&scene).position.y - REST).abs() < 1e-5);
        press(&mut editor, &mut scene, Command::Raise, 4);
        assert!((robot(&scene).position.y - REST - 1.0).abs() < 1e-5);
        press(&mut editor, &mut scene, Command::RollRight, 12);
        assert!((robot(&scene).rotation * Vec3::Y).y < -0.999);
        // Upside down its top is what stands on the ground.
        press(&mut editor, &mut scene, Command::Lower, 40);
        assert!((robot(&scene).position.y - 0.6).abs() < 1e-4);
        press(&mut editor, &mut scene, Command::Raise, 200);
        assert_eq!(robot(&scene).position.y, MAX_HEIGHT);
        // Blocks only yaw.
        select(&mut editor, &scene, BLOCK);
        press(&mut editor, &mut scene, Command::RollRight, 1);
        press(&mut editor, &mut scene, Command::PitchUp, 1);
        assert_eq!(block(&scene).rotation, Quat::IDENTITY);
        press(&mut editor, &mut scene, Command::YawLeft, 6);
        assert!((block(&scene).rotation * Vec3::X).z < -0.999);
        press(&mut editor, &mut scene, Command::Lower, 1);
        assert_eq!(block(&scene).position.y, BLOCK_HALF.y);
    }

    #[test]
    fn euler_angles_follow_the_keys_and_round_trip() {
        let mut scene = Toy::default();
        let mut editor = editing();
        select(&mut editor, &scene, ROBOT);
        editor.set_angles(&mut scene, [30.0, 0.0, 0.0]);
        let mut after = |command| {
            press(&mut editor, &mut scene, command, 1);
            euler_degrees(robot(&scene).rotation)
        };
        let close = |a: [f32; 3], e: [f32; 3]| {
            let mut pairs = a.iter().zip(e);
            assert!(pairs.all(|(a, e)| (a - e).abs() < 0.01), "{a:?} {e:?}");
        };
        close(after(Command::YawLeft), [45.0, 0.0, 0.0]);
        close(after(Command::PitchUp), [45.0, 15.0, 0.0]);
        close(after(Command::RollRight), [45.0, 15.0, 15.0]);
        for angles in [
            [-170.0, -80.0, 120.0],
            [180.0, 0.0, 180.0],
            [10.0, 89.0, -5.0],
        ] {
            let rotation = rotation_from_degrees(angles);
            let back = rotation_from_degrees(euler_degrees(rotation));
            assert!(rotation.angle_between(back) < 2e-3, "{angles:?}");
        }
    }

    #[test]
    fn fields_obey_the_limits_and_need_a_selection_in_edit_mode() {
        let mut scene = Toy::default();
        let mut editor = editing();
        let start = scene.layout.clone();
        editor.set_position(&mut scene, Vec3::ZERO);
        editor.set_angles(&mut scene, [0.0, 0.0, 180.0]);
        assert_eq!(scene.layout, start);
        editor.select(Some(ROBOT));
        editor.set_position(&mut scene, Vec3::new(500.0, -3.0, -500.0));
        assert_eq!(robot(&scene).position, Vec3::new(AREA, REST, -AREA));
        editor.set_position(&mut scene, Vec3::new(0.0, 100.0, 0.0));
        assert_eq!(robot(&scene).position.y, MAX_HEIGHT);
        editor.set_position(&mut scene, Vec3::ZERO);
        editor.set_angles(&mut scene, [0.0, 0.0, 180.0]);
        assert!(robot(&scene).position.y >= REST - 1e-4);
        editor.set_value(&mut scene, ROBOT, "speed", Value::Integer(900));
        assert_eq!(scene.value(ROBOT, "speed"), Some(Value::Integer(150)));
        editor.toggle();
        let paused = scene.layout.clone();
        editor.set_position(&mut scene, Vec3::ZERO);
        editor.choose(&mut scene, ROBOT, "size", Value::Choice(1));
        assert_eq!(scene.layout, paused);
    }

    #[test]
    fn nothing_moves_outside_edit_mode() {
        let mut scene = Toy::default();
        let mut editor = editing();
        select(&mut editor, &scene, ROBOT);
        editor.toggle();
        assert_eq!((editor.selected(), editor.selection().len()), (None, 0));
        press(&mut editor, &mut scene, Command::Raise, 1);
        assert!(!editor.press(&scene, &down(50.0, 0.0), (0.0, 0.0)));
        editor.add(&mut scene, ADD_BLOCK, at(0.0, 0.0, 0.0));
        editor.delete(&mut scene);
        assert_eq!(scene.layout, Toy::default().layout);
    }

    #[test]
    fn objects_are_added_and_deleted_within_the_limits_of_their_group() {
        let mut scene = Toy::default();
        let mut editor = editing();
        assert_eq!(names(&scene), ["small robot 1", "block 1", "post 1"]);
        editor.add(&mut scene, ADD_BLOCK, at(500.0, 7.0, 3.0));
        let added = editor.selected().expect("selected");
        assert_eq!(
            pose_of(&scene, added).position,
            Vec3::new(AREA, BLOCK_HALF.y, 3.0)
        );
        // Deleting an earlier one changes neither the other's identity nor its name.
        editor.select(Some(BLOCK));
        editor.delete(&mut scene);
        assert_eq!(editor.selected(), None);
        assert_eq!(names(&scene), ["small robot 1", "post 1", "block 2"]);
        assert_eq!(
            view(&scene, added).map(|o| o.name.to_string()),
            Some("block 2".into())
        );
        // The group of robots needs one.
        editor.select(Some(ROBOT));
        assert!(!editor.can_delete(&scene));
        editor.delete(&mut scene);
        assert_eq!(names(&scene)[0], "small robot 1");
        for _ in 0..MOST_BLOCKS + 3 {
            editor.add(&mut scene, ADD_POST, at(30.0, 0.0, 30.0));
        }
        assert_eq!(count(&scene, &toy::CATALOG.groups[1]), MOST_BLOCKS);
        assert!(!can_add(&scene, ADD_BLOCK) && can_add(&scene, ADD_SMALL));
        assert!(!can_add(&scene, toy::CATALOG.additions.len()));
        for _ in 0..MOST_ROBOTS + 3 {
            editor.add(&mut scene, ADD_LARGE, at(0.0, 0.0, 0.0));
        }
        let robots = scene.objects().filter(|o| o.turns == Turns::Free);
        let robots: Vec<_> = robots.map(|o| (o.pose, o.bounds)).collect();
        assert_eq!(robots.len(), MOST_ROBOTS);
        for (i, a) in robots.iter().enumerate() {
            assert!(robots[i + 1..].iter().all(|b| !footprints_overlap(*a, *b)));
        }
        // With another one the first may go.
        editor.select(Some(ROBOT));
        assert!(editor.can_delete(&scene));
    }

    #[test]
    fn undo_and_redo_cover_every_kind_of_edit() {
        let mut scene = Toy::default();
        let mut editor = editing();
        let mut sun = Sun::default();
        let mut states = vec![editor.snapshot(&scene)];
        let mut done = |editor: &mut Editor<Toy>, scene: &Toy| {
            editor.commit();
            states.push(editor.snapshot(scene));
        };
        editor.add(&mut scene, ADD_POST, at(20.0, 0.0, 9.0));
        done(&mut editor, &scene);
        press(&mut editor, &mut scene, Command::YawLeft, 1);
        done(&mut editor, &scene);
        editor.select(Some(BLOCK));
        editor.delete(&mut scene);
        done(&mut editor, &scene);
        editor.set_value(&mut scene, ROBOT, "arms", Value::Integers([1, 2, 3]));
        done(&mut editor, &scene);
        editor.choose(&mut scene, ROBOT, "size", Value::Choice(1));
        done(&mut editor, &scene);
        editor.select(Some(ROBOT));
        editor.set_angles(&mut scene, [20.0, 0.0, 0.0]);
        done(&mut editor, &scene);
        editor.restore_default(&mut scene);
        done(&mut editor, &scene);
        for expected in states.iter().rev().skip(1) {
            editor.undo(&mut scene, &mut sun);
            assert_eq!(&editor.snapshot(&scene), expected);
        }
        assert!(!editor.can_undo() && editor.can_redo());
        editor.undo(&mut scene, &mut sun);
        assert_eq!(editor.snapshot(&scene), states[0]);
        for expected in &states[1..] {
            editor.redo(&mut scene, &mut sun);
            assert_eq!(&editor.snapshot(&scene), expected);
        }
        assert!(!editor.can_redo());
        // A new change forgets what was undone.
        editor.undo(&mut scene, &mut sun);
        editor.select(Some(ROBOT));
        press(&mut editor, &mut scene, Command::Raise, 1);
        assert!(!editor.can_redo());
    }

    #[test]
    fn a_change_of_the_sun_or_sky_is_undone_drag_by_drag() {
        let mut scene = Toy::default();
        let mut editor = editing();
        let mut sun = Sun::default();
        let with = |strength: f32| {
            let mut sun = Sun::default();
            sun.environment.sun_strength = strength;
            sun
        };
        // One drag of a slider, then one of another control.
        for strength in [1.5, 2.0, 2.5] {
            editor.set_sun(&scene, &mut sun, with(strength));
        }
        editor.commit();
        let mut foggy = with(2.5);
        foggy.environment.fog.on = true;
        editor.set_sun(&scene, &mut sun, foggy);
        editor.commit();
        // Setting what is there is no step.
        editor.set_sun(&scene, &mut sun, foggy);
        editor.undo(&mut scene, &mut sun);
        assert_eq!(sun, with(2.5));
        editor.undo(&mut scene, &mut sun);
        assert_eq!(sun, Sun::default());
        assert!(!editor.can_undo());
        editor.redo(&mut scene, &mut sun);
        editor.redo(&mut scene, &mut sun);
        assert_eq!(sun, foggy);
        // A drag that ends where it began leaves nothing to take back before the last step.
        editor.set_sun(&scene, &mut sun, with(1.0));
        editor.set_sun(&scene, &mut sun, foggy);
        editor.commit();
        editor.undo(&mut scene, &mut sun);
        assert_eq!(sun, with(2.5));
        // Outside edit mode nothing changes.
        editor.toggle();
        editor.set_sun(&scene, &mut sun, Sun::default());
        assert_eq!(sun, with(2.5));
    }

    #[test]
    fn one_drag_is_one_undo_step_and_history_is_bounded() {
        let mut scene = Toy::default();
        let mut editor = editing();
        let mut sun = Sun::default();
        let start = block(&scene);
        assert!(editor.press(&scene, &down(-0.5, 7.0), (0.0, 0.0)));
        for x in 1..20 {
            editor.drag(&mut scene, &down(x as f32, 7.0));
            // The panels end steps every frame, but not in the middle of a drag.
            editor.commit();
        }
        editor.release(None);
        editor.undo(&mut scene, &mut sun);
        assert_eq!(block(&scene), start);
        assert!(!editor.can_undo());
        // A field drag: changes without a commit between them.
        editor.select(Some(BLOCK));
        for x in 1..20 {
            editor.set_position(&mut scene, Vec3::new(x as f32, 1.5, 0.0));
        }
        editor.commit();
        editor.undo(&mut scene, &mut sun);
        assert_eq!(block(&scene), start);
        assert!(!editor.can_undo());
        for _ in 0..HISTORY_LIMIT + 10 {
            press(&mut editor, &mut scene, Command::YawLeft, 1);
        }
        assert_eq!(editor.history.undo.len(), HISTORY_LIMIT);
    }

    #[test]
    fn a_choice_is_a_step_of_its_own_and_asking_for_the_same_is_none() {
        let mut scene = Toy::default();
        let mut editor = editing();
        let mut sun = Sun::default();
        editor.select(Some(ROBOT));
        // Turned onto its top, a large one stands higher.
        editor.set_angles(&mut scene, [0.0, 0.0, 180.0]);
        editor.set_position(&mut scene, Vec3::ZERO);
        editor.choose(&mut scene, ROBOT, "size", Value::Choice(1));
        assert_eq!(names(&scene)[0], "large robot 1");
        assert!(
            editor
                .status(&scene)
                .contains("selected: large robot 1 | toy")
        );
        assert!((robot(&scene).position.y - 0.9).abs() < 1e-4);
        editor.choose(&mut scene, ROBOT, "size", Value::Choice(1));
        // Not one of the options, not a property, not an object.
        editor.choose(&mut scene, ROBOT, "legs", Value::Integer(4));
        editor.choose(&mut scene, BLOCK, "size", Value::Choice(1));
        editor.choose(&mut scene, ObjectId::from_raw(99), "size", Value::Choice(1));
        editor.undo(&mut scene, &mut sun);
        assert_eq!(names(&scene)[0], "small robot 1");
        assert!((robot(&scene).position.y - 0.6).abs() < 1e-4);
        editor.undo(&mut scene, &mut sun);
        assert!(!editor.can_undo());
        // What only one can have is taken from the one that had it, and undo gives it back.
        editor.add(&mut scene, ADD_SMALL, at(20.0, 0.0, 0.0));
        let added = editor.selected().expect("selected");
        editor.choose(&mut scene, added, "leads", Value::Flag(true));
        let leads = |scene: &Toy, id| scene.value(id, "leads") == Some(Value::Flag(true));
        assert!(leads(&scene, added) && !leads(&scene, ROBOT));
        editor.undo(&mut scene, &mut sun);
        assert!(leads(&scene, ROBOT) && !leads(&scene, added));
    }

    #[test]
    fn zones_are_moved_turned_deleted_and_brought_back_but_not_picked() {
        let mut scene = Toy::default();
        let mut editor = editing();
        let mut sun = Sun::default();
        let zone = Zone {
            name: "start".to_string(),
            pose: Pose {
                position: Vec3::new(20.0, 1.0, 20.0),
                rotation: Quat::IDENTITY,
            },
            shape: ZoneShape::Box {
                half_extents: Vec3::ONE,
            },
        };
        let level = Level {
            zones: vec![zone.clone()],
            ..capture(&scene, sun)
        };
        editor.load_level(&mut scene, &level, &mut sun);
        assert_eq!(capture(&scene, sun), level);
        assert_eq!(names(&scene).last().map(String::as_str), Some("start"));
        let id = zones(&scene).next().expect("the zone").id;
        assert_eq!(pick(&scene, &down(20.0, 20.0)), None);
        editor.select(Some(id));
        editor.command(&mut scene, Command::Raise);
        editor.command(&mut scene, Command::PitchUp);
        editor.set_angles(&mut scene, [90.0, 30.0, 30.0]);
        editor.commit();
        let [yaw, pitch, roll] = euler_degrees(pose_of(&scene, id).rotation);
        assert!((yaw - 90.0).abs() < 0.01 && pitch.abs() + roll.abs() < 0.01);
        assert_eq!(pose_of(&scene, id).position, Vec3::new(20.0, 1.25, 20.0));
        assert!(editor.status(&scene).contains("selected: start"));
        editor.delete(&mut scene);
        assert_eq!((zones(&scene).count(), editor.selected()), (0, None));
        for _ in 0..3 {
            editor.undo(&mut scene, &mut sun);
        }
        assert_eq!(capture(&scene, sun), level);
        // The step before is the loading: then there was no zone.
        editor.undo(&mut scene, &mut sun);
        assert_eq!(names(&scene), ["small robot 1", "block 1", "post 1"]);
        assert!(!editor.can_undo());
    }

    #[test]
    fn enter_sets_the_scene_in_motion_and_leaves_edit_mode() {
        let mut scene = Toy::default();
        let mut editor = editing();
        editor.start(&mut scene);
        assert_eq!((editor.active(), scene.begun), (false, 1));
        assert!(editor.status(&scene).starts_with("RUN"));
        editor.start(&mut scene);
        assert_eq!((editor.active(), scene.begun), (false, 2));
    }

    #[test]
    fn new_objects_go_where_the_camera_looks() {
        let at = look_point(Vec3::new(10.0, 5.0, 0.0), Vec3::new(5.0, 0.0, 2.0));
        assert!(at.distance(Vec3::new(5.0, 0.0, 2.0)) < 1e-4, "{at}");
        let at = look_point(Vec3::new(10.0, 5.0, 0.0), Vec3::new(9.0, 6.0, 0.0));
        assert!(at.distance(Vec3::new(-10.0, 0.0, 0.0)) < 1e-4, "{at}");
    }
}
