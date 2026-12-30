// SPDX-License-Identifier: GPL-3.0-or-later

//! Textures: TPC and TGA to GPU-ready DDS (converter version 19).
//!
//! One texture is **one DDS file** (DX10 header, full mip chain, rows top
//! first), 2D or cube map with the six faces in Godot's order. Pixels are
//! stored as
//!
//! * `bc1` / `bc3`: a DXT1 (opaque) or DXT5 TPC copied through. The blocks are
//!   flipped vertically without decoding (TPC rows are bottom first), missing
//!   mips are generated and encoded in the same block format, stored levels
//!   stay byte-exact;
//! * `bc7`: everything else that is encoded: RGB, RGBA and greyscale TPCs,
//!   TGAs, and a DXT1 TPC with any transparent texel in its top level (Godot
//!   samples BC1 with alpha forced to one);
//! * `rgba8`: a texture whose stored top level is not a multiple of four in
//!   both directions, which BC would break the DDS rules for.
//!
//! The stored top level is clamped to 4096 per side (512 for cube faces) by
//! dropping top mips, or by box averaging when the source has none. Sources
//! over 16384 per side or 64 Mpx are refused. Mips of encoded textures are
//! 2x2 box averages of the stored (gamma) values, as Godot's own
//! `generate_mipmaps` did for the PNG cache.
//!
//! BC7 uses the `fast` presets of the `block_compression` crate (alpha
//! preset when the texture has any alpha below 255): single-threaded and
//! deterministic, so one texture always gives the same bytes.
//!
//! The PNG path is kept only for item icons ([`tpc_top_png`],
//! [`tga_top_png`]), which are drawn 1:1 in the UI. The TXI text of a TPC is
//! returned as an ordered list of key/value pairs for the index.

use cotoroid_formats::tga::Tga;
use cotoroid_formats::tpc::{Rgba8Image, Tpc, TpcFormat, Txi, dxt};

use crate::AssetError;
use crate::bc::{
    self, BlockEncoder, BlockFormat, Encoder, all_opaque, alpha_is_opacity, box_mip, encode_level,
};
use crate::dds::{Dds, StoredFormat, full_chain_len, level_dims};

/// Most TXI directives copied to the index.
pub(crate) const MAX_TXI_ENTRIES: usize = 64;

/// What kind of image set a texture is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TextureKind {
    /// One 2D image.
    #[serde(rename = "2d")]
    Flat,
    /// Six cube faces.
    Cube,
}

/// A converted texture: the DDS file and the facts for the index.
#[derive(Debug, Clone)]
pub struct TextureOutput {
    /// The DDS file (one file for a 2D texture and for a cube map).
    pub dds: Vec<u8>,
    /// 2D or cube.
    pub kind: TextureKind,
    /// Width of the stored top level (after any clamp).
    pub width: u32,
    /// Height of the stored top level.
    pub height: u32,
    /// Source format: a TPC format name or `tga`.
    pub format: String,
    /// Whether the texture has any alpha below 255 in its stored top level.
    pub has_alpha: bool,
    /// Mip levels in the source.
    pub source_mips: u32,
    /// TXI directives (key, value), at most 64.
    pub txi: Vec<(String, String)>,
    /// The TPC header's alpha-test value (0 for TGA).
    pub alpha_test: f32,
    /// How the pixels are stored.
    pub stored_format: StoredFormat,
    /// Levels written, top included.
    pub mips: u32,
    /// What the stored values mean.
    pub colour_space: ColourSpace,
    /// Levels copied from the source (0 when the texture was encoded).
    pub passthrough_mips: u32,
    /// Width of the source image (one face), before any clamp.
    pub source_width: u32,
    /// Height of the source image, before any clamp.
    pub source_height: u32,
}

/// How a texture asks to be blended (the TXI `blending` directive).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Blending {
    /// Not set (or an unknown value): the alpha channel decides.
    #[default]
    Default,
    /// Added to what is behind it; the alpha channel is not an opacity.
    Additive,
    /// Alpha-tested: pixels are either drawn or discarded.
    PunchThrough,
}

/// What a model needs to know about a texture to choose how to draw it: the
/// facts reone's `MeshSceneNode::isTransparent` looks at (reone 9417f636,
/// `src/libs/scene/node/mesh.cpp`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TextureTraits {
    /// The texture has an alpha channel that is an opacity: a DXT5 or RGBA
    /// TPC, or a TGA that declares one, with enough see-through texels in its
    /// top mip ([`alpha_is_opacity`](crate::bc::alpha_is_opacity), converter
    /// version 25; version 22 asked for any pixel below 255).
    pub alpha_channel: bool,
    /// The TXI `blending` directive.
    pub blending: Blending,
    /// The TXI names an environment or bump map (`envmaptexture`,
    /// `bumpyshinytexture`, `bumpmaptexture`): the alpha channel is then a
    /// reflection or bump mask, not an opacity.
    pub alpha_is_mask: bool,
    /// The TXI `decal` directive: drawn double-sided.
    pub decal: bool,
}

impl TextureTraits {
    /// Reads the traits from the TXI directives of a texture (`key`, `value`,
    /// keys lowercase as [`Txi`](cotoroid_formats::tpc::Txi) returns them).
    #[must_use]
    pub fn from_txi(alpha_channel: bool, txi: &[(String, String)]) -> Self {
        let mut t = Self {
            alpha_channel,
            ..Self::default()
        };
        let mut bump = false;
        for (key, value) in txi {
            let value = value.trim();
            match key.as_str() {
                "blending" => {
                    // Keys are case-insensitive (the parser lower-cases them); the
                    // values are matched exactly, so `Additive` is the default
                    // blend (ADR-0004 section 41).
                    t.blending = if value == "additive" {
                        Blending::Additive
                    } else if value == "punchthrough" {
                        Blending::PunchThrough
                    } else {
                        Blending::Default
                    };
                }
                "envmaptexture" | "bumpyshinytexture" | "bumpmaptexture" => {
                    if !value.is_empty() {
                        t.alpha_is_mask = true;
                        bump |= key != "envmaptexture";
                    }
                }
                "decal" => t.decal = value != "0" && !value.is_empty(),
                _ => {}
            }
        }
        // (Medium confidence; ADR-0004 sections 40 and
        // 41): an active bump pass (`bumpmaptexture` or `bumpyshinytexture`)
        // overwrites the diffuse blend state, so `blending additive` is not drawn
        // additive on a bump-mapped texture. `punchthrough` and `envmaptexture`
        // are untouched. In-game test TXI-B1.
        if bump && t.blending == Blending::Additive {
            t.blending = Blending::Default;
        }
        t
    }
}

