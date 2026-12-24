// SPDX-License-Identifier: GPL-3.0-or-later

//! A builder of small synthetic binary models, for tests and fixtures.
//!
//! This is not a general model writer: it lays out exactly what the tests
//! need (a node tree with every node type, controllers, one MDX, animations
//! with events) in the KotOR I PC layout (or the KotOR II layout with
//! [`SyntheticModel::k2`]). It shares no code with the reader, so a reader
//! bug and a builder bug cannot cancel out silently: every test states the
//! expected values explicitly.
//!
//! Nothing here contains game data.

use super::{
    FUNC_PTR_K1_PC, FUNC_PTR_K2_PC, NODE_FLAG_AABB, NODE_FLAG_DANGLY, NODE_FLAG_EMITTER,
    NODE_FLAG_HEADER, NODE_FLAG_LIGHT, NODE_FLAG_MESH, NODE_FLAG_REFERENCE, NODE_FLAG_SABER,
    NODE_FLAG_SKIN,
};

/// A controller to write on a node.
#[derive(Debug, Clone, PartialEq)]
pub struct SynController {
    /// Controller type id.
    pub type_id: u32,
    /// Column count as stored (with the Bezier flag if wanted).
    pub column_count: u8,
    /// One time per row.
    pub times: Vec<f32>,
    /// The values, row by row.
    pub values: Vec<f32>,
}

/// Mesh geometry. Attributes that are `None` are left out of the MDX vertex.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SynMesh {
    /// Positions.
    pub positions: Vec<[f32; 3]>,
    /// Normals.
    pub normals: Option<Vec<[f32; 3]>>,
    /// First UV set.
    pub uv1: Option<Vec<[f32; 2]>>,
    /// Second UV set.
    pub uv2: Option<Vec<[f32; 2]>>,
    /// Triangles.
    pub faces: Vec<[u16; 3]>,
    /// Texture 1 resref.
    pub bitmap: String,
    /// Texture 2 (lightmap) resref.
    pub lightmap: String,
    /// The render flag.
    pub render: bool,
}

/// Skin data (the per-vertex weights and the bone tables).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SynSkin {
    /// Four weights per vertex.
    pub weights: Vec<[f32; 4]>,
    /// Four bone indices per vertex.
    pub indices: Vec<[f32; 4]>,
    /// The bone map (one float per model node).
    pub bone_map: Vec<f32>,
    /// Inverse bind rotations (w, x, y, z).
    pub rotations: Vec<[f32; 4]>,
    /// Inverse bind translations.
    pub translations: Vec<[f32; 3]>,
}

/// What a node is.
#[derive(Debug, Clone, PartialEq)]
pub enum SynKind {
    /// A plain node.
    Dummy,
    /// A light with one lens flare.
    Light,
    /// An emitter.
    Emitter,
    /// A reference to another model.
    Reference(String),
    /// A trimesh.
    TriMesh(SynMesh),
    /// A skinned mesh.
    Skin(SynMesh, SynSkin),
    /// A danglymesh with per-vertex constraints.
    Dangly(SynMesh, Vec<f32>),
    /// An AABB mesh; the tree is built over these face indices.
    Aabb(SynMesh, Vec<i32>),
    /// A lightsaber with `n` vertices of raw data.
    Saber(SynMesh),
}

/// A node of a synthetic model.
#[derive(Debug, Clone, PartialEq)]
pub struct SynNode {
    /// Node name.
    pub name: String,
    /// Index of the parent in [`SyntheticModel::nodes`]; `None` for the root.
    pub parent: Option<usize>,
    /// Rest position.
    pub position: [f32; 3],
    /// Rest orientation (w, x, y, z).
    pub orientation: [f32; 4],
    /// The node type and payload.
    pub kind: SynKind,
    /// Controllers.
    pub controllers: Vec<SynController>,
}

