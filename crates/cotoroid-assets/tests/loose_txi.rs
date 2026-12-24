// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! A TGA reads the loose `.txi` of the same resref from the resource stack
//! (ADR-0004 section 27). Since section 28 the lookup is independent
//! of the pixel winner: a loose `.txi` replaces an embedded TXI outright, and a
//! TGA that replaces a TPC inherits the TPC's embedded TXI. Synthetic content
//! only.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use cotoroid_assets::convert::{BuildRequest, Converter};
use cotoroid_assets::fixture::{test_image, tga_bytes};
use cotoroid_assets::texture::{
    ColourSpace, ConvertOptions, convert_tga_with, convert_tga_with_txi,
};
use cotoroid_formats::mdl::synthetic::{SynKind, SynMesh, SynNode, SyntheticModel};
use cotoroid_resources::{
    ContentProfile, MemoryProvider, ProfileId, ProviderKind, ResourceKey, ResourceManager,
    SharedProvider, TextureQuality,
};
use serde_json::Value;

/// A model with one mesh per bitmap.
fn model(bitmaps: &[&str]) -> (Vec<u8>, Vec<u8>) {
    let mut m = SyntheticModel::new("room");
    for (i, bitmap) in bitmaps.iter().enumerate() {
        let mut n = SynNode::dummy(&format!("geo{i}"), Some(0));
        n.kind = SynKind::TriMesh(SynMesh {
            positions: vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            normals: Some(vec![[0.0, 0.0, 1.0]; 3]),
            uv1: Some(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]),
            uv2: None,
            faces: vec![[0, 1, 2]],
            bitmap: (*bitmap).to_owned(),
            lightmap: String::new(),
            render: true,
        });
        m.add(n);
    }
    m.build()
}

/// A 16x16 32-bit TGA whose bottom half has alpha 128.
fn tga_alpha() -> Vec<u8> {
    tga_bytes(16, 16, &test_image(16, 16, 128))
}

/// A 4x4 DXT1 TPC (no alpha, no TXI).
fn tpc() -> Vec<u8> {
    let mut f = vec![0_u8; 128];
    f[0..4].copy_from_slice(&8_u32.to_le_bytes());
    f[8..10].copy_from_slice(&4_u16.to_le_bytes());
    f[10..12].copy_from_slice(&4_u16.to_le_bytes());
    f[12] = 2;
    f[13] = 1;
    f.extend_from_slice(&[0x00, 0xF8, 0x00, 0x00, 0, 0, 0, 0]);
    f
}

/// A 4x4 DXT5 TPC (alpha 0 everywhere) followed by the embedded `txi`.
fn tpc_dxt5(txi: &str) -> Vec<u8> {
    let mut f = vec![0_u8; 128];
    f[0..4].copy_from_slice(&16_u32.to_le_bytes());
    f[8..10].copy_from_slice(&4_u16.to_le_bytes());
    f[10..12].copy_from_slice(&4_u16.to_le_bytes());
    f[12] = 4;
    f[13] = 1;
    f.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0]);
    f.extend_from_slice(&[0x00, 0xF8, 0x00, 0x00, 0, 0, 0, 0]);
    f.extend_from_slice(txi.as_bytes());
    f
}

