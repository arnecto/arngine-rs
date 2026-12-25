//! Several selected objects as one: choosing them (Ctrl, Shift range, a box over the view),
//! moving and turning them about their common centre, and changing a property of all. The
//! limits of `placement` hold for the set as a whole: it keeps its shape, and goes only as far
//! as its outermost object may.

use glam::{Quat, Vec3};

use super::gizmo::Camera;
use super::{CLICK_SLOP, EditScene, Editor, place, view};
use crate::base::Pose;
use crate::object::{Turns, Value};
use crate::placement::{AREA, MAX_HEIGHT, floor_height};
use crate::world::ObjectId;

/// One object of a set, as it was when a move began.
#[derive(Clone, Copy, Debug)]
pub(super) struct Member {
    pub id: ObjectId,
    pub start: Pose,
    pub bounds: [Vec3; 2],
}

/// A box being dragged over the view.
#[derive(Debug)]
pub(super) struct Marquee {
    pub from: (f64, f64),
    pub to: (f64, f64),
    /// What was selected before, which the box adds to (Ctrl or Shift).
    pub base: Vec<ObjectId>,
}

impl Marquee {
    /// Whether it has grown past what counts as a click.
    fn is_box(&self) -> bool {
        (self.to.0 - self.from.0).hypot(self.to.1 - self.from.1) >= CLICK_SLOP
    }

    fn contains(&self, [x, y]: [f32; 2]) -> bool {
        let within = |v: f32, a: f64, b: f64| {
            let v = f64::from(v);
            v >= a.min(b) && v <= a.max(b)
        };
        within(x, self.from.0, self.to.0) && within(y, self.from.1, self.to.1)
    }
}

pub(super) fn members<S: EditScene>(scene: &S, ids: &[ObjectId]) -> Vec<Member> {
    let of = |&id| {
        view(scene, id).map(|object| Member {
            id,
            start: object.pose,
            bounds: object.bounds,
        })
    };
    ids.iter().filter_map(of).collect()
}

/// The common centre: the mean of the positions, which turning about it does not move.
pub(super) fn centre_of(positions: impl Iterator<Item = Vec3>) -> Option<Vec3> {
    let (sum, count) = positions.fold((Vec3::ZERO, 0_u16), |(sum, count), position| {
        (sum + position, count.saturating_add(1))
    });
    (count > 0).then(|| sum / f32::from(count))
}

/// Where a member comes when the set is turned by `turn` about `centre` and moved by `by`.
fn moved_pose(member: &Member, centre: Vec3, turn: Quat, by: Vec3) -> Pose {
    let start = member.start;
    if turn == Quat::IDENTITY {
        return Pose {
            position: start.position + by,
            ..start
        };
    }
    Pose {
        position: centre + turn * (start.position - centre) + by,
        rotation: (turn * start.rotation).normalize(),
    }
}

/// What has to be added to all of `moved_pose` for every member to be over the ground area
/// and above the ground; `None` if the set cannot be.
fn shift(members: &[Member], centre: Vec3, turn: Quat, by: Vec3) -> Option<Vec3> {
    let (mut low, mut high) = (Vec3::splat(f32::MIN), Vec3::splat(f32::MAX));
    for member in members {
        let pose = moved_pose(member, centre, turn, by);
        let mut floor = floor_height(pose.rotation, member.bounds);
        let mut ceiling = MAX_HEIGHT;
        // What only moves may stay as low or as high as it is.
        if turn == Quat::IDENTITY {
            floor = floor.min(member.start.position.y);
            ceiling = ceiling.max(member.start.position.y);
        }
        low = low.max(Vec3::new(-AREA, floor, -AREA) - pose.position);
        high = high.min(Vec3::new(AREA, ceiling, AREA) - pose.position);
    }
    low.cmple(high + 1e-4)
        .all()
        .then(|| Vec3::ZERO.max(low).min(high))
}

/// The poses of the members moved by `by` as one set, as far as it may go; `None` if it
/// cannot be within the limits.
pub(super) fn fitted(members: &[Member], by: Vec3) -> Option<Vec<Pose>> {
    let shift = shift(members, Vec3::ZERO, Quat::IDENTITY, by)?;
    let moved = |member| moved_pose(member, Vec3::ZERO, Quat::IDENTITY, by + shift);
    Some(members.iter().map(moved).collect())
}

impl<S: EditScene> Editor<S> {
    /// Adds `id` to the selection or takes it out (Ctrl+click); a drag in progress ends.
    pub fn toggle_selected(&mut self, id: ObjectId) {
        self.end_step();
        match self.selected.iter().position(|&other| other == id) {
            Some(at) => {
                self.selected.remove(at);
            }
            None => self.selected.push(id),
        }
        self.anchor = Some(id);
    }

