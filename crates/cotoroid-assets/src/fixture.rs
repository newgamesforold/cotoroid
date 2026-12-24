// SPDX-License-Identifier: GPL-3.0-or-later

//! Synthetic textures and fake caches for tests (hidden from the docs).
//!
//! Everything here is built in code from formulas; no game content is read or
//! embedded (`AGENTS.md` hard rule 1). [`write_texture_fixture`] lays down two
//! small caches with the real directory layout, one at converter version 19
//! (DDS) and one at version 18 (PNG), for the Godot loader's smoke test.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::{Value, json};

use crate::bc::{BlockFormat, Encoder, box_mip, encode_level};
use crate::cache::{ContentDigest, Fingerprint, INDEX_FORMAT, Index, SourceInfo, TextureEntry};
use crate::dds::StoredFormat;
use crate::texture::{
    TextureKind, TextureOutput, convert_tga, convert_tpc, encode_png, tga_top_png, tpc_top_png,
};
use crate::{AssetError, CONVERTER_NAME, sha256_hex};

/// A TPC file: 128-byte header, `data`, then the TXI text. `data_size` is
/// the header field (0 for uncompressed data).
#[must_use]
pub fn tpc_bytes(
    width: u16,
    header_height: u16,
    encoding: u8,
    data_size: u32,
    mips: u8,
    data: &[u8],
    txi: &str,
) -> Vec<u8> {
    let mut out = vec![0_u8; 128];
    out[0..4].copy_from_slice(&data_size.to_le_bytes());
    out[4..8].copy_from_slice(&1.0_f32.to_le_bytes());
    out[8..10].copy_from_slice(&width.to_le_bytes());
    out[10..12].copy_from_slice(&header_height.to_le_bytes());
    out[12] = encoding;
    out[13] = mips;
    out.extend_from_slice(data);
    out.extend_from_slice(txi.as_bytes());
    out
}

/// An uncompressed 32-bit TGA of top-row-first RGBA pixels.
#[must_use]
pub fn tga_bytes(width: u16, height: u16, rgba: &[u8]) -> Vec<u8> {
    let mut out = vec![0_u8; 18];
    out[2] = 2;
    out[12..14].copy_from_slice(&width.to_le_bytes());
    out[14..16].copy_from_slice(&height.to_le_bytes());
    out[16] = 32;
    out[17] = 0x28;
    for p in rgba.as_chunks::<4>().0 {
        out.extend_from_slice(&[p[2], p[1], p[0], p[3]]);
    }
    out
}

/// A smooth test picture, top row first: the top half is reddish and opaque,
/// the bottom half bluish with `bottom_alpha`; the green channel runs left to
/// right.
#[must_use]
pub fn test_image(width: u32, height: u32, bottom_alpha: u8) -> Vec<u8> {
    let mut out = Vec::with_capacity(width as usize * height as usize * 4);
    for y in 0..height {
        for x in 0..width {
            let g = (40 + x * 60 / width.max(1)) as u8;
            if y < height.div_ceil(2) {
                out.extend_from_slice(&[220, g, 30, 255]);
            } else {
                out.extend_from_slice(&[30, g, 200, bottom_alpha]);
            }
        }
    }
    out
}

fn flip_rows(rgba: &[u8], width: u32) -> Vec<u8> {
    let row = width as usize * 4;
    rgba.chunks_exact(row).rev().flatten().copied().collect()
}

