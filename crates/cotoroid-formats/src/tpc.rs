// SPDX-License-Identifier: GPL-3.0-or-later

//! TPC textures (BioWare's own texture container) and the trailing TXI text.
//!
//! Layout: a 128-byte header, the pixel data of every layer and mip level,
//! then the TXI text (the rest of the file).
//!
//! * `data_size == 0`: uncompressed, `encoding` 1 = greyscale (1 byte per
//!   pixel), 2 = RGB (3 bytes, R G B order), 4 = RGBA (4 bytes, R G B A).
//! * `data_size != 0`: S3TC compressed; `encoding` 2 = DXT1, 4 = DXT5, and
//!   `data_size` is the byte length of mip 0 of one layer.
//! * `height == 6 * width`: a cube map of six `width x width` faces stored
//!   one after another, each with its own mip chain.
//!
//! This is an original implementation from the layout that xoreos, reone and
//! KotOR.js agree on; where they disagree, `specs/formats/tpc-tga.md` records
//! the choice made here.
//!
//! **Orientation:** the file stores rows bottom row first (the OpenGL
//! convention; xoreos treats TPC and bottom-left TGA data identically).
//! [`Tpc::decode_rgba8`] flips to top-row-first; use
//! [`Tpc::decode_rgba8_file_order`] for the raw order.
//!
//! The reader never panics: all sizes are checked against the input with
//! `u64` arithmetic before anything is allocated.

use crate::text;

/// Size of the TPC header.
pub const HEADER_LEN: usize = 128;
/// Largest accepted width or height (of one image or cube face).
pub const MAX_DIMENSION: u32 = 16384;
/// Largest RGBA8 image [`Tpc::decode_rgba8`] will produce, in bytes.
pub const MAX_DECODED_BYTES: u64 = 256 << 20;
/// Number of faces in a cube map.
pub const CUBE_FACES: u32 = 6;

/// Errors from reading or decoding a TPC.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum TpcError {
    /// The input ends before the named part is complete.
    #[error("TPC truncated while reading {what}: need {needed} bytes, have {available}")]
    Truncated {
        /// What was being read.
        what: &'static str,
        /// Total bytes the input must have to contain the part.
        needed: u64,
        /// Bytes the input has.
        available: u64,
    },
    /// Width or height is zero.
    #[error("TPC has a zero dimension ({width}x{height})")]
    ZeroDimension {
        /// Header width.
        width: u32,
        /// Header height.
        height: u32,
    },
    /// A dimension exceeds [`MAX_DIMENSION`].
    #[error("TPC dimensions {width}x{height} exceed the limit of {MAX_DIMENSION}")]
    DimensionsTooLarge {
        /// Header width.
        width: u32,
        /// Header height.
        height: u32,
    },
    /// The encoding byte is not 1, 2 or 4 (12, the Xbox swizzled BGRA
    /// layout, is also refused).
    #[error("unsupported TPC encoding {0}")]
    UnsupportedEncoding(u8),
    /// The encoding cannot be S3TC compressed (only RGB and RGBA can).
    #[error("TPC encoding {encoding} cannot be compressed (data size {data_size})")]
    BadCompressedEncoding {
        /// Encoding byte.
        encoding: u8,
        /// Header data size.
        data_size: u32,
    },
    /// The header's data size is smaller than mip 0 needs.
    #[error("TPC data size {data_size} is smaller than the {expected} bytes mip 0 needs")]
    DataSizeTooSmall {
        /// Header data size.
        data_size: u32,
        /// Bytes mip 0 of one layer needs.
        expected: u64,
    },
    /// The requested layer or mip level does not exist.
    #[error("TPC has no layer {layer} mip {mip}")]
    NoSuchMip {
        /// Requested layer.
        layer: u32,
        /// Requested mip level.
        mip: u32,
    },
    /// The decoded image would exceed [`MAX_DECODED_BYTES`].
    #[error("decoded image {width}x{height} exceeds the size limit")]
    ImageTooLarge {
        /// Image width.
        width: u32,
        /// Image height.
        height: u32,
    },
}

/// The encoding byte of the header.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum TpcEncoding {
    /// `1`: greyscale (uncompressed only).
    Greyscale,
    /// `2`: RGB (uncompressed) or DXT1 (compressed).
    Rgb,
    /// `4`: RGBA (uncompressed) or DXT5 (compressed).
    Rgba,
}

impl TpcEncoding {
    /// The header byte for this encoding.
    #[must_use]
    pub fn to_byte(self) -> u8 {
        match self {
            Self::Greyscale => 1,
            Self::Rgb => 2,
            Self::Rgba => 4,
        }
    }

