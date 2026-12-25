//! The handles on the selected object that move it along one axis of the world or turn it
//! round one: where they are on screen, which one is under the cursor, and what dragging it does. Headless: the
//! panels only draw what `Editor::handles` says, so picture and hit test cannot differ.

use std::f32::consts::{PI, TAU};

use glam::{Quat, Vec3};

use super::set::{self, Marquee, Member};
use super::{ANGLE_STEP, EditScene, Editor, HEIGHT_STEP, Ray, pick, place, view};
use crate::base::Pose;
use crate::object::Turns;
use crate::placement::clamped;
use crate::zone::HALF_EXTENTS;

/// Length of an axis on screen, in points.
const AXIS_LENGTH: f32 = 90.0;
/// The part of an axis next to the object that is not grabbed, so that a press there still
/// drags the object over the ground.
const AXIS_FREE: f32 = 0.18;
/// Radius of a ring on screen, in points.
const RING_RADIUS: f32 = 70.0;
/// Straight pieces a ring is drawn and hit with.
const RING_STEPS: u16 = 64;
/// A ring whose plane the cursor's ray meets at a flatter angle than this (the sine) is
/// seen edge-on: the cursor's way across the screen turns it instead.
const EDGE_ON: f32 = 0.25;
/// Flatter than this, the ray says nothing about an angle in the plane.
const PARALLEL: f32 = 0.05;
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

    /// The pixels of the part of the line from `a` to `b` that is in front of the camera.
    pub(crate) fn project_segment(&self, a: Vec3, b: Vec3) -> Option<[[f32; 2]; 2]> {
        let forward = self.axes()[0];
        let depth = |point: Vec3| (point - self.eye).dot(forward);
        // A little more than `NEAREST`, so that the cut end is projected.
        let near = NEAREST * 1.5;
        let (from, to) = (depth(a), depth(b));
        if from < near && to < near {
            return None;
        }
        let cut = |end: Vec3, at: f32, other: Vec3, far: f32| {
            if at < near {
                end.lerp(other, (near - at) / (far - at))
            } else {
                end
            }
        };
        Some([
            self.project(cut(a, from, b, to))?,
            self.project(cut(b, to, a, from))?,
        ])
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
    Rotate,
}

/// An axis of the world.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Axis {
    X,
    Y,
    Z,
}

impl Axis {
    pub(crate) const ALL: [Self; 3] = [Self::X, Self::Y, Self::Z];

    fn direction(self) -> Vec3 {
        match self {
            Self::X => Vec3::X,
            Self::Y => Vec3::Y,
            Self::Z => Vec3::Z,
        }
    }
}

/// What a ring turns, as the arrow and letter keys and the inspector's fields do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ring {
    /// About the world's vertical.
    Yaw,
    /// About the object's side axis.
    Pitch,
    /// About the object's length.
    Roll,
}

impl Ring {
    /// The axis in the world for an object turned by `rotation`.
    fn normal(self, rotation: Quat) -> Vec3 {
        match self {
            Self::Yaw => Vec3::Y,
            Self::Pitch => (rotation * Vec3::Z).normalize_or(Vec3::Z),
            Self::Roll => (rotation * Vec3::X).normalize_or(Vec3::X),
        }
    }
}

/// A face of a zone's box, by its own axes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Face {
    pub axis: Axis,
    pub positive: bool,
}

impl Face {
    /// All six.
    const ALL: [Self; 6] = [
        Face {
            axis: Axis::X,
            positive: true,
        },
        Face {
            axis: Axis::X,
            positive: false,
        },
        Face {
            axis: Axis::Y,
            positive: true,
        },
        Face {
            axis: Axis::Y,
            positive: false,
        },
        Face {
            axis: Axis::Z,
            positive: true,
        },
        Face {
            axis: Axis::Z,
            positive: false,
        },
    ];

    /// Which of the three half sizes it moves.
    fn part(self) -> usize {
        match self.axis {
            Axis::X => 0,
            Axis::Y => 1,
            Axis::Z => 2,
        }
    }

    /// Outwards, in the box's own frame.
    fn outward(self) -> Vec3 {
        let way = if self.positive { 1.0 } else { -1.0 };
        self.axis.direction() * way
    }
}

/// A part of the gizmo that can be dragged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Handle {
    Move(Axis),
    Turn(Ring),
    /// Of the one selected zone, with any tool.
    Size(Face),
}

/// A handle as it is seen.
#[derive(Clone, Debug)]
pub(crate) struct HandleShape {
    pub handle: Handle,
    /// The object's origin on screen, in pixels.
    pub centre: [f32; 2],
    /// The line that is drawn and grabbed (of an arrow past its free start), in pixels; of
    /// a face, its middle twice.
    pub line: Vec<[f32; 2]>,
}

/// How the panels want the gizmo. The default shows none, as before the first frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct GizmoView {
    /// The editor's UI is shown.
    pub shown: bool,
    /// Drags move in steps of 0.25 m and turn in steps of 15 degrees.
    pub snap: bool,
    /// Pixels per point of the window.
    pub scale: f32,
}