/// What a model needs to know about a texture *other* than how to blend it
/// (converter version 14): whether it is a cube map, and its TXI directives.
/// A material's `extras.kotor.surface` is built from the TXI of its bitmap
/// and from these facts about the textures that TXI names (an environment
/// map, a bump map).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SurfaceTexture {
    /// 2D or cube (one `.dds` file either way).
    pub kind: TextureKind,
    /// The TXI directives (key lowercase, value as written), at most 64.
    pub txi: Vec<(String, String)>,
    /// Whether every pixel has equal red, green and blue (a greyscale image,
    /// which as a bump map is a height map). `None` when the pixels were not
    /// examined: the converter does that only for textures a TXI names as a
    /// bump map.
    pub greyscale: Option<bool>,
}

/// Everything the converter keeps about one texture for the models that use
/// it: the blending [`TextureTraits`] and the [`SurfaceTexture`] facts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextureFacts {
    /// How to blend a mesh that uses the texture.
    pub traits: TextureTraits,
    /// Cube map or not, and the TXI.
    pub surface: SurfaceTexture,
}

/// The [`TextureFacts`] of a TPC. The alpha flag is set when the format has an
/// alpha channel (DXT5, RGBA) **and** the alpha of the top mip is an opacity
/// ([`alpha_is_opacity`](crate::bc::alpha_is_opacity); converter versions 22
/// and 25, ADR-0004 sections 31 and 35). A DXT5 texture whose pixels are all
/// opaque, or nearly so, is opaque: blended it would look the same in colour
/// but would write no depth and sort per object, so what is behind it showed
/// through.
///
/// # Errors
///
/// A [`AssetError::Tpc`] for a malformed file.
pub fn tpc_facts(bytes: &[u8]) -> Result<TextureFacts, AssetError> {
    tpc_facts_with_txi(bytes, None)
}

/// [`tpc_facts`] with the TXI bytes that replace the TPC's embedded one
/// (ADR-0004 section 28): a loose `.txi`, even an empty
/// one, replaces the embedded TXI outright, never merged.
///
/// # Errors
///
/// A [`AssetError::Tpc`] for a malformed file.
pub fn tpc_facts_with_txi(bytes: &[u8], txi: Option<&[u8]>) -> Result<TextureFacts, AssetError> {
    let tpc = Tpc::parse(bytes)?;
    let txi: Vec<(String, String)> = match txi {
        Some(t) => loose_txi_entries(t),
        None => tpc
            .txi_view()
            .entries
            .into_iter()
            .take(MAX_TXI_ENTRIES)
            .map(|e| (e.key, e.value))
            .collect(),
    };
    let alpha = match cycle_frames(&tpc, &txi) {
        Some((frames, _)) => tpc_alpha_below_opaque(&frames),
        None => tpc_alpha_below_opaque(&tpc),
    };
    Ok(TextureFacts {
        traits: TextureTraits::from_txi(alpha, &txi),
        surface: SurfaceTexture {
            kind: if tpc.is_cube_map() {
                TextureKind::Cube
            } else {
                TextureKind::Flat
            },
            txi,
            greyscale: None,
        },
    })
}

/// Whether a TPC has an alpha channel that is an opacity in its top mip (any
/// layer of a cube map). A format without alpha never does; a top mip
/// that cannot be decoded keeps the format's flag.
fn tpc_alpha_below_opaque(tpc: &Tpc) -> bool {
    if !tpc.info().format.has_alpha() {
        return false;
    }
    (0..tpc.layer_count).any(|layer| {
        tpc.decode_rgba8(layer, 0)
            .map_or(true, |img| alpha_is_opacity(&img.pixels))
    })
}

/// Whether the top mip of a TPC is a greyscale image: red, green and blue are
/// equal in every pixel.
///
/// # Errors
///
/// A [`AssetError::Tpc`] for a malformed file.
pub fn tpc_is_greyscale(bytes: &[u8]) -> Result<bool, AssetError> {
    let img = Tpc::parse(bytes)?.top_mip_rgba8()?;
    Ok(rgba_is_grey(&img.pixels))
}

/// Whether a TGA is a greyscale image (see [`tpc_is_greyscale`]).
///
/// # Errors
///
/// A [`AssetError::Tga`] for a malformed file.
pub fn tga_is_greyscale(bytes: &[u8]) -> Result<bool, AssetError> {
    Ok(rgba_is_grey(&Tga::parse(bytes)?.pixels))
}

fn rgba_is_grey(rgba: &[u8]) -> bool {
    rgba.as_chunks::<4>()
        .0
        .iter()
        .all(|p| p[0] == p[1] && p[1] == p[2])
}

/// The directives of a loose `.txi` file (key lowercase, value as written), at
/// most [`MAX_TXI_ENTRIES`]. Parsing never fails.
#[must_use]
pub fn loose_txi_entries(bytes: &[u8]) -> Vec<(String, String)> {
    Txi::parse(bytes)
        .entries
        .into_iter()
        .take(MAX_TXI_ENTRIES)
        .map(|e| (e.key, e.value))
        .collect()
}

/// The [`TextureFacts`] of a TGA: it has alpha when it declares an alpha
/// channel whose alpha is an opacity (converter versions 22 and 25: a 32-bit
/// TGA saved fully or nearly opaque is opaque), is never a cube map, and has
/// no TXI inside it.
///
/// # Errors
///
/// A [`AssetError::Tga`] for a malformed file.
pub fn tga_facts(bytes: &[u8]) -> Result<TextureFacts, AssetError> {
    tga_facts_with_txi(bytes, None)
}

/// [`tga_facts`] with the bytes of the loose `.txi` of the same resref, when
/// the stack holds one (ADR-0004 section 27): its directives drive the
/// blending and the surface as a TPC's embedded TXI does.
///
/// # Errors
///
/// A [`AssetError::Tga`] for a malformed file.
pub fn tga_facts_with_txi(bytes: &[u8], txi: Option<&[u8]>) -> Result<TextureFacts, AssetError> {
    let tga = Tga::parse(bytes)?;
    let txi = txi.map(loose_txi_entries).unwrap_or_default();
    Ok(TextureFacts {
        traits: TextureTraits::from_txi(tga.has_alpha && alpha_is_opacity(&tga.pixels), &txi),
        surface: SurfaceTexture {
            kind: TextureKind::Flat,
            txi,
            greyscale: None,
        },
    })
}

/// The bytes of the TXI embedded in a TPC (empty when it has none).
///
/// # Errors
///
/// A [`AssetError::Tpc`] for a malformed file.
pub fn tpc_embedded_txi(bytes: &[u8]) -> Result<Vec<u8>, AssetError> {
    Ok(Tpc::parse(bytes)?.txi)
}