    /// Decode a header byte; `None` for anything but 1, 2 and 4.
    #[must_use]
    pub fn from_byte(byte: u8) -> Option<Self> {
        match byte {
            1 => Some(Self::Greyscale),
            2 => Some(Self::Rgb),
            4 => Some(Self::Rgba),
            _ => None,
        }
    }
}

/// The pixel format of the stored data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum TpcFormat {
    /// Uncompressed 8-bit greyscale.
    Greyscale,
    /// Uncompressed 24-bit RGB (byte order R, G, B).
    Rgb,
    /// Uncompressed 32-bit RGBA (byte order R, G, B, A).
    Rgba,
    /// S3TC DXT1, 8 bytes per 4x4 block.
    Dxt1,
    /// S3TC DXT5, 16 bytes per 4x4 block.
    Dxt5,
}

impl TpcFormat {
    /// `true` for the S3TC formats.
    #[must_use]
    pub fn is_compressed(self) -> bool {
        matches!(self, Self::Dxt1 | Self::Dxt5)
    }

    /// Whether the format carries an alpha channel.
    #[must_use]
    pub fn has_alpha(self) -> bool {
        matches!(self, Self::Rgba | Self::Dxt5)
    }

    /// A short lower-case name (`"dxt1"`, `"rgb"`, ...).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Greyscale => "greyscale",
            Self::Rgb => "rgb",
            Self::Rgba => "rgba",
            Self::Dxt1 => "dxt1",
            Self::Dxt5 => "dxt5",
        }
    }

    /// Bytes per pixel for uncompressed formats.
    fn bytes_per_pixel(self) -> Option<u64> {
        match self {
            Self::Greyscale => Some(1),
            Self::Rgb => Some(3),
            Self::Rgba => Some(4),
            Self::Dxt1 | Self::Dxt5 => None,
        }
    }

    /// Bytes per 4x4 block for compressed formats.
    fn block_bytes(self) -> Option<u64> {
        match self {
            Self::Dxt1 => Some(8),
            Self::Dxt5 => Some(16),
            _ => None,
        }
    }

    /// Byte length of one mip of the given size. Compressed mips occupy
    /// whole blocks, so a 1x1 mip still takes 8 or 16 bytes.
    fn mip_len(self, width: u32, height: u32) -> u64 {
        let (w, h) = (u64::from(width), u64::from(height));
        match (self.bytes_per_pixel(), self.block_bytes()) {
            (Some(bpp), _) => w * h * bpp,
            (None, Some(block)) => w.div_ceil(4) * h.div_ceil(4) * block,
            (None, None) => 0,
        }
    }
}

impl std::fmt::Display for TpcFormat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// Number of levels in a full mip chain down to 1x1.
fn full_chain_len(width: u32, height: u32) -> u32 {
    32 - width.max(height).max(1).leading_zeros()
}

/// Width and height of mip `level`.
fn mip_dims(width: u32, height: u32, level: u32) -> (u32, u32) {
    let shift = level.min(31);
    ((width >> shift).max(1), (height >> shift).max(1))
}

/// Validated header plus derived layout.
#[derive(Debug, Clone, Copy)]
struct Layout {
    data_size: u32,
    alpha_test: f32,
    header_height: u32,
    width: u32,
    height: u32,
    encoding: TpcEncoding,
    format: TpcFormat,
    header_mip_count: u8,
    mip_count: u32,
    layer_count: u32,
    /// Stored length of mip 0 of one layer.
    mip0_len: u64,
    /// Length of mip 0 computed from the dimensions.
    mip0_expected: u64,
    /// Length of the mip chain of one layer.
    layer_len: u64,
}

impl Layout {
    fn pixel_bytes(&self) -> u64 {
        self.layer_len * u64::from(self.layer_count)
    }

