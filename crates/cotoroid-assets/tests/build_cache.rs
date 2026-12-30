// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! End-to-end tests of the converter over a synthetic resource stack:
//! provenance, incremental builds, dependencies, supermodel chains, failures
//! and module targets.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use cotoroid_assets::cache::{CacheLayout, ContentDigest};
use cotoroid_assets::convert::{
    BuildRequest, Converter, MAX_SUPERMODEL_DEPTH, module_targets, supermodel_chain,
};
use cotoroid_assets::texture::TextureKind;
use cotoroid_formats::gff::{FileType, Gff, ResRef as GffResRef, Struct, Value};
use cotoroid_formats::mdl::synthetic::{SynKind, SynMesh, SynNode, SyntheticModel};
use cotoroid_formats::ncs::{Instruction, Ncs, Opcode, Operands};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_resources::{
    ContentProfile, MemoryProvider, ProfileId, ProviderKind, ResRef, ResourceManager,
    SharedProvider, TextureQuality,
};

mod common;

fn mesh(bitmap: &str, lightmap: &str) -> SynMesh {
    SynMesh {
        positions: vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        normals: Some(vec![[0.0, 0.0, 1.0]; 3]),
        uv1: Some(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]),
        uv2: Some(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]),
        faces: vec![[0, 1, 2]],
        bitmap: bitmap.into(),
        lightmap: lightmap.into(),
        render: true,
    }
}

fn model(name: &str, supermodel: Option<&str>, bitmap: &str, lightmap: &str) -> (Vec<u8>, Vec<u8>) {
    let mut m = SyntheticModel::new(name);
    m.supermodel = supermodel.map(str::to_owned);
    let mut n = SynNode::dummy("geo", Some(0));
    n.kind = SynKind::TriMesh(mesh(bitmap, lightmap));
    m.add(n);
    m.build()
}

/// A 2x1 24-bit uncompressed TGA: a red pixel then a green pixel.
fn tga() -> Vec<u8> {
    let mut f = vec![0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 1, 0, 24, 0x20];
    // BGR order, top-left origin.
    f.extend_from_slice(&[0, 0, 255, 0, 255, 0]);
    f
}

/// A 4x4 DXT1 TPC whose block is solid red (no TXI).
fn tpc() -> Vec<u8> {
    let mut f = vec![0_u8; 128];
    f[0..4].copy_from_slice(&8_u32.to_le_bytes());
    f[8..10].copy_from_slice(&4_u16.to_le_bytes());
    f[10..12].copy_from_slice(&4_u16.to_le_bytes());
    f[12] = 2;
    f[13] = 1;
    // color0 = 0xF800 (red), color1 = 0, all indices 0.
    f.extend_from_slice(&[0x00, 0xF8, 0x00, 0x00, 0, 0, 0, 0]);
    f
}

struct Stack {
    chitin: MemoryProvider,
    overrides: MemoryProvider,
}

impl Stack {
    fn new() -> Self {
        Self {
            chitin: MemoryProvider::new("chitin:test.bif", ProviderKind::Chitin),
            overrides: MemoryProvider::new("override", ProviderKind::Override),
        }
    }

    fn add_model(&mut self, name: &str, files: (Vec<u8>, Vec<u8>)) {
        self.chitin.push(
            cotoroid_resources::ResourceKey::parse(&format!("{name}.mdl")).unwrap(),
            files.0,
        );
        self.chitin.push(
            cotoroid_resources::ResourceKey::parse(&format!("{name}.mdx")).unwrap(),
            files.1,
        );
    }

    fn manager(&self) -> ResourceManager {
        let mut layers: BTreeMap<ProviderKind, Vec<SharedProvider>> = BTreeMap::new();
        layers.insert(ProviderKind::Chitin, vec![Arc::new(self.chitin.clone())]);
        layers.insert(
            ProviderKind::Override,
            vec![Arc::new(self.overrides.clone())],
        );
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

fn request(models: &[&str]) -> BuildRequest {
    BuildRequest {
        models: models.iter().map(|s| (*s).to_owned()).collect(),
        textures: BTreeSet::new(),
        dependencies: true,
        stunt_variants: BTreeSet::new(),
    }
}

fn read_dds(path: &Path) -> cotoroid_assets::dds::Dds {
    cotoroid_assets::dds::Dds::read(&std::fs::read(path).unwrap()).unwrap()
}

#[test]
fn a_model_and_its_textures_are_converted_with_provenance() {
    let dir = tempfile::tempdir().unwrap();
    let mut stack = Stack::new();
    stack.add_model("room", model("room", None, "wall_a", "lm_01"));
    stack.chitin.push(
        cotoroid_resources::ResourceKey::parse("wall_a.tga").unwrap(),
        tga(),
    );
    stack.chitin.push(
        cotoroid_resources::ResourceKey::parse("lm_01.tpc").unwrap(),
        tpc(),
    );
    let manager = stack.manager();
    let install = dir.path().join("install");
    let mut conv = Converter::open(
        &manager,
        &profile(&install),
        &dir.path().join("caches"),
        None,
        TextureQuality::High,
    )
    .unwrap();
    let summary = conv.build(&request(&["room"])).unwrap();
    conv.save_index().unwrap();

    assert_eq!(summary.models.requested, 1);
    assert_eq!(summary.models.converted, 1);
    assert_eq!(summary.textures.requested, 2);
    assert_eq!(summary.textures.converted, 2);
    assert_eq!(
        (
            summary.models.failed,
            summary.textures.failed,
            summary.textures.missing
        ),
        (0, 0, 0)
    );
    assert!(summary.bytes_written > 0);

    let layout = conv.layout();
    let index = conv.index();
    assert!(
        layout
            .dir()
            .ends_with(format!("k1-patched/assets/{}", conv.fingerprint().id))
            || layout
                .dir()
                .ends_with(format!("k1-patched\\assets\\{}", conv.fingerprint().id))
    );
    assert!(matches!(
        conv.fingerprint().content,
        ContentDigest::Stat { files: 1, .. }
    ));

    // The model.
    let m = &index.models["room"];
    assert_eq!(m.file, "models/room.glb");
    assert!(layout.abs(&m.file).is_file());
    assert_eq!(
        m.bytes,
        std::fs::metadata(layout.abs(&m.file)).unwrap().len()
    );
    assert_eq!(m.source.provider, "chitin:test.bif");
    assert_eq!(m.source.layer, "10:chitin");
    assert_eq!(m.source.key, "room.mdl");
    assert_eq!(m.source.sha256.len(), 64);
    assert_eq!(m.mdx.as_ref().unwrap().key, "room.mdx");
    assert_eq!(m.textures, ["lm_01", "wall_a"]);
    assert_eq!(m.report.meshes, 1);
    gltf::Gltf::from_slice(&std::fs::read(layout.abs(&m.file)).unwrap()).unwrap();

    // The textures decode back to what the sources said.
    let t = &index.textures["wall_a"];
    assert_eq!(t.kind, TextureKind::Flat);
    assert_eq!(t.files, ["textures/wall_a.dds"]);
    assert_eq!((t.width, t.height, t.format.as_str()), (2, 1, "tga"));
    // A 2x1 TGA: not a multiple of four, so stored as RGBA8, mips included.
    assert_eq!(t.stored_format, cotoroid_assets::dds::StoredFormat::Rgba8);
    assert_eq!((t.mips, t.passthrough_mips), (2, 0));
    assert_eq!((t.source_width, t.source_height), (2, 1));
    assert_eq!(t.colour_space, cotoroid_assets::texture::ColourSpace::Srgb);
    let dds = read_dds(&layout.abs(&t.files[0]));
    assert_eq!((dds.width, dds.height), (2, 1));
    assert_eq!(
        dds.decode_rgba8(0, 0).unwrap(),
        [255, 0, 0, 255, 0, 255, 0, 255]
    );
    assert_eq!(
        t.bytes,
        std::fs::metadata(layout.abs(&t.files[0])).unwrap().len()
    );
    let lm = &index.textures["lm_01"];
    assert_eq!(lm.format, "dxt1");
    // An opaque DXT1 TPC is copied through as BC1 (all three levels stored).
    assert_eq!(lm.stored_format, cotoroid_assets::dds::StoredFormat::Bc1);
    assert_eq!((lm.mips, lm.passthrough_mips), (3, lm.source_mips));
    let dds = read_dds(&layout.abs(&lm.files[0]));
    assert_eq!((dds.width, dds.height), (4, 4));
    let pixels = dds.decode_rgba8(0, 0).unwrap();
    assert!(pixels.chunks(4).all(|p| p[0] > 240 && p[1] < 8 && p[2] < 8));

    // Index, stamp and the LATEST pointer are written.
    assert!(layout.index_path().is_file() && layout.stamp_path().is_file());
    let latest = std::fs::read_to_string(layout.latest_path()).unwrap();
    assert_eq!(latest.trim(), conv.fingerprint().id);
    assert!(index.missing_textures.is_empty() && index.failures.is_empty());
}

/// A 4x4 DXT5 TPC (alpha 0 everywhere) followed by `txi`.
fn tpc_dxt5(txi: &str) -> Vec<u8> {
    let mut f = vec![0_u8; 128];
    f[0..4].copy_from_slice(&16_u32.to_le_bytes());
    f[8..10].copy_from_slice(&4_u16.to_le_bytes());
    f[10..12].copy_from_slice(&4_u16.to_le_bytes());
    f[12] = 4;
    f[13] = 1;
    // Alpha block: both end points 0, all indices 0; then a red colour block.
    f.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0]);
    f.extend_from_slice(&[0x00, 0xF8, 0x00, 0x00, 0, 0, 0, 0]);
    f.extend_from_slice(txi.as_bytes());
    f
}

