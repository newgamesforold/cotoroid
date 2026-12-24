// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used, clippy::float_cmp, clippy::needless_range_loop)]

//! Model conversion tests: synthetic models in, GLBs out, parsed back with the
//! `gltf` crate and checked structurally and numerically.

use cotoroid_assets::AssetError;
use cotoroid_assets::model::{ModelOptions, ModelOutput, SupermodelLevel, convert_model};
use cotoroid_assets::texture::TextureKind::{Cube, Flat};
use cotoroid_assets::texture::{SurfaceTexture, TextureKind, TextureTraits};
use cotoroid_formats::mdl::synthetic::{
    SynAnimation, SynController, SynKind, SynMesh, SynNode, SynSkin, SyntheticModel,
};
use cotoroid_formats::mdl::{Aabb, Mdl};
mod common;

use common::{read_f32s, read_u16s, validate};
use serde_json::Value;

/// One supermodel level with the given clips; its own scale does not matter
/// for a single level (only levels before a clip's owner scale it).
fn one_level(animations: Vec<cotoroid_formats::mdl::Animation>) -> Vec<SupermodelLevel> {
    vec![SupermodelLevel {
        animation_scale: 1.0,
        animations,
    }]
}

fn convert(model: &SyntheticModel) -> ModelOutput {
    let (mdl, mdx) = model.build();
    let parsed = Mdl::parse(&mdl, &mdx).unwrap();
    convert_model(&parsed, &ModelOptions::default()).unwrap()
}

// ---- small independent math for the tests -----------------------------------

type V3 = [f64; 3];

/// Rotates `v` by the unit quaternion `(x, y, z, w)`.
fn rotate(q: [f64; 4], v: V3) -> V3 {
    let [x, y, z, w] = q;
    let u = [x, y, z];
    let cross = |a: V3, b: V3| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let t = cross(u, v).map(|c| 2.0 * c);
    let ut = cross(u, t);
    [
        v[0] + w * t[0] + ut[0],
        v[1] + w * t[1] + ut[1],
        v[2] + w * t[2] + ut[2],
    ]
}

/// The glTF world position of a point given in node `index`'s local frame,
/// walking the node hierarchy of the JSON.
fn gltf_world(json: &Value, index: usize, p: V3) -> V3 {
    let mut parent_of = vec![None; json["nodes"].as_array().unwrap().len()];
    for (i, n) in json["nodes"].as_array().unwrap().iter().enumerate() {
        for c in n["children"].as_array().unwrap_or(&Vec::new()) {
            parent_of[c.as_u64().unwrap() as usize] = Some(i);
        }
    }
    let mut p = p;
    let mut at = Some(index);
    while let Some(i) = at {
        let n = &json["nodes"][i];
        let s = n["scale"].as_array().map_or([1.0; 3], |a| {
            [
                a[0].as_f64().unwrap(),
                a[1].as_f64().unwrap(),
                a[2].as_f64().unwrap(),
            ]
        });
        let q = n["rotation"].as_array().map_or([0.0, 0.0, 0.0, 1.0], |a| {
            [
                a[0].as_f64().unwrap(),
                a[1].as_f64().unwrap(),
                a[2].as_f64().unwrap(),
                a[3].as_f64().unwrap(),
            ]
        });
        let t = n["translation"].as_array().map_or([0.0; 3], |a| {
            [
                a[0].as_f64().unwrap(),
                a[1].as_f64().unwrap(),
                a[2].as_f64().unwrap(),
            ]
        });
        let scaled = [p[0] * s[0], p[1] * s[1], p[2] * s[2]];
        let r = rotate(q, scaled);
        p = [r[0] + t[0], r[1] + t[1], r[2] + t[2]];
        at = parent_of[i];
    }
    p
}

/// The KotOR world position of a point in node `index`'s local frame, from
/// the model's header transforms (a quaternion stored w, x, y, z).
fn kotor_world(model: &SyntheticModel, index: usize, p: V3) -> V3 {
    let mut p = p;
    let mut at = Some(index);
    while let Some(i) = at {
        let n = &model.nodes[i];
        let [w, x, y, z] = n.orientation.map(f64::from);
        let r = rotate([x, y, z, w], p);
        p = [
            r[0] + f64::from(n.position[0]),
            r[1] + f64::from(n.position[1]),
            r[2] + f64::from(n.position[2]),
        ];
        at = n.parent;
    }
    p
}

/// The documented mapping, written out independently of the library.
fn to_gltf_axes(p: V3) -> V3 {
    [p[0], p[2], -p[1]]
}

fn close(a: V3, b: V3) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-5)
}

fn asymmetric_mesh() -> SynMesh {
    SynMesh {
        positions: vec![
            [1.0, 0.0, 0.0],
            [0.0, 2.0, 0.0],
            [0.0, 0.0, 3.0],
            [1.0, 2.0, 3.0],
        ],
        normals: Some(vec![
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [0.6, 0.0, 0.8],
        ]),
        uv1: Some(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 0.25], [1.0, 1.0]]),
        uv2: Some(vec![[0.5, 0.5]; 4]),
        faces: vec![[0, 1, 2], [1, 3, 2]],
        bitmap: "Wall_A".into(),
        lightmap: "LM_01".into(),
        render: true,
    }
}

const H: f32 = std::f32::consts::FRAC_1_SQRT_2;

fn asymmetric_model() -> SyntheticModel {
    let mut m = SyntheticModel::new("room");
    m.nodes[0].position = [1.0, 2.0, 3.0];
    // 90 degrees about KotOR Z.
    m.nodes[0].orientation = [H, 0.0, 0.0, H];
    let mut a = SynNode::dummy("arm", Some(0));
    a.position = [0.5, -1.5, 2.0];
    // 90 degrees about KotOR X.
    a.orientation = [H, H, 0.0, 0.0];
    m.add(a);
    let mut mesh = SynNode::dummy("wall", Some(1));
    mesh.position = [0.25, 0.0, -0.5];
    mesh.kind = SynKind::TriMesh(asymmetric_mesh());
    m.add(mesh);
    m
}

// ---- tests ------------------------------------------------------------------

#[test]
fn the_coordinate_mapping_holds_for_an_asymmetric_model() {
    let model = asymmetric_model();
    let out = convert(&model);
    let (json, bin) = validate(&out.glb);

    // Node 2 carries the mesh; its vertices go through two rotated parents.
    let mesh_node = &json["nodes"][2];
    let mesh = &json["meshes"][mesh_node["mesh"].as_u64().unwrap() as usize];
    let prim = &mesh["primitives"][0];
    let positions = read_f32s(
        &json,
        &bin,
        prim["attributes"]["POSITION"].as_u64().unwrap(),
    );
    assert_eq!(positions.len(), 12);
    for (v, kotor_local) in model.nodes[2]
        .kind
        .clone()
        .into_mesh()
        .positions
        .iter()
        .enumerate()
    {
        let local = kotor_local.map(f64::from);
        let expected = to_gltf_axes(kotor_world(&model, 2, local));
        let stored = [
            f64::from(positions[3 * v]),
            f64::from(positions[3 * v + 1]),
            f64::from(positions[3 * v + 2]),
        ];
        // The stored positions are local to the glTF node; walking the glTF
        // hierarchy must land on the mapped KotOR world position.
        let got = gltf_world(&json, 2, stored);
        assert!(close(got, expected), "vertex {v}: {got:?} vs {expected:?}");
    }

    // The node translations are the mapped header positions.
    let t = json["nodes"][0]["translation"].as_array().unwrap();
    assert_eq!(
        [
            t[0].as_f64().unwrap(),
            t[1].as_f64().unwrap(),
            t[2].as_f64().unwrap()
        ],
        [1.0, 3.0, -2.0]
    );

    // Normals map with the same rotation as the positions.
    let normals = read_f32s(&json, &bin, prim["attributes"]["NORMAL"].as_u64().unwrap());
    assert_eq!(&normals[9..12], &[0.6, 0.8, 0.0]);
    assert_eq!(&normals[0..3], &[1.0, 0.0, 0.0]);
    assert_eq!(&normals[3..6], &[0.0, 0.0, -1.0]);

    // The winding is preserved: the geometric normal of the first KotOR
    // triangle and of its converted twin agree after mapping.
    let tri = |p: &[f32], i: [usize; 3]| -> V3 {
        let v = |k: usize| {
            [
                f64::from(p[3 * k]),
                f64::from(p[3 * k + 1]),
                f64::from(p[3 * k + 2]),
            ]
        };
        let (a, b, c) = (v(i[0]), v(i[1]), v(i[2]));
        let e1 = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let e2 = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        [
            e1[1] * e2[2] - e1[2] * e2[1],
            e1[2] * e2[0] - e1[0] * e2[2],
            e1[0] * e2[1] - e1[1] * e2[0],
        ]
    };
    let kotor_positions: Vec<f32> = asymmetric_mesh()
        .positions
        .iter()
        .flatten()
        .copied()
        .collect();
    let n_kotor = tri(&kotor_positions, [0, 1, 2]);
    let n_gltf = tri(&positions, [0, 1, 2]);
    assert!(close(to_gltf_axes(n_kotor), n_gltf));
}

trait IntoMesh {
    fn into_mesh(self) -> SynMesh;
}

impl IntoMesh for SynKind {
    fn into_mesh(self) -> SynMesh {
        match self {
            SynKind::TriMesh(m) => m,
            other => panic!("not a trimesh: {other:?}"),
        }
    }
}

#[test]
fn uvs_are_flipped_and_materials_reference_cached_pngs() {
    let out = convert(&asymmetric_model());
    let (json, bin) = validate(&out.glb);
    let prim = &json["meshes"][0]["primitives"][0];
    let uv0 = read_f32s(
        &json,
        &bin,
        prim["attributes"]["TEXCOORD_0"].as_u64().unwrap(),
    );
    assert_eq!(uv0, [0.0, 1.0, 1.0, 1.0, 0.0, 0.75, 1.0, 0.0]);
    let uv1 = read_f32s(
        &json,
        &bin,
        prim["attributes"]["TEXCOORD_1"].as_u64().unwrap(),
    );
    assert_eq!(uv1, [0.5; 8]);

    let material = &json["materials"][prim["material"].as_u64().unwrap() as usize];
    assert_eq!(material["name"], "wall_a");
    let base = material["pbrMetallicRoughness"]["baseColorTexture"]["index"]
        .as_u64()
        .unwrap();
    let image =
        &json["images"][json["textures"][base as usize]["source"].as_u64().unwrap() as usize];
    assert_eq!(image["uri"], "../textures/wall_a.dds");
    assert_eq!(material["occlusionTexture"]["texCoord"], 1);
    let occ = material["occlusionTexture"]["index"].as_u64().unwrap();
    let lm = &json["images"][json["textures"][occ as usize]["source"].as_u64().unwrap() as usize];
    assert_eq!(lm["uri"], "../textures/lm_01.dds");
    assert!(material.get("alphaMode").is_none());
    assert_eq!(
        out.textures.iter().cloned().collect::<Vec<_>>(),
        ["lm_01", "wall_a"]
    );
}

#[test]
fn transparency_hint_selects_blend_and_meshes_the_game_does_not_draw_are_skipped() {
    let mut m = SyntheticModel::new("t");
    let mut glass = asymmetric_mesh();
    glass.lightmap = String::new();
    let mut n = SynNode::dummy("glass", Some(0));
    n.kind = SynKind::TriMesh(glass);
    m.add(n);
    // No bitmap, render flag off, and an AABB walkmesh: none of these is drawn.
    for name in ["plain", "hidden", "walkmesh"] {
        let mut mesh = asymmetric_mesh();
        if name == "plain" {
            mesh.bitmap = "null".into();
        }
        mesh.lightmap = String::new();
        let mut p = SynNode::dummy(name, Some(0));
        p.kind = SynKind::TriMesh(mesh);
        m.add(p);
    }
    let (mdl, mdx) = m.build();
    let mut parsed = Mdl::parse(&mdl, &mdx).unwrap();
    parsed.nodes[1].mesh.as_mut().unwrap().transparency_hint = 1;
    parsed.nodes[3].mesh.as_mut().unwrap().render = false;
    parsed.nodes[4].mesh.as_mut().unwrap().aabb = Some(Aabb {
        root_offset: 0,
        nodes: Vec::new(),
    });
    let out = convert_model(&parsed, &ModelOptions::default()).unwrap();
    let (json, _) = validate(&out.glb);
    let materials = json["materials"].as_array().unwrap();
    assert_eq!(materials.len(), 1);
    assert_eq!(materials[0]["alphaMode"], "BLEND");
    assert_eq!(json["meshes"].as_array().unwrap().len(), 1);
    assert_eq!(out.report.hidden_meshes_skipped, 3);
    // The skipped nodes stay in the hierarchy, without a mesh.
    let nodes = json["nodes"].as_array().unwrap();
    for name in ["plain", "hidden", "walkmesh"] {
        let n = nodes.iter().find(|n| n["name"] == name).unwrap();
        assert!(n.get("mesh").is_none(), "{name}");
    }
    assert_eq!(out.textures.iter().cloned().collect::<Vec<_>>(), ["wall_a"]);
}

/// The material of the node called `name` in a converted model, if it has a mesh.
fn material_of<'a>(json: &'a Value, name: &str) -> Option<&'a Value> {
    let node = json["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["name"] == name)
        .unwrap();
    let mesh = node.get("mesh")?.as_u64().unwrap() as usize;
    let material = json["meshes"][mesh]["primitives"][0]["material"]
        .as_u64()
        .unwrap() as usize;
    Some(&json["materials"][material])
}

#[test]
fn materials_blend_by_the_textures_alpha_and_the_nodes_alpha_not_by_the_hint_alone() {
    use cotoroid_assets::texture::{Blending, TextureTraits};

    let plain = TextureTraits::default();
    let alpha = TextureTraits {
        alpha_channel: true,
        ..plain
    };
    let textures = [
        ("tex_plain", plain),
        ("tex_alpha", alpha),
        (
            "tex_env",
            TextureTraits {
                alpha_is_mask: true,
                ..alpha
            },
        ),
        (
            "tex_punch",
            TextureTraits {
                blending: Blending::PunchThrough,
                ..alpha
            },
        ),
        (
            "tex_add",
            TextureTraits {
                blending: Blending::Additive,
                ..plain
            },
        ),
        (
            "tex_decal",
            TextureTraits {
                decal: true,
                ..plain
            },
        ),
    ];
    let ctl = |type_id, column_count, values: &[f32]| SynController {
        type_id,
        column_count,
        times: vec![0.0],
        values: values.to_vec(),
    };
    // (node, bitmap, controllers)
    let cases: Vec<(&str, &str, Vec<SynController>)> = vec![
        ("plain", "tex_plain", vec![]),
        ("glass", "tex_alpha", vec![]),
        ("metal", "tex_env", vec![]),
        ("fence", "tex_punch", vec![]),
        ("glow", "tex_add", vec![]),
        ("decal", "tex_decal", vec![]),
        // Fully self-lit: the alpha channel is still an opacity (converter
        // version 24), as on the glass of a kolto tank.
        ("lit", "tex_alpha", vec![ctl(100, 3, &[1.0, 1.0, 1.0])]),
        ("fade", "tex_plain", vec![ctl(132, 1, &[0.5])]),
        ("gone", "tex_plain", vec![ctl(132, 1, &[0.0])]),
        // No texture facts: only the hint decides.
        ("hinted", "tex_unknown", vec![]),
        ("unhinted", "tex_unknown", vec![]),
    ];
    let mut m = SyntheticModel::new("t");
    for (name, bitmap, controllers) in &cases {
        let mut mesh = asymmetric_mesh();
        mesh.bitmap = (*bitmap).into();
        mesh.lightmap = String::new();
        let mut n = SynNode::dummy(name, Some(0));
        n.kind = SynKind::TriMesh(mesh);
        n.controllers.clone_from(controllers);
        m.add(n);
    }
    let (mdl, mdx) = m.build();
    let mut parsed = Mdl::parse(&mdl, &mdx).unwrap();
    let hinted = parsed
        .nodes
        .iter()
        .position(|n| n.name == "hinted")
        .unwrap();
    parsed.nodes[hinted]
        .mesh
        .as_mut()
        .unwrap()
        .transparency_hint = 1;
    // A hint on a texture known to be opaque does not blend it (reone ignores it).
    let plain_node = parsed.nodes.iter().position(|n| n.name == "plain").unwrap();
    parsed.nodes[plain_node]
        .mesh
        .as_mut()
        .unwrap()
        .transparency_hint = 1;
    let mut options = ModelOptions::default();
    for (name, t) in textures {
        options.textures.insert(name.to_owned(), t);
    }
    let out = convert_model(&parsed, &options).unwrap();
    let (json, _) = validate(&out.glb);

    let mode = |name: &str| {
        let m = material_of(&json, name).unwrap();
        m.get("alphaMode")
            .and_then(Value::as_str)
            .unwrap_or("OPAQUE")
            .to_owned()
    };
    assert_eq!(mode("plain"), "OPAQUE");
    assert_eq!(mode("glass"), "BLEND");
    assert_eq!(mode("metal"), "OPAQUE");
    assert_eq!(mode("lit"), "BLEND");
    assert_eq!(mode("fence"), "MASK");
    let cutoff = material_of(&json, "fence").unwrap()["alphaCutoff"]
        .as_f64()
        .unwrap();
    assert!((cutoff - 0.35).abs() < 1e-6);
    assert_eq!(mode("glow"), "BLEND");
    assert_eq!(
        material_of(&json, "glow").unwrap()["extras"]["kotor"]["blending"],
        "additive"
    );
    assert_eq!(mode("decal"), "OPAQUE");
    assert_eq!(material_of(&json, "decal").unwrap()["doubleSided"], true);
    assert!(
        material_of(&json, "plain")
            .unwrap()
            .get("doubleSided")
            .is_none()
    );
    assert_eq!(mode("fade"), "BLEND");
    assert_eq!(
        material_of(&json, "fade").unwrap()["pbrMetallicRoughness"]["baseColorFactor"],
        serde_json::json!([1.0, 1.0, 1.0, 0.5])
    );
    assert_eq!(mode("hinted"), "BLEND");
    assert_eq!(mode("unhinted"), "OPAQUE");
    // Alpha 0: not drawn, kept as a node.
    assert!(material_of(&json, "gone").is_none());
    assert_eq!(out.report.hidden_meshes_skipped, 1);
    assert_eq!(out.report.meshes, cases.len() - 1);
}

