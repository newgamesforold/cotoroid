// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! TGA and TPC readers on hand-built synthetic files.
//!
//! Every file is assembled byte by byte here (the writers below share no code
//! with the crate) and every expected pixel is written out by hand.

use cotoroid_formats::tga::{self, Tga, TgaError};
use cotoroid_formats::tpc::{self, Tpc, TpcEncoding, TpcError, TpcFormat, TpcInfo, Txi, dxt};

// ---- TGA builders ---------------------------------------------------------

struct TgaSpec {
    id: Vec<u8>,
    color_map_type: u8,
    image_type: u8,
    color_map_len: u16,
    color_map_bits: u8,
    width: u16,
    height: u16,
    bpp: u8,
    descriptor: u8,
}

impl TgaSpec {
    fn new(image_type: u8, bpp: u8, descriptor: u8, width: u16, height: u16) -> Self {
        Self {
            id: Vec::new(),
            color_map_type: 0,
            image_type,
            color_map_len: 0,
            color_map_bits: 0,
            width,
            height,
            bpp,
            descriptor,
        }
    }

    fn build(&self, color_map: &[u8], data: &[u8]) -> Vec<u8> {
        let mut f = vec![self.id.len() as u8, self.color_map_type, self.image_type];
        f.extend_from_slice(&0u16.to_le_bytes()); // colour map origin
        f.extend_from_slice(&self.color_map_len.to_le_bytes());
        f.push(self.color_map_bits);
        f.extend_from_slice(&0u16.to_le_bytes()); // x origin
        f.extend_from_slice(&0u16.to_le_bytes()); // y origin
        f.extend_from_slice(&self.width.to_le_bytes());
        f.extend_from_slice(&self.height.to_le_bytes());
        f.push(self.bpp);
        f.push(self.descriptor);
        f.extend_from_slice(&self.id);
        f.extend_from_slice(color_map);
        f.extend_from_slice(data);
        f
    }
}

fn tga_file(image_type: u8, bpp: u8, descriptor: u8, w: u16, h: u16, data: &[u8]) -> Vec<u8> {
    TgaSpec::new(image_type, bpp, descriptor, w, h).build(&[], data)
}

// Four test colours as RGBA and as stored BGR.
const A: [u8; 4] = [255, 0, 0, 255];
const B: [u8; 4] = [0, 255, 0, 255];
const C: [u8; 4] = [0, 0, 255, 255];
const D: [u8; 4] = [10, 20, 30, 255];

fn bgr(p: [u8; 4]) -> [u8; 3] {
    [p[2], p[1], p[0]]
}
fn bgra(p: [u8; 4]) -> [u8; 4] {
    [p[2], p[1], p[0], p[3]]
}
fn cat(px: &[[u8; 4]]) -> Vec<u8> {
    px.iter().flatten().copied().collect()
}

/// Expected top-down image `A B / C D`.
fn abcd() -> Vec<u8> {
    cat(&[A, B, C, D])
}

fn stored24(order: &[[u8; 4]]) -> Vec<u8> {
    order.iter().flat_map(|p| bgr(*p)).collect()
}

// ---- TGA: uncompressed ----------------------------------------------------

#[test]
fn tga_24bpp_bottom_left_origin_is_flipped_to_top_down() {
    // Default origin: the first stored row is the bottom row (C D), then A B.
    let file = tga_file(2, 24, 0x00, 2, 2, &stored24(&[C, D, A, B]));
    let t = Tga::parse(&file).unwrap();
    assert_eq!((t.width, t.height), (2, 2));
    assert_eq!(t.source_bits_per_pixel, 24);
    assert!(!t.greyscale && !t.rle && !t.has_alpha);
    assert_eq!(t.pixels, abcd());
    assert_eq!(t.pixel(1, 0), Some(B));
    assert_eq!(t.pixel(0, 1), Some(C));
    assert_eq!(t.pixel(2, 0), None);
}

#[test]
fn tga_24bpp_top_left_origin_is_kept() {
    let file = tga_file(2, 24, 0x20, 2, 2, &stored24(&[A, B, C, D]));
    assert_eq!(Tga::parse(&file).unwrap().pixels, abcd());
}

#[test]
fn tga_horizontal_flip_bit_mirrors_each_row() {
    // Bottom-left origin, right-to-left: stored C-row reversed (D C)? No:
    // bottom row is `C D`, stored reversed as `D C`; top row `A B` as `B A`.
    let file = tga_file(2, 24, 0x10, 2, 2, &stored24(&[D, C, B, A]));
    assert_eq!(Tga::parse(&file).unwrap().pixels, abcd());
    // Top-left and right-to-left.
    let file = tga_file(2, 24, 0x30, 2, 2, &stored24(&[B, A, D, C]));
    assert_eq!(Tga::parse(&file).unwrap().pixels, abcd());
}

#[test]
fn tga_32bpp_keeps_alpha() {
    let px = [
        [1, 2, 3, 4],
        [5, 6, 7, 8],
        [9, 10, 11, 12],
        [13, 14, 15, 16],
    ];
    let data: Vec<u8> = [px[2], px[3], px[0], px[1]]
        .iter()
        .flat_map(|p| bgra(*p))
        .collect();
    let t = Tga::parse(&tga_file(2, 32, 0x08, 2, 2, &data)).unwrap();
    assert!(t.has_alpha);
    assert_eq!(t.source_bits_per_pixel, 32);
    assert_eq!(t.pixels, cat(&px));
}

#[test]
fn tga_greyscale_expands_to_rgb_equal() {
    // 3x1 so the origin does not matter.
    let t = Tga::parse(&tga_file(3, 8, 0x00, 3, 1, &[0, 128, 255])).unwrap();
    assert!(t.greyscale && !t.has_alpha && !t.rle);
    assert_eq!(
        t.pixels,
        vec![0, 0, 0, 255, 128, 128, 128, 255, 255, 255, 255, 255]
    );
    // 8-bit "true-colour" is read as greyscale (xoreos does the same).
    let t = Tga::parse(&tga_file(2, 8, 0x20, 1, 2, &[7, 9])).unwrap();
    assert!(t.greyscale);
    assert_eq!(t.pixels, vec![7, 7, 7, 255, 9, 9, 9, 255]);
}

