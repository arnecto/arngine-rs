//! The camera that a game places itself (`Tick::set_camera`), as plain data.

use glam::Vec3;

use super::Error;
use crate::placement::rotation_from_degrees;
use crate::render::FOV_Y_DEGREES;

/// How far up or down a first-person view goes, in degrees: straight up has no "above".
const MAX_PITCH: f32 = 89.0;
/// The limits of the field of view, in degrees.
const MIN_FOV: f32 = 5.0;
const MAX_FOV: f32 = 120.0;
/// What a camera looks at is at least this far from it, in metres.
const MIN_REACH: f32 = 0.01;

/// Where the picture is seen from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub eye: Vec3,
    /// The point in the middle of the picture. Only its direction from `eye` counts.
    pub target: Vec3,
    /// How much is seen from the bottom to the top of the picture, in degrees.
    pub fov: f32,
    /// How far it leans to its right, in degrees. The middle of the picture stays.
    pub roll: f32,
}

impl Camera {
    /// At `eye`, looking at `target`, upright, with a field of view of 60 degrees.
    pub fn at(eye: Vec3, target: Vec3) -> Self {
        Self {
            eye,
            target,
            fov: FOV_Y_DEGREES,
            roll: 0.0,
        }
    }

    /// Through the eyes of somebody whose head is at `eye`; see `Tick::direction` for the
    /// angles.
    pub fn first_person(eye: Vec3, yaw: f32, pitch: f32) -> Self {
        Self::at(eye, eye + direction(yaw, pitch))
    }

    /// The same with another field of view, from 5 to 120 degrees.
    pub fn fov(self, fov: f32) -> Self {
        Self { fov, ..self }
    }

    /// The same, leaning so many degrees to its right, or to its left below 0.
    pub fn roll(self, roll: f32) -> Self {
        Self { roll, ..self }
    }

    pub(super) fn check(&self) -> Result<(), Error> {
        let places = [self.eye, self.target];
        if !places.iter().all(|place| place.is_finite()) {
            return Err(Error::new("the camera must be at a place of numbers"));
        }
        let reach = self.eye.distance(self.target);
        // Also for places so far apart that the distance is no number any more.
        if !(MIN_REACH..f32::MAX).contains(&reach) {
            return Err(Error::new(
                "the camera must look at another place than its own",
            ));
        }
        if !(MIN_FOV..=MAX_FOV).contains(&self.fov) {
            return Err(Error::new(format!(
                "the field of view must be from {MIN_FOV} to {MAX_FOV} degrees"
            )));
        }
        if !self.roll.is_finite() {
            return Err(Error::new("the roll of the camera must be a number"));
        }
        Ok(())
    }
}

/// The way one looks, of length 1, with these angles in degrees; angles that are no numbers
/// are 0. The same bits on every system.
pub(super) fn direction(yaw: f32, pitch: f32) -> Vec3 {
    let number = |angle: f32| if angle.is_finite() { angle } else { 0.0 };
    let pitch = number(pitch).clamp(-MAX_PITCH, MAX_PITCH);
    // Large angles would lose their fraction in radians.
    rotation_from_degrees([number(yaw) % 360.0, pitch, 0.0]) * Vec3::X
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Vec3, b: Vec3) {
        assert!(a.distance(b) < 1e-5, "{a} {b}");
    }

    #[test]
    fn the_angles_are_those_of_a_pose() {
        close(direction(0.0, 0.0), Vec3::X);
        // To the left.
        close(direction(90.0, 0.0), -Vec3::Z);
        close(direction(-90.0, 0.0), Vec3::Z);
        assert!(direction(30.0, 45.0).y > 0.7);
        // Never straight up, so that the way ahead stays.
        let up = direction(90.0, 500.0);
        assert!(up.y > 0.999 && up.y < 1.0 && up.z < -0.01, "{up}");
        close(direction(360.0 * 1000.0 + 90.0, 0.0), -Vec3::Z);
        close(direction(f32::NAN, f32::INFINITY), Vec3::X);
        for (yaw, pitch) in [(12.5, -88.0), (200.0, 33.0)] {
            assert!((direction(yaw, pitch).length() - 1.0).abs() < 1e-5);
        }
    }

    /// The bits, so that another system has the same shots.
    #[test]
    fn the_direction_is_the_same_on_every_system() {
        let bits = direction(33.3, -12.7).to_array().map(f32::to_bits);
        assert_eq!(bits, DIRECTION_BITS, "{bits:#x?}");
    }

    const DIRECTION_BITS: [u32; 3] = [0x3f50bb5e, 0xbe611f5e, 0xbf091c79];

    #[test]
    fn what_cannot_be_a_camera_is_an_error() {
        let good = Camera::first_person(Vec3::Y, 10.0, 20.0);
        assert_eq!(good.check(), Ok(()));
        assert_eq!(good.fov(5.0).roll(-400.0).check(), Ok(()));
        for bad in [
            good.fov(4.0),
            good.fov(f32::NAN),
            good.fov(180.0),
            good.roll(f32::NAN),
            Camera::at(Vec3::Y, Vec3::Y),
            Camera::at(Vec3::NAN, Vec3::Y),
            Camera::at(Vec3::Y, Vec3::splat(f32::INFINITY)),
            Camera::at(Vec3::splat(f32::MIN), Vec3::splat(f32::MAX)),
        ] {
            assert!(bad.check().is_err(), "{bad:?}");
        }
    }
}
