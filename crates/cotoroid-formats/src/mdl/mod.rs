// SPDX-License-Identifier: GPL-3.0-or-later

//! Binary MDL models with their companion MDX vertex files.
//!
//! A KotOR model is two files: the **MDL** holds the headers, the node tree,
//! controllers, animations, face lists and small arrays; the **MDX** holds the
//! interleaved per-vertex data (positions, normals, UVs, bone weights, ...) of
//! every mesh, addressed by an offset and a stride stored in the MDL.
//!
//! [`Mdl::parse`] reads both. [`ModelTiming::parse`] reads only the headers and
//! the animation records of an MDL (no node tree, no geometry, no MDX): that is
//! the timing source the core needs, which must work without any frontend or
//! geometry (see `docs/PLAN.md` section 4, Layer C).
//!
//! Layout and decisions are written up in `specs/formats/mdl-mdx.md`. The
//! reader is an original implementation written from the layout xoreos, reone
//! and KotOR.js agree on; no reference code was ported.
//!
//! # Robustness
//!
//! Every count and offset in the file is untrusted. Array extents are checked
//! against the input length (in `u64`) before anything is allocated; node
//! counts, tree depth, vertex and face totals and the total number of
//! controller values are capped (the `MAX_*` constants); node records are
//! visited at most once, so child pointers that form a cycle or a diamond are
//! an error instead of an endless walk. Parsing never panics.
//!
//! # Supermodels
//!
//! A model names its supermodel in [`ModelHeader::supermodel`]. Resolving it
//! is a resource-stack concern; this reader never loads it.

mod controller;
pub mod getup;
mod reader;
pub mod synthetic;

use std::fmt;

pub use controller::{
    BEZIER_FLAG, CONTROLLER_ORIENTATION, CONTROLLER_POSITION, CONTROLLER_SCALE, Controller,
    ControllerClass, ControllerKind, OrientationKey, controller_name, decode_compressed_quaternion,
};

/// Bytes before the "model data" region: a zero word and the two data sizes.
/// Every offset stored in the MDL is relative to the end of this prefix.
pub const FILE_HEADER_LEN: usize = 12;
/// Most nodes in one node tree (the model tree or one animation tree).
pub const MAX_NODES: usize = 16_384;
/// Deepest node nesting accepted.
pub const MAX_DEPTH: usize = 128;
/// Most entries in the node-name array.
pub const MAX_NAMES: usize = 16_384;
/// Most animations in one model.
pub const MAX_ANIMATIONS: usize = 1_024;
/// Most events in one animation.
pub const MAX_EVENTS: usize = 4_096;
/// Most faces in one mesh.
pub const MAX_FACES_PER_MESH: usize = 1 << 20;
/// Most vertices over all meshes of one model (a mesh has at most 65,535).
pub const MAX_TOTAL_VERTICES: u64 = 4_000_000;
/// Most faces over all meshes of one model.
pub const MAX_TOTAL_FACES: u64 = 4_000_000;
/// Most 32-bit values over all controllers, bone tables and other small arrays
/// of one model. A hostile file can point many nodes at the same data, so the
/// total is counted, not the file size.
pub const MAX_TOTAL_VALUES: u64 = 8_000_000;
/// Most nodes in the AABB tree of one mesh.
pub const MAX_AABB_NODES: usize = 1 << 18;
/// Most lens-flare entries of one light.
pub const MAX_FLARES: usize = 256;
/// Maximum number of supermodels followed above a model.
pub const MAX_SUPERMODEL_DEPTH: usize = 8;

/// Function pointer of a KotOR I PC model (word 1 of the geometry header).
pub const FUNC_PTR_K1_PC: u32 = 4_273_776;
/// Function pointer of a KotOR I Xbox model.
pub const FUNC_PTR_K1_XBOX: u32 = 4_254_992;
/// Function pointer of a KotOR II PC model.
pub const FUNC_PTR_K2_PC: u32 = 4_285_200;
/// Function pointer of a KotOR II Xbox model.
pub const FUNC_PTR_K2_XBOX: u32 = 4_285_872;

/// Node flag: the record has a node header (every real node).
pub const NODE_FLAG_HEADER: u16 = 0x0001;
/// Node flag: light payload.
pub const NODE_FLAG_LIGHT: u16 = 0x0002;
/// Node flag: emitter payload.
pub const NODE_FLAG_EMITTER: u16 = 0x0004;
/// Node flag: camera (never used by KotOR; rejected).
pub const NODE_FLAG_CAMERA: u16 = 0x0008;
/// Node flag: reference payload.
pub const NODE_FLAG_REFERENCE: u16 = 0x0010;
/// Node flag: trimesh payload.
pub const NODE_FLAG_MESH: u16 = 0x0020;
/// Node flag: skin payload (follows the mesh payload).
pub const NODE_FLAG_SKIN: u16 = 0x0040;
/// Node flag: animated-mesh payload.
pub const NODE_FLAG_ANIM_MESH: u16 = 0x0080;
/// Node flag: danglymesh payload.
pub const NODE_FLAG_DANGLY: u16 = 0x0100;
/// Node flag: AABB payload.
pub const NODE_FLAG_AABB: u16 = 0x0200;
/// Node flag: lightsaber payload.
pub const NODE_FLAG_SABER: u16 = 0x0800;
/// Flag bits no KotOR model uses; a node carrying one is rejected.
pub const NODE_FLAGS_UNSUPPORTED: u16 = 0xF408;

