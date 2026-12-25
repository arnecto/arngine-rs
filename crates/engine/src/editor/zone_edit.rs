//! Zones in the editor: adding, naming and sizing them, and where they are seen on screen,
//! which the panels draw (`editor_ui::zones`) and a click looks at. Their faces are dragged
//! by the gizmo (`gizmo`); moving, deleting and copying them is as for objects.

use glam::Vec3;

use super::gizmo::{Camera, distance_to_segment};
use super::{EditScene, Editor, Spawn, pick, pick_around, zones};
use crate::base::Pose;
use crate::log;
use crate::placement::{clamped, free_spot};
use crate::world::ObjectId;
use crate::zone::{HALF_EXTENTS, MAX_ZONES, Zone, ZoneShape, valid_name};

/// The half sizes and the name of a new zone.
const NEW_HALF: Vec3 = Vec3::new(2.0, 1.0, 2.0);
const NEW_NAME: &str = "zone";
/// How far from an edge a click still takes a zone, in points.
const EDGE_REACH: f32 = 6.0;
/// A label as a click sees it, in points: its width by character and around them, and how
/// far above the middle of the top face it starts and ends. The panels draw it there.
const LABEL_CHAR: f32 = 7.0;
const LABEL_PADDING: f32 = 8.0;
pub(crate) const LABEL_BOTTOM: f32 = 10.0;
const LABEL_TOP: f32 = 28.0;

/// The twelve edges of a zone as they are seen, in pixels, those behind the camera cut off.
pub(crate) fn edges(zone: &Zone, camera: &Camera) -> impl Iterator<Item = [[f32; 2]; 2]> {
    let [low, high] = zone.bounds();
    let pose = zone.pose;
    let corner = move |i: usize| {
        let pick = |bit: usize| if i >> bit & 1 == 0 { low } else { high };
        pose.position + pose.rotation * Vec3::new(pick(0).x, pick(1).y, pick(2).z)
    };
    // An edge joins two corners that differ in one bit.
    let pairs = (0..8).flat_map(|i| {
        [1, 2, 4]
            .into_iter()
            .filter(move |&bit| i & bit == 0)
            .map(move |bit| (i, i | bit))
    });
    pairs.filter_map(move |(a, b)| camera.project_segment(corner(a), corner(b)))
}

/// The pixel that a zone's label stands on; `None` behind the camera.
pub(crate) fn label_point(zone: &Zone, camera: &Camera) -> Option<[f32; 2]> {
    let [_, half] = zone.bounds();
    camera.project(zone.pose.position + zone.pose.rotation * (Vec3::Y * half.y))
}

impl<S: EditScene> Editor<S> {
    /// Adds a box on the ground where `spawn` says, or at the nearest place beside other
    /// zones, and selects it. Its name is one that no zone has. Only in edit mode and with
    /// room for one more. One undo step.
    pub fn add_zone(&mut self, scene: &mut S, spawn: Spawn) {
        if !self.active || scene.world().passive.zones.len() >= MAX_ZONES {
            return;
        }
        let bounds = [-NEW_HALF, NEW_HALF];
        let wanted = Pose {
            position: Vec3::new(spawn.at.x, NEW_HALF.y, spawn.at.z),
            rotation: glam::Quat::IDENTITY,
        };
        let others = zones(scene).map(|zone| (zone.pose, zone.bounds));
        let others: Vec<_> = others.collect();
        let pose = free_spot(others.into_iter(), wanted, bounds);
        self.end_step();
        self.edit(scene, |editor, scene| {
            let zone = Zone {
                name: NEW_NAME.to_string(),
                pose,
                shape: ZoneShape::Box {
                    half_extents: NEW_HALF,
                },
            };
            let world = scene.world_mut();
            if let Some(id) = world.passive.zones.add(zone, &mut world.ids) {
                editor.choose_only(Some(id));
            }
        });
        self.commit();
    }

