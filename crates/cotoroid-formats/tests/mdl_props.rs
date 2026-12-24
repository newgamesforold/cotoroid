// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Property tests for the MDL/MDX reader: arbitrary, mutated and truncated
//! input never panics, and the successful parse of a mutated model keeps the
//! reader's own invariants.
//!
//! Run with `PROPTEST_CASES=100000` for a heavy pass.

use cotoroid_formats::mdl::synthetic::{SynController, SynKind, SynMesh, SynNode, SyntheticModel};
use cotoroid_formats::mdl::{Mdl, ModelTiming};
use proptest::collection::vec;
use proptest::prelude::*;
use proptest::sample::Index;

fn sample_model() -> (Vec<u8>, Vec<u8>) {
    let mut m = SyntheticModel::new("prop");
    let mesh = SynMesh {
        positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        normals: Some(vec![[0.0, 0.0, 1.0]; 3]),
        uv1: Some(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]),
        uv2: None,
        faces: vec![[0, 1, 2]],
        bitmap: "t".into(),
        lightmap: String::new(),
        render: true,
    };
    let mut n = SynNode::dummy("mesh", Some(0));
    n.kind = SynKind::TriMesh(mesh.clone());
    n.controllers = vec![SynController {
        type_id: 8,
        column_count: 3,
        times: vec![0.0],
        values: vec![1.0, 2.0, 3.0],
    }];
    m.add(n);
    let mut a = SynNode::dummy("aabb", Some(0));
    a.kind = SynKind::Aabb(mesh.clone(), vec![0, 0, 0]);
    m.add(a);
    let mut d = SynNode::dummy("dangly", Some(0));
    d.kind = SynKind::Dangly(mesh, vec![0.0, 0.5, 1.0]);
    m.add(d);
    let mut l = SynNode::dummy("light", Some(0));
    l.kind = SynKind::Light;
    m.add(l);
    m.build()
}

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

/// A mutation that changes whole 32-bit words to values likely to matter
/// (offsets, counts) rather than single random bytes.
fn mutate_words(mut bytes: Vec<u8>, edits: &[(Index, u32)]) -> Vec<u8> {
    if bytes.len() >= 4 {
        for (i, v) in edits {
            let at = i.index(bytes.len() - 3);
            bytes[at..at + 4].copy_from_slice(&v.to_le_bytes());
        }
    }
    bytes
}

fn cases() -> u32 {
    std::env::var("PROPTEST_CASES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(256)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(cases()))]

    #[test]
    fn arbitrary_bytes_never_panic(
        mdl in vec(any::<u8>(), 0..600),
        mdx in vec(any::<u8>(), 0..200),
    ) {
        let _ = Mdl::parse(&mdl, &mdx);
        let _ = ModelTiming::parse(&mdl);
    }

    #[test]
    fn arbitrary_bytes_behind_a_valid_header_never_panic(
        tail in vec(any::<u8>(), 0..2000),
    ) {
        // A plausible start (zero word, K1 function pointer) lets the random
        // bytes reach the node and array code instead of failing at the header.
        let (valid, mdx) = sample_model();
        let mut mdl = valid[..208.min(valid.len())].to_vec();
        mdl.extend_from_slice(&tail);
        let _ = Mdl::parse(&mdl, &mdx);
        let _ = ModelTiming::parse(&mdl);
    }

    #[test]
    fn mutated_valid_models_never_panic(
        edits in vec((any::<Index>(), any::<u8>()), 0..12),
        cut in proptest::option::of(any::<Index>()),
        mdx_edits in vec((any::<Index>(), any::<u8>()), 0..6),
        mdx_cut in proptest::option::of(any::<Index>()),
    ) {
        let (mdl, mdx) = sample_model();
        let mdl = mutate(mdl, &edits, cut);
        let mdx = mutate(mdx, &mdx_edits, mdx_cut);
        let _ = Mdl::parse(&mdl, &mdx);
        let _ = ModelTiming::parse(&mdl);
    }

    #[test]
    fn word_mutations_of_offsets_and_counts_never_panic(
        edits in vec((any::<Index>(), prop_oneof![
            Just(0_u32), Just(1), Just(u32::MAX), Just(0x8000_0000), Just(0xFFFF), any::<u32>()
        ]), 1..8),
    ) {
        let (mdl, mdx) = sample_model();
        let mdl = mutate_words(mdl, &edits);
        let _ = Mdl::parse(&mdl, &mdx);
        let _ = ModelTiming::parse(&mdl);
    }

    #[test]
    fn a_parsed_model_is_internally_consistent(
        edits in vec((any::<Index>(), any::<u8>()), 0..4),
    ) {
        let (mdl, mdx) = sample_model();
        let mdl = mutate(mdl, &edits, None);
        if let Ok(m) = Mdl::parse(&mdl, &mdx) {
            for (i, n) in m.nodes.iter().enumerate() {
                if let Some(p) = n.parent {
                    prop_assert!(p < i, "parents precede children");
                    prop_assert!(m.nodes[p].children.contains(&i));
                }
                for &c in &n.children {
                    prop_assert!(c > i && c < m.nodes.len());
                }
                if let Some(mesh) = &n.mesh {
                    let count = usize::from(mesh.vertex_count);
                    for v in [mesh.positions.len(), mesh.normals.len(), mesh.uvs[0].len()] {
                        prop_assert!(v == 0 || v == count);
                    }
                }
                for c in &n.controllers {
                    prop_assert_eq!(c.times.len(), usize::from(c.row_count));
                    prop_assert_eq!(c.values.len(), usize::from(c.row_count) * c.values_per_row());
                }
            }
            // The timing view agrees with the full parse.
            let timing = ModelTiming::parse(&mdl).map(|t| t.animations.len()).ok();
            prop_assert_eq!(timing, Some(m.animations.len()));
        }
    }
}
