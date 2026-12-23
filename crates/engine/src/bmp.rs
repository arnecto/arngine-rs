//! Writes a picture as an uncompressed 24-bit BMP file (`--screenshot`).

/// Encodes `rgb`, three bytes a pixel, rows from the top, as a BMP file. `None` when
/// `rgb` does not hold `width * height` pixels or the file would not fit its 32-bit sizes.
pub(crate) fn encode(width: u32, height: u32, rgb: &[u8]) -> Option<Vec<u8>> {
    const HEADERS: u32 = 14 + 40;
    let row = width.checked_mul(3)?;
    // Every row of the file is padded to four bytes.
    let stride = row.checked_next_multiple_of(4)?;
    let pixels = stride.checked_mul(height)?;
    let size = pixels.checked_add(HEADERS)?;
    if width == 0 || height == 0 || rgb.len() as u64 != u64::from(row) * u64::from(height) {
        return None;
    }
    let mut out = Vec::with_capacity(size as usize);
    out.extend_from_slice(b"BM");
    // File size, reserved, offset of the pixels; then the info header: its size, width,
    // height (positive: rows from the bottom).
    for value in [size, 0, HEADERS, 40, width, height] {
        out.extend_from_slice(&value.to_le_bytes());
    }
    out.extend_from_slice(&1_u16.to_le_bytes()); // planes
    out.extend_from_slice(&24_u16.to_le_bytes()); // bits a pixel
    // No compression, pixel bytes, 72 dpi both ways, no palette.
    for value in [0, pixels, 2835, 2835, 0, 0] {
        out.extend_from_slice(&u32::to_le_bytes(value));
    }
    for line in rgb.chunks_exact(row as usize).rev() {
        for &[r, g, b] in line.as_chunks::<3>().0 {
            out.extend_from_slice(&[b, g, r]);
        }
        out.resize(out.len() + (stride - row) as usize, 0);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_go_bottom_up_as_bgr_padded_to_four_bytes() {
        // 1 x 2: red above blue.
        let file = encode(1, 2, &[255, 0, 0, 0, 0, 255]).expect("valid");
        assert_eq!(&file[..2], b"BM");
        let at = |i: usize| u32::from_le_bytes([file[i], file[i + 1], file[i + 2], file[i + 3]]);
        assert_eq!((at(2), at(10), at(18), at(22)), (62, 54, 1, 2));
        assert_eq!(file.len(), 62);
        assert_eq!(&file[54..], [255, 0, 0, 0, 0, 0, 255, 0]);
    }

    #[test]
    fn a_wrong_length_is_refused() {
        assert_eq!(encode(2, 2, &[0; 11]), None);
        assert_eq!(encode(0, 0, &[]), None);
    }
}
