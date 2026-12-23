//! Where objects may stand: the limits of the editor and of level files, how high a turned
//! box has to be to clear the ground, and free spots for new objects. An object is a box of
//! `bounds` (minimum and maximum corner in its own frame); +x is its forward direction.

use std::f32::consts::TAU;

use glam::{Quat, Vec3};

use crate::base::Pose;

/// The highest an object can be raised to, in metres.
pub const MAX_HEIGHT: f32 = 20.0;
/// Objects stay this far inside the 200 x 200 m ground, in metres from its centre.
pub const AREA: f32 = 96.0;
/// Room left between a new object and whatever stands next to it, in metres.
const SPAWN_GAP: f32 = 0.3;

/// The lowest height of the origin at which nothing of the box is below the ground.
pub fn floor_height(rotation: Quat, bounds: [Vec3; 2]) -> f32 {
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
pub fn clamped(mut pose: Pose, bounds: [Vec3; 2]) -> Pose {
    let floor = floor_height(pose.rotation, bounds);
    pose.position.x = pose.position.x.clamp(-AREA, AREA);
    pose.position.z = pose.position.z.clamp(-AREA, AREA);
    pose.position.y = pose.position.y.min(MAX_HEIGHT).max(floor);
    pose
}

/// The horizontal forward direction of an object; for one on its nose or tail, where its
/// front pointed before it was tipped up.
pub fn heading(rotation: Quat) -> Vec3 {
    let flat = Vec3::new(1.0, 0.0, 1.0);
    let forward = rotation * Vec3::X;
    if (forward * flat).length() > 0.3 {
        (forward * flat).normalize()
    } else {
        ((rotation * Vec3::Y) * flat * -forward.y.signum()).normalize_or(Vec3::X)
    }
}

/// The turn about the vertical that gives a horizontal `forward` as the heading.
pub fn facing(forward: Vec3) -> Quat {
    Quat::from_rotation_y((-forward.z).atan2(forward.x))
}

/// The eight corners of a box in the world.
fn corners(pose: Pose, bounds: [Vec3; 2]) -> [Vec3; 8] {
    std::array::from_fn(|i| {
        let pick = |bit: usize| bounds[(i >> bit) & 1];
        let local = Vec3::new(pick(0).x, pick(1).y, pick(2).z);
        pose.position + pose.rotation * local
    })
}

/// Whether two objects are closer than `SPAWN_GAP` seen from above. Separating axes
/// test on the horizontal sides of both boxes.
pub fn footprints_overlap(a: (Pose, [Vec3; 2]), b: (Pose, [Vec3; 2])) -> bool {
    let (first, second) = (corners(a.0, a.1), corners(b.0, b.1));
    let span = |points: &[Vec3; 8], axis: Vec3| {
        points
            .iter()
            .map(|p| p.dot(axis))
            .fold((f32::MAX, f32::MIN), |(low, high), v| {
                (low.min(v), high.max(v))
            })
    };
    [a.0, b.0].into_iter().all(|pose| {
        let forward = heading(pose.rotation);
        [forward, Vec3::new(-forward.z, 0.0, forward.x)]
            .into_iter()
            .all(|axis| {
                let (low_a, high_a) = span(&first, axis);
                let (low_b, high_b) = span(&second, axis);
                low_a < high_b + SPAWN_GAP && low_b < high_a + SPAWN_GAP
            })
    })
}

/// The pose nearest to `wanted`, on rings of one metre around it, where a box of
/// `bounds` overlaps none of the `others`. `wanted` itself (kept inside the area) if
/// there is no such spot within 30 m.
pub fn free_spot(
    others: impl Iterator<Item = (Pose, [Vec3; 2])> + Clone,
    wanted: Pose,
    bounds: [Vec3; 2],
) -> Pose {
    const STEPS: u16 = 16;
    let free = |pose: Pose| {
        !others
            .clone()
            .any(|other| footprints_overlap((pose, bounds), other))
    };
    let around = (1..=30u16).flat_map(|radius| {
        (0..STEPS).map(move |step| {
            let angle = f32::from(step) / f32::from(STEPS) * TAU;
            Vec3::new(angle.cos(), 0.0, angle.sin()) * f32::from(radius)
        })
    });
    std::iter::once(Vec3::ZERO)
        .chain(around)
        .map(|offset| {
            let moved = Pose {
                position: wanted.position + offset,
                ..wanted
            };
            clamped(moved, bounds)
        })
        .find(|&pose| free(pose))
        .unwrap_or_else(|| clamped(wanted, bounds))
}

/// Yaw (about the world's vertical), pitch (about the object's side axis) and roll (about
/// its forward axis) of a rotation in degrees, applied in that order. Pitch is within 90
/// degrees either way; yaw and roll within 180.
#[cfg(any(test, feature = "editor"))]
pub(crate) fn euler_degrees(rotation: Quat) -> [f32; 3] {
    let (yaw, pitch, roll) = rotation.to_euler(glam::EulerRot::YZX);
    [yaw.to_degrees(), pitch.to_degrees(), roll.to_degrees()]
}

/// The inverse of `euler_degrees`.
#[cfg(any(test, feature = "editor"))]
pub(crate) fn rotation_from_degrees([yaw, pitch, roll]: [f32; 3]) -> Quat {
    Quat::from_euler(
        glam::EulerRot::YZX,
        yaw.to_radians(),
        pitch.to_radians(),
        roll.to_radians(),
    )
    .normalize()
}

#[cfg(test)]
mod tests {
    use std::f32::consts::PI;

    use super::*;

    const BOX: [Vec3; 2] = [Vec3::new(-2.0, -0.5, -1.0), Vec3::new(2.0, 0.7, 1.0)];

    fn at(x: f32, y: f32, z: f32) -> Pose {
        Pose {
            position: Vec3::new(x, y, z),
            rotation: Quat::IDENTITY,
        }
    }

    #[test]
    fn a_box_is_kept_in_the_area_and_on_the_ground_however_it_is_turned() {
        assert_eq!(
            clamped(at(500.0, -3.0, -500.0), BOX).position,
            Vec3::new(AREA, 0.5, -AREA)
        );
        assert_eq!(clamped(at(0.0, 90.0, 0.0), BOX).position.y, MAX_HEIGHT);
        for (rotation, height) in [
            (Quat::from_rotation_x(PI), 0.7),
            (Quat::from_rotation_x(PI * 0.5), 1.0),
            (Quat::from_rotation_z(PI * 0.5), 2.0),
        ] {
            assert!((floor_height(rotation, BOX) - height).abs() < 1e-5);
        }
    }

    #[test]
    fn a_free_spot_is_the_nearest_one() {
        let taken = [(at(0.0, 0.5, 0.0), BOX), (at(5.0, 0.5, 0.0), BOX)];
        let wanted = at(30.0, 0.5, 0.0);
        assert_eq!(free_spot(taken.into_iter(), wanted, BOX), wanted);
        let found = free_spot(taken.into_iter(), at(0.0, 0.5, 0.0), BOX);
        assert!(!taken.iter().any(|&o| footprints_overlap((found, BOX), o)));
        // Beside the first box, which is 2 m wide.
        assert!(found.position.length() < 4.0, "{found:?}");
    }

    #[test]
    fn angles_and_headings_round_trip() {
        for angles in [
            [-170.0, -80.0, 120.0],
            [180.0, 0.0, 180.0],
            [10.0, 89.0, -5.0],
        ] {
            let rotation = rotation_from_degrees(angles);
            let back = rotation_from_degrees(euler_degrees(rotation));
            assert!(rotation.angle_between(back) < 2e-3, "{angles:?}");
        }
        let forward = Vec3::new(0.6, 0.0, -0.8);
        assert!(heading(facing(forward)).distance(forward) < 1e-5);
    }
}
