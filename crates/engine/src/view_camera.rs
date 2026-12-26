//! The camera of a scene as the player sees it: the chase camera behind what is followed,
//! the free camera of edit mode, and the picking that goes with them. Pure data with no GPU
//! or window types; the simulation never sees it.

use glam::Vec3;

use crate::base::Pose;
#[cfg(feature = "editor")]
use crate::editor::gizmo::Camera;
#[cfg(feature = "editor")]
use crate::editor::{self, Ray};
use crate::fly_camera::{FlyCamera, FlyInput};
use crate::follow_camera::FollowCamera;
use crate::orbit_camera::OrbitCamera;
use crate::render::FOV_Y_DEGREES;
use crate::world::ObjectId;

/// The camera sits this far to the side of straight behind, so that what is in front stays
/// visible.
const CHASE_SIDE_DEGREES: f32 = -25.0;
/// How fast the camera swings after the subject's heading, per second.
const CHASE_TURN_RATE: f32 = 3.0;
/// The least sideways part of the direction of a placed camera: 0.06 degrees off the vertical.
const MIN_LEAN: f32 = 0.001;

/// A camera that somebody else moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Placed {
    pub(crate) eye: Vec3,
    /// Where it looks, of length 1 and not straight up or down.
    pub(crate) ahead: Vec3,
    /// The vertical field of view, in radians.
    pub(crate) fov_y: f32,
    /// How far it leans to its right, in radians.
    pub(crate) roll: f32,
}

impl Placed {
    pub(crate) fn new(eye: Vec3, target: Vec3, fov_y: f32, roll: f32) -> Self {
        let mut ahead = (target - eye).normalize_or(Vec3::X);
        if ahead.x.hypot(ahead.z) < MIN_LEAN {
            // The picture would have no "up": it is as after a look along +x.
            ahead = Vec3::new(MIN_LEAN, ahead.y, 0.0).normalize();
        }
        Self {
            eye,
            ahead,
            fov_y,
            roll,
        }
    }
}

pub struct ViewCamera {
    camera: FollowCamera,
    /// What was asked to be followed; `None` for whatever the scene follows by itself.
    follow: Option<ObjectId>,
    /// The subject of the last frame: the chase camera snaps when it changes.
    subject: Option<ObjectId>,
    orbit: OrbitCamera,
    /// Eye and target of the last frame, for picking; `None` before the first one.
    view: Option<(Vec3, Vec3)>,
    /// Where the camera was put; it then follows nothing.
    placed: Option<Placed>,
    /// Whether the editor is in edit mode.
    editing: bool,
    /// The free camera of edit mode, from its first frame on.
    fly: Option<FlyCamera>,
}

impl Default for ViewCamera {
    fn default() -> Self {
        Self {
            camera: FollowCamera::new(CHASE_SIDE_DEGREES.to_radians(), CHASE_TURN_RATE),
            follow: None,
            subject: None,
            orbit: OrbitCamera::default(),
            view: None,
            placed: None,
            editing: false,
            fly: None,
        }
    }
}

impl ViewCamera {
    pub fn new() -> Self {
        Self::default()
    }

    /// What the camera follows from the next frame on; with `None` what the scene follows
    /// by itself. The one who calls `update` looks the object up.
    pub fn set_follow(&mut self, id: Option<ObjectId>) {
        self.follow = id;
    }

    pub fn follow(&self) -> Option<ObjectId> {
        self.follow
    }

    /// Where the camera is from the next frame on, whatever is followed; `None` lets it follow
    /// again. In edit mode the free camera goes before.
    pub(crate) fn place(&mut self, placed: Option<Placed>) {
        self.placed = placed;
    }

    /// The camera that was put somewhere, while that is what is shown.
    pub(crate) fn placed(&self) -> Option<Placed> {
        self.placed.filter(|_| !self.editing)
    }

    /// The vertical field of view, in radians.
    pub(crate) fn fov_y(&self) -> f32 {
        self.placed()
            .map_or(FOV_Y_DEGREES.to_radians(), |placed| placed.fov_y)
    }

