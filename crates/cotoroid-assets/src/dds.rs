// SPDX-License-Identifier: GPL-3.0-or-later

//! DDS files with the DX10 header: the container of the texture cache
//! (converter version 19, ADR-0004).
//!
//! The writer always emits the layout Godot's DDS loader reads for BC1, BC3,
//! BC7 and RGBA8, 2D or cube map, with a **full mip chain down to 1x1**:
//!
//! ```text
//! "DDS "  DDS_HEADER (124 bytes)  DDS_HEADER_DXT10 (20 bytes)  data
//! data = for each face (1 or 6): for each mip level, top first:
//!          ceil(w/4)*ceil(h/4) blocks (8 bytes BC1, 16 BC3/BC7)  or  w*h*4 bytes
//! ```
//!
//! Rows are top first. The reader is strict: it accepts exactly what the
//! writer produces (and nothing it cannot size-check against the input before
//! allocating) and never panics on garbage.

use crate::AssetError;
use crate::bc::{Encoder, decode_level};

/// Magic at the start of every DDS file.
const MAGIC: &[u8; 4] = b"DDS ";
/// Bytes of the magic, `DDS_HEADER` and `DDS_HEADER_DXT10`.
pub const HEADER_LEN: usize = 4 + 124 + 20;
/// Largest side the reader accepts.
pub const MAX_DIMENSION: u32 = 16384;

const DDSD_CAPS: u32 = 0x1;
const DDSD_HEIGHT: u32 = 0x2;
const DDSD_WIDTH: u32 = 0x4;
const DDSD_PIXELFORMAT: u32 = 0x1000;
const DDSD_MIPMAPCOUNT: u32 = 0x20000;
const DDSD_PITCH: u32 = 0x8;
const DDSD_LINEARSIZE: u32 = 0x80000;
const DDPF_FOURCC: u32 = 0x4;
const DDSCAPS_COMPLEX: u32 = 0x8;
const DDSCAPS_TEXTURE: u32 = 0x1000;
const DDSCAPS_MIPMAP: u32 = 0x400000;
const DDSCAPS2_CUBEMAP_ALL: u32 = 0x200 | 0xFC00;
const DIMENSION_TEXTURE2D: u32 = 3;
const MISC_TEXTURECUBE: u32 = 0x4;

/// How the pixels of a cache texture are stored (`stored_format` in the
/// index).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum StoredFormat {
    /// BC1 (DXT1): an opaque DXT1 TPC copied through.
    Bc1,
    /// BC3 (DXT5): a DXT5 TPC copied through.
    Bc3,
    /// BC7: every encoded source.
    Bc7,
    /// Uncompressed RGBA8.
    Rgba8,
}

impl StoredFormat {
    /// The index/name form: `bc1`, `bc3`, `bc7`, `rgba8`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Bc1 => "bc1",
            Self::Bc3 => "bc3",
            Self::Bc7 => "bc7",
            Self::Rgba8 => "rgba8",
        }
    }

    /// DXGI format code; `srgb` picks the `_SRGB` variant.
    #[must_use]
    pub fn dxgi(self, srgb: bool) -> u32 {
        let linear = match self {
            Self::Bc1 => 71,
            Self::Bc3 => 77,
            Self::Bc7 => 98,
            Self::Rgba8 => 28,
        };
        linear + u32::from(srgb)
    }

    fn from_dxgi(code: u32) -> Option<(Self, bool)> {
        let (f, srgb) = match code {
            71 | 72 => (Self::Bc1, code == 72),
            77 | 78 => (Self::Bc3, code == 78),
            98 | 99 => (Self::Bc7, code == 99),
            28 | 29 => (Self::Rgba8, code == 29),
            _ => return None,
        };
        Some((f, srgb))
    }

    /// Bytes of one level of this size.
    #[must_use]
    pub fn level_len(self, width: u32, height: u32) -> u64 {
        let (w, h) = (u64::from(width), u64::from(height));
        match self {
            Self::Rgba8 => w * h * 4,
            Self::Bc1 => w.div_ceil(4) * h.div_ceil(4) * 8,
            Self::Bc3 | Self::Bc7 => w.div_ceil(4) * h.div_ceil(4) * 16,
        }
    }
}