/// The [`TextureTraits`] of a TPC (see [`tpc_facts`]).
///
/// # Errors
///
/// A [`AssetError::Tpc`] for a malformed file.
pub fn tpc_traits(bytes: &[u8]) -> Result<TextureTraits, AssetError> {
    tpc_facts(bytes).map(|f| f.traits)
}

/// The [`TextureTraits`] of a TGA (see [`tga_facts`]).
///
/// # Errors
///
/// A [`AssetError::Tga`] for a malformed file.
pub fn tga_traits(bytes: &[u8]) -> Result<TextureTraits, AssetError> {
    tga_facts(bytes).map(|f| f.traits)
}

/// Encodes RGBA8 pixels as PNG. Drops the alpha channel when every pixel is
/// opaque. Returns the file and whether alpha was kept.
///
/// # Errors
///
/// [`AssetError::Png`] when the pixel buffer does not match the size or the
/// encoder fails.
pub fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Result<(Vec<u8>, bool), AssetError> {
    let expected = u64::from(width) * u64::from(height) * 4;
    if rgba.len() as u64 != expected || width == 0 || height == 0 {
        return Err(AssetError::Png(format!(
            "pixel buffer of {} bytes does not match {width}x{height}",
            rgba.len()
        )));
    }
    let opaque = rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255);
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, width, height);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_compression(png::Compression::Fast);
        if opaque {
            enc.set_color(png::ColorType::Rgb);
        } else {
            enc.set_color(png::ColorType::Rgba);
        }
        let mut writer = enc
            .write_header()
            .map_err(|e| AssetError::Png(e.to_string()))?;
        if opaque {
            let rgb: Vec<u8> = rgba
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|p| [p[0], p[1], p[2]])
                .collect();
            writer
                .write_image_data(&rgb)
                .map_err(|e| AssetError::Png(e.to_string()))?;
        } else {
            writer
                .write_image_data(rgba)
                .map_err(|e| AssetError::Png(e.to_string()))?;
        }
        writer
            .finish()
            .map_err(|e| AssetError::Png(e.to_string()))?;
    }
    Ok((out, !opaque))
}

/// Largest side of a stored 2D texture; bigger sources lose their top mips
/// (or are halved by a box average when they have none).
pub const MAX_TEXTURE_SIDE: u32 = 4096;
/// Largest side of a stored cube-map face (the frontend's `MAX_CUBE_SIZE`).
pub const MAX_CUBE_SIDE: u32 = 512;
/// Largest source side accepted (the parsers refuse more).
pub const MAX_SOURCE_SIDE: u32 = 16384;
/// Largest source image, in pixels.
pub const MAX_SOURCE_PIXELS: u64 = 64 << 20;

/// Source faces of a TPC cube map in the order Godot wants them
/// (+X -X +Y -Y +Z -Z): output face `i` is TPC face `CUBE_FACE_ORDER[i]`.
pub const CUBE_FACE_ORDER: [u32; 6] = [0, 1, 3, 2, 4, 5];

/// What the stored values mean (`colour_space` in the index, and the `_SRGB`
/// or `_UNORM` DXGI code of the DDS). Godot ignores it when sampling; the
/// frontend picks sRGB or linear per material slot.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum ColourSpace {
    /// Colour images.
    Srgb,
    /// Data images: bump maps.
    Linear,
}

impl ColourSpace {
    /// `srgb` or `linear`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Srgb => "srgb",
            Self::Linear => "linear",
        }
    }
}

/// What the caller knows about a texture beyond its bytes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConvertOptions {
    /// A model's TXI names this texture as a bump map (its own `isbumpmap`
    /// directive is read from the file anyway).
    pub bump_map: bool,
    /// Where BC7 levels are encoded and with which large-level preset
    /// (ADR-0004 section 39); the CPU with `ultra_fast` by default.
    pub encoder: BlockEncoder,
    /// What the asset cache never does, for a frontend that loads from the
    /// game's files (ADR-0072). Not part of a texture store's key: what this
    /// changes is never stored.
    pub direct: Option<Direct>,
}

/// How a texture is made ready when it is loaded, not when a cache is built.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Direct {
    /// Without blocks of its own, a texture whose longer side is below this
    /// stays uncompressed: encoding costs more than the memory it saves.
    pub raw_below: u32,
}

/// Refuses sources over [`MAX_SOURCE_SIDE`] per side or [`MAX_SOURCE_PIXELS`].
///
/// # Errors
///
/// [`AssetError::TooLargeTexture`].
pub fn check_source_size(width: u32, height: u32) -> Result<(), AssetError> {
    if width > MAX_SOURCE_SIDE
        || height > MAX_SOURCE_SIDE
        || u64::from(width) * u64::from(height) > MAX_SOURCE_PIXELS
    {
        return Err(AssetError::TooLargeTexture { width, height });
    }
    Ok(())
}

/// How many top mips to drop so the larger side is at most `limit`.
fn clamp_skip(width: u32, height: u32, limit: u32) -> u32 {
    let mut skip = 0;
    while level_dims(width, height, skip)
        .0
        .max(level_dims(width, height, skip).1)
        > limit
    {
        skip += 1;
    }
    skip
}

fn is_bump_txi(txi: &[(String, String)]) -> bool {
    txi.iter().any(|(k, v)| {
        k == "isbumpmap"
            && v.trim()
                .parse::<f64>()
                .is_ok_and(|n| n != 0.0 && !n.is_nan())
    })
}

/// The full chain from `pixels` (top row first) in `format`: box-averaged
/// levels down to 1x1, each encoded (or stored raw for RGBA8).
fn encode_chain(
    mut pixels: Vec<u8>,
    mut w: u32,
    mut h: u32,
    format: StoredFormat,
    alpha: bool,
    block_encoder: &BlockEncoder,
) -> Vec<Vec<u8>> {
    let encoder = match format {
        StoredFormat::Bc1 => Some(Encoder::Bc1),
        StoredFormat::Bc3 => Some(Encoder::Bc3),
        StoredFormat::Bc7 => Some(Encoder::Bc7 { alpha }),
        StoredFormat::Rgba8 => None,
    };
    let mut out = Vec::new();
    loop {
        out.push(match encoder {
            Some(e) => block_encoder.encode_level(e, &pixels, w, h),
            None => pixels.clone(),
        });
        if w == 1 && h == 1 {
            return out;
        }
        (w, h, pixels) = box_mip(&pixels, w, h);
    }
}

/// Halves `pixels` `times` times by box average.
fn halve(mut pixels: Vec<u8>, mut w: u32, mut h: u32, times: u32) -> (u32, u32, Vec<u8>) {
    for _ in 0..times {
        (w, h, pixels) = box_mip(&pixels, w, h);
    }
    (w, h, pixels)
}