    /// How far the camera leans to its right, in radians; only a placed one does.
    pub(crate) fn roll(&self) -> f32 {
        self.placed().map_or(0.0, |placed| placed.roll)
    }

    /// Whether the free camera takes over from the chase camera.
    pub fn set_editing(&mut self, editing: bool) {
        self.editing = editing;
    }

    /// The eye and the look-at point of this frame, for the `subject` at `pose` at time
    /// `time`. With no subject it looks at the point of `pose` from the orbit alone, which
    /// is the default one until the player moves it. The free camera starts from the view
    /// of the frame before, so entering edit mode does not jump.
    pub fn update(&mut self, subject: Option<ObjectId>, pose: Pose, time: f32) -> (Vec3, Vec3) {
        // Another thing is followed now: the chase camera starts from its heading (the
        // orbit offset stays).
        if subject != self.subject {
            self.subject = subject;
            self.camera.snap();
        }
        let view = self.compute(pose, time);
        self.view = Some(view);
        view
    }

    fn compute(&mut self, pose: Pose, time: f32) -> (Vec3, Vec3) {
        if self.editing
            && let Some((eye, target)) = self.view
        {
            return self
                .fly
                .get_or_insert_with(|| FlyCamera::from_view(eye, target))
                .view();
        }
        self.fly = None;
        if let Some(placed) = self.placed {
            return (placed.eye, placed.eye + placed.ahead);
        }
        match self.subject {
            Some(_) => self.camera.update(pose, time, &self.orbit),
            None => (pose.position + self.orbit.eye_offset(0.0), pose.position),
        }
    }

    /// The eye and the look-at point of the last frame; `None` before the first.
    pub fn last_view(&self) -> Option<(Vec3, Vec3)> {
        self.view
    }

    /// A mouse drag in pixels: looks around with the free camera, else orbits the subject.
    pub fn look(&mut self, dx: f32, dy: f32) {
        match &mut self.fly {
            Some(fly) => fly.look(dx, dy),
            None if self.placed.is_some() => {}
            None => self.orbit.drag(dx, dy),
        }
    }

    /// Wheel notches: moves the free camera, else zooms the orbit.
    pub fn scroll(&mut self, lines: f32) {
        match &mut self.fly {
            Some(fly) => fly.scroll(lines),
            None if self.placed.is_some() => {}
            None => self.orbit.zoom(lines),
        }
    }

    /// Flies the free camera for a frame of `seconds`; does nothing outside edit mode.
    pub fn fly(&mut self, input: FlyInput, seconds: f32) {
        if let Some(fly) = &mut self.fly {
            fly.advance(input, seconds);
        }
    }

    /// C: the free camera centres on `point`; outside edit mode, back to the chase view.
    pub fn centre_view(&mut self, point: Vec3) {
        match &mut self.fly {
            Some(fly) => fly.centre_on(point),
            None => self.orbit.reset(),
        }
    }

    /// The camera of the picture being drawn on a surface of `size` pixels: in edit mode
    /// the free camera as it is now, which this frame shows, else that of the last frame.
    #[cfg(feature = "editor")]
    pub fn camera(&self, size: (f32, f32)) -> Camera {
        let free = self.fly.as_ref().filter(|_| self.editing);
        let (eye, target) = free
            .map(FlyCamera::view)
            .or(self.view)
            .unwrap_or((Vec3::ZERO, Vec3::X));
        Camera {
            eye,
            target,
            fov_y: self.fov_y(),
            size,
        }
    }

    /// The ray from that camera through the window pixel `cursor`.
    #[cfg(feature = "editor")]
    pub fn cursor_ray(&self, cursor: (f64, f64), size: (f32, f32)) -> Ray {
        self.camera(size).ray(cursor)
    }