/// MDX data flag: positions.
pub const MDX_FLAG_VERTEX: u32 = 0x0001;
/// MDX data flag: first UV set.
pub const MDX_FLAG_UV1: u32 = 0x0002;
/// MDX data flag: second UV set.
pub const MDX_FLAG_UV2: u32 = 0x0004;
/// MDX data flag: third UV set.
pub const MDX_FLAG_UV3: u32 = 0x0008;
/// MDX data flag: fourth UV set.
pub const MDX_FLAG_UV4: u32 = 0x0010;
/// MDX data flag: normals.
pub const MDX_FLAG_NORMAL: u32 = 0x0020;
/// MDX data flag: vertex colours.
pub const MDX_FLAG_COLOR: u32 = 0x0040;
/// MDX data flag: tangent space (first UV set).
pub const MDX_FLAG_TANGENT1: u32 = 0x0080;

/// Errors from reading a model.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum MdlError {
    /// The input is shorter than the fixed headers.
    #[error("MDL: input too short for the headers ({len} bytes)")]
    TooShort {
        /// Input length in bytes.
        len: u64,
    },
    /// The first word is not zero: this is an ASCII model (or not a model).
    #[error("MDL: not a binary model (first word is {0:#x})")]
    NotBinary(u32),
    /// The model was written for an engine whose layout this reader does not
    /// support (the Xbox releases).
    #[error("MDL: unsupported engine (function pointer {0})")]
    UnsupportedEngine(u32),
    /// A fixed-size record runs past the end of the input.
    #[error("MDL: truncated while reading {what} at offset {offset}")]
    Truncated {
        /// What was being read.
        what: &'static str,
        /// Absolute file offset.
        offset: u64,
    },
    /// An offset points outside the input.
    #[error("MDL: {what} at offset {offset} lies outside the input ({len} bytes)")]
    OffsetOutOfRange {
        /// What the offset addresses.
        what: &'static str,
        /// Absolute file offset (model-data offset plus 12).
        offset: u64,
        /// Input length in bytes.
        len: u64,
    },
    /// An array extends past the end of the input.
    #[error(
        "MDL: {what} ({count} entries of {elem} bytes at offset {offset}) extends beyond the input ({len} bytes)"
    )]
    ArrayOutOfRange {
        /// Which array.
        what: &'static str,
        /// Absolute file offset.
        offset: u64,
        /// Declared entry count.
        count: u64,
        /// Entry size in bytes.
        elem: u64,
        /// Input length in bytes.
        len: u64,
    },
    /// A count is above the reader's limit.
    #[error("MDL: {what} declares {count} entries; the limit is {max}")]
    TooMany {
        /// Which quantity.
        what: &'static str,
        /// Declared count.
        count: u64,
        /// The limit.
        max: u64,
    },
    /// A running total passed its cap (see the `MAX_TOTAL_*` constants).
    #[error("MDL: the model exceeds the budget for {what}")]
    BudgetExceeded {
        /// Which total.
        what: &'static str,
    },
    /// A node tree is deeper than [`MAX_DEPTH`].
    #[error("MDL: node tree is deeper than {MAX_DEPTH}")]
    TooDeep,
    /// A node record is reachable twice (a cycle or a shared child).
    #[error("MDL: node record at model offset {offset} is reachable twice")]
    NodeRevisited {
        /// Model-data-relative offset of the record.
        offset: u32,
    },
    /// A node carries flag bits no KotOR model uses.
    #[error("MDL: node at model offset {offset} has unsupported flags {flags:#06x}")]
    UnsupportedNodeFlags {
        /// Model-data-relative offset of the record.
        offset: u32,
        /// The flags word.
        flags: u16,
    },
    /// A node's flags name a payload whose prerequisite payload is absent (for
    /// example a skin header without a mesh header).
    #[error("MDL: node at model offset {offset} has inconsistent flags {flags:#06x}")]
    InconsistentNodeFlags {
        /// Model-data-relative offset of the record.
        offset: u32,
        /// The flags word.
        flags: u16,
    },
    /// A controller's rows lie outside the node's controller data.
    #[error("MDL: node {node}: controller {controller} rows exceed the controller data")]
    ControllerOutOfRange {
        /// Index of the node in the arena.
        node: usize,
        /// Controller type id.
        controller: u32,
    },
    /// A mesh reads past the end of the MDX (or there is no MDX).
    #[error("MDL: node {node}: vertex data lies outside the MDX ({mdx_len} bytes)")]
    MdxOutOfRange {
        /// Index of the node in the arena.
        node: usize,
        /// MDX length in bytes.
        mdx_len: u64,
    },
    /// A vertex attribute offset does not fit inside the vertex stride.
    #[error("MDL: node {node}: MDX attribute `{attribute}` does not fit in the vertex stride")]
    MdxAttributeOutOfRange {
        /// Index of the node in the arena.
        node: usize,
        /// Which attribute.
        attribute: &'static str,
    },
}

