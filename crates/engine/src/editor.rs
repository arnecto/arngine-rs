//! In-game editor of the car scene (spec section 3.12): selection, picking with the cursor,
//! dragging on the horizontal plane, raising and turning objects, and the launch of the
//! car. No window, GPU or UI types: `window` and `editor_ui` translate input into the calls
//! here and the changes are made to the headless `CarSim`. Car frame: +x forward, +y up,
//! +z right.

use std::f32::consts::PI;

use glam::{EulerRot, Quat, Vec3};

use crate::car::{CAR_REST_HEIGHT, CarSim, PILLAR, Pose, WALL};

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

/// The box used to pick the car and to keep it above the ground, as minimum and maximum
/// corner in the car frame: the body and its wheels as they stand at rest.
const CAR_BOUNDS: [Vec3; 2] = [
    Vec3::new(-2.25, -CAR_REST_HEIGHT, -0.93),
    Vec3::new(2.25, 0.56, 0.93),
];

/// What can be selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Object {
    Car,
    Wall,
    Pillar,
}

impl Object {
    /// Every object of the scene, in the order of the object list.
    pub const ALL: [Self; 3] = [Self::Car, Self::Wall, Self::Pillar];

    pub fn name(self) -> &'static str {
        match self {
            Self::Car => "car",
            Self::Wall => "wall",
            Self::Pillar => "pillar",
        }
    }

    /// Minimum and maximum corner in the object's own frame.
    fn bounds(self) -> [Vec3; 2] {
        match self {
            Self::Car => CAR_BOUNDS,
            Self::Wall => [-WALL.half_extents, WALL.half_extents],
            Self::Pillar => [-PILLAR.half_extents, PILLAR.half_extents],
        }
    }

    pub fn pose(self, sim: &CarSim) -> Pose {
        match self {
            Self::Car => sim.car_pose(),
            Self::Wall => sim.layout().wall,
            Self::Pillar => sim.layout().pillar,
        }
    }

    fn place(self, sim: &mut CarSim, pose: Pose) {
        match self {
            Self::Car => sim.place_car(pose),
            Self::Wall => sim.place_wall(pose),
            Self::Pillar => sim.place_pillar(pose),
        }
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
    Object::ALL
        .into_iter()
        .filter_map(|object| {
            ray.hit_box(object.pose(sim), object.bounds())
                .map(|distance| (object, distance))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
}

/// The lowest height of the origin at which nothing of the box is below the ground.
fn floor_height(rotation: Quat, bounds: [Vec3; 2]) -> f32 {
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

/// Keeps a pose over the ground area and above the ground.
fn clamped(mut pose: Pose, bounds: [Vec3; 2]) -> Pose {
    let floor = floor_height(pose.rotation, bounds);
    pose.position.x = pose.position.x.clamp(-AREA, AREA);
    pose.position.z = pose.position.z.clamp(-AREA, AREA);
    pose.position.y = pose.position.y.min(MAX_HEIGHT).max(floor);
    pose
}

/// The pose after one press of a moving or turning command; `None` for other commands and
/// for roll and pitch of anything but the car.
fn transformed(object: Object, pose: Pose, command: Command) -> Option<Pose> {
    let mut new = pose;
    let car = object == Object::Car;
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
    Some(clamped(new, object.bounds()))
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

/// An object being dragged.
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
    speed_kmh: u32,
    direction: Direction,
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
        self.release(None);
    }

    /// Selects an object, or nothing; a drag in progress ends.
    pub fn select(&mut self, object: Option<Object>) {
        self.release(None);
        self.selected = object;
    }

    /// Moves the selected object to `position`, within the limits of the other edits. Does
    /// nothing outside edit mode.
    pub fn set_position(&mut self, sim: &mut CarSim, position: Vec3) {
        if let Some(object) = self.highlight() {
            let pose = Pose {
                position,
                ..object.pose(sim)
            };
            object.place(sim, clamped(pose, object.bounds()));
        }
    }

    /// Turns the car to yaw, pitch and roll in degrees (see `euler_degrees`), lifting it
    /// if it would reach into the ground. Does nothing unless the car is selected in edit
    /// mode.
    pub fn set_car_angles(&mut self, sim: &mut CarSim, angles: [f32; 3]) {
        if self.highlight() == Some(Object::Car) {
            let pose = Pose {
                rotation: rotation_from_degrees(angles),
                ..sim.car_pose()
            };
            sim.place_car(clamped(pose, CAR_BOUNDS));
        }
    }

    pub fn speed_kmh(&self) -> u32 {
        self.speed_kmh
    }

    pub fn set_speed_kmh(&mut self, speed: u32) {
        self.speed_kmh = speed.min(MAX_SPEED_KMH);
    }

    pub fn direction(&self) -> Direction {
        self.direction
    }

    pub fn set_direction(&mut self, direction: Direction) {
        self.direction = direction;
    }

    /// What the status line shows, to notice changes without building it.
    pub fn summary(&self) -> (bool, Option<Object>, u32, Direction) {
        (self.active, self.selected, self.speed_kmh, self.direction)
    }

    /// What C centres the camera on: the selected object, or else the car.
    pub fn centre(&self, sim: &CarSim) -> Vec3 {
        self.selected.unwrap_or(Object::Car).pose(sim).position
    }

    /// The left button went down at `cursor`. Returns whether an object was grabbed;
    /// otherwise the button is free to orbit the camera.
    pub fn press(&mut self, sim: &CarSim, ray: &Ray, cursor: (f64, f64)) -> bool {
        if !self.active {
            return false;
        }
        let Some((object, distance)) = pick(sim, ray) else {
            self.empty_press = Some(cursor);
            return false;
        };
        let point = ray.origin + ray.direction * distance;
        let offset = (object.pose(sim).position - point) * Vec3::new(1.0, 0.0, 1.0);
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
        let mut pose = grab.object.pose(sim);
        let target = point + grab.offset;
        let moved = clamped(
            Pose {
                position: Vec3::new(target.x, pose.position.y, target.z),
                ..pose
            },
            grab.object.bounds(),
        );
        // Placing stops the car, so a grab without a movement must place nothing.
        if moved.position.distance(pose.position) > 1e-4 {
            pose = moved;
            grab.object.place(sim, pose);
        }
    }

    /// The left button went up (at `cursor`), or the drag has to end without one.
    pub fn release(&mut self, cursor: Option<(f64, f64)>) {
        self.grab = None;
        if let (Some((x, y)), Some((now_x, now_y))) = (self.empty_press.take(), cursor)
            && (now_x - x).hypot(now_y - y) < CLICK_SLOP
        {
            self.selected = None;
        }
    }

    /// R: back to the edited layout.
    pub fn reset(&mut self, sim: &mut CarSim) {
        self.release(None);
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
        match command {
            Command::Faster => {
                self.speed_kmh = (self.speed_kmh + SPEED_STEP_KMH).min(MAX_SPEED_KMH);
            }
            Command::Slower => self.speed_kmh = self.speed_kmh.saturating_sub(SPEED_STEP_KMH),
            Command::TurnLaunch => self.direction = self.direction.next(),
            _ => {
                if let Some(object) = self.highlight()
                    && let Some(pose) = transformed(object, object.pose(sim), command)
                {
                    object.place(sim, pose);
                }
            }
        }
    }

    /// The velocity the car is launched with, in the world; zero for no launch.
    fn launch_velocity(&self, rotation: Quat) -> Vec3 {
        let forward = heading(rotation);
        let right = forward.cross(Vec3::Y);
        let along = match self.direction {
            Direction::Forward => forward,
            Direction::Right => right,
            Direction::Back => -forward,
            Direction::Left => -right,
        };
        along * (self.speed_kmh as f32 / 3.6)
    }

    /// Enter: from edit mode, runs what is on screen; while running, goes back to the
    /// edited layout and runs that again. Either way the car gets the launch speed.
    pub fn start(&mut self, sim: &mut CarSim) {
        if self.active {
            self.toggle();
        } else {
            sim.reset();
        }
        if self.speed_kmh > 0 {
            sim.launch(self.launch_velocity(sim.car_pose().rotation));
        }
    }

    /// Backspace: the default scene, with nothing selected and no launch.
    pub fn restore_default(&mut self, sim: &mut CarSim) {
        sim.restore_default();
        *self = Self {
            active: self.active,
            ..Self::default()
        };
    }

    /// Mode, selection and launch setting in one line.
    pub fn status(&self) -> String {
        let mode = if self.active {
            let selected = self.selected.map_or("nothing", Object::name);
            format!("EDIT (E resume, Enter start) | selected: {selected}")
        } else {
            "RUN (E edit, Enter replay, R restore, Backspace default)".to_string()
        };
        format!(
            "{mode} | launch {} km/h {}",
            self.speed_kmh,
            self.direction.name()
        )
    }
}

/// The keys of the editor, for the stderr line.
pub const KEYS: &str = "E edit/resume, Enter start with launch, R restore edited layout, \
Backspace default scene, +/- launch speed, T launch direction; in edit mode: left click/drag \
select and move; camera: W/A/S/D fly, Space up, Ctrl down, Shift faster, right drag look, \
wheel forward/back, C centre on selection; Up/Down height, Left/Right yaw, Z/X roll, \
F/V pitch";

#[cfg(test)]
mod tests {
    use glam::{Mat4, camera};

    use super::*;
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

    fn select(editor: &mut Editor, sim: &CarSim, object: Object) {
        let at = object.pose(sim).position;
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
        assert_eq!(object(down(50.0, 0.0), &sim), Some(Object::Car));
        assert_eq!(object(down(-0.5, 7.0), &sim), Some(Object::Wall));
        assert_eq!(object(down(3.0, -4.5), &sim), Some(Object::Pillar));
        assert_eq!(object(down(20.0, 20.0), &sim), None);
        // Along the ground towards -x: the car hides the wall.
        let level = Ray {
            origin: Vec3::new(60.0, 1.0, 0.0),
            direction: Vec3::NEG_X,
        };
        assert_eq!(object(level, &sim), Some(Object::Car));
        // A quarter turn swaps the wall's long and short sides.
        let mut wall = sim.layout().wall;
        wall.rotation = Quat::from_rotation_y(PI * 0.5);
        sim.place_wall(wall);
        assert_eq!(object(down(-0.5, 7.0), &sim), None);
        assert_eq!(object(down(6.0, 0.0), &sim), Some(Object::Wall));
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
        select(&mut editor, &sim, Object::Pillar);
        assert!(!editor.press(&sim, &down(30.0, 30.0), (10.0, 10.0)));
        editor.release(Some((90.0, 10.0)));
        assert_eq!(editor.highlight(), Some(Object::Pillar));
        assert!(!editor.press(&sim, &down(30.0, 30.0), (10.0, 10.0)));
        editor.release(Some((11.0, 10.0)));
        assert_eq!(editor.highlight(), None);
    }

    #[test]
    fn keys_move_and_turn_above_the_ground() {
        let mut sim = CarSim::new();
        let mut editor = editing();
        select(&mut editor, &sim, Object::Car);
        press(&mut editor, &mut sim, Command::Lower, 10);
        assert!((sim.car_pose().position.y - CAR_REST_HEIGHT).abs() < 1e-5);
        press(&mut editor, &mut sim, Command::Raise, 4);
        assert!((sim.car_pose().position.y - CAR_REST_HEIGHT - 1.0).abs() < 1e-5);
        press(&mut editor, &mut sim, Command::RollRight, 12);
        assert!((sim.car_pose().rotation * Vec3::Y).y < -0.999);
        press(&mut editor, &mut sim, Command::Lower, 40);
        assert!((sim.car_pose().position.y - 0.56).abs() < 1e-4);
        // Turning only ever pushes it up, so it is lowered onto its side again.
        press(&mut editor, &mut sim, Command::RollRight, 6);
        press(&mut editor, &mut sim, Command::Lower, 4);
        assert!((sim.car_pose().position.y - 0.93).abs() < 1e-4);
        press(&mut editor, &mut sim, Command::Raise, 200);
        assert_eq!(sim.car_pose().position.y, MAX_HEIGHT);
        // Walls only yaw.
        select(&mut editor, &sim, Object::Wall);
        press(&mut editor, &mut sim, Command::RollRight, 1);
        press(&mut editor, &mut sim, Command::PitchUp, 1);
        assert_eq!(sim.layout().wall.rotation, Quat::IDENTITY);
        press(&mut editor, &mut sim, Command::YawLeft, 6);
        assert!((sim.layout().wall.rotation * Vec3::X).z < -0.999);
        press(&mut editor, &mut sim, Command::Lower, 1);
        assert_eq!(sim.layout().wall.position.y, WALL.half_extents.y);
    }

    #[test]
    fn euler_angles_follow_the_keys_and_round_trip() {
        let mut sim = CarSim::new();
        let mut editor = editing();
        select(&mut editor, &sim, Object::Car);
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
        editor.select(Some(Object::Car));
        editor.set_position(&mut sim, Vec3::new(500.0, -3.0, -500.0));
        let position = sim.car_pose().position;
        assert_eq!(position, Vec3::new(AREA, CAR_REST_HEIGHT, -AREA));
        editor.set_position(&mut sim, Vec3::new(0.0, 100.0, 0.0));
        assert_eq!(sim.car_pose().position.y, MAX_HEIGHT);
        editor.set_position(&mut sim, Vec3::new(0.0, 0.0, 0.0));
        editor.set_car_angles(&mut sim, [0.0, 0.0, 180.0]);
        assert!(sim.car_pose().position.y >= CAR_REST_HEIGHT - 1e-4);
        editor.set_speed_kmh(900);
        assert_eq!(editor.speed_kmh(), MAX_SPEED_KMH);
        editor.toggle();
        let paused = sim.state_hash();
        editor.set_position(&mut sim, Vec3::ZERO);
        assert_eq!(sim.state_hash(), paused);
    }

    #[test]
    fn nothing_moves_outside_edit_mode() {
        let mut sim = CarSim::new();
        let mut editor = editing();
        select(&mut editor, &sim, Object::Car);
        editor.toggle();
        press(&mut editor, &mut sim, Command::Raise, 1);
        assert!(!editor.press(&sim, &down(50.0, 0.0), (0.0, 0.0)));
        assert_eq!(sim.car_pose().position.y, CAR_REST_HEIGHT);
        assert!(!editor.accepts(Command::Raise) && editor.accepts(Command::Faster));
    }

    #[test]
    fn launch_follows_the_heading() {
        let sim = CarSim::new();
        let mut editor = Editor {
            speed_kmh: 36,
            ..Editor::default()
        };
        let facing = sim.car_pose().rotation;
        let close = |v: Vec3, e: Vec3| assert!(v.distance(e) < 1e-4, "{v} {e}");
        close(editor.launch_velocity(facing), Vec3::NEG_X * 10.0);
        // Facing -x, its right is -z.
        editor.direction = Direction::Right;
        close(editor.launch_velocity(facing), Vec3::NEG_Z * 10.0);
        editor.direction = Direction::Forward;
        // On its roof, on its nose and on its tail it keeps the same heading.
        for tip in [
            Quat::from_rotation_x(PI),
            Quat::from_rotation_z(PI * 0.5),
            Quat::from_rotation_z(-PI * 0.5),
        ] {
            close(editor.launch_velocity(facing * tip), Vec3::NEG_X * 10.0);
        }
    }

    #[test]
    fn start_launches_reset_restores_the_layout_and_default_restores_the_scene() {
        let mut sim = CarSim::new();
        let default = sim.state_hash();
        let mut editor = editing();
        select(&mut editor, &sim, Object::Pillar);
        press(&mut editor, &mut sim, Command::YawLeft, 3);
        select(&mut editor, &sim, Object::Car);
        press(&mut editor, &mut sim, Command::Raise, 4);
        press(&mut editor, &mut sim, Command::Faster, 5);
        let (car, pillar) = (sim.car_pose(), sim.layout().pillar);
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
        assert_eq!(sim.layout().pillar.rotation, pillar.rotation);
        assert_eq!(sim.car_velocity(), (Vec3::ZERO, Vec3::ZERO));
        editor.restore_default(&mut sim);
        assert_eq!(sim.state_hash(), default);
        assert_eq!(sim.layout().pillar.rotation, Quat::IDENTITY);
        assert_eq!(editor.speed_kmh, 0);
    }

    #[test]
    fn a_moved_pillar_is_solid_where_it_now_stands() {
        let mut sim = CarSim::new();
        run(&mut sim, 10);
        let mut pillar = sim.layout().pillar;
        pillar.position = Vec3::new(44.0, 2.0, 0.0);
        sim.place_pillar(pillar);
        sim.launch(Vec3::NEG_X * 10.0);
        run(&mut sim, 90);
        assert!(sim.damage_version() > 0);
        assert!(sim.car_pose().position.x > 45.0);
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
        select(&mut editor, &sim, Object::Car);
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