#[test]
fn a_models_materials_use_the_alpha_and_txi_of_the_textures_in_the_stack() {
    let dir = tempfile::tempdir().unwrap();
    let mut stack = Stack::new();
    let mut m = SyntheticModel::new("room");
    for (name, bitmap) in [
        ("blast", "decal_a"),
        ("floor", "floor_a"),
        ("wall", "wall_a"),
        ("gone", "not_in_stack"),
    ] {
        let mut n = SynNode::dummy(name, Some(0));
        n.kind = SynKind::TriMesh(mesh(bitmap, ""));
        m.add(n);
    }
    stack.add_model("room", m.build());
    // A DXT5 texture is blended; one that names an environment map keeps its
    // alpha as a mask; a DXT1 texture is opaque.
    stack.chitin.push(
        cotoroid_resources::ResourceKey::parse("decal_a.tpc").unwrap(),
        tpc_dxt5(""),
    );
    stack.chitin.push(
        cotoroid_resources::ResourceKey::parse("floor_a.tpc").unwrap(),
        tpc_dxt5("envmaptexture CM_Test\n"),
    );
    stack.chitin.push(
        cotoroid_resources::ResourceKey::parse("wall_a.tpc").unwrap(),
        tpc(),
    );
    let manager = stack.manager();
    let mut conv = Converter::open(
        &manager,
        &profile(&dir.path().join("install")),
        &dir.path().join("caches"),
        None,
        TextureQuality::High,
    )
    .unwrap();
    conv.build(&request(&["room"])).unwrap();
    let entry = &conv.index().models["room"];
    let glb = std::fs::read(conv.layout().abs(&entry.file)).unwrap();
    let json_len = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
    let json: serde_json::Value = serde_json::from_slice(&glb[20..20 + json_len]).unwrap();
    let mode = |bitmap: &str| {
        let material = json["materials"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["extras"]["kotor"]["bitmap"] == bitmap)
            .unwrap();
        material
            .get("alphaMode")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("OPAQUE")
            .to_owned()
    };
    assert_eq!(mode("decal_a"), "BLEND");
    assert_eq!(mode("floor_a"), "OPAQUE");
    assert_eq!(mode("wall_a"), "OPAQUE");
    // A texture that is not in the stack is unknown, not blended.
    assert_eq!(mode("not_in_stack"), "OPAQUE");
}

#[test]
fn the_winning_provider_decides_and_shadowed_copies_are_listed() {
    let dir = tempfile::tempdir().unwrap();
    let mut stack = Stack::new();
    stack.add_model("room", model("room", None, "wall_a", ""));
    stack.chitin.push(
        cotoroid_resources::ResourceKey::parse("wall_a.tga").unwrap(),
        tga(),
    );
    // Override has a different wall_a: a TPC wins over the chitin TGA by layer.
    stack.overrides.push(
        cotoroid_resources::ResourceKey::parse("wall_a.tpc").unwrap(),
        tpc(),
    );
    let manager = stack.manager();
    let mut conv = Converter::open(
        &manager,
        &profile(&dir.path().join("install")),
        &dir.path().join("caches"),
        None,
        TextureQuality::High,
    )
    .unwrap();
    conv.build(&request(&["room"])).unwrap();
    let t = &conv.index().textures["wall_a"];
    assert_eq!(t.source.provider, "override");
    assert_eq!(t.source.key, "wall_a.tpc");
    assert_eq!(t.source.layer, "1:override");
    assert_eq!(t.source.shadowed, ["chitin:test.bif"]);
    assert_eq!(t.format, "dxt1");
}

#[test]
fn a_second_build_is_incremental_and_a_changed_source_is_reconverted() {
    let dir = tempfile::tempdir().unwrap();
    let mut stack = Stack::new();
    stack.add_model("room", model("room", None, "wall_a", ""));
    stack.chitin.push(
        cotoroid_resources::ResourceKey::parse("wall_a.tga").unwrap(),
        tga(),
    );
    let install = profile(&dir.path().join("install"));
    let caches = dir.path().join("caches");

    let manager = stack.manager();
    let mut conv =
        Converter::open(&manager, &install, &caches, None, TextureQuality::High).unwrap();
    let first = conv.build(&request(&["room"])).unwrap();
    conv.save_index().unwrap();
    assert_eq!((first.models.converted, first.textures.converted), (1, 1));
    let glb = std::fs::read(conv.layout().abs("models/room.glb")).unwrap();

    // Same content: everything is a cache hit, nothing is written.
    let mut conv =
        Converter::open(&manager, &install, &caches, None, TextureQuality::High).unwrap();
    let second = conv.build(&request(&["room"])).unwrap();
    assert_eq!((second.models.converted, second.models.cached), (0, 1));
    assert_eq!((second.textures.converted, second.textures.cached), (0, 1));
    assert_eq!(second.bytes_written, 0);
    assert_eq!(
        std::fs::read(conv.layout().abs("models/room.glb")).unwrap(),
        glb
    );

    // A deleted output is rebuilt even though the source is unchanged.
    std::fs::remove_file(conv.layout().abs("textures/wall_a.dds")).unwrap();
    let third = conv.build(&request(&["room"])).unwrap();
    assert_eq!((third.textures.converted, third.textures.cached), (1, 0));

    // A new texture source (a different winning copy) is converted again.
    stack.overrides.push(
        cotoroid_resources::ResourceKey::parse("wall_a.tpc").unwrap(),
        tpc(),
    );
    let manager = stack.manager();
    let mut conv =
        Converter::open(&manager, &install, &caches, None, TextureQuality::High).unwrap();
    let fourth = conv.build(&request(&["room"])).unwrap();
    assert_eq!(fourth.textures.converted, 1);
    assert_eq!(fourth.models.cached, 1, "the model did not change");
    assert_eq!(conv.index().textures["wall_a"].source.key, "wall_a.tpc");
}

#[test]
fn a_changed_install_selects_another_cache_directory() {
    let dir = tempfile::tempdir().unwrap();
    let stack = Stack::new();
    let manager = stack.manager();
    let install = profile(&dir.path().join("install"));
    let caches = dir.path().join("caches");
    let a = Converter::open(&manager, &install, &caches, None, TextureQuality::High).unwrap();
    std::fs::write(install.install_root.join("extra.bif"), b"more").unwrap();
    let b = Converter::open(&manager, &install, &caches, None, TextureQuality::High).unwrap();
    assert_ne!(a.fingerprint().id, b.fingerprint().id);
    assert_ne!(a.layout().dir(), b.layout().dir());
}

#[test]
fn missing_textures_and_missing_models_are_recorded_not_fatal() {
    let dir = tempfile::tempdir().unwrap();
    let mut stack = Stack::new();
    stack.add_model("room", model("room", None, "gone_tex", ""));
    let manager = stack.manager();
    let mut conv = Converter::open(
        &manager,
        &profile(&dir.path().join("install")),
        &dir.path().join("caches"),
        None,
        TextureQuality::High,
    )
    .unwrap();
    let s = conv.build(&request(&["room", "nothere"])).unwrap();
    assert_eq!((s.models.converted, s.models.missing), (1, 1));
    assert_eq!(s.textures.missing, 1);
    let idx = conv.index();
    assert_eq!(idx.missing_textures["room"], ["gone_tex"]);
    assert!(idx.failures.contains_key("mdl:nothere"));
    assert!(idx.failures.contains_key("tex:gone_tex"));
    assert!(idx.models.contains_key("room") && !idx.models.contains_key("nothere"));
}

#[test]
fn malformed_assets_fail_cleanly_and_do_not_stop_the_build() {
    let dir = tempfile::tempdir().unwrap();
    let mut stack = Stack::new();
    stack.add_model("good", model("good", None, "", ""));
    stack.add_model("bad", (b"not a model".to_vec(), Vec::new()));
    stack.chitin.push(
        cotoroid_resources::ResourceKey::parse("broken.tpc").unwrap(),
        vec![1, 2, 3],
    );
    let manager = stack.manager();
    let mut conv = Converter::open(
        &manager,
        &profile(&dir.path().join("install")),
        &dir.path().join("caches"),
        None,
        TextureQuality::High,
    )
    .unwrap();
    let mut req = request(&["good", "bad"]);
    req.textures.insert("broken".into());
    let s = conv.build(&req).unwrap();
    assert_eq!((s.models.converted, s.models.failed), (1, 1));
    assert_eq!(s.textures.failed, 1);
    let idx = conv.index();
    assert!(idx.failures["mdl:bad"].contains("model"));
    assert!(idx.failures["tex:broken"].contains("tpc"));
    assert!(!conv.layout().abs("models/bad.glb").exists());
}

#[test]
fn supermodel_chains_are_followed_and_checked() {
    let dir = tempfile::tempdir().unwrap();
    let mut stack = Stack::new();
    stack.add_model("child", model("child", Some("mid"), "", ""));
    stack.add_model("mid", model("mid", Some("root"), "", ""));
    stack.add_model("root", model("root", None, "", ""));
    // A cycle and a model whose supermodel is not in the stack.
    stack.add_model("loop_a", model("loop_a", Some("loop_b"), "", ""));
    stack.add_model("loop_b", model("loop_b", Some("loop_a"), "", ""));
    stack.add_model("orphan", model("orphan", Some("nowhere"), "", ""));
    // A chain longer than the cap.
    let long = MAX_SUPERMODEL_DEPTH + 2;
    for i in 0..long {
        let next = (i + 1 < long).then(|| format!("long{}", i + 1));
        stack.add_model(
            &format!("long{i}"),
            model(&format!("long{i}"), next.as_deref(), "", ""),
        );
    }
    let manager = stack.manager();

    assert_eq!(
        supermodel_chain(&manager, "child", Some("mid")).unwrap(),
        ["mid", "root"]
    );
    let err = supermodel_chain(&manager, "loop_a", Some("loop_b")).unwrap_err();
    assert!(err.to_string().contains("cycle"), "{err}");
    let err = supermodel_chain(&manager, "orphan", Some("nowhere")).unwrap_err();
    assert!(
        err.to_string().contains("not in the resource stack"),
        "{err}"
    );
    let err = supermodel_chain(&manager, "long0", Some("long1")).unwrap_err();
    assert!(err.to_string().contains("longer than"), "{err}");

    let mut conv = Converter::open(
        &manager,
        &profile(&dir.path().join("install")),
        &dir.path().join("caches"),
        None,
        TextureQuality::High,
    )
    .unwrap();
    let s = conv
        .build(&request(&["child", "loop_a", "orphan"]))
        .unwrap();
    // child pulls in mid and root; loop_a pulls in loop_b; orphan pulls in nothing.
    let idx = conv.index();
    for name in ["child", "mid", "root", "loop_a", "loop_b", "orphan"] {
        assert!(idx.models.contains_key(name), "{name} converted");
    }
    assert_eq!(idx.models["child"].supermodel_chain, ["mid", "root"]);
    assert_eq!(idx.models["child"].supermodel.as_deref(), Some("mid"));
    assert!(idx.models["child"].supermodel_error.is_none());
    assert!(
        idx.models["loop_a"]
            .supermodel_error
            .as_ref()
            .unwrap()
            .contains("cycle")
    );
    assert!(idx.models["orphan"].supermodel_error.is_some());
    assert_eq!(s.supermodels_followed, 3, "mid, root and loop_b");
    assert_eq!(s.models.failed, 0);

    // Without dependencies only the named models are built.
    let dir2 = tempfile::tempdir().unwrap();
    let mut conv = Converter::open(
        &manager,
        &profile(&dir2.path().join("install")),
        &dir2.path().join("caches"),
        None,
        TextureQuality::High,
    )
    .unwrap();
    let mut req = request(&["child"]);
    req.dependencies = false;
    conv.build(&req).unwrap();
    assert_eq!(conv.index().models.len(), 1);
}