#[test]
fn the_same_input_gives_the_same_bytes() {
    let a = convert(&asymmetric_model());
    let b = convert(&asymmetric_model());
    assert_eq!(a.glb, b.glb);
}

#[test]
fn a_skin_is_exported_with_joints_weights_and_bind_matrices() {
    let mut m = SyntheticModel::new("body");
    m.nodes[0].position = [0.0, 0.0, 1.0];
    let mut b1 = SynNode::dummy("bone1", Some(0));
    b1.position = [1.0, 0.0, 0.0];
    b1.orientation = [H, 0.0, H, 0.0];
    m.add(b1);
    let mut b2 = SynNode::dummy("bone2", Some(1));
    b2.position = [0.0, 2.0, 0.0];
    m.add(b2);
    let mut skinned = SynNode::dummy("skin", Some(0));
    skinned.position = [0.5, 0.5, 0.0];
    skinned.kind = SynKind::Skin(
        asymmetric_mesh(),
        SynSkin {
            weights: vec![
                [1.0, 0.0, 0.0, 0.0],
                [0.5, 0.5, 0.0, 0.0],
                [0.25, 0.75, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
            ],
            indices: vec![
                [0.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [1.0, 0.0, 0.0, 0.0],
            ],
            // Per node: root, bone1, bone2, skin. Bone 0 is node 2, bone 1 is node 1.
            bone_map: vec![-1.0, 1.0, 0.0, -1.0],
            rotations: vec![[1.0, 0.0, 0.0, 0.0]; 2],
            translations: vec![[0.0; 3]; 2],
        },
    );
    m.add(skinned);
    let out = convert(&m);
    assert_eq!(out.report.skins_exported, 1);
    assert_eq!(out.report.skins_dropped, 0);
    let (json, bin) = validate(&out.glb);
    let skin_node = &json["nodes"][3];
    let skin = &json["skins"][skin_node["skin"].as_u64().unwrap() as usize];
    assert_eq!(skin["joints"], serde_json::json!([2, 1]));
    let prim = &json["meshes"][skin_node["mesh"].as_u64().unwrap() as usize]["primitives"][0];
    let joints = read_u16s(
        &json,
        &bin,
        prim["attributes"]["JOINTS_0"].as_u64().unwrap(),
    );
    assert_eq!(&joints[4..8], &[0, 1, 0, 0]);
    let weights = read_f32s(
        &json,
        &bin,
        prim["attributes"]["WEIGHTS_0"].as_u64().unwrap(),
    );
    for v in weights.chunks(4) {
        assert!((v.iter().sum::<f32>() - 1.0).abs() < 1e-6);
    }

    // At the bind pose, skinning must reproduce the mesh at its own node: for
    // each joint, world(joint) * inverseBind(joint) = world(mesh node), checked
    // on a probe point.
    let ibm = read_f32s(&json, &bin, skin["inverseBindMatrices"].as_u64().unwrap());
    let probe = [0.3, -0.7, 1.1];
    for (k, joint) in skin["joints"].as_array().unwrap().iter().enumerate() {
        let col = &ibm[16 * k..16 * k + 16];
        let apply = |p: V3| {
            [
                f64::from(col[0]) * p[0]
                    + f64::from(col[4]) * p[1]
                    + f64::from(col[8]) * p[2]
                    + f64::from(col[12]),
                f64::from(col[1]) * p[0]
                    + f64::from(col[5]) * p[1]
                    + f64::from(col[9]) * p[2]
                    + f64::from(col[13]),
                f64::from(col[2]) * p[0]
                    + f64::from(col[6]) * p[1]
                    + f64::from(col[10]) * p[2]
                    + f64::from(col[14]),
            ]
        };
        let via_joint = gltf_world(&json, joint.as_u64().unwrap() as usize, apply(probe));
        let direct = gltf_world(&json, 3, probe);
        assert!(
            close(via_joint, direct),
            "joint {joint}: {via_joint:?} vs {direct:?}"
        );
    }
}

#[test]
fn a_skin_with_a_gap_in_the_bone_map_becomes_a_static_mesh() {
    let mut m = SyntheticModel::new("body");
    let mut b1 = SynNode::dummy("bone1", Some(0));
    b1.position = [1.0, 0.0, 0.0];
    m.add(b1);
    let mut skinned = SynNode::dummy("skin", Some(0));
    skinned.kind = SynKind::Skin(
        asymmetric_mesh(),
        SynSkin {
            weights: vec![[1.0, 0.0, 0.0, 0.0]; 4],
            indices: vec![[0.0, 0.0, 0.0, 0.0]; 4],
            // Bone 1 is used but bone 0 has no node.
            bone_map: vec![-1.0, 1.0, -1.0],
            rotations: vec![[1.0, 0.0, 0.0, 0.0]; 2],
            translations: vec![[0.0; 3]; 2],
        },
    );
    m.add(skinned);
    let out = convert(&m);
    assert_eq!(out.report.skins_dropped, 1);
    assert_eq!(out.report.skins_exported, 0);
    let (json, _) = validate(&out.glb);
    assert!(json.get("skins").is_none());
    assert!(json["nodes"][2].get("skin").is_none());
    assert!(json["nodes"][2].get("mesh").is_some());
}

#[test]
fn dangly_saber_invalid_faces_and_empty_meshes_are_counted() {
    let mut m = SyntheticModel::new("odd");
    let tri = SynMesh {
        positions: vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        normals: None,
        uv1: None,
        uv2: None,
        faces: vec![[0, 1, 2]],
        bitmap: "t".into(),
        lightmap: String::new(),
        render: true,
    };
    let mut cloth = SynNode::dummy("cloth", Some(0));
    cloth.kind = SynKind::Dangly(tri.clone(), vec![0.0, 1.0, 0.5]);
    m.add(cloth);
    let mut blade = SynNode::dummy("blade", Some(0));
    blade.kind = SynKind::Saber(tri.clone());
    m.add(blade);
    let mut bad = tri.clone();
    bad.faces = vec![[0, 1, 2], [0, 1, 7]];
    let mut bad_node = SynNode::dummy("bad", Some(0));
    bad_node.kind = SynKind::TriMesh(bad);
    m.add(bad_node);
    let mut no_faces = tri.clone();
    no_faces.faces = Vec::new();
    let mut empty = SynNode::dummy("empty", Some(0));
    empty.kind = SynKind::TriMesh(no_faces);
    m.add(empty);
    let out = convert(&m);
    let r = &out.report;
    assert_eq!(r.dangly_meshes, 1);
    assert_eq!(r.dangly_meshes_weighted, 1);
    assert_eq!(r.dangly_constraints_exported, 3);
    assert_eq!(r.dangly_meshes_static, 0);
    assert_eq!(r.dangly_constraints_dropped, 0);
    assert_eq!(r.saber_nodes_skipped, 1);
    assert_eq!(r.invalid_faces_dropped, 1);
    assert_eq!(r.empty_meshes, 1);
    assert_eq!(
        r.meshes, 2,
        "the dangly mesh and the mesh with one good face"
    );
    assert_eq!(r.triangles, 2);
    assert_eq!(r.nodes, 5);
    let (json, _) = validate(&out.glb);
    assert_eq!(json["nodes"].as_array().unwrap().len(), 5);
    assert!(
        json["nodes"][2].get("mesh").is_none(),
        "the saber has no mesh"
    );
}

/// ADR-0004 section 43: a face with a corner whose texture coordinate addresses
/// no texel (not finite, or 2^24 tiles or more, on either UV set) is dropped;
/// its twin with good coordinates and coordinates up to 10^6 tiles stay.
#[test]
fn faces_with_unsamplable_texture_coordinates_are_dropped() {
    let mut m = SyntheticModel::new("wall");
    // A quad drawn twice on the same corners: once with good coordinates,
    // once with -1e30 on one corner (as Korriban's sloped walls have it).
    let positions = vec![
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 0.0, 1.0],
        [0.0, 0.0, 1.0],
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 0.0, 1.0],
        [0.0, 0.0, 1.0],
    ];
    let uv1 = vec![
        [0.0, 0.0],
        [1.0, 0.0],
        [1.0, 1.0],
        [0.0, 1.0],
        [0.0, 0.0],
        [-1.0e30, 1.0],
        [1.0, 1.0],
        [0.0, 1.0],
    ];
    let wall = SynMesh {
        positions,
        normals: None,
        uv1: Some(uv1),
        uv2: None,
        faces: vec![[0, 1, 2], [0, 2, 3], [4, 5, 6], [4, 6, 7]],
        bitmap: "t".into(),
        lightmap: String::new(),
        render: true,
    };
    let mut node = SynNode::dummy("wall", Some(0));
    node.kind = SynKind::TriMesh(wall.clone());
    m.add(node);
    // Large but addressable (a minigame camera's 10^6 tiles), and the
    // non-finite and float-max values, on the second UV set.
    let mut odd = wall.clone();
    odd.uv1 = Some(vec![[0.0, 0.0]; 8]);
    odd.uv2 = Some(vec![
        [0.0, 0.0],
        [-1_017_639.0, 0.0],
        [0.0, 0.0],
        [0.0, 0.0],
        [f32::INFINITY, 0.0],
        [0.0, f32::MAX],
        [0.0, 0.0],
        [0.0, f32::NAN],
    ]);
    odd.lightmap = "lm".into();
    let mut node = SynNode::dummy("odd", Some(0));
    node.kind = SynKind::TriMesh(odd);
    m.add(node);
    let out = convert(&m);
    let r = &out.report;
    assert_eq!(r.unsamplable_uv_faces_dropped, 1 + 2);
    assert_eq!(r.invalid_faces_dropped, 0);
    assert_eq!(
        r.triangles,
        3 + 2,
        "the good quad, its untouched half, and the 10^6 quad"
    );
    assert_eq!(r.meshes, 2);
    validate(&out.glb);
    assert!(cotoroid_assets::model::uv_is_samplable([
        -16_777_215.0,
        16_777_215.0
    ]));
    assert!(!cotoroid_assets::model::uv_is_samplable([
        16_777_216.0,
        0.0
    ]));
}

#[test]
fn lights_emitters_references_and_static_controllers_go_to_extras() {
    let mut m = SyntheticModel::new("fx");
    let mut lamp = SynNode::dummy("lamp", Some(0));
    lamp.kind = SynKind::Light;
    lamp.controllers = vec![
        SynController {
            type_id: 76,
            column_count: 3,
            times: vec![0.0],
            values: vec![1.0, 0.5, 0.25],
        },
        // Two keys: not static.
        SynController {
            type_id: 88,
            column_count: 1,
            times: vec![0.0, 1.0],
            values: vec![3.0, 4.0],
        },
    ];
    m.add(lamp);
    let mut e = SynNode::dummy("smoke", Some(0));
    e.kind = SynKind::Emitter;
    m.add(e);
    let mut r = SynNode::dummy("hand", Some(0));
    r.kind = SynKind::Reference("w_blaste_01".into());
    m.add(r);
    m.nodes[0].controllers = vec![SynController {
        type_id: 36,
        column_count: 1,
        times: vec![0.0],
        values: vec![2.0],
    }];
    let out = convert(&m);
    assert_eq!(
        (
            out.report.lights,
            out.report.emitters,
            out.report.references
        ),
        (1, 1, 1)
    );
    let (json, _) = validate(&out.glb);
    let lamp = &json["nodes"][1]["extras"]["kotor"];
    assert_eq!(lamp["type"], "light");
    assert_eq!(
        lamp["static_controllers"]["color"],
        serde_json::json!([1.0, 0.5, 0.25])
    );
    assert!(lamp["static_controllers"].get("radius").is_none());
    // Converter version 18: the authored flare lists travel with the textures.
    assert_eq!(lamp["light"]["flare_sizes"], serde_json::json!([0.5]));
    assert_eq!(lamp["light"]["flare_positions"], serde_json::json!([0.25]));
    assert_eq!(
        lamp["light"]["flare_color_shifts"],
        serde_json::json!([[1.0, 0.5, 0.25]])
    );
    assert_eq!(
        lamp["light"]["flare_textures"],
        serde_json::json!(["flare01"])
    );
    // ... and the emitter's flags word comes from its place, with the depth texture name.
    let smoke = &json["nodes"][2]["extras"]["kotor"]["emitter"];
    assert_eq!(smoke["flags"], 0x21);
    assert_eq!(smoke["frame_blending"], 1);
    assert_eq!(smoke["depth_texture"], "fx_depth");
    assert_eq!(
        json["nodes"][2]["extras"]["kotor"]["emitter"]["update"],
        "fountain"
    );
    // The particle texture is a dependency of the model (so the cache holds
    // it) and the emitter says where its PNG is, relative to the model file.
    assert!(out.textures.contains("fx_smoke"), "{:?}", out.textures);
    assert_eq!(
        json["nodes"][2]["extras"]["kotor"]["emitter"]["texture_uri"],
        "../textures/fx_smoke.dds"
    );
    assert_eq!(
        json["nodes"][3]["extras"]["kotor"]["reference"]["model"],
        "w_blaste_01"
    );
    // A single-key scale controller becomes the node scale.
    assert_eq!(
        json["nodes"][0]["scale"],
        serde_json::json!([2.0, 2.0, 2.0])
    );
}

#[test]
fn an_emitter_without_a_particle_texture_adds_no_dependency() {
    let mut m = SyntheticModel::new("fx");
    let mut e = SynNode::dummy("sparks", Some(0));
    e.kind = SynKind::Emitter;
    m.add(e);
    let (mdl, mdx) = m.build();
    let mut parsed = Mdl::parse(&mdl, &mdx).unwrap();
    for name in ["null", ""] {
        parsed.nodes[1].emitter.as_mut().unwrap().texture = name.to_owned();
        let out = convert_model(&parsed, &ModelOptions::default()).unwrap();
        assert!(out.textures.is_empty(), "{name:?}: {:?}", out.textures);
        let (json, _) = validate(&out.glb);
        let emitter = &json["nodes"][1]["extras"]["kotor"]["emitter"];
        assert_eq!(emitter["update"], "fountain");
        assert!(emitter.get("texture_uri").is_none(), "{name:?}");
    }
}

#[test]
fn animation_timing_is_recorded_in_the_extras_even_without_tracks() {
    let mut m = SyntheticModel::new("anim");
    m.animations.push(SynAnimation {
        name: "Run".into(),
        length: 1.25,
        transition: 0.5,
        root: "anim".into(),
        events: vec![(0.5, "Footstep".into())],
        nodes: vec![("anim".into(), None, vec![])],
    });
    let out = convert(&m);
    assert_eq!(out.report.animations, 1);
    assert_eq!(out.report.animations_exported, 0, "no tracks, no clip");
    let (json, _) = validate(&out.glb);
    assert!(json.get("animations").is_none());
    let a = &json["extras"]["kotor"]["animations"][0];
    assert_eq!(a["name"], "run");
    assert_eq!(a["length"], 1.25);
    assert_eq!(a["transition"], 0.5);
    assert_eq!(a["events"][0], serde_json::json!([0.5, "footstep"]));
    assert!(
        json["extras"]["kotor"]["axes"]
            .as_str()
            .unwrap()
            .contains("(x, z, -y)")
    );
}

