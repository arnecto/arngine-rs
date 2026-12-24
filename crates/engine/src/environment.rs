//! The light and sky around the sun of a scene: its colour and strength, the colours of the
//! sky, the light from all around and fog. Visual only: the simulation and its hash never see
//! it. The defaults give exactly the picture that the scene shader makes on its own.

use std::ops::RangeInclusive;

#[cfg(feature = "editor")]
use glam::Vec3;

/// A colour in linear light, each part from 0 to 1.
pub type Colour = [f32; 3];

/// The strength of the sun and of the ambient light, as factors of the default.
pub(crate) const STRENGTH: RangeInclusive<f32> = 0.0..=4.0;
/// Where fog begins, in metres from the camera.
pub(crate) const FOG_START: RangeInclusive<f32> = 0.0..=1000.0;
/// Where fog is complete, in metres from the camera.
pub(crate) const FOG_END: RangeInclusive<f32> = 1.0..=2000.0;
/// Fog ends at least this far behind its start (m).
pub(crate) const FOG_MIN_DEPTH: f32 = 1.0;
/// The distance (m) of the sky at the horizon, for its share of fog: the far plane.
const SKY_DISTANCE: f32 = 500.0;

/// Floats that `Environment::uniforms` gives: six `vec4` of `Uniforms` in `scene.wgsl`.
pub(crate) const UNIFORM_FLOATS: usize = 24;

// The colours that `scene.wgsl` mixes by the height of the sun, from a low one to a high one.
// Only the editor needs them here, to show them.
#[cfg(feature = "editor")]
const SUN_LOW_HIGH: [Colour; 2] = [[1.0, 0.52, 0.24], [0.92, 0.87, 0.80]];
#[cfg(feature = "editor")]
const HORIZON_LOW_HIGH: [Colour; 2] = [[0.62, 0.40, 0.30], [0.50, 0.61, 0.76]];
#[cfg(feature = "editor")]
const ZENITH_LOW_HIGH: [Colour; 2] = [[0.09, 0.14, 0.32], [0.15, 0.29, 0.60]];

/// Fog between the camera and what it sees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fog {
    pub on: bool,
    /// `None`: the colour of the sky at the horizon.
    pub colour: Option<Colour>,
    /// Metres from the camera where it begins, and where it hides everything.
    pub start: f32,
    pub end: f32,
}

impl Default for Fog {
    fn default() -> Self {
        Self {
            on: false,
            colour: None,
            start: 10.0,
            end: 120.0,
        }
    }
}

/// See the module. A colour that is `None` follows the height of the sun.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Environment {
    pub sun_colour: Option<Colour>,
    pub sun_strength: f32,
    pub zenith: Option<Colour>,
    pub horizon: Option<Colour>,
    /// A tint of the light from all around; white leaves it as it is.
    pub ambient_colour: Colour,
    pub ambient_strength: f32,
    pub fog: Fog,
}

impl Default for Environment {
    fn default() -> Self {
        Self {
            sun_colour: None,
            sun_strength: 1.0,
            zenith: None,
            horizon: None,
            ambient_colour: [1.0; 3],
            ambient_strength: 1.0,
            fog: Fog::default(),
        }
    }
}

/// The colours that stand where none is set.
#[cfg(feature = "editor")]
#[derive(Clone, Copy, Debug)]
pub(crate) struct DefaultColours {
    pub sun: Colour,
    pub zenith: Colour,
    pub horizon: Colour,
}

/// As `daylight`, `sun_colour`, `sky_above` and `horizon_colour` of `scene.wgsl`, for a sun
/// towards `light`.
#[cfg(feature = "editor")]
pub(crate) fn default_colours(light: Vec3) -> DefaultColours {
    let height = light.normalize_or(Vec3::Y).y;
    let t = ((height - 0.02) / (0.55 - 0.02)).clamp(0.0, 1.0);
    let daylight = t * t * (3.0 - 2.0 * t);
    let mix =
        |[low, high]: [Colour; 2]| Vec3::from(low).lerp(Vec3::from(high), daylight).to_array();
    DefaultColours {
        sun: mix(SUN_LOW_HIGH),
        zenith: mix(ZENITH_LOW_HIGH),
        horizon: mix(HORIZON_LOW_HIGH),
    }
}

impl Environment {
    /// The values as the end of `Uniforms` in `scene.wgsl`.
    pub(crate) fn uniforms(&self) -> [f32; UNIFORM_FLOATS] {
        // rgb, and in a whether it takes the place of the shader's own.
        let set = |colour: Option<Colour>| match colour {
            Some([r, g, b]) => [r, g, b, 1.0],
            None => [0.0; 4],
        };
        let [r, g, b] = self.ambient_colour.map(|part| part * self.ambient_strength);
        let fog = self.fog;
        let range = if fog.on {
            let depth = (fog.end - fog.start).max(FOG_MIN_DEPTH);
            let sky = ((SKY_DISTANCE - fog.start) / depth).clamp(0.0, 1.0);
            [1.0, fog.start, 1.0 / depth, sky]
        } else {
            [0.0; 4]
        };
        let rows = [
            set(self.sun_colour),
            set(self.zenith),
            set(self.horizon),
            [r, g, b, self.sun_strength],
            set(fog.colour),
            range,
        ];
        let mut data = [0.0; UNIFORM_FLOATS];
        for (to, row) in data.as_chunks_mut::<4>().0.iter_mut().zip(rows) {
            *to = row;
        }
        data
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_defaults_change_nothing_of_the_shader() {
        let data = Environment::default().uniforms();
        // No colour takes the place of the shader's, the factors are 1 and there is no fog.
        assert_eq!(data[..12], [0.0; 12]);
        assert_eq!(data[12..16], [1.0; 4]);
        assert_eq!(data[16..], [0.0; 8]);
    }

    #[test]
    fn fog_is_uploaded_only_while_it_is_on() {
        let mut environment = Environment::default();
        environment.fog.colour = Some([0.5, 0.5, 0.5]);
        assert_eq!(environment.uniforms()[20..], [0.0; 4]);
        environment.fog.on = true;
        assert_eq!(environment.uniforms()[20..], [1.0, 10.0, 1.0 / 110.0, 1.0]);
    }

    /// The colours shown in the editor are those of the shader.
    #[cfg(feature = "editor")]
    #[test]
    fn the_shown_colours_are_those_of_the_shader() {
        let shader = include_str!("../../../assets/shaders/scene.wgsl");
        for [low, high] in [SUN_LOW_HIGH, HORIZON_LOW_HIGH, ZENITH_LOW_HIGH] {
            for [r, g, b] in [low, high] {
                let written = format!("vec3<f32>({r:.2}, {g:.2}, {b:.2})").replace("1.00", "1.0");
                assert!(shader.contains(&written), "{written}");
            }
        }
        assert!(shader.contains("smoothstep(0.02, 0.55,"));
        assert_eq!(default_colours(Vec3::Y).horizon, HORIZON_LOW_HIGH[1]);
    }
}