#[test]
fn cube_maps_become_six_pngs() {
    // A 2x12 RGB TPC (cube: height = 6 * width), uncompressed, one mip.
    let mut f = vec![0_u8; 128];
    f[8..10].copy_from_slice(&2_u16.to_le_bytes());
    f[10..12].copy_from_slice(&12_u16.to_le_bytes());
    f[12] = 2;
    f[13] = 1;
    for face in 0..6_u8 {
        for _ in 0..4 {
            f.extend_from_slice(&[face * 40, 0, 0]);
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let mut stack = Stack::new();
    stack.chitin.push(
        cotoroid_resources::ResourceKey::parse("sky.tpc").unwrap(),
        f,
    );
    let manager = stack.manager();
    let mut conv = Converter::open(
        &manager,
        &profile(&dir.path().join("install")),
        &dir.path().join("caches"),
        None,
        TextureQuality::High,
    )
    .unwrap();
    let req = BuildRequest {
        textures: ["sky".to_owned()].into(),
        ..BuildRequest::default()
    };
    conv.build(&req).unwrap();
    let t = &conv.index().textures["sky"];
    assert_eq!(t.kind, TextureKind::Cube);
    assert_eq!(
        t.files,
        ["textures/sky.dds"],
        "one file holds the six faces"
    );
    assert_eq!((t.width, t.height), (2, 2));
    // 2x2 faces are not a multiple of four: RGBA8. Godot slot s holds file
    // face [0, 1, 3, 2, 4, 5][s].
    assert_eq!(t.stored_format, cotoroid_assets::dds::StoredFormat::Rgba8);
    let dds = read_dds(&conv.layout().abs(&t.files[0]));
    assert!(dds.is_cube());
    assert_eq!((dds.width, dds.height, dds.mips()), (2, 2, 2));
    for (slot, file_face) in [0_u8, 1, 3, 2, 4, 5].into_iter().enumerate() {
        assert_eq!(dds.decode_rgba8(slot, 0).unwrap()[0], file_face * 40);
    }
    assert_eq!(
        CacheLayout::texture_rels("sky", TextureKind::Cube),
        ["textures/sky.dds"]
    );
}

#[test]
fn the_textures_a_txi_names_are_converted_with_the_model_and_listed_in_its_surface() {
    // A 2x12 RGB TPC: a cube map of six 2x2 faces.
    let mut cube = vec![0_u8; 128];
    cube[8..10].copy_from_slice(&2_u16.to_le_bytes());
    cube[10..12].copy_from_slice(&12_u16.to_le_bytes());
    cube[12] = 2;
    cube[13] = 1;
    for face in 0..6_u8 {
        for _ in 0..4 {
            cube.extend_from_slice(&[face * 40, 0, 0]);
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let mut stack = Stack::new();
    let mut m = SyntheticModel::new("shiny");
    let mut n = SynNode::dummy("wall", Some(0));
    n.kind = SynKind::TriMesh(mesh("wall_a", ""));
    m.add(n);
    stack.add_model("shiny", m.build());
    let mut put = |name: &str, bytes: Vec<u8>| {
        stack
            .chitin
            .push(cotoroid_resources::ResourceKey::parse(name).unwrap(), bytes);
    };
    put(
        "wall_a.tpc",
        tpc_dxt5("envmaptexture CM_Test\nbumpmaptexture N_Wall\nbumpmaptexture ignored\n"),
    );
    put("cm_test.tpc", cube);
    // The bump map is a greyscale image (a height map) with a scale.
    let mut bump = vec![0_u8; 128];
    bump[8..10].copy_from_slice(&2_u16.to_le_bytes());
    bump[10..12].copy_from_slice(&2_u16.to_le_bytes());
    bump[12] = 1;
    bump[13] = 1;
    bump.extend_from_slice(&[10, 20, 30, 40]);
    bump.extend_from_slice(b"isbumpmap 1\nbumpmapscaling 2\n");
    put("n_wall.tpc", bump);
    let manager = stack.manager();
    let mut conv = Converter::open(
        &manager,
        &profile(&dir.path().join("install")),
        &dir.path().join("caches"),
        None,
        TextureQuality::High,
    )
    .unwrap();
    conv.build(&request(&["shiny"])).unwrap();
    let index = conv.index();
    let model = &index.models["shiny"];
    assert_eq!(model.textures, ["cm_test", "n_wall", "wall_a"]);
    assert_eq!(index.textures["cm_test"].kind, TextureKind::Cube);
    assert_eq!(index.textures["cm_test"].files, ["textures/cm_test.dds"]);
    assert!(index.missing_textures.is_empty());
    let glb = std::fs::read(conv.layout().abs(&model.file)).unwrap();
    let json_len = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
    let json: serde_json::Value = serde_json::from_slice(&glb[20..20 + json_len]).unwrap();
    let surface = &json["materials"][0]["extras"]["kotor"]["surface"];
    assert_eq!(surface["envmap"], "cm_test");
    assert_eq!(
        surface["envmap_uris"],
        serde_json::json!(["../textures/cm_test.dds"])
    );
    assert_eq!(surface["envmap_kind"], "cube");
    assert_eq!(surface["bumpmap_uri"], "../textures/n_wall.dds");
    assert_eq!(surface["bump_scale"], 2.0);
    assert_eq!(surface["bump_is_height"], true);
    assert_eq!(model.report.surface_env, 1);
    assert_eq!(model.report.surface_bump, 1);
}

// ---- module targets -----------------------------------------------------------

fn gff_bytes(kind: &str, build: impl FnOnce(&mut Struct)) -> Vec<u8> {
    let mut g = Gff::new(FileType::from_tag(kind).unwrap());
    build(&mut g.root);
    g.to_bytes().unwrap()
}

fn entry(label: &str, value: Value) -> Struct {
    let mut s = Struct::new(0);
    s.push(label, value);
    s
}

#[test]
fn module_targets_follow_the_ifo_the_layout_and_the_git() {
    let mut stack = Stack::new();
    let mut module = MemoryProvider::new("module:m01aa.mod", ProviderKind::ModuleCapsule);
    module.push(
        cotoroid_resources::ResourceKey::parse("module.ifo").unwrap(),
        gff_bytes("IFO ", |r| {
            r.push(
                "Mod_Area_list",
                Value::List(vec![entry(
                    "Area_Name",
                    Value::ResRef(GffResRef::new("m01a")),
                )]),
            );
        }),
    );
    module.push(
        cotoroid_resources::ResourceKey::parse("m01a.git").unwrap(),
        gff_bytes("GIT ", |r| {
            let mut ph = Struct::new(0);
            ph.push("TemplateResRef", Value::ResRef(GffResRef::new("plc_chair")));
            let mut door = Struct::new(0);
            door.push("TemplateResRef", Value::ResRef(GffResRef::new("door_a")));
            let mut gone = Struct::new(0);
            gone.push(
                "TemplateResRef",
                Value::ResRef(GffResRef::new("not_a_template")),
            );
            r.push("Placeable List", Value::List(vec![ph, gone]));
            r.push("Door List", Value::List(vec![door]));
        }),
    );
    module.push(
        cotoroid_resources::ResourceKey::parse("plc_chair.utp").unwrap(),
        gff_bytes("UTP ", |r| r.push("Appearance", Value::Dword(1))),
    );
    module.push(
        cotoroid_resources::ResourceKey::parse("door_a.utd").unwrap(),
        gff_bytes("UTD ", |r| r.push("GenericType", Value::Byte(0))),
    );
    module.push(
        cotoroid_resources::ResourceKey::parse("m01a_extra.tga").unwrap(),
        tga(),
    );
    let mut placeables = TwoDa::new(vec!["label".into(), "modelname".into()]);
    placeables.push_row(vec![Some("zero".into()), Some("Model_Zero".into())]);
    placeables.push_row(vec![Some("chair".into()), Some("Model_Chair".into())]);
    stack.chitin.push(
        cotoroid_resources::ResourceKey::parse("placeables.2da").unwrap(),
        placeables.to_binary().unwrap(),
    );
    let mut doors = TwoDa::new(vec!["label".into(), "modelname".into()]);
    doors.push_row(vec![Some("d0".into()), Some("door_model".into())]);
    stack.chitin.push(
        cotoroid_resources::ResourceKey::parse("genericdoors.2da").unwrap(),
        doors.to_binary().unwrap(),
    );
    stack.add_model("model_chair", model("model_chair", None, "", ""));
    stack.add_model("door_model", model("door_model", None, "", ""));
    stack.add_model("m01a_01a", model("m01a_01a", None, "", ""));
    stack.chitin.push(
        cotoroid_resources::ResourceKey::parse("m01a.lyt").unwrap(),
        b"beginlayout\n roomcount 2\n  M01a_01a 0 0 0\n  m01a_02b 10 0 0\n donelayout\n".to_vec(),
    );

    let mut layers: BTreeMap<ProviderKind, Vec<SharedProvider>> = BTreeMap::new();
    layers.insert(ProviderKind::Chitin, vec![Arc::new(stack.chitin.clone())]);
    layers.insert(ProviderKind::ModuleCapsule, vec![Arc::new(module)]);
    let manager = ResourceManager::from_layers(layers).unwrap();

    let t = module_targets(&manager, &ResRef::new("m01aa").unwrap()).unwrap();
    // Rooms from the layout (even the one without a model: the converter will
    // report it missing), the placeable and the door found through the 2DAs,
    // and the texture the capsule holds. Unknown models in the 2DAs are
    // dropped, so is the template that does not exist.
    assert_eq!(
        t.models.iter().cloned().collect::<Vec<_>>(),
        ["door_model", "m01a_01a", "m01a_02b", "model_chair"]
    );
    assert_eq!(
        t.textures.iter().cloned().collect::<Vec<_>>(),
        ["m01a_extra"]
    );
    assert!(t.notes.iter().any(|n| n.contains("1 area")));
    assert!(t.notes.iter().any(|n| n.contains("2 rooms")));
}

#[test]
fn module_targets_include_the_head_models_of_creatures() {
    // A split-body creature names its body (`modela`) and, through
    // `normalhead` / `backuphead`, rows of `heads.2da` whose `head` models
    // must be converted with it (ADR-0004 section 11). Heads the stack does
    // not hold are dropped like any other unknown model.
    let mut stack = Stack::new();
    let mut module = MemoryProvider::new("module:m01aa.mod", ProviderKind::ModuleCapsule);
    module.push(
        cotoroid_resources::ResourceKey::parse("module.ifo").unwrap(),
        gff_bytes("IFO ", |r| {
            r.push(
                "Mod_Area_list",
                Value::List(vec![entry(
                    "Area_Name",
                    Value::ResRef(GffResRef::new("m01a")),
                )]),
            );
        }),
    );
    module.push(
        cotoroid_resources::ResourceKey::parse("m01a.git").unwrap(),
        gff_bytes("GIT ", |r| {
            let mut a = Struct::new(0);
            a.push("TemplateResRef", Value::ResRef(GffResRef::new("npc_a")));
            r.push("Creature List", Value::List(vec![a]));
        }),
    );
    module.push(
        cotoroid_resources::ResourceKey::parse("npc_a.utc").unwrap(),
        gff_bytes("UTC ", |r| r.push("Appearance_Type", Value::Word(0))),
    );
    let mut appearance = TwoDa::new(
        [
            "label",
            "modeltype",
            "race",
            "modela",
            "normalhead",
            "backuphead",
        ]
        .map(String::from)
        .to_vec(),
    );
    appearance.push_row(
        ["a", "B", "", "Body_A", "1", "0"]
            .map(|c| (!c.is_empty()).then(|| c.to_owned()))
            .to_vec(),
    );
    stack.chitin.push(
        cotoroid_resources::ResourceKey::parse("appearance.2da").unwrap(),
        appearance.to_binary().unwrap(),
    );
    let mut heads = TwoDa::new(vec!["label".into(), "head".into()]);
    heads.push_row(vec![Some("h0".into()), Some("Head_Backup".into())]);
    heads.push_row(vec![Some("h1".into()), Some("Head_Normal".into())]);
    stack.chitin.push(
        cotoroid_resources::ResourceKey::parse("heads.2da").unwrap(),
        heads.to_binary().unwrap(),
    );
    stack.add_model("body_a", model("body_a", None, "", ""));
    stack.add_model("head_normal", model("head_normal", None, "", ""));
    // `Head_Backup` has no model in the stack.
    let mut layers: BTreeMap<ProviderKind, Vec<SharedProvider>> = BTreeMap::new();
    layers.insert(ProviderKind::Chitin, vec![Arc::new(stack.chitin.clone())]);
    layers.insert(ProviderKind::ModuleCapsule, vec![Arc::new(module)]);
    let manager = ResourceManager::from_layers(layers).unwrap();

    let t = module_targets(&manager, &ResRef::new("m01aa").unwrap()).unwrap();
    assert_eq!(
        t.models.iter().cloned().collect::<Vec<_>>(),
        ["body_a", "head_normal"]
    );
}

#[test]
fn module_targets_discovers_equipped_and_script_referenced_weapon_models() {
    let mut stack = Stack::new();
    let mut module = MemoryProvider::new("module:m01aa.mod", ProviderKind::ModuleCapsule);

    // .ifo naming area m01a
    module.push(
        cotoroid_resources::ResourceKey::parse("module.ifo").unwrap(),
        gff_bytes("IFO ", |r| {
            r.push(
                "Mod_Area_list",
                Value::List(vec![entry(
                    "Area_Name",
                    Value::ResRef(GffResRef::new("m01a")),
                )]),
            );
        }),
    );

    // .git placing creature guard
    module.push(
        cotoroid_resources::ResourceKey::parse("m01a.git").unwrap(),
        gff_bytes("GIT ", |r| {
            let mut c = Struct::new(0);
            c.push("TemplateResRef", Value::ResRef(GffResRef::new("guard")));
            r.push("Creature List", Value::List(vec![c]));
        }),
    );

    // creature guard.utc equipping blaster_02
    module.push(
        cotoroid_resources::ResourceKey::parse("guard.utc").unwrap(),
        gff_bytes("UTC ", |r| {
            r.push("Appearance_Type", Value::Word(0));
            let mut weapon_entry = Struct::new(0);
            weapon_entry.push("EquippedRes", Value::ResRef(GffResRef::new("blaster_02")));
            r.push("Equip_ItemList", Value::List(vec![weapon_entry]));
        }),
    );

    // blaster_02.uti: baseitem 0, model variation 2 -> w_blstrpstl_002
    module.push(
        cotoroid_resources::ResourceKey::parse("blaster_02.uti").unwrap(),
        gff_bytes("UTI ", |r| {
            r.push("BaseItem", Value::Int(0));
            r.push("ModelVariation", Value::Byte(2));
        }),
    );

    // saber_01.uti: baseitem 1, model variation 1 -> w_lghtsbr_001
    module.push(
        cotoroid_resources::ResourceKey::parse("saber_01.uti").unwrap(),
        gff_bytes("UTI ", |r| {
            r.push("BaseItem", Value::Int(1));
            r.push("ModelVariation", Value::Byte(1));
        }),
    );

    // spawn_item.ncs: references "saber_01" in string operand
    let ncs = Ncs {
        instructions: vec![
            Instruction {
                opcode: Opcode::ConstS,
                operands: Operands::Str(b"saber_01".to_vec()),
                offset: 0,
            },
            Instruction {
                opcode: Opcode::Retn,
                operands: Operands::None,
                offset: 0,
            },
        ],
        trailing: Vec::new(),
    };
    module.push(
        cotoroid_resources::ResourceKey::parse("spawn_item.ncs").unwrap(),
        ncs.to_bytes().unwrap(),
    );

    // baseitems.2da
    let mut baseitems = TwoDa::new(vec!["label".into(), "itemclass".into()]);
    baseitems.push_row(vec![
        Some("blaster_pistol".into()),
        Some("w_blstrpstl".into()),
    ]);
    baseitems.push_row(vec![Some("lightsaber".into()), Some("w_lghtsbr".into())]);
    stack.chitin.push(
        cotoroid_resources::ResourceKey::parse("baseitems.2da").unwrap(),
        baseitems.to_binary().unwrap(),
    );

    // appearance.2da
    let mut appearance = TwoDa::new(
        [
            "label",
            "modeltype",
            "race",
            "modela",
            "normalhead",
            "backuphead",
        ]
        .map(String::from)
        .to_vec(),
    );
    appearance.push_row(
        ["guard", "B", "", "body_guard", "", ""]
            .map(|c| (!c.is_empty()).then(|| c.to_owned()))
            .to_vec(),
    );
    stack.chitin.push(
        cotoroid_resources::ResourceKey::parse("appearance.2da").unwrap(),
        appearance.to_binary().unwrap(),
    );

    // Models in stack
    stack.add_model("body_guard", model("body_guard", None, "", ""));
    stack.add_model("w_blstrpstl_002", model("w_blstrpstl_002", None, "", ""));
    stack.add_model("w_lghtsbr_001", model("w_lghtsbr_001", None, "", ""));

    let mut layers: BTreeMap<ProviderKind, Vec<SharedProvider>> = BTreeMap::new();
    layers.insert(ProviderKind::Chitin, vec![Arc::new(stack.chitin.clone())]);
    layers.insert(ProviderKind::ModuleCapsule, vec![Arc::new(module)]);
    let manager = ResourceManager::from_layers(layers).unwrap();

    let t = module_targets(&manager, &ResRef::new("m01aa").unwrap()).unwrap();
    assert!(t.models.contains("body_guard"));
    assert!(t.models.contains("w_blstrpstl_002"));
    assert!(t.models.contains("w_lghtsbr_001"));
}

#[test]
fn supermodel_change_invalidates_child_model_cache() {
    let dir = tempfile::tempdir().unwrap();
    let mut stack = Stack::new();
    let install = profile(&dir.path().join("install"));
    let caches = dir.path().join("caches");

    // "child" names "super" as its supermodel.
    stack.add_model("child", model("child", Some("super"), "", ""));

    // "super" has an animation.
    let mut super_model = SyntheticModel::new("super");
    super_model
        .animations
        .push(cotoroid_formats::mdl::synthetic::SynAnimation {
            name: "walk".into(),
            length: 1.0,
            transition: 0.0,
            root: "super".into(),
            events: vec![],
            nodes: vec![("super".into(), None, vec![])],
        });
    stack.add_model("super", super_model.build());

    let manager = stack.manager();
    let mut conv =
        Converter::open(&manager, &install, &caches, None, TextureQuality::High).unwrap();

    let mut req = BuildRequest::default();
    req.models.insert("child".into());
    req.dependencies = true;

    // First build: both child and super are converted.
    let first = conv.build(&req).unwrap();
    conv.save_index().unwrap();
    assert_eq!(first.models.converted, 2);
    let child_entry_1 = conv.index().models["child"].clone();
    assert_eq!(child_entry_1.supermodel_chain, ["super"]);
    assert_eq!(child_entry_1.supermodel_sources.len(), 1);

    // Second build (unchanged): cached hit.
    let mut conv =
        Converter::open(&manager, &install, &caches, None, TextureQuality::High).unwrap();
    let second = conv.build(&req).unwrap();
    assert_eq!(second.models.cached, 2);
    assert_eq!(second.models.converted, 0);

    // Change supermodel's bytes by overriding `super.mdl` in stack.overrides.
    // Child's own MDL and MDX bytes in the stack are completely unchanged.
    let mut super_modified = SyntheticModel::new("super");
    super_modified
        .animations
        .push(cotoroid_formats::mdl::synthetic::SynAnimation {
            name: "walk".into(),
            length: 2.0,
            transition: 0.5,
            root: "super".into(),
            events: vec![],
            nodes: vec![("super".into(), None, vec![])],
        });
    let (super_mod_mdl, _) = super_modified.build();
    stack.overrides.push(
        cotoroid_resources::ResourceKey::parse("super.mdl").unwrap(),
        super_mod_mdl,
    );

    let manager = stack.manager();
    let mut conv =
        Converter::open(&manager, &install, &caches, None, TextureQuality::High).unwrap();
    let third = conv.build(&req).unwrap();

    // Child must be reconverted because its supermodel changed, even though child's own files were unchanged!
    assert_eq!(
        third.models.converted, 2,
        "both super and child were reconverted"
    );
    let child_entry_2 = conv.index().models["child"].clone();
    assert_eq!(child_entry_2.supermodel_chain, ["super"]);
    assert_ne!(
        child_entry_1.supermodel_sources[0].sha256, child_entry_2.supermodel_sources[0].sha256,
        "supermodel source sha256 changed in the index"
    );
    assert_ne!(
        child_entry_1.sha256, child_entry_2.sha256,
        "child GLB sha256 changed because baked supermodel animation changed"
    );
}

#[test]
fn module_targets_include_the_body_textures_armour_can_select() {
    // A split-body creature shows `tex<letter>` + the two-digit
    // texture variation of the armour it wears. The module build names the
    // textures of every creature row with the armour found in the module
    // (equipped, in a capsule, or in an inventory), plus the `01` fallback.
    // Only names the stack holds are targets; the rest are listed.
    let mut stack = Stack::new();
    let mut module = MemoryProvider::new("module:m01aa.mod", ProviderKind::ModuleCapsule);
    module.push(
        cotoroid_resources::ResourceKey::parse("module.ifo").unwrap(),
        gff_bytes("IFO ", |r| {
            r.push(
                "Mod_Area_list",
                Value::List(vec![entry(
                    "Area_Name",
                    Value::ResRef(GffResRef::new("m01a")),
                )]),
            );
        }),
    );
    module.push(
        cotoroid_resources::ResourceKey::parse("m01a.git").unwrap(),
        gff_bytes("GIT ", |r| {
            let mut c = Struct::new(0);
            c.push("TemplateResRef", Value::ResRef(GffResRef::new("guard")));
            r.push("Creature List", Value::List(vec![c]));
        }),
    );
    module.push(
        cotoroid_resources::ResourceKey::parse("guard.utc").unwrap(),
        gff_bytes("UTC ", |r| {
            r.push("Appearance_Type", Value::Word(0));
            let mut worn = Struct::new(2);
            worn.push("EquippedRes", Value::ResRef(GffResRef::new("armour_b")));
            r.push("Equip_ItemList", Value::List(vec![worn]));
        }),
    );
    // Armour of type `b`, variation 3 (worn by the guard).
    module.push(
        cotoroid_resources::ResourceKey::parse("armour_b.uti").unwrap(),
        gff_bytes("UTI ", |r| {
            r.push("BaseItem", Value::Int(1));
            r.push("TextureVar", Value::Byte(3));
        }),
    );
    // Armour of type `c`, variation 2, only lying in the module's templates.
    module.push(
        cotoroid_resources::ResourceKey::parse("armour_c.uti").unwrap(),
        gff_bytes("UTI ", |r| {
            r.push("BaseItem", Value::Int(2));
            r.push("TextureVar", Value::Byte(2));
        }),
    );
    // A weapon has no body type: it adds nothing.
    module.push(
        cotoroid_resources::ResourceKey::parse("blade.uti").unwrap(),
        gff_bytes("UTI ", |r| {
            r.push("BaseItem", Value::Int(0));
            r.push("TextureVar", Value::Byte(9));
        }),
    );
    let mut baseitems = TwoDa::new(["label", "itemclass", "bodyvar"].map(String::from).to_vec());
    for (label, class, var) in [
        ("blade", "w_blade", ""),
        ("light", "i_armb", "B"),
        ("heavy", "i_armc", "c"),
    ] {
        baseitems.push_row(
            [label, class, var]
                .map(|c| (!c.is_empty()).then(|| c.to_owned()))
                .to_vec(),
        );
    }
    stack.chitin.push(
        cotoroid_resources::ResourceKey::parse("baseitems.2da").unwrap(),
        baseitems.to_binary().unwrap(),
    );
    let mut appearance = TwoDa::new(
        [
            "label",
            "modeltype",
            "race",
            "modela",
            "modelb",
            "texa",
            "texb",
            "texc",
            "normalhead",
            "texaevil",
            "texbevil",
        ]
        .map(String::from)
        .to_vec(),
    );
    for row in [
        [
            "guard",
            "B",
            "",
            "body_guard",
            "body_guard_b",
            "Tex_A",
            "tex_b",
            "tex_c",
            "1",
            "Dark_A",
            "dark_b",
        ],
        // A row no creature of the module uses.
        [
            "other",
            "B",
            "",
            "body_other",
            "",
            "tex_unused",
            "",
            "",
            "0",
            "dark_unused",
            "",
        ],
    ] {
        appearance.push_row(row.map(|c| (!c.is_empty()).then(|| c.to_owned())).to_vec());
    }
    stack.chitin.push(
        cotoroid_resources::ResourceKey::parse("appearance.2da").unwrap(),
        appearance.to_binary().unwrap(),
    );
    // The guard's head has dark-side faces; the stack lacks the worst one.
    let mut heads = TwoDa::new(
        ["head", "headtexvvve", "headtexvve", "headtexve", "headtexe"]
            .map(String::from)
            .to_vec(),
    );
    for row in [
        ["head_other", "face_unused", "", "", ""],
        ["head_guard", "face_absent", "Face_D2", "face_d1", "face_d1"],
    ] {
        heads.push_row(row.map(|c| (!c.is_empty()).then(|| c.to_owned())).to_vec());
    }
    stack.chitin.push(
        cotoroid_resources::ResourceKey::parse("heads.2da").unwrap(),
        heads.to_binary().unwrap(),
    );
    for held in ["face_d1", "face_d2", "face_unused"] {
        stack.chitin.push(
            cotoroid_resources::ResourceKey::parse(&format!("{held}.tga")).unwrap(),
            tga(),
        );
    }
    stack.add_model("body_guard", model("body_guard", None, "", ""));
    stack.add_model("body_guard_b", model("body_guard_b", None, "", ""));
    // The stack holds: the default body, the worn variation, the fallback of
    // type `c`, and an unused row's texture. Not `tex_c02`.
    // Of the dark side: the bare body's and the fallback of type `b`.
    for held in [
        "tex_a01",
        "tex_b01",
        "tex_b03",
        "tex_c01",
        "tex_unused01",
        "dark_a01",
        "dark_b01",
        "dark_unused01",
    ] {
        stack.chitin.push(
            cotoroid_resources::ResourceKey::parse(&format!("{held}.tga")).unwrap(),
            tga(),
        );
    }
    let mut layers: BTreeMap<ProviderKind, Vec<SharedProvider>> = BTreeMap::new();
    layers.insert(ProviderKind::Chitin, vec![Arc::new(stack.chitin.clone())]);
    layers.insert(ProviderKind::ModuleCapsule, vec![Arc::new(module)]);
    let manager = ResourceManager::from_layers(layers).unwrap();

    let t = module_targets(&manager, &ResRef::new("m01aa").unwrap()).unwrap();
    assert_eq!(
        t.body_textures
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        [
            "dark_a01", "dark_b01", "tex_a01", "tex_b01", "tex_b03", "tex_c01"
        ]
    );
    assert_eq!(
        t.body_textures_missing
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        ["dark_b03", "tex_c02"]
    );
    // They are targets of the build, the unused row's texture is not, and
    // the body model of letter `b` is a model target as before.
    assert!(t.body_textures.is_subset(&t.textures));
    assert!(!t.textures.contains("tex_unused01"));
    assert!(!t.textures.contains("dark_unused01"));
    for (face, wanted) in [
        ("face_d1", true),
        ("face_d2", true),
        ("face_absent", false),
        ("face_unused", false),
    ] {
        assert_eq!(t.textures.contains(face), wanted, "{face}");
    }
    assert!(t.models.contains("body_guard_b"));

    // And a build converts them.
    let dir = tempfile::tempdir().unwrap();
    let mut conv = Converter::open(
        &manager,
        &profile(&dir.path().join("install")),
        &dir.path().join("caches"),
        None,
        TextureQuality::High,
    )
    .unwrap();
    let mut req = request(&[]);
    req.models = t.models.clone();
    req.textures = t.textures.clone();
    conv.build(&req).unwrap();
    for name in &t.body_textures {
        assert!(conv.index().textures.contains_key(name), "{name}");
    }
}

// ---- converter version 16: no links to textures that are not in the stack ----

/// The `images` URIs of a cached model.
fn image_uris(conv: &Converter<'_>, model_file: &str) -> Vec<String> {
    let glb = std::fs::read(conv.layout().abs(model_file)).unwrap();
    let (json, _) = common::split_glb(&glb);
    json["images"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|i| i["uri"].as_str().unwrap().to_owned())
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn a_model_links_only_the_textures_the_stack_holds() {
    let dir = tempfile::tempdir().unwrap();
    let mut stack = Stack::new();
    stack.add_model("room", model("room", None, "wall_a", "lm_gone"));
    stack.chitin.push(
        cotoroid_resources::ResourceKey::parse("wall_a.tga").unwrap(),
        tga(),
    );
    let install = profile(&dir.path().join("install"));
    let caches = dir.path().join("caches");
    let manager = stack.manager();
    let mut conv =
        Converter::open(&manager, &install, &caches, None, TextureQuality::High).unwrap();
    let s = conv.build(&request(&["room"])).unwrap();
    conv.save_index().unwrap();
    assert_eq!((s.textures.converted, s.textures.missing), (1, 1));
    let entry = &conv.index().models["room"];
    // The lightmap is still listed as missing, but nothing links to it.
    assert_eq!(conv.index().missing_textures["room"], ["lm_gone"]);
    assert_eq!(entry.unavailable_textures, ["lm_gone"]);
    assert_eq!(entry.report.lightmaps_omitted_missing, 1);
    assert_eq!(entry.report.diffuse_omitted_missing, 0);
    assert_eq!(entry.report.textures_omitted_missing, 1);
    let uris = image_uris(&conv, "models/room.glb");
    assert_eq!(uris, ["../textures/wall_a.dds"], "{uris:?}");
    // Every linked PNG exists.
    for uri in &uris {
        let rel = uri.trim_start_matches("../");
        assert!(conv.layout().abs(rel).is_file(), "{rel}");
    }
}

#[test]
fn a_cached_model_is_converted_again_when_a_missing_texture_appears() {
    let dir = tempfile::tempdir().unwrap();
    let mut stack = Stack::new();
    stack.add_model("room", model("room", None, "wall_a", ""));
    let install = profile(&dir.path().join("install"));
    let caches = dir.path().join("caches");

    let manager = stack.manager();
    let mut conv =
        Converter::open(&manager, &install, &caches, None, TextureQuality::High).unwrap();
    let first = conv.build(&request(&["room"])).unwrap();
    conv.save_index().unwrap();
    assert_eq!((first.models.converted, first.textures.missing), (1, 1));
    assert!(image_uris(&conv, "models/room.glb").is_empty());

    // Same stack: the model is a cache hit.
    let mut conv =
        Converter::open(&manager, &install, &caches, None, TextureQuality::High).unwrap();
    let again = conv.build(&request(&["room"])).unwrap();
    assert_eq!((again.models.converted, again.models.cached), (0, 1));

    // The texture appears (another capsule on top): the link is made, and the
    // PNG is converted by the same build.
    stack.overrides.push(
        cotoroid_resources::ResourceKey::parse("wall_a.tga").unwrap(),
        tga(),
    );
    let manager = stack.manager();
    let mut conv =
        Converter::open(&manager, &install, &caches, None, TextureQuality::High).unwrap();
    let later = conv.build(&request(&["room"])).unwrap();
    assert_eq!((later.models.converted, later.textures.converted), (1, 1));
    assert_eq!(
        image_uris(&conv, "models/room.glb"),
        ["../textures/wall_a.dds"]
    );
    assert!(conv.index().models["room"].unavailable_textures.is_empty());
    assert!(conv.layout().abs("textures/wall_a.dds").is_file());
}

#[test]
fn module_targets_hold_every_player_body_and_head_of_the_creator() {
    // Character creation (ADR-0044, piece d): the base set holds the three
    // builds (`appearancenumber`, `appearance_s`, `appearance_l`) of every
    // `portraits.2da` row with `forpc` set, with their heads, and the body
    // texture of the preview clothes, whatever the module holds. A row that
    // is not for the player adds nothing.
    let mut stack = Stack::new();
    let mut module = MemoryProvider::new("module:m01aa.mod", ProviderKind::ModuleCapsule);
    module.push(
        cotoroid_resources::ResourceKey::parse("module.ifo").unwrap(),
        gff_bytes("IFO ", |r| {
            r.push(
                "Mod_Area_list",
                Value::List(vec![entry(
                    "Area_Name",
                    Value::ResRef(GffResRef::new("m01a")),
                )]),
            );
        }),
    );
    // The preview clothes: base item 1 (body letter `b`), variation 4.
    module.push(
        cotoroid_resources::ResourceKey::parse("g_a_clothes01.uti").unwrap(),
        gff_bytes("UTI ", |r| {
            r.push("BaseItem", Value::Int(1));
            r.push("TextureVar", Value::Byte(4));
        }),
    );
    let mut baseitems = TwoDa::new(["label", "itemclass", "bodyvar"].map(String::from).to_vec());
    for row in [["blade", "w_blade", ""], ["clothes", "i_clothes", "b"]] {
        baseitems.push_row(row.map(|c| (!c.is_empty()).then(|| c.to_owned())).to_vec());
    }
    stack.chitin.push(
        cotoroid_resources::ResourceKey::parse("baseitems.2da").unwrap(),
        baseitems.to_binary().unwrap(),
    );
    let mut portraits = TwoDa::new(
        [
            "baseresref",
            "forpc",
            "appearancenumber",
            "appearance_s",
            "appearance_l",
        ]
        .map(String::from)
        .to_vec(),
    );
    for row in [
        ["po_a", "1", "0", "1", "2"],
        ["po_b", "0", "3", "3", "3"],
        ["po_c", "1", "4", "4", "5"],
    ] {
        portraits.push_row(row.map(|c| Some(c.to_owned())).to_vec());
    }
    stack.chitin.push(
        cotoroid_resources::ResourceKey::parse("portraits.2da").unwrap(),
        portraits.to_binary().unwrap(),
    );
    let mut appearance = TwoDa::new(
        [
            "label",
            "modeltype",
            "modela",
            "modelb",
            "texa",
            "texb",
            "normalhead",
            "backuphead",
        ]
        .map(String::from)
        .to_vec(),
    );
    for row in [
        ["a0", "B", "pm_a", "pm_a_b", "tex_a0", "tex_b0", "0", "****"],
        ["a1", "B", "pm_s", "pm_s_b", "tex_a1", "tex_b1", "1", "****"],
        ["a2", "B", "pm_l", "pm_l_b", "tex_a2", "tex_b2", "0", "****"],
        // Row 3 belongs to the portrait that is not for the player.
        ["a3", "B", "pm_not", "", "tex_a3", "", "0", "****"],
        ["a4", "B", "pf_a", "pf_a_b", "tex_a4", "tex_b4", "2", "****"],
        ["a5", "B", "pf_l", "pf_l_b", "tex_a5", "tex_b5", "2", "****"],
    ] {
        appearance.push_row(
            row.map(|c| (c != "****" && !c.is_empty()).then(|| c.to_owned()))
                .to_vec(),
        );
    }
    stack.chitin.push(
        cotoroid_resources::ResourceKey::parse("appearance.2da").unwrap(),
        appearance.to_binary().unwrap(),
    );
    let mut heads = TwoDa::new(vec!["label".into(), "head".into()]);
    for (label, head) in [("h0", "head_m1"), ("h1", "head_m2"), ("h2", "head_f1")] {
        heads.push_row(vec![Some(label.into()), Some(head.into())]);
    }
    stack.chitin.push(
        cotoroid_resources::ResourceKey::parse("heads.2da").unwrap(),
        heads.to_binary().unwrap(),
    );
    for m in [
        "pm_a", "pm_a_b", "pm_s", "pm_s_b", "pm_l", "pm_l_b", "pm_not", "pf_a", "pf_a_b", "pf_l",
        "pf_l_b", "head_m1", "head_m2", "head_f1",
    ] {
        stack.add_model(m, model(m, None, "", ""));
    }
    // The preview clothes' variant of each forpc row (letter `b`, variation
    // 4), and its `01` fallback; the other portrait's texture is not held.
    for held in [
        "tex_a0", "tex_a0", "tex_b001", "tex_b004", "tex_b101", "tex_b104", "tex_b201", "tex_b204",
        "tex_b401", "tex_b404", "tex_b501", "tex_b504", "tex_a301",
    ] {
        stack.chitin.push(
            cotoroid_resources::ResourceKey::parse(&format!("{held}.tga")).unwrap(),
            tga(),
        );
    }
    let mut layers: BTreeMap<ProviderKind, Vec<SharedProvider>> = BTreeMap::new();
    layers.insert(ProviderKind::Chitin, vec![Arc::new(stack.chitin.clone())]);
    layers.insert(ProviderKind::ModuleCapsule, vec![Arc::new(module)]);
    let manager = ResourceManager::from_layers(layers).unwrap();

    let t = module_targets(&manager, &ResRef::new("m01aa").unwrap()).unwrap();
    for wanted in [
        "pm_a", "pm_a_b", "pm_s", "pm_s_b", "pm_l", "pm_l_b", "pf_a", "pf_a_b", "pf_l", "pf_l_b",
        "head_m1", "head_m2", "head_f1",
    ] {
        assert!(t.models.contains(wanted), "{wanted} is a target");
    }
    assert!(!t.models.contains("pm_not"), "a row not for the player");
    for wanted in ["tex_b004", "tex_b104", "tex_b404", "tex_b504"] {
        assert!(
            t.body_textures.contains(wanted),
            "{wanted} is a body texture"
        );
    }
    assert!(!t.textures.contains("tex_a301"));
}

/// ADR-0033 amendment 1: a stunt variant the cache lacks is converted on
/// first use into the fingerprint directory a frontend holds, added to the
/// index without losing what it held, and reused afterwards. A directory
/// that is not a cache of this converter is never written.
#[test]
fn a_missing_stunt_variant_is_converted_on_demand_into_the_cache() {
    use cotoroid_assets::convert::convert_stunt_variant_on_demand;
    use cotoroid_formats::mdl::synthetic::SynAnimation;

    let dir = tempfile::tempdir().unwrap();
    let mut stack = Stack::new();
    stack.add_model("body_a", model("body_a", None, "", ""));
    let mut stunt = SyntheticModel::new("stunt_a");
    stunt.add(SynNode::dummy("geo", Some(0)));
    stunt.animations.push(SynAnimation {
        name: "cut001w".into(),
        length: 2.0,
        transition: 0.0,
        root: "stunt_a".into(),
        events: Vec::new(),
        nodes: vec![("stunt_a".into(), None, Vec::new())],
    });
    stack.add_model("stunt_a", stunt.build());
    let manager = stack.manager();
    let install = dir.path().join("install");
    let mut conv = Converter::open(
        &manager,
        &profile(&install),
        &dir.path().join("caches"),
        None,
        TextureQuality::High,
    )
    .unwrap();
    conv.build(&request(&["body_a"])).unwrap();
    conv.save_index().unwrap();
    let cache = conv.layout().dir();
    assert!(conv.index().stunts.is_empty(), "a plain build makes none");

    let path = convert_stunt_variant_on_demand(&manager, &cache, "BODY_A", "Stunt_A")
        .unwrap()
        .expect("converted");
    assert!(path.is_file());
    assert!(path.ends_with(Path::new("stunts").join("v1").join("body_a__stunt_a.glb")));
    let index: serde_json::Value =
        serde_json::from_slice(&std::fs::read(cache.join("index.json")).unwrap()).unwrap();
    let entry = &index["stunts"]["body_a__stunt_a"];
    assert_eq!(entry["body"], "body_a");
    assert_eq!(entry["stunt"], "stunt_a");
    assert!(index["models"]["body_a"].is_object(), "the models are kept");
    let glb = std::fs::read(&path).unwrap();
    gltf::Gltf::from_slice(&glb).unwrap();
    assert!(
        glb.windows(7).any(|w| w == b"cut001w"),
        "the stunt clip is in the variant"
    );

    // The second call reuses the file; a missing model is no variant.
    let again = convert_stunt_variant_on_demand(&manager, &cache, "body_a", "stunt_a").unwrap();
    assert_eq!(again.as_deref(), Some(path.as_path()));
    assert_eq!(
        convert_stunt_variant_on_demand(&manager, &cache, "body_a", "no_such").unwrap(),
        None
    );

    // Not a cache: no stamp, or an index of another converter version.
    let bare = dir.path().join("bare").join("0123456789abcdef");
    std::fs::create_dir_all(&bare).unwrap();
    assert_eq!(
        convert_stunt_variant_on_demand(&manager, &bare, "body_a", "stunt_a").unwrap(),
        None
    );
    assert!(!bare.join("index.json").exists());
    let index_path = cache.join("index.json");
    let mut stale = index.clone();
    stale["converter_version"] = serde_json::json!(0);
    let stale_bytes = serde_json::to_vec_pretty(&stale).unwrap();
    std::fs::write(&index_path, &stale_bytes).unwrap();
    std::fs::remove_file(&path).unwrap();
    assert_eq!(
        convert_stunt_variant_on_demand(&manager, &cache, "body_a", "stunt_a").unwrap(),
        None
    );
    assert_eq!(
        std::fs::read(&index_path).unwrap(),
        stale_bytes,
        "left as it was"
    );
}

/// ADR-0033 amendment 3: a full-body model that carries its head (`head_g` and
/// `pelvis_g`: the hologram figures) always gets its stunt variant, even when
/// the stunt clip keys only the body dummies that place it; a head on its own
/// (`head_g`, no `pelvis_g`) does not, as before.
#[test]
fn a_full_body_model_with_its_head_gets_a_stunt_variant_that_a_bare_head_does_not() {
    use cotoroid_assets::convert::convert_stunt_variant_on_demand;
    use cotoroid_formats::mdl::synthetic::SynAnimation;

    let dir = tempfile::tempdir().unwrap();
    let mut stack = Stack::new();
    let mut full = SyntheticModel::new("holo_full");
    full.add(SynNode::dummy("pelvis_g", Some(0)));
    full.add(SynNode::dummy("head_g", Some(0)));
    stack.add_model("holo_full", full.build());
    let mut head = SyntheticModel::new("head_only");
    head.add(SynNode::dummy("head_g", Some(0)));
    stack.add_model("head_only", head.build());
    // A stunt that keys only the root dummy of the model it was made for.
    let mut stunt = SyntheticModel::new("stunt_place");
    stunt.add(SynNode::dummy("cutscenedummy", Some(0)));
    stunt.animations.push(SynAnimation {
        name: "cut001w".into(),
        length: 2.0,
        transition: 0.0,
        root: "stunt_place".into(),
        events: Vec::new(),
        nodes: vec![("stunt_place".into(), None, Vec::new())],
    });
    stack.add_model("stunt_place", stunt.build());
    let manager = stack.manager();
    let install = dir.path().join("install");
    let mut conv = Converter::open(
        &manager,
        &profile(&install),
        &dir.path().join("caches"),
        None,
        TextureQuality::High,
    )
    .unwrap();
    conv.build(&request(&["holo_full", "head_only"])).unwrap();
    conv.save_index().unwrap();
    let cache = conv.layout().dir();

    assert!(
        convert_stunt_variant_on_demand(&manager, &cache, "holo_full", "stunt_place")
            .unwrap()
            .is_some(),
        "the full body is placed by its stunt clip"
    );
    assert_eq!(
        convert_stunt_variant_on_demand(&manager, &cache, "head_only", "stunt_place").unwrap(),
        None,
        "a bare head the stunt does not move needs none"
    );
}

/// `StuntVariants` reads the index once and answers many pairs from it; a
/// conversion adds its entry to the index on disk, keeping what another
/// writer put there since it was opened.
#[test]
fn stunt_variants_read_the_index_once_and_keep_other_writers_entries() {
    use cotoroid_assets::convert::StuntVariants;
    use cotoroid_formats::mdl::synthetic::SynAnimation;

    let dir = tempfile::tempdir().unwrap();
    let mut stack = Stack::new();
    stack.add_model("body_a", model("body_a", None, "", ""));
    let mut stunt = SyntheticModel::new("stunt_a");
    stunt.add(SynNode::dummy("geo", Some(0)));
    stunt.animations.push(SynAnimation {
        name: "cut001w".into(),
        length: 2.0,
        transition: 0.0,
        root: "stunt_a".into(),
        events: Vec::new(),
        nodes: vec![("stunt_a".into(), None, Vec::new())],
    });
    stack.add_model("stunt_a", stunt.build());
    let manager = stack.manager();
    let install = dir.path().join("install");
    let mut conv = Converter::open(
        &manager,
        &profile(&install),
        &dir.path().join("caches"),
        None,
        TextureQuality::High,
    )
    .unwrap();
    conv.build(&request(&["body_a"])).unwrap();
    conv.save_index().unwrap();
    let cache = conv.layout().dir();

    let mut variants = StuntVariants::open(&cache).unwrap().expect("a cache");
    // Another writer adds a model entry after the open.
    let index_path = cache.join("index.json");
    let mut on_disk: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&index_path).unwrap()).unwrap();
    on_disk["models"]["other_writer"] = on_disk["models"]["body_a"].clone();
    std::fs::write(&index_path, serde_json::to_vec_pretty(&on_disk).unwrap()).unwrap();

    let path = variants
        .path(&manager, "body_a", "stunt_a")
        .unwrap()
        .expect("converted");
    assert!(path.is_file());
    assert_eq!(variants.path(&manager, "body_a", "no_such").unwrap(), None);
    let after: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&index_path).unwrap()).unwrap();
    assert!(
        after["stunts"]["body_a__stunt_a"].is_object(),
        "the entry is added"
    );
    assert!(
        after["models"]["other_writer"].is_object(),
        "the other writer's entry is kept"
    );
    // Asked again, the same file, from memory.
    std::fs::remove_file(&index_path).unwrap();
    assert_eq!(
        variants
            .path(&manager, "BODY_A", "Stunt_A")
            .unwrap()
            .as_deref(),
        Some(path.as_path())
    );

    // Not a cache: nothing to open.
    let bare = dir.path().join("bare").join("0123456789abcdef");
    std::fs::create_dir_all(&bare).unwrap();
    assert!(StuntVariants::open(&bare).unwrap().is_none());
}

/// A cache stamped by another converter version takes no stunt conversions,
/// and `StuntVariants::open` says so from the stamp without reading the index
/// (tens of megabytes on a full cache; measured).
#[test]
fn stunt_variants_of_another_converter_version_skip_the_index() {
    use cotoroid_assets::convert::StuntVariants;

    let dir = tempfile::tempdir().unwrap();
    let mut stack = Stack::new();
    stack.add_model("body_a", model("body_a", None, "", ""));
    let manager = stack.manager();
    let install = dir.path().join("install");
    let mut conv = Converter::open(
        &manager,
        &profile(&install),
        &dir.path().join("caches"),
        None,
        TextureQuality::High,
    )
    .unwrap();
    conv.build(&request(&["body_a"])).unwrap();
    conv.save_index().unwrap();
    let cache = conv.layout().dir();
    assert!(
        StuntVariants::open(&cache).unwrap().is_some(),
        "this version's cache"
    );

    // An index that cannot be read at all: an error when it is read.
    let index_path = cache.join("index.json");
    std::fs::remove_file(&index_path).unwrap();
    std::fs::create_dir(&index_path).unwrap();
    assert!(StuntVariants::open(&cache).is_err(), "the index is read");

    // The stamp of the previous converter version: no conversions, the index untouched.
    let stamp_path = cache.join("stamp.json");
    let mut stamp: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&stamp_path).unwrap()).unwrap();
    stamp["converter_version"] = serde_json::json!(cotoroid_assets::CONVERTER_VERSION - 1);
    std::fs::write(&stamp_path, serde_json::to_vec_pretty(&stamp).unwrap()).unwrap();
    assert!(StuntVariants::open(&cache).unwrap().is_none());
}

