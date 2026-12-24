// SPDX-License-Identifier: GPL-3.0-or-later

//! TGA images (the Truevision format KotOR uses for textures, icons and
//! some environment maps).
//!
//! Supported: uncompressed (type 2 true-colour, type 3 greyscale) and
//! run-length encoded (types 10 and 11) images at 8, 16, 24 and 32 bits per
//! pixel (16 only for true-colour; 8-bit "true-colour" is read as greyscale,
//! as xoreos does), the image-descriptor origin bits, an image ID field, and
//! a colour map that is present but unused. Colour-mapped images (types 1 and
//! 9) are refused with a typed error.
//!
//! The output is always RGBA8 with **row 0 at the top of the image**,
//! left-to-right, regardless of how the file stores its rows.
//!
//! The reader never panics. Dimensions are capped and the pixel data is
//! checked against the input length before the output is allocated; see
//! `specs/formats/tpc-tga.md`.

/// Largest accepted width or height.
pub const MAX_DIMENSION: u32 = 16384;
/// Largest accepted pixel count (`width * height`); the RGBA8 output is
/// four times this many bytes (256 MiB).
pub const MAX_PIXELS: u64 = 64 << 20;
/// Size of the fixed TGA header.
pub const HEADER_LEN: usize = 18;

/// Errors from reading a TGA.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum TgaError {
    /// The input ends before the named part is complete.
    #[error(
        "TGA truncated while reading {what} (need {needed} bytes at offset {offset}, have {available})"
    )]
    Truncated {
        /// What was being read.
        what: &'static str,
        /// Offset where the part starts.
        offset: usize,
        /// Bytes required from `offset`.
        needed: u64,
        /// Bytes actually available from `offset`.
        available: usize,
    },
    /// The image type (header byte 2) is not one this reader knows.
    #[error("unsupported TGA image type {0}")]
    UnsupportedImageType(u8),
    /// Colour-mapped images (types 1 and 9) are not supported.
    #[error("colour-mapped TGA images (type {0}) are not supported")]
    UnsupportedColorMapped(u8),
    /// The colour-map type byte is neither 0 nor 1.
    #[error("invalid TGA colour-map type {0}")]
    BadColorMapType(u8),
    /// The bits-per-pixel value is not valid for the image type.
    #[error("unsupported TGA pixel depth {bits_per_pixel} for image type {image_type}")]
    UnsupportedBitsPerPixel {
        /// Image type byte.
        image_type: u8,
        /// Declared bits per pixel.
        bits_per_pixel: u8,
    },
    /// Width or height is zero.
    #[error("TGA has a zero dimension ({width}x{height})")]
    ZeroDimension {
        /// Declared width.
        width: u32,
        /// Declared height.
        height: u32,
    },
    /// Width or height exceeds [`MAX_DIMENSION`], or the pixel count exceeds [`MAX_PIXELS`].
    #[error("TGA dimensions {width}x{height} exceed the limits")]
    DimensionsTooLarge {
        /// Declared width.
        width: u32,
        /// Declared height.
        height: u32,
    },
    /// An RLE packet would write past the last pixel of the image.
    #[error(
        "TGA RLE packet at pixel {pixel} overruns the image ({count} pixels, {total} in total)"
    )]
    RleOverrun {
        /// Index of the first pixel the packet writes.
        pixel: u64,
        /// Pixels in the packet.
        count: u32,
        /// Pixels in the image.
        total: u64,
    },
}

/// A decoded TGA image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tga {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Bits per pixel stored in the file: 8, 16, 24 or 32.
    pub source_bits_per_pixel: u8,
    /// `true` for greyscale images (type 3/11, or 8-bit "true-colour"). The
    /// pixels are still expanded to RGBA with `R == G == B`.
    pub greyscale: bool,
    /// `true` if the pixel data was run-length encoded.
    pub rle: bool,
    /// `true` if the file declares an alpha channel: 32 bits per pixel, or
    /// 16 bits with a non-zero alpha-bit count in the descriptor. When
    /// `false`, every alpha value in [`pixels`](Self::pixels) is 255.
    pub has_alpha: bool,
    /// RGBA8 pixels, `width * height * 4` bytes, row 0 = **top** of the
    /// image, left to right.
    pub pixels: Vec<u8>,
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    match bytes.get(at..at + 2) {
        Some(&[a, b]) => u16::from_le_bytes([a, b]),
        _ => 0,
    }
}

/// Expand a 5-bit channel to 8 bits by bit replication.
fn expand5(v: u16) -> u8 {
    let v = (v & 0x1F) as u8;
    (v << 3) | (v >> 2)
}