impl SynNode {
    /// A dummy node at the origin with identity orientation.
    #[must_use]
    pub fn dummy(name: &str, parent: Option<usize>) -> Self {
        Self {
            name: name.to_owned(),
            parent,
            position: [0.0; 3],
            orientation: [1.0, 0.0, 0.0, 0.0],
            kind: SynKind::Dummy,
            controllers: Vec::new(),
        }
    }
}

/// An animation: its timing, events and one controller list per model node
/// that it animates (by node name).
#[derive(Debug, Clone, PartialEq)]
pub struct SynAnimation {
    /// Animation name.
    pub name: String,
    /// Length in seconds.
    pub length: f32,
    /// Transition time in seconds.
    pub transition: f32,
    /// Animation root name.
    pub root: String,
    /// Events: time and name.
    pub events: Vec<(f32, String)>,
    /// Animated nodes: `(node name, parent index inside this list, controllers)`.
    pub nodes: Vec<(String, Option<usize>, Vec<SynController>)>,
}

/// A whole synthetic model.
#[derive(Debug, Clone, PartialEq)]
pub struct SyntheticModel {
    /// Model name.
    pub name: String,
    /// Supermodel name (`None` writes `null`).
    pub supermodel: Option<String>,
    /// Classification byte.
    pub classification: u8,
    /// The "affected by fog" byte (written as 1 when set).
    pub affected_by_fog: bool,
    /// Animation scale.
    pub animation_scale: f32,
    /// Write the KotOR II layout (8 extra bytes in every mesh header).
    pub k2: bool,
    /// The node tree; `nodes[0]` is the root, parents precede children.
    pub nodes: Vec<SynNode>,
    /// Animations.
    pub animations: Vec<SynAnimation>,
}

impl SyntheticModel {
    /// An empty model with a root dummy node named like the model.
    #[must_use]
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            supermodel: None,
            classification: 0,
            affected_by_fog: false,
            animation_scale: 1.0,
            k2: false,
            nodes: vec![SynNode::dummy(name, None)],
            animations: Vec::new(),
        }
    }

    /// Adds a node and returns its index.
    pub fn add(&mut self, node: SynNode) -> usize {
        self.nodes.push(node);
        self.nodes.len() - 1
    }
}

struct Writer {
    data: Vec<u8>,
    mdx: Vec<u8>,
}

impl Writer {
    fn pos(&self) -> u32 {
        u32::try_from(self.data.len()).unwrap_or(u32::MAX)
    }

    fn u8(&mut self, v: u8) {
        self.data.push(v);
    }

    fn u16(&mut self, v: u16) {
        self.data.extend_from_slice(&v.to_le_bytes());
    }

    fn u32(&mut self, v: u32) {
        self.data.extend_from_slice(&v.to_le_bytes());
    }

    fn i32(&mut self, v: i32) {
        self.data.extend_from_slice(&v.to_le_bytes());
    }

    fn f32(&mut self, v: f32) {
        self.data.extend_from_slice(&v.to_le_bytes());
    }

    fn f32s(&mut self, v: &[f32]) {
        for x in v {
            self.f32(*x);
        }
    }

    fn zeros(&mut self, n: usize) {
        self.data.resize(self.data.len() + n, 0);
    }

    fn fixed(&mut self, s: &str, n: usize) {
        let b = s.as_bytes();
        let take = b.len().min(n);
        self.data.extend_from_slice(&b[..take]);
        self.zeros(n - take);
    }

    fn array_def(&mut self, offset: u32, count: u32) {
        self.u32(offset);
        self.u32(count);
        self.u32(count);
    }