#[test]
fn a_progress_counter_changes_no_output_and_counts_every_asset() {
    use cotoroid_assets::convert::{Progress, all_targets};
    let mut stack = Stack::new();
    stack.add_model("room", model("room", None, "wall_a", "lm_01"));
    stack.add_model("hall", model("hall", Some("room"), "wall_a", ""));
    stack.chitin.push(
        cotoroid_resources::ResourceKey::parse("wall_a.tga").unwrap(),
        tga(),
    );
    let manager = stack.manager();
    let (models, textures) = all_targets(&manager).unwrap();
    assert_eq!(models.len(), 2);
    assert_eq!(textures.len(), 1);
    let mut req = request(&[]);
    req.models = models;
    req.textures = textures;

    let run = |with_progress: bool| {
        let dir = tempfile::tempdir().unwrap();
        let install = profile(&dir.path().join("install"));
        let mut conv = Converter::open(
            &manager,
            &install,
            &dir.path().join("caches"),
            None,
            TextureQuality::High,
        )
        .unwrap();
        let progress = Progress::new();
        let summary = if with_progress {
            conv.build_with_progress(&req, &progress).unwrap()
        } else {
            conv.build(&req).unwrap()
        };
        conv.save_index().unwrap();
        let mut files = BTreeMap::new();
        for rel in ["models/room.glb", "models/hall.glb"] {
            files.insert(rel, std::fs::read(conv.layout().abs(rel)).unwrap());
        }
        let index = std::fs::read(conv.layout().index_path()).unwrap();
        (summary, files, index, progress)
    };
    let (plain_summary, plain_files, plain_index, _) = run(false);
    let (summary, files, index, progress) = run(true);
    assert_eq!(summary, plain_summary);
    assert_eq!(files, plain_files, "the model bytes are the same");
    assert_eq!(index, plain_index, "the index bytes are the same");
    // Counts are per step; the last step is the texture pass, whose total was
    // fixed when it began (every model, supermodels included, came first).
    assert_eq!(progress.step(), "textures");
    assert_eq!(progress.done(), progress.total());
    assert_eq!(progress.total(), summary.textures.requested);
    assert_eq!(summary.models.requested, 2);
}

