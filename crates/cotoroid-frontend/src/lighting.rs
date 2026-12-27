// SPDX-License-Identifier: GPL-3.0-or-later

//! Decoding of the area's lighting settings for GDScript (ADR-0039). The core
//! reports the ARE's colour words as stored; this turns them into colour
//! components and metres. No policy: `scripts/area_lighting.gd` decides how
//! they are drawn.

/// The red, green and blue components (0 to 1) of an ARE colour word, which
/// stores red in the low byte (`0x00BBGGRR`; reone `gff.h`).
#[must_use]
pub fn decode_colour(word: u32) -> [f32; 3] {
    let [r, g, b, _] = word.to_le_bytes();
    [r, g, b].map(|c| f32::from(c) / 255.0)
}

/// Millimetres to metres.
#[must_use]
pub fn mm_to_m(mm: i32) -> f32 {
    // Fog distances fit an f32 to well under a millimetre.
    #[allow(clippy::cast_precision_loss)]
    let m = mm as f32 / 1000.0;
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn red_is_the_low_byte() {
        assert_eq!(decode_colour(0x0000_00FF), [1.0, 0.0, 0.0]);
        assert_eq!(decode_colour(0x0000_FF00), [0.0, 1.0, 0.0]);
        assert_eq!(decode_colour(0x00FF_0000), [0.0, 0.0, 1.0]);
        // The top byte is ignored.
        assert_eq!(decode_colour(0xFF00_0000), [0.0, 0.0, 0.0]);
        let [r, g, b] = decode_colour(0x0040_8020);
        assert!((r - 32.0 / 255.0).abs() < 1e-6);
        assert!((g - 128.0 / 255.0).abs() < 1e-6);
        assert!((b - 64.0 / 255.0).abs() < 1e-6);
    }

    #[test]
    fn millimetres_become_metres() {
        assert!((mm_to_m(40_000) - 40.0).abs() < 1e-6);
        assert!((mm_to_m(-1_500) + 1.5).abs() < 1e-6);
        assert_eq!(mm_to_m(0), 0.0);
    }
}
