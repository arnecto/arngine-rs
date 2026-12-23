//! The handles on the selected object that move it along one axis of the world: where they
//! are on screen, which one is under the cursor, and what dragging it does. Headless: the
//! panels only draw what `Editor::handles` says, so picture and hit test cannot differ.

use glam::Vec3;

use super::{Editor, HEIGHT_STEP, Object, Ray, clamped};
use crate::car::{CarSim, Pose};

/// Length of an axis on screen, in points.
const AXIS_LENGTH: f32 = 90.0;
/// The part of an axis next to the object that is not grabbed, so that a press there still
/// drags the object over the ground.
const AXIS_FREE: f32 = 0.18;
/// How far from a handle the cursor still takes it, in points.
const HIT_DISTANCE: f32 = 8.0;
/// An axis shorter than this on screen points at the camera and cannot be dragged, in
/// points.
const SHORTEST_AXIS: f32 = 18.0;
/// The least sine squared of the angle between the cursor's ray and an axis for the
/// closest point on the axis to mean anything.
const LEAST_CROSSING: f32 = 0.02;
/// Nothing nearer to the camera's plane than this is projected, in metres.
const NEAREST: f32 = 0.1;

/// A perspective camera with the world's +y up, and the window it draws into.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub eye: Vec3,
    pub target: Vec3,
    /// Vertical field of view, in radians.
    pub fov_y: f32,
    /// Width and height of the window in pixels.
    pub size: (f32, f32),
}

impl Camera {
    /// The ray through pixel `cursor`.
    pub fn ray(&self, cursor: (f64, f64)) -> Ray {
        Ray::through_cursor(self.eye, self.target, self.fov_y, self.size, cursor)
    }

    /// Forward, right and up of the camera, as `Ray::through_cursor` has them.
    fn axes(&self) -> [Vec3; 3] {
        let forward = (self.target - self.eye).normalize_or(Vec3::X);
        let right = forward.cross(Vec3::Y).normalize_or(Vec3::Z);
        [forward, right, right.cross(forward)]
    }

    /// The pixel at which `point` is seen; `None` if it is not in front of the camera.
    pub fn project(&self, point: Vec3) -> Option<[f32; 2]> {
        let [forward, right, up] = self.axes();
        let from_eye = point - self.eye;
        let depth = from_eye.dot(forward);
        if depth < NEAREST {
            return None;
        }
        let (width, height) = (self.size.0.max(1.0), self.size.1.max(1.0));
        let half = (self.fov_y * 0.5).tan();
        let x = from_eye.dot(right) / (depth * half * width / height);
        let y = from_eye.dot(up) / (depth * half);
        Some([(x + 1.0) * 0.5 * width, (1.0 - y) * 0.5 * height])
    }

    /// How long something at `point` must be to look `pixels` long when seen side on.
    fn length_at(&self, point: Vec3, pixels: f32) -> f32 {
        let depth = (point - self.eye).dot(self.axes()[0]).max(NEAREST);
        pixels * depth * 2.0 * (self.fov_y * 0.5).tan() / self.size.1.max(1.0)
    }
}

/// What a press and drag on the selected object's handles does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tool {
    /// No handles: objects are only chosen and dragged over the ground.
    Select,
    #[default]
    Move,
}

/// An axis of the world.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    X,
    Y,
    Z,
}

impl Axis {
    pub const ALL: [Self; 3] = [Self::X, Self::Y, Self::Z];

    fn direction(self) -> Vec3 {
        match self {
            Self::X => Vec3::X,
            Self::Y => Vec3::Y,
            Self::Z => Vec3::Z,
        }
    }
}

/// A part of the gizmo that can be dragged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handle {
    Move(Axis),
}

/// A handle as it is seen.
#[derive(Clone, Debug)]
pub struct HandleShape {
    pub handle: Handle,
    /// The object's origin on screen, in pixels.
    pub centre: [f32; 2],
    /// The line that is drawn and, past its free start, grabbed, in pixels.
    pub line: Vec<[f32; 2]>,
}

/// How the panels want the gizmo. The default shows none, as before the first frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GizmoView {
    /// The editor's UI is shown.
    pub shown: bool,
    /// Drags move in steps of 0.25 m.
    pub snap: bool,
    /// Pixels per point of the window.
    pub scale: f32,
}