/// Converts one stored pixel to RGBA.
#[derive(Clone, Copy)]
struct PixelDecoder {
    bytes_per_pixel: usize,
    /// 16-bit only: the alpha bit is meaningful.
    alpha_bit: bool,
}

impl PixelDecoder {
    fn decode(self, src: &[u8]) -> [u8; 4] {
        match *src {
            [v] => [v, v, v, 255],
            [lo, hi] => {
                let v = u16::from_le_bytes([lo, hi]);
                let a = if !self.alpha_bit || v & 0x8000 != 0 {
                    255
                } else {
                    0
                };
                [expand5(v >> 10), expand5(v >> 5), expand5(v), a]
            }
            [b, g, r] => [r, g, b, 255],
            [b, g, r, a] => [r, g, b, a],
            _ => [0, 0, 0, 255],
        }
    }
}

/// Reverse the order of the rows of a buffer of equally long rows.
fn flip_rows(pixels: &mut [u8], row_bytes: usize) {
    if row_bytes == 0 {
        return;
    }
    let rows = pixels.len() / row_bytes;
    for y in 0..rows / 2 {
        let (head, tail) = pixels.split_at_mut((rows - 1 - y) * row_bytes);
        let top = &mut head[y * row_bytes..(y + 1) * row_bytes];
        top.swap_with_slice(&mut tail[..row_bytes]);
    }
}

/// Mirror every row of RGBA pixels left to right.
fn mirror_rows(pixels: &mut [u8], width: usize) {
    if width == 0 {
        return;
    }
    for row in pixels.chunks_exact_mut(width * 4) {
        for x in 0..width / 2 {
            let (a, b) = (x * 4, (width - 1 - x) * 4);
            for c in 0..4 {
                row.swap(a + c, b + c);
            }
        }
    }
}

impl Tga {
    /// Parse a TGA file.
    ///
    /// # Errors
    ///
    /// Returns a [`TgaError`] for malformed, truncated or unsupported input.
    /// Never panics.
    pub fn parse(bytes: &[u8]) -> Result<Self, TgaError> {
        if bytes.len() < HEADER_LEN {
            return Err(TgaError::Truncated {
                what: "header",
                offset: 0,
                needed: HEADER_LEN as u64,
                available: bytes.len(),
            });
        }
        let id_len = usize::from(bytes[0]);
        let color_map_type = bytes[1];
        let image_type = bytes[2];
        let color_map_len = usize::from(u16_at(bytes, 5));
        let color_map_entry_bits = usize::from(bytes[7]);
        let width = u32::from(u16_at(bytes, 12));
        let height = u32::from(u16_at(bytes, 14));
        let bits_per_pixel = bytes[16];
        let descriptor = bytes[17];

        let rle = match image_type {
            2 | 3 => false,
            10 | 11 => true,
            1 | 9 => return Err(TgaError::UnsupportedColorMapped(image_type)),
            other => return Err(TgaError::UnsupportedImageType(other)),
        };
        if color_map_type > 1 {
            return Err(TgaError::BadColorMapType(color_map_type));
        }
        let grey_type = matches!(image_type, 3 | 11);
        let depth_ok = if grey_type {
            bits_per_pixel == 8
        } else {
            matches!(bits_per_pixel, 8 | 16 | 24 | 32)
        };
        if !depth_ok {
            return Err(TgaError::UnsupportedBitsPerPixel {
                image_type,
                bits_per_pixel,
            });
        }
        if width == 0 || height == 0 {
            return Err(TgaError::ZeroDimension { width, height });
        }
        let pixel_count = u64::from(width) * u64::from(height);
        if width > MAX_DIMENSION || height > MAX_DIMENSION || pixel_count > MAX_PIXELS {
            return Err(TgaError::DimensionsTooLarge { width, height });
        }

        // Image ID, then the colour map (skipped; only read when present).
        let mut pos = HEADER_LEN + id_len;
        if pos > bytes.len() {
            return Err(TgaError::Truncated {
                what: "image ID",
                offset: HEADER_LEN,
                needed: id_len as u64,
                available: bytes.len() - HEADER_LEN,
            });
        }
        if color_map_type == 1 {
            let map_bytes = color_map_len * color_map_entry_bits.div_ceil(8);
            if bytes.len() - pos < map_bytes {
                return Err(TgaError::Truncated {
                    what: "colour map",
                    offset: pos,
                    needed: map_bytes as u64,
                    available: bytes.len() - pos,
                });
            }
            pos += map_bytes;
        }
        let data = &bytes[pos..];

        let bytes_per_pixel = usize::from(bits_per_pixel / 8);
        let alpha_bits = descriptor & 0x0F;
        let decoder = PixelDecoder {
            bytes_per_pixel,
            alpha_bit: bits_per_pixel == 16 && alpha_bits != 0,
        };
        // `pixel_count <= MAX_PIXELS`, so these fit `usize` even on 32-bit.
        let pixel_count_usize = usize::try_from(pixel_count).unwrap_or(usize::MAX);

        let mut pixels = if rle {
            Self::decode_rle(data, pos, pixel_count, decoder)?
        } else {
            let needed = pixel_count * bytes_per_pixel as u64;
            if (data.len() as u64) < needed {
                return Err(TgaError::Truncated {
                    what: "pixel data",
                    offset: pos,
                    needed,
                    available: data.len(),
                });
            }
            // The input holds at least `pixel_count * bytes_per_pixel` bytes,
            // so this allocation is at most four times the input.
            let mut out = Vec::with_capacity(pixel_count_usize * 4);
            for src in data.chunks_exact(bytes_per_pixel).take(pixel_count_usize) {
                out.extend_from_slice(&decoder.decode(src));
            }
            out
        };

        let row_bytes = width as usize * 4;
        // Descriptor bit 5 set: the first stored row is the top row.
        if descriptor & 0x20 == 0 {
            flip_rows(&mut pixels, row_bytes);
        }
        // Descriptor bit 4 set: pixels run right to left.
        if descriptor & 0x10 != 0 {
            mirror_rows(&mut pixels, width as usize);
        }

        Ok(Self {
            width,
            height,
            source_bits_per_pixel: bits_per_pixel,
            greyscale: grey_type || bits_per_pixel == 8,
            rle,
            has_alpha: bits_per_pixel == 32 || decoder.alpha_bit,
            pixels,
        })
    }