/// A handle being dragged.
#[derive(Debug)]
pub(super) struct Drag {
    /// The selected objects as they were.
    members: Vec<Member>,
    handle: Handle,
    /// The pose when the drag began.
    start: Pose,
    hold: Hold,
    /// Something was placed: from then on, returning to the start places it too.
    moved: bool,
}

/// Where the cursor took hold.
#[derive(Clone, Copy, Debug)]
enum Hold {
    /// On an arrow, in metres from the start position along its axis.
    Along(f32),
    /// On a ring about `normal`, and how far it has been turned since, in radians.
    Round {
        normal: Vec3,
        turned: f32,
        by: Turning,
    },
    /// On a face of a zone that had these half sizes, in metres along the face's way out.
    Face { grabbed: f32, half: Vec3 },
}

/// How the cursor's movement becomes an angle; chosen when the ring is taken.
#[derive(Clone, Copy, Debug)]
enum Turning {
    /// The angle of the point under the cursor in the ring's plane, from `zero`.
    Plane { zero: Vec3, last: f32 },
    /// The ring is seen edge-on: the way of the cursor along `along` (unit, on screen)
    /// from `press`, in pixels, over the ring's radius.
    Screen {
        press: [f32; 2],
        along: [f32; 2],
        radius: f32,
    },
}

/// The angle about `normal` of the point where `ray` meets the plane through `centre`,
/// from the direction `zero`; `None` if the ray does not meet it in front of the camera,
/// or at a flatter angle than `least`.
fn angle_in_plane(ray: &Ray, centre: Vec3, normal: Vec3, zero: Vec3, least: f32) -> Option<f32> {
    let facing = normal.dot(ray.direction);
    if facing.abs() < least {
        return None;
    }
    let distance = normal.dot(centre - ray.origin) / facing;
    if distance <= 0.0 {
        return None;
    }
    let from_centre = ray.origin + ray.direction * distance - centre;
    Some(
        from_centre
            .dot(normal.cross(zero))
            .atan2(from_centre.dot(zero)),
    )
}

/// The turn from angle `from` to angle `to` the short way, so that crossing half a turn
/// is no jump.
fn short_way(from: f32, to: f32) -> f32 {
    (to - from + PI).rem_euclid(TAU) - PI
}

/// A fixed direction and every `RING_STEPS`th of a turn from it: the points of a ring.
fn ring_points(centre: Vec3, normal: Vec3, radius: f32) -> impl Iterator<Item = Vec3> {
    let zero = normal.any_orthonormal_vector();
    let side = normal.cross(zero);
    (0..=RING_STEPS).map(move |step| {
        let (sin, cos) = (f32::from(step) / f32::from(RING_STEPS) * TAU).sin_cos();
        centre + (zero * cos + side * sin) * radius
    })
}