/// Levels in a full mip chain down to 1x1.
#[must_use]
pub fn full_chain_len(width: u32, height: u32) -> u32 {
    32 - width.max(height).max(1).leading_zeros()
}

/// Size of level `level` of a chain starting at `width` x `height`.
#[must_use]
pub fn level_dims(width: u32, height: u32, level: u32) -> (u32, u32) {
    let s = level.min(31);
    ((width >> s).max(1), (height >> s).max(1))
}

/// A decoded DDS container (no pixel decoding, just the levels' bytes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dds {
    /// Pixel format.
    pub format: StoredFormat,
    /// Whether the DXGI code was an `_SRGB` one.
    pub srgb: bool,
    /// Width of the top level.
    pub width: u32,
    /// Height of the top level.
    pub height: u32,
    /// `faces[face][level]` bytes: one face, or six for a cube map.
    pub faces: Vec<Vec<Vec<u8>>>,
}

impl Dds {
    /// Number of mip levels per face.
    #[must_use]
    pub fn mips(&self) -> u32 {
        self.faces.first().map_or(0, |f| f.len() as u32)
    }

    /// Whether this is a six-face cube map.
    #[must_use]
    pub fn is_cube(&self) -> bool {
        self.faces.len() == 6
    }

    /// Decodes one level of one face to top-row-first RGBA8 (BC formats
    /// through the `block_compression` decoder). `None` for a level or face
    /// that does not exist.
    #[must_use]
    pub fn decode_rgba8(&self, face: usize, level: u32) -> Option<Vec<u8>> {
        let bytes = self.faces.get(face)?.get(level as usize)?;
        let (w, h) = level_dims(self.width, self.height, level);
        let encoder = match self.format {
            StoredFormat::Rgba8 => return Some(bytes.clone()),
            StoredFormat::Bc1 => Encoder::Bc1,
            StoredFormat::Bc3 => Encoder::Bc3,
            // The preset is irrelevant to decoding.
            StoredFormat::Bc7 => Encoder::Bc7 { alpha: true },
        };
        let px = decode_level(encoder, bytes, w, h);
        (!px.is_empty()).then_some(px)
    }

    /// Serialises the container. Every face must hold the same number of
    /// levels, a full chain, with the byte lengths the format needs.
    ///
    /// # Errors
    ///
    /// [`AssetError::Dds`] when the levels do not fit the format.
    pub fn write(&self) -> Result<Vec<u8>, AssetError> {
        let bad = |m: &str| AssetError::Dds(m.to_owned());
        if !(self.faces.len() == 1 || self.faces.len() == 6) {
            return Err(bad("a texture has 1 or 6 faces"));
        }
        let mips = self.mips();
        if self.width == 0
            || self.height == 0
            || self.width > MAX_DIMENSION
            || self.height > MAX_DIMENSION
            || mips != full_chain_len(self.width, self.height)
        {
            return Err(bad("size or mip count does not describe a full chain"));
        }
        let cube = self.is_cube();
        // Godot checks the top level's size against `pitchOrLinearSize`: the
        // byte size of the top level for a block format (LINEARSIZE), the
        // bytes of one row for RGBA8 (PITCH).
        let (size_flag, pitch) = if self.format == StoredFormat::Rgba8 {
            (DDSD_PITCH, self.width.saturating_mul(4))
        } else {
            let len = self.format.level_len(self.width, self.height);
            (
                DDSD_LINEARSIZE,
                u32::try_from(len).map_err(|_| bad("top level too large"))?,
            )
        };
        let mut out = Vec::with_capacity(HEADER_LEN);
        out.extend_from_slice(MAGIC);
        let mut u32s = |v: &[u32]| {
            for x in v {
                out.extend_from_slice(&x.to_le_bytes());
            }
        };
        u32s(&[
            124,
            DDSD_CAPS | DDSD_HEIGHT | DDSD_WIDTH | DDSD_PIXELFORMAT | DDSD_MIPMAPCOUNT | size_flag,
            self.height,
            self.width,
            pitch,
            0,
            mips,
        ]);
        u32s(&[0; 11]);
        // DDS_PIXELFORMAT: size, flags, fourCC "DX10", 5 unused.
        u32s(&[32, DDPF_FOURCC, u32::from_le_bytes(*b"DX10"), 0, 0, 0, 0, 0]);
        u32s(&[
            DDSCAPS_TEXTURE | DDSCAPS_MIPMAP | DDSCAPS_COMPLEX,
            if cube { DDSCAPS2_CUBEMAP_ALL } else { 0 },
            0,
            0,
            0,
        ]);
        u32s(&[
            self.format.dxgi(self.srgb),
            DIMENSION_TEXTURE2D,
            if cube { MISC_TEXTURECUBE } else { 0 },
            1,
            0,
        ]);
        for face in &self.faces {
            if face.len() as u32 != mips {
                return Err(bad("faces differ in level count"));
            }
            for (level, bytes) in face.iter().enumerate() {
                let (w, h) = level_dims(self.width, self.height, level as u32);
                if bytes.len() as u64 != self.format.level_len(w, h) {
                    return Err(bad("a level has the wrong byte length"));
                }
                out.extend_from_slice(bytes);
            }
        }
        Ok(out)
    }