/// The engine generation a model was written for, from the geometry header's
/// first function pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Engine {
    /// KotOR I, PC.
    K1Pc,
    /// KotOR II, PC (meshes carry 8 extra header bytes).
    K2Pc,
    /// KotOR I, Xbox.
    K1Xbox,
    /// KotOR II, Xbox.
    K2Xbox,
    /// Any other value (read with the KotOR I PC layout, and a warning).
    Unknown(u32),
}

impl Engine {
    /// Classifies a function pointer.
    #[must_use]
    pub fn from_func_ptr(ptr: u32) -> Self {
        match ptr {
            FUNC_PTR_K1_PC => Self::K1Pc,
            FUNC_PTR_K2_PC => Self::K2Pc,
            FUNC_PTR_K1_XBOX => Self::K1Xbox,
            FUNC_PTR_K2_XBOX => Self::K2Xbox,
            other => Self::Unknown(other),
        }
    }

    /// A short label (`k1-pc`, `k2-pc`, ...).
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::K1Pc => "k1-pc",
            Self::K2Pc => "k2-pc",
            Self::K1Xbox => "k1-xbox",
            Self::K2Xbox => "k2-xbox",
            Self::Unknown(_) => "unknown",
        }
    }
}

/// Things the reader accepted but a consumer may want to know about.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum MdlWarning {
    /// The function pointer is none of the known engine values.
    UnknownEngine(u32),
    /// The header's model-data size does not match the file length.
    ModelDataSizeMismatch {
        /// Size stored in the header.
        declared: u32,
        /// Size implied by the file length.
        actual: u64,
    },
    /// The geometry header's node count differs from the nodes found.
    NodeCountMismatch {
        /// Count stored in the header.
        declared: u32,
        /// Nodes found by walking the tree.
        found: usize,
    },
    /// A node's name index is outside the names array.
    NameIndexOutOfRange {
        /// Arena index of the node.
        node: usize,
        /// The name index.
        name_index: u16,
    },
    /// Some face vertex indices are not smaller than the mesh's vertex count.
    FaceIndexOutOfRange {
        /// Arena index of the node.
        node: usize,
        /// Number of faces affected.
        faces: usize,
    },
    /// The face records and the separate index array disagree.
    IndexArrayMismatch {
        /// Arena index of the node.
        node: usize,
    },
    /// The mesh has vertices but no MDX positions; they came from the MDL.
    PositionsFromMdl {
        /// Arena index of the node.
        node: usize,
    },
    /// A mesh names more than one vertex-index array; only the first is used.
    ExtraIndexArrays {
        /// Arena index of the node.
        node: usize,
        /// Declared count.
        count: u32,
    },
    /// An array of an emitter node starts inside the 224-byte emitter header,
    /// so the header length is wrong for this file.
    EmitterHeaderOverlap {
        /// Arena index of the node.
        node: usize,
    },
    /// A node's child list holds offset 0, which is the geometry header and
    /// not a node; the entry is skipped.
    NullChildOffset {
        /// Arena index of the node.
        node: usize,
    },
}

/// Header fields of the model (file, geometry and model headers).
#[derive(Debug, Clone, PartialEq)]
pub struct ModelHeader {
    /// Model name (geometry header), lowercase.
    pub name: String,
    /// Engine generation.
    pub engine: Engine,
    /// The two geometry-header function pointers, as stored.
    pub function_pointers: [u32; 2],
    /// Size of the model-data region, as stored.
    pub mdl_data_size: u32,
    /// Size of the MDX, as stored.
    pub mdx_data_size: u32,
    /// Model-data offset of the root node.
    pub root_node_offset: u32,
    /// Node count, as stored.
    pub node_count: u32,
    /// Reference count word of the geometry header.
    pub ref_count: u32,
    /// Geometry type byte (`2` for models, `5` for animation records).
    pub geometry_type: u8,
    /// Classification (effect, tile, character, door, ...).
    pub classification: u8,
    /// Subclassification byte.
    pub subclassification: u8,
    /// The "smoothing" byte (unknown meaning).
    pub smoothing_byte: u8,
    /// Whether fog applies to the model.
    pub affected_by_fog: bool,
    /// Child-model count word.
    pub child_model_count: u32,
    /// Bounding box: minimum xyz then maximum xyz.
    pub bounding_box: [f32; 6],
    /// Bounding radius.
    pub radius: f32,
    /// Animation scale.
    pub animation_scale: f32,
    /// Supermodel resref, lowercase; `None` when empty or `null`.
    pub supermodel: Option<String>,
    /// Model-data offset of the animation root node.
    pub anim_root_offset: u32,
    /// Offset of the model's data inside the MDX, as stored.
    pub mdx_offset: u32,
    /// MDX size word of the model header (a copy of the file header's).
    pub mdx_size: u32,
}

/// One event of an animation.
#[derive(Debug, Clone, PartialEq)]
pub struct AnimEvent {
    /// Time in seconds from the start of the animation.
    pub time: f32,
    /// Event name, lowercase.
    pub name: String,
}

