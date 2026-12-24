// SPDX-License-Identifier: GPL-3.0-or-later

//! BWM V1.0 walkmeshes: WOK (area rooms), PWK (placeables) and DWK (doors).
//!
//! A walkmesh is a triangle soup plus the tables used for walking and
//! collision. The byte layout, the reference engines' behaviour and the
//! decisions taken here are in `specs/formats/walkmesh.md`.
//!
//! # What the reader trusts
//!
//! Nothing. Every table is located by an `offset` and a `count` in the
//! header; both are checked in `u64` against the input length **before** any
//! allocation, so a hostile header cannot allocate more than the input is
//! long ([`Walkmesh::parse`]). Beyond that the parse is structural only: the
//! typed model holds the raw values as stored (`f32` as `f32`, indices as the
//! integers they are). Whether the *content* is consistent is a separate
//! question answered by [`Walkmesh::validate`] and
//! [`Walkmesh::validate_with`]; [`Walkmesh::parse_checked`] combines both for
//! callers that need a mesh whose indices are safe to follow.
//!
//! # Round trip
//!
//! [`Walkmesh::to_bytes`] writes the canonical layout (136-byte header, then
//! vertices, face indices, materials, normals, planar distances, AABB nodes,
//! adjacency, edges and perimeters, contiguous, no padding). `parse(write(m))
//! == m` holds for every writable model. A file is byte-identical after
//! `parse` + `to_bytes` exactly when its tables are laid out that way.

use crate::le::Reader;

/// Size of the header.
pub const HEADER_LEN: usize = 136;
/// Largest input accepted.
pub const MAX_INPUT: usize = 64 << 20;
/// Most vertices or faces accepted.
pub const MAX_VERTICES_AND_FACES: u32 = 1 << 22;
/// Most entries accepted in any of the other tables.
pub const MAX_OTHER_ENTRIES: u32 = 3 << 22;
/// Deepest AABB nesting [`Walkmesh::validate`] accepts without a report.
pub const MAX_AABB_DEPTH: u32 = 256;

const VERTEX_LEN: usize = 12;
const FACE_LEN: usize = 12;
const MATERIAL_LEN: usize = 4;
const NORMAL_LEN: usize = 12;
const PLANAR_LEN: usize = 4;
const AABB_LEN: usize = 44;
const ADJACENCY_LEN: usize = 12;
const EDGE_LEN: usize = 8;
const PERIMETER_LEN: usize = 4;

/// Tolerance used by the geometric validation checks.
const TOLERANCE: f64 = 1e-3;

/// Errors from reading or writing a walkmesh.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum WalkmeshError {
    /// The input is larger than [`MAX_INPUT`].
    #[error("BWM: input of {0} bytes is too large")]
    TooLarge(usize),
    /// The input is shorter than the header.
    #[error("BWM: input too short for the header ({len} bytes)")]
    TooShort {
        /// Input length in bytes.
        len: u64,
    },
    /// The signature is not `BWM `.
    #[error("BWM: bad signature {found:?}")]
    BadSignature {
        /// The first four bytes.
        found: [u8; 4],
    },
    /// The version is not `V1.0`.
    #[error("BWM: unsupported version {found:?}")]
    UnsupportedVersion {
        /// Bytes 4..8.
        found: [u8; 4],
    },
    /// The walkmesh type field is neither 0 nor 1.
    #[error("BWM: unknown walkmesh type {0}")]
    UnknownKind(u32),
    /// A table declares more entries than the reader accepts.
    #[error("BWM: {table} declares {count} entries; the limit is {max}")]
    TooManyEntries {
        /// Table name.
        table: &'static str,
        /// Declared count.
        count: u32,
        /// The limit.
        max: u32,
    },
    /// A table extends beyond the end of the input.
    #[error(
        "BWM: {table} (offset {offset}, {count} entries) extends beyond the end of the input ({input_len} bytes)"
    )]
    TableOutOfRange {
        /// Table name.
        table: &'static str,
        /// Declared offset.
        offset: u32,
        /// Declared count.
        count: u32,
        /// Input length in bytes.
        input_len: u64,
    },
    /// A non-empty table starts inside the header.
    #[error("BWM: {table} starts at offset {offset}, inside the {HEADER_LEN}-byte header")]
    TableInsideHeader {
        /// Table name.
        table: &'static str,
        /// Declared offset.
        offset: u32,
    },
    /// The mesh fails a check that makes its indices unsafe to follow
    /// ([`Walkmesh::parse_checked`]).
    #[error("BWM: validation failed: {check} ({count})")]
    Invalid {
        /// The failing check's name.
        check: &'static str,
        /// How many elements failed it.
        count: usize,
    },
    /// A model cannot be written (writer).
    #[error("BWM: cannot write: {0}")]
    Unwritable(&'static str),
}

/// The header's walkmesh type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WalkmeshKind {
    /// Type 0: a placeable or door mesh (PWK, DWK), in object-local space.
    #[default]
    Object,
    /// Type 1: an area (room) mesh (WOK), in area space.
    Area,
}

impl WalkmeshKind {
    /// The raw header value.
    #[must_use]
    pub fn raw(self) -> u32 {
        match self {
            Self::Object => 0,
            Self::Area => 1,
        }
    }

    /// From the raw header value.
    #[must_use]
    pub fn from_raw(v: u32) -> Option<Self> {
        match v {
            0 => Some(Self::Object),
            1 => Some(Self::Area),
            _ => None,
        }
    }
}

/// The four use-hook points of the header.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct UseHooks {
    /// Relative use hooks 1 and 2.
    pub relative: [[f32; 3]; 2],
    /// Absolute use hooks 1 and 2.
    pub absolute: [[f32; 3]; 2],
}

/// One node of the AABB tree, as stored (44 bytes).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AabbNode {
    /// Bounding box minimum.
    pub min: [f32; 3],
    /// Bounding box maximum.
    pub max: [f32; 3],
    /// Face index for a leaf; `-1` for a branch.
    pub face: i32,
    /// Unknown field; both known writers store 4.
    pub unknown: u32,
    /// "Most significant plane" as stored.
    pub most_significant_plane: u32,
    /// Left child, as a node index.
    pub left: u32,
    /// Right child, as a node index.
    pub right: u32,
}

impl AabbNode {
    /// True for a leaf (`face >= 0`).
    #[must_use]
    pub fn is_leaf(&self) -> bool {
        self.face >= 0
    }
}

/// One entry of the edge table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WalkmeshEdge {
    /// `face * 3 + side` over all faces.
    pub index: i32,
    /// Room index (in LYT room order) across the edge, or `-1`.
    pub transition: i32,
}

/// A parsed walkmesh.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Walkmesh {
    /// The header type (area or object).
    pub kind: WalkmeshKind,
    /// The four use-hook points.
    pub use_hooks: UseHooks,
    /// The header position.
    pub position: [f32; 3],
    /// The unknown `u32` at header offset 0x6C.
    pub header_unknown: u32,
    /// Vertices as stored.
    pub vertices: Vec<[f32; 3]>,
    /// Faces: three vertex indices each.
    pub faces: Vec<[u32; 3]>,
    /// Surface material id of each face.
    pub materials: Vec<u32>,
    /// Stored normal of each face.
    pub normals: Vec<[f32; 3]>,
    /// Stored planar distance of each face.
    pub planar_distances: Vec<f32>,
    /// AABB tree nodes; the root is node 0.
    pub aabb: Vec<AabbNode>,
    /// Adjacency rows, one per **walkable** face in face order. A value is
    /// `-1` or `face * 3 + edge`.
    pub adjacency: Vec<[i32; 3]>,
    /// Boundary edges.
    pub edges: Vec<WalkmeshEdge>,
    /// Cumulative end counts into [`Walkmesh::edges`], one per boundary loop.
    pub perimeters: Vec<u32>,
}