    fn patch_u32(&mut self, at: usize, v: u32) {
        self.data[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }

    fn u32_array(&mut self, v: &[u32]) -> u32 {
        let at = self.pos();
        for x in v {
            self.u32(*x);
        }
        at
    }

    fn f32_array(&mut self, v: &[f32]) -> u32 {
        let at = self.pos();
        self.f32s(v);
        at
    }
}

/// Where the attributes of one mesh sit in its MDX vertex.
struct MdxLayout {
    stride: u32,
    flags: u32,
    positions: i32,
    normals: i32,
    uv1: i32,
    uv2: i32,
    weights: u32,
    indices: u32,
}

fn mdx_layout(mesh: &SynMesh, skin: bool) -> MdxLayout {
    let mut at = 0_i32;
    let mut flags = 0_u32;
    let mut take = |present: bool, size: i32, flag: u32| -> i32 {
        if present {
            let here = at;
            at += size;
            flags |= flag;
            here
        } else {
            -1
        }
    };
    let positions = take(true, 12, 0x01);
    let normals = take(mesh.normals.is_some(), 12, 0x20);
    let uv1 = take(mesh.uv1.is_some(), 8, 0x02);
    let uv2 = take(mesh.uv2.is_some(), 8, 0x04);
    let weights = if skin {
        let here = at;
        at += 16;
        u32::try_from(here).unwrap_or(0)
    } else {
        u32::MAX
    };
    let indices = if skin {
        let here = at;
        at += 16;
        u32::try_from(here).unwrap_or(0)
    } else {
        u32::MAX
    };
    MdxLayout {
        stride: u32::try_from(at).unwrap_or(0),
        flags,
        positions,
        normals,
        uv1,
        uv2,
        weights,
        indices,
    }
}

impl SyntheticModel {
    /// Builds the MDL and MDX bytes.
    ///
    /// # Panics
    ///
    /// On an inconsistent model (a parent that does not precede its child,
    /// an animation node name that is not a model node). This is test-support
    /// code.
    #[must_use]
    pub fn build(&self) -> (Vec<u8>, Vec<u8>) {
        let mut w = Writer {
            data: vec![0; 196],
            mdx: Vec::new(),
        };

        // Names: every model node, in order, then the names that only
        // animations use (tracks for nodes this model does not have).
        let names = self.all_names();
        let mut name_offsets = Vec::new();
        for n in &names {
            name_offsets.push(w.pos());
            w.fixed(n, n.len() + 1);
        }
        let names_at = w.u32_array(&name_offsets);

        // Model tree.
        let root = self.emit_node(&mut w, 0);

        // Animations.
        let mut anim_offsets = Vec::new();
        for a in &self.animations {
            let anim_root = self.emit_anim_tree(&mut w, a);
            let at = w.pos();
            w.u32(if self.k2 {
                FUNC_PTR_K2_PC
            } else {
                FUNC_PTR_K1_PC
            });
            w.u32(0);
            w.fixed(&a.name, 32);
            w.u32(anim_root);
            w.u32(u32::try_from(a.nodes.len()).unwrap_or(0));
            w.zeros(24);
            w.u32(0);
            w.u8(5);
            w.zeros(3);
            w.f32(a.length);
            w.f32(a.transition);
            w.fixed(&a.root, 32);
            w.zeros(16);
            let events_at = w.pos();
            for (t, name) in &a.events {
                w.f32(*t);
                w.fixed(name, 32);
            }
            // The events array def sits in the header, which is already
            // written: patch it in.
            let def_at = usize::try_from(at).unwrap_or(0) + 80 + 4 + 4 + 32;
            w.patch_u32(def_at, events_at);
            w.patch_u32(def_at + 4, u32::try_from(a.events.len()).unwrap_or(0));
            w.patch_u32(def_at + 8, u32::try_from(a.events.len()).unwrap_or(0));
            anim_offsets.push(at);
        }
        let anims_at = w.u32_array(&anim_offsets);

        // Headers.
        let total = w.pos();
        let mdx_len = u32::try_from(w.mdx.len()).unwrap_or(0);
        let mut h = Writer {
            data: Vec::new(),
            mdx: Vec::new(),
        };
        h.u32(if self.k2 {
            FUNC_PTR_K2_PC
        } else {
            FUNC_PTR_K1_PC
        });
        h.u32(0);
        h.fixed(&self.name, 32);
        h.u32(root);
        h.u32(u32::try_from(self.nodes.len()).unwrap_or(0));
        h.zeros(24);
        h.u32(0);
        h.u8(2);
        h.zeros(3);
        h.u8(self.classification);
        h.u8(0);
        h.u8(0);
        h.u8(u8::from(self.affected_by_fog));
        h.u32(0);
        h.array_def(anims_at, u32::try_from(self.animations.len()).unwrap_or(0));
        h.u32(0);
        h.f32s(&[-1.0, -1.0, -1.0, 1.0, 1.0, 1.0]);
        h.f32(1.5);
        h.f32(self.animation_scale);
        h.fixed(self.supermodel.as_deref().unwrap_or("null"), 32);
        h.u32(root);
        h.u32(0);
        h.u32(mdx_len);
        h.u32(0);
        h.array_def(names_at, u32::try_from(names.len()).unwrap_or(0));
        assert_eq!(h.data.len(), 196);
        w.data[..196].copy_from_slice(&h.data);

        let mut mdl = Vec::new();
        mdl.extend_from_slice(&0_u32.to_le_bytes());
        mdl.extend_from_slice(&total.to_le_bytes());
        mdl.extend_from_slice(&mdx_len.to_le_bytes());
        mdl.extend_from_slice(&w.data);
        (mdl, w.mdx)
    }