/// How far along the axis from `origin` (unit `axis`) the point closest to `ray` is;
/// `None` if the ray runs nearly along the axis or the point is behind the camera.
pub(crate) fn axis_parameter(ray: &Ray, origin: Vec3, axis: Vec3) -> Option<f32> {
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
pub(crate) fn snapped(value: f32, step: f32, snap: bool) -> f32 {
    if snap {
        (value / step).round() * step
    } else {
        value
    }
}

pub(super) fn distance_to_segment(point: [f32; 2], from: [f32; 2], to: [f32; 2]) -> f32 {
    let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
    let length = dx * dx + dy * dy;
    let share = if length > 0.0 {
        (((point[0] - from[0]) * dx + (point[1] - from[1]) * dy) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (point[0] - from[0] - share * dx).hypot(point[1] - from[1] - share * dy)
}

impl<S: EditScene> Editor<S> {
    /// Tells the editor what the panels show, each frame.
    pub(crate) fn set_gizmo_view(&mut self, view: GizmoView) {
        self.gizmo = view;
    }

    /// The handle being dragged.
    pub(crate) fn grabbed_handle(&self) -> Option<Handle> {
        self.handle.as_ref().map(|drag| drag.handle)
    }

    /// The handles of the selected object; none in run mode, with the Select tool or while
    /// the UI is hidden.
    pub(crate) fn handles(&self, scene: &S, camera: &Camera) -> Vec<HandleShape> {
        if !self.gizmo.shown {
            return Vec::new();
        }
        let mut shapes = self.face_handles(scene, camera);
        if self.tool != Tool::Select {
            shapes.extend(self.tool_handles(scene, camera));
        }
        shapes
    }

    /// The handles on the faces of the zone that is the whole selection.
    fn face_handles(&self, scene: &S, camera: &Camera) -> Vec<HandleShape> {
        let &[id] = self.selection() else {
            return Vec::new();
        };
        let Some(zone) = scene.world().passive.zones.get(id) else {
            return Vec::new();
        };
        let [_, half] = zone.bounds();
        let Some(centre) = camera.project(zone.pose.position) else {
            return Vec::new();
        };
        let at = |face: Face| {
            let out = face.outward() * half[face.part()];
            camera.project(zone.pose.position + zone.pose.rotation * out)
        };
        Face::ALL
            .into_iter()
            .filter_map(|face| {
                let point = at(face)?;
                Some(HandleShape {
                    handle: Handle::Size(face),
                    centre,
                    line: vec![point, point],
                })
            })
            .collect()
    }

    /// The arrows or rings of the tool in use.
    fn tool_handles(&self, scene: &S, camera: &Camera) -> Vec<HandleShape> {
        let Some((pose, turns)) = self.pivot(scene) else {
            return Vec::new();
        };
        let origin = pose.position;
        let Some(centre) = camera.project(origin) else {
            return Vec::new();
        };
        let scale = self.gizmo.scale;
        if self.tool == Tool::Rotate {
            let radius = camera.length_at(origin, RING_RADIUS * scale);
            let rings: &[Ring] = match turns {
                Turns::Free => &[Ring::Yaw, Ring::Pitch, Ring::Roll],
                Turns::Yaw => &[Ring::Yaw],
            };
            return rings
                .iter()
                .filter_map(|&ring| {
                    let points = ring_points(origin, ring.normal(pose.rotation), radius);
                    let line = points
                        .map(|p| camera.project(p))
                        .collect::<Option<Vec<_>>>()?;
                    Some(HandleShape {
                        handle: Handle::Turn(ring),
                        centre,
                        line,
                    })
                })
                .collect();
        }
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

    /// Where the handles are and how they turn: the selected object, or the common centre
    /// of several with the axes of the last chosen.
    fn pivot(&self, scene: &S) -> Option<(Pose, Turns)> {
        let last = view(scene, self.selected()?)?;
        if self.selection().len() == 1 {
            return Some((last.pose, last.turns));
        }
        let pose = Pose {
            position: self.selection_centre(scene)?,
            ..last.pose
        };
        let turns = match self.all_free(scene) {
            true => Turns::Free,
            false => Turns::Yaw,
        };
        Some((pose, turns))
    }

    /// The handle under pixel `cursor`, the nearest if there are several.
    pub(crate) fn handle_at(
        &self,
        scene: &S,
        camera: &Camera,
        cursor: (f64, f64),
    ) -> Option<Handle> {
        let at = [cursor.0 as f32, cursor.1 as f32];
        let reach = HIT_DISTANCE * self.gizmo.scale;
        self.handles(scene, camera)
            .into_iter()
            .filter_map(|shape| {
                let distance = shape
                    .line
                    .windows(2)
                    .map(|segment| distance_to_segment(at, segment[0], segment[1]))
                    .fold(f32::MAX, f32::min);
                (distance <= reach).then_some((shape.handle, distance))
            })
            // A face handle is small and the arrows are long: it wins where they meet.
            .min_by(|a, b| {
                let arrow = |handle| !matches!(handle, Handle::Size(_));
                arrow(a.0).cmp(&arrow(b.0)).then(a.1.total_cmp(&b.1))
            })
            .map(|(handle, _)| handle)
    }

    /// The left button went down at `cursor`: a handle there is grabbed before any object,
    /// else as `press`. Returns whether something was grabbed.
    pub fn press_view(&mut self, scene: &S, camera: &Camera, cursor: (f64, f64)) -> bool {
        self.press_view_adding(scene, camera, cursor, false)
    }

    /// `press_view`, where `add` says that Ctrl or Shift is held: a press on an object adds
    /// it to the selection or takes it out, and a box adds to it. A press on empty space
    /// begins a box.
    pub fn press_view_adding(
        &mut self,
        scene: &S,
        camera: &Camera,
        cursor: (f64, f64),
        add: bool,
    ) -> bool {
        if !self.active {
            return false;
        }
        self.commit();
        let ray = camera.ray(cursor);
        if add {
            // What stands around the others is where a box begins.
            let object = self.pick_view(scene, camera, cursor);
            if let Some(object) = object.filter(|&object| !scene.is_around(object)) {
                self.toggle_selected(object);
                return true;
            }
        } else if let Some(drag) = self.grab_handle(scene, camera, &ray, cursor) {
            self.handle = Some(Box::new(drag));
            return true;
        } else if pick(scene, &ray).is_none()
            && let Some(zone) = self.zone_at(scene, camera, cursor)
        {
            // As on an object: one of several stays with the others.
            if self.is_selected(zone) && self.selection().len() > 1 {
                self.toggle_selected(zone);
                self.toggle_selected(zone);
            } else {
                self.select(Some(zone));
            }
            return true;
        }
        if !self.press(scene, &ray, cursor) {
            // With Ctrl or Shift a click on nothing keeps the selection.
            if add {
                self.empty_press = None;
            }
            self.marquee = Some(Marquee {
                from: cursor,
                to: cursor,
                base: if add {
                    self.selected.clone()
                } else {
                    Vec::new()
                },
            });
        }
        true
    }

    fn grab_handle(
        &self,
        scene: &S,
        camera: &Camera,
        ray: &Ray,
        cursor: (f64, f64),
    ) -> Option<Drag> {
        let handle = self.handle_at(scene, camera, cursor)?;
        let (start, _) = self.pivot(scene)?;
        let members = set::members(scene, &self.moving(scene));
        let hold = match handle {
            Handle::Size(face) => {
                let zone = scene.world().passive.zones.get(self.selected()?)?;
                let way = zone.pose.rotation * face.outward();
                Hold::Face {
                    grabbed: axis_parameter(ray, start.position, way)?,
                    half: zone.bounds()[1],
                }
            }
            Handle::Move(axis) => {
                Hold::Along(axis_parameter(ray, start.position, axis.direction())?)
            }
            Handle::Turn(ring) => {
                let normal = ring.normal(start.rotation);
                let by = self.turning(camera, ray, start.position, normal, cursor)?;
                Hold::Round {
                    normal,
                    turned: 0.0,
                    by,
                }
            }
        };
        Some(Drag {
            members,
            handle,
            start,
            hold,
            moved: false,
        })
    }

    /// How a ring taken with `ray` at pixel `cursor` is turned.
    fn turning(
        &self,
        camera: &Camera,
        ray: &Ray,
        centre: Vec3,
        normal: Vec3,
        cursor: (f64, f64),
    ) -> Option<Turning> {
        let zero = normal.any_orthonormal_vector();
        if let Some(last) = angle_in_plane(ray, centre, normal, zero, EDGE_ON) {
            return Some(Turning::Plane { zero, last });
        }
        // Edge-on: the cursor goes the way the front of the ring goes.
        let to_eye = camera.eye - centre;
        let towards = (to_eye - normal * normal.dot(to_eye)).try_normalize()?;
        let radius = RING_RADIUS * self.gizmo.scale;
        let world_radius = camera.length_at(centre, radius);
        let front = centre + towards * world_radius;
        let ahead = front + normal.cross(towards) * (world_radius * 0.1);
        let ([x, y], [to_x, to_y]) = (camera.project(front)?, camera.project(ahead)?);
        let length = (to_x - x).hypot(to_y - y);
        // A length too short to divide by is dropped together with what it made.
        (length > 1e-3).then_some(Turning::Screen {
            press: [cursor.0 as f32, cursor.1 as f32],
            along: [(to_x - x) / length, (to_y - y) / length],
            radius,
        })
    }

    /// Carries on with what `press_view` grabbed.
    pub fn drag_view(&mut self, scene: &mut S, camera: &Camera, cursor: (f64, f64)) {
        let ray = camera.ray(cursor);
        let snap = self.gizmo.snap;
        let Some(mut drag) = self.handle.take() else {
            self.drag_marquee(scene, camera, cursor);
            self.drag(scene, &ray);
            return;
        };
        self.drag_handle(scene, &mut drag, &ray, cursor, snap);
        self.handle = Some(drag);
    }

    fn drag_handle(
        &mut self,
        scene: &mut S,
        drag: &mut Drag,
        ray: &Ray,
        cursor: (f64, f64),
        snap: bool,
    ) {
        if let (Handle::Size(face), Hold::Face { grabbed, half }) = (drag.handle, drag.hold) {
            let way = drag.start.rotation * face.outward();
            let Some(along) = axis_parameter(ray, drag.start.position, way) else {
                return;
            };
            let delta = snapped(along - grabbed, HEIGHT_STEP, snap);
            if !drag.moved && delta.abs() < 1e-4 {
                return;
            }
            drag.moved = true;
            let (pose, half) = resized(drag.start, half, face.part(), face.outward(), delta);
            if let Some(id) = self.selected() {
                self.put_zone(scene, id, pose, half);
            }
            return;
        }
        let [only] = drag.members[..] else {
            let Some(pose) = drag.pose(None, ray, cursor, snap) else {
                return;
            };
            drag.moved = true;
            let turn = match drag.handle {
                Handle::Move(_) | Handle::Size(_) => Quat::IDENTITY,
                Handle::Turn(_) => (pose.rotation * drag.start.rotation.inverse()).normalize(),
            };
            let by = match drag.handle {
                Handle::Move(_) => pose.position - drag.start.position,
                Handle::Turn(_) | Handle::Size(_) => Vec3::ZERO,
            };
            self.transform_set(scene, &drag.members, drag.start.position, turn, by);
            return;
        };
        let id = only.id;
        let Some(object) = view(scene, id) else {
            return;
        };
        let Some(pose) = drag.pose(Some(object.bounds), ray, cursor, snap) else {
            return;
        };
        drag.moved = true;
        // Placing stops the object, so only a real change places.
        let now = object.pose;
        if now.position.distance(pose.position) > 1e-4
            || now.rotation.angle_between(pose.rotation) > 1e-3
        {
            self.edit(scene, |_, scene| place(scene, id, pose));
        }
    }
}

impl Drag {
    /// Where the drag puts what it holds for the cursor, kept within the limits for an
    /// object of these bounds (a set has its own); `None` while nothing is to be placed.
    fn pose(
        &mut self,
        bounds: Option<[Vec3; 2]>,
        ray: &Ray,
        cursor: (f64, f64),
        snap: bool,
    ) -> Option<Pose> {
        let mut pose = self.start;
        let amount = match (&mut self.hold, self.handle) {
            (Hold::Along(grabbed), Handle::Move(axis)) => {
                let along = axis_parameter(ray, self.start.position, axis.direction())?;
                let delta = snapped(along - *grabbed, HEIGHT_STEP, snap);
                pose.position += axis.direction() * delta;
                delta
            }
            (Hold::Round { normal, turned, by }, Handle::Turn(_)) => {
                match by {
                    Turning::Plane { zero, last } => {
                        let centre = self.start.position;
                        let angle = angle_in_plane(ray, centre, *normal, *zero, PARALLEL)?;
                        *turned += short_way(*last, angle);
                        *last = angle;
                    }
                    Turning::Screen {
                        press,
                        along,
                        radius,
                    } => {
                        let way = [cursor.0 as f32 - press[0], cursor.1 as f32 - press[1]];
                        *turned = (way[0] * along[0] + way[1] * along[1]) / *radius;
                    }
                }
                let angle = snapped(*turned, ANGLE_STEP, snap);
                pose.rotation = (Quat::from_axis_angle(*normal, angle) * pose.rotation).normalize();
                angle
            }
            // `grab_handle` makes the two match, and `drag_handle` sizes a zone itself.
            _ => return None,
        };
        if !self.moved && amount.abs() < 1e-4 {
            return None;
        }
        // Turned, it is lifted out of the ground as `set_angles` does.
        Some(match bounds {
            Some(bounds) => clamped(pose, bounds),
            None => pose,
        })
    }
}

/// A box of `half` sizes at `start` whose face out along `outward` (of the box's own frame,
/// half size `part`) is `delta` metres farther out, the opposite face staying. It grows
/// only as far as the limits of a level file allow.
fn resized(start: Pose, half: Vec3, part: usize, outward: Vec3, delta: f32) -> (Pose, Vec3) {
    let at = |delta: f32| {
        let mut new = half;
        new[part] = (half[part] + delta * 0.5).clamp(*HALF_EXTENTS.start(), *HALF_EXTENTS.end());
        let shift = start.rotation * outward * (new[part] - half[part]);
        let position = start.position + shift;
        (Pose { position, ..start }, new)
    };
    // How far outside the limits it is; a file may have it a little outside already.
    let outside = |(pose, half): (Pose, Vec3)| {
        clamped(pose, [-half, half])
            .position
            .distance(pose.position)
    };
    let allowed = outside((start, half)) + 1e-6;
    let fits = |sized| outside(sized) <= allowed;
    if fits(at(delta)) {
        return at(delta);
    }
    // The farthest that fits: none of the movement does.
    let (mut good, mut bad) = (0.0_f32, delta);
    for _ in 0..32 {
        let middle = (good + bad) * 0.5;
        if fits(at(middle)) {
            good = middle;
        } else {
            bad = middle;
        }
    }
    // A face at a limit stays where it is rather than moving by a rounding error.
    if good.abs() < 1e-4 {
        return (start, half);
    }
    at(good)
}

#[cfg(test)]
mod tests {
    use glam::{Mat4, camera};

    use super::*;
    use crate::editor::Command;
    use crate::editor::toy::{BLOCK, ROBOT, Toy};
    use crate::placement::{AREA, MAX_HEIGHT, euler_degrees, floor_height};
    use crate::sun::Sun;
    use crate::world::ObjectId;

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
    fn wall_selected() -> (Toy, Editor<Toy>, Camera, ObjectId) {
        let scene = Toy::default();
        let mut editor = Editor::default();
        editor.toggle();
        let wall = BLOCK;
        editor.select(Some(wall));
        editor.set_gizmo_view(GizmoView {
            shown: true,
            snap: false,
            scale: 1.0,
        });
        let camera = view_of(position(&scene, wall));
        (scene, editor, camera, wall)
    }

    fn position(scene: &Toy, object: ObjectId) -> Vec3 {
        scene.object(object).expect("object").pose.position
    }

    /// A pixel on the handle, `share` of the way along its line.
    fn on_handle(
        scene: &Toy,
        editor: &Editor<Toy>,
        camera: &Camera,
        handle: Handle,
        share: f32,
    ) -> (f64, f64) {
        let shapes = editor.handles(scene, camera);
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
        let (scene, editor, camera, wall) = wall_selected();
        let handles: Vec<Handle> = editor
            .handles(&scene, &camera)
            .iter()
            .map(|s| s.handle)
            .collect();
        assert_eq!(handles, Axis::ALL.map(Handle::Move));
        for axis in Axis::ALL {
            let at = on_handle(&scene, &editor, &camera, Handle::Move(axis), 0.8);
            assert_eq!(
                editor.handle_at(&scene, &camera, at),
                Some(Handle::Move(axis))
            );
        }
        assert_eq!(editor.handle_at(&scene, &camera, (5.0, 5.0)), None);
        // Twice as far, the upright axis is about as long on screen.
        let origin = position(&scene, wall);
        let farther = Camera {
            eye: origin + (camera.eye - origin) * 2.0,
            ..camera
        };
        let height = |camera: &Camera| {
            let shape = editor.handles(&scene, camera).swap_remove(1);
            shape.centre[1] - shape.line[1][1]
        };
        let (near, far) = (height(&camera), height(&farther));
        assert!((near - far).abs() < 0.05 * near, "{near} {far}");
    }

    #[test]
    fn dragging_an_axis_moves_along_it_only_as_one_undo_step() {
        for axis in Axis::ALL {
            let (mut scene, mut editor, camera, wall) = wall_selected();
            let start = position(&scene, wall);
            let from = on_handle(&scene, &editor, &camera, Handle::Move(axis), 0.6);
            assert!(editor.press_view(&scene, &camera, from));
            assert_eq!(editor.grabbed_handle(), Some(Handle::Move(axis)));
            let direction = axis.direction();
            for metres in [0.4, 0.9, 1.3] {
                let to = farther(&camera, start, direction, from, metres);
                editor.drag_view(&mut scene, &camera, to);
                // The panels commit every frame; the drag stays one step.
                editor.commit();
            }
            editor.release(None);
            let moved = position(&scene, wall) - start;
            assert!(
                (moved - direction * 1.3).length() < 0.02,
                "{axis:?}: {moved}"
            );
            editor.undo(&mut scene, &mut Sun::default());
            assert_eq!(position(&scene, wall), start);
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
            let (mut scene, mut editor, camera, wall) = wall_selected();
            let start = position(&scene, wall);
            let from = on_handle(&scene, &editor, &camera, Handle::Move(axis), 0.6);
            let origin_ray = axis_parameter(&camera.ray(from), start, axis.direction());
            let grabbed = origin_ray.expect("crosses");
            assert!(editor.press_view(&scene, &camera, from));
            // A camera above the target point, for a pixel far along the axis.
            let target = start + axis.direction() * (grabbed + metres);
            let looking = view_of(target);
            let (x, y) = (f64::from(SIZE.0) / 2.0, f64::from(SIZE.1) / 2.0);
            editor.drag_view(&mut scene, &looking, (x, y));
            let at = position(&scene, wall)[axis as usize];
            assert!((at - limit).abs() < 1e-3, "{axis:?} {metres}: {at}");
        }
    }

    #[test]
    fn a_press_without_movement_places_nothing() {
        let (mut scene, mut editor, _, _) = wall_selected();
        let robot = ROBOT;
        editor.select(Some(robot));
        let camera = view_of(position(&scene, robot));
        let placed = scene.placed;
        let from = on_handle(&scene, &editor, &camera, Handle::Move(Axis::X), 0.6);
        assert!(editor.press_view(&scene, &camera, from));
        for _ in 0..3 {
            editor.drag_view(&mut scene, &camera, from);
        }
        editor.release(Some(from));
        assert_eq!(scene.placed, placed);
        assert!(!editor.can_undo());
        assert_eq!(editor.selected(), Some(robot));
    }

    #[test]
    fn a_handle_is_taken_before_the_object_behind_it() {
        let (scene, mut editor, camera, wall) = wall_selected();
        // A press on the axis of the selected wall, over whatever lies behind.
        let at = on_handle(&scene, &editor, &camera, Handle::Move(Axis::Y), 0.9);
        assert!(editor.press_view(&scene, &camera, at));
        assert_eq!(editor.grabbed_handle(), Some(Handle::Move(Axis::Y)));
        assert_eq!(editor.selected(), Some(wall));
        editor.release(Some(at));
        assert_eq!(editor.selected(), Some(wall));
    }

    #[test]
    fn there_are_no_handles_with_select_hidden_or_running() {
        let (scene, mut editor, camera, _) = wall_selected();
        let at = on_handle(&scene, &editor, &camera, Handle::Move(Axis::Y), 0.9);
        let view = editor.gizmo;
        editor.tool = Tool::Select;
        assert!(editor.handles(&scene, &camera).is_empty());
        assert_eq!(editor.handle_at(&scene, &camera, at), None);
        editor.tool = Tool::Move;
        editor.set_gizmo_view(GizmoView {
            shown: false,
            ..view
        });
        assert!(editor.handles(&scene, &camera).is_empty());
        editor.set_gizmo_view(view);
        editor.toggle();
        assert!(editor.handles(&scene, &camera).is_empty());
        assert!(!editor.press_view(&scene, &camera, at));
    }

    #[test]
    fn snap_moves_in_quarter_metres_from_the_start() {
        let (mut scene, mut editor, camera, wall) = wall_selected();
        editor.set_gizmo_view(GizmoView {
            snap: true,
            ..editor.gizmo
        });
        let start = position(&scene, wall);
        let from = on_handle(&scene, &editor, &camera, Handle::Move(Axis::Z), 0.6);
        assert!(editor.press_view(&scene, &camera, from));
        for (metres, expected) in [(0.1, 0.0), (0.2, 0.25), (1.1, 1.0), (0.0, 0.0)] {
            let to = farther(&camera, start, Vec3::Z, from, metres);
            editor.drag_view(&mut scene, &camera, to);
            let moved = position(&scene, wall).z - start.z;
            assert!((moved - expected).abs() < 1e-4, "{metres}: {moved}");
        }
    }

    fn rotation(scene: &Toy, object: ObjectId) -> Quat {
        scene.object(object).expect("object").pose.rotation
    }

    /// The object selected with the Rotate tool, seen from above and aside.
    fn turning(object: impl Fn(&Toy) -> ObjectId) -> (Toy, Editor<Toy>, Camera, ObjectId) {
        let (scene, mut editor, _, _) = wall_selected();
        let object = object(&scene);
        editor.select(Some(object));
        editor.tool = Tool::Rotate;
        let camera = view_of(position(&scene, object));
        (scene, editor, camera, object)
    }

    fn a_robot(_: &Toy) -> ObjectId {
        ROBOT
    }

    fn a_wall(_: &Toy) -> ObjectId {
        BLOCK
    }

    /// A pixel on `ring` that no other ring is near.
    fn on_ring(scene: &Toy, editor: &Editor<Toy>, camera: &Camera, ring: Ring) -> (f64, f64) {
        let shapes = editor.handles(scene, camera);
        let handle = Handle::Turn(ring);
        let shape = shapes.iter().find(|s| s.handle == handle).expect("ring");
        let clear = shape.line.iter().find(|&&[x, y]| {
            shapes.iter().filter(|s| s.handle != handle).all(|other| {
                other
                    .line
                    .windows(2)
                    .all(|s| distance_to_segment([x, y], s[0], s[1]) > 12.0)
            })
        });
        let [x, y] = clear.expect("a clear point");
        (f64::from(*x), f64::from(*y))
    }

    /// The pixel that shows the point of the ring's plane under `from`, turned by `degrees`.
    fn turned_pixel(
        camera: &Camera,
        centre: Vec3,
        normal: Vec3,
        from: (f64, f64),
        degrees: f32,
    ) -> (f64, f64) {
        let ray = camera.ray(from);
        let distance = normal.dot(centre - ray.origin) / normal.dot(ray.direction);
        let held = ray.origin + ray.direction * distance - centre;
        let turned = Quat::from_axis_angle(normal, degrees.to_radians()) * held;
        let [x, y] = camera.project(centre + turned).expect("in front");
        (f64::from(x), f64::from(y))
    }

    #[test]
    fn an_object_has_a_ring_for_each_axis_it_turns_about() {
        let (scene, editor, camera, _) = turning(a_robot);
        for ring in [Ring::Yaw, Ring::Pitch, Ring::Roll] {
            let at = on_ring(&scene, &editor, &camera, ring);
            assert_eq!(
                editor.handle_at(&scene, &camera, at),
                Some(Handle::Turn(ring))
            );
        }
        let (scene, editor, camera, _) = turning(a_wall);
        let handles: Vec<Handle> = editor
            .handles(&scene, &camera)
            .iter()
            .map(|s| s.handle)
            .collect();
        assert_eq!(handles, [Handle::Turn(Ring::Yaw)]);
    }

    #[test]
    fn a_ring_turns_as_the_keys_do() {
        for (ring, command) in [
            (Ring::Yaw, Command::YawLeft),
            (Ring::Pitch, Command::PitchUp),
            (Ring::Roll, Command::RollRight),
        ] {
            // A robot turned every way, so that its own axes are not the world's.
            let (mut scene, mut editor, _, robot) = turning(a_robot);
            editor.set_angles(&mut scene, [40.0, 20.0, -30.0]);
            editor.commit();
            let mut by_key = Toy::default();
            by_key.set_layout(scene.layout());
            editor.command(&mut by_key, command);
            let camera = view_of(position(&scene, robot));
            let normal = ring.normal(rotation(&scene, robot));
            let from = on_ring(&scene, &editor, &camera, ring);
            let to = turned_pixel(&camera, position(&scene, robot), normal, from, 15.0);
            assert!(editor.press_view(&scene, &camera, from));
            assert_eq!(editor.grabbed_handle(), Some(Handle::Turn(ring)));
            editor.drag_view(&mut scene, &camera, to);
            let off = rotation(&scene, robot).angle_between(rotation(&by_key, robot));
            assert!(off < 0.01, "{ring:?}: {off}");
        }
    }

    #[test]
    fn turning_past_half_a_turn_does_not_jump_and_is_one_undo_step() {
        let (mut scene, mut editor, camera, wall) = turning(a_wall);
        let start = rotation(&scene, wall);
        let centre = position(&scene, wall);
        let from = on_ring(&scene, &editor, &camera, Ring::Yaw);
        assert!(editor.press_view(&scene, &camera, from));
        let mut before = start;
        for step in 1..=27 {
            let degrees = step as f32 * 10.0;
            let to = turned_pixel(&camera, centre, Vec3::Y, from, degrees);
            editor.drag_view(&mut scene, &camera, to);
            editor.commit();
            let now = rotation(&scene, wall);
            let moved = now.angle_between(before).to_degrees();
            assert!((moved - 10.0).abs() < 0.5, "{degrees}: {moved}");
            let off = now.angle_between(Quat::from_rotation_y(degrees.to_radians()) * start);
            assert!(off < 0.01, "{degrees}: {off}");
            before = now;
        }
        editor.release(None);
        editor.undo(&mut scene, &mut Sun::default());
        assert_eq!(rotation(&scene, wall), start);
        assert!(!editor.can_undo());
    }

    #[test]
    fn a_ring_seen_edge_on_is_turned_by_the_way_across_the_screen() {
        let (mut scene, mut editor, _, wall) = turning(a_wall);
        let centre = position(&scene, wall);
        // Level with the ring's centre: the yaw ring is a line.
        let camera = Camera {
            eye: centre + Vec3::new(-12.0, 0.0, 0.0),
            target: centre,
            ..view_of(centre)
        };
        let from = on_ring(&scene, &editor, &camera, Ring::Yaw);
        let start = rotation(&scene, wall);
        assert!(editor.press_view(&scene, &camera, from));
        // The front of a ring turned about +y goes to the right of this camera or left of
        // it: half the ring's radius is half a radian.
        let to = (from.0 + f64::from(RING_RADIUS) * 0.5, from.1);
        editor.drag_view(&mut scene, &camera, to);
        let turned = rotation(&scene, wall).angle_between(start);
        assert!((turned - 0.5).abs() < 0.01, "{turned}");
        // The front point follows the cursor.
        let front = |rotation: Quat| {
            let point = centre + rotation * start.inverse() * Vec3::NEG_X * 2.0;
            camera.project(point).expect("in front")[0]
        };
        assert!(front(rotation(&scene, wall)) > front(start));
        editor.drag_view(&mut scene, &camera, from);
        assert!(rotation(&scene, wall).angle_between(start) < 1e-3);
    }

    #[test]
    fn a_rolled_object_is_lifted_out_of_the_ground_and_comes_back_down() {
        let (mut scene, mut editor, camera, robot) = turning(a_robot);
        let start = scene.object(robot).expect("robot").pose;
        let bounds = scene.object(robot).expect("robot").bounds;
        let normal = Ring::Roll.normal(start.rotation);
        let from = on_ring(&scene, &editor, &camera, Ring::Roll);
        assert!(editor.press_view(&scene, &camera, from));
        for degrees in [30.0, 60.0, 90.0] {
            let to = turned_pixel(&camera, start.position, normal, from, degrees);
            editor.drag_view(&mut scene, &camera, to);
        }
        let rolled = scene.object(robot).expect("robot").pose;
        let floor = floor_height(rolled.rotation, bounds);
        assert!(rolled.position.y >= floor - 1e-4 && rolled.position.y > start.position.y);
        editor.drag_view(&mut scene, &camera, from);
        let back = scene.object(robot).expect("robot").pose;
        assert!((back.position - start.position).length() < 1e-4);
        assert!(back.rotation.angle_between(start.rotation) < 1e-3);
    }

    #[test]
    fn a_press_on_a_ring_without_movement_places_nothing() {
        let (mut scene, mut editor, _, robot) = turning(a_robot);
        let camera = view_of(position(&scene, robot));
        let placed = scene.placed;
        for ring in [Ring::Yaw, Ring::Pitch, Ring::Roll] {
            let from = on_ring(&scene, &editor, &camera, ring);
            assert!(editor.press_view(&scene, &camera, from));
            editor.drag_view(&mut scene, &camera, from);
            editor.release(Some(from));
        }
        assert_eq!(scene.placed, placed);
        assert!(!editor.can_undo());
    }

    #[test]
    fn snap_turns_in_steps_of_15_degrees() {
        let (mut scene, mut editor, camera, wall) = turning(a_wall);
        editor.set_gizmo_view(GizmoView {
            snap: true,
            ..editor.gizmo
        });
        let start = rotation(&scene, wall);
        let centre = position(&scene, wall);
        let from = on_ring(&scene, &editor, &camera, Ring::Yaw);
        assert!(editor.press_view(&scene, &camera, from));
        for (degrees, expected) in [(5.0, 0.0), (10.0, 15.0), (44.0, 45.0), (0.0, 0.0)] {
            let to = turned_pixel(&camera, centre, Vec3::Y, from, degrees);
            editor.drag_view(&mut scene, &camera, to);
            let turned = rotation(&scene, wall).angle_between(start).to_degrees();
            assert!((turned - expected).abs() < 0.1, "{degrees}: {turned}");
        }
    }

    #[test]
    fn the_yaw_of_a_tilted_obstacle_keeps_its_tilt() {
        let (mut scene, mut editor, _, wall) = turning(a_wall);
        let tilted = Pose {
            position: Vec3::new(2.0, 8.0, 1.0),
            rotation: Quat::from_euler(glam::EulerRot::YZX, 0.5, 0.3, -0.4),
        };
        scene.place(wall, tilted);
        editor.set_angles(&mut scene, [100.0, 0.0, 0.0]);
        let turned = scene.object(wall).expect("wall").pose;
        let [yaw, pitch, roll] = euler_degrees(turned.rotation);
        assert!((yaw - 100.0).abs() < 0.01, "{yaw}");
        assert!((pitch - 0.3_f32.to_degrees()).abs() < 0.01, "{pitch}");
        assert!((roll - (-0.4_f32).to_degrees()).abs() < 0.01, "{roll}");
        assert_eq!(turned.position, tilted.position);
        let bounds = scene.object(wall).expect("wall").bounds;
        assert!(floor_height(turned.rotation, bounds) <= turned.position.y);
    }
}