/// Locate a table: checks the extent in `u64` and returns its bytes.
fn table<'a>(
    data: &'a [u8],
    name: &'static str,
    offset: u32,
    count: u32,
    element: usize,
    max: u32,
) -> Result<&'a [u8], WalkmeshError> {
    if count > max {
        return Err(WalkmeshError::TooManyEntries {
            table: name,
            count,
            max,
        });
    }
    if count == 0 {
        return Ok(&[]);
    }
    if (offset as usize) < HEADER_LEN {
        return Err(WalkmeshError::TableInsideHeader {
            table: name,
            offset,
        });
    }
    let input_len = data.len() as u64;
    let out_of_range = WalkmeshError::TableOutOfRange {
        table: name,
        offset,
        count,
        input_len,
    };
    let len = u64::from(count) * element as u64;
    if u64::from(offset) + len > input_len {
        return Err(out_of_range);
    }
    let start = offset as usize;
    let end = start + usize::try_from(len).map_err(|_| out_of_range.clone())?;
    data.get(start..end).ok_or(out_of_range)
}

fn read_all<T>(
    bytes: &[u8],
    mut one: impl FnMut(&mut Reader<'_>) -> Option<T>,
    count: usize,
    name: &'static str,
) -> Result<Vec<T>, WalkmeshError> {
    let mut r = Reader::at(bytes, 0);
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        out.push(one(&mut r).ok_or(WalkmeshError::TableOutOfRange {
            table: name,
            offset: 0,
            count: u32::try_from(count).unwrap_or(u32::MAX),
            input_len: bytes.len() as u64,
        })?);
    }
    Ok(out)
}

impl Walkmesh {
    /// An empty mesh of a kind.
    #[must_use]
    pub fn new(kind: WalkmeshKind) -> Self {
        Self {
            kind,
            ..Self::default()
        }
    }

    /// Number of faces.
    #[must_use]
    pub fn face_count(&self) -> usize {
        self.faces.len()
    }

    /// The three corner positions of a face; `None` if the face or one of its
    /// vertex indices is out of range.
    #[must_use]
    pub fn face_vertices(&self, face: usize) -> Option<[[f32; 3]; 3]> {
        let [a, b, c] = *self.faces.get(face)?;
        let v = |i: u32| self.vertices.get(usize::try_from(i).ok()?).copied();
        Some([v(a)?, v(b)?, v(c)?])
    }

    /// Append a face with its material, computing the normal and planar
    /// distance from the vertices (a convenience for synthetic fixtures).
    /// Indices must already exist; an out-of-range index stores zeros.
    pub fn push_face(&mut self, indices: [u32; 3], material: u32) {
        self.faces.push(indices);
        self.materials.push(material);
        let (n, d) = self
            .face_vertices(self.faces.len() - 1)
            .map_or(([0.0; 3], 0.0), |[a, b, c]| plane(a, b, c));
        self.normals.push(n);
        self.planar_distances.push(d);
    }

    /// Parse a walkmesh. Structural checks only; see the module docs.
    ///
    /// # Errors
    ///
    /// A [`WalkmeshError`] for a bad signature, version or type, a header
    /// that is too short, a count above the limits, or a table that does not
    /// fit in the input. Never panics.
    pub fn parse(data: &[u8]) -> Result<Self, WalkmeshError> {
        if data.len() > MAX_INPUT {
            return Err(WalkmeshError::TooLarge(data.len()));
        }
        let too_short = WalkmeshError::TooShort {
            len: data.len() as u64,
        };
        let sig: [u8; 4] = data
            .get(..4)
            .and_then(|s| s.try_into().ok())
            .ok_or_else(|| too_short.clone())?;
        if &sig != b"BWM " {
            return Err(WalkmeshError::BadSignature { found: sig });
        }
        let ver: [u8; 4] = data
            .get(4..8)
            .and_then(|s| s.try_into().ok())
            .ok_or_else(|| too_short.clone())?;
        if &ver != b"V1.0" {
            return Err(WalkmeshError::UnsupportedVersion { found: ver });
        }
        let mut r = Reader::at(data, 8);
        let header = (|| {
            let kind = r.u32()?;
            let use_hooks = UseHooks {
                relative: [r.f32x3()?, r.f32x3()?],
                absolute: [r.f32x3()?, r.f32x3()?],
            };
            let position = r.f32x3()?;
            let vertex_count = r.u32()?;
            let vertex_offset = r.u32()?;
            let face_count = r.u32()?;
            let face_offset = r.u32()?;
            let material_offset = r.u32()?;
            let normal_offset = r.u32()?;
            let planar_offset = r.u32()?;
            let aabb_count = r.u32()?;
            let aabb_offset = r.u32()?;
            let header_unknown = r.u32()?;
            let adjacency_count = r.u32()?;
            let adjacency_offset = r.u32()?;
            let edge_count = r.u32()?;
            let edge_offset = r.u32()?;
            let perimeter_count = r.u32()?;
            let perimeter_offset = r.u32()?;
            Some((
                kind,
                use_hooks,
                position,
                [vertex_count, vertex_offset, face_count, face_offset],
                [material_offset, normal_offset, planar_offset],
                [aabb_count, aabb_offset, header_unknown],
                [adjacency_count, adjacency_offset],
                [edge_count, edge_offset],
                [perimeter_count, perimeter_offset],
            ))
        })()
        .ok_or(too_short)?;
        let (kind, use_hooks, position, vf, mnp, aabb_h, adj_h, edge_h, perim_h) = header;
        let kind = WalkmeshKind::from_raw(kind).ok_or(WalkmeshError::UnknownKind(kind))?;

        let [vertex_count, vertex_offset, face_count, face_offset] = vf;
        let v = table(
            data,
            "vertices",
            vertex_offset,
            vertex_count,
            VERTEX_LEN,
            MAX_VERTICES_AND_FACES,
        )?;
        let f = table(
            data,
            "face indices",
            face_offset,
            face_count,
            FACE_LEN,
            MAX_VERTICES_AND_FACES,
        )?;
        let m = table(
            data,
            "materials",
            mnp[0],
            face_count,
            MATERIAL_LEN,
            MAX_VERTICES_AND_FACES,
        )?;
        let n = table(
            data,
            "normals",
            mnp[1],
            face_count,
            NORMAL_LEN,
            MAX_VERTICES_AND_FACES,
        )?;
        let p = table(
            data,
            "planar distances",
            mnp[2],
            face_count,
            PLANAR_LEN,
            MAX_VERTICES_AND_FACES,
        )?;
        let a = table(
            data,
            "aabb nodes",
            aabb_h[1],
            aabb_h[0],
            AABB_LEN,
            MAX_OTHER_ENTRIES,
        )?;
        let adj = table(
            data,
            "adjacency",
            adj_h[1],
            adj_h[0],
            ADJACENCY_LEN,
            MAX_OTHER_ENTRIES,
        )?;
        let e = table(
            data,
            "edges",
            edge_h[1],
            edge_h[0],
            EDGE_LEN,
            MAX_OTHER_ENTRIES,
        )?;
        let pe = table(
            data,
            "perimeters",
            perim_h[1],
            perim_h[0],
            PERIMETER_LEN,
            MAX_OTHER_ENTRIES,
        )?;

        let us = |c: u32| usize::try_from(c).unwrap_or(usize::MAX);
        Ok(Self {
            kind,
            use_hooks,
            position,
            header_unknown: aabb_h[2],
            vertices: read_all(v, |r| r.f32x3(), us(vertex_count), "vertices")?,
            faces: read_all(
                f,
                |r| Some([r.u32()?, r.u32()?, r.u32()?]),
                us(face_count),
                "face indices",
            )?,
            materials: read_all(m, |r| r.u32(), us(face_count), "materials")?,
            normals: read_all(n, |r| r.f32x3(), us(face_count), "normals")?,
            planar_distances: read_all(p, |r| r.f32(), us(face_count), "planar distances")?,
            aabb: read_all(
                a,
                |r| {
                    Some(AabbNode {
                        min: r.f32x3()?,
                        max: r.f32x3()?,
                        face: r.i32()?,
                        unknown: r.u32()?,
                        most_significant_plane: r.u32()?,
                        left: r.u32()?,
                        right: r.u32()?,
                    })
                },
                us(aabb_h[0]),
                "aabb nodes",
            )?,
            adjacency: read_all(
                adj,
                |r| Some([r.i32()?, r.i32()?, r.i32()?]),
                us(adj_h[0]),
                "adjacency",
            )?,
            edges: read_all(
                e,
                |r| {
                    Some(WalkmeshEdge {
                        index: r.i32()?,
                        transition: r.i32()?,
                    })
                },
                us(edge_h[0]),
                "edges",
            )?,
            perimeters: read_all(pe, |r| r.u32(), us(perim_h[0]), "perimeters")?,
        })
    }

