//! CPU-side texture data (milestone 2 spec: textures): conversion of decoded glTF
//! images to RGBA8 and the mip chain. Pure functions, no GPU.

/// An 8-bit RGBA image, rows top to bottom, 4 bytes per texel. The colour channels
/// are sRGB-encoded, alpha is linear.
#[derive(Clone, Debug, PartialEq)]
pub struct ImageRgba8 {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl ImageRgba8 {
    /// The 1 x 1 opaque white image used when there is no texture.
    pub fn white() -> Self {
        Self {
            width: 1,
            height: 1,
            pixels: vec![255; 4],
        }
    }
}

/// Pixel layouts a decoded glTF image can have (mirrors `gltf::image::Format`, so
/// this module and its tests do not depend on the glTF crate).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PixelFormat {
    R8,
    R8G8,
    R8G8B8,
    R8G8B8A8,
    R16,
    R16G16,
    R16G16B16,
    R16G16B16A16,
    R32G32B32Float,
    R32G32B32A32Float,
}

impl PixelFormat {
    /// (channels, bytes per channel).
    fn layout(self) -> (usize, usize) {
        match self {
            Self::R8 => (1, 1),
            Self::R8G8 => (2, 1),
            Self::R8G8B8 => (3, 1),
            Self::R8G8B8A8 => (4, 1),
            Self::R16 => (1, 2),
            Self::R16G16 => (2, 2),
            Self::R16G16B16 => (3, 2),
            Self::R16G16B16A16 => (4, 2),
            Self::R32G32B32Float => (3, 4),
            Self::R32G32B32A32Float => (4, 4),
        }
    }
}

/// Converts decoded image data to RGBA8.
///
/// One channel is grey (copied to R, G and B), two channels are grey + alpha, three
/// channels get alpha 255. 16-bit values are rounded to 8 bits; 32-bit floats are
/// clamped to [0, 1] and scaled. Multi-byte values are in native byte order, as the
/// decoder returns them. The channel values are kept as they are (no colour-space
/// change). Returns an error when the byte count does not match the size.
pub(crate) fn to_rgba8(
    format: PixelFormat,
    width: u32,
    height: u32,
    pixels: &[u8],
) -> Result<ImageRgba8, String> {
    if width == 0 || height == 0 {
        return Err(format!("image has an empty size {width}x{height}"));
    }
    let (channels, bytes) = format.layout();
    let texels = width as usize * height as usize;
    let expected = texels * channels * bytes;
    if pixels.len() != expected {
        return Err(format!(
            "image data is {} bytes, expected {expected} for {width}x{height} {format:?}",
            pixels.len()
        ));
    }
    let value = |chunk: &[u8]| -> u8 {
        match chunk {
            [v] => *v,
            [a, b] => {
                let v = u16::from_ne_bytes([*a, *b]);
                ((u32::from(v) * 255 + 32_767) / 65_535) as u8
            }
            [a, b, c, d] => {
                let v = f32::from_ne_bytes([*a, *b, *c, *d]);
                (v.clamp(0.0, 1.0) * 255.0).round() as u8
            }
            _ => 0,
        }
    };
    let mut out = Vec::with_capacity(texels * 4);
    for texel in pixels.chunks_exact(channels * bytes) {
        let mut c = texel.chunks_exact(bytes).map(value);
        let first = c.next().unwrap_or(0);
        let rgba = match channels {
            1 => [first, first, first, 255],
            2 => [first, first, first, c.next().unwrap_or(255)],
            3 => [first, c.next().unwrap_or(0), c.next().unwrap_or(0), 255],
            _ => [
                first,
                c.next().unwrap_or(0),
                c.next().unwrap_or(0),
                c.next().unwrap_or(255),
            ],
        };
        out.extend_from_slice(&rgba);
    }
    Ok(ImageRgba8 {
        width,
        height,
        pixels: out,
    })
}

/// Number of mip levels of a full chain down to 1 x 1: floor(log2(max side)) + 1.
pub(crate) fn mip_level_count(width: u32, height: u32) -> u32 {
    32 - width.max(height).max(1).leading_zeros()
}

/// Size of mip `level` of a `width` x `height` image: each side halved per level
/// (rounded down), never below 1.
pub(crate) fn mip_size(width: u32, height: u32, level: u32) -> (u32, u32) {
    let shrink = |side: u32| side.checked_shr(level).unwrap_or(0).max(1);
    (shrink(width), shrink(height))
}

/// Builds the full mip chain, level 0 first (a copy of `base`).
///
/// Each level is a 2 x 2 box filter of the level above. Colour channels are decoded
/// from sRGB to linear, averaged, and encoded back to sRGB; alpha is averaged
/// directly. On a side of odd length the last row or column is left out of the
/// next level (2 x 2 blocks only); a side of length 1 reuses its texel (clamp), so
/// non-power-of-two and non-square images work.
pub fn mip_chain(base: &ImageRgba8) -> Vec<ImageRgba8> {
    let levels = mip_level_count(base.width, base.height);
    let mut chain = Vec::with_capacity(levels as usize);
    chain.push(base.clone());
    for level in 1..levels {
        let previous = &chain[chain.len() - 1];
        let next = downsample(previous, mip_size(base.width, base.height, level));
        chain.push(next);
    }
    chain
}

