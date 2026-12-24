// SPDX-License-Identifier: GPL-3.0-or-later

//! Fuzz target: an MDL and an MDX from one input.
//!
//! The first two bytes (little endian) say how many of the following bytes are
//! the MDL; the rest is the MDX. Nothing may panic, the timing-only view must
//! agree with the full parse, and a parsed model must satisfy the reader's own
//! invariants (vertex arrays match the vertex count, parents precede children).

#![no_main]

use cotoroid_formats::mdl::{Mdl, ModelTiming};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Some((len, rest)) = data.split_first_chunk::<2>() else {
        return;
    };
    let split = usize::from(u16::from_le_bytes(*len)).min(rest.len());
    let (mdl, mdx) = rest.split_at(split);
    let timing = ModelTiming::parse(mdl);
    let Ok(model) = Mdl::parse(mdl, mdx) else {
        return;
    };
    let timing = timing.expect("a model that parses has parseable timing");
    // Compared through Debug: lengths and times may be NaN, and NaN != NaN.
    assert_eq!(format!("{timing:?}"), format!("{:?}", model.timing()));
    for (i, node) in model.nodes.iter().enumerate() {
        if let Some(p) = node.parent {
            assert!(p < i);
        }
        if let Some(mesh) = &node.mesh {
            let n = usize::from(mesh.vertex_count);
            for len in [mesh.positions.len(), mesh.normals.len(), mesh.uvs[0].len()] {
                assert!(len == 0 || len == n);
            }
        }
        for c in &node.controllers {
            let _ = c.orientation_keys();
            let _ = c.vector_keys();
            let _ = c.scalar_keys();
        }
    }
});