    /// [`Walkmesh::parse`], then reject meshes whose indices are unsafe to
    /// follow: a face vertex index, adjacency value, edge index, AABB leaf
    /// face or AABB child outside its table, or a non-finite coordinate.
    ///
    /// # Errors
    ///
    /// Any [`WalkmeshError`] of [`Walkmesh::parse`], or
    /// [`WalkmeshError::Invalid`] naming the first failing check.
    pub fn parse_checked(data: &[u8]) -> Result<Self, WalkmeshError> {
        let mesh = Self::parse(data)?;
        let v = mesh.validate();
        if let Some((check, count)) = v.index_safety_failures().into_iter().next() {
            return Err(WalkmeshError::Invalid { check, count });
        }
        Ok(mesh)
    }

    /// Serialise in the canonical layout (see the module documentation).
    ///
    /// # Errors
    ///
    /// [`WalkmeshError::Unwritable`] if the per-face tables differ in length
    /// from the face table, a count exceeds the reader's limits, or the file
    /// would not fit 32-bit offsets.
    pub fn to_bytes(&self) -> Result<Vec<u8>, WalkmeshError> {
        let faces = self.faces.len();
        if self.materials.len() != faces
            || self.normals.len() != faces
            || self.planar_distances.len() != faces
        {
            return Err(WalkmeshError::Unwritable(
                "materials, normals and planar distances need one entry per face",
            ));
        }
        let too_many = WalkmeshError::Unwritable("a table exceeds the reader's limits");
        let count = |n: usize, max: u32| {
            u32::try_from(n)
                .ok()
                .filter(|&c| c <= max)
                .ok_or_else(|| too_many.clone())
        };
        let vc = count(self.vertices.len(), MAX_VERTICES_AND_FACES)?;
        let fc = count(faces, MAX_VERTICES_AND_FACES)?;
        let kc = count(self.aabb.len(), MAX_OTHER_ENTRIES)?;
        let wc = count(self.adjacency.len(), MAX_OTHER_ENTRIES)?;
        let mc = count(self.edges.len(), MAX_OTHER_ENTRIES)?;
        let pc = count(self.perimeters.len(), MAX_OTHER_ENTRIES)?;

        let mut pos = HEADER_LEN as u64;
        let mut next = |count: u32, element: usize| {
            let at = pos;
            pos += u64::from(count) * element as u64;
            at
        };
        let vo = next(vc, VERTEX_LEN);
        let fo = next(fc, FACE_LEN);
        let mo = next(fc, MATERIAL_LEN);
        let no = next(fc, NORMAL_LEN);
        let po = next(fc, PLANAR_LEN);
        // Real object meshes (PWK, DWK) store offset 0 for the four trailing
        // tables when they are empty; area meshes store the running position.
        let blank = |count: u32, at: u64| {
            if count == 0 && self.kind == WalkmeshKind::Object {
                0
            } else {
                at
            }
        };
        let ko = next(kc, AABB_LEN);
        let (ko, ao, eo, peo) = (
            blank(kc, ko),
            blank(wc, next(wc, ADJACENCY_LEN)),
            blank(mc, next(mc, EDGE_LEN)),
            blank(pc, next(pc, PERIMETER_LEN)),
        );
        let total = pos;
        let off =
            |v: u64| u32::try_from(v).map_err(|_| WalkmeshError::Unwritable("file exceeds 4 GiB"));
        if total > MAX_INPUT as u64 {
            return Err(WalkmeshError::Unwritable(
                "file exceeds the reader's input limit",
            ));
        }

        let mut out = Vec::with_capacity(usize::try_from(total).unwrap_or(0));
        out.extend_from_slice(b"BWM V1.0");
        out.extend_from_slice(&self.kind.raw().to_le_bytes());
        for h in self
            .use_hooks
            .relative
            .iter()
            .chain(&self.use_hooks.absolute)
        {
            put_f32s(&mut out, h);
        }
        put_f32s(&mut out, &self.position);
        for w in [
            vc,
            off(vo)?,
            fc,
            off(fo)?,
            off(mo)?,
            off(no)?,
            off(po)?,
            kc,
            off(ko)?,
            self.header_unknown,
            wc,
            off(ao)?,
            mc,
            off(eo)?,
            pc,
            off(peo)?,
        ] {
            out.extend_from_slice(&w.to_le_bytes());
        }
        for v in &self.vertices {
            put_f32s(&mut out, v);
        }
        for f in &self.faces {
            for i in f {
                out.extend_from_slice(&i.to_le_bytes());
            }
        }
        for m in &self.materials {
            out.extend_from_slice(&m.to_le_bytes());
        }
        for n in &self.normals {
            put_f32s(&mut out, n);
        }
        put_f32s(&mut out, &self.planar_distances);
        for a in &self.aabb {
            put_f32s(&mut out, &a.min);
            put_f32s(&mut out, &a.max);
            out.extend_from_slice(&a.face.to_le_bytes());
            out.extend_from_slice(&a.unknown.to_le_bytes());
            out.extend_from_slice(&a.most_significant_plane.to_le_bytes());
            out.extend_from_slice(&a.left.to_le_bytes());
            out.extend_from_slice(&a.right.to_le_bytes());
        }
        for row in &self.adjacency {
            for v in row {
                out.extend_from_slice(&v.to_le_bytes());
            }
        }
        for e in &self.edges {
            out.extend_from_slice(&e.index.to_le_bytes());
            out.extend_from_slice(&e.transition.to_le_bytes());
        }
        for p in &self.perimeters {
            out.extend_from_slice(&p.to_le_bytes());
        }
        Ok(out)
    }