/// Picks BC7 or, when the stored top is not a multiple of four or is small
/// enough to stay as it is, RGBA8.
fn encoded_format(width: u32, height: u32, options: &ConvertOptions) -> StoredFormat {
    let is_small = options
        .direct
        .is_some_and(|direct| width.max(height) < direct.raw_below);
    if !is_small && width.is_multiple_of(4) && height.is_multiple_of(4) {
        StoredFormat::Bc7
    } else {
        StoredFormat::Rgba8
    }
}

/// Everything decided about the pixels of one texture.
struct Built {
    format: StoredFormat,
    width: u32,
    height: u32,
    faces: Vec<Vec<Vec<u8>>>,
    passthrough: u32,
    has_alpha: bool,
}

/// One TPC level to RGBA8, top row first; DXT1 keeps its punch-through
/// alpha (the three-colour mode's fourth entry is transparent).
fn decode_tpc_level(tpc: &Tpc, layer: u32, level: u32) -> Result<Rgba8Image, AssetError> {
    if tpc.format != TpcFormat::Dxt1 {
        return Ok(tpc.decode_rgba8(layer, level)?);
    }
    let (width, height) = tpc
        .mip_dimensions(level)
        .ok_or(cotoroid_formats::tpc::TpcError::NoSuchMip { layer, mip: level })?;
    let bytes = tpc
        .mip_bytes(layer, level)
        .ok_or(cotoroid_formats::tpc::TpcError::NoSuchMip { layer, mip: level })?;
    let pixels = dxt::decode_dxt1(bytes, width, height, true)?;
    let mut image = Rgba8Image {
        width,
        height,
        pixels,
    };
    image.flip_vertical();
    Ok(image)
}

/// The copy-through plan of a TPC, when it applies: DXT1 with an opaque top
/// level or DXT5, whose kept levels can all be flipped without decoding.
/// Returns the built faces, `None` when the texture must be encoded.
fn passthrough(
    tpc: &Tpc,
    skip: u32,
    order: &[u32],
    options: &ConvertOptions,
) -> Result<Option<Built>, AssetError> {
    let n = tpc.mip_count;
    let (tw, th) = level_dims(tpc.width, tpc.height, skip);
    let Some(block) = has_blocks(tpc, skip) else {
        return Ok(None);
    };
    // Alpha: DXT1 must be opaque in its top level (Godot drops BC1 alpha);
    // DXT5 only reports whether it has any. A frontend that loads directly
    // keeps DXT1 as it is and does not ask, which saves decoding all of it.
    let mut has_alpha = false;
    let examined = if options.direct.is_some() { &[] } else { order };
    for &layer in examined {
        let top = tpc
            .mip_bytes(layer, skip)
            .ok_or(cotoroid_formats::tpc::TpcError::NoSuchMip { layer, mip: skip })?;
        match block {
            BlockFormat::Bc1 => {
                let px = dxt::decode_dxt1(top, tw, th, true)?;
                if !all_opaque(&px) {
                    return Ok(None);
                }
            }
            BlockFormat::Bc3 => {
                let px = dxt::decode_dxt5(top, tw, th)?;
                has_alpha |= !all_opaque(&px);
            }
        }
    }
    let encoder = match block {
        BlockFormat::Bc1 => Encoder::Bc1,
        BlockFormat::Bc3 => Encoder::Bc3,
    };
    let target = full_chain_len(tw, th) as usize;
    let mut faces = Vec::with_capacity(order.len());
    for &layer in order {
        let mut levels = Vec::with_capacity(target);
        for l in skip..n {
            let (lw, lh) = tpc.mip_dimensions(l).unwrap_or((1, 1));
            let bytes = tpc
                .mip_bytes(layer, l)
                .ok_or(cotoroid_formats::tpc::TpcError::NoSuchMip { layer, mip: l })?;
            let flipped = bc::flip_level(block, bytes, lw, lh).ok_or_else(|| {
                AssetError::Dds("a stored level is shorter than its size needs".to_owned())
            })?;
            levels.push(flipped);
        }
        if levels.len() < target {
            // Missing mips: continue the chain from the last stored level, in
            // the same block format.
            let last = decode_tpc_level(tpc, layer, n - 1)?;
            let (mut w, mut h, mut px) = (last.width, last.height, last.pixels);
            while levels.len() < target {
                (w, h, px) = box_mip(&px, w, h);
                levels.push(encode_level(encoder, &px, w, h));
            }
        }
        faces.push(levels);
    }
    Ok(Some(Built {
        format: match block {
            BlockFormat::Bc1 => StoredFormat::Bc1,
            BlockFormat::Bc3 => StoredFormat::Bc3,
        },
        width: tw,
        height: th,
        faces,
        passthrough: n - skip,
        has_alpha,
    }))
}

/// Whether a TPC is used with the blocks it has: DXT1 or DXT5 that can be
/// turned over without decoding, and no `cycle` texture, whose frames have to
/// be laid out. `txi` replaces the embedded one.
#[must_use]
pub(crate) fn tpc_keeps_its_blocks(bytes: &[u8], txi: Option<&[u8]>) -> bool {
    let Ok(tpc) = Tpc::parse(bytes) else {
        return false;
    };
    let entries = tpc.txi_view().entries.into_iter();
    let txi = txi.map_or_else(
        || entries.map(|e| (e.key, e.value)).collect(),
        loose_txi_entries,
    );
    if cycle_frames(&tpc, &txi).is_some() {
        return false;
    }
    let limit = if tpc.is_cube_map() {
        MAX_CUBE_SIDE
    } else {
        MAX_TEXTURE_SIDE
    };
    let skip = clamp_skip(tpc.width, tpc.height, limit);
    has_blocks(&tpc, skip).is_some()
}

/// The block format of a TPC whose kept levels can all be flipped as blocks.
fn has_blocks(tpc: &Tpc, skip: u32) -> Option<BlockFormat> {
    let (width, height) = level_dims(tpc.width, tpc.height, skip);
    let block = match tpc.format {
        TpcFormat::Dxt1 => BlockFormat::Bc1,
        TpcFormat::Dxt5 => BlockFormat::Bc3,
        _ => return None,
    };
    let flippable = (skip..tpc.mip_count).all(|level| {
        tpc.mip_dimensions(level)
            .is_some_and(|(_, height)| bc::flippable(height))
    });
    let is_whole = width.is_multiple_of(4) && height.is_multiple_of(4);
    (skip < tpc.mip_count && is_whole && flippable).then_some(block)
}