    /// Parses a DDS file in exactly the form [`write`](Self::write) produces.
    ///
    /// # Errors
    ///
    /// [`AssetError::Dds`] for anything else, including truncated or oversized
    /// input. Never panics, and allocates only after the sizes are checked
    /// against `bytes`.
    pub fn read(bytes: &[u8]) -> Result<Self, AssetError> {
        let bad = |m: &str| AssetError::Dds(m.to_owned());
        if bytes.len() < HEADER_LEN || &bytes[..4] != MAGIC {
            return Err(bad("not a DDS file with a DX10 header"));
        }
        let at = |i: usize| {
            let o = 4 + i * 4;
            u32::from_le_bytes([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]])
        };
        // Header words: 0 size, 1 flags, 2 height, 3 width, 4 pitch, 5 depth,
        // 6 mips, 7..18 reserved, 18 pf size, 19 pf flags, 20 fourcc,
        // 21..26 pf masks, 26 caps, 27 caps2, 28..31, then DXT10 at 31..36.
        if at(0) != 124 || at(18) != 32 || at(19) & DDPF_FOURCC == 0 || at(20) != 0x3031_5844 {
            return Err(bad("unsupported header"));
        }
        let (height, width, mips) = (at(2), at(3), at(6));
        if width == 0 || height == 0 || width > MAX_DIMENSION || height > MAX_DIMENSION {
            return Err(bad("bad size"));
        }
        if mips != full_chain_len(width, height) {
            return Err(bad("not a full mip chain"));
        }
        let (format, srgb) =
            StoredFormat::from_dxgi(at(31)).ok_or_else(|| bad("unsupported DXGI format"))?;
        let cube = at(27) == DDSCAPS2_CUBEMAP_ALL;
        if !cube && at(27) != 0 {
            return Err(bad("unsupported caps2"));
        }
        if at(32) != DIMENSION_TEXTURE2D
            || at(33) != if cube { MISC_TEXTURECUBE } else { 0 }
            || at(34) != 1
        {
            return Err(bad("unsupported DXT10 header"));
        }
        let face_count = if cube { 6_usize } else { 1 };
        let mut per_face = 0_u64;
        for level in 0..mips {
            let (w, h) = level_dims(width, height, level);
            per_face += format.level_len(w, h);
        }
        let total = per_face * face_count as u64;
        if (bytes.len() - HEADER_LEN) as u64 != total {
            return Err(bad("data length does not match the header"));
        }
        let mut pos = HEADER_LEN;
        let mut faces = Vec::with_capacity(face_count);
        for _ in 0..face_count {
            let mut levels = Vec::with_capacity(mips as usize);
            for level in 0..mips {
                let (w, h) = level_dims(width, height, level);
                let len = format.level_len(w, h) as usize;
                levels.push(bytes[pos..pos + len].to_vec());
                pos += len;
            }
            faces.push(levels);
        }
        Ok(Self {
            format,
            srgb,
            width,
            height,
            faces,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn sample(format: StoredFormat, w: u32, h: u32, faces: usize) -> Dds {
        let mips = full_chain_len(w, h);
        let faces = (0..faces)
            .map(|f| {
                (0..mips)
                    .map(|l| {
                        let (lw, lh) = level_dims(w, h, l);
                        vec![(f * 16 + l as usize) as u8; format.level_len(lw, lh) as usize]
                    })
                    .collect()
            })
            .collect();
        Dds {
            format,
            srgb: true,
            width: w,
            height: h,
            faces,
        }
    }

    #[test]
    fn write_then_read_round_trips() {
        for format in [
            StoredFormat::Bc1,
            StoredFormat::Bc3,
            StoredFormat::Bc7,
            StoredFormat::Rgba8,
        ] {
            for (w, h, faces) in [(8, 4, 1), (1, 1, 1), (16, 16, 6), (6, 10, 1)] {
                let d = sample(format, w, h, faces);
                let bytes = d.write().unwrap();
                assert_eq!(Dds::read(&bytes).unwrap(), d, "{format:?} {w}x{h}");
            }
        }
    }

    #[test]
    fn header_fields_follow_the_contract() {
        let bytes = sample(StoredFormat::Bc7, 8, 8, 6).write().unwrap();
        assert_eq!(&bytes[..4], b"DDS ");
        let word = |i: usize| u32::from_le_bytes(bytes[4 + i * 4..8 + i * 4].try_into().unwrap());
        assert_eq!(word(0), 124);
        assert_eq!(word(2), 8);
        assert_eq!(word(6), 4, "mips of 8x8");
        assert_eq!(word(20), u32::from_le_bytes(*b"DX10"));
        assert_eq!(word(26), 0x1000 | 0x400000 | 0x8);
        assert_eq!(word(27), 0xFE00, "cube flags");
        assert_eq!(word(31), 99, "BC7 sRGB");
        assert_eq!(word(33), 4, "cube misc flag");
        assert_eq!(StoredFormat::Bc1.dxgi(false), 71);
        assert_eq!(StoredFormat::Bc3.dxgi(true), 78);
        assert_eq!(StoredFormat::Rgba8.dxgi(false), 28);
    }

    #[test]
    fn bad_levels_are_refused_by_the_writer() {
        let mut d = sample(StoredFormat::Bc1, 8, 8, 1);
        d.faces[0][1].pop();
        assert!(d.write().is_err());
        let mut d = sample(StoredFormat::Bc1, 8, 8, 1);
        d.faces[0].pop();
        assert!(d.write().is_err());
        let mut d = sample(StoredFormat::Bc1, 8, 8, 1);
        d.faces.push(d.faces[0].clone());
        assert!(d.write().is_err());
    }

    #[test]
    fn truncated_and_extended_files_are_refused() {
        let bytes = sample(StoredFormat::Bc3, 8, 8, 1).write().unwrap();
        assert!(Dds::read(&bytes[..bytes.len() - 1]).is_err());
        let mut longer = bytes.clone();
        longer.push(0);
        assert!(Dds::read(&longer).is_err());
        assert!(Dds::read(&[]).is_err());
    }

    proptest! {
        #[test]
        fn garbage_never_panics(data in proptest::collection::vec(any::<u8>(), 0..400)) {
            let _ = Dds::read(&data);
        }

        #[test]
        fn mutated_headers_never_panic(
            at in 0usize..HEADER_LEN,
            val in any::<u8>(),
            cut in 0usize..200,
        ) {
            let mut bytes = sample(StoredFormat::Bc1, 8, 8, 6).write().unwrap();
            bytes[at] = val;
            bytes.truncate(bytes.len() - cut.min(bytes.len()));
            let _ = Dds::read(&bytes);
        }
    }
}