#[test]
fn tga_16bpp_1555() {
    // Pixel 0: A=1 R=31 G=0 B=0 -> 0xFC00. Pixel 1: A=0 G=16 -> 0x0200.
    let data = [0x00, 0xFC, 0x00, 0x02];
    // One alpha bit declared: the alpha bit is used.
    let t = Tga::parse(&tga_file(2, 16, 0x21, 2, 1, &data)).unwrap();
    assert!(t.has_alpha);
    assert_eq!(t.pixels, vec![255, 0, 0, 255, 0, 132, 0, 0]);
    // No alpha bits declared: opaque, and `has_alpha` is false.
    let t = Tga::parse(&tga_file(2, 16, 0x20, 2, 1, &data)).unwrap();
    assert!(!t.has_alpha);
    assert_eq!(t.pixels, vec![255, 0, 0, 255, 0, 132, 0, 255]);
}

#[test]
fn tga_skips_image_id_color_map_and_ignores_footer() {
    let mut spec = TgaSpec::new(2, 24, 0x20, 2, 1);
    spec.id = b"hello".to_vec();
    spec.color_map_type = 1;
    spec.color_map_len = 3;
    spec.color_map_bits = 24;
    let mut file = spec.build(&[0xEE; 9], &stored24(&[A, B]));
    file.extend_from_slice(b"\0\0\0\0\0\0\0\0TRUEVISION-XFILE.\0");
    let t = Tga::parse(&file).unwrap();
    assert_eq!(t.pixels, cat(&[A, B]));
    // The colour map must be fully present.
    spec.color_map_len = 4;
    let short = spec.build(&[0xEE; 9], &[]);
    assert!(matches!(
        Tga::parse(&short),
        Err(TgaError::Truncated {
            what: "colour map",
            ..
        })
    ));
}

#[test]
fn tga_cube_map_shape() {
    let data = vec![0u8; 2 * 12];
    let t = Tga::parse(&tga_file(3, 8, 0x20, 2, 12, &data)).unwrap();
    assert!(t.is_cube_map());
    let t = Tga::parse(&tga_file(3, 8, 0x20, 2, 6, &data)).unwrap();
    assert!(!t.is_cube_map());
}

// ---- TGA: RLE -------------------------------------------------------------

#[test]
fn tga_rle_run_crossing_a_row_boundary() {
    // 3x2, top-left. Run of 4 (A), then a raw packet of 2 (B, C):
    // pixels A A A A B C -> rows `A A A` / `A B C`.
    let mut data = vec![0x80 | 3];
    data.extend_from_slice(&bgr(A));
    data.push(0x01);
    data.extend_from_slice(&bgr(B));
    data.extend_from_slice(&bgr(C));
    let t = Tga::parse(&tga_file(10, 24, 0x20, 3, 2, &data)).unwrap();
    assert!(t.rle);
    assert_eq!(t.pixels, cat(&[A, A, A, A, B, C]));
}

#[test]
fn tga_rle_32bpp_and_bottom_left() {
    // 2x2 bottom-left: stored order C D A B, as one raw packet of 4.
    let mut data = vec![0x03];
    for p in [C, D, A, B] {
        data.extend_from_slice(&bgra(p));
    }
    let t = Tga::parse(&tga_file(10, 32, 0x08, 2, 2, &data)).unwrap();
    assert!(t.has_alpha && t.rle);
    assert_eq!(t.pixels, abcd());
}

#[test]
fn tga_rle_greyscale() {
    // 4x1: run of 2 x 9, raw of 2 (1, 2).
    let data = [0x81, 9, 0x01, 1, 2];
    let t = Tga::parse(&tga_file(11, 8, 0x20, 4, 1, &data)).unwrap();
    assert!(t.greyscale && t.rle);
    assert_eq!(
        t.pixels,
        vec![9, 9, 9, 255, 9, 9, 9, 255, 1, 1, 1, 255, 2, 2, 2, 255]
    );
}

#[test]
fn tga_rle_max_length_packet() {
    // 128 x 1 in one run packet.
    let data = [0xFF, 200];
    let t = Tga::parse(&tga_file(11, 8, 0x20, 128, 1, &data)).unwrap();
    assert!(t.pixels.chunks(4).all(|p| p == [200, 200, 200, 255]));
    assert_eq!(t.pixels.len(), 128 * 4);
}

#[test]
fn tga_rle_overrun_is_an_error() {
    let mut data = vec![0x80 | 2];
    data.extend_from_slice(&bgr(A));
    let err = Tga::parse(&tga_file(10, 24, 0x20, 2, 1, &data)).unwrap_err();
    assert_eq!(
        err,
        TgaError::RleOverrun {
            pixel: 0,
            count: 3,
            total: 2
        }
    );
    // Overrun by a raw packet after a partial fill.
    let mut data = vec![0x00];
    data.extend_from_slice(&bgr(A));
    data.push(0x01);
    data.extend_from_slice(&[0; 6]);
    let err = Tga::parse(&tga_file(10, 24, 0x20, 2, 1, &data)).unwrap_err();
    assert!(matches!(
        err,
        TgaError::RleOverrun {
            pixel: 1,
            count: 2,
            total: 2
        }
    ));
}

#[test]
fn tga_rle_truncation_is_an_error() {
    // Missing packet header.
    let mut data = vec![0x80];
    data.extend_from_slice(&bgr(A));
    assert!(matches!(
        Tga::parse(&tga_file(10, 24, 0x20, 2, 1, &data)),
        Err(TgaError::Truncated { .. })
    ));
    // Run packet without its pixel.
    assert!(matches!(
        Tga::parse(&tga_file(10, 24, 0x20, 2, 1, &[0x00, 1, 2, 3, 0x80, 9])),
        Err(TgaError::Truncated {
            what: "RLE run pixel",
            ..
        })
    ));
    // Raw packet cut short.
    assert!(matches!(
        Tga::parse(&tga_file(10, 24, 0x20, 2, 1, &[0x01, 1, 2, 3, 4])),
        Err(TgaError::Truncated {
            what: "RLE raw pixels",
            ..
        })
    ));
    // Image the data can never fill: rejected before decoding.
    assert!(matches!(
        Tga::parse(&tga_file(
            10,
            24,
            0x20,
            1000,
            1000,
            &[0x80, 1, 2, 3, 0x80, 1, 2, 3]
        )),
        Err(TgaError::Truncated {
            what: "RLE pixel data",
            ..
        })
    ));
}