    fn parse(bytes: &[u8]) -> Result<Self, TpcError> {
        if bytes.len() < HEADER_LEN {
            return Err(TpcError::Truncated {
                what: "header",
                needed: HEADER_LEN as u64,
                available: bytes.len() as u64,
            });
        }
        let u32_at = |at: usize| {
            u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
        };
        let u16_at = |at: usize| u32::from(u16::from_le_bytes([bytes[at], bytes[at + 1]]));
        let data_size = u32_at(0);
        let alpha_test = f32::from_bits(u32_at(4));
        let header_width = u16_at(8);
        let header_height = u16_at(10);
        let encoding_byte = bytes[12];
        let header_mip_count = bytes[13];

        if header_width == 0 || header_height == 0 {
            return Err(TpcError::ZeroDimension {
                width: header_width,
                height: header_height,
            });
        }
        // A cube map is six square faces stacked vertically.
        let cube = header_height == header_width * CUBE_FACES;
        let (width, height, layer_count) = if cube {
            (header_width, header_width, CUBE_FACES)
        } else {
            (header_width, header_height, 1)
        };
        if width > MAX_DIMENSION || height > MAX_DIMENSION {
            return Err(TpcError::DimensionsTooLarge {
                width: header_width,
                height: header_height,
            });
        }

        let encoding = TpcEncoding::from_byte(encoding_byte)
            .ok_or(TpcError::UnsupportedEncoding(encoding_byte))?;
        let compressed = data_size != 0;
        let format = match (compressed, encoding) {
            (false, TpcEncoding::Greyscale) => TpcFormat::Greyscale,
            (false, TpcEncoding::Rgb) => TpcFormat::Rgb,
            (false, TpcEncoding::Rgba) => TpcFormat::Rgba,
            (true, TpcEncoding::Rgb) => TpcFormat::Dxt1,
            (true, TpcEncoding::Rgba) => TpcFormat::Dxt5,
            (true, TpcEncoding::Greyscale) => {
                return Err(TpcError::BadCompressedEncoding {
                    encoding: encoding_byte,
                    data_size,
                });
            }
        };

        // Header mip count 0 is read as 1 (reone and KotOR.js do), and the
        // chain stops at 1x1 (xoreos does).
        let mip_count = u32::from(header_mip_count)
            .max(1)
            .min(full_chain_len(width, height));

        let mip0_expected = format.mip_len(width, height);
        let mip0_len = if compressed {
            if u64::from(data_size) < mip0_expected {
                return Err(TpcError::DataSizeTooSmall {
                    data_size,
                    expected: mip0_expected,
                });
            }
            u64::from(data_size)
        } else {
            mip0_expected
        };
        let mut tail_len = 0_u64;
        for level in 1..mip_count {
            let (w, h) = mip_dims(width, height, level);
            tail_len += format.mip_len(w, h);
        }
        let mut mip0_len = mip0_len;
        let available = (bytes.len() - HEADER_LEN) as u64;
        // A few tiny textures state a `data_size` larger than their mip 0
        // needs and then do not have room for the whole chain that follows.
        // When the chain computed from the dimensions fits but the one using
        // `data_size` does not, the dimensions win.
        if compressed
            && mip0_len > mip0_expected
            && (mip0_len + tail_len) * u64::from(layer_count) > available
            && (mip0_expected + tail_len) * u64::from(layer_count) <= available
        {
            mip0_len = mip0_expected;
        }
        let layer_len = mip0_len + tail_len;

        let layout = Self {
            data_size,
            alpha_test,
            header_height,
            width,
            height,
            encoding,
            format,
            header_mip_count,
            mip_count,
            layer_count,
            mip0_len,
            mip0_expected,
            layer_len,
        };
        let needed = HEADER_LEN as u64 + layout.pixel_bytes();
        if (bytes.len() as u64) < needed {
            return Err(TpcError::Truncated {
                what: "pixel data",
                needed,
                available: bytes.len() as u64,
            });
        }
        Ok(layout)
    }

    /// Byte length of mip `level` as stored.
    fn stored_mip_len(&self, level: u32) -> u64 {
        if level == 0 {
            self.mip0_len
        } else {
            let (w, h) = mip_dims(self.width, self.height, level);
            self.format.mip_len(w, h)
        }
    }
}

/// Cheap summary of a TPC; see [`TpcInfo::parse`] and [`Tpc::info`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TpcInfo {
    /// Image (or cube face) width.
    pub width: u32,
    /// Image (or cube face) height.
    pub height: u32,
    /// Pixel format.
    pub format: TpcFormat,
    /// Header encoding.
    pub encoding: TpcEncoding,
    /// Header data size (0 for uncompressed).
    pub data_size: u32,
    /// Alpha-test value from the header.
    pub alpha_test: f32,
    /// Mip levels per layer actually in the file (see the spec).
    pub mip_count: u32,
    /// Mip count byte as stored in the header.
    pub header_mip_count: u8,
    /// 1, or 6 for a cube map.
    pub layer_count: u32,
    /// `false` if a compressed file's `data_size` differs from what the
    /// dimensions require for mip 0: larger (the extra bytes are kept as
    /// padding) or, in the few tiny files whose chain only fits the
    /// dimension-derived size, the chain from the dimensions is used instead.
    pub data_size_matches: bool,
    /// Bytes of pixel data, all layers and mips.
    pub pixel_bytes: u64,
    /// Bytes after the pixel data (the TXI).
    pub txi_len: usize,
    /// `true` if the trailing bytes hold anything but whitespace and NULs.
    pub has_txi: bool,
}