    /// Calls a zone `name`. Refused, with a line in the console, if that is no name for a
    /// zone or another one has it. Links of parents go by id and stay. One undo step, only
    /// in edit mode; returns whether the zone has the name now.
    pub fn rename_zone(&mut self, scene: &mut S, id: ObjectId, name: &str) -> bool {
        let zones = &scene.world().passive.zones;
        let Some(zone) = zones.get(id).filter(|_| self.active) else {
            return false;
        };
        if zone.name == name {
            return true;
        }
        let refused = if !valid_name(name) {
            Some("a name has 1 to 64 characters and no control characters")
        } else if zones.named(name).is_some() {
            Some("another zone has that name")
        } else {
            None
        };
        if let Some(why) = refused {
            log::warning("editor", format_args!("zone not renamed: {why}"));
            return false;
        }
        self.end_step();
        self.edit(scene, |_, scene| {
            if let Some(zone) = scene.world_mut().passive.zones.get_mut(id) {
                zone.name = name.to_string();
            }
        });
        self.commit();
        true
    }

    /// Gives a zone the full size `size` in metres, within a zone's limits, about its
    /// middle; one that would reach into the ground is lifted. Part of the current undo
    /// step, only in edit mode.
    pub fn set_zone_size(&mut self, scene: &mut S, id: ObjectId, size: Vec3) {
        let zone = scene.world().passive.zones.get(id);
        let Some(pose) = zone.filter(|_| self.active).map(|zone| zone.pose) else {
            return;
        };
        let (least, most) = (*HALF_EXTENTS.start(), *HALF_EXTENTS.end());
        if !size.is_finite() {
            return;
        }
        let half = (size * 0.5).clamp(Vec3::splat(least), Vec3::splat(most));
        self.put_zone(scene, id, clamped(pose, [-half, half]), half);
    }

    /// Gives a zone this pose and size, as part of the current undo step.
    pub(super) fn put_zone(&mut self, scene: &mut S, id: ObjectId, pose: Pose, half: Vec3) {
        let shape = ZoneShape::Box { half_extents: half };
        let zone = scene.world().passive.zones.get(id);
        if zone.is_none_or(|zone| zone.pose == pose && zone.shape == shape) {
            return;
        }
        self.edit(scene, |_, scene| {
            if let Some(zone) = scene.world_mut().passive.zones.get_mut(id) {
                (zone.pose, zone.shape) = (pose, shape);
            }
        });
    }

    /// The zone whose label or nearest edge is under pixel `cursor`; none while the UI is
    /// hidden, which shows none.
    pub(crate) fn zone_at(
        &self,
        scene: &S,
        camera: &Camera,
        cursor: (f64, f64),
    ) -> Option<ObjectId> {
        if !self.gizmo.shown {
            return None;
        }
        let at = [cursor.0 as f32, cursor.1 as f32];
        let scale = self.gizmo.scale;
        let zones = &scene.world().passive.zones;
        let label = zones.iter().find(|(_, zone)| {
            label_point(zone, camera).is_some_and(|[x, y]| {
                let characters = zone.name.chars().count() as f32;
                let half_width = (characters * LABEL_CHAR + LABEL_PADDING) * 0.5 * scale;
                (at[0] - x).abs() <= half_width
                    && (y - LABEL_TOP * scale..=y - LABEL_BOTTOM * scale).contains(&at[1])
            })
        });
        if let Some((id, _)) = label {
            return Some(id);
        }
        zones
            .iter()
            .filter_map(|(id, zone)| {
                let distance = edges(zone, camera)
                    .map(|[from, to]| distance_to_segment(at, from, to))
                    .fold(f32::MAX, f32::min);
                (distance <= EDGE_REACH * scale).then_some((id, distance))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(id, _)| id)
    }

    /// What a click in the view takes: the object under the cursor, else a zone by its
    /// label or an edge, else what stands around them.
    pub(crate) fn pick_view(
        &self,
        scene: &S,
        camera: &Camera,
        cursor: (f64, f64),
    ) -> Option<ObjectId> {
        let ray = camera.ray(cursor);
        let object = pick(scene, &ray).map(|(id, _)| id);
        object
            .or_else(|| self.zone_at(scene, camera, cursor))
            .or_else(|| pick_around(scene, &ray))
    }
}

#[cfg(test)]
mod tests {
    use super::super::gizmo::{GizmoView, Handle, Tool};
    use super::super::toy::{BLOCK, POST, Toy};
    use super::super::{capture, view};
    use super::*;
    use crate::level;
    use crate::sun::Sun;