// ---- TGA: malformed -------------------------------------------------------

#[test]
fn tga_header_and_pixel_truncation() {
    assert!(matches!(
        Tga::parse(&[]),
        Err(TgaError::Truncated { what: "header", .. })
    ));
    let file = tga_file(2, 24, 0x20, 2, 2, &[0; 11]);
    assert_eq!(
        Tga::parse(&file).unwrap_err(),
        TgaError::Truncated {
            what: "pixel data",
            offset: 18,
            needed: 12,
            available: 11
        }
    );
    // The image ID must be present.
    let mut spec = TgaSpec::new(2, 24, 0, 1, 1);
    spec.id = vec![0; 10];
    let mut file = spec.build(&[], &[]);
    file.truncate(20);
    assert!(matches!(
        Tga::parse(&file),
        Err(TgaError::Truncated {
            what: "image ID",
            ..
        })
    ));
}

#[test]
fn tga_unsupported_types_and_depths() {
    assert_eq!(
        Tga::parse(&tga_file(1, 8, 0, 1, 1, &[0])).unwrap_err(),
        TgaError::UnsupportedColorMapped(1)
    );
    assert_eq!(
        Tga::parse(&tga_file(9, 8, 0, 1, 1, &[0])).unwrap_err(),
        TgaError::UnsupportedColorMapped(9)
    );
    for t in [0, 4, 8, 12, 255] {
        assert_eq!(
            Tga::parse(&tga_file(t, 24, 0, 1, 1, &[0; 3])).unwrap_err(),
            TgaError::UnsupportedImageType(t)
        );
    }
    assert!(matches!(
        Tga::parse(&tga_file(3, 16, 0, 1, 1, &[0; 2])),
        Err(TgaError::UnsupportedBitsPerPixel {
            image_type: 3,
            bits_per_pixel: 16
        })
    ));
    assert!(matches!(
        Tga::parse(&tga_file(2, 12, 0, 1, 1, &[0; 2])),
        Err(TgaError::UnsupportedBitsPerPixel {
            image_type: 2,
            bits_per_pixel: 12
        })
    ));
    let mut spec = TgaSpec::new(2, 24, 0, 1, 1);
    spec.color_map_type = 2;
    assert_eq!(
        Tga::parse(&spec.build(&[], &[0; 3])).unwrap_err(),
        TgaError::BadColorMapType(2)
    );
}

#[test]
fn tga_dimension_limits() {
    assert!(matches!(
        Tga::parse(&tga_file(2, 24, 0, 0, 5, &[])),
        Err(TgaError::ZeroDimension {
            width: 0,
            height: 5
        })
    ));
    assert!(matches!(
        Tga::parse(&tga_file(2, 24, 0, 5, 0, &[])),
        Err(TgaError::ZeroDimension { .. })
    ));
    assert!(matches!(
        Tga::parse(&tga_file(2, 24, 0, 16385, 1, &[])),
        Err(TgaError::DimensionsTooLarge { .. })
    ));
    assert!(matches!(
        Tga::parse(&tga_file(2, 24, 0, 65535, 65535, &[])),
        Err(TgaError::DimensionsTooLarge { .. })
    ));
    // Each side is allowed but the pixel count is not.
    assert!(matches!(
        Tga::parse(&tga_file(10, 24, 0, 16384, 16384, &[0x80, 0, 0, 0])),
        Err(TgaError::DimensionsTooLarge { .. })
    ));
    // The largest side with a tiny payload is a clean truncation error.
    assert!(matches!(
        Tga::parse(&tga_file(2, 32, 0, 16384, 4096, &[0; 16])),
        Err(TgaError::Truncated { .. })
    ));
    assert_eq!(tga::MAX_DIMENSION, 16384);
}

// ---- TPC builders ----------------------------------------------------------

fn tpc_header(data_size: u32, alpha: f32, w: u16, h: u16, encoding: u8, mips: u8) -> Vec<u8> {
    let mut f = Vec::with_capacity(128);
    f.extend_from_slice(&data_size.to_le_bytes());
    f.extend_from_slice(&alpha.to_le_bytes());
    f.extend_from_slice(&w.to_le_bytes());
    f.extend_from_slice(&h.to_le_bytes());
    f.push(encoding);
    f.push(mips);
    f.resize(128, 0);
    f
}

fn tpc_file(
    data_size: u32,
    w: u16,
    h: u16,
    encoding: u8,
    mips: u8,
    payload: &[u8],
    txi: &[u8],
) -> Vec<u8> {
    let mut f = tpc_header(data_size, 1.0, w, h, encoding, mips);
    f.extend_from_slice(payload);
    f.extend_from_slice(txi);
    f
}

/// Pack 16 two-bit indices (row-major) into the 32-bit DXT colour field.
fn pack2(idx: [u8; 16]) -> [u8; 4] {
    let mut v = 0u32;
    for (i, x) in idx.iter().enumerate() {
        v |= u32::from(*x & 3) << (2 * i);
    }
    v.to_le_bytes()
}

fn pack3(idx: [u8; 16]) -> [u8; 6] {
    let mut v = 0u64;
    for (i, x) in idx.iter().enumerate() {
        v |= u64::from(*x & 7) << (3 * i);
    }
    let b = v.to_le_bytes();
    [b[0], b[1], b[2], b[3], b[4], b[5]]
}

fn dxt1_block(c0: u16, c1: u16, idx: [u8; 16]) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend_from_slice(&c0.to_le_bytes());
    b.extend_from_slice(&c1.to_le_bytes());
    b.extend_from_slice(&pack2(idx));
    b
}

fn dxt5_block(a0: u8, a1: u8, aidx: [u8; 16], c0: u16, c1: u16, cidx: [u8; 16]) -> Vec<u8> {
    let mut b = vec![a0, a1];
    b.extend_from_slice(&pack3(aidx));
    b.extend_from_slice(&dxt1_block(c0, c1, cidx));
    b
}

const RED565: u16 = 0xF800;
const GREEN565: u16 = 0x07E0;
const BLUE565: u16 = 0x001F;

// ---- TPC: uncompressed -----------------------------------------------------