impl TpcInfo {
    /// Validate the header and layout of `bytes` without copying any pixels.
    ///
    /// # Errors
    ///
    /// The same errors as [`Tpc::parse`].
    pub fn parse(bytes: &[u8]) -> Result<Self, TpcError> {
        let layout = Layout::parse(bytes)?;
        // `Layout::parse` proved the pixel data fits in `bytes`.
        let end = HEADER_LEN + usize::try_from(layout.pixel_bytes()).unwrap_or(0);
        let txi = bytes.get(end..).unwrap_or(&[]);
        Ok(Self::from_layout(&layout, txi))
    }

    fn from_layout(layout: &Layout, txi: &[u8]) -> Self {
        Self {
            width: layout.width,
            height: layout.height,
            format: layout.format,
            encoding: layout.encoding,
            data_size: layout.data_size,
            alpha_test: layout.alpha_test,
            mip_count: layout.mip_count,
            header_mip_count: layout.header_mip_count,
            layer_count: layout.layer_count,
            data_size_matches: layout.data_size == 0
                || u64::from(layout.data_size) == layout.mip0_expected,
            pixel_bytes: layout.pixel_bytes(),
            txi_len: txi.len(),
            has_txi: txi.iter().any(|b| !b.is_ascii_whitespace() && *b != 0),
        }
    }
}

/// A decoded RGBA8 image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rgba8Image {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// `width * height * 4` bytes, R G B A. Row order is documented on the
    /// function that produced the image.
    pub pixels: Vec<u8>,
}

impl Rgba8Image {
    /// Reverse the row order in place.
    pub fn flip_vertical(&mut self) {
        let row = self.width as usize * 4;
        if row == 0 {
            return;
        }
        let rows = self.pixels.len() / row;
        for y in 0..rows / 2 {
            let (head, tail) = self.pixels.split_at_mut((rows - 1 - y) * row);
            head[y * row..(y + 1) * row].swap_with_slice(&mut tail[..row]);
        }
    }
}

/// A parsed TPC.
#[derive(Debug, Clone, PartialEq)]
pub struct Tpc {
    /// Header data size: 0 for uncompressed, else the byte length of mip 0
    /// of one layer.
    pub data_size: u32,
    /// The header's float (alpha test / blending value).
    pub alpha_test: f32,
    /// Width of the image, or of one cube face.
    pub width: u32,
    /// Height of the image, or of one cube face (the header height divided
    /// by six for a cube map).
    pub height: u32,
    /// Height exactly as written in the header.
    pub header_height: u32,
    /// Header encoding.
    pub encoding: TpcEncoding,
    /// Pixel format.
    pub format: TpcFormat,
    /// Mip count byte as written in the header.
    pub header_mip_count: u8,
    /// Mip levels per layer in the file: the header count, at least 1 and
    /// at most the length of the full chain down to 1x1.
    pub mip_count: u32,
    /// 1, or 6 for a cube map.
    pub layer_count: u32,
    /// The bytes after the pixel data, exactly as stored (the TXI text,
    /// possibly NUL-terminated).
    pub txi: Vec<u8>,
    /// Pixel data of all layers and mips.
    data: Vec<u8>,
    /// Stored length of mip 0 of one layer.
    mip0_len: u64,
}

impl Tpc {
    /// Parse a TPC file.
    ///
    /// # Errors
    ///
    /// Returns a [`TpcError`] for malformed, truncated or unsupported input.
    /// Never panics.
    pub fn parse(bytes: &[u8]) -> Result<Self, TpcError> {
        let layout = Layout::parse(bytes)?;
        // `Layout::parse` proved the pixel data fits in `bytes`.
        let pixel_bytes =
            usize::try_from(layout.pixel_bytes()).map_err(|_| TpcError::Truncated {
                what: "pixel data",
                needed: layout.pixel_bytes(),
                available: bytes.len() as u64,
            })?;
        let end = HEADER_LEN + pixel_bytes;
        Ok(Self {
            data_size: layout.data_size,
            alpha_test: layout.alpha_test,
            width: layout.width,
            height: layout.height,
            header_height: layout.header_height,
            encoding: layout.encoding,
            format: layout.format,
            header_mip_count: layout.header_mip_count,
            mip_count: layout.mip_count,
            layer_count: layout.layer_count,
            txi: bytes.get(end..).unwrap_or(&[]).to_vec(),
            data: bytes.get(HEADER_LEN..end).unwrap_or(&[]).to_vec(),
            mip0_len: layout.mip0_len,
        })
    }

