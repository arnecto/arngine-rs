//! Copy, paste and duplicate. The clipboard is the editor's own, not the system's: what it
//! holds are objects as a level file has them, and zones. Copies get new ids and numbers and
//! every property of the original, but not what only one object can have. They are put where
//! they overlap nothing of their sort, keeping their places relative to each other.
//!
//! What is under a copied object is copied with it, and the copies are under each other as
//! the originals are. A copy of something under an object that is not copied is under that
//! object too, as long as it is there.

use std::f32::consts::TAU;

use glam::Vec3;

use super::set::{self, Member};
use super::{EditScene, Editor, count, zones};
use crate::base::Pose;
use crate::level::LevelObject;
use crate::log;
use crate::object::Group;
use crate::placement::footprints_overlap;
use crate::world::ObjectId;
use crate::zone::{self, Zone};

/// How far from where they are wanted copies are looked for a free place, in metres, and in
/// how many directions.
const FARTHEST: u16 = 30;
const DIRECTIONS: u16 = 16;

/// One thing of the clipboard.
#[derive(Clone, Debug)]
pub(super) enum Clip {
    Object(LevelObject),
    Zone(Zone),
}

/// A `Clip` with its place in the hierarchy it was taken from.
#[derive(Clone, Debug)]
pub(super) struct Copied {
    clip: Clip,
    id: ObjectId,
    parent: Option<ObjectId>,
    /// It was selected, not only under what was: its copy is selected.
    chosen: bool,
}

impl Clip {
    fn pose(&self) -> Pose {
        match self {
            Self::Object(object) => object.pose,
            Self::Zone(zone) => zone.pose,
        }
    }

    fn bounds(&self) -> [Vec3; 2] {
        match self {
            Self::Object(object) => (object.kind.bounds)(&object.values),
            Self::Zone(zone) => zone.bounds(),
        }
    }
}

impl<S: EditScene> Editor<S> {
    /// The selected objects and zones and all under them, in the order of the object list.
    fn copied(&self, scene: &S) -> Vec<Copied> {
        let moving = self.moving(scene);
        let passive = &scene.world().passive;
        let copied = |id, clip| Copied {
            clip,
            id,
            parent: passive.parents.get(id),
            chosen: self.is_selected(id),
        };
        let objects = scene.objects().filter(|object| moving.contains(&object.id));
        let objects = objects.filter_map(|object| {
            let copy = scene.object_copy(object.id)?;
            Some(copied(object.id, Clip::Object(copy)))
        });
        let zones = passive.zones.iter();
        let zones = zones.filter(|(id, _)| moving.contains(id));
        objects
            .chain(zones.map(|(id, zone)| copied(id, Clip::Zone(zone.clone()))))
            .collect()
    }

    /// Whether there is something to paste.
    pub fn can_paste(&self) -> bool {
        self.active && !self.clipboard.is_empty()
    }

    /// Ctrl+C: keeps the selection for `paste`. Nothing without a selection, which leaves
    /// what was kept. Only in edit mode.
    pub fn copy(&mut self, scene: &S) {
        if !self.selection().is_empty() {
            self.clipboard = self.copied(scene);
        }
    }

    /// Ctrl+V: adds what was copied around `at` on the ground, or at the nearest free place,
    /// and selects it. One undo step; nothing if a group has no room for all of it.
    pub fn paste(&mut self, scene: &mut S, at: Vec3) {
        if !self.can_paste() {
            return;
        }
        let clipboard = std::mem::take(&mut self.clipboard);
        let positions = clipboard.iter().map(|copied| copied.clip.pose().position);
        if let Some(centre) = set::centre_of(positions) {
            let by = Vec3::new(at.x - centre.x, 0.0, at.z - centre.z);
            self.insert_copies(scene, &clipboard, by);
        }
        self.clipboard = clipboard;
    }

    /// Ctrl+D: copies of the selection beside it, selected. The clipboard is left as it is.
    pub fn duplicate(&mut self, scene: &mut S) {
        if !self.selection().is_empty() {
            let copies = self.copied(scene);
            self.insert_copies(scene, &copies, Vec3::ZERO);
        }
    }