/// The data of a DXT TPC: `mips` levels of the box-averaged chain of
/// `rgba_top_first`, each flipped to file order (bottom row first) and
/// encoded. Returns `(data_size, data)`.
#[must_use]
pub fn dxt_tpc_data(
    format: BlockFormat,
    width: u32,
    height: u32,
    mips: u32,
    rgba_top_first: &[u8],
) -> (u32, Vec<u8>) {
    let encoder = match format {
        BlockFormat::Bc1 => Encoder::Bc1,
        BlockFormat::Bc3 => Encoder::Bc3,
    };
    let (mut w, mut h, mut px) = (width, height, rgba_top_first.to_vec());
    let mut data = Vec::new();
    let mut first = 0;
    for level in 0..mips {
        let level_data = encode_level(encoder, &flip_rows(&px, w), w, h);
        if level == 0 {
            first = level_data.len() as u32;
        }
        data.extend_from_slice(&level_data);
        if w == 1 && h == 1 {
            break;
        }
        (w, h, px) = box_mip(&px, w, h);
    }
    (first, data)
}

/// A flat-colour BC1 (DXT1) block, exact for colours whose channels are 0 or
/// 255: `c0 = colour`, `c1 = 0`, all indices 0.
fn flat_bc1_block(rgb: [u8; 3]) -> [u8; 8] {
    let c565 =
        (u16::from(rgb[0] >> 3) << 11) | (u16::from(rgb[1] >> 2) << 5) | u16::from(rgb[2] >> 3);
    let mut b = [0_u8; 8];
    b[0..2].copy_from_slice(&c565.to_le_bytes());
    b
}

/// The six flat colours of the cube fixture, by TPC file face.
pub const CUBE_FACE_COLOURS: [[u8; 4]; 6] = [
    [255, 0, 0, 255],
    [0, 255, 0, 255],
    [0, 0, 255, 255],
    [255, 255, 0, 255],
    [0, 255, 255, 255],
    [255, 0, 255, 255],
];

/// A DXT1 cube-map TPC of `size` x `size` faces, every face one flat colour
/// ([`CUBE_FACE_COLOURS`] by file face), with a full mip chain.
#[must_use]
pub fn cube_tpc(size: u16) -> Vec<u8> {
    let mut data = Vec::new();
    let mut first = 0_u32;
    let mips = 16 - size.leading_zeros();
    for colour in CUBE_FACE_COLOURS {
        let block = flat_bc1_block([colour[0], colour[1], colour[2]]);
        for level in 0..mips {
            let s = (u32::from(size) >> level).max(1);
            let blocks = (s.div_ceil(4) * s.div_ceil(4)) as usize;
            if level == 0 && first == 0 {
                first = (blocks * 8) as u32;
            }
            for _ in 0..blocks {
                data.extend_from_slice(&block);
            }
        }
    }
    tpc_bytes(size, size * 6, 2, first, mips as u8, &data, "")
}

fn source_info(key: &str, bytes: &[u8]) -> SourceInfo {
    SourceInfo {
        key: key.to_owned(),
        layer: "synthetic".to_owned(),
        provider: "fixture".to_owned(),
        size: bytes.len() as u64,
        sha256: sha256_hex(bytes),
        shadowed: Vec::new(),
    }
}

struct Spec {
    resref: &'static str,
    key: &'static str,
    bytes: Vec<u8>,
    tga: bool,
    /// (x, y) probes of the top level and their exact or approximate colour.
    probes: Vec<((u32, u32), [u8; 4])>,
    tolerance: u8,
}