#[test]
fn tpc_greyscale_2x2_and_orientation() {
    // File rows are bottom first: bottom row 10 20, top row 30 40.
    let file = tpc_file(0, 2, 2, 1, 1, &[10, 20, 30, 40], b"");
    let t = Tpc::parse(&file).unwrap();
    assert_eq!(t.format, TpcFormat::Greyscale);
    assert_eq!(t.encoding, TpcEncoding::Greyscale);
    assert_eq!(
        (t.width, t.height, t.mip_count, t.layer_count),
        (2, 2, 1, 1)
    );
    let file_order = t.decode_rgba8_file_order(0, 0).unwrap();
    assert_eq!(
        file_order.pixels,
        vec![
            10, 10, 10, 255, 20, 20, 20, 255, 30, 30, 30, 255, 40, 40, 40, 255
        ]
    );
    let top_down = t.top_mip_rgba8().unwrap();
    assert_eq!(
        top_down.pixels,
        vec![
            30, 30, 30, 255, 40, 40, 40, 255, 10, 10, 10, 255, 20, 20, 20, 255
        ]
    );
}

#[test]
fn tpc_rgb_with_three_mips() {
    // 4x4 -> 2x2 -> 1x1, RGB, R G B byte order.
    let mut payload = Vec::new();
    for i in 0..16u8 {
        payload.extend_from_slice(&[i, 100 + i, 200 + i]);
    }
    for i in 0..4u8 {
        payload.extend_from_slice(&[50 + i, 60 + i, 70 + i]);
    }
    payload.extend_from_slice(&[1, 2, 3]);
    let file = tpc_file(0, 4, 4, 2, 3, &payload, b"");
    let t = Tpc::parse(&file).unwrap();
    assert_eq!(t.format, TpcFormat::Rgb);
    assert_eq!(t.mip_count, 3);
    assert_eq!(t.mip_bytes(0, 0).unwrap().len(), 48);
    assert_eq!(t.mip_bytes(0, 1).unwrap().len(), 12);
    assert_eq!(t.mip_bytes(0, 2).unwrap(), &[1, 2, 3]);
    assert_eq!(t.mip_dimensions(1), Some((2, 2)));
    assert_eq!(t.mip_dimensions(3), None);
    let m2 = t.decode_rgba8(0, 2).unwrap();
    assert_eq!(
        (m2.width, m2.height, m2.pixels.as_slice()),
        (1, 1, &[1, 2, 3, 255][..])
    );
    let m1 = t.decode_rgba8_file_order(0, 1).unwrap();
    assert_eq!(&m1.pixels[..8], &[50, 60, 70, 255, 51, 61, 71, 255]);
    let m0 = t.decode_rgba8_file_order(0, 0).unwrap();
    assert_eq!(&m0.pixels[4..8], &[1, 101, 201, 255]);
    assert!(t.txi.is_empty());
}

#[test]
fn tpc_rgba_non_power_of_two_5x3() {
    // 5x3 -> 2x1 -> 1x1: 60 + 8 + 4 bytes.
    let payload: Vec<u8> = (0..72u8).collect();
    let file = tpc_file(0, 5, 3, 4, 3, &payload, b"");
    let t = Tpc::parse(&file).unwrap();
    assert_eq!((t.width, t.height, t.mip_count), (5, 3, 3));
    assert_eq!(t.mip_dimensions(1), Some((2, 1)));
    assert_eq!(t.mip_dimensions(2), Some((1, 1)));
    assert_eq!(t.mip_bytes(0, 0).unwrap(), &payload[..60]);
    assert_eq!(t.mip_bytes(0, 1).unwrap(), &payload[60..68]);
    assert_eq!(t.mip_bytes(0, 2).unwrap(), &payload[68..72]);
    // RGBA stays RGBA.
    assert_eq!(
        t.decode_rgba8_file_order(0, 2).unwrap().pixels,
        payload[68..72]
    );
    // Top-down flips rows of 20 bytes.
    let top = t.top_mip_rgba8().unwrap();
    assert_eq!(&top.pixels[..20], &payload[40..60]);
    assert_eq!(&top.pixels[40..], &payload[..20]);
}

#[test]
fn tpc_one_by_one_every_uncompressed_format() {
    for (enc, bytes, expect) in [
        (1u8, &[77u8][..], [77u8, 77, 77, 255]),
        (2, &[1, 2, 3][..], [1, 2, 3, 255]),
        (4, &[9, 8, 7, 6][..], [9, 8, 7, 6]),
    ] {
        let t = Tpc::parse(&tpc_file(0, 1, 1, enc, 1, bytes, b"")).unwrap();
        assert_eq!(t.top_mip_rgba8().unwrap().pixels, expect);
    }
}

// ---- TPC: DXT ---------------------------------------------------------------

#[test]
fn dxt1_four_colour_block() {
    let idx = [0, 1, 2, 3, 3, 2, 1, 0, 0, 0, 0, 0, 1, 1, 1, 1];
    let block = dxt1_block(RED565, BLUE565, idx);
    let palette = [
        [255u8, 0, 0, 255],
        [0, 0, 255, 255],
        [170, 0, 85, 255],
        [85, 0, 170, 255],
    ];
    let out = dxt::decode_dxt1(&block, 4, 4, false).unwrap();
    for (i, &k) in idx.iter().enumerate() {
        assert_eq!(&out[i * 4..i * 4 + 4], &palette[k as usize], "pixel {i}");
    }
    // Same through a TPC (file order), 1 mip, data_size 8.
    let file = tpc_file(8, 4, 4, 2, 1, &block, b"");
    let t = Tpc::parse(&file).unwrap();
    assert_eq!(t.format, TpcFormat::Dxt1);
    assert_eq!(t.decode_rgba8_file_order(0, 0).unwrap().pixels, out);
    let top = t.top_mip_rgba8().unwrap();
    assert_eq!(&top.pixels[..16], &out[48..64]);
}