/// The frame grid of a `cycle` texture: `proceduretype cycle` with whole
/// `numx` and `numy` of at least 1 (ADR-0004 section 36).
fn cycle_grid(txi: &[(String, String)]) -> Option<(u32, u32)> {
    let value = |key: &str| {
        txi.iter()
            .find(|(k, _)| k == key)
            .and_then(|(_, v)| v.split_whitespace().next())
    };
    if !value("proceduretype")?.eq_ignore_ascii_case("cycle") {
        return None;
    }
    let whole = |key: &str| {
        let n = value(key)?.parse::<f64>().ok()?;
        ((1.0..=64.0).contains(&n) && n.fract() == 0.0).then_some(n as u32)
    };
    Some((whole("numx")?, whole("numy")?))
}

/// A TPC read as the frames of its `cycle` TXI, with the grid; `None` when
/// the TXI names no cycle or the pixel data cannot hold one.
fn cycle_frames(tpc: &Tpc, txi: &[(String, String)]) -> Option<(Tpc, (u32, u32))> {
    let (nx, ny) = cycle_grid(txi)?;
    Some((tpc.cycle_frames(nx, ny)?, (nx, ny)))
}

/// The encode plan of a `cycle` texture: its frames laid out as the flipbook
/// the frontend plays, frame `i` in column `i % numx` and row `i / numx`
/// counted from the top-left, then encoded like any image.
fn encode_cycle(
    frames: &Tpc,
    (nx, ny): (u32, u32),
    skip: u32,
    options: &ConvertOptions,
) -> Result<Built, AssetError> {
    let base = skip.min(frames.mip_count - 1);
    let (aw, ah, atlas) = cycle_atlas(frames, (nx, ny), base)?;
    let (tw, th, px) = halve(atlas, aw, ah, skip - base);
    let alpha = !all_opaque(&px);
    let format = encoded_format(tw, th, options);
    Ok(Built {
        format,
        width: tw,
        height: th,
        faces: vec![encode_chain(px, tw, th, format, alpha, &options.encoder)],
        passthrough: 0,
        has_alpha: alpha,
    })
}

/// The frames of a `cycle` texture at mip `base` as one RGBA image: frame `i`
/// in column `i % numx` and row `i / numx` from the top-left.
fn cycle_atlas(
    frames: &Tpc,
    (nx, ny): (u32, u32),
    base: u32,
) -> Result<(u32, u32, Vec<u8>), AssetError> {
    let (fw, fh) = frames.mip_dimensions(base).unwrap_or((1, 1));
    let (aw, ah) = (fw * nx, fh * ny);
    let row = aw as usize * 4;
    let mut atlas = vec![0_u8; row * ah as usize];
    for i in 0..frames.layer_count {
        let img = decode_tpc_level(frames, i, base)?;
        let x0 = (i % nx * fw) as usize * 4;
        let y0 = (i / nx * fh) as usize;
        let w = img.width as usize * 4;
        for (y, src) in img.pixels.chunks_exact(w).enumerate() {
            let at = (y0 + y) * row + x0;
            atlas[at..at + w].copy_from_slice(src);
        }
    }
    Ok((aw, ah, atlas))
}

/// The flipbook of a `cycle` texture: how many frames it holds and how fast
/// they play (`numx`, `numy` and `fps` of its TXI).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Flipbook {
    /// Frames in a row.
    pub numx: u32,
    /// Rows of frames.
    pub numy: u32,
    /// Frames per second; 0 when the TXI names no usable rate.
    pub fps: f64,
}

/// The flipbook `txi` describes, if it is one of `proceduretype cycle`.
#[must_use]
pub fn flipbook_of(txi: &[(String, String)]) -> Option<Flipbook> {
    let (numx, numy) = cycle_grid(txi)?;
    let fps = txi
        .iter()
        .find(|(k, _)| k == "fps")
        .and_then(|(_, v)| v.split_whitespace().next()?.parse::<f64>().ok())
        .filter(|f| f.is_finite() && *f > 0.0)
        .unwrap_or(0.0);
    Some(Flipbook { numx, numy, fps })
}

/// The frames of a `cycle` TPC as one PNG laid out as the flipbook (see
/// [`flipbook_of`]), unclamped. A TPC stores its frames one after another,
/// each with its own mips, so [`tpc_top_png`] is not that picture.
/// `Ok(None)` when `txi` names no cycle or the pixel data cannot hold one.
///
/// # Errors
///
/// As [`tpc_top_png`].
pub fn tpc_cycle_png(
    bytes: &[u8],
    txi: &[(String, String)],
) -> Result<Option<PngOutput>, AssetError> {
    let tpc = Tpc::parse(bytes)?;
    check_source_size(tpc.width, tpc.height)?;
    let Some((frames, grid)) = cycle_frames(&tpc, txi) else {
        return Ok(None);
    };
    let (width, height, pixels) = cycle_atlas(&frames, grid, 0)?;
    let (png, has_alpha) = encode_png(width, height, &pixels)?;
    Ok(Some(PngOutput {
        png,
        kind: TextureKind::Flat,
        width,
        height,
        has_alpha,
    }))
}

/// The encode plan for any TPC (and the fallback of [`passthrough`]).
fn encode_tpc(
    tpc: &Tpc,
    skip: u32,
    order: &[u32],
    options: &ConvertOptions,
) -> Result<Built, AssetError> {
    let n = tpc.mip_count;
    let base = skip.min(n - 1);
    let mut bases = Vec::with_capacity(order.len());
    let mut alpha = false;
    let (mut tw, mut th) = (1, 1);
    for &layer in order {
        let img = decode_tpc_level(tpc, layer, base)?;
        let (w, h, px) = halve(img.pixels, img.width, img.height, skip - base);
        alpha |= !all_opaque(&px);
        (tw, th) = (w, h);
        bases.push(px);
    }
    let format = encoded_format(tw, th, options);
    let faces = bases
        .into_iter()
        .map(|px| encode_chain(px, tw, th, format, alpha, &options.encoder))
        .collect();
    Ok(Built {
        format,
        width: tw,
        height: th,
        faces,
        passthrough: 0,
        has_alpha: alpha,
    })
}

fn finish(
    built: Built,
    kind: TextureKind,
    srgb_linear: ColourSpace,
    source: (u32, u32),
    meta: (String, u32, Vec<(String, String)>, f32),
) -> Result<TextureOutput, AssetError> {
    let mips = built.faces.first().map_or(0, |f| f.len() as u32);
    let dds = Dds {
        format: built.format,
        srgb: srgb_linear == ColourSpace::Srgb,
        width: built.width,
        height: built.height,
        faces: built.faces,
    }
    .write()?;
    Ok(TextureOutput {
        dds,
        kind,
        width: built.width,
        height: built.height,
        format: meta.0,
        has_alpha: built.has_alpha,
        source_mips: meta.1,
        txi: meta.2,
        alpha_test: meta.3,
        stored_format: built.format,
        mips,
        colour_space: srgb_linear,
        passthrough_mips: built.passthrough,
        source_width: source.0,
        source_height: source.1,
    })
}