#[test]
fn a_model_without_meshes_has_no_buffer() {
    let out = convert(&SyntheticModel::new("empty"));
    let (json, bin) = validate(&out.glb);
    assert!(bin.is_empty());
    assert!(json.get("buffers").is_none() && json.get("meshes").is_none());
    assert_eq!(json["scenes"][0]["nodes"], serde_json::json!([0]));
    assert_eq!(out.supermodel, None);
}

#[test]
fn the_supermodel_name_is_reported() {
    let mut m = SyntheticModel::new("c_x");
    m.supermodel = Some("S_Female02".into());
    assert_eq!(convert(&m).supermodel.as_deref(), Some("s_female02"));
}

#[test]
fn own_animations_become_clips_with_rest_offsets_and_continuous_rotations() {
    let packed_identity: u32 = 1023 | (1023 << 11) | (511 << 22);
    let mut m = SyntheticModel::new("door");
    let mut panel = SynNode::dummy("panel", Some(0));
    panel.position = [1.0, 0.0, 0.0];
    m.add(panel);
    let ctl = |type_id, column_count, times: &[f32], values: &[f32]| SynController {
        type_id,
        column_count,
        times: times.to_vec(),
        values: values.to_vec(),
    };
    m.animations.push(SynAnimation {
        name: "open".into(),
        length: 2.0,
        transition: 0.25,
        root: "door".into(),
        events: vec![(1.0, "clank".into())],
        nodes: vec![
            ("door".into(), None, vec![]),
            (
                "panel".into(),
                Some(0),
                vec![
                    // Offsets from the rest position (1, 0, 0).
                    ctl(8, 3, &[0.0, 1.0], &[0.0, 0.0, 0.0, 0.0, 2.0, 0.0]),
                    // Compressed identity (w = -1), then the same rotation as
                    // an explicit quaternion with w = +1: the second key must
                    // be flipped to stay on the near side of the first.
                    ctl(
                        20,
                        2,
                        &[0.0, 1.0],
                        &[
                            f32::from_bits(packed_identity),
                            f32::from_bits(packed_identity),
                        ],
                    ),
                    ctl(36, 1, &[0.5], &[2.0]),
                ],
            ),
        ],
    });
    // A clip whose only track names a node this model does not have, and one
    // with repeated key times: nothing to write for either.
    m.animations.push(SynAnimation {
        name: "elsewhere".into(),
        length: 1.0,
        transition: 0.0,
        root: "door".into(),
        events: vec![],
        nodes: vec![
            ("door".into(), None, vec![]),
            (
                "stranger".into(),
                Some(0),
                vec![ctl(8, 3, &[0.0, 1.0], &[0.0; 6])],
            ),
        ],
    });
    m.animations.push(SynAnimation {
        name: "stuck".into(),
        length: 1.0,
        transition: 0.0,
        root: "door".into(),
        events: vec![],
        nodes: vec![("door".into(), None, vec![ctl(8, 3, &[0.0, 0.0], &[0.0; 6])])],
    });
    let out = convert(&m);
    let r = &out.report;
    assert_eq!(r.animations, 3);
    assert_eq!(r.animations_exported, 1);
    assert_eq!(r.animation_channels, 3);
    assert_eq!(
        r.animation_channels_dropped, 2,
        "one stranger track, one bad time track"
    );
    let (json, bin) = validate(&out.glb);
    let anims = json["animations"].as_array().unwrap();
    assert_eq!(anims.len(), 1);
    let open = &anims[0];
    assert_eq!(open["name"], "open");
    assert_eq!(open["extras"]["kotor"]["length"], 2.0);
    assert_eq!(
        open["extras"]["kotor"]["events"][0],
        serde_json::json!([1.0, "clank"])
    );
    let find = |path: &str| {
        open["channels"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["target"]["path"] == path)
            .unwrap()
    };
    let samplers = open["samplers"].as_array().unwrap();
    // Translation: rest + offset, in glTF axes: (1,0,0) and (1,2,0) -> (1,0,0) and (1,0,-2).
    let t = find("translation");
    assert_eq!(t["target"]["node"], 1);
    let s = &samplers[t["sampler"].as_u64().unwrap() as usize];
    assert_eq!(
        read_f32s(&json, &bin, s["input"].as_u64().unwrap()),
        [0.0, 1.0]
    );
    assert_eq!(
        read_f32s(&json, &bin, s["output"].as_u64().unwrap()),
        [1.0, 0.0, 0.0, 1.0, 0.0, -2.0]
    );
    // Rotation: both keys are the identity rotation; the stored quaternions
    // must not jump sign between keys.
    let rot = find("rotation");
    let s = &samplers[rot["sampler"].as_u64().unwrap() as usize];
    let q = read_f32s(&json, &bin, s["output"].as_u64().unwrap());
    assert_eq!(q.len(), 8);
    let dot: f32 = q[..4].iter().zip(&q[4..]).map(|(a, b)| a * b).sum();
    assert!(dot > 0.99, "{q:?}");
    assert!((q[3].abs() - 1.0).abs() < 1e-6);
    // Scale: one key, uniform.
    let sc = find("scale");
    let s = &samplers[sc["sampler"].as_u64().unwrap() as usize];
    assert_eq!(read_f32s(&json, &bin, s["input"].as_u64().unwrap()), [0.5]);
    assert_eq!(
        read_f32s(&json, &bin, s["output"].as_u64().unwrap()),
        [2.0, 2.0, 2.0]
    );
}

#[test]
fn the_headhook_node_of_a_skinned_body_survives_with_its_name_and_place() {
    // Frontends attach a creature's head model at the body's `headhook`
    // node (`specs/module-loading.md`, "Creature head models"). In the
    // game's bodies the hook is a plain dummy under a bone, not a joint of
    // the skin; it must stay in the hierarchy with its name and transform.
    let mut m = SyntheticModel::new("body");
    let mut neck = SynNode::dummy("neck_g", Some(0));
    neck.position = [0.0, 0.0, 1.5];
    m.add(neck);
    let mut hook = SynNode::dummy("headhook", Some(1));
    hook.position = [0.0, 0.1, 0.2];
    m.add(hook);
    let mut skinned = SynNode::dummy("torso", Some(0));
    skinned.kind = SynKind::Skin(
        asymmetric_mesh(),
        SynSkin {
            weights: vec![[1.0, 0.0, 0.0, 0.0]; 4],
            indices: vec![[0.0; 4]; 4],
            // Per node: root, neck_g, headhook, torso. Bone 0 is neck_g.
            bone_map: vec![-1.0, 0.0, -1.0, -1.0],
            rotations: vec![[1.0, 0.0, 0.0, 0.0]],
            translations: vec![[0.0; 3]],
        },
    );
    m.add(skinned);
    let out = convert(&m);
    assert_eq!(out.report.skins_exported, 1);
    let (json, _bin) = validate(&out.glb);
    let nodes = json["nodes"].as_array().unwrap();
    let hooks: Vec<usize> = nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| n["name"] == "headhook")
        .map(|(i, _)| i)
        .collect();
    assert_eq!(
        hooks,
        [2],
        "exactly one headhook node, same index as in the MDL"
    );
    let hook = &nodes[2];
    assert!(hook.get("mesh").is_none() && hook.get("skin").is_none());
    // Child of `neck_g`, and not a joint of the skin.
    assert!(
        nodes[1]["children"]
            .as_array()
            .unwrap()
            .contains(&serde_json::json!(2))
    );
    let joints = json["skins"][0]["joints"].as_array().unwrap();
    assert!(!joints.contains(&serde_json::json!(2)));
    // KotOR (0, 0.1, 0.2) is glTF (0, 0.2, -0.1).
    let t: Vec<f64> = hook["translation"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect();
    assert!(close([t[0], t[1], t[2]], [0.0, 0.2, -0.1]), "{t:?}");
}

#[test]
fn baking_supermodel_animations_into_skinned_child_with_zero_own_animations() {
    let mut child = SyntheticModel::new("child_body");
    child.supermodel = Some("super_anim".into());
    let mut b1 = SynNode::dummy("bone1", Some(0));
    b1.position = [1.0, 0.0, 0.0];
    child.add(b1);
    let mut skinned = SynNode::dummy("skin", Some(0));
    skinned.kind = SynKind::Skin(
        asymmetric_mesh(),
        SynSkin {
            weights: vec![[1.0, 0.0, 0.0, 0.0]; 4],
            indices: vec![[0.0; 4]; 4],
            bone_map: vec![-1.0, 0.0, -1.0],
            rotations: vec![[1.0, 0.0, 0.0, 0.0]],
            translations: vec![[0.0; 3]],
        },
    );
    child.add(skinned);
    assert!(child.animations.is_empty(), "child has 0 own animations");

    // Build supermodel with an animation targeting bone1.
    let mut super_model = SyntheticModel::new("super_anim");
    super_model.animations.push(SynAnimation {
        name: "walk".into(),
        length: 1.5,
        transition: 0.25,
        root: "super_anim".into(),
        events: vec![(0.5, "step".into())],
        nodes: vec![
            ("super_anim".into(), None, vec![]),
            (
                "bone1".into(),
                Some(0),
                vec![SynController {
                    type_id: 8,
                    column_count: 3,
                    times: vec![0.0, 1.0],
                    values: vec![0.0, 0.0, 0.0, 0.0, 2.0, 0.0],
                }],
            ),
        ],
    });
    let (super_mdl, _) = super_model.build();
    let (_, super_anims) = Mdl::parse_animations(&super_mdl).unwrap();

    let options = ModelOptions {
        supermodel_chain: one_level(super_anims),
        ..Default::default()
    };

    let (child_mdl, child_mdx) = child.build();
    let parsed_child = Mdl::parse(&child_mdl, &child_mdx).unwrap();
    let out = convert_model(&parsed_child, &options).unwrap();

    assert_eq!(out.report.animations, 1);
    assert_eq!(out.report.animations_exported, 1);
    assert_eq!(out.report.skins_exported, 1);

    let (json, _) = validate(&out.glb);
    let anims = json["animations"].as_array().unwrap();
    assert_eq!(anims.len(), 1);
    let clip = &anims[0];
    assert_eq!(clip["name"], "walk");
    assert_eq!(clip["extras"]["kotor"]["length"], 1.5);
    assert_eq!(
        clip["extras"]["kotor"]["events"][0],
        serde_json::json!([0.5, "step"])
    );
    let channels = clip["channels"].as_array().unwrap();
    assert_eq!(channels.len(), 1);
    assert_eq!(channels[0]["target"]["node"], 1, "targets bone1");
    assert_eq!(channels[0]["target"]["path"], "translation");

    let extras_anims = json["extras"]["kotor"]["animations"].as_array().unwrap();
    assert_eq!(extras_anims.len(), 1);
    assert_eq!(extras_anims[0]["name"], "walk");
}

#[test]
fn name_shadowing_child_overrides_supermodel_and_nearer_overrides_farther() {
    let mut child = SyntheticModel::new("child");
    let mut b = SynNode::dummy("bone", Some(0));
    b.position = [0.0; 3];
    child.add(b);

    let ctl = |times: &[f32], values: &[f32]| SynController {
        type_id: 8,
        column_count: 3,
        times: times.to_vec(),
        values: values.to_vec(),
    };

    // Child defines "clip_a"
    child.animations.push(SynAnimation {
        name: "clip_a".into(),
        length: 1.0,
        transition: 0.1,
        root: "child".into(),
        events: vec![],
        nodes: vec![
            ("child".into(), None, vec![]),
            (
                "bone".into(),
                Some(0),
                vec![ctl(&[0.0, 1.0], &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0])],
            ),
        ],
    });

    // Supermodel 1 (nearer) defines "clip_a" (shadowed by child) and "clip_b"
    let mut super1 = SyntheticModel::new("super1");
    super1.animations.push(SynAnimation {
        name: "clip_a".into(),
        length: 2.0,
        transition: 0.2,
        root: "super1".into(),
        events: vec![],
        nodes: vec![
            ("super1".into(), None, vec![]),
            ("bone".into(), Some(0), vec![ctl(&[0.0, 1.0], &[0.0; 6])]),
        ],
    });
    super1.animations.push(SynAnimation {
        name: "clip_b".into(),
        length: 3.0,
        transition: 0.3,
        root: "super1".into(),
        events: vec![],
        nodes: vec![
            ("super1".into(), None, vec![]),
            ("bone".into(), Some(0), vec![ctl(&[0.0, 1.0], &[0.0; 6])]),
        ],
    });

    // Supermodel 2 (farther) defines "clip_b" (shadowed by super1) and "clip_c"
    let mut super2 = SyntheticModel::new("super2");
    super2.animations.push(SynAnimation {
        name: "clip_b".into(),
        length: 4.0,
        transition: 0.4,
        root: "super2".into(),
        events: vec![],
        nodes: vec![
            ("super2".into(), None, vec![]),
            ("bone".into(), Some(0), vec![ctl(&[0.0, 1.0], &[0.0; 6])]),
        ],
    });
    super2.animations.push(SynAnimation {
        name: "clip_c".into(),
        length: 5.0,
        transition: 0.5,
        root: "super2".into(),
        events: vec![],
        nodes: vec![
            ("super2".into(), None, vec![]),
            ("bone".into(), Some(0), vec![ctl(&[0.0, 1.0], &[0.0; 6])]),
        ],
    });

    let (s1_mdl, _) = super1.build();
    let (_, s1_anims) = Mdl::parse_animations(&s1_mdl).unwrap();
    let (s2_mdl, _) = super2.build();
    let (_, s2_anims) = Mdl::parse_animations(&s2_mdl).unwrap();

    let mut options = ModelOptions::default();
    options.supermodel_chain.extend(one_level(s1_anims));
    options.supermodel_chain.extend(one_level(s2_anims));

    let (child_mdl, child_mdx) = child.build();
    let parsed_child = Mdl::parse(&child_mdl, &child_mdx).unwrap();
    let out = convert_model(&parsed_child, &options).unwrap();

    assert_eq!(out.report.animations, 3, "clip_a, clip_b, clip_c");
    assert_eq!(out.report.animations_exported, 3);

    let (json, _) = validate(&out.glb);
    let anims = json["animations"].as_array().unwrap();
    assert_eq!(anims.len(), 3);
    assert_eq!(anims[0]["name"], "clip_a");
    assert_eq!(
        anims[0]["extras"]["kotor"]["length"], 1.0,
        "child clip_a won"
    );
    assert_eq!(anims[1]["name"], "clip_b");
    assert_eq!(
        anims[1]["extras"]["kotor"]["length"], 3.0,
        "nearer super1 clip_b won"
    );
    assert_eq!(anims[2]["name"], "clip_c");
    assert_eq!(
        anims[2]["extras"]["kotor"]["length"], 5.0,
        "super2 clip_c won"
    );
}

#[test]
fn animation_scale_scales_supermodel_deltas_while_preserving_child_rest_and_own_scale_one() {
    let mut child = SyntheticModel::new("child_scale");
    child.animation_scale = 2.0;
    let mut b = SynNode::dummy("bone", Some(0));
    b.position = [10.0, 20.0, 30.0];
    child.add(b);

    let ctl = |times: &[f32], values: &[f32]| SynController {
        type_id: 8,
        column_count: 3,
        times: times.to_vec(),
        values: values.to_vec(),
    };

    // Child own animation: position delta [1.0, 2.0, 3.0]
    child.animations.push(SynAnimation {
        name: "own_anim".into(),
        length: 1.0,
        transition: 0.0,
        root: "child_scale".into(),
        events: vec![],
        nodes: vec![
            ("child_scale".into(), None, vec![]),
            ("bone".into(), Some(0), vec![ctl(&[0.0], &[1.0, 2.0, 3.0])]),
        ],
    });

    // Supermodel animation: position delta [1.0, 2.0, 3.0]
    let mut super_model = SyntheticModel::new("super_scale");
    super_model.animations.push(SynAnimation {
        name: "super_anim".into(),
        length: 1.0,
        transition: 0.0,
        root: "super_scale".into(),
        events: vec![],
        nodes: vec![
            ("super_scale".into(), None, vec![]),
            ("bone".into(), Some(0), vec![ctl(&[0.0], &[1.0, 2.0, 3.0])]),
        ],
    });

    let (super_mdl, _) = super_model.build();
    let (_, super_anims) = Mdl::parse_animations(&super_mdl).unwrap();

    let options = ModelOptions {
        supermodel_chain: one_level(super_anims),
        ..Default::default()
    };

    let (child_mdl, child_mdx) = child.build();
    let parsed_child = Mdl::parse(&child_mdl, &child_mdx).unwrap();
    let out = convert_model(&parsed_child, &options).unwrap();

    let (json, bin) = validate(&out.glb);
    let anims = json["animations"].as_array().unwrap();
    assert_eq!(anims.len(), 2);

    // own_anim: rest = [10, 20, 30], delta = [1, 2, 3] * 1.0 => kotor [11, 22, 33] => gltf [11, 33, -22]
    let own_clip = &anims[0];
    assert_eq!(own_clip["name"], "own_anim");
    let own_sampler_out = own_clip["samplers"][0]["output"].as_u64().unwrap();
    let own_pos = read_f32s(&json, &bin, own_sampler_out);
    assert_eq!(&own_pos[..3], &[11.0, 33.0, -22.0]);

    // super_anim: rest = [10, 20, 30], delta = [1, 2, 3] * 2.0 => kotor [12, 24, 36] => gltf [12, 36, -24]
    let super_clip = &anims[1];
    assert_eq!(super_clip["name"], "super_anim");
    let super_sampler_out = super_clip["samplers"][0]["output"].as_u64().unwrap();
    let super_pos = read_f32s(&json, &bin, super_sampler_out);
    assert_eq!(&super_pos[..3], &[12.0, 36.0, -24.0]);
}

