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
#[cfg(feature = "editor")]
use crate::render::FOV_Y_DEGREES;
use crate::world::ObjectId;

/// The camera sits this far to the side of straight behind, so that what is in front stays
/// visible.
const CHASE_SIDE_DEGREES: f32 = -25.0;
/// How fast the camera swings after the subject's heading, per second.
const CHASE_TURN_RATE: f32 = 3.0;

pub struct ViewCamera {
    camera: FollowCamera,
    /// What was asked to be followed; `None` for whatever the scene follows by itself.
    follow: Option<ObjectId>,
    /// The subject of the last frame: the chase camera snaps when it changes.
    subject: Option<ObjectId>,
    orbit: OrbitCamera,
    /// Eye and target of the last frame, for picking; `None` before the first one.
    view: Option<(Vec3, Vec3)>,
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
            None => self.orbit.drag(dx, dy),
        }
    }

    /// Wheel notches: moves the free camera, else zooms the orbit.
    pub fn scroll(&mut self, lines: f32) {
        match &mut self.fly {
            Some(fly) => fly.scroll(lines),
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
            fov_y: FOV_Y_DEGREES.to_radians(),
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
    fn with_no_subject_it_looks_at_the_point_from_the_default_orbit() {
        let at = pose(5.0, 1.0);
        let (eye, target) = ViewCamera::new().update(None, at, 0.0);
        assert_eq!(target, at.position);
        let offset = OrbitCamera::default().eye_offset(0.0);
        assert!(eye.distance(at.position + offset) < 1e-4);
    }
}
