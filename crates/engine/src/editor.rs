//! In-game editor of the car scene (spec section 3.12): selection, picking with the cursor,
//! dragging on the horizontal plane, raising and turning objects, adding and deleting
//! cars and obstacles, undo and redo, and the launch of each car. No window, GPU or UI types: `window` and `editor_ui` translate input into the calls
//! here and the changes are made to the headless `CarSim`. Car frame: +x forward, +y up,
//! +z right.

use std::collections::VecDeque;
use std::f32::consts::PI;

use glam::{EulerRot, Quat, Vec3};

use crate::base::Pose;
use crate::car::{self, CarId, CarSim, Layout, MAX_CARS, ObstacleId, ObstacleKind};
use crate::car_type::CarType;
use crate::scene_file::SceneData;
use crate::sun::Sun;

/// Height step of one key press, in metres, and the highest an object can be raised to.
const HEIGHT_STEP: f32 = 0.25;
pub const MAX_HEIGHT: f32 = 20.0;
/// Turn of one key press.
const ANGLE_STEP: f32 = PI / 12.0;
/// Objects stay this far inside the 200 x 200 m ground, in metres from its centre.
pub const AREA: f32 = 96.0;
/// Cursor positions farther than this from the eye do not move a dragged object (the
/// drag plane runs off to the horizon).
const MAX_DRAG_DISTANCE: f32 = 150.0;
/// A left press on empty space that moves less than this (pixels) is a click.
const CLICK_SLOP: f64 = 4.0;
const SPEED_STEP_KMH: u32 = 10;
pub const MAX_SPEED_KMH: u32 = 150;
/// Largest launch spin about each axis, in degrees per second.
pub const MAX_SPIN_DPS: i32 = 720;
/// The most undo steps that are kept.
const HISTORY_LIMIT: usize = 100;
/// How far ahead a new object is placed when the camera does not look at the ground.
const SPAWN_DISTANCE: f32 = 20.0;

pub mod gizmo;

use gizmo::{Drag, GizmoView, Tool};

/// What can be selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Object {
    Car(CarId),
    Obstacle(ObstacleId),
}

/// Minimum and maximum corner of an obstacle in its own frame.
pub(crate) fn obstacle_bounds(kind: ObstacleKind) -> [Vec3; 2] {
    let half = kind.shape().half_extents;
    [-half, half]
}

impl Object {
    /// Every object of the scene, in the order of the object list.
    pub fn all(sim: &CarSim) -> impl Iterator<Item = Self> + '_ {
        let cars = sim.layout().cars.iter().map(|c| Self::Car(c.id));
        let obstacles = sim.layout().obstacles.iter();
        cars.chain(obstacles.map(|o| Self::Obstacle(o.id)))
    }

    /// The name in the object list, for example "wall 2".
    pub fn name(self, sim: &CarSim) -> String {
        match self {
            Self::Car(id) => sim
                .layout()
                .index_of(id)
                .map_or_else(|| "nothing".to_string(), |index| sim.car_name(index)),
            Self::Obstacle(id) => sim.layout().obstacle(id).map_or_else(
                || "nothing".to_string(),
                |o| format!("{} {}", o.kind.name(), o.number),
            ),
        }
    }

    /// Minimum and maximum corner in the object's own frame; `None` if it is gone.
    fn bounds(self, sim: &CarSim) -> Option<[Vec3; 2]> {
        match self {
            Self::Car(id) => sim.layout().car(id).map(|c| c.car_type.bounds()),
            Self::Obstacle(id) => sim.layout().obstacle(id).map(|o| obstacle_bounds(o.kind)),
        }
    }

    /// Where the object is; `None` if it is gone.
    pub fn pose(self, sim: &CarSim) -> Option<Pose> {
        match self {
            Self::Car(id) => sim.pose_of_car(id),
            Self::Obstacle(id) => sim.layout().obstacle(id).map(|o| o.pose),
        }
    }

    fn place(self, sim: &mut CarSim, pose: Pose) {
        match self {
            Self::Car(id) => sim.place_car(id, pose),
            Self::Obstacle(id) => sim.place_obstacle(id, pose),
        }
    }
}

/// What one undo step brings back.
#[derive(Debug, PartialEq)]
struct Snapshot {
    layout: Layout,
    /// Only in a step that also changed the sun (loading a scene file); other steps leave
    /// the sun alone.
    sun: Option<Sun>,
}

#[derive(Debug, Default)]
struct History {
    /// The states before each step, oldest first.
    undo: VecDeque<Snapshot>,
    redo: Vec<Snapshot>,
    /// Further changes belong to the newest step (a drag in progress).
    merging: bool,
}

impl History {
    fn push(&mut self, before: Snapshot) {
        if self.undo.len() == HISTORY_LIMIT {
            self.undo.pop_front();
        }
        self.undo.push_back(before);
    }
}

/// Where the car is thrown, relative to its heading.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Direction {
    #[default]
    Forward,
    Right,
    Back,
    Left,
}

impl Direction {
    pub const ALL: [Self; 4] = [Self::Forward, Self::Right, Self::Back, Self::Left];

    fn next(self) -> Self {
        match self {
            Self::Forward => Self::Right,
            Self::Right => Self::Back,
            Self::Back => Self::Left,
            Self::Left => Self::Forward,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Forward => "forward",
            Self::Right => "to its right",
            Self::Back => "backwards",
            Self::Left => "to its left",
        }
    }
}

/// How Enter throws one car: the speed, the direction relative to its heading and the spin.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Launch {
    pub speed_kmh: u32,
    pub direction: Direction,
    pub spin_dps: Spin,
}

impl Launch {
    /// Whether Enter leaves the car at rest.
    pub fn is_still(self) -> bool {
        self.speed_kmh == 0 && self.spin_dps == [0; 3]
    }

