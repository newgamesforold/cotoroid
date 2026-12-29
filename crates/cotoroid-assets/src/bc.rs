// SPDX-License-Identifier: GPL-3.0-or-later

//! Block-compression helpers for the texture converter (converter version 19).
//!
//! * a **lossless vertical flip** of BC1 and BC3 (DXT1 and DXT5) levels: TPC
//!   files store the bottom row first, DDS and glTF want the top row first.
//!   Flipping reverses the block rows and the four pixel rows inside every
//!   block, which only moves bits (BC1: the four index bytes; BC3: also the
//!   four 12-bit rows of the 48-bit alpha index field);
//! * edge-replicating **padding** to a multiple of four;
//! * the **2x2 box average** used to build mip chains, on stored (gamma)
//!   values with integer arithmetic;
//! * thin **encoder wrappers** over `block_compression`. On the CPU, large
//!   levels are encoded in parallel strips of block rows; the output is
//!   deterministic and the same as one single-threaded call. With the `gpu`
//!   feature a [`BlockEncoder`] can send BC7 levels to the graphics card
//!   instead (ADR-0004 section 39); its bytes may differ slightly from the
//!   CPU's, at the same quality.

use block_compression::encode::compress_rgba8;
use block_compression::{BC7Settings, CompressionVariant};
use rayon::prelude::*;
use std::sync::Arc;

/// A block-compressed format this module can flip and encode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockFormat {
    /// BC1 (DXT1), 8 bytes per block.
    Bc1,
    /// BC3 (DXT5), 16 bytes per block.
    Bc3,
}

impl BlockFormat {
    /// Bytes per 4x4 block.
    #[must_use]
    pub fn block_bytes(self) -> usize {
        match self {
            Self::Bc1 => 8,
            Self::Bc3 => 16,
        }
    }
}

/// Number of 4x4 blocks across and down a level of `width` x `height`.
#[must_use]
pub fn block_dims(width: u32, height: u32) -> (usize, usize) {
    (width.div_ceil(4) as usize, height.div_ceil(4) as usize)
}

/// Whether a level of this height can be flipped without decoding: a height
/// below four flips the valid rows inside the single block row, any other
/// height must be a multiple of four.
#[must_use]
pub fn flippable(height: u32) -> bool {
    height < 4 || height.is_multiple_of(4)
}

/// Reverses the 4 rows of the colour index bytes of a BC1 colour half (the
/// last four bytes), mapping row `r` to `rows - 1 - r` for the first `rows`
/// rows; rows beyond that are left alone.
fn flip_color_rows(color: &mut [u8], rows: usize) {
    let idx = &mut color[4..8];
    idx[..rows].reverse();
}

/// The same for the BC3 alpha index field (bytes 2..8 of the block, 12 bits a
/// row, little endian).
fn flip_alpha_rows(alpha: &mut [u8], rows: usize) {
    let mut bits = 0_u64;
    for (i, b) in alpha[2..8].iter().enumerate() {
        bits |= u64::from(*b) << (8 * i);
    }
    let row = |r: usize| (bits >> (12 * r)) & 0xFFF;
    let mut out = bits;
    for r in 0..rows {
        let src = row(rows - 1 - r);
        out = (out & !(0xFFF_u64 << (12 * r))) | (src << (12 * r));
    }
    for (i, b) in alpha[2..8].iter_mut().enumerate() {
        *b = (out >> (8 * i)) as u8;
    }
}

/// Flips one level of BC1 or BC3 data vertically, losslessly. `None` when the
/// level cannot be flipped without decoding (see [`flippable`]) or `data` is
/// shorter than the level needs. Extra trailing bytes are dropped.
#[must_use]
pub fn flip_level(format: BlockFormat, data: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    if !flippable(height) || width == 0 || height == 0 {
        return None;
    }
    let (bx, by) = block_dims(width, height);
    let bb = format.block_bytes();
    let total = bx.checked_mul(by)?.checked_mul(bb)?;
    let data = data.get(..total)?;
    let rows = (height as usize).min(4);
    let mut out = Vec::with_capacity(total);
    for row in (0..by).rev() {
        out.extend_from_slice(&data[row * bx * bb..(row + 1) * bx * bb]);
    }
    for block in out.chunks_exact_mut(bb) {
        match format {
            BlockFormat::Bc1 => flip_color_rows(block, rows),
            BlockFormat::Bc3 => {
                flip_alpha_rows(block, rows);
                flip_color_rows(&mut block[8..], rows);
            }
        }
    }
    Some(out)
}

