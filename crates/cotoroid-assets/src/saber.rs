// SPDX-License-Identifier: GPL-3.0-or-later

//! Lightsaber blade geometry (converter version 12, ADR-0004 section 16).
//!
//! A `saber` MDL node stores no faces. It holds three raw arrays (positions,
//! texture coordinates, normals) of 176 vertices, and the engines build the
//! blade from them: two groups of 21 pieces, each piece 8 vertices and 6
//! faces, with a fixed reordering of the stored vertices. [`synthesize`]
//! follows that construction.
//!
//! The vertex reordering and the piece face table are ported from reone
//! (`src/libs/graphics/format/mdlmdxreader.cpp`, `MdlMdxReader::readMesh`,
//! the `saber` branches; the constants `kNumSaberSegments` and
//! `kNumSaberSegmentVertices` in `include/reone/graphics/types.h` and
//! `kNumSaberPieceFaces` in the reader), commit
//! `9417f636f2d13c7b2f359308525009f286d765c0`. The original notice of reone:
//!
//! * "Copyright (c) 2020-2023 The reone project contributors", licensed under
//!   the GNU General Public License as published by the Free Software
//!   Foundation, either version 3 of the License, or (at your option) any
//!   later version.
//!
//! xoreos (`src/graphics/aurora/model_kotor.cpp`, commit
//! `6774724d5c05e09ce0d01e00b8b62f956ddcb74b`) draws a simpler 16-vertex box
//! instead; it was read for comparison only. See `docs/THIRD_PARTY.md`.

use cotoroid_formats::mdl::Saber;

/// Segments along the blade (reone `kNumSaberSegments`); a group has one piece
/// more than this.
const SEGMENTS: usize = 20;
/// Vertices by which neighbouring pieces advance (reone
/// `kNumSaberSegmentVertices`).
const SEGMENT_VERTICES: usize = 4;
/// Faces in a piece (reone `kNumSaberPieceFaces`).
const PIECE_FACES: usize = 6;
/// Vertices a saber node must store: two groups, each of `SEGMENTS` segments
/// of `SEGMENT_VERTICES` plus one closing 8-vertex piece.
pub const SABER_VERTICES: usize = 2 * (SEGMENTS * SEGMENT_VERTICES + 2 * SEGMENT_VERTICES);

/// The faces of one piece, as indices into the piece's 8 vertices (reone
/// `kSaberPieceFaceIndices`).
const PIECE_FACE_INDICES: [[usize; 3]; PIECE_FACES] = [
    [4, 5, 0],
    [5, 1, 0],
    [5, 6, 1],
    [6, 2, 1],
    [6, 7, 2],
    [7, 3, 2],
];

/// The blade as ordinary mesh arrays, in KotOR axes.
#[derive(Debug, Clone, PartialEq)]
pub struct SaberGeometry {
    /// Positions, `SABER_VERTICES` of them.
    pub positions: Vec<[f32; 3]>,
    /// Normals.
    pub normals: Vec<[f32; 3]>,
    /// First texture-coordinate set.
    pub uvs: Vec<[f32; 2]>,
    /// Triangles over the reordered vertices.
    pub faces: Vec<[u16; 3]>,
}

/// Index into the stored arrays of the vertex at output position `i`
/// (reone's remap: the first 8 stored vertices of each group move to the end
/// of that group).
#[must_use]
pub fn source_index(i: usize) -> usize {
    let group = SEGMENTS * SEGMENT_VERTICES; // 80
    let ring = 2 * SEGMENT_VERTICES; // 8
    if i < group || (group + ring..group + ring + group).contains(&i) {
        i + ring
    } else {
        i - group
    }
}

/// Builds the blade faces and reorders the vertices. Returns `None` when the
/// payload is not a well-formed blade: not exactly [`SABER_VERTICES`] entries
/// in each array, or a non-finite value.
#[must_use]
pub fn synthesize(saber: &Saber) -> Option<SaberGeometry> {
    if saber.positions.len() != SABER_VERTICES
        || saber.normals.len() != SABER_VERTICES
        || saber.uvs.len() != SABER_VERTICES
    {
        return None;
    }
    let finite = saber.positions.iter().flatten().all(|v| v.is_finite())
        && saber.normals.iter().flatten().all(|v| v.is_finite())
        && saber.uvs.iter().flatten().all(|v| v.is_finite());
    if !finite {
        return None;
    }
    let mut positions = Vec::with_capacity(SABER_VERTICES);
    let mut normals = Vec::with_capacity(SABER_VERTICES);
    let mut uvs = Vec::with_capacity(SABER_VERTICES);
    for i in 0..SABER_VERTICES {
        let s = source_index(i);
        positions.push(*saber.positions.get(s)?);
        normals.push(*saber.normals.get(s)?);
        uvs.push(*saber.uvs.get(s)?);
    }
    let mut faces = Vec::with_capacity(2 * (SEGMENTS + 1) * PIECE_FACES);
    let mut offset = 0usize;
    // Right-side pieces.
    for _ in 0..=SEGMENTS {
        for f in PIECE_FACE_INDICES {
            faces.push(face([offset + f[0], offset + f[1], offset + f[2]])?);
        }
        offset += SEGMENT_VERTICES;
    }
    // Left-side pieces, with the winding reversed.
    offset += SEGMENT_VERTICES;
    for _ in 0..=SEGMENTS {
        for f in PIECE_FACE_INDICES {
            faces.push(face([offset + f[2], offset + f[1], offset + f[0]])?);
        }
        offset += SEGMENT_VERTICES;
    }
    Some(SaberGeometry {
        positions,
        normals,
        uvs,
        faces,
    })
}