/// The timing facts of an animation: all the core needs, without geometry.
#[derive(Debug, Clone, PartialEq)]
pub struct AnimationTiming {
    /// Animation name, lowercase.
    pub name: String,
    /// Length in seconds.
    pub length_s: f32,
    /// Blend-in time from the previous animation, in seconds.
    pub transition_s: f32,
    /// Animation root node name, lowercase (usually the model's own name).
    pub anim_root: String,
    /// Events in file order.
    pub events: Vec<AnimEvent>,
}

impl AnimationTiming {
    /// The events ordered by time (stable for equal times; NaN last).
    #[must_use]
    pub fn events_by_time(&self) -> Vec<AnimEvent> {
        let mut events = self.events.clone();
        events.sort_by(|a, b| a.time.total_cmp(&b.time));
        events
    }
}

/// The headers of a model plus every animation's timing, read without the node
/// tree or any geometry. See [`ModelTiming::parse`].
#[derive(Debug, Clone, PartialEq)]
pub struct ModelTiming {
    /// The model header.
    pub header: ModelHeader,
    /// Animations in file order.
    pub animations: Vec<AnimationTiming>,
}

impl ModelTiming {
    /// Reads the headers and the animation records of an MDL. The MDX is not
    /// needed, and nodes, controllers and geometry are not read.
    ///
    /// # Errors
    ///
    /// A [`MdlError`] for a malformed header, animation array or event array.
    pub fn parse(mdl: &[u8]) -> Result<Self, MdlError> {
        reader::parse_timing(mdl)
    }

    /// The animation called `name` (lowercase), if any.
    #[must_use]
    pub fn animation(&self, name: &str) -> Option<&AnimationTiming> {
        self.animations.iter().find(|a| a.name == name)
    }
}

/// A parsed model.
#[derive(Debug, Clone, PartialEq)]
pub struct Mdl {
    /// The model header.
    pub header: ModelHeader,
    /// Node names, in name-array order (lowercase).
    pub names: Vec<String>,
    /// The model's node tree in depth-first pre-order. `nodes[0]` is the root;
    /// [`Node::parent`] and [`Node::children`] are indices into this vector.
    pub nodes: Vec<Node>,
    /// Animations in file order.
    pub animations: Vec<Animation>,
    /// Non-fatal observations.
    pub warnings: Vec<MdlWarning>,
}

impl Mdl {
    /// Parses a model from its MDL and MDX bytes. Pass an empty slice as the
    /// MDX for a model without meshes.
    ///
    /// # Errors
    ///
    /// A [`MdlError`] for anything malformed. No input makes it panic.
    pub fn parse(mdl: &[u8], mdx: &[u8]) -> Result<Self, MdlError> {
        reader::parse(mdl, mdx)
    }

    /// Reads the model header and animations (with their node trees and
    /// controllers) without reading the model geometry tree or requiring MDX bytes.
    ///
    /// # Errors
    ///
    /// A [`MdlError`] for anything malformed in the header, names, or animation trees.
    pub fn parse_animations(mdl: &[u8]) -> Result<(ModelHeader, Vec<Animation>), MdlError> {
        reader::parse_animations(mdl)
    }

    /// The timing view of the animations (no geometry).
    #[must_use]
    pub fn timing(&self) -> ModelTiming {
        ModelTiming {
            header: self.header.clone(),
            animations: self.animations.iter().map(Animation::timing).collect(),
        }
    }

    /// The root node.
    #[must_use]
    pub fn root(&self) -> Option<&Node> {
        self.nodes.first()
    }

    /// The index of the node called `name` (lowercase), if any.
    #[must_use]
    pub fn node_index(&self, name: &str) -> Option<usize> {
        self.nodes.iter().position(|n| n.name == name)
    }
}

/// What a node is, derived from its flags.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum NodeType {
    /// A plain node (transform only).
    Dummy,
    /// A light.
    Light,
    /// A particle emitter.
    Emitter,
    /// A reference to another model.
    Reference,
    /// A static trimesh.
    TriMesh,
    /// A skinned mesh.
    Skin,
    /// An animated-vertex mesh.
    AnimMesh,
    /// A mesh with dangling vertices (cloth, hair).
    DanglyMesh,
    /// A mesh with a walkmesh AABB tree.
    Aabb,
    /// A lightsaber blade.
    Saber,
    /// A flag combination outside the above.
    Other,
}

impl NodeType {
    /// The label used in histograms.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Dummy => "dummy",
            Self::Light => "light",
            Self::Emitter => "emitter",
            Self::Reference => "reference",
            Self::TriMesh => "trimesh",
            Self::Skin => "skin",
            Self::AnimMesh => "animmesh",
            Self::DanglyMesh => "danglymesh",
            Self::Aabb => "aabb",
            Self::Saber => "saber",
            Self::Other => "other",
        }
    }

    /// Classifies a flags word.
    #[must_use]
    pub fn from_flags(flags: u16) -> Self {
        let has = |bit: u16| flags & bit != 0;
        if has(NODE_FLAG_SABER) {
            Self::Saber
        } else if has(NODE_FLAG_AABB) {
            Self::Aabb
        } else if has(NODE_FLAG_DANGLY) {
            Self::DanglyMesh
        } else if has(NODE_FLAG_ANIM_MESH) {
            Self::AnimMesh
        } else if has(NODE_FLAG_SKIN) {
            Self::Skin
        } else if has(NODE_FLAG_MESH) {
            Self::TriMesh
        } else if has(NODE_FLAG_REFERENCE) {
            Self::Reference
        } else if has(NODE_FLAG_EMITTER) {
            Self::Emitter
        } else if has(NODE_FLAG_LIGHT) {
            Self::Light
        } else if flags & !NODE_FLAG_HEADER == 0 {
            Self::Dummy
        } else {
            Self::Other
        }
    }
}

