//! The hierarchy in the editor (`hierarchy`): putting objects under one another, and what
//! moves along. A move or turn of an object takes all under it, as one set with the rules of
//! `set`; what is both selected and under a selected object moves once.

use super::{EditScene, Editor, view, zones};
use crate::log;
use crate::world::ObjectId;

impl<S: EditScene> Editor<S> {
    /// What a move of the selection moves: the selection, then all under it.
    pub(super) fn moving(&self, scene: &S) -> Vec<ObjectId> {
        let selected = self.selection();
        let mut moving = selected.to_vec();
        let parents = &scene.world().passive.parents;
        if !parents.is_empty() {
            let all = scene.objects().chain(zones(scene)).map(|object| object.id);
            moving.extend(
                all.filter(|&id| !selected.contains(&id) && parents.is_under(id, selected)),
            );
        }
        moving
    }

    /// Whether something that is not selected is under the selection.
    pub(super) fn leads(&self, scene: &S) -> bool {
        let selected = self.selection();
        scene.world().passive.parents.iter().any(|(child, parent)| {
            selected.contains(&parent) && !selected.contains(&child) && view(scene, child).is_some()
        })
    }

    /// Puts `children` under `parent`, or under nothing, without moving them. What of
    /// `children` is under another of them stays where it is in that one. Refused, as a
    /// whole, if `parent` is one of them or under one. One undo step, only in edit mode;
    /// returns whether it was done.
    pub fn set_parent(
        &mut self,
        scene: &mut S,
        children: &[ObjectId],
        parent: Option<ObjectId>,
    ) -> bool {
        if !self.active || parent.is_some_and(|parent| view(scene, parent).is_none()) {
            return false;
        }
        let parents = &scene.world().passive.parents;
        let top: Vec<ObjectId> = children
            .iter()
            .copied()
            .filter(|&child| !parents.is_under(child, children) && view(scene, child).is_some())
            .collect();
        if parent.is_some_and(|parent| top.contains(&parent) || parents.is_under(parent, &top)) {
            log::warning(
                "editor",
                format_args!("an object cannot be under itself or under its own child"),
            );
            return false;
        }
        self.end_step();
        self.edit(scene, |_, scene| {
            let parents = &mut scene.world_mut().passive.parents;
            for &child in &top {
                parents.set(child, parent);
            }
        });
        self.commit();
        true
    }

    /// Whether something selected has a parent.
    pub fn can_unparent(&self, scene: &S) -> bool {
        let parents = &scene.world().passive.parents;
        let mut selected = self.selection().iter();
        selected.any(|&id| parents.get(id).is_some())
    }

