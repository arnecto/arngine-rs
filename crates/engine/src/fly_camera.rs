//! The free camera of the car scene's edit mode (spec section 3.12): flown with the keys,
//! turned with the mouse. Pure data with no GPU or window types; the simulation never
//! sees it.

use std::f32::consts::TAU;

use glam::Vec3;

/// Flying speed in metres per second, and the factor on it while `fast` is held.
const SPEED: f32 = 10.0;
const FAST_FACTOR: f32 = 4.0;
/// The longest step of one frame, in seconds, so that a stalled frame does not jump.
const MAX_STEP: f32 = 0.1;
/// Turn per pixel dragged, in radians.
const LOOK_SENSITIVITY: f32 = 0.004;
/// Limit of looking up or down, in radians (86 degrees): never over the top.
const MAX_PITCH: f32 = 1.5;
/// Metres flown for one wheel notch.
const METRES_PER_LINE: f32 = 1.5;
/// The eye stays at least this high above the ground, in metres.
const MIN_HEIGHT: f32 = 0.3;
/// Distance to a point after centring on it, and the least downward angle it is then seen
/// at (radians), which keeps the eye above the point.
const CENTRE_DISTANCE: f32 = 9.5;
const CENTRE_PITCH: f32 = -0.37;

/// The flying keys held right now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FlyInput {
    pub forward: bool,
    pub back: bool,
    pub left: bool,
    pub right: bool,
    pub up: bool,
    pub down: bool,
    pub fast: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlyCamera {
    eye: Vec3,
    /// Heading, from +x towards +z, in radians within one turn.
    yaw: f32,
    /// Elevation of the view direction, in radians; positive looks up.
    pitch: f32,
}

impl FlyCamera {
    /// The camera that shows exactly the view from `eye` towards `target`.
    pub fn from_view(eye: Vec3, target: Vec3) -> Self {
        let direction = (target - eye).normalize_or(Vec3::X);
        Self {
            eye,
            yaw: direction.z.atan2(direction.x).rem_euclid(TAU),
            pitch: direction.y.clamp(-1.0, 1.0).asin(),
        }
    }

    /// Unit view direction.
    fn forward(&self) -> Vec3 {
        let (sin_yaw, cos_yaw) = self.yaw.sin_cos();
        let (sin_pitch, cos_pitch) = self.pitch.sin_cos();
        Vec3::new(cos_yaw * cos_pitch, sin_pitch, sin_yaw * cos_pitch)
    }

    /// The eye and a point it looks at.
    pub fn view(&self) -> (Vec3, Vec3) {
        (self.eye, self.eye + self.forward())
    }

    /// Turns by a mouse movement in pixels (x right, y down): the view follows the mouse.
    pub fn look(&mut self, dx: f32, dy: f32) {
        self.yaw = (self.yaw + dx * LOOK_SENSITIVITY).rem_euclid(TAU);
        self.pitch = (self.pitch - dy * LOOK_SENSITIVITY).clamp(-MAX_PITCH, MAX_PITCH);
    }

    /// Flies for `seconds` of wall-clock time: forward and back along the view direction,
    /// left and right level, up and down along the world's vertical.
    pub fn advance(&mut self, input: FlyInput, seconds: f32) {
        let axis = |plus: bool, minus: bool| f32::from(u8::from(plus)) - f32::from(u8::from(minus));
        let forward = self.forward();
        let right = forward.cross(Vec3::Y).normalize_or(Vec3::Z);
        let direction = forward * axis(input.forward, input.back)
            + right * axis(input.right, input.left)
            + Vec3::Y * axis(input.up, input.down);
        let speed = if input.fast {
            SPEED * FAST_FACTOR
        } else {
            SPEED
        };
        self.shift(direction.normalize_or_zero() * (speed * seconds.min(MAX_STEP)));
    }

    /// Moves by wheel notches; positive (wheel away from the user) flies forward.
    pub fn scroll(&mut self, lines: f32) {
        self.shift(self.forward() * (lines * METRES_PER_LINE));
    }