impl fmt::Display for NodeType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// One node of a model or of an animation's node tree.
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    /// Model-data-relative offset of the node record in the file.
    pub offset: u32,
    /// The flags word (see the `NODE_FLAG_*` constants).
    pub flags: u16,
    /// The node number: the id that matches this node to the same node of a
    /// supermodel and to the nodes of animation trees.
    pub node_number: u16,
    /// Index into the names array.
    pub name_index: u16,
    /// Node name (lowercase), empty when the index is out of range.
    pub name: String,
    /// Arena index of the parent, `None` for the root.
    pub parent: Option<usize>,
    /// Arena indices of the children, in file order.
    pub children: Vec<usize>,
    /// Rest position (x, y, z).
    pub position: [f32; 3],
    /// Rest orientation as a quaternion stored (w, x, y, z).
    pub orientation: [f32; 4],
    /// Controllers, in file order.
    pub controllers: Vec<Controller>,
    /// Light payload.
    pub light: Option<Light>,
    /// Emitter payload.
    pub emitter: Option<Emitter>,
    /// Reference payload.
    pub reference: Option<Reference>,
    /// Mesh payload (trimesh, skin, danglymesh, aabb, saber, animmesh).
    pub mesh: Option<Mesh>,
    /// True for nodes of an animation tree: the type-specific payload was not
    /// read.
    pub payload_skipped: bool,
}

impl Node {
    /// The node type from its flags.
    #[must_use]
    pub fn node_type(&self) -> NodeType {
        NodeType::from_flags(self.flags)
    }

    /// The controller class of this node's controller ids.
    #[must_use]
    pub fn controller_class(&self) -> ControllerClass {
        match self.node_type() {
            NodeType::Light => ControllerClass::Light,
            NodeType::Emitter => ControllerClass::Emitter,
            NodeType::TriMesh
            | NodeType::Skin
            | NodeType::AnimMesh
            | NodeType::DanglyMesh
            | NodeType::Aabb
            | NodeType::Saber => ControllerClass::Mesh,
            NodeType::Dummy | NodeType::Reference | NodeType::Other => ControllerClass::Base,
        }
    }

    /// The first controller of the given raw type id.
    #[must_use]
    pub fn controller(&self, type_id: u32) -> Option<&Controller> {
        self.controllers.iter().find(|c| c.type_id == type_id)
    }
}

/// A light payload.
#[derive(Debug, Clone, PartialEq)]
pub struct Light {
    /// Flare radius.
    pub flare_radius: f32,
    /// Priority.
    pub priority: u32,
    /// Ambient-only flag word.
    pub ambient_only: u32,
    /// Dynamic type word.
    pub dynamic_type: u32,
    /// Affect-dynamic flag word.
    pub affect_dynamic: u32,
    /// Shadow flag word.
    pub shadow: u32,
    /// Flare flag word.
    pub flare: u32,
    /// Fading flag word.
    pub fading: u32,
    /// Flare sizes.
    pub flare_sizes: Vec<f32>,
    /// Flare positions.
    pub flare_positions: Vec<f32>,
    /// Flare colour shifts (rgb).
    pub flare_color_shifts: Vec<[f32; 3]>,
    /// Flare texture resrefs (lowercase).
    pub flare_textures: Vec<String>,
}

/// An emitter payload (the 224-byte header after the node header).
#[derive(Debug, Clone, PartialEq)]
pub struct Emitter {
    /// Dead space.
    pub dead_space: f32,
    /// Blast radius.
    pub blast_radius: f32,
    /// Blast length.
    pub blast_length: f32,
    /// Branch count.
    pub branch_count: u32,
    /// Control-point smoothing.
    pub control_point_smoothing: f32,
    /// Grid x.
    pub x_grid: u32,
    /// Grid y.
    pub y_grid: u32,
    /// Spawn type word.
    pub spawn_type: u32,
    /// Update mode (`fountain`, `single`, ...), lowercase.
    pub update: String,
    /// Render mode, lowercase.
    pub render: String,
    /// Blend mode, lowercase.
    pub blend: String,
    /// Texture resref, lowercase.
    pub texture: String,
    /// Chunk name, lowercase.
    pub chunk_name: String,
    /// Two-sided flag word.
    pub two_sided: u32,
    /// Loop flag word.
    pub looping: u32,
    /// Render order.
    pub render_order: u16,
    /// Frame blending byte.
    pub frame_blending: u8,
    /// Depth texture resref (`null` in most files), lowercase.
    pub depth_texture: String,
    /// Emitter flags word (bits listed by the reference engines: `p2p` 1,
    /// `p2p_sel` 2, wind 4, tinted 8, bounce 0x10, random 0x20, inherit 0x40,
    /// inherit velocity 0x80, inherit local 0x100, splat 0x200, inherit
    /// particle 0x400, depth texture 0x800).
    pub flags: u32,
}