    const SPAWN: Spawn = Spawn {
        at: Vec3::new(20.0, 0.0, 20.0),
        facing: Vec3::X,
    };

    fn editing() -> (Editor<Toy>, Toy, Sun) {
        let mut editor = Editor::default();
        editor.toggle();
        editor.set_gizmo_view(GizmoView {
            shown: true,
            snap: false,
            scale: 1.0,
        });
        (editor, Toy::default(), Sun::default())
    }

    /// A camera that sees the new zone from the side and above.
    fn camera() -> Camera {
        Camera {
            eye: Vec3::new(11.0, 9.0, 31.0),
            target: Vec3::new(20.0, 1.0, 20.0),
            fov_y: 1.0,
            size: (1280.0, 720.0),
        }
    }

    fn zone_of(scene: &Toy, id: ObjectId) -> Zone {
        scene.world.passive.zones.get(id).expect("there").clone()
    }

    fn added(editor: &mut Editor<Toy>, scene: &mut Toy) -> ObjectId {
        editor.add_zone(scene, SPAWN);
        editor.selected().expect("the new zone")
    }

    fn pixel([x, y]: [f32; 2]) -> (f64, f64) {
        (f64::from(x), f64::from(y))
    }

    fn face_pixel(editor: &Editor<Toy>, scene: &Toy, part: usize) -> (f64, f64) {
        let shapes = editor.handles(scene, &camera());
        let faces = shapes
            .iter()
            .filter(|shape| matches!(shape.handle, Handle::Size(_)));
        // In the order +x, -x, +y, -y, +z, -z.
        let shape = faces.clone().nth(part).expect("a face");
        pixel(shape.line[0])
    }

    #[test]
    fn zones_are_added_with_names_of_their_own_and_undone() {
        let (mut editor, mut scene, mut sun) = editing();
        let first = added(&mut editor, &mut scene);
        let second = added(&mut editor, &mut scene);
        assert_eq!(zone_of(&scene, first).name, "zone");
        assert_eq!(zone_of(&scene, second).name, "zone 2");
        assert_eq!(
            zone_of(&scene, first).pose.position,
            Vec3::new(20.0, 1.0, 20.0)
        );
        assert_ne!(zone_of(&scene, second).pose, zone_of(&scene, first).pose);
        editor.undo(&mut scene, &mut sun);
        assert_eq!(scene.world.passive.zones.len(), 1);
        editor.redo(&mut scene, &mut sun);
        assert_eq!(zone_of(&scene, second).name, "zone 2");
        editor.select(Some(second));
        editor.delete(&mut scene);
        assert_eq!(scene.world.passive.zones.len(), 1);
        editor.undo(&mut scene, &mut sun);
        assert_eq!(scene.world.passive.zones.len(), 2);
        editor.redo(&mut scene, &mut sun);
        assert_eq!(scene.world.passive.zones.len(), 1);
        for _ in 0..MAX_ZONES + 2 {
            editor.add_zone(&mut scene, SPAWN);
        }
        assert_eq!(scene.world.passive.zones.len(), MAX_ZONES);
    }