    fn layout(&self) -> Layout {
        let mut layer_len = self.mip0_len;
        for level in 1..self.mip_count {
            let (w, h) = mip_dims(self.width, self.height, level);
            layer_len += self.format.mip_len(w, h);
        }
        Layout {
            data_size: self.data_size,
            alpha_test: self.alpha_test,
            header_height: self.header_height,
            width: self.width,
            height: self.height,
            encoding: self.encoding,
            format: self.format,
            header_mip_count: self.header_mip_count,
            mip_count: self.mip_count,
            layer_count: self.layer_count,
            mip0_len: self.mip0_len,
            mip0_expected: self.format.mip_len(self.width, self.height),
            layer_len,
        }
    }

    /// Summary of the file; see [`TpcInfo`].
    #[must_use]
    pub fn info(&self) -> TpcInfo {
        TpcInfo::from_layout(&self.layout(), &self.txi)
    }

    /// `true` for a six-face cube map.
    #[must_use]
    pub fn is_cube_map(&self) -> bool {
        self.layer_count == CUBE_FACES && self.header_height == self.width * CUBE_FACES
    }

    /// The pixel data read as the `numx * numy` frames of a `cycle` texture
    /// (`proceduretype cycle` in the TXI), or `None` when it cannot be one.
    ///
    /// The header gives the size of the whole flipbook, but the frames are
    /// not stored as one image: each frame is a `width / numx` by
    /// `height / numy` image with its own mip chain, stored one after another
    /// like the faces of a cube map (xoreos `TPC::checkAnimated`). Files often
    /// say one mip in the header and carry a full chain per frame, with
    /// `data_size` the whole payload (KotOR.js `getCycleMipMapCount`). So the
    /// frames have the full chain when the pixel data is exactly that many
    /// frames' full chains, else the header's count when it is exactly that.
    /// Anything else is an ordinary image (a texture laid out as one image,
    /// whose cycle directives come from a loose `.txi`, has the image's own
    /// chain, which matches neither).
    ///
    /// The returned texture has one layer per frame, in play order.
    /// `None` for a cube map, a grid of fewer than two frames, sides that the
    /// grid does not divide, or pixel data that is not a whole set of frames.
    #[must_use]
    pub fn cycle_frames(&self, numx: u32, numy: u32) -> Option<Self> {
        let frames = numx.checked_mul(numy)?;
        if self.is_cube_map()
            || self.layer_count != 1
            || frames < 2
            || !self.width.is_multiple_of(numx)
            || !self.height.is_multiple_of(numy)
        {
            return None;
        }
        let (width, height) = (self.width / numx, self.height / numy);
        let chain = |mips: u32| -> u64 {
            (0..mips)
                .map(|l| {
                    let (w, h) = mip_dims(width, height, l);
                    self.format.mip_len(w, h)
                })
                .sum()
        };
        let full = full_chain_len(width, height);
        let header = u32::from(self.header_mip_count).clamp(1, full);
        let available = self.data.len() as u64;
        let mip_count = [full, header]
            .into_iter()
            .find(|&m| chain(m) * u64::from(frames) == available)?;
        Some(Self {
            data_size: self.data_size,
            alpha_test: self.alpha_test,
            width,
            height,
            header_height: self.header_height,
            encoding: self.encoding,
            format: self.format,
            header_mip_count: self.header_mip_count,
            mip_count,
            layer_count: frames,
            txi: self.txi.clone(),
            data: self.data.clone(),
            mip0_len: self.format.mip_len(width, height),
        })
    }

    /// Width and height of mip `mip` (`None` if there is no such level).
    #[must_use]
    pub fn mip_dimensions(&self, mip: u32) -> Option<(u32, u32)> {
        (mip < self.mip_count).then(|| mip_dims(self.width, self.height, mip))
    }