impl Emitter {
    /// The particle texture resref, or `None` when it is empty or `null`.
    #[must_use]
    pub fn texture_name(&self) -> Option<&str> {
        usable_texture(&self.texture)
    }
}

/// A reference payload.
#[derive(Debug, Clone, PartialEq)]
pub struct Reference {
    /// Referenced model resref, lowercase.
    pub model: String,
    /// Reattachable flag word.
    pub reattachable: u32,
}

/// Where each vertex attribute sits inside an MDX vertex, as stored in the mesh
/// header (`-1` means absent).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MdxOffsets {
    /// Position offset.
    pub vertices: i32,
    /// Normal offset.
    pub normals: i32,
    /// Vertex colour offset.
    pub colors: i32,
    /// UV set offsets (sets 1 to 4).
    pub uv: [i32; 4],
    /// Tangent space offsets (sets 1 to 4).
    pub tangent: [i32; 4],
}

/// One triangle record of a mesh.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Face {
    /// Face normal.
    pub normal: [f32; 3],
    /// Plane distance.
    pub plane_distance: f32,
    /// Surface material id (walkmesh meshes) or 0.
    pub material: u32,
    /// Adjacent face indices (`0xFFFF` for none).
    pub adjacent: [u16; 3],
    /// Vertex indices.
    pub vertices: [u16; 3],
}

/// A mesh payload: header fields, faces and decoded per-vertex data.
#[derive(Debug, Clone, PartialEq)]
pub struct Mesh {
    /// Bounding box: minimum xyz then maximum xyz.
    pub bounding_box: [f32; 6],
    /// Bounding radius.
    pub radius: f32,
    /// Average of the vertices.
    pub average: [f32; 3],
    /// Diffuse colour.
    pub diffuse: [f32; 3],
    /// Ambient colour.
    pub ambient: [f32; 3],
    /// Transparency hint word.
    pub transparency_hint: u32,
    /// Texture 1 (the diffuse bitmap) resref, lowercase; may be `null` or empty.
    pub bitmap: String,
    /// Texture 2 (the lightmap) resref, lowercase.
    pub lightmap: String,
    /// Texture 3, lowercase.
    pub texture3: String,
    /// Texture 4, lowercase.
    pub texture4: String,
    /// UV animation switch.
    pub animate_uv: bool,
    /// UV animation direction.
    pub uv_direction: [f32; 2],
    /// UV jitter.
    pub uv_jitter: f32,
    /// UV jitter speed.
    pub uv_jitter_speed: f32,
    /// Size in bytes of one MDX vertex.
    pub mdx_vertex_size: u32,
    /// MDX data flags (see the `MDX_FLAG_*` constants).
    pub mdx_data_flags: u32,
    /// Attribute offsets inside an MDX vertex.
    pub mdx_offsets: MdxOffsets,
    /// Vertex count.
    pub vertex_count: u16,
    /// Texture count.
    pub texture_count: u16,
    /// Whether the mesh has a lightmap.
    pub lightmapped: bool,
    /// Rotate-texture flag.
    pub rotate_texture: bool,
    /// Background-geometry flag.
    pub background_geometry: bool,
    /// Whether the mesh casts shadows.
    pub shadow: bool,
    /// Beaming flag.
    pub beaming: bool,
    /// Whether the mesh is rendered.
    pub render: bool,
    /// Total surface area.
    pub total_area: f32,
    /// Offset of this mesh's vertices inside the MDX.
    pub mdx_data_offset: u32,
    /// Model-data offset of the MDL copy of the positions.
    pub mdl_vertices_offset: u32,
    /// Triangles.
    pub faces: Vec<Face>,
    /// The first (usually only) vertex-index-count word, if present.
    pub index_count: Option<u32>,
    /// The inverted-counter word, if present.
    pub inverted_counter: Option<u32>,
    /// Positions.
    pub positions: Vec<[f32; 3]>,
    /// Normals (empty when the mesh has none).
    pub normals: Vec<[f32; 3]>,
    /// Vertex colours, rgb (empty when absent).
    pub colors: Vec<[f32; 3]>,
    /// UV sets 1 to 4 (each empty when absent).
    pub uvs: [Vec<[f32; 2]>; 4],
    /// Tangent space of set 1: tangent, bitangent, normal (empty when absent).
    pub tangent_space: Vec<[f32; 9]>,
    /// Skin data (skin nodes).
    pub skin: Option<Skin>,
    /// Danglymesh data.
    pub dangly: Option<Dangly>,
    /// AABB tree (walkmesh meshes).
    pub aabb: Option<Aabb>,
    /// Lightsaber data.
    pub saber: Option<Saber>,
    /// Animated-mesh header bytes (the 56-byte payload, kept raw).
    pub anim_mesh: Option<Vec<u8>>,
}

