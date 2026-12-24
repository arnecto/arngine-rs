//! A simple driver for `--demo` and the tests: it heads for the nearest standing crate and
//! backs off when it cannot turn that sharply or is stuck.

use cars::game::CarInput;
use engine::{Pose, Vec3};

/// Faster than this it does not accelerate, in m/s.
const CRUISE: f32 = 9.0;
/// Steps at a standstill after which it backs off.
const STUCK: u32 = 45;
/// Steps for which it backs off.
const BACKING: u32 = 50;

#[derive(Debug, Default)]
pub(crate) struct Autopilot {
    still: u32,
    backing: u32,
}

impl Autopilot {
    pub(crate) fn drive(
        &mut self,
        car: Pose,
        speed: f32,
        targets: impl Iterator<Item = Vec3>,
    ) -> CarInput {
        let flat = |v: Vec3| Vec3::new(v.x, 0.0, v.z);
        let to = targets
            .map(|target| flat(target - car.position))
            .min_by(|a, b| a.length_squared().total_cmp(&b.length_squared()));
        let Some(to) = to else {
            return CarInput::default();
        };
        // A car faces its +X.
        let ahead = flat(car.rotation * Vec3::X).normalize_or_zero();
        let forward = to.dot(ahead);
        let side = to.dot(ahead.cross(Vec3::Y));
        let (left, right) = (side < -0.4, side > 0.4);

        self.still = if speed.abs() < 0.5 { self.still + 1 } else { 0 };
        // Too near and too far to the side to reach in a forward turn.
        let too_sharp = to.length() < 7.0 && forward < side.abs();
        if self.still > STUCK || (too_sharp && self.backing == 0) {
            self.backing = BACKING;
            self.still = 0;
        }
        if self.backing > 0 {
            self.backing -= 1;
            // Backwards the wheels turn the other way, which brings the nose to the target.
            return CarInput {
                reverse: true,
                left: right,
                right: left,
                ..CarInput::default()
            };
        }
        CarInput {
            throttle: speed < CRUISE,
            left,
            right,
            ..CarInput::default()
        }
    }
}