#[test]
fn a_cancelled_build_stops_with_cancelled_and_saves_nothing() {
    use cotoroid_assets::AssetError;
    use cotoroid_assets::convert::Progress;
    let dir = tempfile::tempdir().unwrap();
    let mut stack = Stack::new();
    stack.add_model("room", model("room", None, "", ""));
    let manager = stack.manager();
    let mut conv = Converter::open(
        &manager,
        &profile(&dir.path().join("install")),
        &dir.path().join("caches"),
        None,
        TextureQuality::High,
    )
    .unwrap();
    let progress = Progress::new();
    progress.cancel();
    let err = conv
        .build_with_progress(&request(&["room"]), &progress)
        .unwrap_err();
    assert!(matches!(err, AssetError::Cancelled));
    assert!(!conv.layout().abs("models/room.glb").exists());
    assert!(conv.index().models.is_empty());
}

/// A model that names no texture: a skin when `skinned`, and a trimesh with `bitmap`.
fn unnamed_body(name: &str, skinned: bool, bitmap: &str) -> (Vec<u8>, Vec<u8>) {
    let mut m = SyntheticModel::new(name);
    let mut n = SynNode::dummy("torso", Some(0));
    n.kind = if skinned {
        SynKind::Skin(
            mesh("NULL", "NULL"),
            cotoroid_formats::mdl::synthetic::SynSkin {
                weights: vec![[1.0, 0.0, 0.0, 0.0]; 3],
                indices: vec![[0.0, -1.0, -1.0, -1.0]; 3],
                bone_map: vec![0.0, -1.0, -1.0],
                rotations: vec![[1.0, 0.0, 0.0, 0.0]],
                translations: vec![[0.0; 3]],
            },
        )
    } else {
        SynKind::TriMesh(mesh("NULL", "NULL"))
    };
    m.add(n);
    let mut other = SynNode::dummy("other", Some(0));
    other.kind = SynKind::TriMesh(mesh(bitmap, "NULL"));
    m.add(other);
    m.build()
}