/// Pads RGBA8 pixels to a multiple of four in both directions by replicating
/// the last column and row. Returns the padded size and pixels.
#[must_use]
pub fn pad_to_4(rgba: &[u8], width: u32, height: u32) -> (u32, u32, Vec<u8>) {
    let (w, h) = (width as usize, height as usize);
    let (pw, ph) = (w.div_ceil(4) * 4, h.div_ceil(4) * 4);
    if (pw, ph) == (w, h) {
        return (width, height, rgba.to_vec());
    }
    let mut out = Vec::with_capacity(pw * ph * 4);
    for y in 0..ph {
        let sy = y.min(h - 1);
        let row = &rgba[sy * w * 4..(sy + 1) * w * 4];
        out.extend_from_slice(row);
        let last = &row[(w - 1) * 4..w * 4];
        for _ in w..pw {
            out.extend_from_slice(last);
        }
    }
    (pw as u32, ph as u32, out)
}

/// The next mip level: each pixel is the rounded integer average of a 2x2
/// block of the level above (an edge pixel is repeated when a dimension is
/// odd or 1). Returns the new size and pixels.
#[must_use]
pub fn box_mip(rgba: &[u8], width: u32, height: u32) -> (u32, u32, Vec<u8>) {
    let (w, h) = (width as usize, height as usize);
    let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
    let mut out = Vec::with_capacity(nw * nh * 4);
    for y in 0..nh {
        let (y0, y1) = ((2 * y).min(h - 1), (2 * y + 1).min(h - 1));
        for x in 0..nw {
            let (x0, x1) = ((2 * x).min(w - 1), (2 * x + 1).min(w - 1));
            for c in 0..4 {
                let sum = u32::from(rgba[(y0 * w + x0) * 4 + c])
                    + u32::from(rgba[(y0 * w + x1) * 4 + c])
                    + u32::from(rgba[(y1 * w + x0) * 4 + c])
                    + u32::from(rgba[(y1 * w + x1) * 4 + c]);
                out.push(((sum + 2) / 4) as u8);
            }
        }
    }
    (nw as u32, nh as u32, out)
}

/// Whether every pixel is opaque.
#[must_use]
pub fn all_opaque(rgba: &[u8]) -> bool {
    rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255)
}

/// Alpha at or below this is see-through: half opaque or less.
pub const SEE_THROUGH_ALPHA: u8 = 128;

/// The share of see-through texels, in percent, from which an alpha channel is
/// an opacity (see [`alpha_is_opacity`]).
pub const SEE_THROUGH_PERCENT: u64 = 2;

/// Whether the alpha of these pixels is an opacity a mesh should be blended
/// by: at least [`SEE_THROUGH_PERCENT`] percent of them are at or below
/// [`SEE_THROUGH_ALPHA`] (converter version 25, ADR-0004 section 35).
///
/// An alpha channel that stays near 255 is noise, not a design: upscaled
/// textures carry one (most texels at 240 to 254) where the original had no
/// alpha at all. Blended, such a surface looks opaque in the original, which
/// writes depth for it; here it would leave the opaque pass, write depth only
/// where alpha is 99% or more, and sort per object. Measured over the 417
/// blended textures of the modded cache: the noisy ones
/// have at most 1.5% of texels below half, the see-through ones at least 3.5%.
#[must_use]
pub fn alpha_is_opacity(rgba: &[u8]) -> bool {
    let pixels = rgba.as_chunks::<4>().0;
    let see_through = pixels.iter().filter(|p| p[3] <= SEE_THROUGH_ALPHA).count() as u64;
    see_through > 0 && see_through * 100 >= pixels.len() as u64 * SEE_THROUGH_PERCENT
}