fn specs() -> Vec<Spec> {
    let img = |w, h, a| test_image(w, h, a);
    let probe = |px: &[u8], w: u32, h: u32| -> Vec<((u32, u32), [u8; 4])> {
        let at = |x: u32, y: u32| {
            let o = (y as usize * w as usize + x as usize) * 4;
            [px[o], px[o + 1], px[o + 2], px[o + 3]]
        };
        vec![((0, 0), at(0, 0)), ((0, h - 1), at(0, h - 1))]
    };
    let mut out = Vec::new();

    let px = img(64, 32, 255);
    let (ds, data) = dxt_tpc_data(BlockFormat::Bc1, 64, 32, 7, &px);
    out.push(Spec {
        resref: "fx_bc1",
        key: "fx_bc1.tpc",
        bytes: tpc_bytes(64, 32, 2, ds, 7, &data, ""),
        tga: false,
        probes: probe(&px, 64, 32),
        tolerance: 24,
    });

    let px = img(32, 32, 128);
    let (ds, data) = dxt_tpc_data(BlockFormat::Bc3, 32, 32, 1, &px);
    out.push(Spec {
        resref: "fx_bc3",
        key: "fx_bc3.tpc",
        bytes: tpc_bytes(32, 32, 4, ds, 1, &data, ""),
        tga: false,
        probes: probe(&px, 32, 32),
        tolerance: 24,
    });

    let px = img(48, 16, 128);
    out.push(Spec {
        resref: "fx_bc7",
        key: "fx_bc7.tga",
        bytes: tga_bytes(48, 16, &px),
        tga: true,
        probes: probe(&px, 48, 16),
        tolerance: 12,
    });

    let grey: Vec<u8> = (0..16_u32)
        .flat_map(|file_row| {
            // File order is bottom first: the top row (last in the file) is 0.
            let v = ((15 - file_row) * 255 / 15) as u8;
            std::iter::repeat_n(v, 16)
        })
        .collect();
    out.push(Spec {
        resref: "fx_grey",
        key: "fx_grey.tpc",
        bytes: tpc_bytes(16, 16, 1, 0, 1, &grey, ""),
        tga: false,
        probes: vec![((0, 0), [0, 0, 0, 255]), ((0, 15), [255, 255, 255, 255])],
        tolerance: 12,
    });

    let px = img(6, 10, 255);
    out.push(Spec {
        resref: "fx_odd",
        key: "fx_odd.tga",
        bytes: tga_bytes(6, 10, &px),
        tga: true,
        probes: probe(&px, 6, 10),
        tolerance: 0,
    });

    out.push(Spec {
        resref: "fx_cube",
        key: "fx_cube.tpc",
        bytes: cube_tpc(16),
        tga: false,
        probes: Vec::new(),
        tolerance: 0,
    });
    out
}

fn gl_format_v19(f: StoredFormat) -> u32 {
    match f {
        StoredFormat::Bc1 => 17,
        StoredFormat::Bc3 => 19,
        StoredFormat::Bc7 => 22,
        StoredFormat::Rgba8 => 5,
    }
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), AssetError> {
    crate::cache::write_atomic(path, bytes)
}

fn fingerprint(id: &str, version: u32) -> Fingerprint {
    Fingerprint {
        id: id.to_owned(),
        content: ContentDigest::Stat {
            files: 0,
            sha256: sha256_hex(b"fixture"),
        },
        converter_version: version,
        profile: "k1-patched".to_owned(),
        texture_quality: "high".to_owned(),
    }
}

fn empty_index(fp: &Fingerprint) -> Index {
    Index {
        format: INDEX_FORMAT.to_owned(),
        converter: CONVERTER_NAME.to_owned(),
        converter_version: fp.converter_version,
        profile: fp.profile.clone(),
        fingerprint: fp.id.clone(),
        texture_quality: fp.texture_quality.clone(),
        content: fp.content.clone(),
        models: BTreeMap::new(),
        stunts: BTreeMap::new(),
        textures: BTreeMap::new(),
        missing_textures: BTreeMap::new(),
        failures: BTreeMap::new(),
    }
}

fn colour(c: [u8; 4]) -> Value {
    json!(c)
}