#[test]
fn a_body_that_names_no_texture_is_drawn_with_the_one_its_appearance_row_gives() {
    let dir = tempfile::tempdir().unwrap();
    let mut stack = Stack::new();
    stack.add_model("full", unnamed_body("full", true, "NULL"));
    stack.add_model("split", unnamed_body("split", false, "NULL"));
    stack.add_model("mixed", unnamed_body("mixed", true, "belt"));
    stack.add_model("boned", unnamed_body("boned", false, "belt"));
    stack.add_model("crate", unnamed_body("crate", true, "NULL"));
    let mut appearance = TwoDa::new(
        ["modeltype", "race", "racetex", "modela", "texa"]
            .map(str::to_owned)
            .to_vec(),
    );
    for row in [
        // The first colour is not in the stack.
        ["F", "Full", "full_gone", "", ""],
        ["F", "Full", "Full_02", "", ""],
        ["F", "Full", "full_03", "", ""],
        ["B", "", "", "Split", "Split_a"],
        ["F", "mixed", "", "mixed", "full_"],
        ["F", "boned", "full_02", "", ""],
    ] {
        appearance.push_row(row.map(|c| (!c.is_empty()).then(|| c.to_owned())).to_vec());
    }
    stack.chitin.push(
        cotoroid_resources::ResourceKey::parse("appearance.2da").unwrap(),
        appearance.to_binary().unwrap(),
    );
    for t in ["full_01", "full_02", "full_03", "split_a01", "belt"] {
        stack.chitin.push(
            cotoroid_resources::ResourceKey::parse(&format!("{t}.tga")).unwrap(),
            tga(),
        );
    }
    let install = profile(&dir.path().join("install"));
    let caches = dir.path().join("caches");
    let manager = stack.manager();
    let mut conv =
        Converter::open(&manager, &install, &caches, None, TextureQuality::High).unwrap();
    conv.build(&request(&["full", "split", "mixed", "boned", "crate"]))
        .unwrap();
    let shown = |name: &str| {
        let entry = &conv.index().models[name];
        (entry.report.meshes, image_uris(&conv, &entry.file))
    };
    let uri = |t: &str| format!("../textures/{t}.dds");
    // Every mesh of a body that names no texture at all.
    assert_eq!(shown("full"), (2, vec![uri("full_02")]));
    assert_eq!(shown("split"), (2, vec![uri("split_a01")]));
    // Beside a mesh with a texture, a skin waits for one and a bone does not.
    assert_eq!(shown("mixed"), (2, vec![uri("full_01"), uri("belt")]));
    assert_eq!(shown("boned"), (1, vec![uri("belt")]));
    // No row has it, so nothing textures it and it is not drawn.
    assert_eq!(shown("crate"), (0, Vec::new()));
}

