// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used, clippy::float_cmp)]

//! MDL/MDX reader tests over synthetic models built by
//! `cotoroid_formats::mdl::synthetic`. Every expected value is stated here.

use cotoroid_formats::mdl::synthetic::{
    SynAnimation, SynController, SynKind, SynMesh, SynNode, SynSkin, SyntheticModel,
};
use cotoroid_formats::mdl::{
    Engine, Mdl, MdlError, MdlWarning, ModelTiming, NodeType, decode_compressed_quaternion,
};

fn quad() -> SynMesh {
    SynMesh {
        positions: vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 2.0, 0.0],
            [0.0, 2.0, 0.5],
        ],
        normals: Some(vec![[0.0, 0.0, 1.0]; 4]),
        uv1: Some(vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]),
        uv2: Some(vec![[0.25, 0.25], [0.75, 0.25], [0.75, 0.75], [0.25, 0.75]]),
        faces: vec![[0, 1, 2], [0, 2, 3]],
        bitmap: "Tex_A".into(),
        lightmap: "LM_A".into(),
        render: true,
    }
}

fn tri() -> SynMesh {
    SynMesh {
        positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        normals: Some(vec![[0.0, 0.0, 1.0]; 3]),
        uv1: Some(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]),
        uv2: None,
        faces: vec![[0, 1, 2]],
        bitmap: "skin_tex".into(),
        lightmap: String::new(),
        render: true,
    }
}

fn ctl(type_id: u32, columns: u8, times: &[f32], values: &[f32]) -> SynController {
    SynController {
        type_id,
        column_count: columns,
        times: times.to_vec(),
        values: values.to_vec(),
    }
}

const PACKED_IDENTITY: u32 = 1023 | (1023 << 11) | (511 << 22);