/// Converts a TPC file to a DDS (see the module documentation), with default
/// options.
///
/// # Errors
///
/// A [`AssetError::Tpc`] for a malformed file, [`AssetError::TooLargeTexture`]
/// for a source over the limits.
pub fn convert_tpc(bytes: &[u8]) -> Result<TextureOutput, AssetError> {
    convert_tpc_with(bytes, ConvertOptions::default())
}

/// [`convert_tpc`] with [`ConvertOptions`].
///
/// # Errors
///
/// As [`convert_tpc`].
pub fn convert_tpc_with(
    bytes: &[u8],
    options: ConvertOptions,
) -> Result<TextureOutput, AssetError> {
    convert_tpc_with_txi(bytes, None, options)
}

/// [`convert_tpc_with`] with the TXI bytes that replace the embedded TXI
/// (ADR-0004 section 28): a loose `.txi` or the embedded TXI of another TPC
/// of the same resref, when a TGA won the pixels.
///
/// # Errors
///
/// As [`convert_tpc`].
pub fn convert_tpc_with_txi(
    bytes: &[u8],
    txi: Option<&[u8]>,
    options: ConvertOptions,
) -> Result<TextureOutput, AssetError> {
    let tpc = Tpc::parse(bytes)?;
    check_source_size(tpc.width, tpc.height)?;
    let info = tpc.info();
    let cube = tpc.is_cube_map();
    let order: Vec<u32> = if cube {
        CUBE_FACE_ORDER.to_vec()
    } else {
        vec![0]
    };
    let limit = if cube {
        MAX_CUBE_SIDE
    } else {
        MAX_TEXTURE_SIDE
    };
    let skip = clamp_skip(tpc.width, tpc.height, limit);
    let txi: Vec<(String, String)> = match txi {
        Some(t) => loose_txi_entries(t),
        None => tpc
            .txi_view()
            .entries
            .into_iter()
            .take(MAX_TXI_ENTRIES)
            .map(|e| (e.key, e.value))
            .collect(),
    };
    let built = if let Some((frames, grid)) = cycle_frames(&tpc, &txi) {
        encode_cycle(&frames, grid, skip, &options)?
    } else {
        match passthrough(&tpc, skip, &order, &options)? {
            Some(b) => b,
            None => encode_tpc(&tpc, skip, &order, &options)?,
        }
    };
    let colour = if options.bump_map || is_bump_txi(&txi) {
        ColourSpace::Linear
    } else {
        ColourSpace::Srgb
    };
    finish(
        built,
        if cube {
            TextureKind::Cube
        } else {
            TextureKind::Flat
        },
        colour,
        (tpc.width, tpc.height),
        (
            info.format.name().to_owned(),
            info.mip_count,
            txi,
            info.alpha_test,
        ),
    )
}

/// Converts a TGA file to a DDS, with default options.
///
/// # Errors
///
/// A [`AssetError::Tga`] for a malformed file.
pub fn convert_tga(bytes: &[u8]) -> Result<TextureOutput, AssetError> {
    convert_tga_with(bytes, ConvertOptions::default())
}

/// [`convert_tga`] with [`ConvertOptions`].
///
/// # Errors
///
/// As [`convert_tga`].
pub fn convert_tga_with(
    bytes: &[u8],
    options: ConvertOptions,
) -> Result<TextureOutput, AssetError> {
    convert_tga_with_txi(bytes, None, options)
}

/// [`convert_tga_with`] plus the bytes of the loose `.txi` of the same resref
/// (ADR-0004 section 27). Its directives are kept in the output's `txi`, and
/// `isbumpmap` makes the colour space linear, as for a TPC.
///
/// # Errors
///
/// As [`convert_tga`].
pub fn convert_tga_with_txi(
    bytes: &[u8],
    txi: Option<&[u8]>,
    options: ConvertOptions,
) -> Result<TextureOutput, AssetError> {
    let txi = txi.map(loose_txi_entries).unwrap_or_default();
    let tga = Tga::parse(bytes)?;
    check_source_size(tga.width, tga.height)?;
    let skip = clamp_skip(tga.width, tga.height, MAX_TEXTURE_SIDE);
    let (w, h, px) = halve(tga.pixels.clone(), tga.width, tga.height, skip);
    let alpha = !all_opaque(&px);
    let format = encoded_format(w, h, &options);
    let faces = vec![encode_chain(px, w, h, format, alpha, &options.encoder)];
    let built = Built {
        format,
        width: w,
        height: h,
        faces,
        passthrough: 0,
        has_alpha: alpha,
    };
    let colour = if options.bump_map || is_bump_txi(&txi) {
        ColourSpace::Linear
    } else {
        ColourSpace::Srgb
    };
    finish(
        built,
        TextureKind::Flat,
        colour,
        (tga.width, tga.height),
        ("tga".to_owned(), 1, txi, 0.0),
    )
}

/// The top mip of a texture as a PNG (item icons stay PNG, ADR-0004 §21).
#[derive(Debug, Clone)]
pub struct PngOutput {
    /// The file.
    pub png: Vec<u8>,
    /// 2D or cube (a cube's PNG is its first face).
    pub kind: TextureKind,
    /// Width.
    pub width: u32,
    /// Height.
    pub height: u32,
    /// Whether the PNG carries an alpha channel.
    pub has_alpha: bool,
}

/// The top mip of a TPC as a PNG, unclamped.
///
/// # Errors
///
/// [`AssetError::Tpc`] for a malformed file, [`AssetError::Png`] if encoding
/// fails.
pub fn tpc_top_png(bytes: &[u8]) -> Result<PngOutput, AssetError> {
    let tpc = Tpc::parse(bytes)?;
    check_source_size(tpc.width, tpc.height)?;
    let img = tpc.decode_rgba8(0, 0)?;
    let (png, has_alpha) = encode_png(img.width, img.height, &img.pixels)?;
    Ok(PngOutput {
        png,
        kind: if tpc.is_cube_map() {
            TextureKind::Cube
        } else {
            TextureKind::Flat
        },
        width: img.width,
        height: img.height,
        has_alpha,
    })
}