    /// Takes every selected object out from under its parent. One undo step.
    pub fn unparent(&mut self, scene: &mut S) {
        if !self.active {
            return;
        }
        self.end_step();
        self.edit(scene, |editor, scene| {
            let parents = &mut scene.world_mut().passive.parents;
            for &id in &editor.selected {
                parents.set(id, None);
            }
        });
        self.commit();
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::FRAC_PI_2;

    use glam::{Quat, Vec3};

    use super::super::toy::{ADD_BLOCK, BLOCK, POST, ROBOT, Toy};
    use super::super::{Command, Spawn, capture};
    use super::*;
    use crate::base::Pose;
    use crate::placement::AREA;
    use crate::sun::Sun;

    fn editing() -> (Editor<Toy>, Toy, Sun) {
        let mut editor = Editor::default();
        editor.toggle();
        (editor, Toy::default(), Sun::default())
    }

    fn pose_of(scene: &Toy, id: ObjectId) -> Pose {
        view(scene, id).expect("the object exists").pose
    }

    fn parent_of(scene: &Toy, id: ObjectId) -> Option<ObjectId> {
        scene.world.passive.parents.get(id)
    }

    fn close(a: Vec3, b: Vec3) {
        assert!(a.distance(b) < 1e-4, "{a} {b}");
    }

    #[test]
    fn a_parent_is_one_step_that_moves_nothing_and_no_circle_is_made() {
        let (mut editor, mut scene, mut sun) = editing();
        let layout = scene.layout.clone();
        assert!(editor.set_parent(&mut scene, &[POST], Some(BLOCK)));
        assert!(editor.set_parent(&mut scene, &[ROBOT], Some(POST)));
        assert_eq!(scene.layout, layout);
        // Itself, its child, its child's child.
        for parent in [BLOCK, POST, ROBOT] {
            assert!(!editor.set_parent(&mut scene, &[BLOCK], Some(parent)));
        }
        assert_eq!(parent_of(&scene, BLOCK), None);
        editor.undo(&mut scene, &mut sun);
        assert_eq!(parent_of(&scene, ROBOT), None);
        assert_eq!(parent_of(&scene, POST), Some(BLOCK));
        editor.redo(&mut scene, &mut sun);
        assert_eq!(parent_of(&scene, ROBOT), Some(POST));
        editor.select(Some(ROBOT));
        assert!(editor.can_unparent(&scene));
        editor.unparent(&mut scene);
        assert_eq!(parent_of(&scene, ROBOT), None);
        assert!(!editor.can_unparent(&scene));
    }

    #[test]
    fn a_selection_dragged_keeps_its_own_tree() {
        let (mut editor, mut scene, mut sun) = editing();
        editor.set_parent(&mut scene, &[POST], Some(BLOCK));
        assert!(editor.set_parent(&mut scene, &[BLOCK, POST], Some(ROBOT)));
        assert_eq!(parent_of(&scene, BLOCK), Some(ROBOT));
        assert_eq!(parent_of(&scene, POST), Some(BLOCK));
        editor.undo(&mut scene, &mut sun);
        assert_eq!(parent_of(&scene, BLOCK), None);
    }

    #[test]
    fn children_move_and_turn_about_the_parent_and_not_twice() {
        let (mut editor, mut scene, mut sun) = editing();
        editor.set_parent(&mut scene, &[POST], Some(BLOCK));
        let start = scene.layout.clone();
        let (block, post) = (pose_of(&scene, BLOCK), pose_of(&scene, POST));
        let by = Vec3::new(2.0, 0.0, 1.0);

        // The inspector's position field.
        editor.select(Some(BLOCK));
        editor.set_position(&mut scene, block.position + by);
        editor.commit();
        close(pose_of(&scene, POST).position, post.position + by);
        editor.undo(&mut scene, &mut sun);
        assert_eq!(scene.layout, start);

        // The yaw field: about the parent.
        editor.select(Some(BLOCK));
        editor.set_angles(&mut scene, [90.0, 0.0, 0.0]);
        editor.commit();
        close(pose_of(&scene, BLOCK).position, block.position);
        let turned =
            block.position + Quat::from_rotation_y(FRAC_PI_2) * (post.position - block.position);
        close(pose_of(&scene, POST).position, turned);
        editor.undo(&mut scene, &mut sun);
        assert_eq!(scene.layout, start);

        // A key, with the child selected too: it moves once.
        editor.select(Some(BLOCK));
        editor.command(&mut scene, Command::Raise);
        let once = pose_of(&scene, POST).position.y - post.position.y;
        editor.undo(&mut scene, &mut sun);
        editor.select(Some(BLOCK));
        editor.toggle_selected(POST);
        editor.command(&mut scene, Command::Raise);
        assert_eq!(pose_of(&scene, POST).position.y - post.position.y, once);
        assert!(once > 0.0);
        editor.undo(&mut scene, &mut sun);

        // The child alone leaves the parent.
        editor.select(Some(POST));
        editor.command(&mut scene, Command::Raise);
        assert_eq!(pose_of(&scene, BLOCK), block);

        // The limits are those of all of it.
        editor.undo(&mut scene, &mut sun);
        editor.select(Some(BLOCK));
        editor.set_position(
            &mut scene,
            Vec3::new(500.0, block.position.y, block.position.z),
        );
        let (a, b) = (
            pose_of(&scene, BLOCK).position,
            pose_of(&scene, POST).position,
        );
        close(b - a, post.position - block.position);
        assert!(a.x <= AREA + 1e-4 && b.x <= AREA + 1e-4);
    }

    #[test]
    fn what_only_yaws_under_a_free_parent_keeps_it_upright() {
        let (mut editor, mut scene, _) = editing();
        editor.set_parent(&mut scene, &[POST], Some(ROBOT));
        let start = scene.layout.clone();
        editor.select(Some(ROBOT));
        assert!(!editor.all_free(&scene));
        editor.command(&mut scene, Command::PitchUp);
        assert_eq!(scene.layout, start);
    }

    #[test]
    fn children_of_a_deleted_object_go_to_its_parent() {
        let (mut editor, mut scene, mut sun) = editing();
        editor.set_parent(&mut scene, &[BLOCK], Some(ROBOT));
        editor.set_parent(&mut scene, &[POST], Some(BLOCK));
        editor.select(Some(BLOCK));
        editor.delete(&mut scene);
        assert_eq!(parent_of(&scene, POST), Some(ROBOT));
        assert_eq!(parent_of(&scene, BLOCK), None);
        editor.undo(&mut scene, &mut sun);
        assert_eq!(parent_of(&scene, POST), Some(BLOCK));
        assert_eq!(parent_of(&scene, BLOCK), Some(ROBOT));
    }

    #[test]
    fn copies_take_what_is_under_them() {
        let (mut editor, mut scene, mut sun) = editing();
        editor.set_parent(&mut scene, &[BLOCK], Some(ROBOT));
        editor.set_parent(&mut scene, &[POST], Some(BLOCK));
        let count = scene.layout.len();
        // A child is copied beside it, under the same parent, with its own child.
        editor.select(Some(BLOCK));
        editor.duplicate(&mut scene);
        let &[block] = editor.selection() else {
            panic!("the copy of what was chosen: {:?}", editor.selection());
        };
        assert_eq!(scene.layout.len(), count + 2);
        assert_eq!(parent_of(&scene, block), Some(ROBOT));
        let parents = &scene.world.passive.parents;
        assert_eq!(parents.iter().filter(|&(_, p)| p == block).count(), 1);
        assert_eq!(parent_of(&scene, POST), Some(BLOCK));
        editor.undo(&mut scene, &mut sun);
        assert_eq!(scene.layout.len(), count);

        // A paste into an emptied scene has no parent to go under, and keeps its own.
        editor.select(Some(BLOCK));
        editor.copy(&scene);
        let level = capture(&Toy::default(), sun);
        editor.load_level(&mut scene, &level, &mut sun);
        editor.paste(&mut scene, Vec3::new(20.0, 0.0, 20.0));
        let &[block] = editor.selection() else {
            panic!("one copy: {:?}", editor.selection());
        };
        assert_eq!(parent_of(&scene, block), None);
        assert_eq!(scene.world.passive.parents.iter().count(), 1);
    }

    #[test]
    fn a_level_keeps_the_parents() {
        let (mut editor, mut scene, mut sun) = editing();
        let spawn = Spawn {
            at: Vec3::new(20.0, 0.0, 20.0),
            facing: Vec3::X,
        };
        editor.add(&mut scene, ADD_BLOCK, spawn);
        let added = editor.selected().expect("added");
        editor.set_parent(&mut scene, &[added, POST], Some(ROBOT));
        let saved = capture(&scene, sun);
        assert_eq!(saved.parents.len(), 2);
        let mut other = Toy::default();
        editor.load_level(&mut other, &saved, &mut sun);
        assert_eq!(capture(&other, sun), saved);
        editor.undo(&mut other, &mut sun);
        assert!(other.world.passive.parents.is_empty());
    }
}