    /// Looks down on `point` from nearby, keeping the heading.
    pub fn centre_on(&mut self, point: Vec3) {
        self.pitch = self.pitch.clamp(-MAX_PITCH, CENTRE_PITCH);
        self.eye = point - self.forward() * CENTRE_DISTANCE;
        self.shift(Vec3::ZERO);
    }

    fn shift(&mut self, by: Vec3) {
        self.eye += by;
        self.eye.y = self.eye.y.max(MIN_HEIGHT);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HELD: FlyInput = FlyInput {
        forward: false,
        back: false,
        left: false,
        right: false,
        up: false,
        down: false,
        fast: false,
    };

    fn level() -> FlyCamera {
        FlyCamera::from_view(Vec3::new(0.0, 5.0, 0.0), Vec3::new(1.0, 5.0, 0.0))
    }

    fn close(a: Vec3, b: Vec3) {
        assert!(a.distance(b) < 1e-4, "{a} {b}");
    }

    #[test]
    fn starts_with_the_view_it_is_given() {
        let (eye, target) = (Vec3::new(8.0, 5.0, -3.0), Vec3::new(0.0, 1.0, 1.0));
        let (from, towards) = FlyCamera::from_view(eye, target).view();
        assert_eq!(from, eye);
        close(towards - from, (target - eye).normalize());
    }

    #[test]
    fn flies_at_the_same_speed_at_any_frame_rate_and_in_any_direction() {
        let forward = FlyInput {
            forward: true,
            ..HELD
        };
        let (mut slow, mut fast) = (level(), level());
        for _ in 0..30 {
            slow.advance(forward, 1.0 / 30.0);
        }
        for _ in 0..144 {
            fast.advance(forward, 1.0 / 144.0);
        }
        close(slow.view().0, Vec3::new(SPEED, 5.0, 0.0));
        close(fast.view().0, slow.view().0);
        let mut camera = level();
        camera.advance(
            FlyInput {
                right: true,
                up: true,
                fast: true,
                ..forward
            },
            0.1,
        );
        let moved = camera.view().0 - level().view().0;
        assert!((moved.length() - SPEED * FAST_FACTOR * 0.1).abs() < 1e-4);
        assert!(moved.x > 0.0 && moved.y > 0.0 && moved.z > 0.0);
        // Opposite keys cancel, and a stall moves no farther than the longest step.
        let mut camera = level();
        camera.advance(
            FlyInput {
                back: true,
                ..forward
            },
            0.1,
        );
        assert_eq!(camera, level());
        camera.advance(forward, 10.0);
        close(camera.view().0, Vec3::new(SPEED * MAX_STEP, 5.0, 0.0));
    }

    #[test]
    fn never_goes_under_the_ground() {
        let mut camera = level();
        let down = FlyInput { down: true, ..HELD };
        for _ in 0..100 {
            camera.advance(down, 0.1);
        }
        assert_eq!(camera.view().0.y, MIN_HEIGHT);
        camera.look(0.0, 1.0e5);
        camera.scroll(10.0);
        assert_eq!(camera.view().0.y, MIN_HEIGHT);
    }

    #[test]
    fn looking_turns_right_and_up_within_the_limits() {
        let mut camera = level();
        camera.look(100.0, -100.0);
        // Looking towards +x, right is +z.
        assert!(camera.forward().z > 0.0 && camera.forward().y > 0.0);
        camera.look(10.0 * TAU / LOOK_SENSITIVITY, -1.0e5);
        assert!((0.0..TAU).contains(&camera.yaw));
        assert_eq!(camera.pitch, MAX_PITCH);
        camera.look(0.0, 1.0e5);
        assert_eq!(camera.pitch, -MAX_PITCH);
    }

    #[test]
    fn centring_puts_the_point_in_the_middle_from_above() {
        let point = Vec3::new(-4.0, 0.5, 7.0);
        for dy in [0.0, -1.0e5, 1.0e5] {
            let mut camera = level();
            camera.look(300.0, dy);
            let yaw = camera.yaw;
            camera.centre_on(point);
            let (eye, target) = camera.view();
            close((target - eye).normalize(), (point - eye).normalize());
            assert!((eye.distance(point) - CENTRE_DISTANCE).abs() < 1e-4);
            assert!(eye.y > point.y);
            assert_eq!(camera.yaw, yaw);
        }
    }
}