#[test]
fn dxt1_three_colour_block_and_punch_through() {
    // c0 (blue) < c1 (red): three colours + black.
    let idx = [0, 1, 2, 3, 3, 3, 3, 3, 0, 0, 0, 0, 2, 2, 2, 2];
    let block = dxt1_block(BLUE565, RED565, idx);
    let opaque = [
        [0u8, 0, 255, 255],
        [255, 0, 0, 255],
        [127, 0, 127, 255],
        [0, 0, 0, 255],
    ];
    let out = dxt::decode_dxt1(&block, 4, 4, false).unwrap();
    for (i, &k) in idx.iter().enumerate() {
        assert_eq!(&out[i * 4..i * 4 + 4], &opaque[k as usize], "pixel {i}");
    }
    let out = dxt::decode_dxt1(&block, 4, 4, true).unwrap();
    assert_eq!(&out[12..16], &[0, 0, 0, 0]);
    assert_eq!(&out[8..12], &[127, 0, 127, 255]);
    // c0 == c1 is also the three-colour mode.
    let block = dxt1_block(RED565, RED565, [3; 16]);
    assert_eq!(
        &dxt::decode_dxt1(&block, 4, 4, false).unwrap()[..4],
        &[0, 0, 0, 255]
    );
}

#[test]
fn dxt_565_expansion_replicates_bits() {
    let block = dxt1_block(0xFFFF, 0x0000, [0; 16]);
    assert_eq!(
        &dxt::decode_dxt1(&block, 4, 4, false).unwrap()[..4],
        &[255, 255, 255, 255]
    );
    // r5 = 16, g6 = 32, b5 = 1.
    let c = (16u16 << 11) | (32 << 5) | 1;
    let block = dxt1_block(c, 0, [0; 16]);
    assert_eq!(
        &dxt::decode_dxt1(&block, 4, 4, false).unwrap()[..4],
        &[(16 << 3) | (16 >> 2), (32 << 2) | (32 >> 4), 8, 255]
    );
}