#[derive(Default)]
struct Stack {
    chitin: Vec<(&'static str, Vec<u8>)>,
    overrides: Vec<(&'static str, Vec<u8>)>,
}

impl Stack {
    fn manager(&self) -> ResourceManager {
        let mut chitin = MemoryProvider::new("chitin:test.bif", ProviderKind::Chitin);
        let mut overrides = MemoryProvider::new("override", ProviderKind::Override);
        for (k, v) in &self.chitin {
            chitin.push(ResourceKey::parse(k).unwrap(), v.clone());
        }
        for (k, v) in &self.overrides {
            overrides.push(ResourceKey::parse(k).unwrap(), v.clone());
        }
        let mut layers: BTreeMap<ProviderKind, Vec<SharedProvider>> = BTreeMap::new();
        layers.insert(ProviderKind::Chitin, vec![Arc::new(chitin)]);
        layers.insert(ProviderKind::Override, vec![Arc::new(overrides)]);
        ResourceManager::from_layers(layers).unwrap()
    }
}

fn profile(root: &Path) -> ContentProfile {
    std::fs::create_dir_all(root).unwrap();
    std::fs::write(root.join("chitin.key"), b"x").unwrap();
    ContentProfile {
        id: ProfileId::K1Patched,
        install_root: root.to_path_buf(),
        language: "en".into(),
        k1cp_version: None,
        k1cp_hotfix: None,
        mod_set: None,
    }
}

fn request() -> BuildRequest {
    BuildRequest {
        models: BTreeSet::from(["room".to_owned()]),
        textures: BTreeSet::new(),
        dependencies: true,
        stunt_variants: BTreeSet::new(),
    }
}

/// Builds `room` from `stack` into `root` and returns the converter's index
/// and the model's glTF JSON.
fn build(root: &Path, stack: &Stack) -> (cotoroid_assets::cache::Index, Value, (usize, usize)) {
    let manager = stack.manager();
    let mut conv = Converter::open(
        &manager,
        &profile(&root.join("install")),
        &root.join("caches"),
        None,
        TextureQuality::High,
    )
    .unwrap()
    .without_texture_store();
    let summary = conv.build(&request()).unwrap();
    conv.save_index().unwrap();
    let index = conv.index().clone();
    let glb = std::fs::read(conv.layout().abs(&index.models["room"].file)).unwrap();
    let json_len = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
    let json: Value = serde_json::from_slice(&glb[20..20 + json_len]).unwrap();
    (
        index,
        json,
        (summary.textures.converted, summary.textures.cached),
    )
}

fn material<'a>(json: &'a Value, bitmap: &str) -> &'a Value {
    json["materials"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["extras"]["kotor"]["bitmap"] == bitmap)
        .unwrap()
}

fn mode(json: &Value, bitmap: &str) -> String {
    material(json, bitmap)
        .get("alphaMode")
        .and_then(Value::as_str)
        .unwrap_or("OPAQUE")
        .to_owned()
}