    /// Node names followed by the animation-only names, without duplicates.
    fn all_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.nodes.iter().map(|n| n.name.clone()).collect();
        for a in &self.animations {
            for (n, _, _) in &a.nodes {
                if !names.contains(n) {
                    names.push(n.clone());
                }
            }
        }
        names
    }

    fn children_of(&self, parent: usize) -> Vec<usize> {
        self.nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| n.parent == Some(parent))
            .map(|(i, _)| i)
            .collect()
    }

    /// Writes a controller list: returns `(key_array_at, key_count,
    /// data_array_at, data_count)`.
    fn emit_controllers(w: &mut Writer, controllers: &[SynController]) -> (u32, u32, u32, u32) {
        let mut data = Vec::new();
        let mut keys = Vec::new();
        for c in controllers {
            let time_index = data.len();
            data.extend_from_slice(&c.times);
            let data_index = data.len();
            data.extend_from_slice(&c.values);
            keys.push((c, time_index, data_index));
        }
        let data_at = w.f32_array(&data);
        let keys_at = w.pos();
        for (c, time_index, data_index) in &keys {
            w.u32(c.type_id);
            w.u16(0xFFFF);
            w.u16(u16::try_from(c.times.len()).unwrap_or(0));
            w.u16(u16::try_from(*time_index).unwrap_or(0));
            w.u16(u16::try_from(*data_index).unwrap_or(0));
            w.u8(c.column_count);
            w.zeros(3);
        }
        (
            keys_at,
            u32::try_from(controllers.len()).unwrap_or(0),
            data_at,
            u32::try_from(data.len()).unwrap_or(0),
        )
    }

    fn emit_node(&self, w: &mut Writer, index: usize) -> u32 {
        let node = &self.nodes[index];
        let mut child_offsets = Vec::new();
        for c in self.children_of(index) {
            assert!(c > index, "a parent must precede its children");
            child_offsets.push(self.emit_node(w, c));
        }
        let (keys_at, key_count, data_at, data_count) =
            Self::emit_controllers(w, &node.controllers);
        let children_at = w.u32_array(&child_offsets);

        // Type-specific data that lives outside the node record.
        let flags: u16;
        let mut extra = Writer {
            data: Vec::new(),
            mdx: Vec::new(),
        };
        // `extra` is written in file order after the 80-byte node header, but
        // its internal pointers are absolute, so arrays are written to `w`
        // first and the headers are assembled afterwards.
        match &node.kind {
            SynKind::Dummy => flags = NODE_FLAG_HEADER,
            SynKind::Light => {
                flags = NODE_FLAG_HEADER | NODE_FLAG_LIGHT;
                let sizes = w.f32_array(&[0.5]);
                let positions = w.f32_array(&[0.25]);
                let shifts = w.f32_array(&[1.0, 0.5, 0.25]);
                let tex_name = w.pos();
                w.fixed("flare01", 12);
                let tex_offsets = w.u32_array(&[tex_name]);
                extra.f32(2.0);
                extra.zeros(12);
                extra.array_def(sizes, 1);
                extra.array_def(positions, 1);
                extra.array_def(shifts, 1);
                extra.array_def(tex_offsets, 1);
                for v in [3_u32, 1, 2, 1, 0, 1, 1] {
                    extra.u32(v);
                }
            }
            SynKind::Emitter => {
                flags = NODE_FLAG_HEADER | NODE_FLAG_EMITTER;
                extra.f32s(&[0.5, 1.0, 2.0]);
                extra.u32(4);
                extra.f32(0.75);
                extra.u32(2);
                extra.u32(3);
                extra.u32(1);
                extra.fixed("Fountain", 32);
                extra.fixed("Normal", 32);
                extra.fixed("Lighten", 32);
                extra.fixed("fx_smoke", 32);
                extra.fixed("chunk", 16);
                extra.u32(1);
                extra.u32(0);
                extra.u16(7);
                extra.u8(1);
                extra.fixed("fx_depth", 32);
                extra.zeros(1);
                extra.u32(0x21);
            }
            SynKind::Reference(model) => {
                flags = NODE_FLAG_HEADER | NODE_FLAG_REFERENCE;
                extra.fixed(model, 32);
                extra.u32(1);
            }
            SynKind::TriMesh(m) => {
                flags = NODE_FLAG_HEADER | NODE_FLAG_MESH;
                self.mesh_header(w, &mut extra, m, None);
            }
            SynKind::Skin(m, s) => {
                flags = NODE_FLAG_HEADER | NODE_FLAG_MESH | NODE_FLAG_SKIN;
                self.mesh_header(w, &mut extra, m, Some(s));
            }
            SynKind::Dangly(m, constraints) => {
                flags = NODE_FLAG_HEADER | NODE_FLAG_MESH | NODE_FLAG_DANGLY;
                self.mesh_header(w, &mut extra, m, None);
                let constraints_at = w.f32_array(constraints);
                let positions: Vec<f32> = m.positions.iter().flatten().copied().collect();
                let positions_at = w.f32_array(&positions);
                extra.array_def(
                    constraints_at,
                    u32::try_from(constraints.len()).unwrap_or(0),
                );
                extra.f32(0.25);
                extra.f32(10.0);
                extra.f32(2.0);
                extra.u32(positions_at);
            }
            SynKind::Aabb(m, faces) => {
                flags = NODE_FLAG_HEADER | NODE_FLAG_MESH | NODE_FLAG_AABB;
                self.mesh_header(w, &mut extra, m, None);
                let root = Self::emit_aabb(w, faces);
                extra.u32(root);
            }
            SynKind::Saber(m) => {
                flags = NODE_FLAG_HEADER | NODE_FLAG_MESH | NODE_FLAG_SABER;
                self.mesh_header(w, &mut extra, m, None);
                let positions: Vec<f32> = m.positions.iter().flatten().copied().collect();
                let uvs: Vec<f32> = m.uv1.iter().flatten().flatten().copied().collect();
                let normals: Vec<f32> = m.normals.iter().flatten().flatten().copied().collect();
                let p = w.f32_array(&positions);
                let t = w.f32_array(&uvs);
                let n = w.f32_array(&normals);
                extra.u32(p);
                extra.u32(t);
                extra.u32(n);
                extra.zeros(8);
            }
        }

        let at = w.pos();
        let node_index = u16::try_from(index).unwrap_or(0);
        w.u16(flags);
        w.u16(node_index);
        w.u16(node_index);
        w.u16(0);
        w.u32(0);
        w.u32(0);
        w.f32s(&node.position);
        w.f32s(&node.orientation);
        w.array_def(children_at, u32::try_from(child_offsets.len()).unwrap_or(0));
        w.array_def(keys_at, key_count);
        w.array_def(data_at, data_count);
        w.data.extend_from_slice(&extra.data);
        at
    }

    fn emit_aabb(w: &mut Writer, faces: &[i32]) -> u32 {
        fn node(w: &mut Writer, left: u32, right: u32, face: i32) -> u32 {
            let at = w.pos();
            w.f32s(&[-1.0, -1.0, -1.0, 1.0, 1.0, 1.0]);
            w.u32(left);
            w.u32(right);
            w.i32(face);
            w.u32(1);
            at
        }
        match faces {
            [] => node(w, 0, 0, -1),
            [one] => node(w, 0, 0, *one),
            _ => {
                let (a, b) = faces.split_at(faces.len() / 2);
                let left = Self::emit_aabb(w, a);
                let right = Self::emit_aabb(w, b);
                node(w, left, right, -1)
            }
        }
    }

    /// Writes the arrays of a mesh (faces, indices, MDX rows) to `w` and its
    /// 332-byte (or 340-byte) header to `extra`; for a skin the 100-byte skin
    /// header follows.
    fn mesh_header(&self, w: &mut Writer, extra: &mut Writer, m: &SynMesh, skin: Option<&SynSkin>) {
        let layout = mdx_layout(m, skin.is_some());
        let n = m.positions.len();
        let mdx_at = u32::try_from(w.mdx.len()).unwrap_or(0);
        for i in 0..n {
            let row_start = w.mdx.len();
            let mut put = |v: &[f32]| {
                for x in v {
                    w.mdx.extend_from_slice(&x.to_le_bytes());
                }
            };
            put(&m.positions[i]);
            if let Some(nr) = &m.normals {
                put(&nr[i]);
            }
            if let Some(uv) = &m.uv1 {
                put(&uv[i]);
            }
            if let Some(uv) = &m.uv2 {
                put(&uv[i]);
            }
            if let Some(s) = skin {
                put(&s.weights[i]);
                put(&s.indices[i]);
            }
            assert_eq!(w.mdx.len() - row_start, layout.stride as usize);
        }

        // Faces.
        let faces_at = w.pos();
        for f in &m.faces {
            w.f32s(&[0.0, 0.0, 1.0]);
            w.f32(0.0);
            w.u32(0);
            w.u16(0xFFFF);
            w.u16(0xFFFF);
            w.u16(0xFFFF);
            w.u16(f[0]);
            w.u16(f[1]);
            w.u16(f[2]);
        }
        let index_values: Vec<u16> = m.faces.iter().flatten().copied().collect();
        let indices_at = w.pos();
        for v in &index_values {
            w.u16(*v);
        }
        let index_count_at = w.u32_array(&[u32::try_from(index_values.len()).unwrap_or(0)]);
        let index_offset_at = w.u32_array(&[indices_at]);
        let inverted_at = w.u32_array(&[0]);
        let positions: Vec<f32> = m.positions.iter().flatten().copied().collect();
        let positions_at = w.f32_array(&positions);

        let skin_arrays = skin.map(|s| {
            let map_at = w.f32_array(&s.bone_map);
            let q: Vec<f32> = s.rotations.iter().flatten().copied().collect();
            let q_at = w.f32_array(&q);
            let t: Vec<f32> = s.translations.iter().flatten().copied().collect();
            let t_at = w.f32_array(&t);
            (map_at, q_at, t_at)
        });

        let e = extra;
        e.zeros(8);
        e.array_def(faces_at, u32::try_from(m.faces.len()).unwrap_or(0));
        e.f32s(&[-1.0, -1.0, -1.0, 1.0, 1.0, 1.0]);
        e.f32(1.5);
        e.f32s(&[0.0, 0.0, 0.0]);
        e.f32s(&[0.8, 0.8, 0.8]);
        e.f32s(&[0.2, 0.2, 0.2]);
        e.u32(0);
        e.fixed(&m.bitmap, 32);
        e.fixed(&m.lightmap, 32);
        e.zeros(24);
        e.array_def(index_count_at, 1);
        e.array_def(index_offset_at, 1);
        e.array_def(inverted_at, 1);
        e.zeros(12 + 8);
        e.u32(0);
        e.f32s(&[0.0; 4]);
        e.u32(layout.stride);
        e.u32(layout.flags);
        e.i32(layout.positions);
        e.i32(layout.normals);
        e.i32(-1);
        e.i32(layout.uv1);
        e.i32(layout.uv2);
        e.i32(-1);
        e.i32(-1);
        e.i32(-1);
        e.i32(-1);
        e.i32(-1);
        e.i32(-1);
        e.u16(u16::try_from(n).unwrap_or(0));
        let textures = u16::from(!m.bitmap.is_empty()) + u16::from(!m.lightmap.is_empty());
        e.u16(textures);
        e.u8(u8::from(!m.lightmap.is_empty()));
        e.u8(0);
        e.u8(0);
        e.u8(1);
        e.u8(0);
        e.u8(u8::from(m.render));
        e.zeros(2);
        e.f32(1.0);
        e.u32(0);
        if self.k2 {
            e.zeros(8);
        }
        e.u32(mdx_at);
        e.u32(positions_at);

        if let (Some(s), Some((map_at, q_at, t_at))) = (skin, skin_arrays) {
            e.zeros(12);
            e.u32(layout.weights);
            e.u32(layout.indices);
            e.u32(map_at);
            e.u32(u32::try_from(s.bone_map.len()).unwrap_or(0));
            e.array_def(q_at, u32::try_from(s.rotations.len()).unwrap_or(0));
            e.array_def(t_at, u32::try_from(s.translations.len()).unwrap_or(0));
            e.zeros(12);
            for i in 0..17_u16 {
                e.u16(i);
            }
            e.zeros(2);
        }
    }

    fn emit_anim_tree(&self, w: &mut Writer, a: &SynAnimation) -> u32 {
        self.emit_anim_node(w, a, 0)
    }

    fn emit_anim_node(&self, w: &mut Writer, a: &SynAnimation, index: usize) -> u32 {
        let (name, _, controllers) = &a.nodes[index];
        let mut child_offsets = Vec::new();
        for (i, (_, parent, _)) in a.nodes.iter().enumerate() {
            if *parent == Some(index) {
                assert!(i > index);
                child_offsets.push(self.emit_anim_node(w, a, i));
            }
        }
        let name_index = self
            .all_names()
            .iter()
            .position(|n| n == name)
            .expect("every animation node name is in the names array");
        let (keys_at, key_count, data_at, data_count) = Self::emit_controllers(w, controllers);
        let children_at = w.u32_array(&child_offsets);
        let at = w.pos();
        w.u16(NODE_FLAG_HEADER);
        w.u16(u16::try_from(name_index).unwrap_or(0));
        w.u16(u16::try_from(name_index).unwrap_or(0));
        w.u16(0);
        w.u32(0);
        w.u32(0);
        w.f32s(&[0.0; 3]);
        w.f32s(&[1.0, 0.0, 0.0, 0.0]);
        w.array_def(children_at, u32::try_from(child_offsets.len()).unwrap_or(0));
        w.array_def(keys_at, key_count);
        w.array_def(data_at, data_count);
        at
    }
}
