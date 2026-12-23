//! How Enter throws a car (`CarSpawn::launch`): speed, direction and spin.

use glam::{Quat, Vec3};

use engine::module::placement::heading;

pub const MAX_SPEED_KMH: u32 = 150;
/// Largest launch spin about each axis, in degrees per second.
pub const MAX_SPIN_DPS: i32 = 720;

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

    pub fn next(self) -> Self {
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

/// The launch spin in degrees per second: pitch (positive raises the nose), roll
/// (positive to the right) and yaw (positive to the left), about the car's own axes.
pub type Spin = [i32; 3];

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

/// The spin of `spin` as rad/s about the car's own x, y and z axes.
pub fn spin_rad(spin: Spin) -> Vec3 {
    let [pitch, roll, yaw] = spin.map(|v| (v as f32).to_radians());
    Vec3::new(roll, yaw, pitch)
}

#[cfg(test)]
mod tests {
    use std::f32::consts::PI;

    use super::*;

    #[test]
    fn launch_follows_the_heading() {
        // Half a turn: the car faces -x, as the default car does.
        let facing = Quat::from_xyzw(0.0, 1.0, 0.0, 0.0);
        let close = |v: Vec3, e: Vec3| assert!(v.distance(e) < 1e-4, "{v} {e}");
        let velocity = |direction, facing| launch_velocity(36, direction, facing);
        close(velocity(Direction::Forward, facing), Vec3::NEG_X * 10.0);
        // Facing -x, its right is -z.
        close(velocity(Direction::Right, facing), Vec3::NEG_Z * 10.0);
        // On its roof, on its nose and on its tail it keeps the same heading.
        for tip in [
            Quat::from_rotation_x(PI),
            Quat::from_rotation_z(PI * 0.5),
            Quat::from_rotation_z(-PI * 0.5),
        ] {
            close(
                velocity(Direction::Forward, facing * tip),
                Vec3::NEG_X * 10.0,
            );
        }
    }
}