    #[test]
    fn a_rename_is_one_step_and_bad_names_are_refused_and_links_stay() {
        let (mut editor, mut scene, mut sun) = editing();
        let first = added(&mut editor, &mut scene);
        let second = added(&mut editor, &mut scene);
        assert!(editor.set_parent(&mut scene, &[POST], Some(first)));
        let before = capture(&scene, sun);
        for bad in ["", "zone 2", "a\nb", &"x".repeat(65)] {
            assert!(!editor.rename_zone(&mut scene, first, bad), "{bad:?}");
        }
        assert_eq!(capture(&scene, sun), before);
        assert!(editor.rename_zone(&mut scene, first, "finish"));
        assert!(editor.rename_zone(&mut scene, second, &"y".repeat(64)));
        editor.undo(&mut scene, &mut sun);
        editor.undo(&mut scene, &mut sun);
        assert_eq!(capture(&scene, sun), before);
        editor.redo(&mut scene, &mut sun);
        assert_eq!(zone_of(&scene, first).name, "finish");
        assert_eq!(scene.world.passive.parents.get(POST), Some(first));
        let saved = capture(&scene, sun);
        assert!(
            saved
                .parents
                .iter()
                .any(|link| link.parent == "zone:finish")
        );
        let mut other = Toy::default();
        editor.load_level(&mut other, &saved, &mut sun);
        assert_eq!(capture(&other, sun), saved);
        assert_eq!(other.world.passive.parents.iter().count(), 1);
    }

    #[test]
    fn a_dragged_face_moves_alone_as_one_step_and_stops_at_the_ground() {
        let (mut editor, mut scene, mut sun) = editing();
        let id = added(&mut editor, &mut scene);
        let camera = camera();
        let start = zone_of(&scene, id);
        for tool in [Tool::Select, Tool::Move, Tool::Rotate] {
            editor.tool = tool;
            let from = face_pixel(&editor, &scene, 0);
            assert!(matches!(
                editor.handle_at(&scene, &camera, from),
                Some(Handle::Size(_))
            ));
        }
        // The +x face, towards +x on screen, in two moves.
        let from = face_pixel(&editor, &scene, 0);
        let to = camera
            .project(Vec3::new(25.0, 1.0, 20.0))
            .expect("in front");
        assert!(editor.press_view(&scene, &camera, from));
        editor.drag_view(&mut scene, &camera, pixel(to));
        editor.drag_view(&mut scene, &camera, pixel(to));
        editor.release(None);
        let after = zone_of(&scene, id);
        let [_, half] = after.bounds();
        let low = after.pose.position.x - half.x;
        assert!((low - 18.0).abs() < 1e-3, "the other face stays: {low}");
        assert!((after.pose.position.x + half.x - 25.0).abs() < 0.05);
        assert_eq!((half.y, half.z), (1.0, 2.0));
        editor.undo(&mut scene, &mut sun);
        assert_eq!(zone_of(&scene, id), start);
        editor.redo(&mut scene, &mut sun);
        assert_eq!(zone_of(&scene, id), after);
        editor.undo(&mut scene, &mut sun);

        // Snapped to quarter metres.
        editor.set_gizmo_view(GizmoView {
            shown: true,
            snap: true,
            scale: 1.0,
        });
        editor.select(Some(id));
        let from = face_pixel(&editor, &scene, 0);
        assert!(editor.press_view(&scene, &camera, from));
        let to = camera
            .project(Vec3::new(23.1, 1.0, 20.0))
            .expect("in front");
        editor.drag_view(&mut scene, &camera, pixel(to));
        editor.release(None);
        assert!((zone_of(&scene, id).bounds()[1].x - 2.5).abs() < 1e-4);
        editor.undo(&mut scene, &mut sun);

        // The bottom face cannot go below the ground, and the top stays.
        editor.select(Some(id));
        let from = face_pixel(&editor, &scene, 3);
        assert!(editor.press_view(&scene, &camera, from));
        editor.drag_view(&mut scene, &camera, (from.0, from.1 + 200.0));
        editor.release(None);
        assert_eq!(zone_of(&scene, id), start);
        // Nor shrink past the least size.
        let from = face_pixel(&editor, &scene, 2);
        assert!(editor.press_view(&scene, &camera, from));
        editor.drag_view(&mut scene, &camera, (from.0, from.1 + 500.0));
        editor.release(None);
        let after = zone_of(&scene, id);
        assert!((after.bounds()[1].y - HALF_EXTENTS.start()).abs() < 1e-4);
        assert!(after.pose.position.y - after.bounds()[1].y >= -1e-4);
    }