/// The BC7 preset of a level: `fast` below [`BC7_LARGE_LEVEL_PIXELS`], the
/// large-level preset `large` from it on (converter v28,
/// measured). `fast`, timed on a smooth 4096x4096
/// image (dev profile with optimised dependencies, one thread): opaque 26 s,
/// alpha 45 s, PSNR 53 dB; `basic` would take about 58 s and 86 s for 0.1 dB
/// more. The large levels are the top one or two of the high-resolution mod
/// textures, which were 94% of a modded build's texture time. The alpha preset
/// is used when the texture has any alpha below 255.
fn bc7_settings(alpha: bool, pixels: u64, large: Bc7Large) -> BC7Settings {
    let quick = pixels >= BC7_LARGE_LEVEL_PIXELS && large == Bc7Large::UltraFast;
    match (alpha, quick) {
        (true, false) => BC7Settings::alpha_fast(),
        (false, false) => BC7Settings::opaque_fast(),
        (true, true) => BC7Settings::alpha_ultrafast(),
        (false, true) => BC7Settings::opaque_ultra_fast(),
    }
}

/// The BC7 preset of levels of [`BC7_LARGE_LEVEL_PIXELS`] or more.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Bc7Large {
    /// `ultra_fast` (converter v28): what the CPU can afford.
    #[default]
    UltraFast,
    /// `fast`, as for smaller levels: chosen when a GPU encodes it quicker
    /// than the CPU encodes `ultra_fast` (ADR-0004 section 39).
    Fast,
}

impl Bc7Large {
    /// Every preset, the better one first.
    pub const ALL: [Self; 2] = [Self::Fast, Self::UltraFast];

    /// The preset's name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::UltraFast => "ultra_fast",
            Self::Fast => "fast",
        }
    }

    /// What the texture-store key adds for this preset: nothing for the
    /// default, so keys made before section 39 stay valid.
    #[must_use]
    pub fn key_label(self) -> &'static str {
        match self {
            Self::UltraFast => "",
            Self::Fast => "fast",
        }
    }
}

/// The graphics-card encoder, or an uninhabited stand-in without the `gpu`
/// feature.
#[cfg(feature = "gpu")]
pub use crate::bc_gpu::GpuBc7;

/// Stand-in for the GPU encoder when the crate is built without `gpu`.
#[cfg(not(feature = "gpu"))]
#[derive(Debug)]
pub enum GpuBc7 {}

/// BC7 levels of at least this many pixels (256x256) go to the GPU when one is
/// in use; smaller ones cost less on the CPU than a GPU round trip.
pub const GPU_MIN_PIXELS: u64 = 256 * 256;

/// Where BC7 levels are encoded and with which large-level preset. The
/// default is the CPU with `ultra_fast`, the behaviour of converter v28.
#[derive(Clone, Default)]
pub struct BlockEncoder {
    gpu: Option<Arc<GpuBc7>>,
    large: Bc7Large,
}

impl std::fmt::Debug for BlockEncoder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BlockEncoder")
            .field("gpu", &self.gpu.is_some())
            .field("large", &self.large)
            .finish()
    }
}

impl PartialEq for BlockEncoder {
    fn eq(&self, other: &Self) -> bool {
        self.large == other.large && self.gpu.is_some() == other.gpu.is_some()
    }
}

impl Eq for BlockEncoder {}

impl BlockEncoder {
    /// The CPU with the large-level preset `large`.
    #[must_use]
    pub fn cpu(large: Bc7Large) -> Self {
        Self { gpu: None, large }
    }

    /// `gpu` for BC7 levels of [`GPU_MIN_PIXELS`] or more, with `large`.
    #[must_use]
    pub fn with_gpu(gpu: Arc<GpuBc7>, large: Bc7Large) -> Self {
        Self {
            gpu: Some(gpu),
            large,
        }
    }

    /// The large-level preset; part of the texture-store key.
    #[must_use]
    pub fn large(&self) -> Bc7Large {
        self.large
    }

    /// Whether a GPU is attached (it may have failed since).
    #[must_use]
    pub fn has_gpu(&self) -> bool {
        self.gpu.is_some()
    }