    fn insert_copies(&mut self, scene: &mut S, copied: &[Copied], by: Vec3) {
        let clips: Vec<Clip> = copied.iter().map(|copied| copied.clip.clone()).collect();
        let clips = clips.as_slice();
        if let Some(group) = full_group(scene, clips) {
            log::warning(
                "editor",
                format_args!(
                    "nothing added: there is room for {} {} only",
                    group.most.saturating_sub(count(scene, group)),
                    group.many
                ),
            );
            return;
        }
        let poses = free_poses(scene, clips, by);
        self.end_step();
        self.edit(scene, |editor, scene| {
            editor.choose_only(None);
            let mut added = Vec::with_capacity(clips.len());
            for (clip, &pose) in clips.iter().zip(&poses) {
                let id = match clip {
                    Clip::Object(object) => scene.insert_copy(&LevelObject {
                        pose,
                        ..object.clone()
                    }),
                    Clip::Zone(zone) => {
                        let zone = Zone {
                            pose,
                            ..zone.clone()
                        };
                        let world = scene.world_mut();
                        world.passive.zones.add(zone, &mut world.ids)
                    }
                };
                added.push(id);
            }
            for (original, &id) in copied.iter().zip(&added) {
                let Some(id) = id else {
                    continue;
                };
                if original.chosen {
                    editor.selected.push(id);
                }
                let Some(parent) = original.parent else {
                    continue;
                };
                // The copy of the parent, else the parent itself if it is still there.
                let at = copied.iter().position(|other| other.id == parent);
                let parent = match at {
                    Some(at) => added[at],
                    None => super::view(scene, parent).map(|object| object.id),
                };
                scene.world_mut().passive.parents.set(id, parent);
            }
            editor.anchor = editor.selected.last().copied();
        });
        self.commit();
    }
}

/// The first group that has no room for all of `clips`.
fn full_group<S: EditScene>(scene: &S, clips: &[Clip]) -> Option<&'static Group> {
    let groups = scene.catalog().groups;
    let group_of = |clip: &Clip| match clip {
        Clip::Object(object) => groups.get(object.kind.group),
        Clip::Zone(_) => Some(&zone::GROUP),
    };
    clips.iter().filter_map(group_of).find(|&group| {
        let same = |clip: &&Clip| group_of(clip).is_some_and(|other| std::ptr::eq(other, group));
        count(scene, group) + clips.iter().filter(same).count() > group.most
    })
}

/// Where the copies go: moved by `by` as a set within the limits, else to the nearest place
/// around that where objects overlap no object and zones no zone. If there is none, they go
/// where they are wanted.
fn free_poses<S: EditScene>(scene: &S, clips: &[Clip], by: Vec3) -> Vec<Pose> {
    let members: Vec<Member> = clips
        .iter()
        .map(|clip| Member {
            id: ObjectId::GROUND,
            start: clip.pose(),
            bounds: clip.bounds(),
        })
        .collect();
    let footprint = |object: super::ObjectView| (object.pose, object.bounds);
    let objects: Vec<_> = scene.objects().map(footprint).collect();
    let zones: Vec<_> = zones(scene).map(footprint).collect();
    let moved = |offset: Vec3| set::fitted(&members, by + offset);
    let free = |poses: &[Pose]| {
        clips.iter().zip(poses).all(|(clip, &pose)| {
            let others = match clip {
                Clip::Object(_) => &objects,
                Clip::Zone(_) => &zones,
            };
            let new = (pose, clip.bounds());
            !others.iter().any(|&other| footprints_overlap(new, other))
        })
    };
    let around = (1..=FARTHEST).flat_map(|radius| {
        (0..DIRECTIONS).map(move |step| {
            let angle = f32::from(step) / f32::from(DIRECTIONS) * TAU;
            Vec3::new(angle.cos(), 0.0, angle.sin()) * f32::from(radius)
        })
    });
    std::iter::once(Vec3::ZERO)
        .chain(around)
        .filter_map(moved)
        .find(|poses| free(poses))
        .or_else(|| moved(Vec3::ZERO))
        .unwrap_or_else(|| members.iter().map(|member| member.start).collect())
}

#[cfg(test)]
mod tests {
    use super::super::toy::{ADD_BLOCK, BLOCK, MOST_BLOCKS, POST, ROBOT, Toy};
    use super::super::{Spawn, view};
    use super::*;
    use crate::object::Value;
    use crate::sun::Sun;

    fn editing() -> Editor<Toy> {
        let mut editor = Editor::default();
        editor.toggle();
        editor
    }