#[test]
fn unskinned_offset_node_with_rotation_only_track_emits_rest_translation_channel() {
    let packed_identity: u32 = 1023 | (1023 << 11) | (511 << 22);
    let mut m = SyntheticModel::new("head");
    let mut eyela = SynNode::dummy("eyela", Some(0));
    eyela.position = [1.0, 2.0, 3.0];
    m.add(eyela);

    m.animations.push(SynAnimation {
        name: "pause1".into(),
        length: 1.0,
        transition: 0.0,
        root: "head".into(),
        events: vec![],
        nodes: vec![
            ("head".into(), None, vec![]),
            (
                "eyela".into(),
                Some(0),
                vec![SynController {
                    type_id: 20,
                    column_count: 2,
                    times: vec![0.0],
                    values: vec![f32::from_bits(packed_identity)],
                }],
            ),
        ],
    });

    let (mdl, mdx) = m.build();
    let parsed = Mdl::parse(&mdl, &mdx).unwrap();
    let out = convert_model(&parsed, &ModelOptions::default()).unwrap();
    let (json, bin) = validate(&out.glb);

    let anim = &json["animations"][0];
    let channels = anim["channels"].as_array().unwrap();
    assert_eq!(channels.len(), 2, "rotation and 1-key rest translation");

    let trans_ch = channels
        .iter()
        .find(|c| c["target"]["path"] == "translation")
        .expect("translation channel present");
    let sampler_idx = trans_ch["sampler"].as_u64().unwrap() as usize;
    let sampler = &anim["samplers"][sampler_idx];
    let input = read_f32s(&json, &bin, sampler["input"].as_u64().unwrap());
    assert_eq!(input, [0.0]);
    let output = read_f32s(&json, &bin, sampler["output"].as_u64().unwrap());
    // KotOR [1.0, 2.0, 3.0] -> glTF [1.0, 3.0, -2.0]
    assert_eq!(output, [1.0, 3.0, -2.0]);
}

#[test]
fn head_model_skips_inherited_supermodel_body_ancestor_tracks() {
    let mut head = SyntheticModel::new("pfha01");
    // Ancestor dummy nodes in head model
    let dummy_root = SynNode::dummy("rootdummy", Some(0));
    head.add(dummy_root);
    let torso = SynNode::dummy("torso_g", Some(1));
    head.add(torso);
    let torsoupr = SynNode::dummy("torsoupr_g", Some(2));
    head.add(torsoupr);
    let neck = SynNode::dummy("necklwr_g", Some(3));
    head.add(neck);
    let head_g = SynNode::dummy("head_g", Some(4));
    head.add(head_g);

    let mut super_model = SyntheticModel::new("s_female03");
    let ctl = |times: &[f32], values: &[f32]| SynController {
        type_id: 8,
        column_count: 3,
        times: times.to_vec(),
        values: values.to_vec(),
    };
    super_model.animations.push(SynAnimation {
        name: "pause1".into(),
        length: 2.0,
        transition: 0.1,
        root: "s_female03".into(),
        events: vec![],
        nodes: vec![
            ("s_female03".into(), None, vec![]),
            (
                "rootdummy".into(),
                Some(0),
                vec![ctl(&[0.0], &[0.1, 0.0, 0.0])],
            ),
            (
                "torsoupr_g".into(),
                Some(0),
                vec![ctl(&[0.0], &[0.0, 0.2, 0.0])],
            ),
            (
                "head_g".into(),
                Some(0),
                vec![ctl(&[0.0], &[0.0, 0.0, 0.3])],
            ),
        ],
    });

    let (super_mdl, _) = super_model.build();
    let (_, super_anims) = Mdl::parse_animations(&super_mdl).unwrap();

    let options = ModelOptions {
        supermodel_chain: one_level(super_anims),
        ..Default::default()
    };

    let (head_mdl, head_mdx) = head.build();
    let parsed_head = Mdl::parse(&head_mdl, &head_mdx).unwrap();
    let out = convert_model(&parsed_head, &options).unwrap();
    let (json, _) = validate(&out.glb);

    let anim = &json["animations"][0];
    let channels = anim["channels"].as_array().unwrap();
    // Only head_g track should be exported; rootdummy and torsoupr_g are skipped.
    assert_eq!(channels.len(), 1);
    assert_eq!(
        channels[0]["target"]["node"], 5,
        "targets head_g node (index 5)"
    );
}

#[test]
fn a_head_shaped_creature_keeps_the_root_motion_of_its_own_clips() {
    // A kath hound has `head_g` and no `pelvis_g` or `headhook`, so it looks
    // like a head model; its own death clip lowers `rootdummy` to the ground,
    // and that track must survive (without it, corpses floated).
    let mut hound = SyntheticModel::new("hound");
    let mut root = SynNode::dummy("rootdummy", Some(0));
    root.position = [0.0, 0.0, 0.9];
    let root_index = hound.add(root);
    hound.add(SynNode::dummy("head_g", Some(root_index)));
    hound.animations.push(SynAnimation {
        name: "cdead".into(),
        length: 1.0,
        transition: 0.0,
        root: "hound".into(),
        events: vec![],
        nodes: vec![
            ("hound".into(), None, vec![]),
            (
                "rootdummy".into(),
                Some(0),
                vec![SynController {
                    type_id: 8,
                    column_count: 3,
                    times: vec![0.0],
                    values: vec![0.0, 0.0, -0.7],
                }],
            ),
        ],
    });
    let out = convert(&hound);
    let (json, bin) = validate(&out.glb);
    let anim = &json["animations"][0];
    let channel = anim["channels"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["target"]["node"] == 1 && c["target"]["path"] == "translation")
        .expect("the root's own translation track is kept");
    let sampler = &anim["samplers"][channel["sampler"].as_u64().unwrap() as usize];
    let lowered = read_f32s(&json, &bin, sampler["output"].as_u64().unwrap());
    // Rest 0.9 m plus the clip's -0.7 m, KotOR Z to glTF Y.
    assert!((lowered[1] - 0.2).abs() < 1e-6, "{lowered:?}");
}

#[test]
fn talk_animation_exports_16_reserved_lip_pose_clips_with_correct_components() {
    let mut m = SyntheticModel::new("lip_test");

    // Jaw node: has position-only animation track in talk (index 1)
    let mut jaw = SynNode::dummy("jaw", Some(0));
    jaw.position = [0.0, 0.05, -0.1];
    m.add(jaw);

    // Teeth node: has rotation-only animation track in talk (index 2)
    let teeth = SynNode::dummy("teeth", Some(0));
    m.add(teeth);

    let ctl = |type_id, column_count, times: &[f32], values: &[f32]| SynController {
        type_id,
        column_count,
        times: times.to_vec(),
        values: values.to_vec(),
    };

    let times: Vec<f32> = (0..16).map(|i| (i as f32) * (0.5 / 15.0)).collect();
    let mut pos_vals = Vec::new();
    for i in 0..16 {
        pos_vals.extend_from_slice(&[0.0, 0.0, -0.01 * (i as f32)]);
    }
    let mut rot_vals = Vec::new();
    for _ in 0..16 {
        rot_vals.extend_from_slice(&[0.0, 0.0, 0.0, 1.0]);
    }

    // 0.5s talk animation with 16 authored keys
    m.animations.push(SynAnimation {
        name: "talk".into(),
        length: 0.5,
        transition: 0.0,
        root: "lip_test".into(),
        events: vec![],
        nodes: vec![
            ("lip_test".into(), None, vec![]),
            ("jaw".into(), Some(0), vec![ctl(8, 3, &times, &pos_vals)]),
            ("teeth".into(), Some(0), vec![ctl(20, 4, &times, &rot_vals)]),
        ],
    });

    let out = convert(&m);
    let (json, bin) = validate(&out.glb);

    let anims = json["animations"].as_array().unwrap();
    // 1 original talk + 16 reserved clips = 17 animations exported
    assert_eq!(anims.len(), 17);
    assert_eq!(anims[0]["name"], "talk");

    for s in 0..16 {
        let expected_name = format!("__cotoroid_lip_pose_{s:02}");
        let clip = &anims[1 + s];
        assert_eq!(clip["name"], expected_name);

        let channels = clip["channels"].as_array().unwrap();
        // Exact 2 channels: jaw translation and teeth rotation (no padding!)
        assert_eq!(channels.len(), 2);

        let jaw_ch = channels
            .iter()
            .find(|c| c["target"]["node"] == 1)
            .expect("jaw channel exists");
        assert_eq!(jaw_ch["target"]["path"], "translation");

        let teeth_ch = channels
            .iter()
            .find(|c| c["target"]["node"] == 2)
            .expect("teeth channel exists");
        assert_eq!(teeth_ch["target"]["path"], "rotation");

        // Verify time keys: exactly two identical keys at 0.0 and 1/60s
        let jaw_sampler_idx = jaw_ch["sampler"].as_u64().unwrap() as usize;
        let jaw_sampler = &clip["samplers"][jaw_sampler_idx];
        assert_eq!(jaw_sampler["interpolation"], "LINEAR");

        let time_accessor_idx = jaw_sampler["input"].as_u64().unwrap();
        let time_keys = read_f32s(&json, &bin, time_accessor_idx);
        assert_eq!(time_keys.len(), 2);
        assert!((time_keys[0] - 0.0).abs() < 1e-6);
        assert!((time_keys[1] - 1.0 / 60.0).abs() < 1e-6);

        // Source time is 0.5*(s+1)/16; the jaw reaches -0.15 at time 0.5.
        // Preserve the rest offset and map KotOR Z to glTF Y.
        let pos_accessor_idx = jaw_sampler["output"].as_u64().unwrap();
        let pos_keys = read_f32s(&json, &bin, pos_accessor_idx);
        assert_eq!(pos_keys.len(), 6); // 2 keys of VEC3
        let expected_z_kotor = -0.1 - 0.15 * ((s + 1) as f32 / 16.0);
        assert!((pos_keys[0] - 0.0).abs() < 1e-4);
        assert!((pos_keys[1] - expected_z_kotor).abs() < 1e-4);
        assert!((pos_keys[2] - (-0.05)).abs() < 1e-4);
        // Second key is identical
        assert_eq!(pos_keys[0..3], pos_keys[3..6]);
    }
}

#[test]
fn reserved_animation_name_collision_is_conversion_error() {
    let mut m = SyntheticModel::new("collision_test");
    let root = SynNode::dummy("root", None);
    m.add(root);

    m.animations.push(SynAnimation {
        name: "__cotoroid_lip_pose_03".into(),
        length: 1.0,
        transition: 0.0,
        root: "root".into(),
        events: vec![],
        nodes: vec![("root".into(), None, vec![])],
    });

    let (mdl, mdx) = m.build();
    let parsed = Mdl::parse(&mdl, &mdx).unwrap();
    let err = convert_model(&parsed, &ModelOptions::default()).unwrap_err();
    assert!(
        matches!(&err, AssetError::ReservedAnimationName(name) if name == "__cotoroid_lip_pose_03"),
        "expected ReservedAnimationName, got: {err}"
    );
}

#[test]
fn supermodel_talk_animation_inheritance_and_own_talk_precedence() {
    let ctl = |type_id, column_count, times: &[f32], values: &[f32]| SynController {
        type_id,
        column_count,
        times: times.to_vec(),
        values: values.to_vec(),
    };

    let times_super: Vec<f32> = (0..16).map(|i| (i as f32) * (1.0 / 15.0)).collect();
    let mut pos_super = Vec::new();
    for i in 0..16 {
        pos_super.extend_from_slice(&[0.0, 0.0, -0.0625 * (i as f32)]);
    }

    // Supermodel defines talk rooted at shared ancestor "head_g"
    let mut super_model = SyntheticModel::new("super_head");
    super_model.add(SynNode::dummy("head_g", Some(0)));
    super_model.add(SynNode::dummy("jaw", Some(1)));
    super_model.animations.push(SynAnimation {
        name: "talk".into(),
        length: 1.0,
        transition: 0.0,
        root: "head_g".into(),
        events: vec![],
        nodes: vec![
            ("head_g".into(), None, vec![]),
            (
                "jaw".into(),
                Some(0),
                vec![ctl(8, 3, &times_super, &pos_super)],
            ),
        ],
    });
    let (super_mdl, _) = super_model.build();
    let (_, super_anims) = Mdl::parse_animations(&super_mdl).unwrap();

    // Child with scale 0.5 inherits supermodel talk
    let mut child = SyntheticModel::new("child_head");
    child.animation_scale = 0.5;
    child.add(SynNode::dummy("head_g", Some(0)));
    child.add(SynNode::dummy("jaw", Some(1)));

    let (child_mdl, child_mdx) = child.build();
    let parsed_child = Mdl::parse(&child_mdl, &child_mdx).unwrap();

    let options = ModelOptions {
        supermodel_chain: one_level(super_anims.clone()),
        ..Default::default()
    };
    let out = convert_model(&parsed_child, &options).unwrap();
    let (json, bin) = validate(&out.glb);
    let anims = json["animations"].as_array().unwrap();
    // 1 inherited talk + 16 poses
    assert_eq!(anims.len(), 17);

    // Shape 8 samples 9/16 of the clip. The final offset is -0.9375,
    // scaled by the child's inherited animation scale of 0.5.
    let clip = &anims[1 + 8];
    assert_eq!(clip["name"], "__cotoroid_lip_pose_08");
    let sampler_idx = clip["channels"][0]["sampler"].as_u64().unwrap() as usize;
    let pos_keys = read_f32s(
        &json,
        &bin,
        clip["samplers"][sampler_idx]["output"].as_u64().unwrap(),
    );
    // KotOR Z maps to glTF Y after temporal sampling and inherited scaling.
    assert!((pos_keys[1] - (-0.9375 * 9.0 / 16.0 * 0.5)).abs() < 1e-4);

    let times_own: Vec<f32> = (0..16).map(|i| (i as f32) * (0.5 / 15.0)).collect();
    let mut pos_own = Vec::new();
    for i in 0..16 {
        pos_own.extend_from_slice(&[0.0, 0.0, -0.00625 * (i as f32)]);
    }

    // Now child also has its own talk: child's talk must take precedence (scale 1.0, length 0.5)
    let mut child_own = SyntheticModel::new("child_head_own");
    child_own.animation_scale = 0.5;
    child_own.add(SynNode::dummy("head_g", Some(0)));
    child_own.add(SynNode::dummy("jaw", Some(1)));
    child_own.animations.push(SynAnimation {
        name: "talk".into(),
        length: 0.5,
        transition: 0.0,
        root: "head_g".into(),
        events: vec![],
        nodes: vec![
            ("head_g".into(), None, vec![]),
            ("jaw".into(), Some(0), vec![ctl(8, 3, &times_own, &pos_own)]),
        ],
    });
    let (child_own_mdl, child_own_mdx) = child_own.build();
    let parsed_child_own = Mdl::parse(&child_own_mdl, &child_own_mdx).unwrap();
    let out_own = convert_model(&parsed_child_own, &options).unwrap();
    let (json_own, bin_own) = validate(&out_own.glb);
    let anims_own = json_own["animations"].as_array().unwrap();
    // 1 own talk + 16 poses (supermodel talk shadowed)
    assert_eq!(anims_own.len(), 17);
    let clip_own = &anims_own[1 + 8]; // s=8, sample 9/16 of own clip, scale 1.0.
    let sampler_idx_own = clip_own["channels"][0]["sampler"].as_u64().unwrap() as usize;
    let pos_keys_own = read_f32s(
        &json_own,
        &bin_own,
        clip_own["samplers"][sampler_idx_own]["output"]
            .as_u64()
            .unwrap(),
    );
    assert!((pos_keys_own[1] - (-0.09375 * 9.0 / 16.0)).abs() < 1e-4);
}