/// A 24-bit TGA with something to see in it.
fn tga_of(width: u16, height: u16) -> Vec<u8> {
    let mut f = vec![0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    f.extend(width.to_le_bytes());
    f.extend(height.to_le_bytes());
    f.extend([24, 0x20]);
    let pixels = usize::from(width) * usize::from(height);
    f.extend((0..pixels * 3).map(|n| (n % 251) as u8));
    f
}

/// The live assets of a stack (ADR-0072), with a cache of the same content.
struct Live {
    stack: Stack,
    print: cotoroid_assets::cache::Fingerprint,
    root: std::path::PathBuf,
    _dir: tempfile::TempDir,
}

impl Live {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let profile = profile(&dir.path().join("install"));
        let mut stack = Stack::new();
        stack.add_model("child", model("child", Some("parent"), "small", "blocks"));
        stack.add_model("parent", model("parent", None, "gone", ""));
        let mut scene = SyntheticModel::new("scene");
        scene.add(SynNode::dummy("geo", Some(0)));
        scene
            .animations
            .push(cotoroid_formats::mdl::synthetic::SynAnimation {
                name: "cut01w".into(),
                length: 1.0,
                transition: 0.25,
                root: "scene".into(),
                events: Vec::new(),
                nodes: vec![("scene".into(), None, Vec::new())],
            });
        stack.add_model("scene", scene.build());
        let mut head = SyntheticModel::new("head");
        head.add(SynNode::dummy("head_g", Some(0)));
        stack.add_model("head", head.build());
        let key = |name: &str| cotoroid_resources::ResourceKey::parse(name).unwrap();
        stack.overrides.push(key("small.tga"), tga_of(8, 8));
        stack.overrides.push(key("large.tga"), tga_of(1024, 8));
        stack.chitin.push(key("blocks.tpc"), tpc());
        let print =
            cotoroid_assets::cache::fingerprint(&profile, TextureQuality::High, None).unwrap();
        let root = dir.path().join("cache");
        let manager = stack.manager();
        let mut converter =
            Converter::open(&manager, &profile, &root, None, TextureQuality::High).unwrap();
        converter.build(&request(&["child", "scene"])).unwrap();
        converter.save_index().unwrap();
        Self {
            stack,
            print,
            root,
            _dir: dir,
        }
    }

    fn open(&self) -> cotoroid_assets::live::LiveAssets {
        let manager = self.stack.manager();
        cotoroid_assets::live::LiveAssets::open(manager, &self.root, &self.print).unwrap()
    }

    fn cache(&self) -> std::path::PathBuf {
        let profile = self.root.join(&self.print.profile);
        profile.join("assets").join(&self.print.id)
    }

    fn folder(&self) -> std::path::PathBuf {
        cotoroid_assets::live::folder(&self.root, &self.print)
    }
}