    /// Decode RLE packets into RGBA in storage order.
    fn decode_rle(
        data: &[u8],
        base_offset: usize,
        pixel_count: u64,
        decoder: PixelDecoder,
    ) -> Result<Vec<u8>, TgaError> {
        let bpp = decoder.bytes_per_pixel;
        // Every packet is at least `1 + bpp` bytes and yields at most 128
        // pixels; reject images the data cannot possibly fill before
        // allocating anything.
        let max_pixels = (data.len() / (1 + bpp)) as u64 * 128;
        if max_pixels < pixel_count {
            return Err(TgaError::Truncated {
                what: "RLE pixel data",
                offset: base_offset,
                needed: pixel_count.div_ceil(128) * (1 + bpp as u64),
                available: data.len(),
            });
        }
        let total = usize::try_from(pixel_count).unwrap_or(usize::MAX);
        // Grow with the decoded data instead of trusting the declared size.
        let mut out: Vec<u8> = Vec::with_capacity(total.min(1 << 16) * 4);
        let mut done: usize = 0;
        let mut at: usize = 0;
        while done < total {
            let Some(&header) = data.get(at) else {
                return Err(TgaError::Truncated {
                    what: "RLE packet header",
                    offset: base_offset + at,
                    needed: 1,
                    available: 0,
                });
            };
            at += 1;
            let count = usize::from(header & 0x7F) + 1;
            if done + count > total {
                return Err(TgaError::RleOverrun {
                    pixel: done as u64,
                    count: count as u32,
                    total: pixel_count,
                });
            }
            if header & 0x80 != 0 {
                let Some(src) = data.get(at..at + bpp) else {
                    return Err(TgaError::Truncated {
                        what: "RLE run pixel",
                        offset: base_offset + at,
                        needed: bpp as u64,
                        available: data.len() - at,
                    });
                };
                at += bpp;
                let px = decoder.decode(src);
                for _ in 0..count {
                    out.extend_from_slice(&px);
                }
            } else {
                let len = count * bpp;
                let Some(src) = data.get(at..at + len) else {
                    return Err(TgaError::Truncated {
                        what: "RLE raw pixels",
                        offset: base_offset + at,
                        needed: len as u64,
                        available: data.len() - at,
                    });
                };
                at += len;
                for chunk in src.chunks_exact(bpp) {
                    out.extend_from_slice(&decoder.decode(chunk));
                }
            }
            done += count;
        }
        Ok(out)
    }

    /// `true` if the height is exactly six times the width: KotOR stores
    /// cube maps as six square faces stacked vertically in one image.
    #[must_use]
    pub fn is_cube_map(&self) -> bool {
        self.height == self.width.saturating_mul(6)
    }

    /// The RGBA value at `(x, y)`, with `y = 0` the top row.
    #[must_use]
    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let at = (y as usize * self.width as usize + x as usize) * 4;
        match self.pixels.get(at..at + 4) {
            Some(&[r, g, b, a]) => Some([r, g, b, a]),
            _ => None,
        }
    }
}