    /// Check the content with what the mesh alone can tell: indices in range,
    /// finite numbers, normals and planar distances against the vertices,
    /// adjacency bounds, edge and perimeter bounds, and the AABB tree.
    ///
    /// Checks that need to know which faces are walkable (adjacency
    /// symmetry, rows versus walkable faces, edges on walkable faces) are
    /// left out; see [`Walkmesh::validate_with`].
    #[must_use]
    pub fn validate(&self) -> Validation {
        let mut v = Validation::default();
        self.validate_geometry(&mut v);
        self.validate_adjacency_bounds(&mut v);
        self.validate_edges_and_perimeters(&mut v);
        self.validate_aabb(&mut v, None);
        v
    }

    /// [`Walkmesh::validate`] plus the checks that need the walkable flag of
    /// each surface material. `walkable(material_id)` returns `None` for an
    /// id the surface table does not know (counted, and treated as not
    /// walkable).
    #[must_use]
    pub fn validate_with(&self, walkable: &dyn Fn(u32) -> Option<bool>) -> Validation {
        let mut v = Validation::default();
        self.validate_geometry(&mut v);
        self.validate_adjacency_bounds(&mut v);
        self.validate_edges_and_perimeters(&mut v);

        let mut is_walkable = Vec::with_capacity(self.faces.len());
        for &m in &self.materials {
            match walkable(m) {
                Some(w) => is_walkable.push(w),
                None => {
                    v.unknown_materials += 1;
                    is_walkable.push(false);
                }
            }
        }
        let walkable_faces: Vec<usize> = is_walkable
            .iter()
            .enumerate()
            .filter_map(|(i, &w)| w.then_some(i))
            .collect();
        // Face -> adjacency row.
        let mut row_of = vec![None::<usize>; self.faces.len()];
        for (row, &face) in walkable_faces.iter().enumerate() {
            row_of[face] = Some(row);
        }
        // Object meshes (PWK, DWK) carry no adjacency table at all.
        if (self.kind == WalkmeshKind::Area || !self.adjacency.is_empty())
            && self.adjacency.len() != walkable_faces.len()
        {
            v.adjacency_rows_mismatch += 1;
        }
        // Walkable faces are a prefix of the face list (informational).
        if self.kind == WalkmeshKind::Area
            && walkable_faces
                .iter()
                .enumerate()
                .any(|(row, &face)| row != face)
        {
            v.walkable_faces_not_first += 1;
        }
        for (row, adj) in self.adjacency.iter().enumerate() {
            let Some(&face) = walkable_faces.get(row) else {
                continue;
            };
            for (edge, &value) in adj.iter().enumerate() {
                let Some(target) = adjacency_target(value) else {
                    continue;
                };
                let (nf, ne) = target;
                let own = i32::try_from(face * 3 + edge).unwrap_or(-2);
                if nf >= self.faces.len() {
                    continue; // already counted as out of range
                }
                if nf == face {
                    v.adjacency_to_self += 1;
                }
                let Some(nrow) = row_of[nf] else {
                    v.adjacency_to_unwalkable += 1;
                    continue;
                };
                if self.adjacency.get(nrow).map(|r| r[ne]) != Some(own) {
                    v.adjacency_asymmetric += 1;
                }
            }
        }
        let mut seen_edges = std::collections::BTreeSet::new();
        for e in &self.edges {
            let Some((face, side)) = usize::try_from(e.index)
                .ok()
                .map(|i| (i / 3, i % 3))
                .filter(|&(f, _)| f < self.faces.len())
            else {
                continue; // already counted as out of range
            };
            match row_of[face] {
                None => v.edge_on_unwalkable += 1,
                Some(row) => {
                    if self
                        .adjacency
                        .get(row)
                        .is_some_and(|r| adjacency_target(r[side]).is_some())
                    {
                        v.edge_with_neighbour += 1;
                    }
                }
            }
            seen_edges.insert(e.index);
        }
        for (row, adj) in self.adjacency.iter().enumerate() {
            let Some(&face) = walkable_faces.get(row) else {
                continue;
            };
            for (side, &value) in adj.iter().enumerate() {
                if value == -1 {
                    let idx = i32::try_from(face * 3 + side).unwrap_or(-2);
                    if !seen_edges.contains(&idx) {
                        v.boundary_without_edge += 1;
                    }
                }
            }
        }
        self.validate_aabb(&mut v, Some(&is_walkable));
        v
    }

    fn validate_geometry(&self, v: &mut Validation) {
        v.non_finite_values += self
            .vertices
            .iter()
            .flatten()
            .chain(self.normals.iter().flatten())
            .chain(self.planar_distances.iter())
            .filter(|x| !x.is_finite())
            .count();
        for face in 0..self.faces.len() {
            let Some([a, b, c]) = self.face_vertices(face) else {
                v.face_vertex_out_of_range += 1;
                continue;
            };
            let [ia, ib, ic] = self.faces[face];
            let (n, d) = plane(a, b, c);
            let n64 = n.map(f64::from);
            let area2 = dot(n64, n64).sqrt();
            if ia == ib || ib == ic || ia == ic || area2 == 0.0 || !area2.is_finite() {
                v.degenerate_faces += 1;
                continue;
            }
            let (Some(&sn), Some(&sd)) = (self.normals.get(face), self.planar_distances.get(face))
            else {
                continue;
            };
            if sn == [0.0; 3] {
                // Object meshes (PWK) store no normals at all; on an area mesh a
                // zero normal is a defect.
                if self.kind == WalkmeshKind::Area {
                    v.normals_zero += 1;
                }
                continue;
            }
            let sn64 = sn.map(f64::from);
            let len = dot(sn64, sn64).sqrt();
            if (len - 1.0).abs() > TOLERANCE {
                v.normals_not_unit += 1;
            }
            if dot(sn64, n64) < 1.0 - 10.0 * TOLERANCE {
                v.normals_disagree += 1;
            }
            let expected = -dot(sn64, a.map(f64::from));
            let scale = 1.0_f64.max(expected.abs()).max(f64::from(d).abs());
            if (f64::from(sd) - expected).abs() > TOLERANCE * scale {
                v.planar_distance_mismatch += 1;
            }
        }
    }

    fn validate_adjacency_bounds(&self, v: &mut Validation) {
        for row in &self.adjacency {
            for &value in row {
                if value == -1 {
                    continue;
                }
                match adjacency_target(value) {
                    Some((f, _)) if f < self.faces.len() => {}
                    _ => v.adjacency_out_of_range += 1,
                }
            }
        }
    }

    fn validate_edges_and_perimeters(&self, v: &mut Validation) {
        let mut seen = std::collections::BTreeSet::new();
        for e in &self.edges {
            match usize::try_from(e.index) {
                Ok(i) if i / 3 < self.faces.len() => {
                    if !seen.insert(e.index) {
                        v.edge_duplicates += 1;
                    }
                }
                _ => v.edge_out_of_range += 1,
            }
        }
        let mut prev = 0u32;
        for &p in &self.perimeters {
            if p < prev {
                v.perimeter_decreasing += 1;
            }
            if usize::try_from(p).map_or(true, |p| p > self.edges.len()) {
                v.perimeter_out_of_range += 1;
            }
            prev = p;
        }
        if let Some(&last) = self.perimeters.last()
            && usize::try_from(last) != Ok(self.edges.len())
        {
            v.perimeter_end_not_edge_count += 1;
        }
    }