    /// Whether the attached GPU failed; the CPU encodes from then on, with
    /// the same presets.
    #[must_use]
    pub fn gpu_failed(&self) -> bool {
        #[cfg(feature = "gpu")]
        {
            self.gpu.as_ref().is_some_and(|g| g.failed())
        }
        #[cfg(not(feature = "gpu"))]
        {
            false
        }
    }

    /// [`encode_level`] with this encoder.
    #[must_use]
    pub fn encode_level(&self, encoder: Encoder, rgba: &[u8], width: u32, height: u32) -> Vec<u8> {
        let (pw, ph, padded) = pad_to_4(rgba, width, height);
        let pixels = u64::from(width) * u64::from(height);
        let variant = match encoder {
            Encoder::Bc1 => CompressionVariant::BC1,
            Encoder::Bc3 => CompressionVariant::BC3,
            Encoder::Bc7 { alpha } => {
                let settings = bc7_settings(alpha, pixels, self.large);
                #[cfg(feature = "gpu")]
                if let Some(gpu) = &self.gpu
                    && u64::from(pw) * u64::from(ph) >= GPU_MIN_PIXELS
                    && !gpu.failed()
                    && let Ok(blocks) = gpu.encode(settings, &padded, pw, ph)
                {
                    return blocks;
                }
                CompressionVariant::BC7(settings)
            }
        };
        encode_padded_cpu(variant, &padded, pw, ph)
    }
}

/// What [`choose_encoder`] decides from. A time not measured is infinite.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Calibration {
    /// Seconds the CPU takes to encode the test image at `ultra_fast` on
    /// every core.
    pub cpu_ultra_fast: f64,
    /// Seconds the GPU takes at `fast`.
    pub gpu_fast: f64,
    /// Seconds the GPU takes at `ultra_fast`.
    pub gpu_ultra_fast: f64,
    /// The GPU's `ultra_fast` result decodes as close to the source as the
    /// CPU's, less a small margin.
    pub gpu_output_ok: bool,
}

/// Where a build encodes BC7 (ADR-0004 section 39).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EncoderChoice {
    /// The CPU, `ultra_fast` for large levels.
    Cpu,
    /// The GPU with this large-level preset.
    Gpu(Bc7Large),
}

/// Picks the encoder: the GPU at `fast` when that is no slower than the CPU at
/// `ultra_fast` (better quality, no lost time; the GPU runs beside the CPU
/// threads, which keep decoding and mipping), else the GPU at `ultra_fast`
/// when that is at least twice as quick as the CPU, else the CPU. A GPU whose
/// output looks wrong is never used.
#[must_use]
pub fn choose_encoder(c: &Calibration) -> EncoderChoice {
    if !c.gpu_output_ok || c.gpu_fast.is_nan() || !c.gpu_ultra_fast.is_finite() {
        EncoderChoice::Cpu
    } else if c.gpu_fast <= c.cpu_ultra_fast {
        EncoderChoice::Gpu(Bc7Large::Fast)
    } else if c.gpu_ultra_fast * 2.0 <= c.cpu_ultra_fast {
        EncoderChoice::Gpu(Bc7Large::UltraFast)
    } else {
        EncoderChoice::Cpu
    }
}

/// Levels of at least this many pixels (1024x1024) use the large-level preset.
pub const BC7_LARGE_LEVEL_PIXELS: u64 = 1024 * 1024;

/// Which block encoder [`encode_level`] runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoder {
    /// BC1.
    Bc1,
    /// BC3.
    Bc3,
    /// BC7; the flag says the texture has alpha.
    Bc7 {
        /// Use the alpha preset.
        alpha: bool,
    },
}

/// Encodes a top-row-first RGBA8 level of any size (padded by edge
/// replication to a multiple of four first) on the CPU with the default
/// presets. Output rows are top first.
#[must_use]
pub fn encode_level(encoder: Encoder, rgba: &[u8], width: u32, height: u32) -> Vec<u8> {
    BlockEncoder::default().encode_level(encoder, rgba, width, height)
}