// ---- Temporal lip pose tests -------------------------------

fn kotor_pos_to_gltf_expected(rest: [f32; 3], delta: [f32; 3], scale: f32) -> [f32; 3] {
    let kx = rest[0] + delta[0] * scale;
    let ky = rest[1] + delta[1] * scale;
    let kz = rest[2] + delta[2] * scale;
    [kx, kz, -ky]
}

fn controller_rot_to_gltf_expected(row: [f32; 4]) -> [f32; 4] {
    let [x, y, z, w] = row.map(f64::from);
    let len = (x * x + y * y + z * z + w * w).sqrt();
    let (x, y, z, w) = if len > 0.0 {
        (x / len, y / len, z / len, w / len)
    } else {
        (0.0, 0.0, 0.0, 1.0)
    };
    [x as f32, z as f32, (-y) as f32, w as f32]
}

fn quat_abs_dot(q1: [f32; 4], q2: [f32; 4]) -> f32 {
    (q1[0] * q2[0] + q1[1] * q2[1] + q1[2] * q2[2] + q1[3] * q2[3]).abs()
}

fn temporal_talk_fixture(
    length: f32,
    pos_times: &[f32],
    pos_values: &[f32],
    rot_times: &[f32],
    rot_values: &[f32],
) -> SyntheticModel {
    let mut model = SyntheticModel::new("temporal_talk");
    let mut mouth = SynNode::dummy("mouth", Some(0));
    mouth.position = [0.5, 1.0, -0.2];
    model.add(mouth);
    let mut controllers = vec![SynController {
        type_id: 8,
        column_count: 3,
        times: pos_times.to_vec(),
        values: pos_values.to_vec(),
    }];
    if !rot_times.is_empty() {
        controllers.push(SynController {
            type_id: 20,
            column_count: 4,
            times: rot_times.to_vec(),
            values: rot_values.to_vec(),
        });
    }
    model.animations.push(SynAnimation {
        name: "talk".into(),
        length,
        transition: 0.0,
        root: "temporal_talk".into(),
        events: vec![],
        nodes: vec![
            ("temporal_talk".into(), None, vec![]),
            ("mouth".into(), Some(0), controllers),
        ],
    });
    model
}