fn kv(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

#[test]
fn a_tga_takes_blending_and_surface_from_its_loose_txi() {
    let dir = tempfile::tempdir().unwrap();
    let stack = Stack {
        chitin: vec![
            ("room.mdl", model(&["plain", "shiny", "fence"]).0),
            ("room.mdx", model(&["plain", "shiny", "fence"]).1),
            ("plain.tga", tga_alpha()),
            ("shiny.tga", tga_alpha()),
            ("shiny.txi", b"envmaptexture CM_Test\r\n".to_vec()),
            ("cm_test.tpc", tpc()),
            ("fence.tga", tga_alpha()),
            ("fence.txi", b"blending punchthrough\n".to_vec()),
        ],
        overrides: Vec::new(),
    };
    let (index, json, _) = build(dir.path(), &stack);

    // No TXI: the alpha channel blends.
    assert_eq!(mode(&json, "plain"), "BLEND");
    assert!(index.textures["plain"].txi.is_empty());
    assert_eq!(index.textures["plain"].txi_source, None);

    // An environment map makes the alpha a mask for the reflection.
    assert_eq!(mode(&json, "shiny"), "OPAQUE");
    let surface = &material(&json, "shiny")["extras"]["kotor"]["surface"];
    assert_eq!(surface["envmap"], "cm_test");
    assert_eq!(surface["envmap_kind"], "2d");
    let shiny = &index.textures["shiny"];
    assert_eq!(shiny.txi, kv(&[("envmaptexture", "CM_Test")]));
    let source = shiny.txi_source.as_ref().unwrap();
    assert_eq!(source.key, "shiny.txi");
    assert_eq!(
        source.sha256,
        cotoroid_assets::sha256_hex(b"envmaptexture CM_Test\r\n")
    );
    assert!(index.textures.contains_key("cm_test"));

    // Punch-through blending is an alpha test.
    assert_eq!(mode(&json, "fence"), "MASK");
    assert_eq!(
        index.textures["fence"].txi,
        kv(&[("blending", "punchthrough")])
    );
}

#[test]
fn the_txi_of_the_higher_layer_wins() {
    let dir = tempfile::tempdir().unwrap();
    let (mdl, mdx) = model(&["wall"]);
    let stack = Stack {
        chitin: vec![
            ("room.mdl", mdl),
            ("room.mdx", mdx),
            ("wall.tga", tga_alpha()),
            ("wall.txi", b"blending additive\n".to_vec()),
        ],
        overrides: vec![("wall.txi", b"blending punchthrough\n".to_vec())],
    };
    let (index, json, _) = build(dir.path(), &stack);
    assert_eq!(mode(&json, "wall"), "MASK");
    let wall = &index.textures["wall"];
    assert_eq!(wall.txi, kv(&[("blending", "punchthrough")]));
    let source = wall.txi_source.as_ref().unwrap();
    assert_eq!(source.provider, "override");
    assert_eq!(source.shadowed, ["chitin:test.bif"]);
}

#[test]
fn a_txi_that_appears_changes_or_goes_away_reconverts_the_cached_tga() {
    let dir = tempfile::tempdir().unwrap();
    let (mdl, mdx) = model(&["wall"]);
    let mut stack = Stack {
        chitin: vec![
            ("room.mdl", mdl),
            ("room.mdx", mdx),
            ("wall.tga", tga_alpha()),
        ],
        overrides: Vec::new(),
    };
    let (index, _, counts) = build(dir.path(), &stack);
    assert_eq!(counts, (1, 0));
    assert!(index.textures["wall"].txi.is_empty());

    // Nothing changed: cached.
    let (_, _, counts) = build(dir.path(), &stack);
    assert_eq!(counts, (0, 1));

    // The `.txi` appears (same fingerprint: the install is unchanged).
    stack
        .overrides
        .push(("wall.txi", b"blending punchthrough\n".to_vec()));
    let (index, _, counts) = build(dir.path(), &stack);
    assert_eq!(counts, (1, 0));
    assert_eq!(
        index.textures["wall"].txi,
        kv(&[("blending", "punchthrough")])
    );

    // It changes.
    stack.overrides = vec![("wall.txi", b"isbumpmap 1\n".to_vec())];
    let (index, _, counts) = build(dir.path(), &stack);
    assert_eq!(counts, (1, 0));
    assert_eq!(index.textures["wall"].txi, kv(&[("isbumpmap", "1")]));
    assert_eq!(index.textures["wall"].colour_space, ColourSpace::Linear);

    // Unchanged again: cached.
    let (_, _, counts) = build(dir.path(), &stack);
    assert_eq!(counts, (0, 1));

    // It goes away.
    stack.overrides.clear();
    let (index, _, counts) = build(dir.path(), &stack);
    assert_eq!(counts, (1, 0));
    assert!(index.textures["wall"].txi.is_empty());
    assert_eq!(index.textures["wall"].txi_source, None);
    assert_eq!(index.textures["wall"].colour_space, ColourSpace::Srgb);
}

#[test]
fn a_loose_txi_replaces_a_tpcs_embedded_txi_outright() {
    // never merged; an empty loose file still replaces.
    let dir = tempfile::tempdir().unwrap();
    let (mdl, mdx) = model(&["decal", "bare", "emptied", "own"]);
    let stack = Stack {
        chitin: vec![
            ("room.mdl", mdl),
            ("room.mdx", mdx),
            ("decal.tpc", tpc_dxt5("decal 1\n")),
            ("bare.tpc", tpc_dxt5("")),
            ("emptied.tpc", tpc_dxt5("blending punchthrough\n")),
            ("own.tpc", tpc_dxt5("decal 1\n")),
        ],
        overrides: vec![
            ("decal.txi", b"blending punchthrough\n".to_vec()),
            ("bare.txi", b"blending punchthrough\n".to_vec()),
            ("emptied.txi", Vec::new()),
        ],
    };
    let (index, json, _) = build(dir.path(), &stack);
    // Replaced, not merged: the embedded `decal 1` is gone.
    assert_eq!(
        index.textures["decal"].txi,
        kv(&[("blending", "punchthrough")])
    );
    assert_eq!(mode(&json, "decal"), "MASK");
    assert_eq!(
        index.textures["decal"].txi_source.as_ref().unwrap().key,
        "decal.txi"
    );
    // A lone loose `.txi` applies to a TPC without an embedded one.
    assert_eq!(mode(&json, "bare"), "MASK");
    // A 0-byte loose `.txi` wipes the embedded TXI.
    assert!(index.textures["emptied"].txi.is_empty());
    assert_eq!(mode(&json, "emptied"), "BLEND");
    assert_eq!(
        index.textures["emptied"].txi_source.as_ref().unwrap().size,
        0
    );
    // No loose file: the TPC keeps its own, and records no separate source.
    assert_eq!(index.textures["own"].txi, kv(&[("decal", "1")]));
    assert_eq!(index.textures["own"].txi_source, None);
}

#[test]
fn a_tga_replacing_a_tpc_inherits_the_tpcs_embedded_txi() {
    // lookup is independent of the pixel winner.
    let dir = tempfile::tempdir().unwrap();
    let (mdl, mdx) = model(&["fence", "loose", "plain"]);
    let stack = Stack {
        chitin: vec![
            ("room.mdl", mdl),
            ("room.mdx", mdx),
            ("fence.tpc", tpc_dxt5("blending punchthrough\n")),
            ("loose.tpc", tpc_dxt5("blending additive\n")),
            ("plain.tpc", tpc_dxt5("")),
        ],
        overrides: vec![
            ("fence.tga", tga_alpha()),
            ("loose.tga", tga_alpha()),
            ("loose.txi", b"isbumpmap 1\n".to_vec()),
            ("plain.tga", tga_alpha()),
        ],
    };
    let (index, json, _) = build(dir.path(), &stack);
    let fence = &index.textures["fence"];
    assert_eq!(fence.source.key, "fence.tga");
    assert_eq!(fence.txi, kv(&[("blending", "punchthrough")]));
    assert_eq!(mode(&json, "fence"), "MASK");
    // The provenance names the TPC the TXI came from.
    let src = fence.txi_source.as_ref().unwrap();
    assert_eq!(src.key, "fence.tpc");
    assert_eq!(src.layer, "10:chitin");
    // A loose `.txi` beats the TPC's embedded one for a TGA too.
    assert_eq!(index.textures["loose"].txi, kv(&[("isbumpmap", "1")]));
    assert_eq!(
        index.textures["loose"].txi_source.as_ref().unwrap().key,
        "loose.txi"
    );
    // Neither loose TXI nor an embedded one: none.
    assert!(index.textures["plain"].txi.is_empty());
    assert_eq!(mode(&json, "plain"), "BLEND");
}

#[test]
fn the_inherited_tpc_txi_is_reconverted_when_it_changes_or_goes_away() {
    let dir = tempfile::tempdir().unwrap();
    let (mdl, mdx) = model(&["wall"]);
    let mut stack = Stack {
        chitin: vec![
            ("room.mdl", mdl),
            ("room.mdx", mdx),
            ("wall.tpc", tpc_dxt5("blending punchthrough\n")),
        ],
        overrides: vec![("wall.tga", tga_alpha())],
    };
    let (_, _, counts) = build(dir.path(), &stack);
    assert_eq!(counts, (1, 0));
    let (_, _, counts) = build(dir.path(), &stack);
    assert_eq!(counts, (0, 1));
    // The TPC the TXI comes from changes.
    stack.chitin[2] = ("wall.tpc", tpc_dxt5("blending additive\n"));
    let (index, _, counts) = build(dir.path(), &stack);
    assert_eq!(counts, (1, 0));
    assert_eq!(index.textures["wall"].txi, kv(&[("blending", "additive")]));
    // It goes away.
    stack.chitin.remove(2);
    let (index, _, counts) = build(dir.path(), &stack);
    assert_eq!(counts, (1, 0));
    assert!(index.textures["wall"].txi.is_empty());
    assert_eq!(index.textures["wall"].txi_source, None);
}

#[test]
fn punchthrough_materials_cut_at_035() {
    // Depth-write directives.
    let dir = tempfile::tempdir().unwrap();
    let (mdl, mdx) = model(&["fence"]);
    let stack = Stack {
        chitin: vec![
            ("room.mdl", mdl),
            ("room.mdx", mdx),
            ("fence.tga", tga_alpha()),
            ("fence.txi", b"blending punchthrough\n".to_vec()),
        ],
        overrides: Vec::new(),
    };
    let (_, json, _) = build(dir.path(), &stack);
    let cutoff = material(&json, "fence")["alphaCutoff"].as_f64().unwrap();
    assert!((cutoff - 0.35).abs() < 1e-6);
}

#[test]
fn convert_tga_with_txi_keeps_the_directives_and_reads_isbumpmap() {
    let tga = tga_alpha();
    let plain = convert_tga_with(&tga, ConvertOptions::default()).unwrap();
    assert!(plain.txi.is_empty());
    assert_eq!(plain.colour_space, ColourSpace::Srgb);

    let bump = convert_tga_with_txi(
        &tga,
        Some(b"isbumpmap 1\nbumpmapscaling 2\0trailing junk"),
        ConvertOptions::default(),
    )
    .unwrap();
    assert_eq!(bump.txi, kv(&[("isbumpmap", "1"), ("bumpmapscaling", "2")]));
    assert_eq!(bump.colour_space, ColourSpace::Linear);
    // The directives change nothing about the pixels.
    assert_eq!(bump.dds.len(), plain.dds.len());

    // An empty or malformed `.txi` never fails.
    let empty = convert_tga_with_txi(&tga, Some(b""), ConvertOptions::default()).unwrap();
    assert!(empty.txi.is_empty());
    let junk = convert_tga_with_txi(&tga, Some(&[0xFF, 0xFE, b'\n']), ConvertOptions::default());
    assert!(junk.is_ok());
}

#[test]
fn txi_keys_ignore_case_but_blending_values_do_not_loose_or_embedded() {
    // `Blending additive` is additive, `blending
    // Additive` is the default blend; a loose `.txi` and an embedded one
    // behave the same; a bump map overrides additive.
    let dir = tempfile::tempdir().unwrap();
    let names = [
        "lkey",
        "lval",
        "lpunch",
        "lpunchcap",
        "ekey",
        "eval",
        "epunchcap",
        "lbump",
        "ebump",
    ];
    let (mdl, mdx) = model(&names);
    let stack = Stack {
        chitin: vec![
            ("room.mdl", mdl),
            ("room.mdx", mdx),
            ("lkey.tga", tga_alpha()),
            ("lval.tga", tga_alpha()),
            ("lpunch.tga", tga_alpha()),
            ("lpunchcap.tga", tga_alpha()),
            ("lbump.tga", tga_alpha()),
            ("ekey.tpc", tpc_dxt5("Blending additive\r\n")),
            ("eval.tpc", tpc_dxt5("blending Additive\r\n")),
            ("epunchcap.tpc", tpc_dxt5("blending Punchthrough\r\n")),
            (
                "ebump.tpc",
                tpc_dxt5("blending additive\r\nbumpyshinytexture cm_x\r\n"),
            ),
        ],
        overrides: vec![
            ("lkey.txi", b"Blending additive\r\n".to_vec()),
            ("lval.txi", b"blending Additive\r\n".to_vec()),
            ("lpunch.txi", b"BLENDING punchthrough \r\n".to_vec()),
            ("lpunchcap.txi", b"blending Punchthrough\r\n".to_vec()),
            (
                "lbump.txi",
                b"blending additive\r\nbumpmaptexture lbump_b\r\n".to_vec(),
            ),
        ],
    };
    let (_, json, _) = build(dir.path(), &stack);
    let additive =
        |bitmap: &str| material(&json, bitmap)["extras"]["kotor"]["blending"] == "additive";

    // Keys: any case; the value is trimmed (CR, spaces) but exact.
    assert!(additive("lkey"));
    assert!(additive("ekey"));
    assert_eq!(mode(&json, "lpunch"), "MASK");
    // Values: only the lowercase spelling counts.
    assert!(!additive("lval"));
    assert!(!additive("eval"));
    assert_eq!(mode(&json, "lval"), "BLEND");
    assert_eq!(mode(&json, "lpunchcap"), "BLEND");
    assert_eq!(mode(&json, "epunchcap"), "BLEND");
    // A bump map wins over additive, loose or embedded.
    assert!(!additive("lbump"));
    assert!(!additive("ebump"));
}