impl Mesh {
    /// The face-vertex indices flattened (3 per face).
    #[must_use]
    pub fn indices(&self) -> Vec<u32> {
        self.faces
            .iter()
            .flat_map(|f| f.vertices.iter().map(|&v| u32::from(v)))
            .collect()
    }

    /// True when the mesh is drawn: only the `render` flag decides (the engine
    /// draws untextured meshes too).
    #[must_use]
    pub fn is_rendered(&self) -> bool {
        self.render
    }

    /// The bitmap resref, or `None` when it is empty or `null`.
    #[must_use]
    pub fn bitmap_name(&self) -> Option<&str> {
        usable_texture(&self.bitmap)
    }

    /// The lightmap resref, or `None` when it is empty or `null`.
    #[must_use]
    pub fn lightmap_name(&self) -> Option<&str> {
        usable_texture(&self.lightmap)
    }
}

fn usable_texture(name: &str) -> Option<&str> {
    if name.is_empty() || name == "null" {
        None
    } else {
        Some(name)
    }
}

/// Skin payload.
#[derive(Debug, Clone, PartialEq)]
pub struct Skin {
    /// Per-vertex bone weights (four per vertex; empty when the MDX has none).
    pub bone_weights: Vec<[f32; 4]>,
    /// Per-vertex bone indices (four per vertex, stored as floats).
    pub bone_indices: Vec<[f32; 4]>,
    /// Offset of the weights inside an MDX vertex.
    pub mdx_weights_offset: u32,
    /// Offset of the bone indices inside an MDX vertex.
    pub mdx_indices_offset: u32,
    /// The bone map: one entry per node of the model (arena order); the value
    /// is the bone index the node serves as, or `-1` (stored as a float).
    pub bone_map: Vec<f32>,
    /// Inverse bind rotations, quaternion (w, x, y, z), **one per node of the
    /// model, indexed like [`Skin::bone_map`]** (not by bone index): entry `n` is
    /// the rotation of the inverse of node `n`'s bind transform in the skin
    /// mesh's space.
    pub bone_rotations: Vec<[f32; 4]>,
    /// Inverse bind translations, one per node of the model (see
    /// [`Skin::bone_rotations`]).
    pub bone_translations: Vec<[f32; 3]>,
    /// The 17 bone-part words of the header.
    pub bone_parts: [u16; 17],
}

/// Danglymesh payload.
#[derive(Debug, Clone, PartialEq)]
pub struct Dangly {
    /// Per-vertex constraints (weights).
    pub constraints: Vec<f32>,
    /// Displacement.
    pub displacement: f32,
    /// Tightness.
    pub tightness: f32,
    /// Period.
    pub period: f32,
    /// Rest positions of the dangling vertices (one per constraint).
    pub positions: Vec<[f32; 3]>,
}

/// One node of a mesh's AABB tree.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AabbNode {
    /// Bounding box: minimum xyz then maximum xyz.
    pub bounding_box: [f32; 6],
    /// Model-data offset of the left child (0 for leaves).
    pub left: u32,
    /// Model-data offset of the right child (0 for leaves).
    pub right: u32,
    /// Face index, or `-1` for inner nodes.
    pub face: i32,
    /// Most-significant-plane word.
    pub plane: u32,
}

/// AABB payload: the tree, kept as a flat list (root first). The walkmesh
/// semantics belong to the walkmesh readers; this is only the node headers.
#[derive(Debug, Clone, PartialEq)]
pub struct Aabb {
    /// Model-data offset of the root record.
    pub root_offset: u32,
    /// The tree nodes in depth-first order (left before right).
    pub nodes: Vec<AabbNode>,
}

/// Lightsaber payload: the three raw arrays. The engines synthesise the blade
/// faces; that is not done here.
#[derive(Debug, Clone, PartialEq)]
pub struct Saber {
    /// Vertex positions as stored (vertex count of the mesh).
    pub positions: Vec<[f32; 3]>,
    /// Texture coordinates as stored.
    pub uvs: Vec<[f32; 2]>,
    /// Normals as stored.
    pub normals: Vec<[f32; 3]>,
}

/// An animation: timing, events and the per-node controller tracks.
#[derive(Debug, Clone, PartialEq)]
pub struct Animation {
    /// Animation name, lowercase.
    pub name: String,
    /// Length in seconds.
    pub length: f32,
    /// Transition time in seconds.
    pub transition_time: f32,
    /// Animation root node name, lowercase.
    pub anim_root: String,
    /// Events in file order.
    pub events: Vec<AnimEvent>,
    /// Node count word of the animation's geometry header.
    pub node_count: u32,
    /// The animation's node tree in depth-first pre-order (headers and
    /// controllers only).
    pub nodes: Vec<Node>,
}

impl Animation {
    /// The timing view.
    #[must_use]
    pub fn timing(&self) -> AnimationTiming {
        AnimationTiming {
            name: self.name.clone(),
            length_s: self.length,
            transition_s: self.transition_time,
            anim_root: self.anim_root.clone(),
            events: self.events.clone(),
        }
    }
}

