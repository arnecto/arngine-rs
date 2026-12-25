//! A simple driver for `--demo` and the tests: it follows a fixed route through each shipped
//! level. It does not look at the world, so an edited level may stop it.

use cars::game::CarInput;
use engine::{Pose, Vec3};

/// A route, as `[x, z]` from the start to behind the finish, and the speed in m/s above which
/// the driver does not accelerate on it.
#[derive(Debug)]
pub(crate) struct Route {
    points: &'static [[f32; 2]],
    cruise: f32,
}

pub(crate) const CRATES_AND_PILLARS: Route = Route {
    points: &[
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
    ],
    cruise: 6.0,
};

pub(crate) const ZIGZAG: Route = Route {
    points: &[
        [-34.0, -6.0],
        [-29.0, -5.0],
        // North round the first wall.
        [-22.0, 6.5],
        [-18.0, 8.0],
        [-14.0, 6.5],
        // South round the second.
        [-2.0, -6.5],
        [2.0, -8.0],
        [6.0, -6.5],
        // North round the third.
        [18.0, 6.5],
        [22.0, 8.0],
        [26.0, 6.5],
        [34.0, -4.0],
        [35.0, -10.0],
    ],
    cruise: 5.0,
};

pub(crate) const SPIRAL: Route = Route {
    points: &[
        [-12.0, -20.25],
        [-3.0, -20.25],
        // The south corridor and the first corner.
        [3.0, -20.25],
        [14.0, -20.25],
        [18.5, -19.0],
        [20.5, -15.0],
        // East, past a pillar on each side.
        [21.0, -6.0],
        [20.0, 0.0],
        [19.5, 5.0],
        [20.0, 14.0],
        [18.5, 18.5],
        [14.0, 20.5],
        // North, the same.
        [6.0, 21.0],
        [-4.0, 19.5],
        [-14.0, 20.25],
        [-18.5, 19.0],
        [-20.5, 15.0],
        // Through the gap into the middle.
        [-19.5, 10.0],
        [-16.0, 8.0],
        [-7.0, 7.6],
        [0.0, 5.0],
        [5.9, -1.8],
        [7.0, -8.0],
        [7.0, -13.0],
    ],
    cruise: 4.5,
};

/// How far ahead on the route it aims, in metres.
const LOOK_AHEAD: f32 = 4.0;

#[derive(Debug)]
pub(crate) struct Autopilot {
    route: &'static Route,
    /// The part of the route that the car is on.
    leg: usize,
}

impl Autopilot {
    pub(crate) fn on(route: &'static Route) -> Self {
        Self { route, leg: 0 }
    }

    pub(crate) fn drive(&mut self, car: Pose, speed: f32) -> CarInput {
        let target = self.target(car.position);
        let flat = |v: Vec3| Vec3::new(v.x, 0.0, v.z);
        let to = flat(target - car.position).normalize_or_zero();
        // A car faces its +X.
        let ahead = flat(car.rotation * Vec3::X).normalize_or_zero();
        let side = to.dot(ahead.cross(Vec3::Y));
        CarInput {
            throttle: speed < self.route.cruise,
            left: side < -0.08,
            right: side > 0.08,
            ..CarInput::default()
        }
    }

    /// The point of the route `LOOK_AHEAD` metres past the place nearest to the car.
    fn target(&mut self, car: Vec3) -> Vec3 {
        let points = self.route.points;
        let point = |index: usize| {
            let [x, z] = points[index.min(points.len() - 1)];
            Vec3::new(x, car.y, z)
        };
        let last = points.len() - 2;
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
