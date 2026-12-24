// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Property tests for the TGA and TPC readers: arbitrary and mutated input
//! never panics, and files built by the test-only writers read back exactly.
//!
//! Run with `PROPTEST_CASES=100000` for a heavy pass.

use cotoroid_formats::tga::Tga;
use cotoroid_formats::tpc::{Tpc, TpcInfo, Txi};
use proptest::collection::vec;
use proptest::prelude::*;
use proptest::sample::Index;

fn mutate(mut bytes: Vec<u8>, edits: &[(Index, u8)], cut: Option<Index>) -> Vec<u8> {
    if !bytes.is_empty() {
        for (i, b) in edits {
            let at = i.index(bytes.len());
            bytes[at] = *b;
        }
    }
    if let Some(c) = cut {
        bytes.truncate(c.index(bytes.len() + 1));
    }
    bytes
}

// ---- TGA -------------------------------------------------------------------

fn tga_bytes(image_type: u8, bpp: u8, desc: u8, w: u16, h: u16, data: &[u8]) -> Vec<u8> {
    let mut f = vec![0, 0, image_type, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    f.extend_from_slice(&w.to_le_bytes());
    f.extend_from_slice(&h.to_le_bytes());
    f.push(bpp);
    f.push(desc);
    f.extend_from_slice(data);
    f
}

/// Greedy RLE encoder: runs of equal pixels become run packets (long runs
/// split at 128), the rest raw packets. Packets deliberately ignore row
/// boundaries.
fn rle_encode(pixels: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < pixels.len() {
        let mut run = 1;
        while i + run < pixels.len() && run < 128 && pixels[i + run] == pixels[i] {
            run += 1;
        }
        if run >= 2 {
            out.push(0x80 | (run as u8 - 1));
            out.extend_from_slice(&pixels[i]);
            i += run;
        } else {
            let mut raw = 1;
            while i + raw < pixels.len() && raw < 128 && pixels[i + raw] != pixels[i + raw - 1] {
                raw += 1;
            }
            out.push(raw as u8 - 1);
            for p in &pixels[i..i + raw] {
                out.extend_from_slice(p);
            }
            i += raw;
        }
    }
    out
}

#[derive(Debug, Clone)]
struct TgaCase {
    w: usize,
    h: usize,
    bpp: u8,
    rle: bool,
    top_left: bool,
    right_to_left: bool,
    /// Top-down RGBA the reader must produce.
    expected: Vec<u8>,
    file: Vec<u8>,
}

fn tga_case() -> impl Strategy<Value = TgaCase> {
    (
        1usize..9,
        1usize..9,
        prop_oneof![Just(24u8), Just(32u8), Just(8u8)],
        any::<bool>(),
        any::<bool>(),
        any::<bool>(),
        vec(any::<u8>(), 64 * 4),
        // Few distinct values so RLE runs actually occur.
        any::<bool>(),
    )
        .prop_map(|(w, h, bpp, rle, top_left, rtl, noise, flat)| {
            let bytes_pp = usize::from(bpp / 8);
            // Source pixels in top-down, left-to-right order.
            let mut src: Vec<Vec<u8>> = (0..w * h)
                .map(|i| noise[i * 4..i * 4 + bytes_pp].to_vec())
                .collect();
            if flat {
                for p in &mut src {
                    for b in p.iter_mut() {
                        *b &= 0x03;
                    }
                }
            }
            // Expected RGBA.
            let mut expected = Vec::new();
            for p in &src {
                expected.extend_from_slice(&match bpp {
                    8 => [p[0], p[0], p[0], 255],
                    24 => [p[2], p[1], p[0], 255],
                    _ => [p[2], p[1], p[0], p[3]],
                });
            }
            // Stored order: rows top-down or bottom-up, each optionally reversed.
            let mut stored = Vec::new();
            let rows: Vec<usize> = if top_left {
                (0..h).collect()
            } else {
                (0..h).rev().collect()
            };
            for y in rows {
                let mut row: Vec<Vec<u8>> = src[y * w..(y + 1) * w].to_vec();
                if rtl {
                    row.reverse();
                }
                stored.extend(row);
            }
            let image_type = match (bpp, rle) {
                (8, false) => 3,
                (8, true) => 11,
                (_, false) => 2,
                (_, true) => 10,
            };
            let data = if rle {
                rle_encode(&stored)
            } else {
                stored.concat()
            };
            let desc =
                (u8::from(top_left) << 5) | (u8::from(rtl) << 4) | if bpp == 32 { 8 } else { 0 };
            let file = tga_bytes(image_type, bpp, desc, w as u16, h as u16, &data);
            TgaCase {
                w,
                h,
                bpp,
                rle,
                top_left,
                right_to_left: rtl,
                expected,
                file,
            }
        })
}

proptest! {
    #[test]
    fn tga_round_trips_through_every_layout(case in tga_case()) {
        let t = Tga::parse(&case.file).unwrap();
        prop_assert_eq!((t.width as usize, t.height as usize), (case.w, case.h));
        prop_assert_eq!(t.source_bits_per_pixel, case.bpp);
        prop_assert_eq!(t.rle, case.rle);
        prop_assert_eq!(t.has_alpha, case.bpp == 32);
        prop_assert_eq!(&t.pixels, &case.expected, "top_left={} rtl={}", case.top_left, case.right_to_left);
    }

    #[test]
    fn tga_arbitrary_bytes_never_panic(bytes in vec(any::<u8>(), 0..400)) {
        let _ = Tga::parse(&bytes);
        // With a plausible header so the pixel decoders are reached.
        for image_type in [2u8, 3, 10, 11] {
            let mut f = tga_bytes(image_type, 24, 0, 5, 4, &[]);
            f.extend_from_slice(&bytes);
            let _ = Tga::parse(&f);
            let mut f = tga_bytes(image_type, 8, 0x30, 7, 3, &[]);
            f.extend_from_slice(&bytes);
            let _ = Tga::parse(&f);
        }
    }

    #[test]
    fn tga_header_fields_never_panic(
        header in vec(any::<u8>(), 18),
        body in vec(any::<u8>(), 0..64),
    ) {
        let mut f = header;
        f.extend_from_slice(&body);
        let _ = Tga::parse(&f);
    }

    #[test]
    fn tga_mutated_and_truncated_files_never_panic(
        case in tga_case(),
        edits in vec((any::<Index>(), any::<u8>()), 0..6),
        cut in proptest::option::of(any::<Index>()),
    ) {
        let bytes = mutate(case.file, &edits, cut);
        if let Ok(t) = Tga::parse(&bytes) {
            prop_assert_eq!(t.pixels.len(), t.width as usize * t.height as usize * 4);
        }
    }
}

// ---- TPC -------------------------------------------------------------------

fn tpc_header(data_size: u32, w: u16, h: u16, enc: u8, mips: u8) -> Vec<u8> {
    let mut f = Vec::new();
    f.extend_from_slice(&data_size.to_le_bytes());
    f.extend_from_slice(&1.0f32.to_le_bytes());
    f.extend_from_slice(&w.to_le_bytes());
    f.extend_from_slice(&h.to_le_bytes());
    f.push(enc);
    f.push(mips);
    f.resize(128, 0);
    f
}

/// Independent layout model: (width, height) of each mip level.
fn chain(w: u32, h: u32) -> Vec<(u32, u32)> {
    let mut v = vec![(w, h)];
    let (mut w, mut h) = (w, h);
    while w > 1 || h > 1 {
        w = (w / 2).max(1);
        h = (h / 2).max(1);
        v.push((w, h));
    }
    v
}

#[derive(Debug, Clone, Copy)]
enum Kind {
    Grey,
    Rgb,
    Rgba,
    Dxt1,
    Dxt5,
}

fn mip_size(kind: Kind, w: u32, h: u32) -> usize {
    let (w, h) = (w as usize, h as usize);
    match kind {
        Kind::Grey => w * h,
        Kind::Rgb => w * h * 3,
        Kind::Rgba => w * h * 4,
        Kind::Dxt1 => w.div_ceil(4) * h.div_ceil(4) * 8,
        Kind::Dxt5 => w.div_ceil(4) * h.div_ceil(4) * 16,
    }
}

#[derive(Debug, Clone)]
struct TpcCase {
    kind: Kind,
    cube: bool,
    /// Expected stored bytes of (layer, mip).
    mips: Vec<Vec<Vec<u8>>>,
    txi: Vec<u8>,
    file: Vec<u8>,
}

fn tpc_case() -> impl Strategy<Value = TpcCase> {
    (
        prop_oneof![
            Just(Kind::Grey),
            Just(Kind::Rgb),
            Just(Kind::Rgba),
            Just(Kind::Dxt1),
            Just(Kind::Dxt5)
        ],
        1u32..12,
        1u32..12,
        any::<bool>(),
        1usize..6,
        vec(any::<u8>(), 6 * 12 * 12 * 4 * 2),
        vec(any::<u8>(), 0..20),
    )
        .prop_map(|(kind, w, h, cube, mip_limit, noise, txi)| {
            // A plain texture exactly six times as tall as wide would read as a cube map.
            let h = if h == 6 * w { h + 1 } else { h };
            let (w, h, layers) = if cube { (w, w, 6) } else { (w, h, 1) };
            let levels = chain(w, h);
            let count = mip_limit.min(levels.len());
            let mut cursor = 0;
            let mut payload = Vec::new();
            let mut mips = Vec::new();
            for _ in 0..layers {
                let mut layer = Vec::new();
                for &(mw, mh) in &levels[..count] {
                    let n = mip_size(kind, mw, mh);
                    let bytes: Vec<u8> =
                        (0..n).map(|i| noise[(cursor + i) % noise.len()]).collect();
                    cursor += n;
                    payload.extend_from_slice(&bytes);
                    layer.push(bytes);
                }
                mips.push(layer);
            }
            let (data_size, enc) = match kind {
                Kind::Grey => (0, 1),
                Kind::Rgb => (0, 2),
                Kind::Rgba => (0, 4),
                Kind::Dxt1 => (mip_size(kind, w, h) as u32, 2),
                Kind::Dxt5 => (mip_size(kind, w, h) as u32, 4),
            };
            let mut file = tpc_header(data_size, w as u16, (h * layers) as u16, enc, count as u8);
            file.extend_from_slice(&payload);
            file.extend_from_slice(&txi);
            TpcCase {
                kind,
                cube,
                mips,
                txi,
                file,
            }
        })
}

proptest! {
    #[test]
    fn tpc_round_trips_through_every_format(case in tpc_case()) {
        let t = Tpc::parse(&case.file).unwrap();
        prop_assert_eq!(t.is_cube_map(), case.cube);
        prop_assert_eq!(t.layer_count as usize, case.mips.len());
        prop_assert_eq!(t.mip_count as usize, case.mips[0].len());
        for (l, layer) in case.mips.iter().enumerate() {
            for (m, bytes) in layer.iter().enumerate() {
                prop_assert_eq!(t.mip_bytes(l as u32, m as u32).unwrap(), bytes.as_slice());
                let img = t.decode_rgba8(l as u32, m as u32).unwrap();
                prop_assert_eq!(img.pixels.len(), img.width as usize * img.height as usize * 4);
                let file_order = t.decode_rgba8_file_order(l as u32, m as u32).unwrap();
                let mut again = img.clone();
                again.flip_vertical();
                prop_assert_eq!(&again, &file_order);
            }
        }
        prop_assert_eq!(&t.txi, &case.txi);
        prop_assert_eq!(TpcInfo::parse(&case.file).unwrap(), t.info());
        // Uncompressed RGBA is the identity.
        if matches!(case.kind, Kind::Rgba) {
            let got = t.decode_rgba8_file_order(0, 0).unwrap();
            prop_assert_eq!(&got.pixels, &case.mips[0][0]);
        }
        let _ = t.txi_view();
    }

    #[test]
    fn tpc_arbitrary_bytes_never_panic(bytes in vec(any::<u8>(), 0..600)) {
        decode_everything(&bytes);
        let mut f = vec![0u8; 128];
        f.extend_from_slice(&bytes);
        decode_everything(&f);
    }

    #[test]
    fn tpc_random_headers_never_panic(
        data_size in prop_oneof![Just(0u32), 1u32..300, any::<u32>()],
        w in prop_oneof![1u16..40, any::<u16>()],
        h in prop_oneof![1u16..40, any::<u16>()],
        enc in prop_oneof![Just(1u8), Just(2), Just(4), any::<u8>()],
        mips in any::<u8>(),
        body in vec(any::<u8>(), 0..2048),
    ) {
        let mut f = tpc_header(data_size, w, h, enc, mips);
        f.extend_from_slice(&body);
        decode_everything(&f);
    }

    #[test]
    fn tpc_mutated_and_truncated_files_never_panic(
        case in tpc_case(),
        edits in vec((any::<Index>(), any::<u8>()), 0..6),
        cut in proptest::option::of(any::<Index>()),
    ) {
        decode_everything(&mutate(case.file, &edits, cut));
    }

    #[test]
    fn txi_arbitrary_bytes_never_panic(bytes in vec(any::<u8>(), 0..400)) {
        let v = Txi::parse(&bytes);
        let _ = v.get("proceduretype");
    }
}

/// Parse and, on success, decode every layer and mip: nothing may panic.
fn decode_everything(bytes: &[u8]) {
    let info = TpcInfo::parse(bytes);
    if let Ok(t) = Tpc::parse(bytes) {
        assert_eq!(info.unwrap(), t.info());
        for l in 0..t.layer_count {
            for m in 0..t.mip_count {
                let _ = t.decode_rgba8(l, m);
            }
        }
        let _ = t.txi_view();
    }
}