    #[test]
    fn typed_sizes_are_kept_within_the_limits_and_saved() {
        let (mut editor, mut scene, mut sun) = editing();
        let id = added(&mut editor, &mut scene);
        let start = zone_of(&scene, id);
        editor.set_zone_size(&mut scene, id, Vec3::new(6.0, 4.0, 1000.0));
        editor.commit();
        let after = zone_of(&scene, id);
        assert_eq!(after.bounds()[1], Vec3::new(3.0, 2.0, 100.0));
        assert_eq!(after.pose.position.y, 2.0);
        let name = format!("arngine-zone-edit-{}.json", std::process::id());
        let path = std::env::temp_dir().join(name);
        let saved = capture(&scene, sun);
        let catalog = scene.catalog();
        level::save_file(&path, &saved, catalog).expect("saved");
        let read = level::load_file(&path, catalog);
        let _ = std::fs::remove_file(&path);
        assert_eq!(read.expect("read").zones, saved.zones);
        editor.undo(&mut scene, &mut sun);
        assert_eq!(zone_of(&scene, id), start);
        editor.redo(&mut scene, &mut sun);
        assert_eq!(zone_of(&scene, id), after);
    }

    #[test]
    fn a_zone_is_clicked_by_its_edge_or_label_and_objects_win() {
        let (mut editor, mut scene, _) = editing();
        let id = added(&mut editor, &mut scene);
        let camera = camera();
        editor.select(None);
        let zone = zone_of(&scene, id);
        let [from, to] = edges(&zone, &camera).next().expect("an edge");
        let middle = [(from[0] + to[0]) * 0.5, (from[1] + to[1]) * 0.5];
        assert!(editor.press_view(&scene, &camera, pixel(middle)));
        editor.release(Some(pixel(middle)));
        assert_eq!(editor.selected(), Some(id));
        editor.select(None);
        let [x, y] = label_point(&zone, &camera).expect("seen");
        assert_eq!(
            editor.zone_at(&scene, &camera, pixel([x, y - 18.0])),
            Some(id)
        );
        // Inside, away from the edges, is no click on it.
        let above = Camera {
            eye: Vec3::new(20.0, 16.0, 20.01),
            ..camera
        };
        let inside = above.project(Vec3::new(20.3, 1.0, 20.3)).expect("seen");
        assert_eq!(editor.zone_at(&scene, &above, pixel(inside)), None);
        // A block over an edge of it is taken instead.
        let edge = camera
            .ray(pixel(middle))
            .origin
            .lerp(zone.pose.position, 0.5);
        let block = view(&scene, BLOCK).expect("a block").pose;
        scene.place(
            BLOCK,
            Pose {
                position: edge,
                ..block
            },
        );
        if let Some(object) = pick(&scene, &camera.ray(pixel(middle))) {
            assert_eq!(
                editor.pick_view(&scene, &camera, pixel(middle)),
                Some(object.0)
            );
        } else {
            panic!("the block is under the cursor");
        }
    }

    #[test]
    fn edges_behind_the_camera_are_cut_off() {
        let camera = camera();
        let zone = Zone {
            name: "around".to_string(),
            pose: Pose {
                position: camera.eye,
                rotation: glam::Quat::IDENTITY,
            },
            shape: ZoneShape::Box {
                half_extents: Vec3::splat(3.0),
            },
        };
        let seen: Vec<_> = edges(&zone, &camera).collect();
        assert!(!seen.is_empty() && seen.len() < 12, "{}", seen.len());
        assert!(seen.iter().flatten().flatten().all(|v| v.is_finite()));
    }
}