    fn validate_aabb(&self, v: &mut Validation, walkable: Option<&[bool]>) {
        let faces = self.faces.len();
        if self.aabb.is_empty() {
            if self.kind == WalkmeshKind::Area && faces > 0 {
                v.aabb_missing_on_area += 1;
            }
            return;
        }
        if self.kind == WalkmeshKind::Object {
            v.aabb_on_object_mesh += 1;
        }
        let nodes = self.aabb.len();
        let mut visited = vec![false; nodes];
        let mut cover = vec![0u32; faces];
        let mut stack: Vec<(usize, u32)> = vec![(0, 0)];
        let mut reached = 0usize;
        while let Some((index, depth)) = stack.pop() {
            if visited[index] {
                v.aabb_shared_nodes += 1;
                continue;
            }
            visited[index] = true;
            reached += 1;
            if depth > MAX_AABB_DEPTH {
                v.aabb_too_deep += 1;
                continue;
            }
            let node = self.aabb[index];
            if !node.min.iter().chain(&node.max).all(|x| x.is_finite()) {
                v.non_finite_values += 1;
            }
            if node.face >= 0 {
                match usize::try_from(node.face).ok().filter(|&f| f < faces) {
                    None => v.aabb_leaf_face_out_of_range += 1,
                    Some(f) => {
                        cover[f] += 1;
                        if let Some([a, b, c]) = self.face_vertices(f)
                            && !box_contains(&node, &[a, b, c])
                        {
                            v.aabb_leaf_box_misses_face += 1;
                        }
                    }
                }
            } else if node.face == -1 {
                for child in [node.left, node.right] {
                    let Some(ci) = usize::try_from(child).ok().filter(|&c| c < nodes) else {
                        v.aabb_child_out_of_range += 1;
                        continue;
                    };
                    if ci <= index {
                        v.aabb_child_not_after_parent += 1;
                    }
                    let c = self.aabb[ci];
                    if !box_contains(&node, &[c.min, c.max]) {
                        v.aabb_parent_box_misses_child += 1;
                    }
                    stack.push((ci, depth + 1));
                }
            } else {
                v.aabb_bad_face_value += 1;
            }
        }
        v.aabb_unreachable_nodes += nodes - reached;
        for (f, &c) in cover.iter().enumerate() {
            match c {
                0 => {
                    v.aabb_faces_uncovered += 1;
                    if walkable.is_some_and(|w| w.get(f).copied().unwrap_or(false)) {
                        v.aabb_walkable_faces_uncovered += 1;
                    }
                }
                1 => {}
                _ => v.aabb_faces_multiply_covered += 1,
            }
        }
    }
}

/// `(face, edge)` of an adjacency value, or `None` for a negative one.
fn adjacency_target(value: i32) -> Option<(usize, usize)> {
    let v = usize::try_from(value).ok()?;
    Some((v / 3, v % 3))
}

