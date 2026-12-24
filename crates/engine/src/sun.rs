//! The sun of a scene (spec section 3.12): the direction of its directional light
//! as azimuth and elevation, and with it the light and sky around it (`environment`).
//! Visual only: the simulation and its hash never see it.

use glam::Vec3;

use crate::environment::Environment;

/// The default direction from a surface towards the light (not of unit length).
const LIGHT_DIRECTION: [f32; 3] = [0.5, 0.8, 0.4];

/// Lowest and highest elevation above the horizon, in degrees.
pub(crate) const MIN_ELEVATION: f32 = 5.0;
pub(crate) const MAX_ELEVATION: f32 = 90.0;

/// Azimuth (from +x towards +z, 0..360) and elevation of a direction, in degrees.
fn angles_of(direction: Vec3) -> (f32, f32) {
    let unit = direction.normalize_or(Vec3::Y);
    let azimuth = unit.z.atan2(unit.x).to_degrees().rem_euclid(360.0);
    (azimuth, unit.y.clamp(-1.0, 1.0).asin().to_degrees())
}

/// The unit direction towards the sun of an azimuth and an elevation in degrees.
fn direction_of(azimuth: f32, elevation: f32) -> Vec3 {
    let (sin_azimuth, cos_azimuth) = azimuth.to_radians().sin_cos();
    let (sin_elevation, cos_elevation) = elevation.to_radians().sin_cos();
    Vec3::new(
        cos_azimuth * cos_elevation,
        sin_elevation,
        sin_azimuth * cos_elevation,
    )
}

/// Where the sun stands, and the light and sky of the scene.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sun {
    /// Azimuth and elevation in degrees; `None` is exactly the default light direction,
    /// without a round trip through angles.
    angles: Option<(f32, f32)>,
    pub environment: Environment,
}

impl Sun {
    /// Azimuth and elevation in degrees.
    pub fn angles(&self) -> (f32, f32) {
        self.angles
            .unwrap_or_else(|| angles_of(Vec3::from(LIGHT_DIRECTION)))
    }

    /// Azimuth and elevation in degrees as set, or `None` for the default light.
    pub fn custom_angles(&self) -> Option<(f32, f32)> {
        self.angles
    }

    /// Moves the sun; the elevation is kept within its limits.
    pub fn set_angles(&mut self, azimuth: f32, elevation: f32) {
        self.angles = Some((
            azimuth.clamp(0.0, 360.0),
            elevation.clamp(MIN_ELEVATION, MAX_ELEVATION),
        ));
    }

    /// Back to the default light and sky.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// From a surface towards the sun (not necessarily unit length).
    pub fn direction(&self) -> Vec3 {
        self.angles.map_or_else(
            || Vec3::from(LIGHT_DIRECTION),
            |(azimuth, elevation)| direction_of(azimuth, elevation),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_is_exactly_the_old_light_and_reset_returns_to_it() {
        let mut sun = Sun::default();
        assert_eq!(sun.direction(), Vec3::from(LIGHT_DIRECTION));
        let (azimuth, elevation) = sun.angles();
        assert!(direction_of(azimuth, elevation).distance(sun.direction().normalize()) < 1e-6);
        sun.set_angles(200.0, 20.0);
        assert_ne!(sun.direction(), Vec3::from(LIGHT_DIRECTION));
        sun.reset();
        assert_eq!(sun, Sun::default());
    }

    #[test]
    fn angles_and_direction_round_trip() {
        for azimuth in [0.0, 37.0, 90.0, 180.0, 271.5, 359.0] {
            for elevation in [5.0, 30.0, 51.0, 85.0] {
                let direction = direction_of(azimuth, elevation);
                assert!((direction.length() - 1.0).abs() < 1e-6);
                let back = angles_of(direction);
                assert!((back.0 - azimuth).abs() < 1e-3, "{azimuth} {back:?}");
                assert!((back.1 - elevation).abs() < 1e-3, "{elevation} {back:?}");
            }
            assert!(direction_of(azimuth, 90.0).distance(Vec3::Y) < 1e-6);
        }
    }

    #[test]
    fn elevation_stays_within_its_limits() {
        let mut sun = Sun::default();
        sun.set_angles(10.0, -40.0);
        assert_eq!(sun.angles(), (10.0, MIN_ELEVATION));
        sun.set_angles(10.0, 140.0);
        assert_eq!(sun.angles(), (10.0, MAX_ELEVATION));
    }
}