    /// Raw stored bytes of one mip of one layer. For mip 0 of a compressed
    /// texture whose `data_size` exceeds what the dimensions need, the slice
    /// includes the padding.
    #[must_use]
    pub fn mip_bytes(&self, layer: u32, mip: u32) -> Option<&[u8]> {
        if layer >= self.layer_count || mip >= self.mip_count {
            return None;
        }
        let layout = self.layout();
        let mut start = u64::from(layer) * layout.layer_len;
        for level in 0..mip {
            start += layout.stored_mip_len(level);
        }
        let len = layout.stored_mip_len(mip);
        let start = usize::try_from(start).ok()?;
        let end = usize::try_from(start as u64 + len).ok()?;
        self.data.get(start..end)
    }

    /// Decode one mip of one layer to RGBA8, **top row first**.
    ///
    /// The file stores the bottom row first; this flips. Greyscale becomes
    /// `R = G = B = v, A = 255`, RGB gets `A = 255`, DXT1 is read as an
    /// opaque RGB format (see the spec for the three-colour mode).
    ///
    /// # Errors
    ///
    /// [`TpcError::NoSuchMip`] for a layer or level that does not exist and
    /// [`TpcError::ImageTooLarge`] when the output would exceed
    /// [`MAX_DECODED_BYTES`].
    pub fn decode_rgba8(&self, layer: u32, mip: u32) -> Result<Rgba8Image, TpcError> {
        let mut image = self.decode_rgba8_file_order(layer, mip)?;
        image.flip_vertical();
        Ok(image)
    }

    /// Like [`decode_rgba8`](Self::decode_rgba8) but in file row order:
    /// **bottom row first**.
    ///
    /// # Errors
    ///
    /// The same as [`decode_rgba8`](Self::decode_rgba8).
    pub fn decode_rgba8_file_order(&self, layer: u32, mip: u32) -> Result<Rgba8Image, TpcError> {
        let (width, height) = self
            .mip_dimensions(mip)
            .ok_or(TpcError::NoSuchMip { layer, mip })?;
        let bytes = self
            .mip_bytes(layer, mip)
            .ok_or(TpcError::NoSuchMip { layer, mip })?;
        let pixels = match self.format {
            TpcFormat::Dxt1 => dxt::decode_dxt1(bytes, width, height, false)?,
            TpcFormat::Dxt5 => dxt::decode_dxt5(bytes, width, height)?,
            raw => decode_raw(raw, bytes, width, height)?,
        };
        Ok(Rgba8Image {
            width,
            height,
            pixels,
        })
    }

    /// Layer 0, mip 0 as RGBA8, top row first.
    ///
    /// # Errors
    ///
    /// See [`decode_rgba8`](Self::decode_rgba8).
    pub fn top_mip_rgba8(&self) -> Result<Rgba8Image, TpcError> {
        self.decode_rgba8(0, 0)
    }

    /// The trailing TXI text as a key/value view.
    #[must_use]
    pub fn txi_view(&self) -> Txi {
        Txi::parse(&self.txi)
    }
}

fn check_decoded_size(width: u32, height: u32) -> Result<usize, TpcError> {
    let bytes = u64::from(width) * u64::from(height) * 4;
    if bytes > MAX_DECODED_BYTES {
        return Err(TpcError::ImageTooLarge { width, height });
    }
    usize::try_from(bytes).map_err(|_| TpcError::ImageTooLarge { width, height })
}