    /// Selects from the last clicked object to `to` in the order of `list` (Shift+click).
    /// Without such an object, `to` alone.
    pub fn select_range(&mut self, list: &[ObjectId], to: ObjectId) {
        self.end_step();
        let place = |id| list.iter().position(|&other| other == id);
        let anchor = self.anchor.or_else(|| self.selected.last().copied());
        let (Some(from), Some(end)) = (anchor.and_then(place), place(to)) else {
            self.choose_only(Some(to));
            return;
        };
        self.selected.clear();
        // The clicked one comes last: the fields show it.
        if from <= end {
            self.selected.extend_from_slice(&list[from..=end]);
        } else {
            self.selected.extend(list[end..=from].iter().rev());
        }
    }

    /// The common centre of the selected objects.
    pub(crate) fn selection_centre(&self, scene: &S) -> Option<Vec3> {
        let selected = self.selection().iter();
        centre_of(selected.filter_map(|&id| view(scene, id).map(|object| object.pose.position)))
    }

    /// Whether every selected object, and all under them, turns about all axes.
    pub(super) fn all_free(&self, scene: &S) -> bool {
        let free = |id| view(scene, id).is_none_or(|object| object.turns == Turns::Free);
        let parents = &scene.world().passive.parents;
        let mut under = parents.iter().map(|(child, _)| child);
        let selected = self.selection();
        selected.iter().all(|&id| free(id))
            && under.all(|id| !parents.is_under(id, selected) || free(id))
    }

    /// Turns `members` by `turn` about `centre` and moves them by `by`, as far as the set
    /// may go. Part of the current undo step.
    pub(super) fn transform_set(
        &mut self,
        scene: &mut S,
        members: &[Member],
        centre: Vec3,
        turn: Quat,
        by: Vec3,
    ) {
        let Some(shift) = shift(members, centre, turn, by) else {
            return;
        };
        let target = |member| moved_pose(member, centre, turn, by + shift);
        // Placing stops an object, so only a real change places.
        let changed = members.iter().any(|member| {
            let new = target(member);
            view(scene, member.id).is_some_and(|object| {
                object.pose.position.distance(new.position) > 1e-4
                    || object.pose.rotation.angle_between(new.rotation) > 1e-3
            })
        });
        if changed {
            self.edit(scene, |_, scene| {
                for member in members {
                    place(scene, member.id, target(member));
                }
            });
        }
    }

    /// Changes a property of every selected object that has it. Part of the current undo
    /// step.
    pub fn set_value_selected(&mut self, scene: &mut S, property: &str, value: Value) {
        for at in 0..self.selection().len() {
            let id = self.selected[at];
            self.set_value(scene, id, property, value);
        }
    }

    /// `set_value_selected` as an undo step of its own, only in edit mode.
    pub fn choose_selected(&mut self, scene: &mut S, property: &str, value: Value) {
        if !self.active {
            return;
        }
        self.end_step();
        self.set_value_selected(scene, property, value);
        self.commit();
    }

    /// Changes one number of a property of three in every selected object, leaving the
    /// other two as each has them. Part of the current undo step.
    pub fn set_part_selected(&mut self, scene: &mut S, property: &str, part: usize, number: i32) {
        for at in 0..self.selection().len() {
            let id = self.selected[at];
            if let Some(Value::Integers(mut numbers)) = scene.value(id, property)
                && let Some(one) = numbers.get_mut(part)
            {
                *one = number;
                self.set_value(scene, id, property, Value::Integers(numbers));
            }
        }
    }

    /// The box being dragged, by two opposite corners in window pixels.
    pub(crate) fn marquee(&self) -> Option<[(f64, f64); 2]> {
        let marquee = self.marquee.as_ref().filter(|marquee| marquee.is_box());
        marquee.map(|marquee| [marquee.from, marquee.to])
    }