/// A handle being dragged.
#[derive(Clone, Copy, Debug)]
pub(super) struct Drag {
    object: Object,
    handle: Handle,
    /// The pose when the drag began.
    start: Pose,
    /// Where on the axis the cursor took hold, in metres from the start position.
    grabbed: f32,
    /// Something was placed: from then on, returning to the start places it too.
    moved: bool,
}

/// How far along the axis from `origin` (unit `axis`) the point closest to `ray` is;
/// `None` if the ray runs nearly along the axis or the point is behind the camera.
pub fn axis_parameter(ray: &Ray, origin: Vec3, axis: Vec3) -> Option<f32> {
    let cosine = axis.dot(ray.direction);
    let crossing = 1.0 - cosine * cosine;
    if crossing < LEAST_CROSSING {
        return None;
    }
    let from_ray = origin - ray.origin;
    let along_axis = axis.dot(from_ray);
    let along_ray = ray.direction.dot(from_ray);
    let parameter = (cosine * along_ray - along_axis) / crossing;
    (along_ray + parameter * cosine > 0.0).then_some(parameter)
}

/// `value` in whole steps of `step` if `snap`.
pub fn snapped(value: f32, step: f32, snap: bool) -> f32 {
    if snap {
        (value / step).round() * step
    } else {
        value
    }
}