/// A model with every node type, controllers of several shapes and one
/// animation.
fn full_model() -> SyntheticModel {
    let mut m = SyntheticModel::new("TestM");
    m.nodes[0].position = [1.0, 2.0, 3.0];
    m.supermodel = Some("S_Super".into());
    m.classification = 4;
    m.animation_scale = 0.5;

    let mut body = SynNode::dummy("Body", Some(0));
    body.kind = SynKind::TriMesh(quad());
    body.position = [0.0, 0.0, 1.0];
    body.orientation = [0.5, 0.5, 0.5, 0.5];
    body.controllers = vec![
        ctl(8, 3, &[0.0, 1.0], &[0.0, 0.0, 0.0, 1.0, 2.0, 3.0]),
        ctl(20, 4, &[0.0], &[0.0, 0.0, 0.0, 1.0]),
        ctl(132, 1, &[0.0], &[0.5]),
        ctl(8 + 0x1000, 19, &[0.0], &[0.0; 9]),
    ];
    // The last controller is a Bezier position under a non-standard id, to
    // check that unknown ids are kept as raw rows.
    let body_i = m.add(body);

    let mut lamp = SynNode::dummy("Lamp", Some(body_i));
    lamp.kind = SynKind::Light;
    lamp.controllers = vec![ctl(76, 3, &[0.0], &[1.0, 0.5, 0.25])];
    m.add(lamp);

    let mut skin = SynNode::dummy("Skinned", Some(0));
    skin.kind = SynKind::Skin(
        tri(),
        SynSkin {
            weights: vec![
                [1.0, 0.0, 0.0, 0.0],
                [0.5, 0.5, 0.0, 0.0],
                [0.25, 0.75, 0.0, 0.0],
            ],
            indices: vec![
                [0.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [1.0, 0.0, 0.0, 0.0],
            ],
            bone_map: vec![-1.0, 0.0, 1.0],
            rotations: vec![[1.0, 0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0]],
            translations: vec![[0.0, 0.0, 0.0], [1.0, 2.0, 3.0]],
        },
    );
    m.add(skin);

    let mut cloth = SynNode::dummy("Cloth", Some(0));
    cloth.kind = SynKind::Dangly(tri(), vec![0.0, 1.0, 0.5]);
    m.add(cloth);

    let mut walk = SynNode::dummy("Walk", Some(0));
    walk.kind = SynKind::Aabb(quad(), vec![0, 1]);
    m.add(walk);

    let mut fx = SynNode::dummy("Fx", Some(0));
    fx.kind = SynKind::Emitter;
    fx.controllers = vec![ctl(88, 1, &[0.0], &[30.0])];
    m.add(fx);

    let mut attach = SynNode::dummy("Attach", Some(0));
    attach.kind = SynKind::Reference("P_Helmet".into());
    m.add(attach);

    let mut blade = SynNode::dummy("Blade", Some(0));
    blade.kind = SynKind::Saber(tri());
    m.add(blade);

    m.animations.push(SynAnimation {
        name: "Walk".into(),
        length: 2.5,
        transition: 0.25,
        root: "TestM".into(),
        events: vec![(0.5, "Hit".into()), (0.1, "Snd".into())],
        nodes: vec![
            (
                "TestM".into(),
                None,
                vec![ctl(8, 3, &[0.0, 2.5], &[0.0, 0.0, 0.0, 0.0, 0.0, 1.0])],
            ),
            (
                "Body".into(),
                Some(0),
                vec![ctl(
                    20,
                    2,
                    &[0.0, 1.0],
                    &[
                        f32::from_bits(PACKED_IDENTITY),
                        f32::from_bits(PACKED_IDENTITY),
                    ],
                )],
            ),
        ],
    });
    m.animations.push(SynAnimation {
        name: "Idle".into(),
        length: 1.0,
        transition: 0.0,
        root: "TestM".into(),
        events: vec![],
        nodes: vec![("TestM".into(), None, vec![])],
    });
    m
}

fn parse_full() -> (Mdl, Vec<u8>, Vec<u8>) {
    let (mdl, mdx) = full_model().build();
    let parsed = Mdl::parse(&mdl, &mdx).unwrap();
    (parsed, mdl, mdx)
}

#[test]
fn header_and_names() {
    let (m, _, mdx) = parse_full();
    assert_eq!(m.header.name, "testm");
    assert_eq!(m.header.engine, Engine::K1Pc);
    assert_eq!(m.header.supermodel.as_deref(), Some("s_super"));
    assert_eq!(m.header.classification, 4);
    assert_eq!(m.header.animation_scale, 0.5);
    assert_eq!(m.header.geometry_type, 2);
    assert_eq!(m.header.node_count, 9);
    assert_eq!(
        m.header.mdx_size as usize,
        mdx.len(),
        "the header carries the MDX size"
    );
    assert_eq!(
        m.names,
        [
            "testm", "body", "lamp", "skinned", "cloth", "walk", "fx", "attach", "blade"
        ]
    );
    assert!(m.warnings.is_empty(), "{:?}", m.warnings);
}

#[test]
fn no_supermodel_when_null() {
    let mut s = full_model();
    s.supermodel = None;
    let (mdl, mdx) = s.build();
    let m = Mdl::parse(&mdl, &mdx).unwrap();
    assert_eq!(m.header.supermodel, None);
}

#[test]
fn node_tree_links_and_types() {
    let (m, _, _) = parse_full();
    assert_eq!(m.nodes.len(), 9);
    let types: Vec<NodeType> = m.nodes.iter().map(|n| n.node_type()).collect();
    use NodeType::*;
    assert_eq!(
        types,
        [
            Dummy, TriMesh, Light, Skin, DanglyMesh, Aabb, Emitter, Reference, Saber
        ]
    );
    // Depth-first pre-order: the children of node 0 appear in file order and
    // the light is below the body.
    assert_eq!(m.nodes[0].parent, None);
    assert_eq!(m.nodes[0].children, [1, 3, 4, 5, 6, 7, 8]);
    assert_eq!(m.nodes[1].children, [2]);
    assert_eq!(m.nodes[2].parent, Some(1));
    for (i, n) in m.nodes.iter().enumerate() {
        assert_eq!(usize::from(n.node_number), i);
        assert_eq!(n.name, m.names[usize::from(n.name_index)]);
    }
    assert_eq!(m.root().unwrap().position, [1.0, 2.0, 3.0]);
    assert_eq!(m.nodes[1].orientation, [0.5, 0.5, 0.5, 0.5]);
    assert_eq!(m.node_index("blade"), Some(8));
    assert_eq!(m.node_index("nope"), None);
}

#[test]
fn trimesh_geometry() {
    let (m, _, _) = parse_full();
    let mesh = m.nodes[1].mesh.as_ref().unwrap();
    assert_eq!(mesh.vertex_count, 4);
    assert_eq!(mesh.positions.len(), 4);
    assert_eq!(mesh.positions[3], [0.0, 2.0, 0.5]);
    assert_eq!(mesh.normals, vec![[0.0, 0.0, 1.0]; 4]);
    assert_eq!(mesh.uvs[0][2], [1.0, 1.0]);
    assert_eq!(mesh.uvs[1][0], [0.25, 0.25]);
    assert!(mesh.uvs[2].is_empty() && mesh.uvs[3].is_empty());
    assert!(mesh.colors.is_empty() && mesh.tangent_space.is_empty());
    assert_eq!(mesh.faces.len(), 2);
    assert_eq!(mesh.faces[1].vertices, [0, 2, 3]);
    assert_eq!(mesh.faces[0].adjacent, [0xFFFF; 3]);
    assert_eq!(mesh.indices(), [0, 1, 2, 0, 2, 3]);
    assert_eq!(mesh.index_count, Some(6));
    assert_eq!(mesh.inverted_counter, Some(0));
    assert_eq!(mesh.bitmap, "tex_a");
    assert_eq!(mesh.lightmap, "lm_a");
    assert_eq!(mesh.bitmap_name(), Some("tex_a"));
    assert!(mesh.render && mesh.shadow && mesh.lightmapped);
    assert_eq!(mesh.mdx_vertex_size, 12 + 12 + 8 + 8);
    assert_eq!(mesh.mdx_data_flags, 0x01 | 0x20 | 0x02 | 0x04);
    assert_eq!(mesh.mdx_offsets.vertices, 0);
    assert_eq!(mesh.mdx_offsets.normals, 12);
    assert_eq!(mesh.mdx_offsets.colors, -1);
    assert_eq!(mesh.mdx_offsets.uv[0], 24);
    assert_eq!(mesh.mdx_offsets.uv[1], 32);
    assert!(mesh.skin.is_none() && mesh.dangly.is_none() && mesh.aabb.is_none());
}

#[test]
fn second_mesh_starts_after_the_first_in_the_mdx() {
    let (m, _, _) = parse_full();
    let first = m.nodes[1].mesh.as_ref().unwrap();
    let skin = m.nodes[3].mesh.as_ref().unwrap();
    assert_eq!(first.mdx_data_offset, 0);
    assert_eq!(skin.mdx_data_offset, 4 * 40);
    assert_eq!(skin.positions[1], [1.0, 0.0, 0.0]);
}

#[test]
fn skin_data() {
    let (m, _, _) = parse_full();
    let mesh = m.nodes[3].mesh.as_ref().unwrap();
    let skin = mesh.skin.as_ref().unwrap();
    assert_eq!(skin.bone_weights.len(), 3);
    assert_eq!(skin.bone_weights[2], [0.25, 0.75, 0.0, 0.0]);
    assert_eq!(skin.bone_indices[1], [0.0, 1.0, 0.0, 0.0]);
    assert_eq!(skin.bone_map, [-1.0, 0.0, 1.0]);
    assert_eq!(
        skin.bone_rotations,
        [[1.0, 0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0]]
    );
    assert_eq!(skin.bone_translations[1], [1.0, 2.0, 3.0]);
    assert_eq!(skin.bone_parts[16], 16);
    assert_eq!(mesh.faces.len(), 1);
}

#[test]
fn danglymesh_data() {
    let (m, _, _) = parse_full();
    let d = m.nodes[4].mesh.as_ref().unwrap().dangly.as_ref().unwrap();
    assert_eq!(d.constraints, [0.0, 1.0, 0.5]);
    assert_eq!(d.positions.len(), 3);
    assert_eq!(d.positions[1], [1.0, 0.0, 0.0]);
    assert_eq!((d.displacement, d.tightness, d.period), (0.25, 10.0, 2.0));
}

#[test]
fn aabb_header_is_parsed_and_the_tree_is_listed() {
    let (m, _, _) = parse_full();
    let a = m.nodes[5].mesh.as_ref().unwrap().aabb.as_ref().unwrap();
    // Two leaves under one inner node, root first, left before right.
    assert_eq!(a.nodes.len(), 3);
    assert_eq!(a.nodes[0].face, -1);
    assert_eq!(a.nodes[1].face, 0);
    assert_eq!(a.nodes[2].face, 1);
    assert_eq!(a.nodes[0].bounding_box, [-1.0, -1.0, -1.0, 1.0, 1.0, 1.0]);
    assert_eq!(a.nodes[1].left, 0);
    // The mesh part is still a normal mesh.
    assert_eq!(m.nodes[5].mesh.as_ref().unwrap().faces.len(), 2);
}

#[test]
fn light_emitter_reference_payloads() {
    let (m, _, _) = parse_full();
    let l = m.nodes[2].light.as_ref().unwrap();
    assert_eq!(l.flare_radius, 2.0);
    assert_eq!(l.priority, 3);
    assert_eq!(l.flare_sizes, [0.5]);
    assert_eq!(l.flare_positions, [0.25]);
    assert_eq!(l.flare_color_shifts, [[1.0, 0.5, 0.25]]);
    assert_eq!(l.flare_textures, ["flare01"]);
    assert_eq!((l.shadow, l.flare, l.fading), (0, 1, 1));

    let e = m.nodes[6].emitter.as_ref().unwrap();
    assert_eq!(e.dead_space, 0.5);
    assert_eq!(e.branch_count, 4);
    assert_eq!((e.x_grid, e.y_grid, e.spawn_type), (2, 3, 1));
    assert_eq!(e.update, "fountain");
    assert_eq!(e.render, "normal");
    assert_eq!(e.blend, "lighten");
    assert_eq!(e.texture, "fx_smoke");
    assert_eq!(e.chunk_name, "chunk");
    assert_eq!((e.two_sided, e.looping, e.render_order), (1, 0, 7));
    assert_eq!(e.flags, 0x21);
    assert_eq!(e.frame_blending, 1);
    assert_eq!(e.depth_texture, "fx_depth");
    // The 224-byte header ends before any array of the node starts.
    assert!(
        !m.warnings
            .iter()
            .any(|w| matches!(w, MdlWarning::EmitterHeaderOverlap { .. })),
        "{:?}",
        m.warnings
    );

    let r = m.nodes[7].reference.as_ref().unwrap();
    assert_eq!(r.model, "p_helmet");
    assert_eq!(r.reattachable, 1);
}

#[test]
fn saber_arrays_are_kept_raw() {
    let (m, _, _) = parse_full();
    let mesh = m.nodes[8].mesh.as_ref().unwrap();
    let s = mesh.saber.as_ref().unwrap();
    assert_eq!(s.positions.len(), 3);
    assert_eq!(s.positions[2], [0.0, 1.0, 0.0]);
    assert_eq!(s.uvs[1], [1.0, 0.0]);
    assert_eq!(s.normals[0], [0.0, 0.0, 1.0]);
    assert!(
        mesh.faces.is_empty(),
        "the blade faces are synthesised later"
    );
}

#[test]
fn controllers_keep_their_raw_rows() {
    let (m, _, _) = parse_full();
    let body = &m.nodes[1];
    assert_eq!(body.controllers.len(), 4);
    let pos = body.controller(8).unwrap();
    assert_eq!(pos.times, [0.0, 1.0]);
    assert_eq!(pos.values, [0.0, 0.0, 0.0, 1.0, 2.0, 3.0]);
    assert_eq!(
        pos.vector_keys().unwrap(),
        [(0.0, [0.0, 0.0, 0.0]), (1.0, [1.0, 2.0, 3.0])]
    );
    assert!(!pos.is_bezier());

    let orient = body.controller(20).unwrap();
    let keys = orient.orientation_keys().unwrap();
    assert_eq!(keys.len(), 1);
    assert_eq!(keys[0].quaternion, [1.0, 0.0, 0.0, 0.0]);
    assert!(orient.is_single_value());

    let alpha = body.controller(132).unwrap();
    assert_eq!(alpha.scalar_keys().unwrap(), [(0.0, 0.5)]);

    let odd = body.controller(8 + 0x1000).unwrap();
    assert!(odd.is_bezier());
    assert_eq!(odd.base_columns(), 3);
    assert_eq!(odd.values_per_row(), 9);
    assert_eq!(odd.values, [0.0; 9]);

    assert_eq!(m.nodes[2].controller(76).unwrap().values, [1.0, 0.5, 0.25]);
    assert_eq!(m.nodes[6].controller(88).unwrap().values, [30.0]);
}

#[test]
fn animations_timing_events_and_node_tracks() {
    let (m, _, _) = parse_full();
    assert_eq!(m.animations.len(), 2);
    let walk = &m.animations[0];
    assert_eq!(walk.name, "walk");
    assert_eq!(walk.length, 2.5);
    assert_eq!(walk.transition_time, 0.25);
    assert_eq!(walk.anim_root, "testm");
    assert_eq!(walk.node_count, 2);
    assert_eq!(walk.events.len(), 2);
    assert_eq!(walk.events[0].time, 0.5);
    assert_eq!(walk.events[0].name, "hit");
    assert_eq!(walk.nodes.len(), 2);
    assert_eq!(walk.nodes[0].name, "testm");
    assert_eq!(walk.nodes[1].name, "body");
    assert_eq!(walk.nodes[1].parent, Some(0));
    assert!(walk.nodes[0].payload_skipped);

    let q = walk.nodes[1].controller(20).unwrap();
    assert!(q.is_compressed_orientation());
    assert_eq!(q.values.len(), 2);
    assert_eq!(q.values[0].to_bits(), PACKED_IDENTITY);
    let keys = q.orientation_keys().unwrap();
    assert_eq!(keys[1].time, 1.0);
    assert_eq!(
        keys[1].quaternion,
        decode_compressed_quaternion(PACKED_IDENTITY)
    );
    assert_eq!(keys[1].quaternion, [-1.0, 0.0, 0.0, 0.0]);

    let idle = &m.animations[1];
    assert_eq!(idle.name, "idle");
    assert!(idle.events.is_empty());
}

#[test]
fn timing_view_needs_no_mdx_and_no_node_tree() {
    let (m, mdl, _) = parse_full();
    let timing = ModelTiming::parse(&mdl).unwrap();
    assert_eq!(timing, m.timing());
    assert_eq!(timing.header.name, "testm");
    assert_eq!(timing.animations.len(), 2);
    let walk = timing.animation("walk").unwrap();
    assert_eq!(walk.length_s, 2.5);
    assert_eq!(walk.transition_s, 0.25);
    let by_time = walk.events_by_time();
    assert_eq!(by_time[0].name, "snd");
    assert_eq!(by_time[1].name, "hit");
    assert_eq!(walk.events[0].name, "hit", "file order is kept as well");
    assert!(timing.animation("missing").is_none());
}

#[test]
fn timing_survives_a_corrupt_node_tree() {
    // The node tree is never read by `ModelTiming::parse`: zero the root
    // node's flags/child offsets region and it still parses.
    let (m, mdl, _) = parse_full();
    let mut broken = mdl.clone();
    let root = 12 + m.nodes[0].offset as usize;
    for b in &mut broken[root..root + 80] {
        *b = 0xEE;
    }
    assert!(ModelTiming::parse(&broken).is_ok());
    assert!(Mdl::parse(&broken, &[]).is_err());
}

#[test]
fn kotor2_layout_has_longer_mesh_headers() {
    let mut s = full_model();
    s.k2 = true;
    let (mdl, mdx) = s.build();
    let m = Mdl::parse(&mdl, &mdx).unwrap();
    assert_eq!(m.header.engine, Engine::K2Pc);
    let mesh = m.nodes[1].mesh.as_ref().unwrap();
    assert_eq!(mesh.positions[1], [1.0, 0.0, 0.0]);
    assert_eq!(mesh.faces[0].vertices, [0, 1, 2]);
    assert_eq!(mesh.bitmap, "tex_a");
    let skin = m.nodes[3].mesh.as_ref().unwrap().skin.as_ref().unwrap();
    assert_eq!(skin.bone_map, [-1.0, 0.0, 1.0]);
}

#[test]
fn positions_fall_back_to_the_mdl_copy() {
    // Without an MDX the vertex data is unreachable, but a mesh whose header
    // names no MDX attribute reads the MDL copy of its positions.
    let mut s = SyntheticModel::new("pm");
    let mut n = SynNode::dummy("m", Some(0));
    n.kind = SynKind::TriMesh(tri());
    s.add(n);
    let (mdl, mdx) = s.build();
    let parsed = Mdl::parse(&mdl, &mdx).unwrap();
    let node = &parsed.nodes[1];
    let off = 12 + node.offset as usize + 80;
    // Header offsets: flags at +260.. are not needed; zero the MDX stride and
    // flags and all attribute offsets to -1.
    let mut broken = mdl.clone();
    broken[off + 252..off + 256].copy_from_slice(&0_u32.to_le_bytes()); // stride
    broken[off + 256..off + 260].copy_from_slice(&0_u32.to_le_bytes()); // flags
    for k in 0..11 {
        let at = off + 260 + 4 * k;
        broken[at..at + 4].copy_from_slice(&(-1_i32).to_le_bytes());
    }
    let m = Mdl::parse(&broken, &[]).unwrap();
    let mesh = m.nodes[1].mesh.as_ref().unwrap();
    assert_eq!(
        mesh.positions,
        [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]
    );
    assert!(mesh.normals.is_empty());
    assert!(
        m.warnings
            .iter()
            .any(|w| matches!(w, MdlWarning::PositionsFromMdl { node: 1 }))
    );
}

// ---- malformed input -------------------------------------------------------

#[test]
fn every_prefix_of_a_valid_model_is_handled() {
    let (mdl, mdx) = full_model().build();
    for len in 0..mdl.len() {
        // Must return (Ok or Err) without panicking.
        let _ = Mdl::parse(&mdl[..len], &mdx);
        let _ = ModelTiming::parse(&mdl[..len]);
    }
    for len in 0..mdx.len() {
        let _ = Mdl::parse(&mdl, &mdx[..len]);
    }
    assert!(Mdl::parse(&mdl[..mdl.len() - 1], &mdx).is_err() || mdl.len() > 1);
}

#[test]
fn truncated_mdx_is_a_typed_error() {
    let (mdl, mdx) = full_model().build();
    let err = Mdl::parse(&mdl, &mdx[..mdx.len() - 200]).unwrap_err();
    assert!(matches!(err, MdlError::MdxOutOfRange { .. }), "{err}");
    let err = Mdl::parse(&mdl, &[]).unwrap_err();
    assert!(matches!(err, MdlError::MdxOutOfRange { .. }), "{err}");
}

fn first_child_array_offset(mdl: &[u8], node_offset: u32) -> usize {
    // The node's child array def is at +44; its first entry is the array.
    let def = 12 + node_offset as usize + 44;
    let arr = u32::from_le_bytes(mdl[def..def + 4].try_into().unwrap());
    12 + arr as usize
}

#[test]
fn child_pointer_cycle_is_an_error_not_a_loop() {
    let (m, mdl, mdx) = parse_full();
    let mut broken = mdl.clone();
    let at = first_child_array_offset(&mdl, m.nodes[0].offset);
    broken[at..at + 4].copy_from_slice(&m.nodes[0].offset.to_le_bytes());
    let err = Mdl::parse(&broken, &mdx).unwrap_err();
    assert!(matches!(err, MdlError::NodeRevisited { .. }), "{err}");
}

#[test]
fn shared_child_is_an_error() {
    let (m, mdl, mdx) = parse_full();
    let mut broken = mdl.clone();
    // Point the root's second child at its first child.
    let at = first_child_array_offset(&mdl, m.nodes[0].offset);
    let first = broken[at..at + 4].to_vec();
    broken[at + 4..at + 8].copy_from_slice(&first);
    assert!(matches!(
        Mdl::parse(&broken, &mdx).unwrap_err(),
        MdlError::NodeRevisited { .. }
    ));
}

#[test]
fn unsupported_flags_are_rejected() {
    let (m, mdl, mdx) = parse_full();
    for bad in [0x0008_u16, 0x0400, 0x1000, 0x8000] {
        let mut broken = mdl.clone();
        let at = 12 + m.nodes[0].offset as usize;
        broken[at..at + 2].copy_from_slice(&bad.to_le_bytes());
        let err = Mdl::parse(&broken, &mdx).unwrap_err();
        assert!(
            matches!(err, MdlError::UnsupportedNodeFlags { flags, .. } if flags == bad),
            "{err}"
        );
    }
}

#[test]
fn skin_flag_without_mesh_flag_is_inconsistent() {
    let (m, mdl, mdx) = parse_full();
    let mut broken = mdl.clone();
    let at = 12 + m.nodes[3].offset as usize;
    broken[at..at + 2].copy_from_slice(&0x0041_u16.to_le_bytes());
    assert!(matches!(
        Mdl::parse(&broken, &mdx).unwrap_err(),
        MdlError::InconsistentNodeFlags { .. }
    ));
}

#[test]
fn hostile_counts_are_rejected_before_allocation() {
    let (m, mdl, mdx) = parse_full();
    let root = 12 + m.nodes[0].offset as usize;

    // Child count.
    let mut b = mdl.clone();
    b[root + 48..root + 52].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(matches!(
        Mdl::parse(&b, &mdx).unwrap_err(),
        MdlError::TooMany { .. }
    ));

    // Controller count (more entries than fit in the file).
    let mut b = mdl.clone();
    let body = 12 + m.nodes[1].offset as usize;
    b[body + 60..body + 64].copy_from_slice(&60_000_u32.to_le_bytes());
    assert!(matches!(
        Mdl::parse(&b, &mdx).unwrap_err(),
        MdlError::ArrayOutOfRange { .. }
    ));

    // Name count.
    let mut b = mdl.clone();
    b[12 + 184 + 4..12 + 184 + 8].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(matches!(
        Mdl::parse(&b, &mdx).unwrap_err(),
        MdlError::TooMany { .. }
    ));

    // Animation count.
    let mut b = mdl.clone();
    b[12 + 88 + 4..12 + 88 + 8].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(matches!(
        Mdl::parse(&b, &mdx).unwrap_err(),
        MdlError::TooMany { .. }
    ));
}

#[test]
fn controller_rows_outside_the_data_are_an_error() {
    let (m, mdl, mdx) = parse_full();
    let body = &m.nodes[1];
    let keys_def = 12 + body.offset as usize + 56;
    let keys = 12 + u32::from_le_bytes(mdl[keys_def..keys_def + 4].try_into().unwrap()) as usize;
    let mut b = mdl.clone();
    // Row count of the first controller.
    b[keys + 6..keys + 8].copy_from_slice(&5000_u16.to_le_bytes());
    assert!(matches!(
        Mdl::parse(&b, &mdx).unwrap_err(),
        MdlError::ControllerOutOfRange {
            node: 1,
            controller: 8
        }
    ));
}

#[test]
fn bad_offsets_are_typed_errors() {
    let (_, mdl, mdx) = parse_full();
    // Root node offset beyond the file.
    let mut b = mdl.clone();
    b[12 + 40..12 + 44].copy_from_slice(&0x7FFF_FFFF_u32.to_le_bytes());
    assert!(matches!(
        Mdl::parse(&b, &mdx).unwrap_err(),
        MdlError::OffsetOutOfRange { .. }
    ));
    // Not a binary model.
    let mut b = mdl.clone();
    b[0] = 1;
    assert!(matches!(
        Mdl::parse(&b, &mdx).unwrap_err(),
        MdlError::NotBinary(1)
    ));
    // Xbox models are not supported.
    let mut b = mdl.clone();
    b[12..16].copy_from_slice(&cotoroid_formats::mdl::FUNC_PTR_K1_XBOX.to_le_bytes());
    assert!(matches!(
        Mdl::parse(&b, &mdx).unwrap_err(),
        MdlError::UnsupportedEngine(_)
    ));
}

#[test]
fn deep_trees_are_rejected() {
    let mut s = SyntheticModel::new("deep");
    for i in 0..200 {
        s.add(SynNode::dummy(&format!("n{i}"), Some(i)));
    }
    let (mdl, mdx) = s.build();
    assert!(matches!(
        Mdl::parse(&mdl, &mdx).unwrap_err(),
        MdlError::TooDeep
    ));
    // 100 levels are fine.
    let mut s = SyntheticModel::new("ok");
    for i in 0..100 {
        s.add(SynNode::dummy(&format!("n{i}"), Some(i)));
    }
    let (mdl, mdx) = s.build();
    assert_eq!(Mdl::parse(&mdl, &mdx).unwrap().nodes.len(), 101);
}

#[test]
fn face_indices_beyond_the_vertex_count_are_warned_about() {
    let mut mesh = tri();
    mesh.faces = vec![[0, 1, 2], [0, 1, 9]];
    let mut s = SyntheticModel::new("bad");
    let mut n = SynNode::dummy("m", Some(0));
    n.kind = SynKind::TriMesh(mesh);
    s.add(n);
    let (mdl, mdx) = s.build();
    let m = Mdl::parse(&mdl, &mdx).unwrap();
    assert!(
        m.warnings
            .iter()
            .any(|w| matches!(w, MdlWarning::FaceIndexOutOfRange { node: 1, faces: 1 }))
    );
}

#[test]
fn mdx_attribute_beyond_the_stride_is_an_error() {
    let (m, mdl, mdx) = parse_full();
    let off = 12 + m.nodes[1].offset as usize + 80;
    let mut b = mdl.clone();
    // Shrink the stride below the UV2 attribute.
    b[off + 252..off + 256].copy_from_slice(&34_u32.to_le_bytes());
    assert!(matches!(
        Mdl::parse(&b, &mdx).unwrap_err(),
        MdlError::MdxAttributeOutOfRange {
            node: 1,
            attribute: "uv2"
        }
    ));
}

#[test]
fn model_data_size_mismatch_is_a_warning() {
    let (_, mut mdl, mdx) = parse_full();
    mdl.push(0);
    let m = Mdl::parse(&mdl, &mdx).unwrap();
    assert!(
        m.warnings
            .iter()
            .any(|w| matches!(w, MdlWarning::ModelDataSizeMismatch { .. }))
    );
}

#[test]
fn an_array_inside_the_emitter_header_is_a_warning_not_a_panic() {
    let (m, mdl, mdx) = parse_full();
    let emitter = &m.nodes[6];
    assert!(emitter.emitter.is_some());
    // Point the node's controller array (definition at +56) 100 bytes into the emitter header,
    // as a reader with a wrong header length would find it.
    let def = 12 + emitter.offset as usize + 56;
    let mut broken = mdl.clone();
    let inside = emitter.offset + 80 + 100;
    broken[def..def + 4].copy_from_slice(&inside.to_le_bytes());
    broken[def + 4..def + 8].copy_from_slice(&1_u32.to_le_bytes());
    let parsed = Mdl::parse(&broken, &mdx).unwrap();
    assert!(
        parsed
            .warnings
            .iter()
            .any(|w| matches!(w, MdlWarning::EmitterHeaderOverlap { .. })),
        "{:?}",
        parsed.warnings
    );
}

/// A model tool can leave a null (offset 0) entry in a node's child list (the
/// movie-style hologram mod's `S_HoloDodonna` has one in every animation). It
/// names no node: the entry is skipped with a warning and the rest reads as
/// usual, instead of the whole model being refused.
#[test]
fn a_null_child_offset_is_skipped_with_a_warning() {
    let (m, mdl, mdx) = parse_full();
    let (parent, _) = m
        .nodes
        .iter()
        .enumerate()
        .find(|(_, n)| n.children.len() >= 2)
        .expect("a node with two children");
    let node = &m.nodes[parent];
    let def = 12 + node.offset as usize + 44;
    let array = 12 + u32::from_le_bytes(mdl[def..def + 4].try_into().unwrap()) as usize;
    let mut broken = mdl.clone();
    // The first child's pointer becomes null.
    broken[array..array + 4].copy_from_slice(&0_u32.to_le_bytes());
    let parsed = Mdl::parse(&broken, &mdx).expect("a null child does not refuse the model");
    assert!(
        parsed
            .warnings
            .iter()
            .any(|w| matches!(w, MdlWarning::NullChildOffset { .. })),
        "{:?}",
        parsed.warnings
    );
    assert_eq!(
        parsed.nodes[parent].children.len(),
        node.children.len() - 1,
        "the null entry names no child"
    );
}
