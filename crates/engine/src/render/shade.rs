//! Soft shades on the ground under what stands close above it: a list that the modules
//! fill each frame and the scene shader darkens the ground by. Not physical, looks only.

use glam::Vec2;

/// How many shades a frame has room for; mirrored in `scene.wgsl`.
pub const MAX_GROUND_SHADES: usize = 16;

/// Floats of the list in the uniform block: how many shades there are and three unused,
/// then `GroundShade` of `scene.wgsl` for each.
pub(super) const SHADES_FLOATS: usize = 4 + MAX_GROUND_SHADES * SHADE_FLOATS;
const SHADE_FLOATS: usize = 8;

/// The shade of one thing: a rectangle with a soft edge of 0.85 m around it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GroundShade {
    /// Its middle (x, z).
    pub centre: Vec2,
    /// Which way its length lies (x, z), of length 1.
    pub heading: Vec2,
    /// Half its length and half its width, without the soft edge (m).
    pub half_size: Vec2,
    /// How much of the sky the thing hides from the ground below it, 0 to 1.
    pub strength: f32,
}

/// The shades of one frame, as the shader reads them.
pub struct GroundShades {
    data: [f32; SHADES_FLOATS],
    count: usize,
}

impl Default for GroundShades {
    fn default() -> Self {
        Self {
            data: [0.0; SHADES_FLOATS],
            count: 0,
        }
    }
}

impl GroundShades {
    /// Adds a shade; when there is no room left, it is left out.
    pub fn push(&mut self, shade: GroundShade) {
        let (count, entries) = self.data.split_at_mut(4);
        let entries = entries.as_chunks_mut::<SHADE_FLOATS>().0;
        if let Some(entry) = entries.get_mut(self.count) {
            *entry = [
                shade.centre.x,
                shade.centre.y,
                shade.heading.x,
                shade.heading.y,
                shade.strength,
                shade.half_size.x,
                shade.half_size.y,
                0.0,
            ];
            self.count += 1;
            count[0] = self.count as f32;
        }
    }

    pub(super) fn data(&self) -> &[f32; SHADES_FLOATS] {
        &self.data
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shade(x: f32) -> GroundShade {
        GroundShade {
            centre: Vec2::new(x, 2.0),
            heading: Vec2::new(0.6, 0.8),
            half_size: Vec2::new(1.5, 0.5),
            strength: 0.25,
        }
    }

    #[test]
    fn shades_are_laid_out_in_the_order_they_are_added() {
        let mut shades = GroundShades::default();
        assert_eq!(shades.data(), &[0.0; SHADES_FLOATS]);
        shades.push(shade(1.0));
        shades.push(shade(-1.0));
        let entry = |x| [x, 2.0, 0.6, 0.8, 0.25, 1.5, 0.5, 0.0];
        assert_eq!(shades.data()[..4], [2.0, 0.0, 0.0, 0.0]);
        assert_eq!(shades.data()[4..12], entry(1.0));
        assert_eq!(shades.data()[12..20], entry(-1.0));
        assert_eq!(shades.data()[20..], [0.0; SHADES_FLOATS - 20]);
    }

    #[test]
    fn the_first_shades_are_kept_when_there_are_too_many() {
        let mut shades = GroundShades::default();
        for x in 0..MAX_GROUND_SHADES + 3 {
            shades.push(shade(x as f32));
        }
        assert_eq!(shades.data()[0], MAX_GROUND_SHADES as f32);
        let last = shades.data().len() - SHADE_FLOATS;
        assert_eq!(shades.data()[last], (MAX_GROUND_SHADES - 1) as f32);
    }
}