    /// The same launch within `MAX_SPEED_KMH` and `MAX_SPIN_DPS`.
    pub fn limited(self) -> Self {
        Self {
            speed_kmh: self.speed_kmh.min(MAX_SPEED_KMH),
            direction: self.direction,
            spin_dps: self.spin_dps.map(|v| v.clamp(-MAX_SPIN_DPS, MAX_SPIN_DPS)),
        }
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
    Faster,
    Slower,
    TurnLaunch,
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

/// The nearest object under the ray, with the distance to it.
pub fn pick(sim: &CarSim, ray: &Ray) -> Option<(Object, f32)> {
    Object::all(sim)
        .filter_map(|object| {
            ray.hit_box(object.pose(sim)?, object.bounds(sim)?)
                .map(|distance| (object, distance))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
}

/// The lowest height of the origin at which nothing of the box is below the ground.
pub(crate) fn floor_height(rotation: Quat, bounds: [Vec3; 2]) -> f32 {
    let [low, high] = bounds;
    // The smallest height of a corner, axis by axis.
    -[Vec3::X, Vec3::Y, Vec3::Z]
        .into_iter()
        .enumerate()
        .map(|(axis, unit)| {
            let rise = (rotation * unit).y;
            (rise * low[axis]).min(rise * high[axis])
        })
        .sum::<f32>()
}

/// Room left between a new car and whatever stands next to it, in metres.
const SPAWN_GAP: f32 = 0.3;

/// The eight corners of a box in the world.
fn corners(pose: Pose, bounds: [Vec3; 2]) -> [Vec3; 8] {
    std::array::from_fn(|i| {
        let pick = |bit: usize| bounds[(i >> bit) & 1];
        let local = Vec3::new(pick(0).x, pick(1).y, pick(2).z);
        pose.position + pose.rotation * local
    })
}

/// Whether two objects are closer than `SPAWN_GAP` seen from above. Separating axes
/// test on the horizontal sides of both boxes.
fn footprints_overlap(a: (Pose, [Vec3; 2]), b: (Pose, [Vec3; 2])) -> bool {
    let (first, second) = (corners(a.0, a.1), corners(b.0, b.1));
    let span = |points: &[Vec3; 8], axis: Vec3| {
        points
            .iter()
            .map(|p| p.dot(axis))
            .fold((f32::MAX, f32::MIN), |(low, high), v| {
                (low.min(v), high.max(v))
            })
    };
    [a.0, b.0].into_iter().all(|pose| {
        let forward = heading(pose.rotation);
        [forward, Vec3::new(-forward.z, 0.0, forward.x)]
            .into_iter()
            .all(|axis| {
                let (low_a, high_a) = span(&first, axis);
                let (low_b, high_b) = span(&second, axis);
                low_a < high_b + SPAWN_GAP && low_b < high_a + SPAWN_GAP
            })
    })
}

/// The pose nearest to `wanted`, on rings of one metre around it, where a box of
/// `bounds` overlaps nothing in the layout. `wanted` itself (kept inside the area) if
/// there is no such spot within 30 m.
fn free_spot(layout: &Layout, wanted: Pose, bounds: [Vec3; 2]) -> Pose {
    const STEPS: u16 = 16;
    let free = |pose: Pose| {
        let cars = layout.cars.iter().map(|c| (c.pose, c.car_type.bounds()));
        let obstacles = layout
            .obstacles
            .iter()
            .map(|o| (o.pose, obstacle_bounds(o.kind)));
        !cars
            .chain(obstacles)
            .any(|other| footprints_overlap((pose, bounds), other))
    };
    let around = (1..=30u16).flat_map(|radius| {
        (0..STEPS).map(move |step| {
            let angle = f32::from(step) / f32::from(STEPS) * std::f32::consts::TAU;
            Vec3::new(angle.cos(), 0.0, angle.sin()) * f32::from(radius)
        })
    });
    std::iter::once(Vec3::ZERO)
        .chain(around)
        .map(|offset| {
            let moved = Pose {
                position: wanted.position + offset,
                ..wanted
            };
            clamped(moved, bounds)
        })
        .find(|&pose| free(pose))
        .unwrap_or_else(|| clamped(wanted, bounds))
}

/// Keeps a pose over the ground area and above the ground.
pub(crate) fn clamped(mut pose: Pose, bounds: [Vec3; 2]) -> Pose {
    let floor = floor_height(pose.rotation, bounds);
    pose.position.x = pose.position.x.clamp(-AREA, AREA);
    pose.position.z = pose.position.z.clamp(-AREA, AREA);
    pose.position.y = pose.position.y.min(MAX_HEIGHT).max(floor);
    pose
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

/// The pose after one press of a moving or turning command; `None` for other commands and
/// for roll and pitch of anything but the car.
fn transformed(object: Object, pose: Pose, bounds: [Vec3; 2], command: Command) -> Option<Pose> {
    let mut new = pose;
    let car = matches!(object, Object::Car(_));
    let step = ANGLE_STEP;
    match command {
        Command::Raise => new.position.y += HEIGHT_STEP,
        Command::Lower => new.position.y -= HEIGHT_STEP,
        // Yaw about the world's vertical, roll and pitch about the car's own axes.
        Command::YawLeft => new.rotation = Quat::from_rotation_y(step) * new.rotation,
        Command::YawRight => new.rotation = Quat::from_rotation_y(-step) * new.rotation,
        Command::RollLeft if car => new.rotation *= Quat::from_rotation_x(-step),
        Command::RollRight if car => new.rotation *= Quat::from_rotation_x(step),
        Command::PitchUp if car => new.rotation *= Quat::from_rotation_z(step),
        Command::PitchDown if car => new.rotation *= Quat::from_rotation_z(-step),
        _ => return None,
    }
    new.rotation = new.rotation.normalize();
    Some(clamped(new, bounds))
}

/// Yaw (about the world's vertical), pitch (about the car's side axis) and roll (about its
/// forward axis) of a rotation in degrees, applied in that order. Pitch is within 90
/// degrees either way; yaw and roll within 180.
pub fn euler_degrees(rotation: Quat) -> [f32; 3] {
    let (yaw, pitch, roll) = rotation.to_euler(EulerRot::YZX);
    [yaw.to_degrees(), pitch.to_degrees(), roll.to_degrees()]
}

/// The inverse of `euler_degrees`.
fn rotation_from_degrees([yaw, pitch, roll]: [f32; 3]) -> Quat {
    Quat::from_euler(
        EulerRot::YZX,
        yaw.to_radians(),
        pitch.to_radians(),
        roll.to_radians(),
    )
    .normalize()
}

/// The car's horizontal forward direction; for a car on its nose or tail, where its front
/// pointed before it was tipped up.
fn heading(rotation: Quat) -> Vec3 {
    let flat = Vec3::new(1.0, 0.0, 1.0);
    let forward = rotation * Vec3::X;
    if (forward * flat).length() > 0.3 {
        (forward * flat).normalize()
    } else {
        ((rotation * Vec3::Y) * flat * -forward.y.signum()).normalize_or(Vec3::X)
    }
}

/// The velocity of a launch at `speed_kmh` in `direction` relative to the heading of a car
/// turned by `rotation`, in the world; zero for no launch.
pub fn launch_velocity(speed_kmh: u32, direction: Direction, rotation: Quat) -> Vec3 {
    let forward = heading(rotation);
    let right = forward.cross(Vec3::Y);
    let along = match direction {
        Direction::Forward => forward,
        Direction::Right => right,
        Direction::Back => -forward,
        Direction::Left => -right,
    };
    along * (speed_kmh as f32 / 3.6)
}

/// An object being dragged.
/// The launch spin in degrees per second: pitch (positive raises the nose), roll
/// (positive to the right) and yaw (positive to the left), about the car's own axes.
pub type Spin = [i32; 3];

/// The spin of `spin` as rad/s about the car's own x, y and z axes.
pub fn spin_rad(spin: Spin) -> Vec3 {
    let [pitch, roll, yaw] = spin.map(|v| (v as f32).to_radians());
    Vec3::new(roll, yaw, pitch)
}

#[derive(Clone, Copy, Debug)]
struct Grab {
    object: Object,
    /// Height of the grabbed point, so that it stays under the cursor.
    height: f32,
    /// From the grabbed point to the object's origin, horizontal.
    offset: Vec3,
}

/// The editor's state. It is inactive while the simulation runs.
#[derive(Debug, Default)]
pub struct Editor {
    active: bool,
    selected: Option<Object>,
    grab: Option<Grab>,
    /// Where a left press on empty space happened.
    empty_press: Option<(f64, f64)>,
    history: History,
    /// The gizmo tool in use.
    pub tool: Tool,
    /// What the panels show of the gizmo.
    gizmo: GizmoView,
    /// The gizmo handle being dragged; boxed to keep the editor small.
    handle: Option<Box<Drag>>,
}

impl Editor {
    /// Whether edit mode is on; the simulation is paused then.
    pub fn active(&self) -> bool {
        self.active
    }

    /// The object to highlight.
    pub fn highlight(&self) -> Option<Object> {
        self.selected.filter(|_| self.active)
    }

    /// Enters or leaves edit mode. Nothing in the scene changes.
    pub fn toggle(&mut self) {
        self.active = !self.active;
        self.end_step();
    }

    /// Selects an object, or nothing; a drag in progress ends.
    pub fn select(&mut self, object: Option<Object>) {
        self.end_step();
        self.selected = object;
    }

    fn snapshot(&self, sim: &CarSim) -> Snapshot {
        Snapshot {
            layout: sim.layout().clone(),
            sun: None,
        }
    }

    /// Makes a change and records it for undo. Until `commit`, further changes join the
    /// same step (and need no further copy of the layout).
    fn edit(&mut self, sim: &mut CarSim, change: impl FnOnce(&mut Self, &mut CarSim)) {
        let before = (!self.history.merging).then(|| self.snapshot(sim));
        change(self, sim);
        if let Some(before) = before
            && before.layout != *sim.layout()
        {
            self.history.push(before);
            self.history.redo.clear();
            self.history.merging = true;
        }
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

    /// Takes back the last change of the layout (the launches are part of it) (and the sun, if a loaded
    /// scene file changed it). Only in edit mode.
    pub fn undo(&mut self, sim: &mut CarSim, sun: &mut Sun) {
        if !self.active {
            return;
        }
        self.end_step();
        let mut current = self.snapshot(sim);
        // A drag that ended where it began leaves a step that changes nothing.
        while let Some(previous) = self.history.undo.pop_back() {
            if previous != current {
                if let Some(earlier) = previous.sun {
                    current.sun = Some(*sun);
                    *sun = earlier;
                }
                self.apply(sim, &previous);
                self.history.redo.push(current);
                break;
            }
        }
    }

    /// Does again what `undo` took back. Only in edit mode.
    pub fn redo(&mut self, sim: &mut CarSim, sun: &mut Sun) {
        if !self.active {
            return;
        }
        self.end_step();
        if let Some(next) = self.history.redo.pop() {
            let mut current = self.snapshot(sim);
            if let Some(later) = next.sun {
                current.sun = Some(*sun);
                *sun = later;
            }
            self.apply(sim, &next);
            self.history.push(current);
        }
    }

    fn apply(&mut self, sim: &mut CarSim, snapshot: &Snapshot) {
        sim.set_layout(&snapshot.layout);
        self.selected = self.selected.filter(|object| object.pose(sim).is_some());
    }

    /// Replaces the scene with a loaded scene file: layout (with undamaged cars and their
    /// launches) and sun; nothing is selected. One undo step, which also brings the sun back.
    pub fn load_scene(&mut self, sim: &mut CarSim, scene: &SceneData, sun: &mut Sun) {
        self.end_step();
        let mut before = self.snapshot(sim);
        before.sun = Some(*sun);
        scene.apply(sim);
        *sun = scene.sun;
        self.selected = None;
        self.history.push(before);
        self.history.redo.clear();
    }

    /// Adds an obstacle on the ground at `at` (kept inside the area) and selects it. Does
    /// nothing outside edit mode or when the layout is full.
    pub fn add(&mut self, sim: &mut CarSim, kind: ObstacleKind, at: Vec3) {
        if !self.active {
            return;
        }
        self.end_step();
        // A ramp rises along the car's heading, so that the car can drive up it.
        let rotation = match kind {
            ObstacleKind::Ramp => {
                let forward = heading(sim.car_pose().rotation);
                let yaw = Quat::from_rotation_y((-forward.z).atan2(forward.x));
                yaw * Quat::from_rotation_z(car::RAMP_ANGLE_DEG.to_radians())
            }
            ObstacleKind::Wall
            | ObstacleKind::Pillar
            | ObstacleKind::ThinPillar
            | ObstacleKind::NarrowBarrier
            | ObstacleKind::LowBlock => Quat::IDENTITY,
        };
        let upright = Pose {
            position: Vec3::new(at.x, 0.0, at.z),
            rotation,
        };
        let pose = clamped(upright, obstacle_bounds(kind));
        self.edit(sim, |editor, sim| {
            if let Some(id) = sim.add_obstacle(kind, pose) {
                editor.selected = Some(Object::Obstacle(id));
            }
        });
        self.commit();
    }

    /// Adds a car of `car_type` on its wheels at `at` (kept inside the area), or at the
    /// nearest spot where it overlaps no car and no obstacle, heading along `facing`
    /// (the camera's view; only its horizontal part counts), and selects it. Does nothing outside edit mode or when the scene holds `MAX_CARS`.
    pub fn add_car(&mut self, sim: &mut CarSim, car_type: CarType, at: Vec3, facing: Vec3) {
        if !self.active || sim.car_count() >= MAX_CARS {
            return;
        }
        self.end_step();
        let along = Vec3::new(facing.x, 0.0, facing.z).normalize_or(Vec3::X);
        let upright = Pose {
            position: Vec3::new(at.x, 0.0, at.z),
            rotation: Quat::from_rotation_y((-along.z).atan2(along.x)),
        };
        let pose = free_spot(sim.layout(), upright, car_type.bounds());
        self.edit(sim, |editor, sim| {
            if let Ok(index) = sim.add_car(car_type, pose) {
                editor.selected = Some(Object::Car(sim.layout().cars[index].id));
            }
        });
        self.commit();
    }

    /// Whether `delete` would remove the selection: an obstacle, or a car while more than
    /// one remains.
    pub fn can_delete(&self, sim: &CarSim) -> bool {
        match self.highlight() {
            Some(Object::Car(_)) => sim.car_count() > 1,
            Some(Object::Obstacle(_)) => true,
            None => false,
        }
    }

    /// Deletes the selected obstacle or car (never the last car). Only in edit mode.
    pub fn delete(&mut self, sim: &mut CarSim) {
        if !self.can_delete(sim) {
            return;
        }
        let Some(object) = self.highlight() else {
            return;
        };
        self.end_step();
        self.edit(sim, |editor, sim| {
            let gone = match object {
                Object::Obstacle(id) => sim.remove_obstacle(id),
                Object::Car(id) => sim
                    .layout()
                    .index_of(id)
                    .is_some_and(|index| sim.remove_car(index)),
            };
            if gone {
                editor.selected = None;
            }
        });
        self.commit();
    }

    /// Makes the selected car the driven one. Only in edit mode. One undo step.
    pub fn drive(&mut self, sim: &mut CarSim) {
        let Some(Object::Car(id)) = self.highlight() else {
            return;
        };
        self.end_step();
        self.edit(sim, |_, sim| {
            if let Some(index) = sim.layout().index_of(id) {
                sim.set_driven(index);
            }
        });
        self.commit();
    }

    /// Moves the selected object to `position`, within the limits of the other edits. Does
    /// nothing outside edit mode. Part of the current undo step (see `commit`).
    pub fn set_position(&mut self, sim: &mut CarSim, position: Vec3) {
        if let Some(object) = self.highlight()
            && let Some(pose) = object.pose(sim)
            && let Some(bounds) = object.bounds(sim)
        {
            let pose = clamped(Pose { position, ..pose }, bounds);
            self.edit(sim, |_, sim| object.place(sim, pose));
        }
    }

    /// Turns the selected car to yaw, pitch and roll in degrees (see `euler_degrees`),
    /// lifting it if it would reach into the ground. Does nothing unless a car is selected
    /// in edit mode.
    pub fn set_car_angles(&mut self, sim: &mut CarSim, angles: [f32; 3]) {
        if let Some(object @ Object::Car(_)) = self.highlight()
            && let Some(old) = object.pose(sim)
            && let Some(bounds) = object.bounds(sim)
        {
            let pose = Pose {
                rotation: rotation_from_degrees(angles),
                ..old
            };
            self.edit(sim, |_, sim| object.place(sim, clamped(pose, bounds)));
        }
    }

    /// Turns the selected obstacle about the world's vertical to `degrees` of yaw (see
    /// `euler_degrees`); a tilt it has from a scene file stays. Does nothing unless an
    /// obstacle is selected in edit mode.
    pub fn set_yaw(&mut self, sim: &mut CarSim, degrees: f32) {
        if let Some(object @ Object::Obstacle(_)) = self.highlight()
            && let Some(old) = object.pose(sim)
            && let Some(bounds) = object.bounds(sim)
        {
            let [yaw, ..] = euler_degrees(old.rotation);
            let turn = Quat::from_rotation_y((degrees - yaw).to_radians());
            let pose = Pose {
                rotation: (turn * old.rotation).normalize(),
                ..old
            };
            self.edit(sim, |_, sim| object.place(sim, clamped(pose, bounds)));
        }
    }

    /// Asks for the selected car to be of another type: the layout gets the type, and the
    /// car's place in it is brought inside the type's limits. The running scene is rebuilt
    /// for the type by whoever owns the cars' assets (`car_model::CarLibrary::sync`). Does
    /// nothing unless a car is selected in edit mode. One undo step, which also brings the
    /// other type back.
    pub fn set_car_type(&mut self, sim: &mut CarSim, car_type: CarType) {
        let Some(Object::Car(id)) = self.highlight() else {
            return;
        };
        if sim.layout().car(id).is_none_or(|c| c.car_type == car_type) {
            return;
        }
        self.end_step();
        self.edit(sim, |_, sim| {
            sim.set_car_type(id, car_type);
            if let Some(pose) = sim.layout().car(id).map(|c| c.pose) {
                let lifted = clamped(pose, car_type.bounds());
                if lifted != pose {
                    sim.place_car(id, lifted);
                }
            }
        });
        self.commit();
    }

    /// The car whose launch the keys change: the selected one in edit mode, else the
    /// driven one.
    pub fn launch_target(&self, sim: &CarSim) -> CarId {
        match self.highlight() {
            Some(Object::Car(id)) => id,
            _ => sim.layout().driven,
        }
    }

    /// The launch of `launch_target`.
    pub fn launch(&self, sim: &CarSim) -> Launch {
        let car = sim.layout().car(self.launch_target(sim));
        car.map_or_else(Launch::default, |c| c.launch)
    }

    /// Changes the launch of `launch_target`, limited as `Launch::limited` does. Part of
    /// the current undo step.
    fn change_launch(&mut self, sim: &mut CarSim, change: impl FnOnce(&mut Launch)) {
        let id = self.launch_target(sim);
        let old = self.launch(sim);
        let mut launch = old;
        change(&mut launch);
        let launch = launch.limited();
        if launch != old {
            self.edit(sim, |_, sim| sim.set_launch(id, launch));
        }
    }

    /// Sets the launch spin (see `Spin`).
    pub fn set_spin_dps(&mut self, sim: &mut CarSim, spin: Spin) {
        self.change_launch(sim, |launch| launch.spin_dps = spin);
    }

    pub fn set_speed_kmh(&mut self, sim: &mut CarSim, speed: u32) {
        self.change_launch(sim, |launch| launch.speed_kmh = speed);
    }

    pub fn set_direction(&mut self, sim: &mut CarSim, direction: Direction) {
        self.change_launch(sim, |launch| launch.direction = direction);
    }

    /// What the status line shows, to notice changes without building it.
    pub fn summary(&self, sim: &CarSim) -> Summary {
        Summary {
            active: self.active,
            selected: self.selected,
            driven: sim.layout().driven,
            car: sim
                .layout()
                .car(self.launch_target(sim))
                .map(|c| (c.car_type, c.number, c.launch)),
            cars: sim.car_count(),
        }
    }

    /// What C centres the camera on: the selected object, or else the car.
    pub fn centre(&self, sim: &CarSim) -> Vec3 {
        let selected = self.selected.and_then(|object| object.pose(sim));
        selected.unwrap_or_else(|| sim.car_pose()).position
    }

    /// The left button went down at `cursor`. Returns whether an object was grabbed;
    /// otherwise the button is free to orbit the camera.
    pub fn press(&mut self, sim: &CarSim, ray: &Ray, cursor: (f64, f64)) -> bool {
        if !self.active {
            return false;
        }
        self.commit();
        let Some((object, distance)) = pick(sim, ray) else {
            self.empty_press = Some(cursor);
            return false;
        };
        let point = ray.origin + ray.direction * distance;
        let Some(pose) = object.pose(sim) else {
            return false;
        };
        let offset = (pose.position - point) * Vec3::new(1.0, 0.0, 1.0);
        self.selected = Some(object);
        self.grab = Some(Grab {
            object,
            height: point.y,
            offset,
        });
        true
    }

    /// Moves the grabbed object with the cursor.
    pub fn drag(&mut self, sim: &mut CarSim, ray: &Ray) {
        let Some(grab) = self.grab else {
            return;
        };
        let Some(point) = ray.on_plane(grab.height) else {
            return;
        };
        let (Some(pose), Some(bounds)) = (grab.object.pose(sim), grab.object.bounds(sim)) else {
            return;
        };
        let target = point + grab.offset;
        let moved = clamped(
            Pose {
                position: Vec3::new(target.x, pose.position.y, target.z),
                ..pose
            },
            bounds,
        );
        // Placing stops the car, so a grab without a movement must place nothing.
        if moved.position.distance(pose.position) > 1e-4 {
            self.edit(sim, |_, sim| grab.object.place(sim, moved));
        }
    }

    /// The left button went up (at `cursor`), or the drag has to end without one.
    pub fn release(&mut self, cursor: Option<(f64, f64)>) {
        // A drag is one undo step; a field being edited ends its own (see `editor_ui`).
        let dragged = self.grab.take().is_some();
        if self.handle.take().is_some() || dragged {
            self.history.merging = false;
        }
        if let (Some((x, y)), Some((now_x, now_y))) = (self.empty_press.take(), cursor)
            && (now_x - x).hypot(now_y - y) < CLICK_SLOP
        {
            self.selected = None;
        }
    }

    /// R: back to the edited layout.
    pub fn reset(&mut self, sim: &mut CarSim) {
        self.end_step();
        sim.reset();
    }

    /// Whether a key command does anything in the current mode: only the launch settings
    /// can change outside edit mode.
    pub fn accepts(&self, command: Command) -> bool {
        self.active
            || matches!(
                command,
                Command::Faster | Command::Slower | Command::TurnLaunch
            )
    }

    /// Carries out a key command.
    pub fn command(&mut self, sim: &mut CarSim, command: Command) {
        self.commit();
        match command {
            Command::Faster => {
                self.change_launch(sim, |launch| launch.speed_kmh += SPEED_STEP_KMH);
            }
            Command::Slower => self.change_launch(sim, |launch| {
                launch.speed_kmh = launch.speed_kmh.saturating_sub(SPEED_STEP_KMH);
            }),
            Command::TurnLaunch => {
                self.change_launch(sim, |launch| launch.direction = launch.direction.next());
            }
            _ => {
                if let Some(object) = self.highlight()
                    && let Some(old) = object.pose(sim)
                    && let Some(bounds) = object.bounds(sim)
                    && let Some(pose) = transformed(object, old, bounds, command)
                {
                    self.edit(sim, |_, sim| object.place(sim, pose));
                }
            }
        }
        self.commit();
    }

    /// Enter: from edit mode, runs what is on screen; while running, goes back to the
    /// edited layout and runs that again. Either way every car gets its launch.
    pub fn start(&mut self, sim: &mut CarSim) {
        self.end_step();
        if self.active {
            self.toggle();
        } else {
            sim.reset();
        }
        sim.launch_all();
    }

    /// Backspace: the default scene, with nothing selected. Can be undone.
    pub fn restore_default(&mut self, sim: &mut CarSim) {
        self.end_step();
        self.edit(sim, |editor, sim| {
            sim.restore_default();
            editor.selected = None;
        });
        self.commit();
    }

    /// Mode, selection, driven car and launch in one line. The launch is that of
    /// `launch_target`, named when the scene has several cars.
    pub fn status(&self, sim: &CarSim) -> String {
        let several = sim.car_count() > 1;
        let driven = sim.car_name(sim.driven_index());
        let mode = if self.active {
            let selected = self
                .selected
                .map_or_else(|| "nothing".to_string(), |object| object.name(sim));
            let driving = if several {
                format!(" | driving {driven}")
            } else {
                String::new()
            };
            format!("EDIT (E resume, Enter start) | selected: {selected}{driving}")
        } else {
            let driving = if several {
                format!(" | driving {driven} (Tab switches)")
            } else {
                String::new()
            };
            format!("RUN (E edit, Enter replay, R restore, Backspace default){driving}")
        };
        let launch = self.launch(sim);
        let whose = match sim.layout().index_of(self.launch_target(sim)) {
            Some(index) if several => format!(" of {}", sim.car_name(index)),
            _ => String::new(),
        };
        let [pitch, roll, yaw] = launch.spin_dps;
        let spin = if launch.spin_dps == [0; 3] {
            String::new()
        } else {
            format!(", spin pitch {pitch} roll {roll} yaw {yaw} deg/s")
        };
        format!(
            "{mode} | launch{whose} {} km/h {}{spin}",
            launch.speed_kmh,
            launch.direction.name()
        )
    }
}

/// See `Editor::summary`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Summary {
    active: bool,
    selected: Option<Object>,
    driven: CarId,
    /// Type, number and launch of the car whose launch the status shows.
    car: Option<(CarType, u32, Launch)>,
    cars: usize,
}

/// The keys of the editor, for the stderr line.
pub const KEYS: &str = "E edit/resume, Enter start with launch, R restore edited layout, \
Backspace default scene, Tab next car (run mode, several cars), +/- launch speed, T launch direction (of the selected car, else the driven one); in edit mode: left click/drag \
select and move, H hide or show the editor panels, 1/2/3 select, move and rotate tool (the gizmo drags along or round one axis), Delete removes the selected obstacle or car, Ctrl+Z undo, Ctrl+Y or \
Ctrl+Shift+Z redo, Ctrl+S save the scene file; camera: W/A/S/D fly, Space up, Ctrl down, Shift faster, right drag look, \
wheel forward/back, C centre on selection; Up/Down height, Left/Right yaw, Z/X roll, \
F/V pitch";

#[cfg(test)]
mod tests {
    use glam::{Mat4, camera};

    use super::*;
    use crate::car::{
        CAR_REST_HEIGHT, DEFAULT_CAR, DEFAULT_PILLAR, DEFAULT_WALL, MAX_OBSTACLES, WALL,
    };
    use crate::vehicle::CarInput;

    /// A ray straight down onto (x, z).
    fn down(x: f32, z: f32) -> Ray {
        Ray {
            origin: Vec3::new(x, 30.0, z),
            direction: Vec3::NEG_Y,
        }
    }

    fn editing() -> Editor {
        let mut editor = Editor::default();
        editor.toggle();
        editor
    }

    const CAR_OBJECT: Object = Object::Car(DEFAULT_CAR);
    const WALL_OBJECT: Object = Object::Obstacle(DEFAULT_WALL);
    const PILLAR_OBJECT: Object = Object::Obstacle(DEFAULT_PILLAR);

    fn pose_of(sim: &CarSim, object: Object) -> Pose {
        object.pose(sim).expect("the object exists")
    }

    fn wall(sim: &CarSim) -> Pose {
        pose_of(sim, WALL_OBJECT)
    }

    fn pillar(sim: &CarSim) -> Pose {
        pose_of(sim, PILLAR_OBJECT)
    }

    fn select(editor: &mut Editor, sim: &CarSim, object: Object) {
        let at = pose_of(sim, object).position;
        assert!(editor.press(sim, &down(at.x, at.z), (0.0, 0.0)));
        editor.release(Some((0.0, 0.0)));
        assert_eq!(editor.highlight(), Some(object));
    }

    fn press(editor: &mut Editor, sim: &mut CarSim, command: Command, times: u32) {
        for _ in 0..times {
            editor.command(sim, command);
        }
    }

    fn run(sim: &mut CarSim, ticks: u32) {
        for _ in 0..ticks {
            sim.step(CarInput::default());
        }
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
        let mut sim = CarSim::new();
        let object = |ray: Ray, sim: &CarSim| pick(sim, &ray).map(|(object, _)| object);
        assert_eq!(object(down(50.0, 0.0), &sim), Some(CAR_OBJECT));
        assert_eq!(object(down(-0.5, 7.0), &sim), Some(WALL_OBJECT));
        assert_eq!(object(down(3.0, -4.5), &sim), Some(PILLAR_OBJECT));
        assert_eq!(object(down(20.0, 20.0), &sim), None);
        // Along the ground towards -x: the car hides the wall.
        let level = Ray {
            origin: Vec3::new(60.0, 1.0, 0.0),
            direction: Vec3::NEG_X,
        };
        assert_eq!(object(level, &sim), Some(CAR_OBJECT));
        // A quarter turn swaps the wall's long and short sides.
        let mut turned = wall(&sim);
        turned.rotation = Quat::from_rotation_y(PI * 0.5);
        sim.place_obstacle(DEFAULT_WALL, turned);
        assert_eq!(object(down(-0.5, 7.0), &sim), None);
        assert_eq!(object(down(6.0, 0.0), &sim), Some(WALL_OBJECT));
    }

    #[test]
    fn dragging_keeps_the_grabbed_point_under_the_cursor() {
        let mut sim = CarSim::new();
        let mut editor = editing();
        let eye = Vec3::new(60.0, 10.0, 8.0);
        let towards = |point: Vec3| Ray {
            origin: eye,
            direction: (point - eye).normalize(),
        };
        let start = sim.car_pose().position;
        // A point on the car's roof, off its centre.
        let grabbed = start + Vec3::new(1.0, 0.56, 0.3);
        let ray = towards(grabbed);
        assert!(editor.press(&sim, &ray, (0.0, 0.0)));
        let (_, distance) = pick(&sim, &ray).expect("hit");
        let point = ray.origin + ray.direction * distance;
        editor.drag(&mut sim, &ray);
        assert!(sim.car_pose().position.distance(start) < 1e-3, "no jump");
        let moved = point + Vec3::new(-20.0, 0.0, 5.0);
        editor.drag(&mut sim, &towards(moved));
        let now = sim.car_pose().position;
        assert!(
            now.distance(start + Vec3::new(-20.0, 0.0, 5.0)) < 1e-3,
            "{now}"
        );
        // Above the horizon: stays.
        editor.drag(&mut sim, &towards(eye + Vec3::new(-1.0, 0.5, 0.0)));
        assert_eq!(sim.car_pose().position, now);
        editor.release(None);
        editor.drag(&mut sim, &towards(point));
        assert_eq!(sim.car_pose().position, now);
    }

    #[test]
    fn a_click_on_empty_ground_deselects_and_an_orbit_drag_does_not() {
        let sim = CarSim::new();
        let mut editor = editing();
        select(&mut editor, &sim, PILLAR_OBJECT);
        assert!(!editor.press(&sim, &down(30.0, 30.0), (10.0, 10.0)));
        editor.release(Some((90.0, 10.0)));
        assert_eq!(editor.highlight(), Some(PILLAR_OBJECT));
        assert!(!editor.press(&sim, &down(30.0, 30.0), (10.0, 10.0)));
        editor.release(Some((11.0, 10.0)));
        assert_eq!(editor.highlight(), None);
    }

    #[test]
    fn keys_move_and_turn_above_the_ground() {
        let mut sim = CarSim::new();
        let mut editor = editing();
        select(&mut editor, &sim, CAR_OBJECT);
        press(&mut editor, &mut sim, Command::Lower, 10);
        assert!((sim.car_pose().position.y - CAR_REST_HEIGHT).abs() < 1e-5);
        press(&mut editor, &mut sim, Command::Raise, 4);
        assert!((sim.car_pose().position.y - CAR_REST_HEIGHT - 1.0).abs() < 1e-5);
        press(&mut editor, &mut sim, Command::RollRight, 12);
        assert!((sim.car_pose().rotation * Vec3::Y).y < -0.999);
        press(&mut editor, &mut sim, Command::Lower, 40);
        assert!((sim.car_pose().position.y - 0.65).abs() < 1e-4);
        // Turning only ever pushes it up, so it is lowered onto its side again.
        press(&mut editor, &mut sim, Command::RollRight, 6);
        press(&mut editor, &mut sim, Command::Lower, 4);
        assert!((sim.car_pose().position.y - 0.93).abs() < 1e-4);
        press(&mut editor, &mut sim, Command::Raise, 200);
        assert_eq!(sim.car_pose().position.y, MAX_HEIGHT);
        // Walls only yaw.
        select(&mut editor, &sim, WALL_OBJECT);
        press(&mut editor, &mut sim, Command::RollRight, 1);
        press(&mut editor, &mut sim, Command::PitchUp, 1);
        assert_eq!(wall(&sim).rotation, Quat::IDENTITY);
        press(&mut editor, &mut sim, Command::YawLeft, 6);
        assert!((wall(&sim).rotation * Vec3::X).z < -0.999);
        press(&mut editor, &mut sim, Command::Lower, 1);
        assert_eq!(wall(&sim).position.y, WALL.half_extents.y);
    }

    #[test]
    fn euler_angles_follow_the_keys_and_round_trip() {
        let mut sim = CarSim::new();
        let mut editor = editing();
        select(&mut editor, &sim, CAR_OBJECT);
        editor.set_car_angles(&mut sim, [30.0, 0.0, 0.0]);
        let raise = |editor: &mut Editor, sim: &mut CarSim, command| {
            press(editor, sim, command, 1);
            euler_degrees(sim.car_pose().rotation)
        };
        let close = |a: [f32; 3], e: [f32; 3]| {
            assert!(
                a.iter().zip(e).all(|(a, e)| (a - e).abs() < 0.01),
                "{a:?} {e:?}"
            );
        };
        close(
            raise(&mut editor, &mut sim, Command::YawLeft),
            [45.0, 0.0, 0.0],
        );
        close(
            raise(&mut editor, &mut sim, Command::PitchUp),
            [45.0, 15.0, 0.0],
        );
        close(
            raise(&mut editor, &mut sim, Command::RollRight),
            [45.0, 15.0, 15.0],
        );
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
        let mut sim = CarSim::new();
        let mut editor = editing();
        let start = sim.state_hash();
        editor.set_position(&mut sim, Vec3::ZERO);
        editor.set_car_angles(&mut sim, [0.0, 0.0, 180.0]);
        assert_eq!(sim.state_hash(), start);
        editor.select(Some(CAR_OBJECT));
        editor.set_position(&mut sim, Vec3::new(500.0, -3.0, -500.0));
        let position = sim.car_pose().position;
        assert_eq!(position, Vec3::new(AREA, CAR_REST_HEIGHT, -AREA));
        editor.set_position(&mut sim, Vec3::new(0.0, 100.0, 0.0));
        assert_eq!(sim.car_pose().position.y, MAX_HEIGHT);
        editor.set_position(&mut sim, Vec3::new(0.0, 0.0, 0.0));
        editor.set_car_angles(&mut sim, [0.0, 0.0, 180.0]);
        assert!(sim.car_pose().position.y >= CAR_REST_HEIGHT - 1e-4);
        editor.set_speed_kmh(&mut sim, 900);
        assert_eq!(editor.launch(&sim).speed_kmh, MAX_SPEED_KMH);
        editor.toggle();
        let paused = sim.state_hash();
        editor.set_position(&mut sim, Vec3::ZERO);
        assert_eq!(sim.state_hash(), paused);
    }

    #[test]
    fn nothing_moves_outside_edit_mode() {
        let mut sim = CarSim::new();
        let mut editor = editing();
        select(&mut editor, &sim, CAR_OBJECT);
        editor.toggle();
        press(&mut editor, &mut sim, Command::Raise, 1);
        assert!(!editor.press(&sim, &down(50.0, 0.0), (0.0, 0.0)));
        assert_eq!(sim.car_pose().position.y, CAR_REST_HEIGHT);
        assert!(!editor.accepts(Command::Raise) && editor.accepts(Command::Faster));
    }

    #[test]
    fn launch_follows_the_heading() {
        let sim = CarSim::new();
        let mut direction = Direction::Forward;
        let facing = sim.car_pose().rotation;
        let close = |v: Vec3, e: Vec3| assert!(v.distance(e) < 1e-4, "{v} {e}");
        let velocity = |direction, facing| launch_velocity(36, direction, facing);
        close(velocity(direction, facing), Vec3::NEG_X * 10.0);
        // Facing -x, its right is -z.
        direction = Direction::Right;
        close(velocity(direction, facing), Vec3::NEG_Z * 10.0);
        direction = Direction::Forward;
        // On its roof, on its nose and on its tail it keeps the same heading.
        for tip in [
            Quat::from_rotation_x(PI),
            Quat::from_rotation_z(PI * 0.5),
            Quat::from_rotation_z(-PI * 0.5),
        ] {
            close(velocity(direction, facing * tip), Vec3::NEG_X * 10.0);
        }
    }

    #[test]
    fn start_launches_reset_restores_the_layout_and_default_restores_the_scene() {
        let mut sim = CarSim::new();
        let default = sim.state_hash();
        let mut editor = editing();
        select(&mut editor, &sim, PILLAR_OBJECT);
        press(&mut editor, &mut sim, Command::YawLeft, 3);
        select(&mut editor, &sim, CAR_OBJECT);
        press(&mut editor, &mut sim, Command::Raise, 4);
        press(&mut editor, &mut sim, Command::Faster, 5);
        let (car, turned) = (sim.car_pose(), pillar(&sim));
        editor.start(&mut sim);
        assert!(!editor.active());
        let speed = sim.car_velocity().0;
        assert!(speed.distance(Vec3::NEG_X * (50.0 / 3.6)) < 1e-4, "{speed}");
        run(&mut sim, 120);
        let first = sim.state_hash();
        assert!(sim.car_pose().position.distance(car.position) > 3.0);
        // Pausing and resuming changes nothing.
        editor.toggle();
        editor.toggle();
        assert_eq!(sim.state_hash(), first);
        // Enter while running replays.
        editor.start(&mut sim);
        run(&mut sim, 120);
        assert_eq!(sim.state_hash(), first);
        sim.reset();
        assert_eq!(sim.car_pose().position, car.position);
        assert!(sim.car_pose().rotation.angle_between(car.rotation) < 1e-3);
        assert_eq!(pillar(&sim).rotation, turned.rotation);
        assert_eq!(sim.car_velocity(), (Vec3::ZERO, Vec3::ZERO));
        editor.restore_default(&mut sim);
        assert_eq!(sim.state_hash(), default);
        assert_eq!(pillar(&sim).rotation, Quat::IDENTITY);
        assert_eq!(editor.launch(&sim).speed_kmh, 0);
    }

    #[test]
    fn the_launch_spins_the_car_and_can_be_undone() {
        let mut sim = CarSim::new();
        run(&mut sim, 30);
        let mut editor = editing();
        editor.set_spin_dps(&mut sim, [-180, 0, 1000]);
        assert_eq!(editor.launch(&sim).spin_dps, [-180, 0, MAX_SPIN_DPS]);
        editor.set_spin_dps(&mut sim, [-180, 0, 0]);
        // Lift the car, so that the ground does not stop the spin at once.
        editor.select(Some(CAR_OBJECT));
        editor.set_position(&mut sim, Vec3::new(50.0, 15.0, 0.0));
        editor.start(&mut sim);
        let (_, spin) = sim.car_velocity();
        let local = sim.car_pose().rotation.inverse() * spin;
        assert!(local.distance(Vec3::new(0.0, 0.0, -PI)) < 1e-4, "{local}");
        run(&mut sim, 20);
        let nose = sim.car_pose().rotation * Vec3::X;
        assert!(nose.y < -0.5, "{nose}");
        editor.toggle();
        editor.undo(&mut sim, &mut Sun::default());
        editor.undo(&mut sim, &mut Sun::default());
        assert_eq!(editor.launch(&sim).spin_dps, [0; 3]);
    }

    #[test]
    fn a_car_jumps_off_an_added_ramp() {
        let mut sim = CarSim::new();
        run(&mut sim, 30);
        let mut editor = editing();
        editor.add(&mut sim, ObstacleKind::Ramp, Vec3::new(30.0, 0.0, 0.0));
        let Some(Object::Obstacle(id)) = editor.highlight() else {
            panic!("the ramp is selected");
        };
        let ramp = sim.layout().obstacle(id).expect("added").pose;
        // On the ground, rising towards where the car looks (-x).
        let bounds = obstacle_bounds(ObstacleKind::Ramp);
        assert!((ramp.position.y - floor_height(ramp.rotation, bounds)).abs() < 1e-5);
        let up = ramp.rotation * Vec3::X;
        assert!(up.x < -0.95 && (up.y - car::RAMP_ANGLE_DEG.to_radians().sin()).abs() < 1e-4);
        editor.toggle();
        sim.launch(Vec3::NEG_X * (60.0 / 3.6));
        let (mut highest, mut farthest) = (0.0_f32, 0.0_f32);
        for _ in 0..240 {
            sim.step(CarInput::default());
            let position = sim.car_pose().position;
            highest = highest.max(position.y);
            farthest = farthest.max(50.0 - position.x);
        }
        assert!(highest > CAR_REST_HEIGHT + 1.2, "{highest}");
        // It flies on well past the ramp's top end, at about x = 27.6.
        assert!(farthest > 30.0, "{farthest}");
    }

    #[test]
    fn a_moved_pillar_is_solid_where_it_now_stands() {
        let mut sim = CarSim::new();
        run(&mut sim, 10);
        let mut moved = pillar(&sim);
        moved.position = Vec3::new(44.0, 2.0, 0.0);
        sim.place_obstacle(DEFAULT_PILLAR, moved);
        sim.launch(Vec3::NEG_X * 10.0);
        run(&mut sim, 90);
        assert!(sim.damage_version() > 0);
        assert!(sim.car_pose().position.x > 45.0);
    }

    fn names(sim: &CarSim) -> Vec<String> {
        Object::all(sim).map(|object| object.name(sim)).collect()
    }

    #[test]
    fn the_type_of_the_car_is_a_change_of_the_layout_that_can_be_undone() {
        let mut sim = CarSim::new();
        let mut sun = Sun::default();
        let mut editor = Editor::default();
        // Outside edit mode nothing changes.
        editor.set_car_type(&mut sim, CarType::Crossover);
        assert_eq!(sim.layout().cars[0].car_type, CarType::Sedan);
        editor.toggle();
        editor.select(Some(CAR_OBJECT));
        editor.set_car_type(&mut sim, CarType::Crossover);
        assert_eq!(sim.layout().cars[0].car_type, CarType::Crossover);
        assert_eq!(sim.wanted_type(), Some(CarType::Crossover));
        assert_eq!(names(&sim)[0], "crossover 1");
        assert!(editor.status(&sim).contains("selected: crossover 1"));
        // Asking again for the same type is not a step.
        editor.set_car_type(&mut sim, CarType::Crossover);
        editor.undo(&mut sim, &mut sun);
        assert_eq!(sim.layout().cars[0].car_type, CarType::Sedan);
        assert_eq!(sim.wanted_type(), None);
        assert!(!editor.can_undo());
        editor.redo(&mut sim, &mut sun);
        assert_eq!(sim.layout().cars[0].car_type, CarType::Crossover);
        // The limits that keep the car above the ground are those of its type: turned
        // onto its roof, the crossover's is higher.
        let roof_height = |sim: &CarSim| sim.layout().cars[0].pose.position.y;
        editor.set_car_angles(&mut sim, [0.0, 0.0, 180.0]);
        let low = Vec3::new(50.0, 0.0, 0.0);
        editor.set_position(&mut sim, low);
        assert!(
            (roof_height(&sim) - 0.85).abs() < 1e-4,
            "{}",
            roof_height(&sim)
        );
        editor.set_car_type(&mut sim, CarType::Sedan);
        editor.set_position(&mut sim, low);
        assert!(
            (roof_height(&sim) - 0.65).abs() < 1e-4,
            "{}",
            roof_height(&sim)
        );
        // Going to a taller type lifts a car that would then be in the ground.
        editor.set_car_type(&mut sim, CarType::Crossover);
        assert!(
            (roof_height(&sim) - 0.85).abs() < 1e-4,
            "{}",
            roof_height(&sim)
        );
        // Loading the default scene brings the sedan back.
        editor.restore_default(&mut sim);
        assert_eq!(sim.layout().cars[0].car_type, CarType::Sedan);
    }

    #[test]
    fn obstacles_are_added_and_deleted_and_the_last_car_cannot_be() {
        let mut sim = CarSim::new();
        let mut editor = editing();
        assert_eq!(names(&sim), ["sedan 1", "wall 1", "pillar 1"]);
        editor.add(&mut sim, ObstacleKind::Wall, Vec3::new(500.0, 7.0, 3.0));
        let added = editor.highlight().expect("selected");
        assert_eq!(added.name(&sim), "wall 2");
        assert_eq!(
            pose_of(&sim, added).position,
            Vec3::new(AREA, WALL.half_extents.y, 3.0)
        );
        // Deleting an earlier one changes neither the other's identity nor its name.
        editor.select(Some(WALL_OBJECT));
        editor.delete(&mut sim);
        assert_eq!(editor.highlight(), None);
        assert_eq!(names(&sim), ["sedan 1", "pillar 1", "wall 2"]);
        assert_eq!(added.name(&sim), "wall 2");
        editor.select(Some(CAR_OBJECT));
        editor.delete(&mut sim);
        assert_eq!(names(&sim)[0], "sedan 1");
        for _ in 0..MAX_OBSTACLES + 3 {
            editor.add(&mut sim, ObstacleKind::Pillar, Vec3::new(30.0, 0.0, 30.0));
        }
        assert_eq!(sim.layout().obstacles.len(), MAX_OBSTACLES);
        sim.reset();
        assert_eq!(sim.layout().obstacles.len(), MAX_OBSTACLES);
        editor.toggle();
        editor.add(&mut sim, ObstacleKind::Pillar, Vec3::ZERO);
        editor.delete(&mut sim);
        assert_eq!(sim.layout().obstacles.len(), MAX_OBSTACLES);
    }

    #[test]
    fn undo_and_redo_cover_every_kind_of_edit() {
        let mut sim = CarSim::new();
        let mut editor = editing();
        let mut sun = Sun::default();
        let mut states = vec![editor.snapshot(&sim)];
        editor.add(&mut sim, ObstacleKind::Pillar, Vec3::new(20.0, 0.0, 9.0));
        states.push(editor.snapshot(&sim));
        press(&mut editor, &mut sim, Command::YawLeft, 1);
        states.push(editor.snapshot(&sim));
        editor.select(Some(WALL_OBJECT));
        editor.delete(&mut sim);
        states.push(editor.snapshot(&sim));
        press(&mut editor, &mut sim, Command::Faster, 1);
        states.push(editor.snapshot(&sim));
        editor.set_direction(&mut sim, Direction::Left);
        editor.commit();
        states.push(editor.snapshot(&sim));
        editor.select(Some(CAR_OBJECT));
        editor.set_car_angles(&mut sim, [20.0, 0.0, 0.0]);
        editor.commit();
        states.push(editor.snapshot(&sim));
        editor.restore_default(&mut sim);
        states.push(editor.snapshot(&sim));
        for expected in states.iter().rev().skip(1) {
            editor.undo(&mut sim, &mut sun);
            assert_eq!(&editor.snapshot(&sim), expected);
        }
        assert!(!editor.can_undo() && editor.can_redo());
        editor.undo(&mut sim, &mut sun);
        assert_eq!(editor.snapshot(&sim), states[0]);
        for expected in &states[1..] {
            editor.redo(&mut sim, &mut sun);
            assert_eq!(&editor.snapshot(&sim), expected);
        }
        assert!(!editor.can_redo());
        // A new change forgets what was undone.
        editor.undo(&mut sim, &mut sun);
        press(&mut editor, &mut sim, Command::Faster, 1);
        assert!(!editor.can_redo());
    }

    #[test]
    fn one_drag_is_one_undo_step_and_history_is_bounded() {
        let mut sim = CarSim::new();
        let mut editor = editing();
        let mut sun = Sun::default();
        let start = wall(&sim);
        assert!(editor.press(&sim, &down(-0.5, 7.0), (0.0, 0.0)));
        for x in 1..20 {
            editor.drag(&mut sim, &down(x as f32, 7.0));
            // The panels end steps every frame, but not in the middle of a drag.
            editor.commit();
        }
        editor.release(None);
        editor.undo(&mut sim, &mut sun);
        assert_eq!(wall(&sim), start);
        assert!(!editor.can_undo());
        // A field drag: changes without a commit between them.
        editor.select(Some(WALL_OBJECT));
        for x in 1..20 {
            editor.set_position(&mut sim, Vec3::new(x as f32, 1.5, 0.0));
        }
        editor.commit();
        editor.undo(&mut sim, &mut sun);
        assert_eq!(wall(&sim), start);
        assert!(!editor.can_undo());
        for _ in 0..HISTORY_LIMIT + 10 {
            press(&mut editor, &mut sim, Command::YawLeft, 1);
        }
        assert_eq!(editor.history.undo.len(), HISTORY_LIMIT);
    }

    #[test]
    fn deleted_and_added_obstacles_keep_damage_and_are_solid() {
        let mut sim = CarSim::new();
        let mut editor = editing();
        let mut sun = Sun::default();
        run(&mut sim, 10);
        editor.add(&mut sim, ObstacleKind::Pillar, Vec3::new(44.0, 0.0, 0.0));
        sim.launch(Vec3::NEG_X * 10.0);
        run(&mut sim, 90);
        let version = sim.damage_version();
        assert!(version > 0);
        assert!(sim.car_pose().position.x > 45.0);
        let car = sim.car_pose();
        editor.delete(&mut sim);
        editor.undo(&mut sim, &mut sun);
        editor.undo(&mut sim, &mut sun);
        assert_eq!(sim.damage_version(), version);
        assert_eq!(sim.car_pose().position, car.position);
        assert_eq!(sim.layout().obstacles.len(), 2);
        // Without the added pillar the same launch goes further.
        sim.reset();
        sim.launch(Vec3::NEG_X * 10.0);
        run(&mut sim, 90);
        assert!(sim.car_pose().position.x < 40.0);
    }

    #[test]
    fn cars_are_added_driven_launched_and_deleted_with_undo() {
        let mut sim = CarSim::new();
        let mut sun = Sun::default();
        let mut editor = Editor::default();
        let facing = Vec3::new(0.0, -0.5, 1.0);
        // Outside edit mode nothing is added.
        editor.add_car(&mut sim, CarType::Sedan, Vec3::ZERO, facing);
        assert_eq!(sim.car_count(), 1);
        editor.toggle();
        let start = sim.layout().clone();
        editor.add_car(
            &mut sim,
            CarType::Crossover,
            Vec3::new(20.0, 3.0, 12.0),
            facing,
        );
        let added = editor.highlight().expect("selected");
        assert_eq!(added.name(&sim), "crossover 1");
        let pose = pose_of(&sim, added);
        assert!(
            pose.position
                .distance(Vec3::new(20.0, CAR_REST_HEIGHT, 12.0))
                < 1e-4
        );
        assert!((pose.rotation * Vec3::X).distance(Vec3::Z) < 1e-4);
        assert_eq!(
            pick(&sim, &down(20.0, 12.0)).map(|(object, _)| object),
            Some(added)
        );
        // Keys and fields change the selected car's launch only.
        editor.command(&mut sim, Command::Faster);
        assert_eq!(sim.layout().cars[1].launch.speed_kmh, 10);
        assert_eq!(sim.layout().cars[0].launch.speed_kmh, 0);
        assert!(
            editor
                .status(&sim)
                .contains("launch of crossover 1 10 km/h")
        );
        editor.drive(&mut sim);
        assert_eq!(sim.driven_index(), 1);
        // Without a selection they change the driven car's.
        editor.select(None);
        editor.command(&mut sim, Command::Faster);
        assert_eq!(sim.layout().cars[1].launch.speed_kmh, 20);
        for _ in 0..MAX_CARS {
            editor.add_car(&mut sim, CarType::Sedan, Vec3::new(30.0, 0.0, 30.0), facing);
        }
        assert_eq!(sim.car_count(), MAX_CARS);
        for _ in 0..MAX_CARS - 2 {
            editor.undo(&mut sim, &mut sun);
        }
        assert_eq!(sim.car_count(), 2);
        // Delete the driven car; undo brings it back, driven again.
        let before = sim.layout().clone();
        editor.select(Some(added));
        editor.delete(&mut sim);
        assert_eq!((sim.car_count(), sim.driven_index()), (1, 0));
        assert_eq!(editor.highlight(), None);
        editor.undo(&mut sim, &mut sun);
        assert_eq!(sim.layout(), &before);
        while editor.can_undo() {
            editor.undo(&mut sim, &mut sun);
        }
        assert_eq!(sim.layout(), &start);
    }

    #[test]
    fn a_new_car_takes_the_nearest_free_spot() {
        let mut sim = CarSim::new();
        let mut editor = editing();
        let first = sim.layout().cars[0].pose.position;
        for _ in 1..MAX_CARS {
            editor.add_car(&mut sim, CarType::Crossover, first, Vec3::X);
        }
        assert_eq!(sim.car_count(), MAX_CARS);
        let layout = sim.layout();
        for (i, a) in layout.cars.iter().enumerate() {
            assert!(a.pose.position.distance(first) < 8.0);
            for b in &layout.cars[i + 1..] {
                assert!(!footprints_overlap(
                    (a.pose, a.car_type.bounds()),
                    (b.pose, b.car_type.bounds())
                ));
            }
        }
    }

    #[test]
    fn enter_launches_every_car() {
        let mut sim = CarSim::new();
        let mut editor = editing();
        editor.add_car(
            &mut sim,
            CarType::Sedan,
            Vec3::new(20.0, 0.0, 20.0),
            Vec3::X,
        );
        editor.set_speed_kmh(&mut sim, 36);
        editor.select(Some(CAR_OBJECT));
        editor.set_speed_kmh(&mut sim, 72);
        editor.start(&mut sim);
        let speeds: Vec<f32> = sim.cars().map(|c| c.velocity().0.length()).collect();
        assert!((speeds[0] - 20.0).abs() < 1e-4 && (speeds[1] - 10.0).abs() < 1e-4);
    }

    #[test]
    fn new_objects_go_where_the_camera_looks() {
        let at = look_point(Vec3::new(10.0, 5.0, 0.0), Vec3::new(5.0, 0.0, 2.0));
        assert!(at.distance(Vec3::new(5.0, 0.0, 2.0)) < 1e-4, "{at}");
        let at = look_point(Vec3::new(10.0, 5.0, 0.0), Vec3::new(9.0, 6.0, 0.0));
        assert!(at.distance(Vec3::new(-10.0, 0.0, 0.0)) < 1e-4, "{at}");
    }

    #[test]
    fn a_damaged_car_stays_damaged_when_moved_and_its_hanging_parts_move_too() {
        let mut sim = CarSim::with_start(Vec3::new(2.6, CAR_REST_HEIGHT, 0.0), Vec3::NEG_X * 8.33);
        run(&mut sim, 90);
        let version = sim.damage_version();
        assert!(version > 0);
        let hanging = |sim: &CarSim| {
            let part = &sim.detachable_parts()[0];
            let pose = sim.part_pose(part).expect("the front bumper hangs");
            let car = sim.car_pose();
            car.rotation.inverse() * (pose.position - car.position)
        };
        let before = hanging(&sim);
        let mut editor = editing();
        select(&mut editor, &sim, CAR_OBJECT);
        press(&mut editor, &mut sim, Command::Raise, 8);
        press(&mut editor, &mut sim, Command::YawLeft, 4);
        assert_eq!(sim.damage_version(), version);
        assert!(hanging(&sim).distance(before) < 1e-3);
        assert_eq!(sim.car_velocity(), (Vec3::ZERO, Vec3::ZERO));
        sim.reset();
        assert_eq!(sim.damage_version(), 0);
        assert!(sim.car_pose().position.y > 2.0);
    }
}