fn decode_raw(
    format: TpcFormat,
    bytes: &[u8],
    width: u32,
    height: u32,
) -> Result<Vec<u8>, TpcError> {
    let out_len = check_decoded_size(width, height)?;
    let bpp = format.bytes_per_pixel().unwrap_or(1) as usize;
    let needed = (out_len / 4) * bpp;
    let Some(src) = bytes.get(..needed) else {
        return Err(TpcError::Truncated {
            what: "mip data",
            needed: needed as u64,
            available: bytes.len() as u64,
        });
    };
    let mut out = Vec::with_capacity(out_len);
    match format {
        TpcFormat::Greyscale => {
            for &v in src {
                out.extend_from_slice(&[v, v, v, 255]);
            }
        }
        TpcFormat::Rgb => {
            for px in src.as_chunks::<3>().0.iter() {
                out.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
        }
        _ => out.extend_from_slice(src),
    }
    Ok(out)
}

/// S3TC (DXT1 and DXT5) block decoders, output RGBA8.
///
/// Rows come out in stream order: block row 0 first, rows within a block in
/// the order DXT defines (top to bottom), so for a TPC the output is
/// bottom-row-first like the file.
pub mod dxt {
    use super::{TpcError, check_decoded_size};

    /// Expand a 5:6:5 colour to 8-bit channels by bit replication.
    fn expand565(c: u16) -> [u8; 3] {
        let r = u32::from(c >> 11) & 0x1F;
        let g = u32::from(c >> 5) & 0x3F;
        let b = u32::from(c) & 0x1F;
        [
            ((r << 3) | (r >> 2)) as u8,
            ((g << 2) | (g >> 4)) as u8,
            ((b << 3) | (b >> 2)) as u8,
        ]
    }

    fn mix(a: [u8; 3], wa: u32, b: [u8; 3], wb: u32, div: u32) -> [u8; 3] {
        let ch = |i: usize| ((wa * u32::from(a[i]) + wb * u32::from(b[i])) / div) as u8;
        [ch(0), ch(1), ch(2)]
    }

    /// Colour palette of one block: four RGBA entries.
    fn color_palette(block: &[u8], force_four: bool, punch_through: bool) -> [[u8; 4]; 4] {
        let c0 = u16::from_le_bytes([block[0], block[1]]);
        let c1 = u16::from_le_bytes([block[2], block[3]]);
        let (e0, e1) = (expand565(c0), expand565(c1));
        let rgba = |c: [u8; 3]| [c[0], c[1], c[2], 255];
        if force_four || c0 > c1 {
            [
                rgba(e0),
                rgba(e1),
                rgba(mix(e0, 2, e1, 1, 3)),
                rgba(mix(e0, 1, e1, 2, 3)),
            ]
        } else {
            let last = if punch_through {
                [0, 0, 0, 0]
            } else {
                [0, 0, 0, 255]
            };
            [rgba(e0), rgba(e1), rgba(mix(e0, 1, e1, 1, 2)), last]
        }
    }

    fn block_count(width: u32, height: u32) -> (usize, usize) {
        (width.div_ceil(4) as usize, height.div_ceil(4) as usize)
    }

    fn check_input(
        data: &[u8],
        width: u32,
        height: u32,
        block_bytes: usize,
    ) -> Result<(usize, usize, usize), TpcError> {
        let out_len = check_decoded_size(width, height)?;
        let (bx, by) = block_count(width, height);
        let needed = (bx as u64) * (by as u64) * block_bytes as u64;
        if (data.len() as u64) < needed {
            return Err(TpcError::Truncated {
                what: "compressed mip data",
                needed,
                available: data.len() as u64,
            });
        }
        Ok((out_len, bx, by))
    }

    /// Decode DXT1 to RGBA8 (`width * height * 4` bytes, stream row order).
    ///
    /// Four-colour mode when `c0 > c1`; otherwise the three-colour mode,
    /// whose fourth entry is black with alpha 255, or transparent black
    /// (alpha 0) when `punch_through` is set. [`Tpc`](super::Tpc) always
    /// decodes with `punch_through = false`.
    ///
    /// # Errors
    ///
    /// Returns [`TpcError::Truncated`] when `data` is too short for the
    /// dimensions and [`TpcError::ImageTooLarge`] for oversized output.
    pub fn decode_dxt1(
        data: &[u8],
        width: u32,
        height: u32,
        punch_through: bool,
    ) -> Result<Vec<u8>, TpcError> {
        let (out_len, bx, by) = check_input(data, width, height, 8)?;
        let mut out = vec![0u8; out_len];
        let stride = width as usize * 4;
        for (block_index, block) in data.as_chunks::<8>().0.iter().take(bx * by).enumerate() {
            let palette = color_palette(block, false, punch_through);
            let indices = u32::from_le_bytes([block[4], block[5], block[6], block[7]]);
            put_block(&mut out, stride, width, height, block_index, bx, |i| {
                palette[((indices >> (2 * i)) & 3) as usize]
            });
        }
        Ok(out)
    }

    /// Decode DXT5 to RGBA8 (`width * height * 4` bytes, stream row order).
    ///
    /// The colour block always uses the four-colour mode. Alpha uses eight
    /// interpolated values when `a0 > a1`, otherwise six plus 0 and 255.
    ///
    /// # Errors
    ///
    /// Returns [`TpcError::Truncated`] when `data` is too short for the
    /// dimensions and [`TpcError::ImageTooLarge`] for oversized output.
    pub fn decode_dxt5(data: &[u8], width: u32, height: u32) -> Result<Vec<u8>, TpcError> {
        let (out_len, bx, by) = check_input(data, width, height, 16)?;
        let mut out = vec![0u8; out_len];
        let stride = width as usize * 4;
        for (block_index, block) in data.as_chunks::<16>().0.iter().take(bx * by).enumerate() {
            let alpha = alpha_palette(block[0], block[1]);
            let mut alpha_bits = 0u64;
            for (i, b) in block[2..8].iter().enumerate() {
                alpha_bits |= u64::from(*b) << (8 * i);
            }
            let palette = color_palette(&block[8..16], true, false);
            let indices = u32::from_le_bytes([block[12], block[13], block[14], block[15]]);
            put_block(&mut out, stride, width, height, block_index, bx, |i| {
                let mut px = palette[((indices >> (2 * i)) & 3) as usize];
                px[3] = alpha[((alpha_bits >> (3 * i)) & 7) as usize];
                px
            });
        }
        Ok(out)
    }

    /// The eight alpha values selected by a DXT5 block's alpha endpoints.
    fn alpha_palette(a0: u8, a1: u8) -> [u8; 8] {
        let (x, y) = (u32::from(a0), u32::from(a1));
        let mut table = [a0, a1, 0, 0, 0, 0, 0, 0];
        if a0 > a1 {
            for k in 1..=6u32 {
                table[k as usize + 1] = (((7 - k) * x + k * y + 3) / 7) as u8;
            }
        } else {
            for k in 1..=4u32 {
                table[k as usize + 1] = (((5 - k) * x + k * y + 2) / 5) as u8;
            }
            table[6] = 0;
            table[7] = 255;
        }
        table
    }

    /// Write the 4x4 block `block_index`, clipped to the image.
    fn put_block(
        out: &mut [u8],
        stride: usize,
        width: u32,
        height: u32,
        block_index: usize,
        blocks_per_row: usize,
        pixel: impl Fn(usize) -> [u8; 4],
    ) {
        let (bx, by) = (block_index % blocks_per_row, block_index / blocks_per_row);
        for y in 0..4usize {
            let py = by * 4 + y;
            if py >= height as usize {
                break;
            }
            for x in 0..4usize {
                let px = bx * 4 + x;
                if px >= width as usize {
                    break;
                }
                let at = py * stride + px * 4;
                if let Some(dst) = out.get_mut(at..at + 4) {
                    dst.copy_from_slice(&pixel(y * 4 + x));
                }
            }
        }
    }
}

/// One directive of a TXI file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TxiEntry {
    /// The first word of the line, lower-cased (ASCII).
    pub key: String,
    /// The rest of the line, trimmed (may be empty).
    pub value: String,
    /// Raw lines that belong to the directive: the `N` data rows after
    /// `upperleftcoords N`, `lowerrightcoords N` and `dbmapping N`.
    pub block: Vec<String>,
}

