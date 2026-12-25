//! A simple driver for `--demo` and the tests: it follows a fixed route through the shipped
//! level. It does not look at the world, so an edited level may stop it.

use cars::game::CarInput;
use engine::{Pose, Vec3};

/// The route, as `[x, z]`, from the start to behind the finish.
const ROUTE: &[[f32; 2]] = &[
    [-35.0, 0.25],
    // Through the crates.
    [-20.0, 0.25],
    // The slalom.
    [-14.0, 2.8],
    [-12.0, 2.8],
    [-2.0, -2.6],
    [1.0, -2.6],
    [11.0, 2.8],
    [13.0, 2.8],
    [20.0, 1.0],
    // Round the end of the divider.
    [27.0, 0.5],
    [32.0, 2.5],
    [34.0, 7.0],
    [32.0, 11.5],
    [27.0, 13.75],
    // The passage.
    [0.0, 13.75],
    // Past the ramp, through the second crates, to the finish.
    [-6.0, 12.5],
    [-15.0, 12.5],
    [-28.0, 13.75],
    [-37.0, 13.75],
];
/// Faster than this it does not accelerate, in m/s.
const CRUISE: f32 = 6.0;
/// How far ahead on the route it aims, in metres.
const LOOK_AHEAD: f32 = 4.0;

#[derive(Debug, Default)]
pub(crate) struct Autopilot {
    /// The part of the route that the car is on.
    leg: usize,
}

impl Autopilot {
    pub(crate) fn drive(&mut self, car: Pose, speed: f32) -> CarInput {
        let target = self.target(car.position);
        let flat = |v: Vec3| Vec3::new(v.x, 0.0, v.z);
        let to = flat(target - car.position).normalize_or_zero();
        // A car faces its +X.
        let ahead = flat(car.rotation * Vec3::X).normalize_or_zero();
        let side = to.dot(ahead.cross(Vec3::Y));
        CarInput {
            throttle: speed < CRUISE,
            left: side < -0.08,
            right: side > 0.08,
            ..CarInput::default()
        }
    }

    /// The point of the route `LOOK_AHEAD` metres past the place nearest to the car.
    fn target(&mut self, car: Vec3) -> Vec3 {
        let point = |index: usize| {
            let [x, z] = ROUTE[index.min(ROUTE.len() - 1)];
            Vec3::new(x, car.y, z)
        };
        let last = ROUTE.len() - 2;
        let along = |leg: usize| {
            let (from, to) = (point(leg), point(leg + 1));
            (car - from).dot(to - from) / (to - from).length_squared()
        };
        while self.leg < last && along(self.leg) >= 1.0 {
            self.leg += 1;
        }
        let mut leg = self.leg;
        let (from, to) = (point(leg), point(leg + 1));
        let mut here = from.lerp(to, along(leg).clamp(0.0, 1.0));
        let mut left = LOOK_AHEAD;
        loop {
            let end = point(leg + 1);
            let rest = here.distance(end);
            if rest >= left || leg >= last {
                return here + (end - here).normalize_or_zero() * left;
            }
            left -= rest;
            here = end;
            leg += 1;
        }
    }
}