fn reserved_components(model: &SyntheticModel, shape: usize, path: &str) -> Vec<f32> {
    let (json, bin) = validate(&convert(model).glb);
    let name = format!("__cotoroid_lip_pose_{shape:02}");
    let clip = json["animations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|clip| clip["name"] == name)
        .unwrap();
    let channel = clip["channels"]
        .as_array()
        .unwrap()
        .iter()
        .find(|ch| ch["target"]["path"] == path)
        .unwrap();
    let sampler = &clip["samplers"][channel["sampler"].as_u64().unwrap() as usize];
    read_f32s(&json, &bin, sampler["output"].as_u64().unwrap())
}

#[test]
#[allow(clippy::disallowed_methods)] // Independent synthetic angle oracle.
fn temporal_lip_poses_all_16_positions_and_shortest_arc_rotations() {
    // Nonunit and opposite-sign endpoint quaternions describe 0 and 90 degrees.
    let half_pi = std::f32::consts::FRAC_PI_2;
    let end = half_pi / 2.0;
    let model = temporal_talk_fixture(
        0.5,
        &[0.0, 0.5],
        &[0.0, 0.0, 0.0, 1.0, 2.0, -3.0],
        &[0.0, 0.5],
        &[
            0.0,
            0.0,
            0.0,
            2.0,
            0.0,
            0.0,
            -3.0 * end.sin(),
            -3.0 * end.cos(),
        ],
    );
    for shape in 0..16 {
        let fraction = (shape + 1) as f32 / 16.0;
        let actual = reserved_components(&model, shape, "translation");
        let expected = kotor_pos_to_gltf_expected(
            [0.5, 1.0, -0.2],
            [fraction, 2.0 * fraction, -3.0 * fraction],
            1.0,
        );
        for i in 0..3 {
            assert!(
                (actual[i] - expected[i]).abs() < 1e-6,
                "shape {shape} axis {i}"
            );
        }
        assert_eq!(actual[..3], actual[3..]);
        let actual = reserved_components(&model, shape, "rotation");
        let half_angle = end * fraction;
        let expected =
            controller_rot_to_gltf_expected([0.0, 0.0, half_angle.sin(), half_angle.cos()]);
        assert!(
            1.0 - quat_abs_dot(actual[..4].try_into().unwrap(), expected) < 1e-6,
            "shape {shape}"
        );
        assert_eq!(actual[..4], actual[4..]);
    }
}

#[test]
fn temporal_lip_poses_use_nonuniform_times_and_declared_length() {
    // The interval slopes are 8 then 0 then 16, so row-index selection and
    // uniform key spacing both produce clearly different answers.
    let times = [0.0, 0.125, 0.75, 1.0];
    let values = [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 5.0, 0.0, 0.0];
    let model = temporal_talk_fixture(1.0, &times, &values, &[], &[]);
    for shape in 0..16 {
        let time = (shape + 1) as f32 / 16.0;
        let offset = if time <= 0.125 {
            8.0 * time
        } else if time <= 0.75 {
            1.0
        } else {
            1.0 + 16.0 * (time - 0.75)
        };
        let actual = reserved_components(&model, shape, "translation");
        assert!((actual[0] - (0.5 + offset)).abs() < 1e-6, "shape {shape}");
    }
    let shorter = temporal_talk_fixture(0.5, &times, &values, &[], &[]);
    assert_eq!(reserved_components(&shorter, 15, "translation")[0], 1.5);
    assert_eq!(reserved_components(&model, 15, "translation")[0], 5.5);
}

#[test]
#[allow(clippy::disallowed_methods)] // Independent synthetic angle oracle.
fn temporal_lip_poses_sparse_channels_bracket_independently_and_hold_endpoints() {
    // Position and rotation have different key counts and ranges. Short tracks
    // sample by time; they never fall back to row zero for higher shape codes.
    let pos_times: Vec<f32> = (0..11).map(|i| i as f32 / 10.0).collect();
    let pos_values: Vec<f32> = pos_times.iter().flat_map(|t| [2.0 * t, 0.0, 0.0]).collect();
    let rot_times = [0.25, 0.5, 0.75];
    let rot_values: Vec<f32> = rot_times
        .iter()
        .flat_map(|t| [0.0, 0.0, (t * 0.5_f32).sin(), (t * 0.5_f32).cos()])
        .collect();
    let model = temporal_talk_fixture(1.0, &pos_times, &pos_values, &rot_times, &rot_values);
    for shape in 0..16 {
        let time = (shape + 1) as f32 / 16.0;
        assert!(
            (reserved_components(&model, shape, "translation")[0] - (0.5 + 2.0 * time)).abs()
                < 1e-6
        );
        let held_time = time.clamp(0.25, 0.75);
        let expected = controller_rot_to_gltf_expected([
            0.0,
            0.0,
            (held_time * 0.5).sin(),
            (held_time * 0.5).cos(),
        ]);
        let actual = reserved_components(&model, shape, "rotation");
        assert!(1.0 - quat_abs_dot(actual[..4].try_into().unwrap(), expected) < 1e-6);
    }
    let single =
        temporal_talk_fixture(1.0, &[0.4], &[4.0, 0.0, 0.0], &[0.4], &[0.0, 0.0, 0.0, 1.0]);
    for shape in 0..16 {
        assert_eq!(reserved_components(&single, shape, "translation")[0], 4.5);
        assert_eq!(
            reserved_components(&single, shape, "rotation")[..4],
            [0.0, 0.0, 0.0, 1.0]
        );
    }
}

#[test]
fn temporal_lip_endpoint_poses_are_not_a_blended_talk_time() {
    // An artificial nonlinear channel distinguishes endpoint-pose blending
    // from evaluating one interpolated talk time.
    let model = temporal_talk_fixture(
        1.0,
        &[0.0625, 0.5, 1.0],
        &[0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 100.0, 0.0, 0.0],
        &[],
        &[],
    );
    let left = reserved_components(&model, 0, "translation")[0] - 0.5;
    let right = reserved_components(&model, 15, "translation")[0] - 0.5;
    assert_eq!(0.5 * left + 0.5 * right, 50.0);
    // Blended talk time is .53125, whose channel value would be 6.25.
    assert_ne!(0.5 * left + 0.5 * right, 6.25);
}
#[test]
fn temporal_lip_poses_component_ownership_and_invalid_channels() {
    let ctl = |type_id, column_count, times: &[f32], values: &[f32]| SynController {
        type_id,
        column_count,
        times: times.to_vec(),
        values: values.to_vec(),
    };

    let mut m = SyntheticModel::new("ownership_and_invalid");
    m.add(SynNode::dummy("pos_only", Some(0)));
    m.add(SynNode::dummy("rot_only", Some(0)));
    m.add(SynNode::dummy("outside_root", Some(0)));

    let times = [0.0, 0.5];
    let pos_vals = [0.0, 0.0, 0.0, 0.1, 0.1, 0.1];
    let rot_vals = [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];

    m.animations.push(SynAnimation {
        name: "talk".into(),
        length: 1.0,
        transition: 0.0,
        root: "pos_only".into(), // Only pos_only is inside root; rot_only (sibling under model root), outside_root, and non_existent are excluded
        events: vec![],
        nodes: vec![
            ("ownership_and_invalid".into(), None, vec![]),
            (
                "pos_only".into(),
                Some(0),
                vec![ctl(8, 3, &times, &pos_vals)],
            ),
            (
                "rot_only".into(),
                Some(0),
                vec![ctl(20, 4, &times, &rot_vals)],
            ),
            (
                "outside_root".into(),
                Some(0),
                vec![ctl(8, 3, &times, &pos_vals)],
            ),
            (
                "non_existent".into(),
                None,
                vec![ctl(8, 3, &times, &pos_vals)],
            ),
        ],
    });

    let (json, _) = validate(&convert(&m).glb);
    let anims = json["animations"].as_array().unwrap();

    for s in 0..16 {
        let clip_name = format!("__cotoroid_lip_pose_{s:02}");
        let clip = anims.iter().find(|a| a["name"] == clip_name).unwrap();
        let channels = clip["channels"].as_array().unwrap();

        // Exactly 1 channel: pos_only translation!
        // rot_only (outside anim_root pos_only), outside_root, and non_existent are excluded!
        assert_eq!(channels.len(), 1);
        assert_eq!(channels[0]["target"]["node"], 1);
        assert_eq!(channels[0]["target"]["path"], "translation");
    }
}

#[test]
fn temporal_lip_poses_stunt_precedence_and_repeatability() {
    let ctl = |type_id, column_count, times: &[f32], values: &[f32]| SynController {
        type_id,
        column_count,
        times: times.to_vec(),
        values: values.to_vec(),
    };

    let mut m = SyntheticModel::new("stunt_test");
    m.add(SynNode::dummy("head", Some(0)));

    let times = [0.0, 0.5];
    let own_pos = [0.0, 0.0, 0.0, 0.0, 0.0, 0.1];
    let stunt_pos = [0.0, 0.0, 0.0, 0.0, 0.0, 0.9];

    m.animations.push(SynAnimation {
        name: "talk".into(),
        length: 1.0,
        transition: 0.0,
        root: "head".into(),
        events: vec![],
        nodes: vec![
            ("stunt_test".into(), None, vec![]),
            ("head".into(), Some(0), vec![ctl(8, 3, &times, &own_pos)]),
        ],
    });

    // Stunt talk overrides own talk
    let mut stunt_m = SyntheticModel::new("stunt_anim_container");
    stunt_m.add(SynNode::dummy("head", Some(0)));
    stunt_m.animations.push(SynAnimation {
        name: "talk".into(),
        length: 1.0,
        transition: 0.0,
        root: "head".into(),
        events: vec![],
        nodes: vec![
            ("stunt_anim_container".into(), None, vec![]),
            ("head".into(), Some(0), vec![ctl(8, 3, &times, &stunt_pos)]),
        ],
    });

    let (stunt_mdl, _) = stunt_m.build();
    let (_, stunt_anims) = Mdl::parse_animations(&stunt_mdl).unwrap();

    let (mdl, mdx) = m.build();
    let parsed = Mdl::parse(&mdl, &mdx).unwrap();

    let options = ModelOptions {
        stunt_animations: stunt_anims,
        ..Default::default()
    };

    // Stunt talk shadows own talk
    let out1 = convert_model(&parsed, &options).unwrap();
    let out2 = convert_model(&parsed, &options).unwrap();

    // Repeatability: identical bytes
    assert_eq!(out1.glb, out2.glb);

    let (json, bin) = validate(&out1.glb);
    let anims = json["animations"].as_array().unwrap();
    let clip1 = anims
        .iter()
        .find(|a| a["name"] == "__cotoroid_lip_pose_01")
        .unwrap();
    let s_idx = clip1["channels"][0]["sampler"].as_u64().unwrap() as usize;
    let pos_out = read_f32s(
        &json,
        &bin,
        clip1["samplers"][s_idx]["output"].as_u64().unwrap(),
    );

    // Shape 1 samples t=.125: one quarter of the stunt track's .5s span.
    assert!((pos_out[1] - 0.225).abs() <= 1e-6);
}

// ---- converter version 11: keyed emitter controllers (ADR-0004 section 15) ----

fn emitter_ctl(type_id: u32, column_count: u8, times: &[f32], values: &[f32]) -> SynController {
    SynController {
        type_id,
        column_count,
        times: times.to_vec(),
        values: values.to_vec(),
    }
}

/// A model with a `panel` dummy (node 1) and a `glow` emitter (node 2).
fn emitter_model() -> SyntheticModel {
    let mut m = SyntheticModel::new("lamp");
    let mut panel = SynNode::dummy("Panel", Some(0));
    panel.position = [1.0, 0.0, 0.0];
    m.add(panel);
    let mut glow = SynNode::dummy("Glow", Some(0));
    glow.kind = SynKind::Emitter;
    glow.position = [0.0, 2.0, 3.0];
    m.add(glow);
    m
}

#[test]
fn animations_export_keyed_emitter_controllers_in_the_clips_extras() {
    let mut m = emitter_model();
    m.animations.push(SynAnimation {
        name: "On2Off".into(),
        length: 1.0,
        transition: 0.0,
        root: "lamp".into(),
        events: vec![],
        nodes: vec![
            ("lamp".into(), None, vec![]),
            (
                "panel".into(),
                Some(0),
                vec![
                    emitter_ctl(8, 3, &[0.0, 1.0], &[0.0, 0.0, 0.0, 0.0, 0.0, 1.0]),
                    // Not an emitter: a keyed alpha on a non-emitter node is
                    // not exported.
                    emitter_ctl(132, 1, &[0.0, 1.0], &[1.0, 0.0]),
                ],
            ),
            (
                "glow".into(),
                Some(0),
                vec![
                    // birthrate: on, then off.
                    emitter_ctl(88, 1, &[0.0, 0.5], &[1.0, 0.0]),
                    // alphastart, one key.
                    emitter_ctl(84, 1, &[0.0], &[0.25]),
                    // colorstart: three columns.
                    emitter_ctl(392, 3, &[0.0, 1.0], &[1.0, 0.5, 0.25, 0.0, 0.0, 1.0]),
                    // colormid as Bezier rows: (value, in, out) per column
                    // group; only the value is kept.
                    emitter_ctl(
                        284,
                        3 | 0x10,
                        &[0.0, 1.0],
                        &[
                            0.1, 0.2, 0.3, 9.0, 9.0, 9.0, 8.0, 8.0, 8.0, //
                            0.4, 0.5, 0.6, 7.0, 7.0, 7.0, 6.0, 6.0, 6.0,
                        ],
                    ),
                    // An id the reader has no name for: dropped and counted.
                    emitter_ctl(9999, 1, &[0.0], &[1.0]),
                    // Times that do not increase: dropped and counted.
                    emitter_ctl(144, 1, &[1.0, 0.5], &[1.0, 2.0]),
                ],
            ),
        ],
    });
    let out = convert(&m);
    assert_eq!(out.report.emitter_tracks, 4);
    assert_eq!(out.report.emitter_tracks_dropped, 2);
    assert_eq!(out.report.animations_exported, 1);
    let (json, bin) = validate(&out.glb);
    let anim = &json["animations"][0];
    // The panel's position track is still a channel.
    assert_eq!(anim["channels"].as_array().unwrap().len(), 1);
    let tracks = anim["extras"]["kotor"]["emitter_tracks"]
        .as_array()
        .unwrap();
    assert_eq!(tracks.len(), 4);
    let track = |name: &str| tracks.iter().find(|t| t["controller"] == name).unwrap();
    for t in tracks {
        // The glTF node index is the MDL node index; the name is lowercase.
        assert_eq!(t["node"], 2);
        assert_eq!(t["name"], "glow");
    }
    let b = track("birthrate");
    assert_eq!(b["columns"], 1);
    assert_eq!(b["times"], serde_json::json!([0.0, 0.5]));
    assert_eq!(b["values"], serde_json::json!([1.0, 0.0]));
    let a = track("alphastart");
    assert_eq!(a["times"], serde_json::json!([0.0]));
    assert_eq!(a["values"], serde_json::json!([0.25]));
    let c = track("colorstart");
    assert_eq!(c["columns"], 3);
    assert_eq!(
        c["values"],
        serde_json::json!([1.0, 0.5, 0.25, 0.0, 0.0, 1.0])
    );
    let mid = track("colormid");
    assert_eq!(mid["columns"], 3);
    let mid_values: Vec<f64> = mid["values"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect();
    assert_eq!(mid_values.len(), 6);
    for (got, want) in mid_values.iter().zip([0.1, 0.2, 0.3, 0.4, 0.5, 0.6]) {
        assert!((got - want).abs() < 1e-6, "{got} != {want}");
    }
    // The position channel of the panel carries the panel's own keys.
    let pos = &anim["channels"][0];
    assert_eq!(pos["target"]["node"], 1);
    assert_eq!(pos["target"]["path"], "translation");
    let sampler = &anim["samplers"][pos["sampler"].as_u64().unwrap() as usize];
    assert_eq!(
        read_f32s(&json, &bin, sampler["input"].as_u64().unwrap()),
        [0.0, 1.0]
    );
}

#[test]
fn a_clip_that_only_switches_an_emitter_is_exported_with_a_rest_channel() {
    let mut m = emitter_model();
    for (name, value) in [("off", 0.0_f32), ("on", 1.0)] {
        m.animations.push(SynAnimation {
            name: name.into(),
            length: 0.5,
            transition: 0.0,
            root: "lamp".into(),
            events: vec![],
            nodes: vec![
                ("lamp".into(), None, vec![]),
                (
                    "glow".into(),
                    Some(0),
                    vec![emitter_ctl(88, 1, &[0.0, 0.03], &[value, value])],
                ),
            ],
        });
    }
    let out = convert(&m);
    assert_eq!(out.report.animations, 2);
    assert_eq!(out.report.animations_exported, 2);
    assert_eq!(out.report.animation_channels, 2);
    let (json, bin) = validate(&out.glb);
    let anims = json["animations"].as_array().unwrap();
    assert_eq!(anims.len(), 2);
    for (anim, value) in anims.iter().zip([0.0, 1.0]) {
        let channels = anim["channels"].as_array().unwrap();
        assert_eq!(channels.len(), 1);
        assert_eq!(channels[0]["target"]["node"], 2);
        assert_eq!(channels[0]["target"]["path"], "translation");
        let sampler = &anim["samplers"][channels[0]["sampler"].as_u64().unwrap() as usize];
        assert_eq!(
            read_f32s(&json, &bin, sampler["input"].as_u64().unwrap()),
            [0.0]
        );
        // KotOR [0, 2, 3] -> glTF [0, 3, -2].
        assert_eq!(
            read_f32s(&json, &bin, sampler["output"].as_u64().unwrap()),
            [0.0, 3.0, -2.0]
        );
        let t = &anim["extras"]["kotor"]["emitter_tracks"][0];
        assert_eq!(t["controller"], "birthrate");
        assert_eq!(t["values"], serde_json::json!([value, value]));
        assert_eq!(anim["extras"]["kotor"]["length"], 0.5);
    }
}

#[test]
fn a_clip_without_emitter_controllers_has_no_emitter_tracks_key() {
    let mut m = emitter_model();
    m.animations.push(SynAnimation {
        name: "slide".into(),
        length: 1.0,
        transition: 0.0,
        root: "lamp".into(),
        events: vec![],
        nodes: vec![
            ("lamp".into(), None, vec![]),
            (
                "panel".into(),
                Some(0),
                vec![emitter_ctl(
                    8,
                    3,
                    &[0.0, 1.0],
                    &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0],
                )],
            ),
            // The emitter is animated, but only by its position.
            (
                "glow".into(),
                Some(0),
                vec![emitter_ctl(
                    8,
                    3,
                    &[0.0, 1.0],
                    &[0.0, 0.0, 0.0, 0.0, 1.0, 0.0],
                )],
            ),
        ],
    });
    let out = convert(&m);
    assert_eq!(out.report.emitter_tracks, 0);
    assert_eq!(out.report.emitter_tracks_dropped, 0);
    let (json, _) = validate(&out.glb);
    assert!(
        json["animations"][0]["extras"]["kotor"]
            .get("emitter_tracks")
            .is_none()
    );
}

#[test]
fn emitter_controllers_of_inherited_clips_follow_the_child_nodes_by_name() {
    // The supermodel's clip keys an emitter the child has; a node the child
    // lacks is dropped without a count.
    let mut sup = SyntheticModel::new("base");
    sup.add(SynNode::dummy("glow", Some(0)));
    sup.animations.push(SynAnimation {
        name: "pulse".into(),
        length: 1.0,
        transition: 0.0,
        root: "base".into(),
        events: vec![],
        nodes: vec![
            ("base".into(), None, vec![]),
            (
                "glow".into(),
                Some(0),
                vec![emitter_ctl(88, 1, &[0.0, 1.0], &[2.0, 0.0])],
            ),
            (
                "elsewhere".into(),
                Some(0),
                vec![emitter_ctl(88, 1, &[0.0, 1.0], &[2.0, 0.0])],
            ),
        ],
    });
    let (sup_mdl, sup_mdx) = sup.build();
    let sup_parsed = Mdl::parse(&sup_mdl, &sup_mdx).unwrap();
    let mut child = SyntheticModel::new("lamp");
    let mut glow = SynNode::dummy("Glow", Some(0));
    glow.kind = SynKind::Emitter;
    child.add(glow);
    let (mdl, mdx) = child.build();
    let parsed = Mdl::parse(&mdl, &mdx).unwrap();
    let options = ModelOptions {
        supermodel_chain: one_level(sup_parsed.animations.clone()),
        ..ModelOptions::default()
    };
    let out = convert_model(&parsed, &options).unwrap();
    assert_eq!(out.report.emitter_tracks, 1);
    let (json, _) = validate(&out.glb);
    let t = &json["animations"][0]["extras"]["kotor"]["emitter_tracks"][0];
    assert_eq!(
        (t["node"].as_u64(), t["name"].as_str()),
        (Some(1), Some("glow"))
    );
    assert_eq!(t["values"], serde_json::json!([2.0, 0.0]));
}

// ---- lightsaber blades (converter version 12) -------------------------------

/// A 176-vertex saber payload whose position x holds the stored index, so the
/// remap can be read back from the converted positions.
fn saber_mesh() -> SynMesh {
    SynMesh {
        positions: (0..176u16).map(|i| [f32::from(i), 0.0, 0.0]).collect(),
        normals: Some((0..176u16).map(|i| [0.0, 0.0, f32::from(i)]).collect()),
        uv1: Some((0..176u16).map(|i| [f32::from(i) / 176.0, 0.5]).collect()),
        uv2: None,
        faces: Vec::new(),
        bitmap: "Blade_Glow".into(),
        lightmap: String::new(),
        render: true,
    }
}

fn saber_model() -> SyntheticModel {
    let mut m = SyntheticModel::new("w_saber");
    let mut hilt = SynNode::dummy("hilt", Some(0));
    hilt.kind = SynKind::TriMesh(asymmetric_mesh());
    m.add(hilt);
    let mut blade = SynNode::dummy("saber1", Some(0));
    blade.position = [0.0, 0.0, 0.25];
    blade.kind = SynKind::Saber(saber_mesh());
    m.add(blade);
    let ctl = |type_id, column_count, times: &[f32], values: &[f32]| SynController {
        type_id,
        column_count,
        times: times.to_vec(),
        values: values.to_vec(),
    };
    m.animations.push(SynAnimation {
        name: "powerup".into(),
        length: 0.8,
        transition: 0.0,
        root: "w_saber".into(),
        events: vec![],
        nodes: vec![
            ("w_saber".into(), None, vec![]),
            (
                "saber1".into(),
                Some(0),
                vec![ctl(36, 1, &[0.0, 0.8], &[0.0, 1.0])],
            ),
        ],
    });
    m
}

#[test]
fn a_saber_node_becomes_a_mesh_with_synthesised_faces_and_remapped_vertices() {
    let out = convert(&saber_model());
    let r = &out.report;
    assert_eq!(r.saber_nodes_exported, 1);
    assert_eq!(r.saber_nodes_skipped, 0);
    assert_eq!(r.meshes, 2, "the hilt and the blade");
    assert_eq!(r.triangles, 2 + 252);
    let (json, bin) = validate(&out.glb);
    let nodes = json["nodes"].as_array().unwrap();
    let blade = nodes.iter().find(|n| n["name"] == "saber1").unwrap();
    // The node keeps its name and its rest transform (KotOR z 0.25 is glTF y).
    assert_eq!(blade["translation"], serde_json::json!([0.0, 0.25, 0.0]));
    let mesh = &json["meshes"][blade["mesh"].as_u64().unwrap() as usize];
    let prim = &mesh["primitives"][0];
    let acc = |name: &str| prim["attributes"][name].as_u64().unwrap();
    let pos = read_f32s(&json, &bin, acc("POSITION"));
    assert_eq!(pos.len(), 176 * 3);
    // glTF x is KotOR x, which holds the stored index.
    let x = |i: usize| pos[3 * i];
    assert_eq!([x(0), x(79), x(80), x(87)], [8.0, 87.0, 0.0, 7.0]);
    assert_eq!([x(88), x(167), x(168), x(175)], [96.0, 175.0, 88.0, 95.0]);
    let uv = read_f32s(&json, &bin, acc("TEXCOORD_0"));
    assert_eq!(uv.len(), 176 * 2);
    assert!(
        (uv[2 * 80] - 0.0).abs() < 1e-6,
        "the uvs move with the vertex"
    );
    assert!(prim["attributes"].get("TEXCOORD_1").is_none());
    let idx = read_u16s(&json, &bin, prim["indices"].as_u64().unwrap());
    assert_eq!(idx.len(), 252 * 3);
    assert_eq!(&idx[..6], [4, 5, 0, 5, 1, 0]);
    assert_eq!(&idx[21 * 6 * 3..21 * 6 * 3 + 3], [88, 93, 92]);
    assert!(idx.iter().all(|&i| i < 176));
    assert_eq!(
        out.textures.iter().cloned().collect::<Vec<_>>(),
        ["blade_glow", "lm_01", "wall_a"]
    );
}

#[test]
fn a_saber_material_is_marked_additive_like_a_glow_plane() {
    use cotoroid_assets::texture::{Blending, TextureTraits};
    let (mdl, mdx) = saber_model().build();
    let parsed = Mdl::parse(&mdl, &mdx).unwrap();
    let mut options = ModelOptions::default();
    options.textures.insert(
        "blade_glow".into(),
        TextureTraits {
            alpha_channel: true,
            blending: Blending::Additive,
            ..TextureTraits::default()
        },
    );
    let out = convert_model(&parsed, &options).unwrap();
    let (json, _) = validate(&out.glb);
    let m = material_of(&json, "saber1").unwrap();
    assert_eq!(m["extras"]["kotor"]["blending"], "additive");
    assert_eq!(m["extras"]["kotor"]["bitmap"], "blade_glow");
    assert_eq!(m["alphaMode"], "BLEND");
    assert!(m["pbrMetallicRoughness"]["baseColorTexture"].is_object());
}

#[test]
fn the_powerup_scale_track_is_bound_to_the_saber_node() {
    let out = convert(&saber_model());
    let (json, bin) = validate(&out.glb);
    let nodes = json["nodes"].as_array().unwrap();
    let blade = nodes.iter().position(|n| n["name"] == "saber1").unwrap();
    assert!(nodes[blade].get("mesh").is_some());
    let anim = json["animations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["name"] == "powerup")
        .unwrap();
    let ch = anim["channels"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["target"]["path"] == "scale")
        .unwrap();
    assert_eq!(ch["target"]["node"], blade);
    let s = &anim["samplers"][ch["sampler"].as_u64().unwrap() as usize];
    assert_eq!(
        read_f32s(&json, &bin, s["input"].as_u64().unwrap()),
        [0.0, 0.8]
    );
    assert_eq!(
        read_f32s(&json, &bin, s["output"].as_u64().unwrap()),
        [0.0, 0.0, 0.0, 1.0, 1.0, 1.0]
    );
}

#[test]
fn a_malformed_or_hidden_saber_is_a_counted_skip_not_a_panic() {
    // 175 vertices: not a blade.
    let mut m = saber_model();
    if let SynKind::Saber(mesh) = &mut m.nodes[2].kind {
        mesh.positions.pop();
        mesh.normals.as_mut().unwrap().pop();
        mesh.uv1.as_mut().unwrap().pop();
    }
    let out = convert(&m);
    assert_eq!(out.report.saber_nodes_exported, 0);
    assert_eq!(out.report.saber_nodes_skipped, 1);
    let (json, _) = validate(&out.glb);
    let blade = json["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["name"] == "saber1")
        .unwrap();
    assert!(blade.get("mesh").is_none());
    // A non-finite coordinate.
    let mut m = saber_model();
    if let SynKind::Saber(mesh) = &mut m.nodes[2].kind {
        mesh.positions[7][1] = f32::NAN;
    }
    assert_eq!(convert(&m).report.saber_nodes_skipped, 1);
    // A blade with its render flag off is not drawn either.
    let (mdl, mdx) = saber_model().build();
    let mut parsed = Mdl::parse(&mdl, &mdx).unwrap();
    parsed.nodes[2].mesh.as_mut().unwrap().render = false;
    let out = convert_model(&parsed, &ModelOptions::default()).unwrap();
    assert_eq!(out.report.saber_nodes_exported, 0);
    assert_eq!(out.report.saber_nodes_skipped, 1);
}

#[test]
fn a_report_written_before_converter_version_12_still_reads() {
    let report = convert(&saber_model()).report;
    let mut json = serde_json::to_value(&report).unwrap();
    json.as_object_mut().unwrap().remove("saber_nodes_exported");
    let old: cotoroid_assets::model::ModelReport = serde_json::from_value(json).unwrap();
    assert_eq!(old.saber_nodes_exported, 0);
    assert_eq!(old.meshes, report.meshes);
}

// ---- light values (converter version 13) ------------------------------------

/// A model with one `lamp` light (node 1) that has the given controllers.
fn light_model(controllers: Vec<SynController>) -> SyntheticModel {
    let mut m = SyntheticModel::new("lit");
    let mut lamp = SynNode::dummy("Lamp", Some(0));
    lamp.kind = SynKind::Light;
    lamp.controllers = controllers;
    m.add(lamp);
    m
}

#[test]
fn a_light_exports_its_colour_radius_and_multiplier() {
    let m = light_model(vec![
        emitter_ctl(76, 3, &[0.0], &[1.0, 0.5, 0.25]),
        emitter_ctl(88, 1, &[0.0], &[12.0]),
        emitter_ctl(140, 1, &[0.0], &[2.5]),
        emitter_ctl(96, 1, &[0.0], &[3.0]),
        emitter_ctl(100, 1, &[0.0], &[0.75]),
    ]);
    let out = convert(&m);
    assert_eq!(out.report.lights, 1);
    let (json, _) = validate(&out.glb);
    let light = &json["nodes"][1]["extras"]["kotor"]["light"];
    assert_eq!(light["color"], serde_json::json!([1.0, 0.5, 0.25]));
    assert_eq!(light["radius"], 12.0);
    assert_eq!(light["multiplier"], 2.5);
    assert_eq!(light["shadow_radius"], 3.0);
    assert_eq!(light["vertical_displacement"], 0.75);
    // The payload's flags are still there.
    assert!(light.get("priority").is_some());
    assert!(light.get("flare_textures").is_some());
}

#[test]
fn a_light_with_keyed_or_missing_controllers_still_exports() {
    // A keyed radius gives its first key; a Bezier colour its value; the
    // controllers that are absent leave their fields out.
    let m = light_model(vec![
        emitter_ctl(88, 1, &[0.0, 1.0], &[3.0, 4.0]),
        emitter_ctl(
            76,
            3 | 0x10,
            &[0.0],
            &[0.1, 0.2, 0.3, 9.0, 9.0, 9.0, 8.0, 8.0, 8.0],
        ),
    ]);
    let out = convert(&m);
    let (json, _) = validate(&out.glb);
    let light = &json["nodes"][1]["extras"]["kotor"]["light"];
    assert_eq!(light["radius"], 3.0);
    let colour: Vec<f64> = light["color"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect();
    for (got, want) in colour.iter().zip([0.1, 0.2, 0.3]) {
        assert!((got - want).abs() < 1e-6, "{got} != {want}");
    }
    for absent in ["multiplier", "shadow_radius", "vertical_displacement"] {
        assert!(light.get(absent).is_none(), "{absent}");
    }

    let bare = convert(&light_model(vec![]));
    assert_eq!(bare.report.lights, 1);
    let (json, _) = validate(&bare.glb);
    let light = &json["nodes"][1]["extras"]["kotor"]["light"];
    assert!(light.get("priority").is_some());
    for absent in [
        "color",
        "radius",
        "multiplier",
        "shadow_radius",
        "vertical_displacement",
    ] {
        assert!(light.get(absent).is_none(), "{absent}");
    }
}

#[test]
fn a_non_finite_light_value_is_left_out() {
    let m = light_model(vec![
        emitter_ctl(88, 1, &[0.0], &[f32::NAN]),
        emitter_ctl(76, 3, &[0.0], &[1.0, f32::INFINITY, 0.0]),
        emitter_ctl(140, 1, &[0.0], &[1.5]),
    ]);
    let out = convert(&m);
    let (json, _) = validate(&out.glb);
    let light = &json["nodes"][1]["extras"]["kotor"]["light"];
    assert!(light.get("radius").is_none());
    assert!(light.get("color").is_none());
    assert_eq!(light["multiplier"], 1.5);
}

#[test]
fn animations_export_keyed_light_controllers_in_the_clips_extras() {
    let mut m = light_model(vec![]);
    m.animations.push(SynAnimation {
        name: "flicker".into(),
        length: 1.0,
        transition: 0.0,
        root: "lit".into(),
        events: vec![],
        nodes: vec![
            ("lit".into(), None, vec![]),
            (
                "lamp".into(),
                Some(0),
                vec![
                    emitter_ctl(76, 3, &[0.0, 0.5], &[1.0, 0.5, 0.25, 0.5, 0.25, 0.125]),
                    emitter_ctl(88, 1, &[0.0], &[6.0]),
                    // No name for the id on a light: dropped and counted.
                    emitter_ctl(9999, 1, &[0.0], &[1.0]),
                    // Times that do not increase: dropped and counted.
                    emitter_ctl(140, 1, &[1.0, 0.5], &[1.0, 2.0]),
                ],
            ),
        ],
    });
    let out = convert(&m);
    assert_eq!(out.report.light_tracks, 2);
    assert_eq!(out.report.light_tracks_dropped, 2);
    assert_eq!(out.report.emitter_tracks, 0);
    // A clip that only keys a light still gets a rest channel.
    assert_eq!(out.report.animations_exported, 1);
    assert_eq!(out.report.animation_channels, 1);
    let (json, _) = validate(&out.glb);
    let anim = &json["animations"][0];
    assert_eq!(anim["channels"][0]["target"]["node"], 1);
    assert!(anim["extras"]["kotor"].get("emitter_tracks").is_none());
    let tracks = anim["extras"]["kotor"]["light_tracks"].as_array().unwrap();
    assert_eq!(tracks.len(), 2);
    let colour = tracks.iter().find(|t| t["controller"] == "color").unwrap();
    assert_eq!(
        (colour["node"].as_u64(), colour["name"].as_str()),
        (Some(1), Some("lamp"))
    );
    assert_eq!(colour["columns"], 3);
    assert_eq!(colour["times"], serde_json::json!([0.0, 0.5]));
    assert_eq!(
        colour["values"],
        serde_json::json!([1.0, 0.5, 0.25, 0.5, 0.25, 0.125])
    );
    let radius = tracks.iter().find(|t| t["controller"] == "radius").unwrap();
    assert_eq!(radius["values"], serde_json::json!([6.0]));
}

#[test]
fn the_model_fog_byte_is_exported_as_fogged() {
    let mut m = light_model(Vec::new());
    let (json, _) = validate(&convert(&m).glb);
    assert_eq!(json["extras"]["kotor"]["fogged"], false);
    m.affected_by_fog = true;
    let (json, _) = validate(&convert(&m).glb);
    assert_eq!(json["extras"]["kotor"]["fogged"], true);
}

#[test]
fn a_self_lit_mesh_exports_its_colour_and_a_dark_one_does_not() {
    let mut m = SyntheticModel::new("glow");
    for (name, controllers) in [
        (
            "bright",
            vec![SynController {
                type_id: 100,
                column_count: 3,
                times: vec![0.0],
                values: vec![0.5, 0.25, 1.0],
            }],
        ),
        ("dark", Vec::new()),
    ] {
        let mut n = SynNode::dummy(name, Some(0));
        n.kind = SynKind::TriMesh(asymmetric_mesh());
        n.controllers = controllers;
        m.add(n);
    }
    let (json, _) = validate(&convert(&m).glb);
    let mesh_extras = |name: &str| {
        json["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["name"] == name)
            .unwrap()["extras"]["kotor"]["mesh"]
            .clone()
    };
    assert_eq!(
        mesh_extras("bright")["self_illum"],
        serde_json::json!([0.5, 0.25, 1.0])
    );
    assert!(mesh_extras("dark").get("self_illum").is_none());
}

// ---- surface materials (converter version 14) -------------------------------

/// A model with one unlit mesh per `(node, bitmap)`.
fn surface_model(meshes: &[(&str, &str)]) -> SyntheticModel {
    let mut m = SyntheticModel::new("surf");
    for (name, bitmap) in meshes {
        let mut mesh = asymmetric_mesh();
        mesh.bitmap = (*bitmap).into();
        mesh.lightmap = String::new();
        let mut n = SynNode::dummy(name, Some(0));
        n.kind = SynKind::TriMesh(mesh);
        m.add(n);
    }
    m
}

fn pairs(p: &[(&str, &str)]) -> Vec<(String, String)> {
    p.iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

type SurfaceFact<'a> = (&'a str, TextureKind, &'a [(&'a str, &'a str)]);

/// Options that know the textures of `list`: `(resref, kind, TXI)`.
fn surface_options(list: &[SurfaceFact<'_>]) -> ModelOptions {
    let mut options = ModelOptions::default();
    for (resref, kind, txi) in list {
        options.surfaces.insert(
            (*resref).to_owned(),
            SurfaceTexture {
                kind: *kind,
                txi: pairs(txi),
                greyscale: None,
            },
        );
        options
            .textures
            .insert((*resref).to_owned(), TextureTraits::default());
    }
    options
}

fn convert_surface(model: &SyntheticModel, options: &ModelOptions) -> (Value, ModelOutput) {
    let (mdl, mdx) = model.build();
    let parsed = Mdl::parse(&mdl, &mdx).unwrap();
    let out = convert_model(&parsed, options).unwrap();
    let (json, _) = validate(&out.glb);
    (json, out)
}

fn surface_of(json: &Value, node: &str) -> Option<Value> {
    material_of(json, node).unwrap()["extras"]["kotor"]
        .get("surface")
        .cloned()
}

#[test]
fn a_cube_environment_map_lists_its_six_faces_and_joins_the_texture_set() {
    let options = surface_options(&[
        ("wall_a", Flat, &[("envmaptexture", "CM_Metal")]),
        ("cm_metal", Cube, &[("cube", "1")]),
        ("pipe_b", Flat, &[("bumpyshinytexture", "cm_metal")]),
    ]);
    let m = surface_model(&[("wall", "wall_a"), ("pipe", "pipe_b")]);
    let (json, out) = convert_surface(&m, &options);
    let s = surface_of(&json, "wall").unwrap();
    assert_eq!(s["envmap"], "cm_metal");
    assert_eq!(
        s["envmap_uris"],
        serde_json::json!(["../textures/cm_metal.dds"])
    );
    assert_eq!(s["envmap_kind"], "cube");
    assert!(s.get("bumpmap").is_none());
    // bumpyshinytexture names the environment map when there is no
    // envmaptexture.
    let p = surface_of(&json, "pipe").unwrap();
    assert_eq!(p["envmap"], "cm_metal");
    assert_eq!(
        p["envmap_uris"],
        serde_json::json!(["../textures/cm_metal.dds"])
    );
    // The named texture is converted with the model's others.
    assert!(out.textures.contains("cm_metal"));
    assert!(out.textures.contains("wall_a"));
    assert_eq!(out.report.surface_env, 2);
    assert_eq!(out.report.surface_named_missing, 0);
}

#[test]
fn a_2d_environment_map_is_one_uri_and_a_missing_one_is_none() {
    let options = surface_options(&[
        ("a", Flat, &[("envmaptexture", "sky_flat")]),
        ("sky_flat", Flat, &[]),
        ("b", Flat, &[("envmaptexture", "gone_cube")]),
        ("c", Flat, &[("envmaptexture", "null")]),
    ]);
    let m = surface_model(&[("one", "a"), ("two", "b"), ("three", "c")]);
    let (json, out) = convert_surface(&m, &options);
    let s = surface_of(&json, "one").unwrap();
    assert_eq!(
        s["envmap_uris"],
        serde_json::json!(["../textures/sky_flat.dds"])
    );
    assert_eq!(s["envmap_kind"], "2d");
    // Not in the stack: the name is kept, the URI list is empty, and the
    // texture is still requested so the build reports it as missing.
    let s = surface_of(&json, "two").unwrap();
    assert_eq!(s["envmap"], "gone_cube");
    assert_eq!(s["envmap_uris"], serde_json::json!([]));
    assert!(out.textures.contains("gone_cube"));
    assert_eq!(out.report.surface_named_missing, 1);
    // "null" names nothing.
    assert!(surface_of(&json, "three").is_none());
    assert!(!out.textures.contains("null"));
}

#[test]
fn a_bump_map_takes_its_scale_from_its_own_txi_and_its_height_flag_from_its_pixels() {
    let mut options = surface_options(&[
        ("tile", Flat, &[("bumpmaptexture", "N_Tile")]),
        // A greyscale image: a height map.
        (
            "n_tile",
            Flat,
            &[("isbumpmap", "1"), ("bumpmapscaling", "0.125")],
        ),
        ("brick", Flat, &[("bumpmaptexture", "n_brick")]),
        // A colour image: a normal map, even with the isbumpmap flag.
        ("n_brick", Flat, &[("isbumpmap", "1")]),
        ("cloth", Flat, &[("bumpmaptexture", "n_gone")]),
        ("rug", Flat, &[("bumpmaptexture", "n_rug")]),
        // A greyscale image without the flag is still a height map.
        ("n_rug", Flat, &[]),
    ]);
    for (name, grey) in [("n_tile", true), ("n_brick", false), ("n_rug", true)] {
        options.surfaces.get_mut(name).unwrap().greyscale = Some(grey);
    }
    let m = surface_model(&[("a", "tile"), ("b", "brick"), ("c", "cloth"), ("d", "rug")]);
    let (json, out) = convert_surface(&m, &options);
    let a = surface_of(&json, "a").unwrap();
    assert_eq!(a["bumpmap"], "n_tile");
    assert_eq!(a["bumpmap_uri"], "../textures/n_tile.dds");
    assert_eq!(a["bump_scale"], 0.125);
    assert_eq!(a["bump_is_height"], true);
    assert!(a.get("envmap").is_none());
    let b = surface_of(&json, "b").unwrap();
    assert_eq!(b["bump_scale"], 1.0);
    assert_eq!(b["bump_is_height"], false);
    let c = surface_of(&json, "c").unwrap();
    assert_eq!(c["bumpmap"], "n_gone");
    assert!(c.get("bumpmap_uri").is_none());
    assert_eq!(c["bump_scale"], 1.0);
    assert_eq!(c["bump_is_height"], false);
    let d = surface_of(&json, "d").unwrap();
    assert_eq!(d["bump_is_height"], true);
    assert_eq!(d["bump_scale"], 1.0);
    assert!(out.textures.contains("n_tile") && out.textures.contains("n_gone"));
    assert_eq!(out.report.surface_bump, 4);
    assert_eq!(out.report.surface_named_missing, 1);
}

#[test]
fn cycle_water_and_distortion_numbers_are_exported() {
    let options = surface_options(&[
        (
            "flame",
            Flat,
            &[
                ("proceduretype", "Cycle"),
                ("numx", "4"),
                ("numy", "16"),
                ("fps", "12"),
            ],
        ),
        (
            "pool",
            Flat,
            &[
                ("proceduretype", "water"),
                ("wateralpha", "0.20"),
                ("waterwidth", "32"),
            ],
        ),
        (
            "shimmer",
            Flat,
            &[
                ("distort", "2"),
                ("distortionamplitude", "0.2"),
                ("speed", "60"),
                ("channeltranslate", "4"),
                ("defaultwidth", "32"),
            ],
        ),
        ("noise", Flat, &[("proceduretype", "arturo")]),
    ]);
    let m = surface_model(&[
        ("f", "flame"),
        ("p", "pool"),
        ("s", "shimmer"),
        ("n", "noise"),
    ]);
    let (json, out) = convert_surface(&m, &options);
    let f = surface_of(&json, "f").unwrap();
    assert_eq!(f["procedure"], "cycle");
    assert_eq!(
        f["cycle"],
        serde_json::json!({"numx": 4, "numy": 16, "fps": 12})
    );
    assert!(f.get("water_alpha").is_none() && f.get("distort").is_none());
    let p = surface_of(&json, "p").unwrap();
    assert_eq!(p["procedure"], "water");
    assert_eq!(p["water_alpha"], 0.2);
    assert!(p.get("cycle").is_none());
    let s = surface_of(&json, "s").unwrap();
    assert_eq!(
        s["distort"],
        serde_json::json!({
            "distort": 2, "distortionamplitude": 0.2, "speed": 60,
            "channeltranslate": 4, "defaultwidth": 32
        })
    );
    assert!(s.get("procedure").is_none());
    let n = surface_of(&json, "n").unwrap();
    assert_eq!(n["procedure"], "arturo");
    assert_eq!(out.report.surface_cycle, 1);
    assert_eq!(out.report.surface_water, 1);
    assert_eq!(out.report.surface_distort, 1);
    assert_eq!(out.report.surface_other_procedure, 1);
}

#[test]
fn the_raw_txi_is_lowercase_keyed_and_leaves_out_font_directives() {
    let options = surface_options(&[(
        "glyphs",
        Flat,
        &[
            ("numchars", "256"),
            ("fontheight", "0.1"),
            ("baselineheight", "0.08"),
            ("upperleftcoords", "3"),
            ("lowerrightcoords", "3"),
            ("spacingr", "0"),
            ("spacingb", "0"),
            ("caretindent", "1"),
            ("texturewidth", "1"),
            ("proceduretype", "Water"),
            ("clamp", "3"),
            // Continuation rows of a matrix directive read as keys.
            ("1", ""),
            (".5", ""),
        ],
    )]);
    let m = surface_model(&[("g", "glyphs")]);
    let (json, _) = convert_surface(&m, &options);
    let s = surface_of(&json, "g").unwrap();
    assert_eq!(
        s["txi"],
        serde_json::json!({"proceduretype": "Water", "clamp": "3"})
    );
}

#[test]
fn a_texture_with_no_surface_directives_has_no_surface_object() {
    let options = surface_options(&[
        ("plain", Flat, &[]),
        ("glow", Flat, &[("blending", "additive"), ("mipmap", "0")]),
    ]);
    // "unknown_tex" is not in the options at all.
    let m = surface_model(&[("a", "plain"), ("b", "glow"), ("c", "unknown_tex")]);
    let (json, out) = convert_surface(&m, &options);
    for node in ["a", "b", "c"] {
        assert!(surface_of(&json, node).is_none(), "{node}");
    }
    assert_eq!(out.report.surface_env + out.report.surface_bump, 0);
    // The default options (no facts at all) change nothing either.
    let (json, _) = convert_surface(&m, &ModelOptions::default());
    assert!(surface_of(&json, "a").is_none());
}

#[test]
fn a_keyed_self_illumination_on_a_node_is_counted() {
    let mut m = SyntheticModel::new("pulse");
    let mut n = SynNode::dummy("lit", Some(0));
    n.kind = SynKind::TriMesh(asymmetric_mesh());
    n.controllers = vec![SynController {
        type_id: 100,
        column_count: 3,
        times: vec![0.0, 1.0],
        values: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    }];
    m.add(n);
    let out = convert(&m);
    assert_eq!(out.report.self_illum_keyed, 1);
}

// ---- danglymesh weights and mesh tracks (converter version 15) ---------------

/// A model with one danglymesh node `cloth` (node 1) on `mesh`.
fn dangly_model(mesh: SynMesh, constraints: Vec<f32>) -> SyntheticModel {
    let mut m = SyntheticModel::new("sway");
    let mut cloth = SynNode::dummy("cloth", Some(0));
    cloth.kind = SynKind::Dangly(mesh, constraints);
    m.add(cloth);
    m
}

fn first_primitive(json: &Value) -> &Value {
    &json["meshes"][0]["primitives"][0]
}

fn dangly_extras(json: &Value) -> Value {
    json["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["name"] == "cloth")
        .unwrap()["extras"]["kotor"]["mesh"]["dangly"]
        .clone()
}

#[test]
fn a_danglymesh_exports_its_constraints_as_texcoord_2_weights() {
    // 0 is pinned, 255 free; a value above 255 is clamped.
    let m = dangly_model(asymmetric_mesh(), vec![0.0, 255.0, 127.5, 300.0]);
    let out = convert(&m);
    let r = &out.report;
    assert_eq!(r.dangly_meshes, 1);
    assert_eq!(r.dangly_meshes_weighted, 1);
    assert_eq!(r.dangly_constraints_exported, 4);
    assert_eq!(r.dangly_meshes_static, 0);
    assert_eq!(r.dangly_constraints_dropped, 0);
    let (json, bin) = validate(&out.glb);
    let attrs = &first_primitive(&json)["attributes"];
    let accessor = attrs["TEXCOORD_2"].as_u64().unwrap();
    let a = &json["accessors"][accessor as usize];
    assert_eq!(a["type"], "VEC2");
    assert_eq!(a["componentType"], 5126);
    assert_eq!(a["count"], 4);
    assert_eq!(
        read_f32s(&json, &bin, accessor),
        [0.0, 0.0, 1.0, 0.0, 0.5, 0.0, 1.0, 0.0]
    );
    // The real UV sets keep their data and slots.
    assert_eq!(
        read_f32s(&json, &bin, attrs["TEXCOORD_0"].as_u64().unwrap()),
        [0.0, 1.0, 1.0, 1.0, 0.0, 0.75, 1.0, 0.0]
    );
    assert_eq!(
        read_f32s(&json, &bin, attrs["TEXCOORD_1"].as_u64().unwrap()),
        [0.5; 8]
    );
    // Positions are on the glTF axes; the weights need no conversion.
    let positions = read_f32s(&json, &bin, attrs["POSITION"].as_u64().unwrap());
    assert_eq!(positions[..3], [1.0, 0.0, 0.0]);
    assert_eq!(positions[3..6], [0.0, 0.0, -2.0]);
    let d = dangly_extras(&json);
    assert_eq!(d["displacement"], 0.25);
    assert_eq!(d["tightness"], 10.0);
    assert_eq!(d["period"], 2.0);
    assert_eq!(d["constraints"], 4);
    assert_eq!(d["weight_attribute"], "TEXCOORD_2");
    assert_eq!(d["max_constraint"], 300.0);
    assert!(d.get("constraints_dropped").is_none());
}

#[test]
fn a_danglymesh_without_uv_sets_gets_zero_filled_lower_sets_and_is_still_not_lightmapped() {
    // No UVs at all, but the node names a lightmap: with no real second UV set
    // the material must not use it.
    let mut none = asymmetric_mesh();
    none.uv1 = None;
    none.uv2 = None;
    assert_eq!(none.lightmap, "LM_01");
    let out = convert(&dangly_model(none, vec![10.0, 20.0, 30.0, 40.0]));
    let (json, bin) = validate(&out.glb);
    let prim = first_primitive(&json);
    let attrs = &prim["attributes"];
    for set in ["TEXCOORD_0", "TEXCOORD_1"] {
        assert_eq!(
            read_f32s(&json, &bin, attrs[set].as_u64().unwrap()),
            [0.0; 8],
            "{set} is zero-filled"
        );
    }
    assert_eq!(
        read_f32s(&json, &bin, attrs["TEXCOORD_2"].as_u64().unwrap()),
        [
            10.0 / 255.0,
            0.0,
            20.0 / 255.0,
            0.0,
            30.0 / 255.0,
            0.0,
            40.0 / 255.0,
            0.0
        ]
    );
    let material = &json["materials"][prim["material"].as_u64().unwrap() as usize];
    assert!(material.get("occlusionTexture").is_none());
    assert_eq!(
        out.textures.iter().cloned().collect::<Vec<_>>(),
        ["wall_a"],
        "the lightmap is not a dependency"
    );

    // A first set without a second: only TEXCOORD_1 is filled in.
    let mut one = asymmetric_mesh();
    one.uv2 = None;
    let out = convert(&dangly_model(one, vec![0.0; 4]));
    let (json, bin) = validate(&out.glb);
    let prim = first_primitive(&json);
    assert_eq!(
        read_f32s(
            &json,
            &bin,
            prim["attributes"]["TEXCOORD_0"].as_u64().unwrap()
        ),
        [0.0, 1.0, 1.0, 1.0, 0.0, 0.75, 1.0, 0.0]
    );
    assert_eq!(
        read_f32s(
            &json,
            &bin,
            prim["attributes"]["TEXCOORD_1"].as_u64().unwrap()
        ),
        [0.0; 8]
    );
    let material = &json["materials"][prim["material"].as_u64().unwrap() as usize];
    assert!(material.get("occlusionTexture").is_none());

    // A real second set stays the lightmap's.
    let out = convert(&dangly_model(asymmetric_mesh(), vec![0.0; 4]));
    let (json, _) = validate(&out.glb);
    let prim = first_primitive(&json);
    let material = &json["materials"][prim["material"].as_u64().unwrap() as usize];
    assert_eq!(material["occlusionTexture"]["texCoord"], 1);
}

#[test]
fn a_plain_mesh_has_no_weight_attribute_or_zero_filled_sets() {
    let mut m = SyntheticModel::new("plain");
    let mut n = SynNode::dummy("wall", Some(0));
    let mut mesh = asymmetric_mesh();
    mesh.uv1 = None;
    mesh.uv2 = None;
    n.kind = SynKind::TriMesh(mesh);
    m.add(n);
    let (json, _) = validate(&convert(&m).glb);
    let attrs = first_primitive(&json)["attributes"]
        .as_object()
        .unwrap()
        .clone();
    for set in ["TEXCOORD_0", "TEXCOORD_1", "TEXCOORD_2"] {
        assert!(!attrs.contains_key(set), "{set}");
    }
}

#[test]
fn a_danglymesh_with_a_wrong_constraint_count_or_a_bad_value_stays_static() {
    // Three constraints for four vertices.
    let out = convert(&dangly_model(asymmetric_mesh(), vec![0.0, 1.0, 2.0]));
    let r = &out.report;
    assert_eq!(r.dangly_meshes, 1);
    assert_eq!(r.dangly_meshes_static, 1);
    assert_eq!(r.dangly_meshes_weighted, 0);
    assert_eq!(r.dangly_constraints_exported, 0);
    assert_eq!(r.dangly_constraints_dropped, 3);
    let (json, _) = validate(&out.glb);
    let attrs = first_primitive(&json)["attributes"]
        .as_object()
        .unwrap()
        .clone();
    assert!(!attrs.contains_key("TEXCOORD_2"));
    let d = dangly_extras(&json);
    assert_eq!(d["constraints"], 3);
    assert!(d.get("weight_attribute").is_none());
    assert_eq!(d["max_constraint"], 2.0);

    // A constraint that is not finite.
    let out = convert(&dangly_model(
        asymmetric_mesh(),
        vec![0.0, f32::NAN, 2.0, 3.0],
    ));
    assert_eq!(out.report.dangly_meshes_static, 1);
    assert_eq!(out.report.dangly_constraints_dropped, 4);
    let (json, _) = validate(&out.glb);
    assert!(
        first_primitive(&json)["attributes"]
            .get("TEXCOORD_2")
            .is_none()
    );
    assert!(dangly_extras(&json).get("weight_attribute").is_none());
}

#[test]
fn a_report_written_before_converter_version_15_still_reads() {
    let report = convert(&dangly_model(asymmetric_mesh(), vec![0.0; 4])).report;
    let mut json = serde_json::to_value(&report).unwrap();
    for key in [
        "dangly_meshes_weighted",
        "dangly_constraints_exported",
        "dangly_meshes_static",
        "mesh_tracks",
        "mesh_tracks_dropped",
    ] {
        json.as_object_mut().unwrap().remove(key);
    }
    let old: cotoroid_assets::model::ModelReport = serde_json::from_value(json).unwrap();
    assert_eq!(old.dangly_meshes_weighted, 0);
    assert_eq!(old.mesh_tracks, 0);
    assert_eq!(old.dangly_meshes, 1);
}

/// A model with a `lit` trimesh (node 1) and a `plain` dummy (node 2).
fn glow_model() -> SyntheticModel {
    let mut m = SyntheticModel::new("glow");
    let mut lit = SynNode::dummy("Lit", Some(0));
    lit.position = [0.0, 2.0, 3.0];
    lit.kind = SynKind::TriMesh(asymmetric_mesh());
    m.add(lit);
    m.add(SynNode::dummy("Plain", Some(0)));
    m
}

#[test]
fn a_clip_that_only_keys_a_mesh_colour_exports_mesh_tracks_and_a_rest_channel() {
    let mut m = glow_model();
    m.animations.push(SynAnimation {
        name: "pulse".into(),
        length: 2.0,
        transition: 0.0,
        root: "glow".into(),
        events: vec![],
        nodes: vec![
            ("glow".into(), None, vec![]),
            (
                "lit".into(),
                Some(0),
                vec![
                    emitter_ctl(
                        100,
                        3,
                        &[0.0, 1.0, 2.0],
                        &[0.0, 0.0, 0.0, 1.0, 0.5, 0.25, 0.0, 0.0, 0.0],
                    ),
                    emitter_ctl(132, 1, &[0.0, 2.0], &[1.0, 0.25]),
                    // No name for the id on a mesh: dropped and counted.
                    emitter_ctl(9999, 1, &[0.0], &[1.0]),
                    // Times that do not increase: dropped and counted.
                    emitter_ctl(100, 3, &[1.0, 0.5], &[0.0; 6]),
                ],
            ),
            // A dummy's colour controllers are not mesh tracks.
            (
                "plain".into(),
                Some(0),
                vec![emitter_ctl(132, 1, &[0.0, 1.0], &[1.0, 0.0])],
            ),
        ],
    });
    let out = convert(&m);
    assert_eq!(out.report.mesh_tracks, 2);
    assert_eq!(out.report.mesh_tracks_dropped, 2);
    assert_eq!(out.report.emitter_tracks, 0);
    assert_eq!(out.report.light_tracks, 0);
    assert_eq!(out.report.animations_exported, 1);
    assert_eq!(out.report.animation_channels, 1);
    let (json, bin) = validate(&out.glb);
    let anim = &json["animations"][0];
    let channels = anim["channels"].as_array().unwrap();
    assert_eq!(channels.len(), 1);
    assert_eq!(channels[0]["target"]["node"], 1);
    assert_eq!(channels[0]["target"]["path"], "translation");
    let sampler = &anim["samplers"][channels[0]["sampler"].as_u64().unwrap() as usize];
    // KotOR [0, 2, 3] -> glTF [0, 3, -2].
    assert_eq!(
        read_f32s(&json, &bin, sampler["output"].as_u64().unwrap()),
        [0.0, 3.0, -2.0]
    );
    let kotor = &anim["extras"]["kotor"];
    assert!(kotor.get("emitter_tracks").is_none());
    assert!(kotor.get("light_tracks").is_none());
    let tracks = kotor["mesh_tracks"].as_array().unwrap();
    assert_eq!(tracks.len(), 2);
    let glow = tracks
        .iter()
        .find(|t| t["controller"] == "selfillumcolor")
        .unwrap();
    assert_eq!(
        (glow["node"].as_u64(), glow["name"].as_str()),
        (Some(1), Some("lit"))
    );
    assert_eq!(glow["columns"], 3);
    assert_eq!(glow["times"], serde_json::json!([0.0, 1.0, 2.0]));
    assert_eq!(
        glow["values"],
        serde_json::json!([0.0, 0.0, 0.0, 1.0, 0.5, 0.25, 0.0, 0.0, 0.0])
    );
    let alpha = tracks.iter().find(|t| t["controller"] == "alpha").unwrap();
    assert_eq!(alpha["columns"], 1);
    assert_eq!(alpha["times"], serde_json::json!([0.0, 2.0]));
    assert_eq!(alpha["values"], serde_json::json!([1.0, 0.25]));
}

#[test]
fn mesh_tracks_ride_along_with_motion_channels_and_a_clip_without_them_has_no_key() {
    let mut m = glow_model();
    m.animations.push(SynAnimation {
        name: "spin".into(),
        length: 1.0,
        transition: 0.0,
        root: "glow".into(),
        events: vec![],
        nodes: vec![
            ("glow".into(), None, vec![]),
            (
                "lit".into(),
                Some(0),
                vec![
                    emitter_ctl(8, 3, &[0.0, 1.0], &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0]),
                    emitter_ctl(132, 1, &[0.0, 1.0], &[0.0, 1.0]),
                ],
            ),
        ],
    });
    let out = convert(&m);
    assert_eq!(out.report.mesh_tracks, 1);
    assert_eq!(out.report.animation_channels, 1);
    let (json, _) = validate(&out.glb);
    let anim = &json["animations"][0];
    assert_eq!(anim["channels"][0]["target"]["node"], 1);
    assert_eq!(
        anim["extras"]["kotor"]["mesh_tracks"][0]["controller"],
        "alpha"
    );

    let mut plain = glow_model();
    plain.animations.push(SynAnimation {
        name: "move".into(),
        length: 1.0,
        transition: 0.0,
        root: "glow".into(),
        events: vec![],
        nodes: vec![
            ("glow".into(), None, vec![]),
            (
                "lit".into(),
                Some(0),
                vec![emitter_ctl(
                    8,
                    3,
                    &[0.0, 1.0],
                    &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0],
                )],
            ),
        ],
    });
    let out = convert(&plain);
    assert_eq!(out.report.mesh_tracks, 0);
    assert_eq!(out.report.mesh_tracks_dropped, 0);
    let (json, _) = validate(&out.glb);
    assert!(
        json["animations"][0]["extras"]["kotor"]
            .get("mesh_tracks")
            .is_none()
    );
}

/// `glow_model` with the `lit` mesh's static alpha at 0 and a `fadein` clip
/// that keys its alpha through `values`.
fn faded_model(values: &[f32]) -> SyntheticModel {
    let mut m = glow_model();
    m.nodes[1].controllers = vec![SynController {
        type_id: 132,
        column_count: 1,
        times: vec![0.0],
        values: vec![0.0],
    }];
    m.animations.push(SynAnimation {
        name: "fadein".into(),
        length: 1.0,
        transition: 0.0,
        root: "glow".into(),
        events: vec![],
        nodes: vec![
            ("glow".into(), None, vec![]),
            (
                "lit".into(),
                Some(0),
                vec![emitter_ctl(132, 1, &[0.0, 1.0], values)],
            ),
        ],
    });
    m
}

#[test]
fn a_mesh_that_starts_at_alpha_0_and_a_clip_fades_in_is_exported_opaque() {
    // Converter version 23 (ADR-0004 section 33): the swoop race's start lights.
    let out = convert(&faded_model(&[0.0, 1.0]));
    assert_eq!(out.report.faded_in_meshes, 1);
    assert_eq!(out.report.hidden_meshes_skipped, 0);
    let (json, _) = validate(&out.glb);
    let lit = json["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["name"] == "Lit" || n["name"] == "lit")
        .unwrap();
    assert!(lit.get("mesh").is_some());
    // Written at full opacity: the static 0 is in the extras for the frontend.
    let material = material_of(&json, lit["name"].as_str().unwrap()).unwrap();
    assert!(
        material["pbrMetallicRoughness"]
            .get("baseColorFactor")
            .is_none()
    );
    assert_eq!(
        lit["extras"]["kotor"]["static_controllers"]["alpha"],
        serde_json::json!([0.0])
    );
}

#[test]
fn a_mesh_at_alpha_0_that_no_clip_raises_stays_hidden() {
    let out = convert(&faded_model(&[0.0, 0.0]));
    assert_eq!(out.report.faded_in_meshes, 0);
    assert_eq!(out.report.hidden_meshes_skipped, 1);
}