/// Does `node`'s box contain every point of `points` (with tolerance)?
fn box_contains(node: &AabbNode, points: &[[f32; 3]]) -> bool {
    let tol = TOLERANCE;
    points.iter().all(|p| {
        (0..3).all(|k| {
            f64::from(p[k]) >= f64::from(node.min[k]) - tol
                && f64::from(p[k]) <= f64::from(node.max[k]) + tol
        })
    })
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Unit normal and planar distance of the plane through three points, the way
/// the files store them: `n = normalize((c - b) x (a - b))`, `d = -dot(n, a)`.
/// A degenerate triangle gives a zero normal.
fn plane(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> ([f32; 3], f32) {
    let (a, b, c) = (a.map(f64::from), b.map(f64::from), c.map(f64::from));
    let u = [c[0] - b[0], c[1] - b[1], c[2] - b[2]];
    let w = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let cross = [
        u[1] * w[2] - u[2] * w[1],
        u[2] * w[0] - u[0] * w[2],
        u[0] * w[1] - u[1] * w[0],
    ];
    let len = dot(cross, cross).sqrt();
    if len == 0.0 || !len.is_finite() {
        return ([0.0; 3], 0.0);
    }
    let n = [cross[0] / len, cross[1] / len, cross[2] / len];
    let d = -dot(n, a);
    ([n[0] as f32, n[1] as f32, n[2] as f32], d as f32)
}

fn put_f32s(out: &mut Vec<u8>, values: &[f32]) {
    for v in values {
        out.extend_from_slice(&v.to_le_bytes());
    }
}

/// Counts of the elements that fail each check. All zero means clean.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Validation {
    /// NaN or infinite vertex, normal, planar-distance or AABB values.
    pub non_finite_values: usize,
    /// Faces naming a vertex index `>= vertex count`.
    pub face_vertex_out_of_range: usize,
    /// Faces with a repeated vertex index or zero area.
    pub degenerate_faces: usize,
    /// Area-mesh faces whose stored normal is the zero vector (object
    /// meshes, which store none, are exempt).
    pub normals_zero: usize,
    /// Stored normals whose length differs from 1 by more than 1e-3.
    pub normals_not_unit: usize,
    /// Stored normals that disagree with the vertices' cross product.
    pub normals_disagree: usize,
    /// Stored planar distances that differ from `-dot(n, v0)`.
    pub planar_distance_mismatch: usize,
    /// Adjacency values that are neither `-1` nor `face*3+edge` with
    /// `face < face count`.
    pub adjacency_out_of_range: usize,
    /// Edge entries whose face is outside the face table, or negative.
    pub edge_out_of_range: usize,
    /// Edge entries repeating an earlier index.
    pub edge_duplicates: usize,
    /// Perimeter values smaller than the one before.
    pub perimeter_decreasing: usize,
    /// Perimeter values larger than the edge count.
    pub perimeter_out_of_range: usize,
    /// The last perimeter value differs from the edge count (0 or 1).
    pub perimeter_end_not_edge_count: usize,
    /// No AABB tree on an area mesh with faces (0 or 1).
    pub aabb_missing_on_area: usize,
    /// An AABB tree on an object mesh (0 or 1).
    pub aabb_on_object_mesh: usize,
    /// Nodes reached more than once (a shared node or a cycle).
    pub aabb_shared_nodes: usize,
    /// Nodes deeper than [`MAX_AABB_DEPTH`].
    pub aabb_too_deep: usize,
    /// Nodes not reachable from the root.
    pub aabb_unreachable_nodes: usize,
    /// Leaves naming a face outside the face table.
    pub aabb_leaf_face_out_of_range: usize,
    /// Nodes whose face value is neither `-1` nor a face index (`< -1`).
    pub aabb_bad_face_value: usize,
    /// Branch children outside the node table.
    pub aabb_child_out_of_range: usize,
    /// Branch children whose index is not greater than the parent's.
    pub aabb_child_not_after_parent: usize,
    /// Leaves whose box does not contain their triangle.
    pub aabb_leaf_box_misses_face: usize,
    /// Branches whose box does not contain a child's box.
    pub aabb_parent_box_misses_child: usize,
    /// Faces no leaf names.
    pub aabb_faces_uncovered: usize,
    /// Faces more than one leaf names.
    pub aabb_faces_multiply_covered: usize,
    /// Faces with a material id the surface table does not know
    /// ([`Walkmesh::validate_with`] only).
    pub unknown_materials: usize,
    /// Adjacency row count differs from the number of walkable faces (0 or 1;
    /// `validate_with` only).
    pub adjacency_rows_mismatch: usize,
    /// Walkable faces are not the first faces (0 or 1; informational;
    /// `validate_with` only).
    pub walkable_faces_not_first: usize,
    /// Adjacency entries pointing at their own face (`validate_with` only).
    pub adjacency_to_self: usize,
    /// Adjacency entries pointing at a non-walkable face (`validate_with`
    /// only).
    pub adjacency_to_unwalkable: usize,
    /// Adjacency entries whose neighbour does not point back
    /// (`validate_with` only).
    pub adjacency_asymmetric: usize,
    /// Edge entries on a non-walkable face (`validate_with` only).
    pub edge_on_unwalkable: usize,
    /// Edge entries whose adjacency value names a neighbour
    /// (`validate_with` only).
    pub edge_with_neighbour: usize,
    /// Walkable edges with adjacency `-1` and no edge entry
    /// (`validate_with` only).
    pub boundary_without_edge: usize,
    /// Walkable faces no leaf names (`validate_with` only).
    pub aabb_walkable_faces_uncovered: usize,
}

impl Validation {
    /// Every check as `(name, count)`, in a fixed order.
    #[must_use]
    pub fn counters(&self) -> Vec<(&'static str, usize)> {
        vec![
            ("non-finite-values", self.non_finite_values),
            ("face-vertex-out-of-range", self.face_vertex_out_of_range),
            ("degenerate-faces", self.degenerate_faces),
            ("normals-zero", self.normals_zero),
            ("normals-not-unit", self.normals_not_unit),
            ("normals-disagree", self.normals_disagree),
            ("planar-distance-mismatch", self.planar_distance_mismatch),
            ("adjacency-out-of-range", self.adjacency_out_of_range),
            ("edge-out-of-range", self.edge_out_of_range),
            ("edge-duplicates", self.edge_duplicates),
            ("perimeter-decreasing", self.perimeter_decreasing),
            ("perimeter-out-of-range", self.perimeter_out_of_range),
            (
                "perimeter-end-not-edge-count",
                self.perimeter_end_not_edge_count,
            ),
            ("aabb-missing-on-area", self.aabb_missing_on_area),
            ("aabb-on-object-mesh", self.aabb_on_object_mesh),
            ("aabb-shared-nodes", self.aabb_shared_nodes),
            ("aabb-too-deep", self.aabb_too_deep),
            ("aabb-unreachable-nodes", self.aabb_unreachable_nodes),
            (
                "aabb-leaf-face-out-of-range",
                self.aabb_leaf_face_out_of_range,
            ),
            ("aabb-bad-face-value", self.aabb_bad_face_value),
            ("aabb-child-out-of-range", self.aabb_child_out_of_range),
            (
                "aabb-child-not-after-parent",
                self.aabb_child_not_after_parent,
            ),
            ("aabb-leaf-box-misses-face", self.aabb_leaf_box_misses_face),
            (
                "aabb-parent-box-misses-child",
                self.aabb_parent_box_misses_child,
            ),
            ("aabb-faces-uncovered", self.aabb_faces_uncovered),
            (
                "aabb-faces-multiply-covered",
                self.aabb_faces_multiply_covered,
            ),
            ("unknown-materials", self.unknown_materials),
            ("adjacency-rows-mismatch", self.adjacency_rows_mismatch),
            ("walkable-faces-not-first", self.walkable_faces_not_first),
            ("adjacency-to-self", self.adjacency_to_self),
            ("adjacency-to-unwalkable", self.adjacency_to_unwalkable),
            ("adjacency-asymmetric", self.adjacency_asymmetric),
            ("edge-on-unwalkable", self.edge_on_unwalkable),
            ("edge-with-neighbour", self.edge_with_neighbour),
            ("boundary-without-edge", self.boundary_without_edge),
            (
                "aabb-walkable-faces-uncovered",
                self.aabb_walkable_faces_uncovered,
            ),
        ]
    }

    /// The checks with a non-zero count.
    #[must_use]
    pub fn failures(&self) -> Vec<(&'static str, usize)> {
        self.counters()
            .into_iter()
            .filter(|&(_, n)| n > 0)
            .collect()
    }

    /// True if no check failed.
    #[must_use]
    pub fn is_clean(&self) -> bool {
        self.failures().is_empty()
    }

    /// The failing checks that make an index unsafe to follow (the set
    /// [`Walkmesh::parse_checked`] rejects).
    #[must_use]
    pub fn index_safety_failures(&self) -> Vec<(&'static str, usize)> {
        [
            ("non-finite-values", self.non_finite_values),
            ("face-vertex-out-of-range", self.face_vertex_out_of_range),
            ("adjacency-out-of-range", self.adjacency_out_of_range),
            ("edge-out-of-range", self.edge_out_of_range),
            (
                "aabb-leaf-face-out-of-range",
                self.aabb_leaf_face_out_of_range,
            ),
            ("aabb-child-out-of-range", self.aabb_child_out_of_range),
            ("aabb-shared-nodes", self.aabb_shared_nodes),
            ("aabb-too-deep", self.aabb_too_deep),
        ]
        .into_iter()
        .filter(|&(_, n)| n > 0)
        .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// Two triangles forming a unit square in the XY plane, both walkable
    /// (material 1), sharing the diagonal; one leaf each under a root.
    fn square() -> Walkmesh {
        let mut m = Walkmesh::new(WalkmeshKind::Area);
        m.position = [1.0, 2.0, 3.0];
        m.vertices = vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
        ];
        m.push_face([0, 1, 2], 1);
        m.push_face([0, 2, 3], 1);
        // Face 0 edges: 0-1 (0), 1-2 (1), 2-0 (2). Face 1 edges: 0-2 (0), 2-3 (1), 3-0 (2).
        // Face 0 edge 2 (2-0) meets face 1 edge 0 (0-2).
        m.adjacency = vec![[-1, -1, 3], [2, -1, -1]];
        m.edges = vec![
            WalkmeshEdge {
                index: 0,
                transition: -1,
            },
            WalkmeshEdge {
                index: 1,
                transition: 7,
            },
            WalkmeshEdge {
                index: 4,
                transition: -1,
            },
            WalkmeshEdge {
                index: 5,
                transition: -1,
            },
        ];
        m.perimeters = vec![4];
        let boxed = |lo: [f32; 3], hi: [f32; 3], face, left, right| AabbNode {
            min: lo,
            max: hi,
            face,
            unknown: 4,
            most_significant_plane: 0,
            left,
            right,
        };
        m.aabb = vec![
            boxed([0.0; 3], [1.0, 1.0, 0.0], -1, 1, 2),
            boxed([0.0; 3], [1.0, 1.0, 0.0], 0, 0, 0),
            boxed([0.0; 3], [1.0, 1.0, 0.0], 1, 0, 0),
        ];
        m
    }

    fn walkable(m: u32) -> Option<bool> {
        match m {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }

    #[test]
    fn canonical_round_trip_and_size_formula() {
        let m = square();
        let bytes = m.to_bytes().unwrap();
        // 136 + 12V + 32F + 44K + 12W + 8M + 4P
        assert_eq!(
            bytes.len(),
            136 + 12 * 4 + 32 * 2 + 44 * 3 + 12 * 2 + 8 * 4 + 4
        );
        let back = Walkmesh::parse(&bytes).unwrap();
        assert_eq!(back, m);
        assert_eq!(back.to_bytes().unwrap(), bytes);
        assert_eq!(Walkmesh::parse_checked(&bytes).unwrap(), m);
    }

    #[test]
    fn header_fields_are_where_the_spec_says() {
        let bytes = square().to_bytes().unwrap();
        let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        assert_eq!(&bytes[..8], b"BWM V1.0");
        assert_eq!(word(0x08), 1);
        assert_eq!(
            f32::from_le_bytes(bytes[0x3C..0x40].try_into().unwrap()),
            1.0
        );
        assert_eq!(word(0x48), 4); // vertex count
        assert_eq!(word(0x4C), 136); // vertex offset
        assert_eq!(word(0x50), 2); // face count
        assert_eq!(word(0x54), 136 + 48); // face offset
        assert_eq!(word(0x64), 3); // aabb count
        assert_eq!(word(0x70), 2); // adjacency count
        assert_eq!(word(0x78), 4); // edge count
        assert_eq!(word(0x80), 1); // perimeter count
    }

    #[test]
    fn object_meshes_write_zero_offsets_for_empty_trailing_tables() {
        let mut m = Walkmesh::new(WalkmeshKind::Object);
        m.vertices = vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        m.push_face([0, 1, 2], 1);
        let bytes = m.to_bytes().unwrap();
        let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        assert_eq!(bytes.len(), 136 + 36 + 32);
        assert_eq!(
            (word(0x68), word(0x74), word(0x7C), word(0x84)),
            (0, 0, 0, 0)
        );
        assert_eq!(word(0x54), 136 + 36, "face table follows the vertices");
        assert_eq!(Walkmesh::parse(&bytes).unwrap(), m);
        // Area meshes store the running position instead.
        let mut area = m.clone();
        area.kind = WalkmeshKind::Area;
        let bytes = area.to_bytes().unwrap();
        let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        assert_eq!(word(0x68), bytes.len() as u32);
        assert_eq!(word(0x84), bytes.len() as u32);
    }

    #[test]
    fn zero_normals_are_a_defect_on_area_meshes_only() {
        let mut m = square();
        m.normals[0] = [0.0; 3];
        assert_eq!(m.validate().normals_zero, 1);
        m.kind = WalkmeshKind::Object;
        m.aabb.clear();
        let v = m.validate();
        assert_eq!(v.normals_zero, 0);
        assert_eq!(v.normals_not_unit, 0);
        // No adjacency table on an object mesh is not a mismatch.
        m.adjacency.clear();
        m.edges.clear();
        m.perimeters.clear();
        assert_eq!(m.validate_with(&walkable).adjacency_rows_mismatch, 0);
    }

    #[test]
    fn a_consistent_mesh_validates_clean() {
        let m = square();
        assert_eq!(m.validate().failures(), []);
        assert_eq!(m.validate_with(&walkable).failures(), []);
    }

    #[test]
    fn push_face_computes_the_plane_the_way_files_store_it() {
        let m = square();
        // Counter-clockwise in XY gives an upward normal.
        assert_eq!(m.normals[0], [0.0, 0.0, 1.0]);
        assert_eq!(m.planar_distances[0], 0.0);
    }

    #[test]
    fn structural_errors() {
        let good = square().to_bytes().unwrap();
        assert!(matches!(
            Walkmesh::parse(&good[..100]),
            Err(WalkmeshError::TooShort { .. })
        ));
        assert!(matches!(
            Walkmesh::parse(b"BWM"),
            Err(WalkmeshError::TooShort { .. })
        ));
        let mut b = good.clone();
        b[0] = b'X';
        assert!(matches!(
            Walkmesh::parse(&b),
            Err(WalkmeshError::BadSignature { .. })
        ));
        let mut b = good.clone();
        b[4..8].copy_from_slice(b"V1.1");
        assert!(matches!(
            Walkmesh::parse(&b),
            Err(WalkmeshError::UnsupportedVersion { .. })
        ));
        let mut b = good.clone();
        b[8..12].copy_from_slice(&7u32.to_le_bytes());
        assert_eq!(Walkmesh::parse(&b), Err(WalkmeshError::UnknownKind(7)));
        // Vertex count that cannot fit.
        let mut b = good.clone();
        b[0x48..0x4C].copy_from_slice(&1_000_000u32.to_le_bytes());
        assert!(matches!(
            Walkmesh::parse(&b),
            Err(WalkmeshError::TableOutOfRange {
                table: "vertices",
                ..
            })
        ));
        let mut b = good.clone();
        b[0x48..0x4C].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(matches!(
            Walkmesh::parse(&b),
            Err(WalkmeshError::TooManyEntries {
                table: "vertices",
                ..
            })
        ));
        // Offset overflowing u32 arithmetic.
        let mut b = good.clone();
        b[0x4C..0x50].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(matches!(
            Walkmesh::parse(&b),
            Err(WalkmeshError::TableOutOfRange { .. })
        ));
        // Table inside the header.
        let mut b = good.clone();
        b[0x4C..0x50].copy_from_slice(&8u32.to_le_bytes());
        assert!(matches!(
            Walkmesh::parse(&b),
            Err(WalkmeshError::TableInsideHeader { .. })
        ));
        // Truncated tail.
        assert!(matches!(
            Walkmesh::parse(&good[..good.len() - 1]),
            Err(WalkmeshError::TableOutOfRange {
                table: "perimeters",
                ..
            })
        ));
    }

    #[test]
    fn empty_tables_ignore_their_offsets() {
        let mut m = Walkmesh::new(WalkmeshKind::Object);
        let mut bytes = m.to_bytes().unwrap();
        assert_eq!(bytes.len(), HEADER_LEN);
        for at in [0x4C, 0x54, 0x58, 0x5C, 0x60, 0x68, 0x74, 0x7C, 0x84] {
            bytes[at..at + 4].copy_from_slice(&0xFFFF_FFF0u32.to_le_bytes());
        }
        m.header_unknown = 0;
        assert_eq!(Walkmesh::parse(&bytes).unwrap(), m);
    }

    #[test]
    fn validation_finds_each_planted_defect() {
        // Bad vertex index.
        let mut m = square();
        m.faces[1][2] = 99;
        let v = m.validate();
        assert_eq!(v.face_vertex_out_of_range, 1);
        assert!(Walkmesh::parse_checked(&m.to_bytes().unwrap()).is_err());

        // Degenerate face.
        let mut m = square();
        m.faces[1] = [0, 0, 3];
        assert_eq!(m.validate().degenerate_faces, 1);

        // Normal / planar distance.
        let mut m = square();
        m.normals[0] = [0.0, 0.0, 2.0];
        m.planar_distances[1] = 5.0;
        let v = m.validate();
        assert_eq!(v.normals_not_unit, 1);
        assert_eq!(v.planar_distance_mismatch, 1);
        let mut m = square();
        m.normals[0] = [0.0, 0.0, -1.0];
        assert_eq!(m.validate().normals_disagree, 1);

        // Non-finite.
        let mut m = square();
        m.vertices[0][0] = f32::NAN;
        assert!(m.validate().non_finite_values >= 1);

        // Adjacency out of range, asymmetric, to unwalkable.
        let mut m = square();
        m.adjacency[0][0] = 30;
        m.adjacency[1][1] = -5;
        assert_eq!(m.validate().adjacency_out_of_range, 2);
        let mut m = square();
        m.adjacency[1][0] = -1;
        assert_eq!(m.validate_with(&walkable).adjacency_asymmetric, 1);
        let mut m = square();
        m.materials[1] = 0;
        let v = m.validate_with(&walkable);
        assert_eq!(v.adjacency_to_unwalkable, 1);
        assert_eq!(v.adjacency_rows_mismatch, 1);
        let mut m = square();
        m.adjacency[0][2] = 0;
        assert_eq!(m.validate_with(&walkable).adjacency_to_self, 1);

        // Unknown material id.
        let mut m = square();
        m.materials[0] = 77;
        assert_eq!(m.validate_with(&walkable).unknown_materials, 1);

        // Edges and perimeters.
        let mut m = square();
        m.edges.push(WalkmeshEdge {
            index: 99,
            transition: -1,
        });
        m.edges.push(WalkmeshEdge {
            index: -3,
            transition: -1,
        });
        m.edges.push(WalkmeshEdge {
            index: 0,
            transition: -1,
        });
        let v = m.validate();
        assert_eq!(v.edge_out_of_range, 2);
        assert_eq!(v.edge_duplicates, 1);
        let mut m = square();
        m.perimeters = vec![3, 2, 40];
        let v = m.validate();
        assert_eq!(v.perimeter_decreasing, 1);
        assert_eq!(v.perimeter_out_of_range, 1);
        assert_eq!(v.perimeter_end_not_edge_count, 1);
        let mut m = square();
        m.edges[2].index = 2; // face 0 side 2 has a neighbour
        assert_eq!(m.validate_with(&walkable).edge_with_neighbour, 1);
        let mut m = square();
        m.edges.pop();
        assert_eq!(m.validate_with(&walkable).boundary_without_edge, 1);
    }

    #[test]
    fn validation_finds_aabb_defects() {
        let mut m = square();
        m.aabb[1].face = 5;
        let v = m.validate();
        assert_eq!(v.aabb_leaf_face_out_of_range, 1);
        assert_eq!(v.aabb_faces_uncovered, 1);

        let mut m = square();
        m.aabb[2].face = 0; // face 0 twice, face 1 never
        let v = m.validate();
        assert_eq!(v.aabb_faces_multiply_covered, 1);
        assert_eq!(v.aabb_faces_uncovered, 1);
        assert_eq!(m.validate_with(&walkable).aabb_walkable_faces_uncovered, 1);

        let mut m = square();
        m.aabb[0].right = 9;
        assert_eq!(m.validate().aabb_child_out_of_range, 1);
        assert_eq!(m.validate().aabb_unreachable_nodes, 1);

        // A cycle: both children point back at the root.
        let mut m = square();
        m.aabb[0].left = 0;
        m.aabb[0].right = 0;
        let v = m.validate();
        assert!(v.aabb_shared_nodes >= 1);
        assert!(v.aabb_child_not_after_parent >= 1);

        let mut m = square();
        m.aabb[1].max = [0.1, 0.1, 0.0];
        assert_eq!(m.validate().aabb_leaf_box_misses_face, 1);
        let mut m = square();
        m.aabb[0].max = [0.5, 0.5, 0.0];
        assert!(m.validate().aabb_parent_box_misses_child >= 1);
        let mut m = square();
        m.aabb[2].face = -7;
        assert_eq!(m.validate().aabb_bad_face_value, 1);
        let mut m = square();
        m.aabb.clear();
        assert_eq!(m.validate().aabb_missing_on_area, 1);
        let mut m = square();
        m.kind = WalkmeshKind::Object;
        assert_eq!(m.validate().aabb_on_object_mesh, 1);
    }

    #[test]
    fn deep_chain_is_reported_not_recursed() {
        // A degenerate tree of 300 nested branches ending in one leaf.
        let mut m = square();
        let n = 300usize;
        m.aabb = (0..n)
            .map(|i| AabbNode {
                min: [0.0; 3],
                max: [1.0, 1.0, 0.0],
                face: if i + 1 == n { 0 } else { -1 },
                unknown: 4,
                most_significant_plane: 0,
                left: u32::try_from(i + 1).unwrap(),
                right: u32::try_from(i + 1).unwrap(),
            })
            .collect();
        let v = m.validate();
        assert!(v.aabb_too_deep >= 1 || v.aabb_shared_nodes >= 1);
    }

    #[test]
    fn writer_rejects_inconsistent_models() {
        let mut m = square();
        m.materials.pop();
        assert!(matches!(m.to_bytes(), Err(WalkmeshError::Unwritable(_))));
    }

    #[test]
    fn parse_never_panics_on_a_hostile_header() {
        let mut data = vec![0u8; HEADER_LEN];
        data[..8].copy_from_slice(b"BWM V1.0");
        for w in (12..HEADER_LEN).step_by(4) {
            data[w..w + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        }
        data[8..12].copy_from_slice(&1u32.to_le_bytes());
        assert!(Walkmesh::parse(&data).is_err());
    }

    fn arb_mesh() -> impl Strategy<Value = Walkmesh> {
        let f = || -100.0f32..100.0f32;
        (
            proptest::bool::ANY,
            proptest::collection::vec([f(), f(), f()], 0..8),
            proptest::collection::vec(([0u32..10, 0u32..10, 0u32..10], 0u32..5), 0..8),
            proptest::collection::vec(
                (-1i32..8, any::<u32>(), any::<u32>(), 0u32..10, 0u32..10),
                0..6,
            ),
            proptest::collection::vec([-1i32..40, -1i32..40, -1i32..40], 0..6),
            proptest::collection::vec((-1i32..40, -1i32..10), 0..6),
            proptest::collection::vec(0u32..10, 0..4),
            any::<u32>(),
            [f(), f(), f()],
        )
            .prop_map(
                |(area, vertices, faces, aabb, adjacency, edges, perimeters, unknown, position)| {
                    let mut m = Walkmesh::new(if area {
                        WalkmeshKind::Area
                    } else {
                        WalkmeshKind::Object
                    });
                    m.vertices = vertices;
                    for (idx, mat) in faces {
                        m.push_face(idx, mat);
                    }
                    m.aabb = aabb
                        .into_iter()
                        .map(|(face, u, msp, left, right)| AabbNode {
                            min: [0.0; 3],
                            max: [1.0; 3],
                            face,
                            unknown: u,
                            most_significant_plane: msp,
                            left,
                            right,
                        })
                        .collect();
                    m.adjacency = adjacency;
                    m.edges = edges
                        .into_iter()
                        .map(|(index, transition)| WalkmeshEdge { index, transition })
                        .collect();
                    m.perimeters = perimeters;
                    m.header_unknown = unknown;
                    m.position = position;
                    m
                },
            )
    }

    proptest! {
        #[test]
        fn parse_never_panics(data in proptest::collection::vec(any::<u8>(), 0..400)) {
            let _ = Walkmesh::parse(&data);
        }

        #[test]
        fn parse_with_a_valid_signature_never_panics(
            tail in proptest::collection::vec(any::<u8>(), 0..600),
            kind in 0u32..3,
        ) {
            let mut data = b"BWM V1.0".to_vec();
            data.extend_from_slice(&kind.to_le_bytes());
            data.extend_from_slice(&tail);
            if let Ok(m) = Walkmesh::parse(&data) {
                let _ = m.validate();
                let _ = m.validate_with(&walkable);
            }
        }

        #[test]
        fn mutated_valid_files_never_panic(
            mesh in arb_mesh(),
            flips in proptest::collection::vec((any::<usize>(), any::<u8>()), 0..8),
        ) {
            let mut bytes = mesh.to_bytes().unwrap();
            for (at, v) in flips {
                let len = bytes.len();
                bytes[at % len] = v;
            }
            if let Ok(m) = Walkmesh::parse(&bytes) {
                let _ = m.validate();
                let _ = m.validate_with(&walkable);
                let _ = m.to_bytes();
            }
        }

        #[test]
        fn write_parse_round_trip(mesh in arb_mesh()) {
            let bytes = mesh.to_bytes().unwrap();
            let back = Walkmesh::parse(&bytes).unwrap();
            prop_assert_eq!(&back, &mesh);
            prop_assert_eq!(back.to_bytes().unwrap(), bytes);
            // Validation of arbitrary (inconsistent) content must not panic.
            let _ = mesh.validate();
            let _ = mesh.validate_with(&walkable);
        }
    }
}
