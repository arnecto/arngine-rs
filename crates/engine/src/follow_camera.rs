//! A camera that follows a moving thing from behind, seen from where the player's orbit
//! (`orbit_camera`) puts it. Pure data with no GPU or window types; the simulation never
//! sees it.

use std::f32::consts::{PI, TAU};

use glam::Vec3;

use crate::base::Pose;
use crate::orbit_camera::OrbitCamera;

/// The position follows the thing exactly; only the heading is smoothed, over simulation
/// time, so it does not depend on the frame rate.
#[derive(Clone, Copy, Debug)]
pub struct FollowCamera {
    /// How far to the side of straight behind it sits, in radians.
    side: f32,
    /// How fast it swings after the heading, per second.
    turn_rate: f32,
    /// The smoothed heading (angle from +x towards +z) and the time it belongs to.
    state: Option<(f32, f32)>,
}

impl FollowCamera {
    pub fn new(side: f32, turn_rate: f32) -> Self {
        Self {
            side,
            turn_rate,
            state: None,
        }
    }

    /// The next `update` starts from the heading it is given: another thing is followed.
    pub fn snap(&mut self) {
        self.state = None;
    }

    /// Returns the eye and the look-at point for a thing at `pose`, whose front is its +x,
    /// at time `time`.
    pub fn update(&mut self, pose: Pose, time: f32, orbit: &OrbitCamera) -> (Vec3, Vec3) {
        let forward = pose.rotation * Vec3::X;
        // A thing standing on its nose or tail has no usable heading.
        let heading = (forward.x.hypot(forward.z) > 0.3).then(|| f32::atan2(forward.z, forward.x));
        let yaw = match self.state {
            // Time going backwards means the scene was reset: snap instead.
            Some((yaw, last)) if time >= last => heading.map_or(yaw, |target| {
                let difference = (target - yaw + PI).rem_euclid(TAU) - PI;
                yaw + difference * (1.0 - (-self.turn_rate * (time - last)).exp())
            }),
            _ => heading.unwrap_or(0.0),
        };
        self.state = Some((yaw, time));
        let angle = yaw + self.side;
        (pose.position + orbit.eye_offset(angle), pose.position)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Quat;

    /// At (10, 1, 0), facing -x.
    fn start() -> Pose {
        Pose {
            position: Vec3::new(10.0, 1.0, 0.0),
            rotation: Quat::from_rotation_y(PI),
        }
    }

    #[test]
    fn it_is_behind_and_above_and_snaps_when_time_goes_back() {
        let mut camera = FollowCamera::new(-25.0_f32.to_radians(), 3.0);
        let orbit = OrbitCamera::default();
        let start = start();
        let (eye, target) = camera.update(start, 0.0, &orbit);
        assert_eq!(target, start.position);
        // "Behind" is towards +x, and the side is that of the angle.
        assert!(eye.x > target.x + 5.0 && eye.y > target.y + 2.0 && eye.z < target.z);
        let turned = Pose {
            rotation: Quat::IDENTITY,
            ..start
        };
        let (partial, _) = camera.update(turned, 0.1, &orbit);
        assert!(partial.distance(eye) > 0.1 && partial.x > start.position.x);
        let (reset, _) = camera.update(start, 0.0, &orbit);
        assert!(reset.distance(eye) < 1e-4);
    }

    #[test]
    fn it_snaps_to_another_thing_when_told() {
        let orbit = OrbitCamera::default();
        let turned = Pose {
            rotation: Quat::IDENTITY,
            ..start()
        };
        let mut camera = FollowCamera::new(0.0, 3.0);
        let (fresh, _) = camera.update(turned, 1.0, &orbit);
        camera = FollowCamera::new(0.0, 3.0);
        camera.update(start(), 1.0, &orbit);
        camera.snap();
        assert_eq!(camera.update(turned, 1.0, &orbit).0, fresh);
    }
}