    /// Selects what the box holds as the cursor moves: every object whose middle is in it.
    /// A box takes no zones: they are places, not things in the view. Nor does it take what
    /// stands around the others.
    pub(super) fn drag_marquee(&mut self, scene: &S, camera: &Camera, cursor: (f64, f64)) {
        let Some(marquee) = self.marquee.as_mut() else {
            return;
        };
        let was_box = marquee.is_box();
        marquee.to = cursor;
        if !was_box && !marquee.is_box() {
            return;
        }
        self.selected.clear();
        self.selected.extend_from_slice(&marquee.base);
        if !marquee.is_box() {
            return;
        }
        for object in scene.objects().filter(|o| !scene.is_around(o.id)) {
            let [low, high] = object.bounds;
            let middle = object.pose.position + object.pose.rotation * ((low + high) * 0.5);
            let inside = camera.project(middle);
            if inside.is_some_and(|at| marquee.contains(at)) && !self.selected.contains(&object.id)
            {
                self.selected.push(object.id);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::FRAC_PI_2;

    use super::super::toy::{ADD_BLOCK, ADD_LARGE, ADD_SMALL, BLOCK, POST, ROBOT, Toy};
    use super::super::{Command, Spawn};
    use super::*;
    use crate::sun::Sun;

    fn editing() -> Editor<Toy> {
        let mut editor = Editor::default();
        editor.toggle();
        editor
    }

    fn pose_of(scene: &Toy, id: ObjectId) -> Pose {
        view(scene, id).expect("the object exists").pose
    }

    fn set(editor: &mut Editor<Toy>, ids: &[ObjectId]) {
        editor.select(None);
        for &id in ids {
            editor.toggle_selected(id);
        }
    }

    fn close(a: Vec3, b: Vec3) {
        assert!(a.distance(b) < 1e-4, "{a} {b}");
    }

    /// From above, over the block and the post.
    fn camera() -> Camera {
        Camera {
            eye: Vec3::new(1.0, 40.0, 0.001),
            target: Vec3::new(1.0, 0.0, 0.0),
            fov_y: 1.0,
            size: (1000.0, 1000.0),
        }
    }

    fn pixel(point: Vec3) -> (f64, f64) {
        let [x, y] = camera().project(point).expect("in front");
        (f64::from(x), f64::from(y))
    }

    #[test]
    fn ctrl_takes_in_and_out_and_shift_takes_a_range() {
        let mut editor = editing();
        set(&mut editor, &[BLOCK, POST]);
        assert_eq!(editor.selection(), [BLOCK, POST]);
        editor.toggle_selected(BLOCK);
        assert_eq!(editor.selection(), [POST]);
        let list = [ROBOT, BLOCK, POST];
        editor.select(Some(POST));
        editor.select_range(&list, ROBOT);
        assert_eq!(editor.selection(), [POST, BLOCK, ROBOT]);
        assert_eq!(editor.selected(), Some(ROBOT));
        // The range starts where it did before.
        editor.select_range(&list, BLOCK);
        assert_eq!(editor.selection(), [POST, BLOCK]);
        editor.select(None);
        editor.select_range(&list, BLOCK);
        assert_eq!(editor.selection(), [BLOCK]);
    }

    #[test]
    fn a_click_with_ctrl_toggles_and_a_box_takes_what_is_in_it() {
        let mut scene = Toy::default();
        let mut editor = editing();
        let block = pose_of(&scene, BLOCK).position;
        let post = pose_of(&scene, POST).position;
        let empty = pixel(Vec3::new(-6.0, 0.0, -9.0));
        let far = pixel(Vec3::new(8.0, 0.0, 6.0));
        // A box from empty ground round both.
        assert!(editor.press_view(&scene, &camera(), empty));
        editor.drag_view(&mut scene, &camera(), far);
        assert!(editor.marquee().is_some());
        editor.release(Some(far));
        assert_eq!(editor.marquee(), None);
        assert_eq!(editor.selection().len(), 2);
        assert!(editor.is_selected(BLOCK) && editor.is_selected(POST));
        // Ctrl+click takes one out and puts it back, without a drag.
        assert!(editor.press_view_adding(&scene, &camera(), pixel(post), true));
        editor.drag_view(&mut scene, &camera(), far);
        editor.release(Some(far));
        assert_eq!(editor.selection(), [BLOCK]);
        assert!(editor.press_view_adding(&scene, &camera(), pixel(post), true));
        editor.release(None);
        assert_eq!(editor.selection(), [BLOCK, POST]);
        assert_eq!(pose_of(&scene, POST).position, post);
        // A click on nothing with Ctrl keeps them; without, it lets go.
        assert!(editor.press_view_adding(&scene, &camera(), empty, true));
        editor.release(Some(empty));
        assert_eq!(editor.selection().len(), 2);
        assert!(editor.press_view(&scene, &camera(), empty));
        editor.release(Some(empty));
        assert!(editor.selection().is_empty());
        // A box with Ctrl adds.
        editor.select(Some(ROBOT));
        assert!(editor.press_view_adding(&scene, &camera(), empty, true));
        editor.drag_view(
            &mut scene,
            &camera(),
            pixel(block + Vec3::new(1.0, 0.0, 9.0)),
        );
        editor.release(None);
        assert_eq!(editor.selection()[0], ROBOT);
        assert!(editor.is_selected(BLOCK));
        assert!(!editor.can_undo());
    }

    #[test]
    fn a_drag_of_one_of_several_moves_all_in_one_step_and_a_click_takes_it_alone() {
        let mut scene = Toy::default();
        let mut editor = editing();
        let mut sun = Sun::default();
        let (block, post) = (pose_of(&scene, BLOCK), pose_of(&scene, POST));
        set(&mut editor, &[BLOCK, POST]);
        let at = |point: Vec3| pixel(point);
        assert!(editor.press_view(&scene, &camera(), at(post.position)));
        assert_eq!(editor.selection().len(), 2);
        for x in 1..10 {
            let point = post.position + Vec3::new(x as f32 * 0.5, 0.0, 2.0);
            editor.drag_view(&mut scene, &camera(), at(point));
            editor.commit();
        }
        editor.release(None);
        let by = pose_of(&scene, POST).position - post.position;
        assert!(by.length() > 4.0 && by.y == 0.0, "{by}");
        close(pose_of(&scene, BLOCK).position - block.position, by);
        editor.undo(&mut scene, &mut sun);
        assert_eq!(pose_of(&scene, BLOCK), block);
        assert_eq!(pose_of(&scene, POST), post);
        assert!(!editor.can_undo());
        assert!(editor.press_view(&scene, &camera(), at(post.position)));
        editor.release(Some(at(post.position)));
        assert_eq!(editor.selection(), [POST]);
        assert!(!editor.can_undo());
    }

    #[test]
    fn a_set_stops_at_the_limits_as_a_whole_and_turns_about_its_centre() {
        let mut scene = Toy::default();
        let mut editor = editing();
        let mut sun = Sun::default();
        let (block, post) = (pose_of(&scene, BLOCK), pose_of(&scene, POST));
        set(&mut editor, &[BLOCK, POST]);
        let apart = post.position - block.position;
        let centre = (post.position + block.position) * 0.5;
        assert_eq!(editor.selection_centre(&scene), Some(centre));
        editor.set_position(&mut scene, Vec3::new(500.0, centre.y, centre.z));
        close(
            pose_of(&scene, POST).position - pose_of(&scene, BLOCK).position,
            apart,
        );
        assert!((pose_of(&scene, POST).position.x - AREA).abs() < 1e-4);
        // The lower of the two rests on the ground: the set goes no lower.
        editor.command(&mut scene, Command::Lower);
        assert_eq!(pose_of(&scene, BLOCK).position.y, block.position.y);
        editor.commit();
        editor.undo(&mut scene, &mut sun);
        assert_eq!(pose_of(&scene, BLOCK), block);
        for _ in 0..6 {
            editor.command(&mut scene, Command::YawLeft);
        }
        let turn = Quat::from_rotation_y(FRAC_PI_2);
        close(
            pose_of(&scene, BLOCK).position,
            centre + turn * (block.position - centre),
        );
        close(
            pose_of(&scene, POST).position,
            centre + turn * (post.position - centre),
        );
        assert!(pose_of(&scene, BLOCK).rotation.angle_between(turn) < 1e-3);
        // A block does not roll, so neither does the set.
        let before = scene.layout.clone();
        editor.command(&mut scene, Command::RollLeft);
        assert_eq!(scene.layout, before);
    }

    #[test]
    fn delete_and_values_are_for_all_and_the_limits_hold_for_the_set() {
        let mut scene = Toy::default();
        let mut editor = editing();
        let mut sun = Sun::default();
        let spawn = Spawn {
            at: Vec3::new(20.0, 0.0, 20.0),
            facing: Vec3::X,
        };
        editor.add(&mut scene, ADD_SMALL, spawn);
        let second = editor.selected().expect("added");
        editor.add(&mut scene, ADD_LARGE, spawn);
        let third = editor.selected().expect("added");
        editor.add(&mut scene, ADD_BLOCK, spawn);
        let start = scene.layout.clone();
        // All robots: one is needed, so nothing goes.
        set(&mut editor, &[ROBOT, second, third, BLOCK]);
        assert!(!editor.can_delete(&scene));
        editor.delete(&mut scene);
        assert_eq!(scene.layout, start);
        editor.choose_selected(&mut scene, "speed", Value::Integer(40));
        for id in [ROBOT, second, third] {
            assert_eq!(scene.value(id, "speed"), Some(Value::Integer(40)));
        }
        editor.set_part_selected(&mut scene, "arms", 1, 30);
        editor.commit();
        assert_eq!(
            scene.value(third, "arms"),
            Some(Value::Integers([0, 30, 0]))
        );
        editor.undo(&mut scene, &mut sun);
        editor.undo(&mut scene, &mut sun);
        assert_eq!(scene.layout, start);
        set(&mut editor, &[second, third, BLOCK]);
        editor.delete(&mut scene);
        assert_eq!(scene.layout.len(), start.len() - 3);
        assert!(editor.selection().is_empty());
        editor.undo(&mut scene, &mut sun);
        assert_eq!(scene.layout, start);
    }
}