/// Encodes padded pixels on the CPU.
pub(crate) fn encode_padded_cpu(
    variant: CompressionVariant,
    padded: &[u8],
    pw: u32,
    ph: u32,
) -> Vec<u8> {
    let mut blocks = vec![0_u8; variant.blocks_byte_size(pw, ph)];
    // Every 4x4 block is encoded on its own, so a large level is cut into
    // strips of block rows and encoded on all cores; the bytes are the same as
    // one call. Without this the last 4K textures of a build ran one per core
    // for half a minute each while the other cores sat idle.
    let block_row_bytes = variant.blocks_byte_size(pw, 4);
    let strip_rows = STRIP_BLOCK_ROWS as usize;
    let strip_bytes = block_row_bytes * strip_rows;
    if u64::from(pw) * u64::from(ph) <= STRIP_MIN_PIXELS || block_row_bytes == 0 {
        compress_rgba8(variant, padded, &mut blocks, pw, ph, pw * 4);
        return blocks;
    }
    blocks
        .par_chunks_mut(strip_bytes)
        .enumerate()
        .for_each(|(i, out)| {
            let rows = out.len() / block_row_bytes * 4;
            let y0 = i * strip_rows * 4;
            let start = y0 * pw as usize * 4;
            let src = &padded[start..start + rows * pw as usize * 4];
            compress_rgba8(variant, src, out, pw, rows as u32, pw * 4);
        });
    blocks
}

/// Block rows per parallel strip in [`encode_level`] (64 pixel rows).
const STRIP_BLOCK_ROWS: u32 = 16;

/// Levels up to this many pixels are encoded in one call (strips cost more
/// than they save on small images).
const STRIP_MIN_PIXELS: u64 = 256 * 256;