/// A parsed TXI text: directives in file order. Parsing never fails;
/// unknown or malformed lines are kept as ordinary entries.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Txi {
    /// Directives in file order.
    pub entries: Vec<TxiEntry>,
}

/// Most block rows read for one `upperleftcoords`/`lowerrightcoords`/`dbmapping`.
const MAX_TXI_BLOCK: usize = 1 << 16;

impl Txi {
    /// Parse TXI bytes. The text is cut at the first NUL, decoded as
    /// Windows-1252, and split into lines (`\n`, `\r\n` or `\r`).
    #[must_use]
    pub fn parse(bytes: &[u8]) -> Self {
        let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
        let text = text::decode(&bytes[..end]);
        let mut lines = text
            .split(['\n', '\r'])
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .peekable();
        let mut entries = Vec::new();
        while let Some(line) = lines.next() {
            let (key, value) = match line.split_once(char::is_whitespace) {
                Some((k, v)) => (k, v.trim()),
                None => (line, ""),
            };
            let key = text::ascii_lowercase(key);
            let mut block = Vec::new();
            if matches!(
                key.as_str(),
                "upperleftcoords" | "lowerrightcoords" | "dbmapping"
            ) {
                let count = value
                    .split_whitespace()
                    .next()
                    .and_then(|n| n.parse::<usize>().ok())
                    .unwrap_or(0)
                    .min(MAX_TXI_BLOCK);
                while block.len() < count {
                    match lines.next() {
                        Some(row) => block.push(row.to_string()),
                        None => break,
                    }
                }
            }
            entries.push(TxiEntry {
                key,
                value: value.to_string(),
                block,
            });
        }
        Self { entries }
    }

    /// The value of the first directive named `key` (compared lower-case).
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&str> {
        let key = text::ascii_lowercase(key);
        self.entries
            .iter()
            .find(|e| e.key == key)
            .map(|e| e.value.as_str())
    }

    /// `true` if there are no directives.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}