#[test]
fn live_models_and_scene_clips_are_those_of_the_cache() {
    let own = Live::new();
    let live = own.open();
    let models: Vec<&str> = live.models().keys().map(String::as_str).collect();
    assert_eq!(models, ["child", "head", "parent", "scene"]);
    for name in ["child", "parent", "scene"] {
        let cached = std::fs::read(own.cache().join(format!("models/{name}.glb"))).unwrap();
        assert!(live.read(&live.models()[name]).unwrap() == cached, "{name}");
    }

    let manager = own.stack.manager();
    let cached = cotoroid_assets::convert::convert_stunt_variant_on_demand(
        &manager,
        &own.cache(),
        "child",
        "scene",
    );
    let cached = std::fs::read(cached.unwrap().unwrap()).unwrap();
    let clips = live.stunt_file("Child", "SCENE").unwrap();
    assert!(live.read(&clips).unwrap() == cached);
    assert_eq!(live.stunt_file("child", "nothing"), None);

    let missing = |path: &Path| live.read(path).unwrap_err().kind() == std::io::ErrorKind::NotFound;
    let head = live.stunt_file("head", "scene").unwrap();
    assert!(missing(&head), "the scene does not move the head");
    assert!(missing(&live.folder().join("models/nobody.glb")));
    assert!(missing(&own.cache().join("models/child.glb")), "elsewhere");
}

#[test]
fn live_textures_keep_their_blocks_and_small_ones_are_not_encoded() {
    use cotoroid_assets::dds::{Dds, StoredFormat};
    let own = Live::new();
    let live = own.open();
    let format = |name: &str| {
        let path = live.texture_file(name).unwrap();
        Dds::read(&live.read(&path).unwrap()).unwrap().format
    };
    assert_eq!(format("blocks"), StoredFormat::Bc1);
    assert_eq!(format("SMALL"), StoredFormat::Rgba8);
    assert_eq!(live.texture_file("nothing"), None);
    let blocks = live.read(&live.texture_file("blocks").unwrap()).unwrap();
    assert!(blocks == std::fs::read(own.cache().join("textures/blocks.dds")).unwrap());
    assert!(!own.folder().exists(), "nothing had to be written");
}

#[test]
fn a_large_texture_is_encoded_once_and_stays_when_the_store_is_pruned() {
    use cotoroid_assets::convert::Progress;
    use cotoroid_assets::dds::{Dds, StoredFormat};
    use cotoroid_assets::live::{Prepared, is_prepared, remove_superseded};
    use cotoroid_assets::store::prune;
    let own = Live::new();
    let live = own.open();
    let large = live.texture_file("large").unwrap();

    // Not prepared: whoever needs it encodes it.
    let first = live.read(&large).unwrap();
    assert_eq!(Dds::read(&first).unwrap().format, StoredFormat::Bc7);
    assert!(!is_prepared(&own.folder()));
    let counts = |done: Prepared| (done.large, done.encoded, done.failed);
    let prepare =
        |live: &cotoroid_assets::live::LiveAssets| counts(live.prepare(&Progress::new()).unwrap());
    assert_eq!(prepare(&live), (1, 0, 0));
    assert!(is_prepared(&own.folder()));

    prune(&own.root, true).unwrap();
    assert!(own.open().read(&large).unwrap() == first);
    assert_eq!(prepare(&own.open()), (1, 0, 0));

    // Other content of the profile no longer needs it.
    remove_superseded(&own.root, &own.print.profile, &own.root.join("another"));
    assert!(!own.folder().exists());
    prune(&own.root, true).unwrap();
    assert_eq!(prepare(&own.open()), (1, 1, 0));

    let stopped = Progress::new();
    stopped.cancel();
    let cancelled = own.open().prepare(&stopped);
    assert!(matches!(
        cancelled,
        Err(cotoroid_assets::AssetError::Cancelled)
    ));
}