fn downsample(src: &ImageRgba8, (width, height): (u32, u32)) -> ImageRgba8 {
    let texel = |x: u32, y: u32| -> &[u8] {
        let x = x.min(src.width - 1) as usize;
        let y = y.min(src.height - 1) as usize;
        let i = (y * src.width as usize + x) * 4;
        &src.pixels[i..i + 4]
    };
    let mut pixels = Vec::with_capacity(width as usize * height as usize * 4);
    for y in 0..height {
        for x in 0..width {
            let taps = [
                texel(2 * x, 2 * y),
                texel(2 * x + 1, 2 * y),
                texel(2 * x, 2 * y + 1),
                texel(2 * x + 1, 2 * y + 1),
            ];
            for channel in 0..3 {
                let sum: f32 = taps.iter().map(|t| srgb_to_linear(t[channel])).sum();
                pixels.push(linear_to_srgb(sum / 4.0));
            }
            let alpha: u32 = taps.iter().map(|t| u32::from(t[3])).sum();
            pixels.push(((alpha + 2) / 4) as u8);
        }
    }
    ImageRgba8 {
        width,
        height,
        pixels,
    }
}

/// sRGB-encoded 8-bit value to linear [0, 1] (IEC 61966-2-1).
pub(crate) fn srgb_to_linear(value: u8) -> f32 {
    let c = f32::from(value) / 255.0;
    if c <= 0.040_45 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Linear [0, 1] to sRGB-encoded 8-bit value (IEC 61966-2-1), rounded.
pub(crate) fn linear_to_srgb(value: f32) -> u8 {
    let c = value.clamp(0.0, 1.0);
    let s = if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_8_bit_formats() {
        let grey = to_rgba8(PixelFormat::R8, 2, 1, &[10, 200]).expect("valid");
        assert_eq!(grey.pixels, [10, 10, 10, 255, 200, 200, 200, 255]);
        let grey_alpha = to_rgba8(PixelFormat::R8G8, 1, 1, &[7, 99]).expect("valid");
        assert_eq!(grey_alpha.pixels, [7, 7, 7, 99]);
        let rgb = to_rgba8(PixelFormat::R8G8B8, 1, 2, &[1, 2, 3, 4, 5, 6]).expect("valid");
        assert_eq!(rgb.pixels, [1, 2, 3, 255, 4, 5, 6, 255]);
        let rgba = to_rgba8(PixelFormat::R8G8B8A8, 1, 1, &[9, 8, 7, 6]).expect("valid");
        assert_eq!(rgba.pixels, [9, 8, 7, 6]);
        assert_eq!((rgba.width, rgba.height), (1, 1));
    }

    #[test]
    fn converts_16_bit_and_float_formats() {
        let mut bytes = Vec::new();
        for v in [0_u16, 65_535, 32_896, 65_535] {
            bytes.extend_from_slice(&v.to_ne_bytes());
        }
        let rgba = to_rgba8(PixelFormat::R16G16B16A16, 1, 1, &bytes).expect("valid");
        assert_eq!(rgba.pixels, [0, 255, 128, 255]);
        let mut floats = Vec::new();
        for v in [0.5_f32, -1.0, 2.0] {
            floats.extend_from_slice(&v.to_ne_bytes());
        }
        let rgb = to_rgba8(PixelFormat::R32G32B32Float, 1, 1, &floats).expect("valid");
        assert_eq!(rgb.pixels, [128, 0, 255, 255]);
    }

    #[test]
    fn rejects_wrong_sizes() {
        assert!(to_rgba8(PixelFormat::R8G8B8, 2, 2, &[0; 11]).is_err());
        assert!(to_rgba8(PixelFormat::R8G8B8A8, 0, 1, &[]).is_err());
    }

    #[test]
    fn mip_sizes_and_counts() {
        assert_eq!(mip_level_count(512, 512), 10);
        assert_eq!(mip_level_count(1, 1), 1);
        assert_eq!(mip_level_count(640, 3), 10);
        assert_eq!(mip_size(512, 512, 9), (1, 1));
        assert_eq!(mip_size(640, 3, 1), (320, 1));
        assert_eq!(mip_size(640, 3, 9), (1, 1));
        let chain = mip_chain(&ImageRgba8 {
            width: 5,
            height: 3,
            pixels: vec![100; 5 * 3 * 4],
        });
        let sizes: Vec<_> = chain.iter().map(|m| (m.width, m.height)).collect();
        assert_eq!(sizes, [(5, 3), (2, 1), (1, 1)]);
        for level in &chain {
            assert_eq!(
                level.pixels.len(),
                (level.width * level.height * 4) as usize
            );
            // A flat image stays flat at every level.
            assert!(level.pixels.iter().all(|&p| p == 100));
        }
    }

    #[test]
    fn averaging_is_done_in_linear_space() {
        // Black and white texels average to 50 % linear grey, which is sRGB 188, not
        // the naive 128; alpha averages linearly.
        let image = ImageRgba8 {
            width: 2,
            height: 2,
            pixels: vec![
                0, 0, 0, 0, 255, 255, 255, 255, 0, 0, 0, 0, 255, 255, 255, 255,
            ],
        };
        let chain = mip_chain(&image);
        assert_eq!(chain.len(), 2);
        assert_eq!(chain[1].pixels, [188, 188, 188, 128]);
    }

    #[test]
    fn srgb_round_trip() {
        for v in 0..=255_u8 {
            assert_eq!(linear_to_srgb(srgb_to_linear(v)), v);
        }
    }
}