/// The pixels of a TGA as a PNG, unclamped.
///
/// # Errors
///
/// [`AssetError::Tga`] for a malformed file, [`AssetError::Png`] if encoding
/// fails.
pub fn tga_top_png(bytes: &[u8]) -> Result<PngOutput, AssetError> {
    let tga = Tga::parse(bytes)?;
    check_source_size(tga.width, tga.height)?;
    let (png, has_alpha) = encode_png(tga.width, tga.height, &tga.pixels)?;
    Ok(PngOutput {
        png,
        kind: TextureKind::Flat,
        width: tga.width,
        height: tga.height,
        has_alpha,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode(png_bytes: &[u8]) -> (png::OutputInfo, Vec<u8>) {
        let decoder = png::Decoder::new(std::io::Cursor::new(png_bytes));
        let mut reader = decoder.read_info().unwrap();
        let mut buf = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut buf).unwrap();
        buf.truncate(info.buffer_size());
        (info, buf)
    }

    #[test]
    fn opaque_images_are_written_as_rgb() {
        let rgba = [10, 20, 30, 255, 40, 50, 60, 255];
        let (bytes, alpha) = encode_png(2, 1, &rgba).unwrap();
        assert!(!alpha);
        let (info, pixels) = decode(&bytes);
        assert_eq!(info.color_type, png::ColorType::Rgb);
        assert_eq!(pixels, [10, 20, 30, 40, 50, 60]);
    }

    #[test]
    fn images_with_alpha_keep_it() {
        let rgba = [10, 20, 30, 255, 40, 50, 60, 7];
        let (bytes, alpha) = encode_png(2, 1, &rgba).unwrap();
        assert!(alpha);
        let (info, pixels) = decode(&bytes);
        assert_eq!(info.color_type, png::ColorType::Rgba);
        assert_eq!(pixels, rgba);
    }

    fn kv(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    /// Converter version 22 (ADR-0004 section 31): an alpha channel that is
    /// 255 everywhere is no alpha channel, so a mesh using it is drawn opaque
    /// (it writes depth) rather than blended.
    #[test]
    fn an_alpha_channel_that_is_opaque_everywhere_is_no_alpha_channel() {
        use crate::fixture::{tga_bytes, tpc_bytes};
        let opaque = [90_u8, 80, 70, 255].repeat(16);
        let mut holed = opaque.clone();
        holed[7] = 0;
        assert!(!tga_traits(&tga_bytes(4, 4, &opaque)).unwrap().alpha_channel);
        assert!(tga_traits(&tga_bytes(4, 4, &holed)).unwrap().alpha_channel);
        // A 4x4 DXT5 block: alpha endpoints, 3-bit indices, then the colour block.
        let dxt5 = |a0: u8, a1: u8| {
            let mut d = vec![a0, a1, 0, 0, 0, 0, 0, 0];
            d.extend_from_slice(&[0x00, 0xF8, 0x00, 0x00, 0, 0, 0, 0]);
            tpc_bytes(4, 4, 4, 16, 1, &d, "")
        };
        assert!(!tpc_traits(&dxt5(255, 255)).unwrap().alpha_channel);
        assert!(tpc_traits(&dxt5(0, 0)).unwrap().alpha_channel);
        // The rest of the alpha rule is unchanged: an envmap mask still wins.
        let masked = tpc_bytes(
            4,
            4,
            4,
            16,
            1,
            &[
                0_u8, 0, 0, 0, 0, 0, 0, 0, 0x00, 0xF8, 0x00, 0x00, 0, 0, 0, 0,
            ],
            "envmaptexture CM_x\n",
        );
        let t = tpc_traits(&masked).unwrap();
        assert!(t.alpha_channel && t.alpha_is_mask);
    }

    /// Converter version 26 (ADR-0004 section 36): a `cycle` TPC stores its
    /// frames one after another, each with its own mips; the converter lays
    /// them out as the flipbook the frontend plays, frame `i` at column
    /// `i % numx`, row `i / numx` from the top-left. Read as one image (the
    /// old way) the frames came out as interleaved strips.
    #[test]
    fn a_cycle_tpc_becomes_a_flipbook_of_its_frames() {
        use crate::dds::Dds;
        use crate::fixture::tpc_bytes;
        let colours: [u16; 4] = [0xF800, 0x07E0, 0x001F, 0xFFFF];
        let mut payload = Vec::new();
        for c in colours {
            let [a, b] = c.to_le_bytes();
            // 8x4 frame: 2 + 1 + 1 + 1 blocks of the full chain.
            for _ in 0..5 {
                payload.extend_from_slice(&[a, b, a, b, 0, 0, 0, 0]);
            }
        }
        let txi = "proceduretype cycle\nnumx 2\nnumy 2\nfps 2\n";
        let bytes = tpc_bytes(16, 8, 2, 160, 1, &payload, txi);
        let out = convert_tpc(&bytes).unwrap();
        assert_eq!((out.width, out.height), (16, 8));
        let dds = Dds::read(&out.dds).unwrap();
        let px = dds.decode_rgba8(0, 0).unwrap();
        let at = |x: usize, y: usize| &px[(y * 16 + x) * 4..(y * 16 + x) * 4 + 3];
        let near =
            |got: &[u8], want: [u8; 3]| got.iter().zip(want).all(|(g, w)| g.abs_diff(w) <= 8);
        for (x, y, want, frame) in [
            (2, 1, [255, 0, 0], 0),
            (13, 1, [0, 255, 0], 1),
            (2, 6, [0, 0, 255], 2),
            (13, 6, [255, 255, 255], 3),
        ] {
            assert!(
                near(at(x, y), want),
                "frame {frame} at ({x}, {y}): {:?}",
                at(x, y)
            );
        }
        assert!(!out.has_alpha);
        // The same frames as a PNG for an effect shell, and how to play them.
        let entries = loose_txi_entries(txi.as_bytes());
        assert_eq!(
            flipbook_of(&entries),
            Some(Flipbook {
                numx: 2,
                numy: 2,
                fps: 2.0
            })
        );
        let png = tpc_cycle_png(&bytes, &entries).unwrap().unwrap();
        assert_eq!((png.width, png.height), (out.width, out.height));
        assert_ne!(png.png, tpc_top_png(&bytes).unwrap().png);
        assert!(tpc_cycle_png(&bytes, &[]).unwrap().is_none());
        assert!(flipbook_of(&[]).is_none());

        // Without the cycle directive the same bytes are one 16x8 image.
        let plain = convert_tpc_with_txi(&bytes, Some(b""), ConvertOptions::default()).unwrap();
        let plain = Dds::read(&plain.dds).unwrap().decode_rgba8(0, 0).unwrap();
        assert_ne!(plain, px);
    }

    /// Converter version 25 (ADR-0004 section 35): an alpha channel that
    /// stays near opaque is noise, so the mesh is drawn opaque; it takes 2%
    /// of texels at half opacity or less to make it an opacity.
    #[test]
    fn an_alpha_channel_that_is_nearly_opaque_is_no_alpha_channel() {
        use crate::bc::alpha_is_opacity;
        use crate::fixture::{tga_bytes, tpc_bytes};
        let texel = |a: u8| [90_u8, 80, 70, a];
        let image = |see_through: usize, alpha: u8| {
            let mut px = Vec::new();
            for i in 0..400 {
                px.extend_from_slice(&texel(if i < see_through { alpha } else { 250 }));
            }
            px
        };
        // Noise: every texel a little below 255, and a few stray deep ones.
        assert!(!alpha_is_opacity(&image(0, 0)));
        assert!(!alpha_is_opacity(&image(7, 0)));
        assert!(!alpha_is_opacity(&image(400, 129)));
        // 2% of the texels half opaque or less: an opacity.
        assert!(alpha_is_opacity(&image(8, 128)));
        assert!(alpha_is_opacity(&image(400, 100)));
        assert!(!alpha_is_opacity(&[]));
        assert!(
            !tga_traits(&tga_bytes(20, 20, &image(7, 0)))
                .unwrap()
                .alpha_channel
        );
        assert!(
            tga_traits(&tga_bytes(20, 20, &image(8, 0)))
                .unwrap()
                .alpha_channel
        );
        // A DXT5 block whose alpha is 240 everywhere, and one at 100.
        let dxt5 = |a: u8| {
            let mut d = vec![a, a, 0, 0, 0, 0, 0, 0];
            d.extend_from_slice(&[0x00, 0xF8, 0x00, 0x00, 0, 0, 0, 0]);
            tpc_bytes(4, 4, 4, 16, 1, &d, "")
        };
        assert!(!tpc_traits(&dxt5(240)).unwrap().alpha_channel);
        assert!(tpc_traits(&dxt5(100)).unwrap().alpha_channel);
    }

    #[test]
    fn a_bump_mapped_texture_is_not_additive() {
        for key in ["bumpmaptexture", "bumpyshinytexture"] {
            let t = TextureTraits::from_txi(true, &kv(&[("blending", "additive"), (key, "x_b")]));
            assert_eq!(t.blending, Blending::Default, "{key}");
            assert!(t.alpha_is_mask, "{key}");
            // The order of the directives does not matter.
            let t = TextureTraits::from_txi(true, &kv(&[(key, "x_b"), ("blending", "additive")]));
            assert_eq!(t.blending, Blending::Default, "{key}");
        }
        // An environment map alone keeps additive (glass and windows).
        let t = TextureTraits::from_txi(
            true,
            &kv(&[("blending", "additive"), ("envmaptexture", "CM_x")]),
        );
        assert_eq!(t.blending, Blending::Additive);
        // An empty bump map names nothing; punch-through is untouched.
        let t = TextureTraits::from_txi(
            true,
            &kv(&[("blending", "additive"), ("bumpmaptexture", "")]),
        );
        assert_eq!(t.blending, Blending::Additive);
        let t = TextureTraits::from_txi(
            true,
            &kv(&[("blending", "punchthrough"), ("bumpmaptexture", "x_b")]),
        );
        assert_eq!(t.blending, Blending::PunchThrough);
    }

    #[test]
    fn blending_values_are_case_sensitive_keys_are_not() {
        let blend = |v: &str| TextureTraits::from_txi(true, &kv(&[("blending", v)])).blending;
        assert_eq!(blend("additive"), Blending::Additive);
        assert_eq!(blend("punchthrough"), Blending::PunchThrough);
        // The value is trimmed (a CR or spaces), never case-folded.
        assert_eq!(blend("additive\r"), Blending::Additive);
        assert_eq!(blend("  punchthrough "), Blending::PunchThrough);
        for v in [
            "Additive",
            "ADDITIVE",
            "Punchthrough",
            "PUNCHTHROUGH",
            "add",
        ] {
            assert_eq!(blend(v), Blending::Default, "{v}");
        }
        // Keys reach `from_txi` lower-cased by the TXI parser, so a key
        // written `Blending` is still recognised.
        let txi = cotoroid_formats::tpc::Txi::parse(b"Blending additive\r\nBUMPMAPTEXTURE x\r\n");
        let pairs: Vec<(String, String)> = txi
            .entries
            .iter()
            .map(|e| (e.key.clone(), e.value.clone()))
            .collect();
        let t = TextureTraits::from_txi(true, &pairs);
        // Recognised: the bump map is seen too (and overrides additive).
        assert!(t.alpha_is_mask);
        assert_eq!(t.blending, Blending::Default);
        let txi = cotoroid_formats::tpc::Txi::parse(b"Blending additive\r\n");
        let pairs: Vec<(String, String)> = txi
            .entries
            .iter()
            .map(|e| (e.key.clone(), e.value.clone()))
            .collect();
        assert_eq!(
            TextureTraits::from_txi(true, &pairs).blending,
            Blending::Additive
        );
    }
    #[test]
    fn traits_read_blending_masks_and_decal_from_the_txi() {
        let plain = TextureTraits::from_txi(true, &[]);
        assert_eq!(
            plain,
            TextureTraits {
                alpha_channel: true,
                ..TextureTraits::default()
            }
        );
        let t = TextureTraits::from_txi(false, &kv(&[("blending", "additive"), ("decal", "1")]));
        assert_eq!(t.blending, Blending::Additive);
        assert!(t.decal && !t.alpha_is_mask && !t.alpha_channel);
        let t = TextureTraits::from_txi(true, &kv(&[("blending", "punchthrough")]));
        assert_eq!(t.blending, Blending::PunchThrough);
        for key in ["envmaptexture", "bumpyshinytexture", "bumpmaptexture"] {
            let t = TextureTraits::from_txi(true, &kv(&[(key, "CM_x")]));
            assert!(t.alpha_is_mask, "{key}");
        }
        // An empty value names nothing; decal 0 is off; unknown blending is default.
        let t = TextureTraits::from_txi(
            true,
            &kv(&[("envmaptexture", ""), ("decal", "0"), ("blending", "bogus")]),
        );
        assert_eq!(
            t,
            TextureTraits {
                alpha_channel: true,
                ..TextureTraits::default()
            }
        );
    }

    #[test]
    fn size_mismatch_is_an_error() {
        assert!(encode_png(2, 2, &[0; 4]).is_err());
        assert!(encode_png(0, 1, &[]).is_err());
    }

    #[test]
    fn encoding_is_deterministic() {
        let rgba: Vec<u8> = (0..64).map(|i| (i * 7) as u8).collect();
        let a = encode_png(4, 4, &rgba).unwrap().0;
        let b = encode_png(4, 4, &rgba).unwrap().0;
        assert_eq!(a, b);
    }
}