/// Decodes a level of BC1, BC3 or BC7 produced by this crate back to RGBA8
/// (used by tests and the round-trip checks). `width` and `height` are the
/// level's real size; the blocks cover the padded size.
#[must_use]
pub fn decode_level(encoder: Encoder, blocks: &[u8], width: u32, height: u32) -> Vec<u8> {
    let (pw, ph) = (width.div_ceil(4) * 4, height.div_ceil(4) * 4);
    // The preset only steers the encoder's search; any BC7 block decodes alike.
    let variant = match encoder {
        Encoder::Bc1 => CompressionVariant::BC1,
        Encoder::Bc3 => CompressionVariant::BC3,
        Encoder::Bc7 { alpha } => {
            CompressionVariant::BC7(bc7_settings(alpha, 0, Bc7Large::UltraFast))
        }
    };
    if blocks.len() != variant.blocks_byte_size(pw, ph) {
        return Vec::new();
    }
    let mut padded = vec![0_u8; pw as usize * ph as usize * 4];
    block_compression::decode::decompress_blocks_as_rgba8(variant, pw, ph, blocks, &mut padded);
    let mut out = Vec::with_capacity(width as usize * height as usize * 4);
    for y in 0..height as usize {
        out.extend_from_slice(&padded[y * pw as usize * 4..(y * pw as usize + width as usize) * 4]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flipping_twice_is_the_identity() {
        for format in [BlockFormat::Bc1, BlockFormat::Bc3] {
            let bb = format.block_bytes();
            for (w, h) in [
                (4, 4),
                (8, 8),
                (12, 4),
                (4, 12),
                (1, 1),
                (2, 2),
                (8, 1),
                (4, 3),
                (1, 2),
            ] {
                let (bx, by) = block_dims(w, h);
                let data: Vec<u8> = (0..bx * by * bb).map(|i| (i * 37 + 11) as u8).collect();
                let once = flip_level(format, &data, w, h).unwrap();
                let twice = flip_level(format, &once, w, h).unwrap();
                // Rows past a short height are never moved, so a double flip is exact.
                assert_eq!(twice, data, "{format:?} {w}x{h}");
            }
        }
    }

    #[test]
    fn heights_that_are_not_multiples_of_four_are_refused() {
        assert!(flip_level(BlockFormat::Bc1, &[0; 64], 4, 5).is_none());
        assert!(flip_level(BlockFormat::Bc1, &[0; 64], 4, 10).is_none());
        assert!(
            flip_level(BlockFormat::Bc1, &[0; 4], 4, 4).is_none(),
            "short data"
        );
        assert!(flippable(1) && flippable(3) && flippable(4) && flippable(8) && !flippable(6));
    }

    #[test]
    fn padding_replicates_the_edge() {
        let rgba: Vec<u8> = (0..2 * 3 * 4).map(|i| i as u8).collect();
        let (pw, ph, p) = pad_to_4(&rgba, 2, 3);
        assert_eq!((pw, ph), (4, 4));
        assert_eq!(&p[0..8], &rgba[0..8]);
        assert_eq!(&p[8..12], &rgba[4..8], "column replicated");
        assert_eq!(&p[12 * 4..13 * 4], &p[8 * 4..9 * 4], "row replicated");
        let (w, h, same) = pad_to_4(&rgba[..16], 2, 2);
        assert_eq!((w, h), (4, 4));
        assert_eq!(same.len(), 64);
    }

    #[test]
    fn box_mip_averages_and_handles_odd_sizes() {
        let rgba = [
            0, 0, 0, 255, 10, 20, 30, 255, 20, 40, 60, 255, 30, 60, 90, 255,
        ];
        let (w, h, m) = box_mip(&rgba, 2, 2);
        assert_eq!((w, h), (1, 1));
        assert_eq!(m, [15, 30, 45, 255]);
        let (w, h, m) = box_mip(&rgba[..12], 3, 1);
        assert_eq!((w, h), (1, 1));
        assert_eq!(m.len(), 4);
        let (w, h, _) = box_mip(&[0; 4], 1, 1);
        assert_eq!((w, h), (1, 1));
    }

    #[test]
    fn strips_encode_the_same_bytes_as_one_call() {
        // 520 x 302: past the strip threshold, padded height 304 = four full
        // strips of 64 rows and a short one of 48.
        let (w, h) = (520_u32, 302_u32);
        let mut seed = 0x2545_f491_u32;
        let rgba: Vec<u8> = (0..w * h * 4)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                seed.to_le_bytes()[0]
            })
            .collect();
        let (pw, ph, padded) = pad_to_4(&rgba, w, h);
        for encoder in [Encoder::Bc1, Encoder::Bc3, Encoder::Bc7 { alpha: true }] {
            let variant = match encoder {
                Encoder::Bc1 => CompressionVariant::BC1,
                Encoder::Bc3 => CompressionVariant::BC3,
                Encoder::Bc7 { alpha } => CompressionVariant::BC7(bc7_settings(
                    alpha,
                    u64::from(w) * u64::from(h),
                    Bc7Large::UltraFast,
                )),
            };
            let mut whole = vec![0_u8; variant.blocks_byte_size(pw, ph)];
            compress_rgba8(variant, &padded, &mut whole, pw, ph, pw * 4);
            assert_eq!(encode_level(encoder, &rgba, w, h), whole, "{encoder:?}");
        }
    }

    #[test]
    fn a_level_of_a_megapixel_or_more_uses_the_quick_bc7_preset() {
        // Converter v28: the top levels of high-resolution textures use
        // `ultra_fast`, which was 10 to 30 times quicker than `fast` on real
        // 1024 to 4096 px mod textures (measured).
        let (w, h) = (1024_u32, 1024_u32);
        let mut seed = 0x9e37_79b9_u32;
        let rgba: Vec<u8> = (0..w * h * 4)
            .map(|i| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                if i % 4 == 3 {
                    255
                } else {
                    seed.to_le_bytes()[0]
                }
            })
            .collect();
        let variant = CompressionVariant::BC7(BC7Settings::opaque_ultra_fast());
        let mut quick = vec![0_u8; variant.blocks_byte_size(w, h)];
        compress_rgba8(variant, &rgba, &mut quick, w, h, w * 4);
        assert_eq!(
            encode_level(Encoder::Bc7 { alpha: false }, &rgba, w, h),
            quick
        );
        assert_eq!(BC7_LARGE_LEVEL_PIXELS, u64::from(w) * u64::from(h));
    }

    #[test]
    fn encoding_a_flat_colour_is_close_and_deterministic() {
        let rgba: Vec<u8> = (0..16 * 16).flat_map(|_| [200, 100, 50, 255]).collect();
        for enc in [Encoder::Bc1, Encoder::Bc3, Encoder::Bc7 { alpha: false }] {
            let a = encode_level(enc, &rgba, 16, 16);
            assert_eq!(a, encode_level(enc, &rgba, 16, 16));
            let back = decode_level(enc, &a, 16, 16);
            for p in back.as_chunks::<4>().0 {
                assert!(
                    p[0].abs_diff(200) <= 8 && p[1].abs_diff(100) <= 8 && p[2].abs_diff(50) <= 8
                );
                assert_eq!(p[3], 255);
            }
        }
        // A 1x1 level is padded and decodes to its size.
        let one = encode_level(Encoder::Bc7 { alpha: false }, &[9, 9, 9, 255], 1, 1);
        assert_eq!(one.len(), 16);
        assert_eq!(
            decode_level(Encoder::Bc7 { alpha: false }, &one, 1, 1).len(),
            4
        );
    }

    fn calibration(cpu: f64, gpu_fast: f64, gpu_ultra: f64, ok: bool) -> Calibration {
        Calibration {
            cpu_ultra_fast: cpu,
            gpu_fast,
            gpu_ultra_fast: gpu_ultra,
            gpu_output_ok: ok,
        }
    }

    #[test]
    fn the_gpu_is_chosen_only_when_it_is_quicker_and_its_output_is_sound() {
        // Figures of the benchmark at 2048 px (seconds).
        let rtx_5080 = calibration(0.112, 0.054, 0.008, true);
        assert_eq!(
            choose_encoder(&rtx_5080),
            EncoderChoice::Gpu(Bc7Large::Fast)
        );
        let integrated = calibration(0.112, 2.836, 0.316, true);
        assert_eq!(choose_encoder(&integrated), EncoderChoice::Cpu);
        // Quick at ultra_fast but not at fast: keep today's preset, on the GPU.
        let middling = calibration(0.112, 0.2, 0.03, true);
        assert_eq!(
            choose_encoder(&middling),
            EncoderChoice::Gpu(Bc7Large::UltraFast)
        );
        // Less than twice as quick at ultra_fast: not worth a second device.
        assert_eq!(
            choose_encoder(&calibration(0.112, 0.2, 0.07, true)),
            EncoderChoice::Cpu
        );
        let wrong_output = calibration(0.112, 0.054, 0.008, false);
        assert_eq!(choose_encoder(&wrong_output), EncoderChoice::Cpu);
        let nonsense = calibration(0.112, f64::NAN, 0.008, true);
        assert_eq!(choose_encoder(&nonsense), EncoderChoice::Cpu);
    }

    #[test]
    fn the_fast_large_preset_encodes_large_levels_at_fast() {
        let (w, h) = (1024_u32, 1024_u32);
        let rgba: Vec<u8> = (0..w * h)
            .flat_map(|i| {
                let (x, y) = (i % w, i / w);
                [(x / 4) as u8, (y / 4) as u8, ((x ^ y) & 0xff) as u8, 255]
            })
            .collect();
        let fast = BlockEncoder::cpu(Bc7Large::Fast).encode_level(
            Encoder::Bc7 { alpha: false },
            &rgba,
            w,
            h,
        );
        let mut expected = vec![0_u8; fast.len()];
        compress_rgba8(
            CompressionVariant::BC7(BC7Settings::opaque_fast()),
            &rgba,
            &mut expected,
            w,
            h,
            w * 4,
        );
        assert_eq!(fast, expected);
        let default =
            BlockEncoder::default().encode_level(Encoder::Bc7 { alpha: false }, &rgba, w, h);
        assert_ne!(
            default, expected,
            "the default stays ultra_fast for large levels"
        );
        assert_eq!(
            BlockEncoder::default(),
            BlockEncoder::cpu(Bc7Large::UltraFast)
        );
        assert_eq!(Bc7Large::UltraFast.key_label(), "");
        assert_eq!(Bc7Large::Fast.key_label(), "fast");
    }
}