    /// The point on the ground the camera of the last frame looks at.
    #[cfg(feature = "editor")]
    pub fn look_point(&self) -> Vec3 {
        let (eye, target) = self.view.unwrap_or((Vec3::ZERO, Vec3::X));
        editor::look_point(eye, target)
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::PI;

    use glam::Quat;

    use super::*;

    fn pose(x: f32, yaw: f32) -> Pose {
        Pose {
            position: Vec3::new(x, 1.0, 0.0),
            rotation: Quat::from_rotation_y(yaw),
        }
    }

    fn ids() -> (ObjectId, ObjectId) {
        let mut ids = crate::world::ObjectIds::default();
        (ids.issue(), ids.issue())
    }

    #[test]
    fn it_snaps_to_another_subject() {
        let (first, second) = ids();
        let (fresh, _) = ViewCamera::new().update(Some(second), pose(0.0, 0.0), 1.0);
        let mut camera = ViewCamera::new();
        camera.update(Some(first), pose(0.0, PI), 1.0);
        // The same subject turned: the heading is smoothed.
        let (same, _) = camera.update(Some(first), pose(0.0, 0.0), 1.0);
        assert!(same.distance(fresh) > 1.0);
        let (other, _) = camera.update(Some(second), pose(0.0, 0.0), 1.0);
        assert!(other.distance(fresh) < 1e-4);
    }

    #[test]
    fn entering_edit_mode_does_not_jump() {
        let (first, _) = ids();
        let mut camera = ViewCamera::new();
        let (eye, target) = camera.update(Some(first), pose(3.0, 0.5), 0.0);
        camera.set_editing(true);
        let (free_eye, free_target) = camera.update(Some(first), pose(8.0, 2.0), 0.1);
        assert!(free_eye.distance(eye) < 1e-4);
        assert!((free_target - free_eye).dot((target - eye).normalize()) > 0.999);
    }

    #[test]
    fn a_placed_camera_goes_before_what_is_followed_and_edit_mode_before_it() {
        let (first, _) = ids();
        let mut camera = ViewCamera::new();
        let followed = camera.update(Some(first), pose(3.0, 0.5), 0.0);
        let placed = Placed::new(Vec3::new(1.0, 2.0, 3.0), Vec3::new(1.0, 2.0, 9.0), 1.2, 0.1);
        camera.place(Some(placed));
        let view = camera.update(Some(first), pose(3.0, 0.5), 0.1);
        let wanted = (placed.eye, placed.eye + Vec3::Z);
        assert_eq!((view, camera.fov_y(), camera.roll()), (wanted, 1.2, 0.1));
        // The mouse and the wheel are not the orbit's meanwhile.
        camera.look(50.0, 50.0);
        camera.scroll(3.0);
        camera.set_editing(true);
        let (eye, target) = camera.update(Some(first), pose(3.0, 0.5), 0.2);
        assert_eq!(eye, placed.eye);
        assert!((target - eye).distance(Vec3::Z) < 1e-4);
        assert_eq!(
            (camera.fov_y(), camera.roll()),
            (FOV_Y_DEGREES.to_radians(), 0.0)
        );
        camera.look(50.0, 0.0);
        camera.set_editing(false);
        // Back in the game the camera is where the game has it.
        assert_eq!(camera.update(Some(first), pose(3.0, 0.5), 0.3), view);
        camera.place(None);
        assert_eq!(camera.update(Some(first), pose(3.0, 0.5), 0.0), followed);
    }

    #[test]
    fn a_camera_that_looks_straight_down_has_an_up() {
        for (down, top) in [(-5.0, 1.0), (5.0, -1.0)] {
            let placed = Placed::new(Vec3::Y, Vec3::Y * (1.0 + down), 1.0, 0.0);
            let right = placed.ahead.cross(Vec3::Y).normalize();
            let up = right.cross(placed.ahead);
            assert!((up.x - top).abs() < 1e-3, "{up}");
            assert!(placed.ahead.y.abs() > 0.99999);
        }
    }

    #[test]
    fn with_no_subject_it_looks_at_the_point_from_the_default_orbit() {
        let at = pose(5.0, 1.0);
        let (eye, target) = ViewCamera::new().update(None, at, 0.0);
        assert_eq!(target, at.position);
        let offset = OrbitCamera::default().eye_offset(0.0);
        assert!(eye.distance(at.position + offset) < 1e-4);
    }
}