/// Writes two fake caches and their expectations under `dir`:
///
/// * `dir/v19/assets/0123456789abcdef/` (`stamp.json` with
///   `converter_version` 19, `index.json`, `textures/<resref>.dds` made by
///   [`convert_tpc`] and [`convert_tga`]) and `dir/v19/assets/LATEST`;
/// * `dir/v18/assets/fedcba9876543210/` (`converter_version` 18, the PNG
///   layout: `textures/<resref>.png`, and `textures/fx_cube.face0.png` to
///   `face5.png`) and `dir/v18/assets/LATEST`;
/// * `dir/expect.json`: per version and resref, `kind`, `width`, `height`,
///   `mips`, `stored_format` (v19), `godot_format` (the `Image.Format` the
///   loaded image must have), `probes` (`x`, `y`, `rgba` of the top level,
///   compared within `tolerance` per channel) and, for the cube,
///   `slot_colours`: the colour of every face of Godot slots 0..5
///   (+X -X +Y -Y +Z -Z); for v18 `file_face_colours` are by `faceN.png`.
///
/// The textures: `fx_bc1` (opaque DXT1 64x32, full mips), `fx_bc3` (DXT5
/// 32x32, one mip), `fx_bc7` (RGBA TGA 48x16), `fx_grey` (greyscale 16x16),
/// `fx_odd` (TGA 6x10, stored RGBA8), `fx_cube` (DXT1 cube, 16x16 faces, one
/// flat colour each).
///
/// # Errors
///
/// Conversion or I/O errors.
pub fn write_texture_fixture(dir: &Path) -> Result<(), AssetError> {
    let (id19, id18) = ("0123456789abcdef", "fedcba9876543210");
    let fp19 = fingerprint(id19, 19);
    let fp18 = fingerprint(id18, 18);
    let base19 = dir.join("v19").join("assets");
    let base18 = dir.join("v18").join("assets");
    let (d19, d18) = (base19.join(id19), base18.join(id18));
    let mut idx19 = empty_index(&fp19);
    let mut idx18: Value =
        serde_json::to_value(empty_index(&fp18)).map_err(|e| AssetError::Index(e.to_string()))?;
    let mut expect19 = serde_json::Map::new();
    let mut expect18 = serde_json::Map::new();
    let mut tex18 = serde_json::Map::new();

    for spec in specs() {
        let out: TextureOutput = if spec.tga {
            convert_tga(&spec.bytes)?
        } else {
            convert_tpc(&spec.bytes)?
        };
        let rel19 = format!("textures/{}.dds", spec.resref);
        write(&d19.join(&rel19), &out.dds)?;
        let source = source_info(spec.key, &spec.bytes);
        idx19.textures.insert(
            spec.resref.to_owned(),
            TextureEntry {
                files: vec![rel19],
                kind: out.kind,
                width: out.width,
                height: out.height,
                format: out.format.clone(),
                has_alpha: out.has_alpha,
                source_mips: out.source_mips,
                stored_format: out.stored_format,
                mips: out.mips,
                colour_space: out.colour_space,
                passthrough_mips: out.passthrough_mips,
                source_width: out.source_width,
                source_height: out.source_height,
                bytes: out.dds.len() as u64,
                txi: out.txi.clone(),
                alpha_test: out.alpha_test,
                source: source.clone(),
                txi_source: None,
                bc7_large: String::new(),
            },
        );

        let probes: Vec<Value> = spec
            .probes
            .iter()
            .map(|((x, y), rgba)| json!({ "x": x, "y": y, "rgba": colour(*rgba) }))
            .collect();
        let kind = if out.kind == TextureKind::Cube {
            "cube"
        } else {
            "2d"
        };
        let mut e19 = json!({
            "kind": kind,
            "width": out.width,
            "height": out.height,
            "mips": out.mips,
            "stored_format": out.stored_format.name(),
            "colour_space": out.colour_space.name(),
            "godot_format": gl_format_v19(out.stored_format),
            "probes": probes,
            "tolerance": spec.tolerance,
        });

        // The v18 side: PNGs of the same synthetic pixels.
        let mut files18 = Vec::new();
        let mut v18_alpha = false;
        if out.kind == TextureKind::Cube {
            let tpc = cotoroid_formats::tpc::Tpc::parse(&spec.bytes)?;
            for face in 0..6 {
                let img = tpc.decode_rgba8(face, 0)?;
                let (png, alpha) = encode_png(img.width, img.height, &img.pixels)?;
                v18_alpha |= alpha;
                let rel = format!("textures/{}.face{face}.png", spec.resref);
                write(&d18.join(&rel), &png)?;
                files18.push(rel);
            }
            let by_slot: Vec<Value> = crate::texture::CUBE_FACE_ORDER
                .iter()
                .map(|&f| colour(CUBE_FACE_COLOURS[f as usize]))
                .collect();
            e19["slot_colours"] = Value::Array(by_slot);
        } else {
            let png = if spec.tga {
                tga_top_png(&spec.bytes)?
            } else {
                tpc_top_png(&spec.bytes)?
            };
            v18_alpha = png.has_alpha;
            let rel = format!("textures/{}.png", spec.resref);
            write(&d18.join(&rel), &png.png)?;
            files18.push(rel);
        }
        let mut e18 = json!({
            "kind": kind,
            "width": out.source_width,
            "height": out.source_height,
            "godot_format": if v18_alpha { 5 } else { 4 },
            "probes": e19["probes"].clone(),
            "tolerance": spec.tolerance,
        });
        if out.kind == TextureKind::Cube {
            e18["file_face_colours"] =
                Value::Array(CUBE_FACE_COLOURS.iter().map(|c| colour(*c)).collect());
            e18["slot_colours"] = e19["slot_colours"].clone();
        }
        expect19.insert(spec.resref.to_owned(), e19);
        expect18.insert(spec.resref.to_owned(), e18);

        let mut entry = serde_json::to_value(&idx19.textures[spec.resref])
            .map_err(|e| AssetError::Index(e.to_string()))?;
        if let Some(o) = entry.as_object_mut() {
            for k in [
                "stored_format",
                "mips",
                "colour_space",
                "passthrough_mips",
                "source_width",
                "source_height",
            ] {
                o.remove(k);
            }
            o.insert("files".into(), json!(files18));
            o.insert("width".into(), json!(out.source_width));
            o.insert("height".into(), json!(out.source_height));
        }
        tex18.insert(spec.resref.to_owned(), entry);
    }
    idx18["textures"] = Value::Object(tex18);

    write(&d19.join("index.json"), &pretty(&idx19)?)?;
    write(&d19.join("stamp.json"), &pretty(&fp19)?)?;
    write(&base19.join("LATEST"), format!("{id19}\n").as_bytes())?;
    write(&d18.join("index.json"), &pretty(&idx18)?)?;
    write(&d18.join("stamp.json"), &pretty(&fp18)?)?;
    write(&base18.join("LATEST"), format!("{id18}\n").as_bytes())?;
    let expect = json!({
        "v19": Value::Object(expect19),
        "v18": Value::Object(expect18),
        "v19_dir": format!("v19/assets/{id19}"),
        "v18_dir": format!("v18/assets/{id18}"),
    });
    write(&dir.join("expect.json"), &pretty(&expect)?)
}

fn pretty<T: serde::Serialize>(v: &T) -> Result<Vec<u8>, AssetError> {
    serde_json::to_vec_pretty(v).map_err(|e| AssetError::Index(e.to_string()))
}

/// An RGBA8 DDS (full mip chain) of top-row-first pixels, for tests that need
/// a texture file a `.glb` can link.
///
/// # Errors
///
/// [`AssetError::Dds`] when `rgba` does not match the size.
pub fn rgba8_dds(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, AssetError> {
    if rgba.len() as u64 != u64::from(width) * u64::from(height) * 4 || width == 0 || height == 0 {
        return Err(AssetError::Dds(
            "pixel buffer does not match the size".into(),
        ));
    }
    let (mut w, mut h, mut px) = (width, height, rgba.to_vec());
    let mut levels = Vec::new();
    loop {
        levels.push(px.clone());
        if w == 1 && h == 1 {
            break;
        }
        (w, h, px) = box_mip(&px, w, h);
    }
    crate::dds::Dds {
        format: StoredFormat::Rgba8,
        srgb: true,
        width,
        height,
        faces: vec![levels],
    }
    .write()
}
