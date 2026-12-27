// SPDX-License-Identifier: GPL-3.0-or-later
//! Pictures that are worked out here: which way a surface faces from how high it is, and the waves of water.

use siloxide::asset::{ImageData, ImageError, ImageFormat, ImageShape};

/// The heights in the files differ little from pixel to pixel. This makes slopes of them that can be seen.
const GAIN: f32 = 6.0;
const WAVES: usize = 256;
const WAVE_GAIN: f32 = 5.0;

/// Which way each place faces, from how high it is. The picture goes on at its other side. `alpha` is kept as it is.
fn facing(width: usize, height: usize, heights: &[f32], scale: f32, alpha: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(heights.len() * 4);
    for y in 0..height {
        for x in 0..width {
            let here = heights[y * width + x];
            let right = heights[y * width + (x + 1) % width];
            let below = heights[(y + 1) % height * width + x];
            let (a, b) = ((right - here) * scale, (here - below) * scale);
            let length = (a * a + b * b + 1.0).sqrt();
            let stored = |value: f32| ((value / length * 0.5 + 0.5) * 255.0).round() as u8;
            let own = alpha.get(y * width + x).copied().unwrap_or(255);
            out.extend([stored(-a), stored(-b), stored(1.0), own]);
        }
    }
    out
}

/// A picture of which way a surface faces from one of how high it is. `pixels` are red, green, blue and alpha.
pub fn from_heights(
    [width, height]: [u32; 2],
    pixels: &[u8],
    scale: f32,
) -> Result<ImageData, ImageError> {
    let heights = pixels
        .iter()
        .step_by(4)
        .map(|pixel| f32::from(*pixel) / 255.0);
    let heights: Vec<f32> = heights.collect();
    let scale = scale.max(0.05) * GAIN;
    let pixels = facing(width as usize, height as usize, &heights, scale, &[]);
    picture(width, height, pixels)
}

fn picture(width: u32, height: u32, pixels: Vec<u8>) -> Result<ImageData, ImageError> {
    let image = ImageData::new(
        width,
        height,
        ImageShape::Flat,
        ImageFormat::Rgba8,
        1,
        pixels,
    )?;
    image.with_srgb(false).with_mips()
}

/// A number from 0 to 1 for a place in a grid.
fn chance(x: usize, y: usize, seed: u32) -> f32 {
    let mut value = (x as u32).wrapping_mul(374_761_393) ^ (y as u32).wrapping_mul(668_265_263);
    value = (value ^ seed).wrapping_mul(1_274_126_177);
    value = (value ^ (value >> 13)).wrapping_mul(1_103_515_245);
    ((value ^ (value >> 16)) & 0xffff) as f32 / 65535.0
}

/// Smooth noise with `cells` hills across, which goes on at the other side of the picture.
fn noise(x: f32, y: f32, cells: usize, seed: u32) -> f32 {
    let (x, y) = (x * cells as f32, y * cells as f32);
    let (column, row) = (x as usize, y as usize);
    let smooth = |part: f32| part * part * part * (part * (part * 6.0 - 15.0) + 10.0);
    let (across, down) = (smooth(x.fract()), smooth(y.fract()));
    let slope = |right: usize, below: usize| {
        let (turn_x, turn_y) = ((column + right) % cells, (row + below) % cells);
        let (sin, cos) = (chance(turn_x, turn_y, seed) * std::f32::consts::TAU).sin_cos();
        cos * (x.fract() - right as f32) + sin * (y.fract() - below as f32)
    };
    let mix = |a: f32, b: f32, share: f32| a + (b - a) * share;
    let top = mix(slope(0, 0), slope(1, 0), across);
    let bottom = mix(slope(0, 1), slope(1, 1), across);
    mix(top, bottom, down) * 0.7 + 0.5
}

/// How near the closest of the points strewn over the picture is, from 0 to 1.
fn cells(x: f32, y: f32, cells: usize, seed: u32) -> f32 {
    let (x, y) = (x * cells as f32, y * cells as f32);
    let (column, row) = (x as usize, y as usize);
    let around = (0..9).map(|index| {
        let (cx, cy) = (index % 3, index / 3);
        let place = |at: usize, step: usize| (at + cells + step - 1) % cells;
        let (px, py) = (place(column, cx), place(row, cy));
        let dx = cx as f32 - 1.0 + chance(px, py, seed) - x.fract();
        let dy = cy as f32 - 1.0 + chance(px, py, seed ^ 0x5bd1) - y.fract();
        dx.hypot(dy)
    });
    around.fold(1.0, f32::min)
}

/// One of the two pictures of waves. The alpha of the first has noise for the foam.
pub fn waves(is_second: bool) -> Result<ImageData, ImageError> {
    let (first_cells, seed) = if is_second { (14, 2278) } else { (9, 1301) };
    let places = (0..WAVES * WAVES).map(|index| {
        let at = |place: usize| place as f32 / WAVES as f32;
        (at(index % WAVES), at(index / WAVES))
    });
    let heights = places.clone().map(|(x, y)| {
        let layers = (0..4_u32).map(|layer| {
            let strength = 0.5_f32.powi(layer as i32);
            (noise(x, y, first_cells << layer, seed + layer) - 0.5) * strength
        });
        layers.sum::<f32>() / 1.875 + 0.5
    });
    let heights: Vec<f32> = heights.collect();
    let foam: Vec<u8> = if is_second {
        Vec::new()
    } else {
        places
            .map(|(x, y)| (cells(x, y, 8, 77) * 255.0) as u8)
            .collect()
    };
    let pixels = facing(WAVES, WAVES, &heights, WAVE_GAIN, &foam);
    picture(WAVES as u32, WAVES as u32, pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slope_faces_away_from_its_top() {
        // Higher to the right.
        let pixels: Vec<u8> = (0..16)
            .flat_map(|at| [(at % 4 * 40) as u8, 0, 0, 255])
            .collect();
        let made = from_heights([4, 4], &pixels, 1.0);
        let Ok(made) = made else { panic!("no picture") };
        let first = &made.bytes()[..4];
        assert!(first[0] < 100, "it faces left: {first:?}");
        assert!(
            first[1].abs_diff(128) <= 1,
            "and neither up nor down: {first:?}"
        );
        assert!(first[2] > 128);
    }

    #[test]
    fn waves_go_on_at_the_other_side() {
        for index in 0..20 {
            let y = index as f32 / 20.0;
            assert!((noise(0.0, y, 9, 1) - noise(0.9999, y, 9, 1)).abs() < 0.02);
        }
        assert!(waves(false).is_ok());
    }
}