#[test]
fn dxt1_sizes_that_are_not_multiples_of_four_are_clipped() {
    // 5x3: two blocks, red then green; x = 4 is green.
    let mut data = dxt1_block(RED565, 0, [0; 16]);
    data.extend(dxt1_block(GREEN565, 0, [0; 16]));
    let out = dxt::decode_dxt1(&data, 5, 3, false).unwrap();
    assert_eq!(out.len(), 5 * 3 * 4);
    for y in 0..3 {
        for x in 0..5 {
            let at = (y * 5 + x) * 4;
            let expect = if x < 4 {
                [255, 0, 0, 255]
            } else {
                [0, 255, 0, 255]
            };
            assert_eq!(&out[at..at + 4], &expect, "({x},{y})");
        }
    }
    // 1x1 and 2x2 use the top-left of a single block.
    let one = dxt::decode_dxt1(&dxt1_block(BLUE565, 0, [0; 16]), 1, 1, false).unwrap();
    assert_eq!(one, [0, 0, 255, 255]);
    let idx = [0, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    let two = dxt::decode_dxt1(&dxt1_block(RED565, GREEN565, idx), 2, 2, false).unwrap();
    assert_eq!(
        two,
        [
            255, 0, 0, 255, 0, 255, 0, 255, 0, 255, 0, 255, 255, 0, 0, 255
        ]
    );
}

#[test]
fn dxt1_mip_chain_uses_whole_blocks_for_tiny_mips() {
    // 8x8, 4 mips: 4 blocks + 1 + 1 + 1 (4x4, 2x2, 1x1) = 7 blocks = 56 bytes.
    let payload: Vec<u8> = (0..56u8).collect();
    let file = tpc_file(32, 8, 8, 2, 4, &payload, b"");
    let t = Tpc::parse(&file).unwrap();
    assert_eq!(t.mip_count, 4);
    let lens: Vec<usize> = (0..4).map(|m| t.mip_bytes(0, m).unwrap().len()).collect();
    assert_eq!(lens, vec![32, 8, 8, 8]);
    assert_eq!(t.mip_bytes(0, 3).unwrap(), &payload[48..56]);
    assert!(t.info().data_size_matches);
    assert_eq!(t.info().pixel_bytes, 56);
}

#[test]
fn dxt5_alpha_eight_value_mode() {
    // a0 = 200 > a1 = 100: 200 100 186 171 157 143 129 114.
    let table = [200u8, 100, 186, 171, 157, 143, 129, 114];
    let aidx = [0, 1, 2, 3, 4, 5, 6, 7, 7, 6, 5, 4, 3, 2, 1, 0];
    // Colour: c0 < c1, yet DXT5 still uses four colours; index 2 = (2*c0+c1)/3.
    let block = dxt5_block(200, 100, aidx, BLUE565, RED565, [2; 16]);
    let out = dxt::decode_dxt5(&block, 4, 4).unwrap();
    for (i, &k) in aidx.iter().enumerate() {
        assert_eq!(
            &out[i * 4..i * 4 + 4],
            &[85, 0, 170, table[k as usize]],
            "pixel {i}"
        );
    }
}

#[test]
fn dxt5_alpha_six_value_mode() {
    // a0 = 100 <= a1 = 200: 100 200 120 140 160 180 0 255.
    let table = [100u8, 200, 120, 140, 160, 180, 0, 255];
    let aidx = [7, 6, 5, 4, 3, 2, 1, 0, 0, 1, 2, 3, 4, 5, 6, 7];
    let block = dxt5_block(100, 200, aidx, RED565, BLUE565, [1; 16]);
    let out = dxt::decode_dxt5(&block, 4, 4).unwrap();
    for (i, &k) in aidx.iter().enumerate() {
        assert_eq!(
            &out[i * 4..i * 4 + 4],
            &[0, 0, 255, table[k as usize]],
            "pixel {i}"
        );
    }
    // a0 == a1 is also the six-value mode.
    let block = dxt5_block(50, 50, [6; 16], RED565, BLUE565, [0; 16]);
    assert_eq!(dxt::decode_dxt5(&block, 4, 4).unwrap()[3], 0);
    let block = dxt5_block(50, 50, [7; 16], RED565, BLUE565, [0; 16]);
    assert_eq!(dxt::decode_dxt5(&block, 4, 4).unwrap()[3], 255);
}

#[test]
fn dxt5_through_a_tpc_with_clipping() {
    // 3x2 DXT5, one block, data_size 16, 2 mips -> mip 1 is 1x1 (one block).
    let mut payload = dxt5_block(255, 0, [0; 16], RED565, 0, [0; 16]);
    payload.extend(dxt5_block(255, 0, [1; 16], GREEN565, 0, [0; 16]));
    let file = tpc_file(16, 3, 2, 4, 2, &payload, b"");
    let t = Tpc::parse(&file).unwrap();
    assert_eq!(t.format, TpcFormat::Dxt5);
    let m0 = t.decode_rgba8_file_order(0, 0).unwrap();
    assert_eq!((m0.width, m0.height, m0.pixels.len()), (3, 2, 24));
    assert!(m0.pixels.chunks(4).all(|p| p == [255, 0, 0, 255]));
    // Mip 1 (1x1): alpha index 1 of (255, 0) is a1 = 0.
    assert_eq!(t.decode_rgba8(0, 1).unwrap().pixels, [0, 255, 0, 0]);
}

#[test]
fn dxt_decoders_check_their_input() {
    assert!(matches!(
        dxt::decode_dxt1(&[0; 7], 4, 4, false),
        Err(TpcError::Truncated { .. })
    ));
    assert!(matches!(
        dxt::decode_dxt5(&[0; 15], 4, 4),
        Err(TpcError::Truncated { .. })
    ));
    assert!(matches!(
        dxt::decode_dxt1(&[], 16384, 16384, false),
        Err(TpcError::ImageTooLarge { .. })
    ));
    assert!(matches!(
        dxt::decode_dxt1(&[0; 8], 5, 5, false),
        Err(TpcError::Truncated { .. })
    ));
}

// ---- TPC: layout, data size, cube maps, TXI ---------------------------------

#[test]
fn tpc_compressed_data_size_larger_than_needed_is_kept_as_padding() {
    // 4x4 DXT1 with data_size 40: mip 0 is 40 bytes, decoding uses the first 8.
    let mut payload = dxt1_block(RED565, 0, [0; 16]);
    payload.resize(40, 0xAA);
    let file = tpc_file(40, 4, 4, 2, 1, &payload, b"txi");
    let t = Tpc::parse(&file).unwrap();
    assert_eq!(t.mip_bytes(0, 0).unwrap().len(), 40);
    assert!(!t.info().data_size_matches);
    assert_eq!(t.txi, b"txi");
    assert_eq!(&t.top_mip_rgba8().unwrap().pixels[..4], &[255, 0, 0, 255]);
}

#[test]
fn tpc_data_size_smaller_than_the_image_needs_is_an_error() {
    let file = tpc_file(4, 4, 4, 2, 1, &[0; 8], b"");
    assert_eq!(
        Tpc::parse(&file).unwrap_err(),
        TpcError::DataSizeTooSmall {
            data_size: 4,
            expected: 8
        }
    );
}

#[test]
fn tpc_mip_count_zero_reads_as_one_and_large_counts_stop_at_1x1() {
    let file = tpc_file(0, 2, 2, 1, 0, &[1, 2, 3, 4], b"");
    let t = Tpc::parse(&file).unwrap();
    assert_eq!((t.header_mip_count, t.mip_count), (0, 1));
    // 2x2 has a chain of 2 levels; a header count of 9 is clamped, and the
    // bytes after the real chain are the TXI.
    let file = tpc_file(0, 2, 2, 1, 9, &[1, 2, 3, 4, 5], b"extra");
    let t = Tpc::parse(&file).unwrap();
    assert_eq!((t.header_mip_count, t.mip_count), (9, 2));
    assert_eq!(t.txi, b"extra");
    // Non-square: 8x2 has 4 levels (8x2, 4x1, 2x1, 1x1).
    let file = tpc_file(0, 8, 2, 1, 255, &[0; 16 + 4 + 2 + 1], b"");
    assert_eq!(Tpc::parse(&file).unwrap().mip_count, 4);
}

#[test]
fn tpc_uncompressed_cube_map() {
    // Width 2, height 12: six 2x2 RGBA faces, 2 mips each (16 + 4 bytes).
    let mut payload = Vec::new();
    for face in 0..6u8 {
        payload.extend_from_slice(&[face + 1; 16]);
        payload.extend_from_slice(&[face + 101; 4]);
    }
    let file = tpc_file(0, 2, 12, 4, 2, &payload, b"cube 1\n");
    let t = Tpc::parse(&file).unwrap();
    assert!(t.is_cube_map());
    assert_eq!(
        (t.width, t.height, t.header_height, t.layer_count),
        (2, 2, 12, 6)
    );
    for face in 0..6u32 {
        assert_eq!(t.mip_bytes(face, 0).unwrap(), &[face as u8 + 1; 16]);
        assert_eq!(t.mip_bytes(face, 1).unwrap(), &[face as u8 + 101; 4]);
        let img = t.decode_rgba8(face, 0).unwrap();
        assert_eq!((img.width, img.height), (2, 2));
        assert!(img.pixels.iter().all(|&b| b == face as u8 + 1));
    }
    assert!(t.mip_bytes(6, 0).is_none());
    assert_eq!(
        t.decode_rgba8(6, 0).unwrap_err(),
        TpcError::NoSuchMip { layer: 6, mip: 0 }
    );
    assert_eq!(t.txi_view().get("cube"), Some("1"));
    assert_eq!(t.info().layer_count, 6);
}

#[test]
fn tpc_compressed_cube_map() {
    // Faces 4x4 (header 4x24), DXT1, data_size 8 per face, 3 mips per face:
    // 8 + 8 + 8 bytes (4x4, 2x2, 1x1), face-major.
    let mut payload = Vec::new();
    for face in 0..6u8 {
        for mip in 0..3u8 {
            payload.extend_from_slice(&[face * 10 + mip; 8]);
        }
    }
    let file = tpc_file(8, 4, 24, 2, 3, &payload, b"");
    let t = Tpc::parse(&file).unwrap();
    assert_eq!(
        (t.layer_count, t.mip_count, t.format),
        (6, 3, TpcFormat::Dxt1)
    );
    for face in 0..6u32 {
        for mip in 0..3u32 {
            assert_eq!(
                t.mip_bytes(face, mip).unwrap(),
                &[(face * 10 + mip) as u8; 8]
            );
        }
    }
    assert_eq!(t.info().pixel_bytes, 144);
}

#[test]
fn tpc_not_exactly_six_times_wide_is_a_plain_texture() {
    let file = tpc_file(0, 2, 13, 1, 1, &[0; 26], b"");
    let t = Tpc::parse(&file).unwrap();
    assert_eq!((t.layer_count, t.height), (1, 13));
}

/// A solid DXT1 block of one 565 colour.
fn dxt1_solid(c: u16) -> [u8; 8] {
    let [a, b] = c.to_le_bytes();
    [a, b, a, b, 0, 0, 0, 0]
}

/// A 16x8 DXT1 flipbook of 2x2 frames of 8x4, each frame with its full mip
/// chain (8x4, 4x2, 2x1, 1x1: 2 + 1 + 1 + 1 blocks), the header saying one
/// mip and `data_size` the whole payload, as the shipped cycle TPCs do.
fn cycle_tpc(colours: [u16; 4]) -> Vec<u8> {
    let mut payload = Vec::new();
    for c in colours {
        for _ in 0..5 {
            payload.extend_from_slice(&dxt1_solid(c));
        }
    }
    tpc_file(
        160,
        16,
        8,
        2,
        1,
        &payload,
        b"proceduretype cycle\nnumx 2\nnumy 2\nfps 2\n",
    )
}

#[test]
fn tpc_cycle_frames_are_stored_one_after_another_with_their_own_mips() {
    let colours = [0xF800, 0x07E0, 0x001F, 0xFFFF];
    let t = Tpc::parse(&cycle_tpc(colours)).unwrap();
    // The normal layout still finds the TXI after the whole payload.
    assert_eq!(t.txi_view().get("numx"), Some("2"));
    let frames = t.cycle_frames(2, 2).unwrap();
    assert_eq!(
        (
            frames.width,
            frames.height,
            frames.layer_count,
            frames.mip_count
        ),
        (8, 4, 4, 4)
    );
    assert!(!frames.is_cube_map());
    let expected = [
        [255, 0, 0, 255],
        [0, 255, 0, 255],
        [0, 0, 255, 255],
        [255; 4],
    ];
    for (i, want) in expected.iter().enumerate() {
        let img = frames.decode_rgba8(i as u32, 0).unwrap();
        assert_eq!((img.width, img.height), (8, 4));
        assert!(img.pixels.chunks(4).all(|p| p == want), "frame {i}");
        assert!(frames.decode_rgba8(i as u32, 3).is_ok());
    }
    // A grid the sides do not divide, a single frame, a cube map: no frames.
    assert!(t.cycle_frames(3, 2).is_none());
    assert!(t.cycle_frames(1, 1).is_none());
    assert!(t.cycle_frames(0, 2).is_none());
}

#[test]
fn tpc_cycle_frames_without_room_for_a_chain_have_one_mip() {
    // data_size = the four 8x4 tops only (4 x 16 bytes).
    let mut payload = Vec::new();
    for c in [1_u16, 2, 3, 4] {
        payload.extend_from_slice(&dxt1_solid(c));
        payload.extend_from_slice(&dxt1_solid(c));
    }
    let t = Tpc::parse(&tpc_file(64, 16, 8, 2, 1, &payload, b"")).unwrap();
    let frames = t.cycle_frames(2, 2).unwrap();
    assert_eq!((frames.layer_count, frames.mip_count), (4, 1));
    // Not a whole set of frames for a 4x4 grid: 16 frames of 4x2 are 16 blocks.
    assert!(t.cycle_frames(4, 4).is_none());
}

#[test]
fn tpc_laid_out_as_one_image_is_not_read_as_frames() {
    // 16x8 DXT1 with its own four-level chain (8 + 2 + 1 + 1 blocks): the
    // layout of a texture whose cycle directives come from a loose `.txi`.
    let t = Tpc::parse(&tpc_file(64, 16, 8, 2, 4, &[0; 96], b"")).unwrap();
    assert_eq!(t.mip_count, 4);
    assert!(t.cycle_frames(2, 2).is_none());
    assert!(t.cycle_frames(4, 1).is_none());
}

#[test]
fn tpc_trailing_txi_is_kept_and_parsed() {
    let txi = b"proceduretype cycle\r\nNumX 2\nnumy 2\n\nupperleftcoords 2\n0 0 0\n1 1 0\nblending additive\nbumpmaptexture  my_bump  \n\0";
    let file = tpc_file(0, 1, 1, 4, 1, &[1, 2, 3, 4], txi);
    let t = Tpc::parse(&file).unwrap();
    assert_eq!(t.txi, txi);
    let v = t.txi_view();
    assert_eq!(v.get("proceduretype"), Some("cycle"));
    assert_eq!(v.get("NUMX"), Some("2"));
    assert_eq!(v.get("numy"), Some("2"));
    assert_eq!(v.get("blending"), Some("additive"));
    assert_eq!(v.get("bumpmaptexture"), Some("my_bump"));
    assert_eq!(v.get("missing"), None);
    let keys: Vec<&str> = v.entries.iter().map(|e| e.key.as_str()).collect();
    assert_eq!(
        keys,
        [
            "proceduretype",
            "numx",
            "numy",
            "upperleftcoords",
            "blending",
            "bumpmaptexture"
        ]
    );
    assert_eq!(v.entries[3].block, ["0 0 0", "1 1 0"]);
    let info = t.info();
    assert!(info.has_txi);
    assert_eq!(info.txi_len, txi.len());
}

#[test]
fn txi_parsing_never_fails() {
    assert!(Txi::parse(b"").is_empty());
    assert!(Txi::parse(b"\0\n\n").is_empty());
    // A block that promises more rows than exist, and garbage bytes.
    let v = Txi::parse(b"dbmapping 99999\n1\n2\n\xff\xfe junk\n");
    assert_eq!(v.entries.len(), 1);
    assert_eq!(v.entries[0].block.len(), 3);
    // Text after a NUL is ignored.
    assert_eq!(Txi::parse(b"clamp 1\0mipmap 0").entries.len(), 1);
    // A key with no value.
    assert_eq!(Txi::parse(b"decal").get("decal"), Some(""));
}

#[test]
fn tpc_info_without_pixels_matches_parsed_info() {
    let file = tpc_file(0, 5, 3, 4, 3, &(0..72u8).collect::<Vec<_>>(), b"clamp 1");
    let cheap = TpcInfo::parse(&file).unwrap();
    assert_eq!(cheap, Tpc::parse(&file).unwrap().info());
    assert_eq!(cheap.format, TpcFormat::Rgba);
    assert_eq!(cheap.txi_len, 7);
    assert!(cheap.has_txi);
    assert_eq!(cheap.alpha_test, 1.0);
    // Whitespace and NULs are not a TXI.
    let file = tpc_file(0, 1, 1, 1, 1, &[0], b"\0\n ");
    assert!(!TpcInfo::parse(&file).unwrap().has_txi);
}

// ---- TPC: malformed ----------------------------------------------------------

#[test]
fn tpc_malformed_headers() {
    assert!(matches!(
        Tpc::parse(&[0; 127]),
        Err(TpcError::Truncated { what: "header", .. })
    ));
    assert!(matches!(
        Tpc::parse(&tpc_header(0, 0.0, 0, 4, 2, 1)),
        Err(TpcError::ZeroDimension {
            width: 0,
            height: 4
        })
    ));
    assert!(matches!(
        Tpc::parse(&tpc_header(0, 0.0, 4, 0, 2, 1)),
        Err(TpcError::ZeroDimension { .. })
    ));
    assert!(matches!(
        Tpc::parse(&tpc_header(0, 0.0, 20000, 4, 2, 1)),
        Err(TpcError::DimensionsTooLarge {
            width: 20000,
            height: 4
        })
    ));
    assert!(matches!(
        Tpc::parse(&tpc_header(0, 0.0, 4, 16385, 2, 1)),
        Err(TpcError::DimensionsTooLarge { .. })
    ));
    for enc in [0u8, 3, 5, 12, 255] {
        assert_eq!(
            Tpc::parse(&tpc_header(0, 0.0, 4, 4, enc, 1)).unwrap_err(),
            TpcError::UnsupportedEncoding(enc)
        );
    }
    assert!(matches!(
        Tpc::parse(&tpc_header(16, 0.0, 4, 4, 1, 1)),
        Err(TpcError::BadCompressedEncoding {
            encoding: 1,
            data_size: 16
        })
    ));
}

#[test]
fn tpc_truncated_pixel_data() {
    let full = tpc_file(0, 4, 4, 4, 1, &[0; 64], b"");
    assert!(Tpc::parse(&full).is_ok());
    for cut in [1usize, 2, 63, 64] {
        let r = Tpc::parse(&full[..full.len() - cut]);
        assert!(
            matches!(
                r,
                Err(TpcError::Truncated {
                    what: "pixel data",
                    ..
                })
            ),
            "{cut}"
        );
    }
    // The error says how much was needed.
    assert_eq!(
        Tpc::parse(&full[..130]).unwrap_err(),
        TpcError::Truncated {
            what: "pixel data",
            needed: 128 + 64,
            available: 130
        }
    );
}

#[test]
fn tpc_huge_claims_fail_before_allocating() {
    // 16384 x 16384 RGBA with an empty body, and a 10922-wide cube map.
    assert!(matches!(
        Tpc::parse(&tpc_header(0, 0.0, 16384, 16384, 4, 15)),
        Err(TpcError::Truncated { .. })
    ));
    assert!(matches!(
        Tpc::parse(&tpc_header(0, 0.0, 10922, 65532, 4, 15)),
        Err(TpcError::Truncated { .. })
    ));
    // A compressed data_size of 4 GiB - 1 is just another size to check.
    assert!(matches!(
        Tpc::parse(&tpc_header(u32::MAX, 0.0, 4, 4, 2, 1)),
        Err(TpcError::Truncated { .. })
    ));
}

#[test]
fn tpc_decode_requests_outside_the_file() {
    let t = Tpc::parse(&tpc_file(0, 2, 2, 1, 1, &[0; 4], b"")).unwrap();
    assert_eq!(
        t.decode_rgba8(0, 1).unwrap_err(),
        TpcError::NoSuchMip { layer: 0, mip: 1 }
    );
    assert_eq!(
        t.decode_rgba8(1, 0).unwrap_err(),
        TpcError::NoSuchMip { layer: 1, mip: 0 }
    );
    assert!(t.mip_bytes(0, 99).is_none());
    assert_eq!(tpc::HEADER_LEN, 128);
}

#[test]
fn tpc_format_helpers() {
    assert!(TpcFormat::Dxt1.is_compressed() && !TpcFormat::Rgb.is_compressed());
    assert!(TpcFormat::Dxt5.has_alpha() && !TpcFormat::Dxt1.has_alpha());
    assert_eq!(TpcFormat::Dxt5.to_string(), "dxt5");
    for e in [TpcEncoding::Greyscale, TpcEncoding::Rgb, TpcEncoding::Rgba] {
        assert_eq!(TpcEncoding::from_byte(e.to_byte()), Some(e));
    }
    assert_eq!(TpcEncoding::from_byte(3), None);
}

#[test]
fn tpc_oversized_data_size_falls_back_to_the_dimension_chain_when_that_is_what_fits() {
    // Tiny textures in the shipped packs state data_size 16 for a 4x4 DXT1
    // (8 bytes) and carry exactly 8 + 8 + 8 bytes for three mips. Reading
    // mip 0 as 16 bytes would leave no room for the chain; the dimensions win.
    let mut payload = dxt1_block(RED565, 0, [0; 16]);
    payload.extend(dxt1_block(0x07E0, 0, [0; 16]));
    payload.extend(dxt1_block(0x001F, 0, [0; 16]));
    let file = tpc_file(16, 4, 4, 2, 3, &payload, b"");
    let t = Tpc::parse(&file).unwrap();
    let info = t.info();
    assert_eq!(info.mip_count, 3);
    assert!(
        !info.data_size_matches,
        "the stated data_size is still reported"
    );
    assert_eq!(info.pixel_bytes, 24);
    assert_eq!(t.mip_bytes(0, 0).unwrap().len(), 8);
    assert_eq!(t.mip_bytes(0, 1).unwrap().len(), 8);
    assert_eq!(
        &t.decode_rgba8(0, 1).unwrap().pixels[..4],
        &[0, 255, 0, 255]
    );
    assert_eq!(
        &t.decode_rgba8(0, 2).unwrap().pixels[..4],
        &[0, 0, 255, 255]
    );
    // The same header with room for the oversized mip 0 keeps it as padding.
    let mut padded = dxt1_block(RED565, 0, [0; 16]);
    padded.resize(16, 0xAA);
    padded.extend(dxt1_block(0x07E0, 0, [0; 16]));
    padded.extend(dxt1_block(0x001F, 0, [0; 16]));
    let t = Tpc::parse(&tpc_file(16, 4, 4, 2, 3, &padded, b"")).unwrap();
    assert_eq!(t.mip_bytes(0, 0).unwrap().len(), 16);
    assert_eq!(t.info().pixel_bytes, 32);
}