fn face(v: [usize; 3]) -> Option<[u16; 3]> {
    if v.iter().any(|&i| i >= SABER_VERTICES) {
        return None;
    }
    Some([
        u16::try_from(v[0]).ok()?,
        u16::try_from(v[1]).ok()?,
        u16::try_from(v[2]).ok()?,
    ])
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::float_cmp, clippy::cast_precision_loss)]

    use super::*;

    fn raw() -> Saber {
        Saber {
            positions: (0..SABER_VERTICES).map(|i| [i as f32, 0.0, 0.0]).collect(),
            uvs: (0..SABER_VERTICES).map(|i| [i as f32, 1.0]).collect(),
            normals: (0..SABER_VERTICES).map(|i| [0.0, i as f32, 1.0]).collect(),
        }
    }

    #[test]
    fn a_blade_is_252_faces_over_176_remapped_vertices() {
        let g = synthesize(&raw()).unwrap();
        assert_eq!(g.positions.len(), 176);
        assert_eq!(g.faces.len(), 2 * 21 * 6);
        assert!(g.faces.iter().flatten().all(|&i| usize::from(i) < 176));
        // The remap is a permutation.
        let mut seen = [false; SABER_VERTICES];
        for i in 0..SABER_VERTICES {
            seen[source_index(i)] = true;
        }
        assert!(seen.iter().all(|&s| s));
        // The four ranges of the remap (x holds the source id).
        assert_eq!(g.positions[0][0], 8.0);
        assert_eq!(g.positions[79][0], 87.0);
        assert_eq!(g.positions[80][0], 0.0);
        assert_eq!(g.positions[87][0], 7.0);
        assert_eq!(g.positions[88][0], 96.0);
        assert_eq!(g.positions[167][0], 175.0);
        assert_eq!(g.positions[168][0], 88.0);
        assert_eq!(g.positions[175][0], 95.0);
        // Normals and uvs move with their vertex.
        assert_eq!(g.normals[80][1], 0.0);
        assert_eq!(g.uvs[168][0], 88.0);
    }

    #[test]
    fn the_pieces_of_each_group_use_the_face_table() {
        let g = synthesize(&raw()).unwrap();
        assert_eq!(g.faces[0], [4, 5, 0]);
        assert_eq!(g.faces[5], [7, 3, 2]);
        // The second right piece starts 4 vertices on.
        assert_eq!(g.faces[6], [8, 9, 4]);
        // The last right piece starts at 80.
        assert_eq!(g.faces[20 * 6], [84, 85, 80]);
        // The left group starts at 88 with reversed winding.
        assert_eq!(g.faces[21 * 6], [88, 93, 92]);
        assert_eq!(g.faces[21 * 6 + 5], [90, 91, 95]);
        // The very last face.
        assert_eq!(g.faces[251], [170, 171, 175]);
    }

    #[test]
    fn a_malformed_blade_gives_nothing() {
        let mut short = raw();
        short.positions.pop();
        assert!(synthesize(&short).is_none());
        let mut nan = raw();
        nan.normals[3][1] = f32::NAN;
        assert!(synthesize(&nan).is_none());
        let empty = Saber {
            positions: Vec::new(),
            uvs: Vec::new(),
            normals: Vec::new(),
        };
        assert!(synthesize(&empty).is_none());
    }
}

#[cfg(test)]
mod prop_tests {
    use super::*;
    use proptest::prelude::*;

    fn any_f32() -> impl Strategy<Value = f32> {
        prop_oneof![
            4 => -1000.0f32..1000.0,
            1 => Just(f32::NAN),
            1 => Just(f32::INFINITY),
        ]
    }

    proptest! {
        /// Arbitrary array lengths and values never panic; a result is always
        /// 176 vertices and 252 faces whose indices are in range.
        #[test]
        fn synthesize_never_panics_and_is_well_formed(
            n in prop_oneof![Just(0usize), Just(1), Just(175), Just(176), Just(177), 0usize..400],
            m in prop_oneof![Just(176usize), 0usize..400],
            v in proptest::collection::vec(any_f32(), 3),
        ) {
            let saber = Saber {
                positions: vec![[v[0], v[1], v[2]]; n],
                uvs: vec![[v[0], v[1]]; m],
                normals: vec![[v[1], v[2], v[0]]; n],
            };
            if let Some(g) = synthesize(&saber) {
                prop_assert_eq!(g.positions.len(), SABER_VERTICES);
                prop_assert_eq!(g.faces.len(), 252);
                prop_assert!(g.faces.iter().flatten().all(|&i| usize::from(i) < SABER_VERTICES));
            } else {
                prop_assert!(n != 176 || m != 176 || v.iter().any(|x| !x.is_finite()));
            }
        }
    }
}