fn distance_to_segment(point: [f32; 2], from: [f32; 2], to: [f32; 2]) -> f32 {
    let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
    let length = dx * dx + dy * dy;
    let share = if length > 0.0 {
        (((point[0] - from[0]) * dx + (point[1] - from[1]) * dy) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (point[0] - from[0] - share * dx).hypot(point[1] - from[1] - share * dy)
}

impl Editor {
    /// Tells the editor what the panels show, each frame.
    pub fn set_gizmo_view(&mut self, view: GizmoView) {
        self.gizmo = view;
    }

    /// The handle being dragged.
    pub fn grabbed_handle(&self) -> Option<Handle> {
        self.handle.as_ref().map(|drag| drag.handle)
    }

    /// The handles of the selected object; none in run mode, with the Select tool or while
    /// the UI is hidden.
    pub fn handles(&self, sim: &CarSim, camera: &Camera) -> Vec<HandleShape> {
        if !self.gizmo.shown || self.tool == Tool::Select {
            return Vec::new();
        }
        let Some(pose) = self.highlight().and_then(|object| object.pose(sim)) else {
            return Vec::new();
        };
        let origin = pose.position;
        let Some(centre) = camera.project(origin) else {
            return Vec::new();
        };
        let scale = self.gizmo.scale;
        let length = camera.length_at(origin, AXIS_LENGTH * scale);
        Axis::ALL
            .into_iter()
            .filter_map(|axis| {
                let end = origin + axis.direction() * length;
                let tip = camera.project(end)?;
                if (tip[0] - centre[0]).hypot(tip[1] - centre[1]) < SHORTEST_AXIS * scale {
                    return None;
                }
                let start = origin.lerp(end, AXIS_FREE);
                Some(HandleShape {
                    handle: Handle::Move(axis),
                    centre,
                    line: vec![camera.project(start)?, tip],
                })
            })
            .collect()
    }

    /// The handle under pixel `cursor`, the nearest if there are several.
    pub fn handle_at(&self, sim: &CarSim, camera: &Camera, cursor: (f64, f64)) -> Option<Handle> {
        let at = [cursor.0 as f32, cursor.1 as f32];
        let reach = HIT_DISTANCE * self.gizmo.scale;
        self.handles(sim, camera)
            .into_iter()
            .filter_map(|shape| {
                let distance = shape
                    .line
                    .windows(2)
                    .map(|segment| distance_to_segment(at, segment[0], segment[1]))
                    .fold(f32::MAX, f32::min);
                (distance <= reach).then_some((shape.handle, distance))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(handle, _)| handle)
    }

    /// The left button went down at `cursor`: a handle there is grabbed before any object,
    /// else as `press`. Returns whether something was grabbed.
    pub fn press_view(&mut self, sim: &CarSim, camera: &Camera, cursor: (f64, f64)) -> bool {
        if !self.active {
            return false;
        }
        self.commit();
        let ray = camera.ray(cursor);
        if let Some(drag) = self.grab_handle(sim, camera, &ray, cursor) {
            self.handle = Some(Box::new(drag));
            return true;
        }
        self.press(sim, &ray, cursor)
    }

    fn grab_handle(
        &self,
        sim: &CarSim,
        camera: &Camera,
        ray: &Ray,
        cursor: (f64, f64),
    ) -> Option<Drag> {
        let handle = self.handle_at(sim, camera, cursor)?;
        let object = self.highlight()?;
        let start = object.pose(sim)?;
        let Handle::Move(axis) = handle;
        Some(Drag {
            object,
            handle,
            start,
            grabbed: axis_parameter(ray, start.position, axis.direction())?,
            moved: false,
        })
    }

    /// Carries on with what `press_view` grabbed.
    pub fn drag_view(&mut self, sim: &mut CarSim, camera: &Camera, cursor: (f64, f64)) {
        let ray = camera.ray(cursor);
        let Some(drag) = self.handle.as_deref().copied() else {
            self.drag(sim, &ray);
            return;
        };
        let Some(pose) = self.dragged_pose(sim, &drag, &ray) else {
            return;
        };
        if let Some(held) = &mut self.handle {
            held.moved = true;
        }
        // Placing stops the car, so only a real change places.
        let object = drag.object;
        if object.pose(sim).is_some_and(|now| {
            now.position.distance(pose.position) > 1e-4
                || now.rotation.angle_between(pose.rotation) > 1e-3
        }) {
            self.edit(sim, |_, sim| object.place(sim, pose));
        }
    }

    /// Where the drag puts its object for `ray`; `None` while nothing is to be placed.
    fn dragged_pose(&self, sim: &CarSim, drag: &Drag, ray: &Ray) -> Option<Pose> {
        let bounds = drag.object.bounds(sim)?;
        let Handle::Move(axis) = drag.handle;
        let direction = axis.direction();
        let delta = axis_parameter(ray, drag.start.position, direction)? - drag.grabbed;
        let delta = snapped(delta, HEIGHT_STEP, self.gizmo.snap);
        if !drag.moved && delta.abs() < 1e-4 {
            return None;
        }
        let position = drag.start.position + direction * delta;
        Some(clamped(
            Pose {
                position,
                ..drag.start
            },
            bounds,
        ))
    }
}

#[cfg(test)]
mod tests {
    use glam::{Mat4, camera};

    use super::*;
    use crate::editor::{AREA, MAX_HEIGHT};
    use crate::sun::Sun;

    const SIZE: (f32, f32) = (1280.0, 720.0);

    fn view_of(target: Vec3) -> Camera {
        Camera {
            eye: target + Vec3::new(-9.0, 7.0, 11.0),
            target,
            fov_y: 60_f32.to_radians(),
            size: SIZE,
        }
    }

    /// An editor in edit mode with the wall selected, seen from nearby.
    fn wall_selected() -> (CarSim, Editor, Camera, Object) {
        let sim = CarSim::new();
        let mut editor = Editor::default();
        editor.toggle();
        let wall = Object::Obstacle(sim.layout().obstacles[0].id);
        editor.select(Some(wall));
        editor.set_gizmo_view(GizmoView {
            shown: true,
            snap: false,
            scale: 1.0,
        });
        let camera = view_of(wall.pose(&sim).expect("wall").position);
        (sim, editor, camera, wall)
    }

    fn position(sim: &CarSim, object: Object) -> Vec3 {
        object.pose(sim).expect("object").position
    }

    /// A pixel on the handle, `share` of the way along its line.
    fn on_handle(
        sim: &CarSim,
        editor: &Editor,
        camera: &Camera,
        handle: Handle,
        share: f32,
    ) -> (f64, f64) {
        let shapes = editor.handles(sim, camera);
        let shape = shapes.iter().find(|s| s.handle == handle).expect("handle");
        let (from, to) = (shape.line[0], shape.line[1]);
        let at = |i: usize| f64::from(from[i] + share * (to[i] - from[i]));
        (at(0), at(1))
    }

    /// The pixel `metres` farther along the axis than `cursor`, as far as the screen
    /// shows it.
    fn farther(
        camera: &Camera,
        origin: Vec3,
        axis: Vec3,
        cursor: (f64, f64),
        metres: f32,
    ) -> (f64, f64) {
        let t = axis_parameter(&camera.ray(cursor), origin, axis).expect("crosses");
        let [x, y] = camera
            .project(origin + axis * (t + metres))
            .expect("in front");
        (f64::from(x), f64::from(y))
    }

    #[test]
    fn projection_is_that_of_the_renderer_and_of_the_cursor_ray() {
        let camera = view_of(Vec3::new(3.0, 1.0, -2.0));
        let view = camera::rh::view::look_at_mat4(camera.eye, camera.target, Vec3::Y);
        let projection =
            camera::rh::proj::directx::perspective(camera.fov_y, SIZE.0 / SIZE.1, 0.1, 500.0);
        let matrix: Mat4 = projection * view;
        for point in [
            Vec3::ZERO,
            Vec3::new(3.0, 1.0, -2.0),
            Vec3::new(10.0, 4.0, 1.0),
            Vec3::new(-1.0, 0.0, 3.0),
        ] {
            let [x, y] = camera.project(point).expect("in front");
            let ndc = matrix.project_point3(point);
            assert!((x - (ndc.x + 1.0) * 0.5 * SIZE.0).abs() < 0.01, "{point}");
            assert!((y - (1.0 - ndc.y) * 0.5 * SIZE.1).abs() < 0.01, "{point}");
            let ray = camera.ray((f64::from(x), f64::from(y)));
            let off = (point - ray.origin).cross(ray.direction).length();
            assert!(off < 1e-3, "{point}: {off}");
        }
        assert_eq!(camera.project(camera.eye * 2.0 - camera.target), None);
    }

    #[test]
    fn the_closest_point_of_a_ray_on_an_axis() {
        let ray = Ray {
            origin: Vec3::new(3.0, 10.0, 1.0),
            direction: -Vec3::Y,
        };
        assert_eq!(
            axis_parameter(&ray, Vec3::new(1.0, 0.0, 0.0), Vec3::X),
            Some(2.0)
        );
        assert_eq!(axis_parameter(&ray, Vec3::ZERO, Vec3::Y), None);
        // Behind the camera.
        assert_eq!(
            axis_parameter(&ray, Vec3::new(0.0, 20.0, 0.0), Vec3::X),
            None
        );
    }

    #[test]
    fn each_axis_has_a_handle_of_the_same_size_at_any_distance() {
        let (sim, editor, camera, wall) = wall_selected();
        let handles: Vec<Handle> = editor
            .handles(&sim, &camera)
            .iter()
            .map(|s| s.handle)
            .collect();
        assert_eq!(handles, Axis::ALL.map(Handle::Move));
        for axis in Axis::ALL {
            let at = on_handle(&sim, &editor, &camera, Handle::Move(axis), 0.8);
            assert_eq!(
                editor.handle_at(&sim, &camera, at),
                Some(Handle::Move(axis))
            );
        }
        assert_eq!(editor.handle_at(&sim, &camera, (5.0, 5.0)), None);
        // Twice as far, the upright axis is about as long on screen.
        let origin = position(&sim, wall);
        let farther = Camera {
            eye: origin + (camera.eye - origin) * 2.0,
            ..camera
        };
        let height = |camera: &Camera| {
            let shape = editor.handles(&sim, camera).swap_remove(1);
            shape.centre[1] - shape.line[1][1]
        };
        let (near, far) = (height(&camera), height(&farther));
        assert!((near - far).abs() < 0.05 * near, "{near} {far}");
    }

    #[test]
    fn dragging_an_axis_moves_along_it_only_as_one_undo_step() {
        for axis in Axis::ALL {
            let (mut sim, mut editor, camera, wall) = wall_selected();
            let start = position(&sim, wall);
            let from = on_handle(&sim, &editor, &camera, Handle::Move(axis), 0.6);
            assert!(editor.press_view(&sim, &camera, from));
            assert_eq!(editor.grabbed_handle(), Some(Handle::Move(axis)));
            let direction = axis.direction();
            for metres in [0.4, 0.9, 1.3] {
                let to = farther(&camera, start, direction, from, metres);
                editor.drag_view(&mut sim, &camera, to);
                // The panels commit every frame; the drag stays one step.
                editor.commit();
            }
            editor.release(None);
            let moved = position(&sim, wall) - start;
            assert!(
                (moved - direction * 1.3).length() < 0.02,
                "{axis:?}: {moved}"
            );
            editor.undo(&mut sim, &mut Sun::default());
            assert_eq!(position(&sim, wall), start);
            assert!(!editor.can_undo());
        }
    }

    #[test]
    fn a_drag_stays_inside_the_area_above_ground_and_below_the_limit() {
        for (axis, metres, limit) in [
            (Axis::X, 500.0, AREA),
            (Axis::Z, -500.0, -AREA),
            (Axis::Y, 100.0, MAX_HEIGHT),
            // The wall stands on the ground already.
            (Axis::Y, -10.0, 1.5),
        ] {
            let (mut sim, mut editor, camera, wall) = wall_selected();
            let start = position(&sim, wall);
            let from = on_handle(&sim, &editor, &camera, Handle::Move(axis), 0.6);
            let origin_ray = axis_parameter(&camera.ray(from), start, axis.direction());
            let grabbed = origin_ray.expect("crosses");
            assert!(editor.press_view(&sim, &camera, from));
            // A camera above the target point, for a pixel far along the axis.
            let target = start + axis.direction() * (grabbed + metres);
            let looking = view_of(target);
            let (x, y) = (f64::from(SIZE.0) / 2.0, f64::from(SIZE.1) / 2.0);
            editor.drag_view(&mut sim, &looking, (x, y));
            let at = position(&sim, wall)[axis as usize];
            assert!((at - limit).abs() < 1e-3, "{axis:?} {metres}: {at}");
        }
    }

    #[test]
    fn a_press_without_movement_places_nothing() {
        let (mut sim, mut editor, _, _) = wall_selected();
        let car = Object::Car(sim.layout().cars[0].id);
        editor.select(Some(car));
        sim.launch_all();
        for _ in 0..20 {
            sim.step(crate::vehicle::CarInput::default());
        }
        let camera = view_of(position(&sim, car));
        let hash = sim.state_hash();
        let from = on_handle(&sim, &editor, &camera, Handle::Move(Axis::X), 0.6);
        assert!(editor.press_view(&sim, &camera, from));
        for _ in 0..3 {
            editor.drag_view(&mut sim, &camera, from);
        }
        editor.release(Some(from));
        assert_eq!(sim.state_hash(), hash);
        assert!(!editor.can_undo());
        assert_eq!(editor.highlight(), Some(car));
    }

    #[test]
    fn a_handle_is_taken_before_the_object_behind_it() {
        let (sim, mut editor, camera, wall) = wall_selected();
        // A press on the axis of the selected wall, over whatever lies behind.
        let at = on_handle(&sim, &editor, &camera, Handle::Move(Axis::Y), 0.9);
        assert!(editor.press_view(&sim, &camera, at));
        assert_eq!(editor.grabbed_handle(), Some(Handle::Move(Axis::Y)));
        assert_eq!(editor.highlight(), Some(wall));
        editor.release(Some(at));
        assert_eq!(editor.highlight(), Some(wall));
    }

    #[test]
    fn there_are_no_handles_with_select_hidden_or_running() {
        let (sim, mut editor, camera, _) = wall_selected();
        let at = on_handle(&sim, &editor, &camera, Handle::Move(Axis::Y), 0.9);
        let view = editor.gizmo;
        editor.tool = Tool::Select;
        assert!(editor.handles(&sim, &camera).is_empty());
        assert_eq!(editor.handle_at(&sim, &camera, at), None);
        editor.tool = Tool::Move;
        editor.set_gizmo_view(GizmoView {
            shown: false,
            ..view
        });
        assert!(editor.handles(&sim, &camera).is_empty());
        editor.set_gizmo_view(view);
        editor.toggle();
        assert!(editor.handles(&sim, &camera).is_empty());
        assert!(!editor.press_view(&sim, &camera, at));
    }

    #[test]
    fn snap_moves_in_quarter_metres_from_the_start() {
        let (mut sim, mut editor, camera, wall) = wall_selected();
        editor.set_gizmo_view(GizmoView {
            snap: true,
            ..editor.gizmo
        });
        let start = position(&sim, wall);
        let from = on_handle(&sim, &editor, &camera, Handle::Move(Axis::Z), 0.6);
        assert!(editor.press_view(&sim, &camera, from));
        for (metres, expected) in [(0.1, 0.0), (0.2, 0.25), (1.1, 1.0), (0.0, 0.0)] {
            let to = farther(&camera, start, Vec3::Z, from, metres);
            editor.drag_view(&mut sim, &camera, to);
            let moved = position(&sim, wall).z - start.z;
            assert!((moved - expected).abs() < 1e-4, "{metres}: {moved}");
        }
    }
}
