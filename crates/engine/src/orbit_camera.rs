//! The player's view (spec section 3.12): an orbit around the thing that is followed,
//! relative to the chase heading, and the mouse state that drives it. Pure data with no
//! GPU or window types; the simulation never sees it.

use std::f32::consts::TAU;

use glam::Vec3;

/// Horizontal distance and height above the target's centre of the default chase view.
const CHASE_DISTANCE: f32 = 9.0;
const CHASE_HEIGHT: f32 = 3.5;

/// Orbit angle per pixel dragged, in radians.
const DRAG_SENSITIVITY: f32 = 0.005;
/// Elevation limits, in radians (2 and 85 degrees): never under the ground, never over
/// the top.
const MIN_PITCH: f32 = 0.035;
const MAX_PITCH: f32 = 1.484;
/// Limits of the distance from the target's centre, in metres.
const MIN_DISTANCE: f32 = 3.5;
const MAX_DISTANCE: f32 = 30.0;
/// Factor on the distance for one wheel notch towards the target.
const ZOOM_PER_LINE: f32 = 0.9;

/// Where the camera sits relative to its target and the chase heading.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OrbitCamera {
    /// Added to the chase angle, in radians, within one turn.
    yaw: f32,
    /// Elevation above the horizontal through the target's centre, in radians.
    pitch: f32,
    distance: f32,
}

impl Default for OrbitCamera {
    /// The chase view.
    fn default() -> Self {
        Self {
            yaw: 0.0,
            pitch: CHASE_HEIGHT.atan2(CHASE_DISTANCE),
            distance: CHASE_DISTANCE.hypot(CHASE_HEIGHT),
        }
    }
}

impl OrbitCamera {
    /// Orbits by a mouse movement in pixels (x right, y down): dragging right moves the
    /// camera to its left, dragging down raises it.
    pub fn drag(&mut self, dx: f32, dy: f32) {
        self.yaw = (self.yaw + dx * DRAG_SENSITIVITY).rem_euclid(TAU);
        self.pitch = (self.pitch + dy * DRAG_SENSITIVITY).clamp(MIN_PITCH, MAX_PITCH);
    }

    /// Zooms by wheel notches; positive (wheel away from the user) moves closer.
    pub fn zoom(&mut self, lines: f32) {
        self.distance =
            (self.distance * ZOOM_PER_LINE.powf(lines)).clamp(MIN_DISTANCE, MAX_DISTANCE);
    }

    /// Returns to the chase view.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// From the target's centre to the eye, for a chase angle measured from +x towards +z.
    pub fn eye_offset(&self, chase_angle: f32) -> Vec3 {
        let angle = chase_angle + self.yaw;
        let behind = -Vec3::new(angle.cos(), 0.0, angle.sin());
        behind * (self.distance * self.pitch.cos()) + Vec3::Y * (self.distance * self.pitch.sin())
    }
}

/// A press that moves less than this (pixels) is a click.
const CLICK_SLOP: f64 = 4.0;

/// Turns cursor positions and button states into drag movements. Either of two buttons
/// keeps a drag going.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct MouseDrag {
    left: bool,
    right: bool,
    cursor: Option<(f64, f64)>,
    /// Where the right button went down, while the cursor has stayed there.
    click: Option<(f64, f64)>,
}

impl MouseDrag {
    pub(crate) fn set_left(&mut self, pressed: bool) {
        self.left = pressed;
    }

    /// Returns where the button was clicked: released without the cursor having moved.
    pub(crate) fn set_right(&mut self, pressed: bool) -> Option<(f64, f64)> {
        self.right = pressed;
        if pressed {
            self.click = self.cursor;
            return None;
        }
        self.click.take()
    }

    /// The last known cursor position, in window pixels.
    pub(crate) fn cursor(&self) -> Option<(f64, f64)> {
        self.cursor
    }

    /// Records the cursor position; returns the movement since the last one if a button
    /// is held.
    pub(crate) fn cursor_moved(&mut self, x: f64, y: f64) -> Option<(f32, f32)> {
        let last = self.cursor.replace((x, y));
        if let Some((from_x, from_y)) = self.click
            && (x - from_x).hypot(y - from_y) >= CLICK_SLOP
        {
            self.click = None;
        }
        let (last_x, last_y) = last.filter(|_| self.left || self.right)?;
        Some(((x - last_x) as f32, (y - last_y) as f32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_view_is_the_chase_view() {
        let offset = OrbitCamera::default().eye_offset(0.0);
        assert!(offset.distance(Vec3::new(-CHASE_DISTANCE, CHASE_HEIGHT, 0.0)) < 1e-4);
    }

    #[test]
    fn pitch_stays_between_the_ground_and_the_top() {
        let mut camera = OrbitCamera::default();
        camera.drag(0.0, -1.0e5);
        assert_eq!(camera.pitch, MIN_PITCH);
        assert!(camera.eye_offset(0.0).y > 0.0);
        camera.drag(0.0, 1.0e5);
        assert_eq!(camera.pitch, MAX_PITCH);
        // Still on the near side of the vertical.
        assert!(camera.eye_offset(0.0).x < 0.0);
    }

    #[test]
    fn yaw_goes_all_the_way_round_and_dragging_right_moves_left() {
        let mut camera = OrbitCamera::default();
        camera.drag(10.0, 0.0);
        // Looking towards +x, the camera's left is -z.
        assert!(camera.eye_offset(0.0).z < 0.0);
        camera.drag(10.0 * TAU / DRAG_SENSITIVITY, 0.0);
        assert!((0.0..TAU).contains(&camera.yaw));
    }

    #[test]
    fn zoom_is_clamped_and_reset_restores_the_default() {
        let mut camera = OrbitCamera::default();
        camera.zoom(1.0);
        assert!(camera.distance < OrbitCamera::default().distance);
        camera.zoom(1000.0);
        assert_eq!(camera.distance, MIN_DISTANCE);
        camera.zoom(-1000.0);
        assert_eq!(camera.distance, MAX_DISTANCE);
        camera.drag(100.0, 100.0);
        camera.reset();
        assert_eq!(camera, OrbitCamera::default());
    }

    #[test]
    fn only_a_held_button_drags() {
        let mut mouse = MouseDrag::default();
        mouse.set_left(true);
        // No earlier position, so no jump.
        assert_eq!(mouse.cursor_moved(10.0, 10.0), None);
        mouse.set_right(true);
        mouse.set_left(false);
        assert_eq!(mouse.cursor_moved(13.0, 8.0), Some((3.0, -2.0)));
        mouse.set_right(false);
        assert_eq!(mouse.cursor_moved(50.0, 50.0), None);
        mouse.set_left(true);
        mouse = MouseDrag::default();
        assert_eq!(mouse.cursor_moved(60.0, 60.0), None);
    }

    #[test]
    fn a_right_click_is_a_press_that_stays_put() {
        let mut mouse = MouseDrag::default();
        mouse.cursor_moved(10.0, 10.0);
        assert_eq!(mouse.set_right(true), None);
        mouse.cursor_moved(11.0, 10.0);
        assert_eq!(mouse.set_right(false), Some((10.0, 10.0)));
        mouse.set_right(true);
        mouse.cursor_moved(60.0, 10.0);
        mouse.cursor_moved(11.0, 10.0);
        assert_eq!(mouse.set_right(false), None);
        assert_eq!(mouse.set_right(false), None);
    }
}