/// The clips of a stunt model that are choreographed in area space, when they
/// all are: the model has at least one animation of its own, and every one
/// keys the position of its `cutscenedummy` node (the node that carries the
/// actor's place in the area, ADR-0033 decision 1). Otherwise empty: a clip
/// that leaves `cutscenedummy` unkeyed holds it at its rest place, the model
/// origin, so its body would stand at the area's origin if it were played in
/// area space. Only the model's own animations count, not its
/// supermodel's. Unreadable bytes give none. Used to stage a conversation with
/// neither `AnimatedCut` nor a camera model (ADR-0033 amendment 2).
#[must_use]
pub fn stunt_area_clips(mdl: &[u8]) -> Vec<String> {
    let Ok((_, animations)) = Mdl::parse_animations(mdl) else {
        return Vec::new();
    };
    let all_keyed = animations.iter().all(|a| {
        a.nodes.iter().any(|n| {
            n.name == "cutscenedummy"
                && n.controller(CONTROLLER_POSITION)
                    .and_then(Controller::vector_keys)
                    .is_some_and(|k| !k.is_empty())
        })
    });
    if !all_keyed {
        return Vec::new();
    }
    animations.into_iter().map(|a| a.name).collect()
}

/// Whether [`stunt_area_clips`] finds the model's clips in area space.
#[must_use]
pub fn stunt_clips_in_area_space(mdl: &[u8]) -> bool {
    !stunt_area_clips(mdl).is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stunt(clips: &[(&str, bool)]) -> Vec<u8> {
        use synthetic::{SynAnimation, SynController, SyntheticModel};
        let mut m = SyntheticModel::new("stunt");
        for (name, keyed) in clips {
            let dummy = if *keyed {
                vec![SynController {
                    type_id: CONTROLLER_POSITION,
                    column_count: 3,
                    times: vec![0.0, 2.0],
                    values: vec![270.0, 50.0, 9.0, 270.0, 50.0, 9.0],
                }]
            } else {
                vec![]
            };
            m.animations.push(SynAnimation {
                name: (*name).to_owned(),
                length: 2.0,
                transition: 0.25,
                root: "stunt".into(),
                events: vec![],
                nodes: vec![
                    ("stunt".into(), None, vec![]),
                    ("cutscenedummy".into(), Some(0), dummy),
                ],
            });
        }
        m.build().0
    }

    #[test]
    fn stunt_clips_are_in_area_space_when_every_clip_keys_its_cutscenedummy() {
        assert!(stunt_clips_in_area_space(&stunt(&[("cut001w", true)])));
        assert!(stunt_clips_in_area_space(&stunt(&[
            ("cut001w", true),
            ("cut002w", true)
        ])));
        // One clip holding the dummy at its rest place (the origin) is enough
        // to leave the model out.
        assert!(!stunt_clips_in_area_space(&stunt(&[
            ("cut001w", false),
            ("cut002w", true)
        ])));
        assert!(!stunt_clips_in_area_space(&stunt(&[])));
        assert!(!stunt_clips_in_area_space(b"not a model"));
        assert!(!stunt_clips_in_area_space(&[]));
        assert_eq!(
            stunt_area_clips(&stunt(&[("cut001w", true), ("cut002w", true)])),
            ["cut001w", "cut002w"]
        );
        assert!(stunt_area_clips(&stunt(&[("cut001w", true), ("cut002w", false)])).is_empty());
    }

    #[test]
    fn node_type_from_flags() {
        assert_eq!(NodeType::from_flags(0x0001), NodeType::Dummy);
        assert_eq!(NodeType::from_flags(0x0003), NodeType::Light);
        assert_eq!(NodeType::from_flags(0x0005), NodeType::Emitter);
        assert_eq!(NodeType::from_flags(0x0011), NodeType::Reference);
        assert_eq!(NodeType::from_flags(0x0021), NodeType::TriMesh);
        assert_eq!(NodeType::from_flags(0x0061), NodeType::Skin);
        assert_eq!(NodeType::from_flags(0x00A1), NodeType::AnimMesh);
        assert_eq!(NodeType::from_flags(0x0121), NodeType::DanglyMesh);
        assert_eq!(NodeType::from_flags(0x0221), NodeType::Aabb);
        assert_eq!(NodeType::from_flags(0x0821), NodeType::Saber);
        assert_eq!(NodeType::from_flags(0x0000), NodeType::Dummy);
        assert_eq!(NodeType::from_flags(0x1000), NodeType::Other);
    }

    #[test]
    fn engine_from_function_pointer() {
        assert_eq!(Engine::from_func_ptr(FUNC_PTR_K1_PC), Engine::K1Pc);
        assert_eq!(Engine::from_func_ptr(FUNC_PTR_K2_PC), Engine::K2Pc);
        assert_eq!(Engine::from_func_ptr(7), Engine::Unknown(7));
    }

    #[test]
    fn events_sort_by_time() {
        let t = AnimationTiming {
            name: "a".into(),
            length_s: 1.0,
            transition_s: 0.0,
            anim_root: String::new(),
            events: vec![
                AnimEvent {
                    time: 0.9,
                    name: "b".into(),
                },
                AnimEvent {
                    time: 0.1,
                    name: "a".into(),
                },
            ],
        };
        let sorted = t.events_by_time();
        assert_eq!(sorted[0].name, "a");
        assert_eq!(t.events[0].name, "b");
    }
}