    fn pose_of(scene: &Toy, id: ObjectId) -> Pose {
        view(scene, id).expect("the object exists").pose
    }

    fn overlaps(scene: &Toy, a: ObjectId, b: ObjectId) -> bool {
        let of = |id| view(scene, id).map(|object| (object.pose, object.bounds));
        footprints_overlap(of(a).expect("a"), of(b).expect("b"))
    }

    #[test]
    fn duplicates_are_new_objects_with_the_same_properties_beside_the_originals() {
        let mut scene = Toy::default();
        let mut editor = editing();
        let mut sun = Sun::default();
        editor.choose(&mut scene, ROBOT, "speed", Value::Integer(70));
        let start = scene.layout.clone();
        editor.select(Some(ROBOT));
        editor.duplicate(&mut scene);
        let copy = editor.selected().expect("the copy is selected");
        assert_ne!(copy, ROBOT);
        assert_eq!(scene.value(copy, "speed"), Some(Value::Integer(70)));
        // Only one leads.
        assert_eq!(scene.value(copy, "leads"), Some(Value::Flag(false)));
        assert_eq!(scene.value(ROBOT, "leads"), Some(Value::Flag(true)));
        let name = view(&scene, copy).expect("there").name.to_string();
        assert_eq!(name, "small robot 2");
        assert!(!overlaps(&scene, ROBOT, copy));
        assert!(!editor.can_paste(), "a duplicate is not kept");
        editor.undo(&mut scene, &mut sun);
        assert_eq!(scene.layout, start);
    }

    #[test]
    fn a_paste_keeps_the_places_relative_to_each_other_around_the_point() {
        let mut scene = Toy::default();
        let mut editor = editing();
        let mut sun = Sun::default();
        let start = scene.layout.clone();
        let apart = pose_of(&scene, POST).position - pose_of(&scene, BLOCK).position;
        editor.toggle_selected(POST);
        editor.toggle_selected(BLOCK);
        editor.copy(&scene);
        editor.select(None);
        // Nothing to copy leaves what was kept.
        editor.copy(&scene);
        let at = Vec3::new(30.0, 0.0, -30.0);
        editor.paste(&mut scene, at);
        let &[block, post] = editor.selection() else {
            panic!("two copies: {:?}", editor.selection());
        };
        let (block, post) = (pose_of(&scene, block), pose_of(&scene, post));
        assert!((post.position - block.position).distance(apart) < 1e-4);
        let middle = (post.position + block.position) * 0.5;
        assert!(
            (middle.x - at.x).abs() + (middle.z - at.z).abs() < 1e-4,
            "{middle}"
        );
        editor.undo(&mut scene, &mut sun);
        assert_eq!(scene.layout, start);
        // Outside the area it comes to the edge, whole.
        editor.paste(&mut scene, Vec3::new(500.0, 0.0, 0.0));
        let positions: Vec<Vec3> = editor
            .selection()
            .iter()
            .map(|&id| pose_of(&scene, id).position)
            .collect();
        assert!((positions[1] - positions[0]).distance(apart) < 1e-4);
        assert!(
            positions
                .iter()
                .all(|p| p.x <= crate::placement::AREA + 1e-4)
        );
    }

    #[test]
    fn a_paste_past_a_limit_changes_nothing() {
        let mut scene = Toy::default();
        let mut editor = editing();
        let mut sun = Sun::default();
        let spawn = Spawn {
            at: Vec3::new(20.0, 0.0, 20.0),
            facing: Vec3::X,
        };
        for _ in 2..MOST_BLOCKS - 1 {
            editor.add(&mut scene, ADD_BLOCK, spawn);
        }
        editor.toggle_selected(BLOCK);
        editor.toggle_selected(POST);
        editor.copy(&scene);
        let full = scene.layout.clone();
        let steps = editor.history.undo.len();
        // There is room for one block, not for two: neither comes.
        editor.paste(&mut scene, Vec3::ZERO);
        editor.duplicate(&mut scene);
        assert_eq!(scene.layout, full);
        assert_eq!(editor.history.undo.len(), steps);
        // Outside edit mode nothing comes either.
        editor.select(Some(POST));
        editor.toggle();
        editor.duplicate(&mut scene);
        editor.paste(&mut scene, Vec3::ZERO);
        assert_eq!(scene.layout, full);
        editor.redo(&mut scene, &mut sun);
    }
}
