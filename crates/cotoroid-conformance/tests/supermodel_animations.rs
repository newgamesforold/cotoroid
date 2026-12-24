// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use cotoroid_assets::convert::{BuildRequest, Converter};
use cotoroid_core::script::animation::load_models;
use cotoroid_formats::mdl::synthetic::{
    SynAnimation, SynController, SynKind, SynMesh, SynNode, SyntheticModel,
};
use cotoroid_resources::{
    ContentProfile, MemoryProvider, ProfileId, ProviderKind, ResourceKey, ResourceManager,
    SharedProvider, TextureQuality,
};

fn ctl(times: &[f32], values: &[f32]) -> SynController {
    SynController {
        type_id: 8,
        column_count: 3,
        times: times.to_vec(),
        values: values.to_vec(),
    }
}

fn anim(name: &str, length: f32, root_name: &str) -> SynAnimation {
    SynAnimation {
        name: name.into(),
        length,
        transition: 0.1,
        root: root_name.into(),
        events: vec![],
        nodes: vec![
            (root_name.into(), None, vec![]),
            ("body".into(), Some(0), vec![ctl(&[0.0, 1.0], &[0.0; 6])]),
        ],
    }
}

#[test]
fn supermodel_depth_limit_and_clip_name_shadowing_conformance() {
    let dir = tempfile::tempdir().unwrap();
    let mut chitin = MemoryProvider::new("chitin:test.bif", ProviderKind::Chitin);

    // Build child model:
    // trimesh node "body", clips "shared_clip" (1.0) and "child_only" (1.5).
    let mut child = SyntheticModel::new("child");
    child.supermodel = Some("s1".into());
    let mut body_node = SynNode::dummy("body", Some(0));
    body_node.kind = SynKind::TriMesh(SynMesh {
        positions: vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        normals: Some(vec![[0.0, 0.0, 1.0]; 3]),
        uv1: Some(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]),
        uv2: None,
        faces: vec![[0, 1, 2]],
        bitmap: "null".into(),
        lightmap: "null".into(),
        render: true,
    });
    child.add(body_node);
    child.animations.push(anim("shared_clip", 1.0, "child"));
    child.animations.push(anim("child_only", 1.5, "child"));

    let (child_mdl, child_mdx) = child.build();
    chitin.push(ResourceKey::parse("child.mdl").unwrap(), child_mdl);
    chitin.push(ResourceKey::parse("child.mdx").unwrap(), child_mdx);

    // Build s1:
    // "shared_clip" (9.0, shadowed by child), "s1_shared" (2.0)
    let mut s1 = SyntheticModel::new("s1");
    s1.supermodel = Some("s2".into());
    s1.animations.push(anim("shared_clip", 9.0, "s1"));
    s1.animations.push(anim("s1_shared", 2.0, "s1"));
    let (s1_mdl, s1_mdx) = s1.build();
    chitin.push(ResourceKey::parse("s1.mdl").unwrap(), s1_mdl);
    chitin.push(ResourceKey::parse("s1.mdx").unwrap(), s1_mdx);

    // Build s2:
    // "s1_shared" (8.0, shadowed by s1), "s2_clip" (2.5)
    let mut s2 = SyntheticModel::new("s2");
    s2.supermodel = Some("s3".into());
    s2.animations.push(anim("s1_shared", 8.0, "s2"));
    s2.animations.push(anim("s2_clip", 2.5, "s2"));
    let (s2_mdl, s2_mdx) = s2.build();
    chitin.push(ResourceKey::parse("s2.mdl").unwrap(), s2_mdl);
    chitin.push(ResourceKey::parse("s2.mdx").unwrap(), s2_mdx);

    // Build s3..s8 (depth 3..8, within MAX_SUPERMODEL_DEPTH = 8)
    for i in 3..=8 {
        let name = format!("s{i}");
        let next = format!("s{}", i + 1);
        let clip_name = format!("s{i}_clip");
        let mut sm = SyntheticModel::new(&name);
        sm.supermodel = Some(next);
        sm.animations.push(anim(&clip_name, i as f32, &name));
        let (mdl, mdx) = sm.build();
        chitin.push(ResourceKey::parse(&format!("{name}.mdl")).unwrap(), mdl);
        chitin.push(ResourceKey::parse(&format!("{name}.mdx")).unwrap(), mdx);
    }

    // Build s9 and s10 (depth 9 and 10, beyond MAX_SUPERMODEL_DEPTH = 8)
    let mut s9 = SyntheticModel::new("s9");
    s9.supermodel = Some("s10".into());
    s9.animations.push(anim("s9_too_deep", 9.0, "s9"));
    let (s9_mdl, s9_mdx) = s9.build();
    chitin.push(ResourceKey::parse("s9.mdl").unwrap(), s9_mdl);
    chitin.push(ResourceKey::parse("s9.mdx").unwrap(), s9_mdx);

    let mut s10 = SyntheticModel::new("s10");
    s10.supermodel = None;
    s10.animations.push(anim("s10_too_deep", 10.0, "s10"));
    let (s10_mdl, s10_mdx) = s10.build();
    chitin.push(ResourceKey::parse("s10.mdl").unwrap(), s10_mdl);
    chitin.push(ResourceKey::parse("s10.mdx").unwrap(), s10_mdx);

    let mut layers: BTreeMap<ProviderKind, Vec<SharedProvider>> = BTreeMap::new();
    layers.insert(ProviderKind::Chitin, vec![Arc::new(chitin)]);
    let manager = ResourceManager::from_layers(layers).unwrap();

    // 1. Run core animation timing loader
    let wanted: BTreeSet<String> = ["child".to_owned()].into();
    let (core_models, _) = load_models(&wanted, &mut |m| {
        let key = ResourceKey::parse(&format!("{m}.mdl")).ok()?;
        manager
            .resolve(&key)
            .ok()
            .flatten()
            .map(|r| r.bytes.to_vec())
    });
    let child_anims = &core_models["child"];

    // 2. Build asset cache via cotoroid_assets
    let install = dir.path().join("install");
    std::fs::create_dir_all(&install).unwrap();
    std::fs::write(install.join("chitin.key"), b"x").unwrap();
    let profile = ContentProfile {
        id: ProfileId::K1Patched,
        install_root: install,
        language: "en".into(),
        k1cp_version: None,
        k1cp_hotfix: None,
        mod_set: None,
    };
    let caches = dir.path().join("caches");
    let mut conv =
        Converter::open(&manager, &profile, &caches, None, TextureQuality::High).unwrap();
    let req = BuildRequest {
        models: ["child".to_owned()].into(),
        textures: BTreeSet::new(),
        dependencies: true,
        stunt_variants: BTreeSet::new(),
    };
    conv.build(&req).unwrap();
    conv.save_index().unwrap();

    // 3. Inspect child.glb
    let glb_path = conv.layout().dir().join("models/child.glb");
    let glb_bytes = std::fs::read(&glb_path).unwrap();
    let _gltf = gltf::Gltf::from_slice(&glb_bytes).unwrap();

    let json_len = u32::from_le_bytes(glb_bytes[12..16].try_into().unwrap()) as usize;
    let json: serde_json::Value = serde_json::from_slice(&glb_bytes[20..20 + json_len]).unwrap();

    let gltf_anim_names: BTreeSet<String> = json["animations"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|a| a["name"].as_str().map(str::to_lowercase))
        .collect();
    let core_anim_names: BTreeSet<String> =
        child_anims.clip_names().map(str::to_lowercase).collect();

    // Verify glTF animation names match core ModelAnimations clip names exactly
    assert_eq!(gltf_anim_names, core_anim_names);

    let expected_names: BTreeSet<String> = [
        "child_only",
        "shared_clip",
        "s1_shared",
        "s2_clip",
        "s3_clip",
        "s4_clip",
        "s5_clip",
        "s6_clip",
        "s7_clip",
        "s8_clip",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();

    assert_eq!(gltf_anim_names, expected_names);
    assert!(!gltf_anim_names.contains("s9_too_deep"));
    assert!(!gltf_anim_names.contains("s10_too_deep"));

    // 4. Verify winning clip lengths in extras.kotor.animations match ModelAnimations::clip_length
    let json_len = u32::from_le_bytes(glb_bytes[12..16].try_into().unwrap()) as usize;
    let json: serde_json::Value = serde_json::from_slice(&glb_bytes[20..20 + json_len]).unwrap();
    let extras_anims = &json["extras"]["kotor"]["animations"];

    let mut extras_lengths = BTreeMap::new();
    for item in extras_anims.as_array().unwrap() {
        let name = item["name"].as_str().unwrap().to_ascii_lowercase();
        let length = item["length"].as_f64().unwrap() as f32;
        extras_lengths.insert(name, length);
    }

    assert_eq!(extras_lengths.get("shared_clip"), Some(&1.0));
    assert_eq!(child_anims.clip_length("shared_clip"), Some(1.0));

    assert_eq!(extras_lengths.get("s1_shared"), Some(&2.0));
    assert_eq!(child_anims.clip_length("s1_shared"), Some(2.0));
}
