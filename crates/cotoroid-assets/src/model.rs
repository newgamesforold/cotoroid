// SPDX-License-Identifier: GPL-3.0-or-later

//! Models: a parsed [`Mdl`] to a glTF 2.0 binary.
//!
//! What is converted (ADR-0004):
//!
//! * the node hierarchy with each node's rest transform (position and
//!   orientation from the node header, a single-key scale controller as the
//!   node scale), mapped to glTF axes with [`crate::math`];
//! * trimesh, skin, danglymesh, AABB and animated-mesh nodes as one glTF mesh
//!   with one triangle primitive (`POSITION`, `NORMAL`, `TEXCOORD_0`,
//!   `TEXCOORD_1` when present). A danglymesh with one constraint per vertex
//!   also gets the constraint as the vertex weight `TEXCOORD_2` (`x` =
//!   constraint / 255 clamped to 0..=1, `y` = 0; converter version 15, ADR-0004
//!   section 19) with the missing lower sets zero-filled; one without is
//!   exported static and counted. An animated mesh is exported static;
//! * skins as glTF skins: one joint per bone, joints taken from the skin's bone
//!   map, inverse bind matrices computed from the node rest poses, `JOINTS_0`
//!   and `WEIGHTS_0` from the MDX. A skin whose bone map has a gap is exported
//!   as a static mesh and counted;
//! * one material per distinct (bitmap, lightmap, alpha mode, node alpha,
//!   decal, additive): the bitmap is the base colour texture, the lightmap an
//!   occlusion texture on `TEXCOORD_1`. The alpha mode follows the game (see
//!   [`alpha_mode`]): a texture with an alpha channel is blended unless that
//!   channel is an environment or bump mask (a fully self-lit node is no
//!   exception since converter version 24), `blending punchthrough` selects `MASK`, additive blending (not
//!   expressible in glTF) is `BLEND` with `extras.kotor.blending`, a decal
//!   is double-sided. Image URIs point at the cached DDS textures relative to the
//!   model file. A texture that is not in the resource stack (listed in
//!   [`ModelOptions::missing_textures`]) gets no image, texture or URI
//!   (converter version 16, ADR-0004 section 20): the material keeps the base
//!   colour, or has no occlusion texture, and says so in
//!   `extras.kotor.bitmap_missing` / `lightmap_missing`;
//! * lights, emitters and model references as plain nodes whose parameters are
//!   kept in `extras.kotor`; static (single-key) controllers are kept there too.
//!   A light's colour, radius, multiplier, shadow radius and vertical
//!   displacement are `extras.kotor.light.{color,radius,multiplier,
//!   shadow_radius,vertical_displacement}` (converter version 13; a field is
//!   left out when the node lacks the controller).
//!   An emitter's particle texture is one of the model's textures (converted
//!   to the cache) and its URI is `extras.kotor.emitter.texture_uri` (absent, with
//!   `texture_missing: true`, when the texture is not in the stack);
//!   An emitter also carries `frame_blending`, `depth_texture` and the corrected
//!   `flags` word, and a light its `flare_sizes`, `flare_positions` and
//!   `flare_color_shifts` (converter version 18, ADR-0004 section 23);
//!
//! * the model's own animations as glTF clips (position, orientation and scale
//!   tracks of nodes of this model; see `build_animations`), with name, length,
//!   transition time and events also in `extras.kotor`. The keyed controllers
//!   of emitter nodes (birthrate, alpha, colour, size...) go to the clip's
//!   `extras.kotor.emitter_tracks` as data (converter version 11, ADR-0004
//!   section 15). The same for light nodes (colour, radius, multiplier...) in
//!   `extras.kotor.light_tracks` (converter version 13, section 17), and for
//!   mesh nodes (self-illumination colour, alpha) in
//!   `extras.kotor.mesh_tracks` (converter version 15, section 19);
//!
//! * lightsaber blades as meshes with synthesised faces (converter version 12,
//!   ADR-0004 section 16; see [`crate::saber`]), kept as nodes of their own name
//!   and transform so the clips can scale them.
//!
//! Not converted: the tracks of an animation that name nodes of another model
//! and controllers with more than one key on model (non-animation) nodes.

use std::collections::{BTreeMap, BTreeSet};

use cotoroid_formats::mdl::getup::{
    CROUCH_SOURCE, GETUP_BACK_CLIP, LYING_SOURCE, SIT_UP_SECONDS, crouch_time, getup_back_length,
};
use cotoroid_formats::mdl::{
    Animation, CONTROLLER_ORIENTATION, CONTROLLER_POSITION, CONTROLLER_SCALE, Controller,
    ControllerClass, Mdl, Mesh, Node, NodeType, OrientationKey, Skin, controller_name,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::glb::{Buffers, TARGET_ARRAY_BUFFER, TARGET_ELEMENT_ARRAY_BUFFER, write_glb};
use crate::math::{Mat4, kotor_to_gltf_quat, kotor_to_gltf_uv, kotor_to_gltf_vec3, quat_slerp};
use crate::texture::{Blending, SurfaceTexture, TextureKind, TextureTraits};
use crate::{AssetError, CONVERTER_NAME, CONVERTER_VERSION};

/// Mesh-node controller: self-illumination colour.
const CONTROLLER_SELF_ILLUM_COLOR: u32 = 100;
/// Mesh-node controller: alpha.
const CONTROLLER_ALPHA: u32 = 132;
/// Light-node controllers (`controller_name` with `ControllerClass::Light`).
const CONTROLLER_LIGHT_COLOR: u32 = 76;
const CONTROLLER_LIGHT_RADIUS: u32 = 88;
const CONTROLLER_LIGHT_SHADOW_RADIUS: u32 = 96;
const CONTROLLER_LIGHT_VERTICAL_DISPLACEMENT: u32 = 100;
const CONTROLLER_LIGHT_MULTIPLIER: u32 = 140;
/// The cut-off of `MASK` materials: the game draws `blending punchthrough` with
/// blend `ONE, ZERO`, alpha test `GREATER 0.35` and depth writes on
/// (ADR-0004 section 28). glTF has no depth-write switch;
/// `MASK` is opaque in glTF, and a frontend that blends must keep writing depth.
const ALPHA_CUTOFF: f32 = 0.35;

/// One supermodel above the model being converted: the clips it owns and the
/// animation scale its header declares.
#[derive(Debug, Clone, Default)]
pub struct SupermodelLevel {
    /// The `animation_scale` of this supermodel's header. It scales the clips
    /// of the supermodels *above* this level, never this level's own clips.
    /// A value that is not finite and positive counts as 1.
    pub animation_scale: f32,
    /// The animations this supermodel owns, in file order.
    pub animations: Vec<Animation>,
}

/// Options of [`convert_model`].
#[derive(Debug, Clone)]
pub struct ModelOptions {
    /// Prefix of image URIs. The default `../textures/` suits a model in
    /// `models/` and textures in `textures/`.
    pub texture_uri_prefix: String,
    /// What the textures the model names are like (alpha channel, TXI
    /// blending, masks), by lowercase resref. A texture that is not listed is
    /// unknown: its meshes are blended only when the mesh has a transparency
    /// hint or node alpha below 1.
    pub textures: BTreeMap<String, TextureTraits>,
    /// (converter version 14) Cube map or not, and the TXI directives, of the
    /// model's bitmaps and of the textures their TXI names (environment and
    /// bump maps), by lowercase resref. A texture that is not listed is not in
    /// the resource stack (or could not be read): a material's `surface`
    /// then lists no URI for it.
    pub surfaces: BTreeMap<String, SurfaceTexture>,
    /// (converter version 16) Textures the model names that are known not to be
    /// in the resource stack (lowercase resrefs): bitmaps, lightmaps and
    /// emitter particle textures. No image, texture or URI is written for
    /// them (the texture is never made, and a link to it is an import error in
    /// the frontend); the report counts what was left out. Empty means every
    /// texture is assumed present, which keeps a direct caller's old output.
    pub missing_textures: BTreeSet<String>,
    /// The supermodels above this model, nearest first, each with the clips it
    /// owns and its own `animation_scale` (converter version 10: a clip owned by level `k` has its position deltas multiplied by
    /// this model's factor and the factor of every level before `k`, never by
    /// the owner's own factor).
    pub supermodel_chain: Vec<SupermodelLevel>,
    /// (ADR-0033) Stunt animations baked onto this model. Stunt animations win
    /// over ordinary clips of the same name and use position delta scale 1.0.
    pub stunt_animations: Vec<Animation>,
}

impl Default for ModelOptions {
    fn default() -> Self {
        Self {
            texture_uri_prefix: "../textures/".to_owned(),
            textures: BTreeMap::new(),
            surfaces: BTreeMap::new(),
            missing_textures: BTreeSet::new(),
            supermodel_chain: Vec::new(),
            stunt_animations: Vec::new(),
        }
    }
}

/// What the conversion did and did not do, for the cache index.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelReport {
    /// Nodes written.
    pub nodes: usize,
    /// glTF meshes written.
    pub meshes: usize,
    /// Vertices over all meshes.
    pub vertices: usize,
    /// Triangles over all meshes.
    pub triangles: usize,
    /// Materials written.
    pub materials: usize,
    /// Skins written.
    pub skins_exported: usize,
    /// Skin nodes exported as static meshes (bone map gap or bad data).
    pub skins_dropped: usize,
    /// Danglymesh nodes that are drawn.
    pub dangly_meshes: usize,
    /// Per-vertex danglymesh constraints dropped: those of a danglymesh
    /// exported static (see `dangly_meshes_static`).
    pub dangly_constraints_dropped: usize,
    /// (converter version 15) Danglymeshes exported with their constraints as
    /// the `TEXCOORD_2` weight attribute.
    #[serde(default)]
    pub dangly_meshes_weighted: usize,
    /// (converter version 15) Constraints written as `TEXCOORD_2` weights
    /// (one per vertex of a weighted danglymesh).
    #[serde(default)]
    pub dangly_constraints_exported: usize,
    /// (converter version 15) Danglymeshes exported static because the
    /// constraint count differs from the vertex count or a constraint is not
    /// finite.
    #[serde(default)]
    pub dangly_meshes_static: usize,
    /// Lightsaber nodes not exported: a payload that is not a 176-vertex
    /// blade, or a blade the game does not draw (render flag off, no bitmap,
    /// alpha 0).
    pub saber_nodes_skipped: usize,
    /// (converter version 12) Lightsaber nodes exported as meshes with
    /// synthesised faces.
    #[serde(default)]
    pub saber_nodes_exported: usize,
    /// Animated-mesh nodes exported static.
    pub anim_mesh_nodes_static: usize,
    /// Faces dropped because a vertex index was out of range.
    pub invalid_faces_dropped: usize,
    /// (converter version 32) Faces dropped because a texture coordinate of a
    /// corner addresses no texel ([`uv_is_samplable`], ADR-0004 section 43).
    #[serde(default)]
    pub unsamplable_uv_faces_dropped: usize,
    /// Mesh nodes with no usable geometry (not exported).
    pub empty_meshes: usize,
    /// Mesh nodes the game does not draw (render flag off, AABB walkmesh, no
    /// bitmap, or a node alpha of 0): kept as nodes with their `kotor` extras,
    /// no glTF mesh.
    #[serde(default)]
    pub hidden_meshes_skipped: usize,
    /// (converter version 23) Mesh nodes whose static alpha is 0 that a clip
    /// fades in: exported at full opacity (ADR-0004 section 33).
    #[serde(default)]
    pub faded_in_meshes: usize,
    /// Light nodes.
    pub lights: usize,
    /// Emitter nodes.
    pub emitters: usize,
    /// Reference nodes.
    pub references: usize,
    /// Total distinct animations considered (own + non-shadowed supermodel animations).
    pub animations: usize,
    /// Animations written as glTF clips (at least one channel).
    pub animations_exported: usize,
    /// Animation channels written.
    pub animation_channels: usize,
    /// Animation tracks not written: the node is not in this model (animations
    /// of a supermodel animate nodes of other models), or the keys are not
    /// strictly increasing in time.
    pub animation_channels_dropped: usize,
    /// (converter version 10) Position tracks whose keys were Bezier rows,
    /// written as densified linear keys (`BEZIER_SUBSTEPS` per interval).
    #[serde(default)]
    pub bezier_position_tracks: usize,
    /// (converter version 10) Baked supermodel clips whose position scale
    /// included the factor of a middle supermodel other than 1.
    #[serde(default)]
    pub inherited_clips_middle_scaled: usize,
    /// (converter version 11) Emitter controller tracks written to the clips'
    /// `extras.kotor.emitter_tracks`.
    #[serde(default)]
    pub emitter_tracks: usize,
    /// (converter version 11) Emitter controller tracks not written: an id
    /// with no name, keys that are not strictly increasing in time or not
    /// finite.
    #[serde(default)]
    pub emitter_tracks_dropped: usize,
    /// (converter version 13) Light controller tracks (colour, radius...)
    /// written to the clips' `extras.kotor.light_tracks`.
    #[serde(default)]
    pub light_tracks: usize,
    /// (converter version 13) Light controller tracks not written, for the
    /// reasons of `emitter_tracks_dropped`.
    #[serde(default)]
    pub light_tracks_dropped: usize,
    /// (converter version 14) Materials with an environment map
    /// (`surface.envmap`).
    #[serde(default)]
    pub surface_env: usize,
    /// (converter version 14) Materials with a bump map (`surface.bumpmap`).
    #[serde(default)]
    pub surface_bump: usize,
    /// (converter version 14) Materials with a frame-cycle texture
    /// (`surface.cycle`).
    #[serde(default)]
    pub surface_cycle: usize,
    /// (converter version 14) Materials with a water alpha
    /// (`surface.water_alpha`).
    #[serde(default)]
    pub surface_water: usize,
    /// (converter version 14) Materials with distortion (`surface.distort`).
    #[serde(default)]
    pub surface_distort: usize,
    /// (converter version 14) Materials with a procedure type other than
    /// cycle or water.
    #[serde(default)]
    pub surface_other_procedure: usize,
    /// (converter version 14) Environment or bump textures a material's TXI
    /// names that are not in the resource stack (counted per material).
    #[serde(default)]
    pub surface_named_missing: usize,
    /// (converter version 14) Mesh nodes whose self-illumination colour is a
    /// keyed controller (more than one row) on the node itself; the export
    /// reads only a single-row colour.
    #[serde(default)]
    pub self_illum_keyed: usize,
    /// (converter version 15) Mesh controller tracks (self-illumination
    /// colour, alpha) written to the clips' `extras.kotor.mesh_tracks`.
    #[serde(default)]
    pub mesh_tracks: usize,
    /// (converter version 15) Mesh controller tracks not written, for the
    /// reasons of `emitter_tracks_dropped`.
    #[serde(default)]
    pub mesh_tracks_dropped: usize,
    /// (converter version 16) Texture links left out because the texture is in
    /// [`ModelOptions::missing_textures`]: diffuse and lightmap links counted
    /// per material, emitter particle textures per emitter node. The sum of
    /// the three counters below.
    #[serde(default)]
    pub textures_omitted_missing: usize,
    /// (converter version 16) Materials whose diffuse texture is missing: no
    /// `baseColorTexture`, `extras.kotor.bitmap_missing` is true.
    #[serde(default)]
    pub diffuse_omitted_missing: usize,
    /// (converter version 16) Materials whose lightmap is missing: no
    /// `occlusionTexture`, `extras.kotor.lightmap_missing` is true.
    #[serde(default)]
    pub lightmaps_omitted_missing: usize,
    /// (converter version 16) Emitters whose particle texture is missing: no
    /// `texture_uri`, `extras.kotor.emitter.texture_missing` is true.
    #[serde(default)]
    pub emitter_textures_omitted_missing: usize,
}

/// The result of converting one model.
#[derive(Debug, Clone)]
pub struct ModelOutput {
    /// The `.glb` file.
    pub glb: Vec<u8>,
    /// Texture resrefs the model uses (bitmaps, lightmaps and emitter
    /// particle textures), lowercase.
    pub textures: BTreeSet<String>,
    /// The supermodel resref, lowercase.
    pub supermodel: Option<String>,
    /// Counts.
    pub report: ModelReport,
}

/// How a material treats the alpha of its base colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum AlphaMode {
    /// Alpha is ignored.
    Opaque,
    /// Alpha-tested.
    Mask,
    /// Alpha-blended.
    Blend,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct MaterialKey {
    bitmap: Option<String>,
    lightmap: Option<String>,
    mode: AlphaMode,
    /// The node alpha, as bits (always finite, in (0, 1]).
    alpha_bits: u32,
    additive: bool,
    decal: bool,
}

/// Chooses how a mesh is blended, after reone (9417f636,
/// `MeshSceneNode::isTransparent`): additive blending is transparent and
/// `punchthrough` is alpha-tested; otherwise a node alpha below 1 is blended;
/// a texture whose alpha is an environment or bump mask is opaque; any other
/// texture with an alpha channel is blended. Textures with no alpha channel
/// draw opaque.
///
/// Converter version 24 (ADR-0004 section 34) drops reone's exception for a
/// fully self-lit node: the original game makes alpha an opacity whatever the
/// self-illumination, so the self-lit glass of a kolto tank is see-through.
///
/// When the texture is unknown (`traits` is `None`) the mesh is blended only
/// when it has a transparency hint or a node alpha below 1.
#[must_use]
pub fn alpha_mode(hint: bool, node_alpha: f32, traits: Option<&TextureTraits>) -> AlphaMode {
    let Some(t) = traits else {
        return if hint || node_alpha < 1.0 {
            AlphaMode::Blend
        } else {
            AlphaMode::Opaque
        };
    };
    match t.blending {
        Blending::Additive => AlphaMode::Blend,
        Blending::PunchThrough => AlphaMode::Mask,
        Blending::Default => {
            if node_alpha < 1.0 {
                AlphaMode::Blend
            } else if t.alpha_is_mask {
                AlphaMode::Opaque
            } else if t.alpha_channel {
                AlphaMode::Blend
            } else {
                AlphaMode::Opaque
            }
        }
    }
}

/// The first `N` finite values of the first key of a node's controller, or
/// `None` when the node lacks the controller or the key is short or not finite
/// (a Bezier row keeps its value and drops its tangents).
fn controller_first_row<const N: usize>(node: &Node, type_id: u32) -> Option<[f32; N]> {
    node.controller(type_id)
        .and_then(|c| c.row(0))
        .and_then(|r| <[f32; N]>::try_from(r.get(..N)?).ok())
        .filter(|v| v.iter().all(|x| x.is_finite()))
}

/// The glTF attribute that carries a danglymesh's per-vertex weight in `x`
/// (`y` is 0). Godot's glTF importer maps `TEXCOORD_2` and `TEXCOORD_3` to the
/// mesh's `CUSTOM0` channel.
const DANGLY_WEIGHT_ATTRIBUTE: &str = "TEXCOORD_2";

/// The constraints of a danglymesh as a `TEXCOORD_2` array (two floats per
/// vertex: `constraint / 255` clamped to 0..=1, then 0), or `None` when the
/// mesh is not a danglymesh, the constraint count differs from the vertex
/// count or a constraint is not finite. 0 is a pinned vertex, 255 a free one.
fn dangly_weights(mesh: &Mesh) -> Option<Vec<f32>> {
    let d = mesh.dangly.as_ref()?;
    if d.constraints.is_empty()
        || d.constraints.len() != mesh.positions.len()
        || d.constraints.iter().any(|c| !c.is_finite())
    {
        return None;
    }
    Some(
        d.constraints
            .iter()
            .flat_map(|c| [(c / 255.0).clamp(0.0, 1.0), 0.0])
            .collect(),
    )
}

/// A mesh node's static `alpha` controller (1 when it has none).
fn node_alpha(node: &Node) -> f32 {
    node.controller(CONTROLLER_ALPHA)
        .filter(|c| c.row_count == 1)
        .and_then(|c| c.values.first().copied())
        .filter(|a| a.is_finite())
        .map_or(1.0, |a| a.clamp(0.0, 1.0))
}

/// Whether some animation keys the `alpha` controller of the node named
/// `name` to a value above 0 (a mesh that starts unseen and is faded in).
fn alpha_keyed_above_zero(mdl: &Mdl, name: &str) -> bool {
    mdl.animations.iter().any(|a| {
        a.nodes.iter().any(|n| {
            n.name.eq_ignore_ascii_case(name)
                && n.controller(CONTROLLER_ALPHA)
                    .is_some_and(|c| c.values.iter().any(|v| v.is_finite() && *v > 0.0))
        })
    })
}

/// A mesh node's static self-illumination colour (black when it has none).
fn node_self_illum(node: &Node) -> [f32; 3] {
    node.controller(CONTROLLER_SELF_ILLUM_COLOR)
        .filter(|c| c.row_count == 1)
        .and_then(|c| c.row(0))
        .and_then(|r| <[f32; 3]>::try_from(r.get(..3)?).ok())
        .filter(|c| c.iter().all(|v| v.is_finite()))
        .unwrap_or([0.0; 3])
}

struct Ctx<'a> {
    options: &'a ModelOptions,
    buffers: Buffers,
    meshes: Vec<Value>,
    materials: Vec<Value>,
    material_ids: BTreeMap<MaterialKey, usize>,
    images: Vec<Value>,
    image_ids: BTreeMap<String, usize>,
    textures: BTreeSet<String>,
    skins: Vec<Value>,
    report: ModelReport,
}

/// Converts a model to a GLB.
///
/// # Errors
///
/// [`AssetError::TooLarge`] when the buffer exceeds the GLB limits.
pub fn convert_model<'a>(
    mdl: &'a Mdl,
    options: &'a ModelOptions,
) -> Result<ModelOutput, AssetError> {
    let n = mdl.nodes.len();
    // Local and world transforms in glTF space.
    let mut world: Vec<Mat4> = Vec::with_capacity(n);
    let mut local: Vec<([f32; 3], [f32; 4], [f32; 3])> = Vec::with_capacity(n);
    for node in &mdl.nodes {
        let t = kotor_to_gltf_vec3(node.position);
        let q = kotor_to_gltf_quat(node.orientation);
        let s = rest_scale(node);
        let m = Mat4::from_trs(t, q, s);
        let w = match node.parent.and_then(|p| world.get(p)) {
            Some(parent) => parent.mul(&m),
            None => m,
        };
        local.push((t, q, s));
        world.push(w);
    }

    let mut ctx = Ctx {
        options,
        buffers: Buffers::default(),
        meshes: Vec::new(),
        materials: Vec::new(),
        material_ids: BTreeMap::new(),
        images: Vec::new(),
        image_ids: BTreeMap::new(),
        textures: BTreeSet::new(),
        skins: Vec::new(),
        report: ModelReport::default(),
    };
    ctx.report.nodes = n;

    let mut nodes_json: Vec<Value> = Vec::with_capacity(n);
    for (i, node) in mdl.nodes.iter().enumerate() {
        let mut obj = Map::new();
        obj.insert("name".into(), json!(node.name));
        if !node.children.is_empty() {
            obj.insert("children".into(), json!(node.children));
        }
        let (t, q, s) = local[i];
        if t != [0.0; 3] {
            obj.insert("translation".into(), json!(t));
        }
        if q != [0.0, 0.0, 0.0, 1.0] {
            obj.insert("rotation".into(), json!(q));
        }
        if s != [1.0; 3] {
            obj.insert("scale".into(), json!(s));
        }
        if let Some(mesh) = &node.mesh
            && let Some((mesh_id, skin_id)) = build_mesh(&mut ctx, mdl, i, node, mesh, &world)?
        {
            obj.insert("mesh".into(), json!(mesh_id));
            if let Some(s) = skin_id {
                obj.insert("skin".into(), json!(s));
            }
        }
        let mut kotor = node_extras(&mut ctx.report, node);
        if let Some(tex) = node.emitter.as_ref().and_then(|e| e.texture_name())
            && let Some(emitter) = kotor.get_mut("emitter").and_then(Value::as_object_mut)
        {
            // The particle texture is converted with the model's other
            // textures; the frontend finds it by this URI (relative to the
            // model file, like the image URIs).
            ctx.textures.insert(tex.to_owned());
            if ctx.options.missing_textures.contains(tex) {
                // (converter version 16) Not in the stack: no texture file, so no URI.
                emitter.insert("texture_missing".into(), json!(true));
                ctx.report.textures_omitted_missing += 1;
                ctx.report.emitter_textures_omitted_missing += 1;
            } else {
                emitter.insert(
                    "texture_uri".into(),
                    json!(format!("{}{}.dds", ctx.options.texture_uri_prefix, tex)),
                );
            }
        }
        obj.insert("extras".into(), json!({ "kotor": kotor }));
        nodes_json.push(Value::Object(obj));
    }

    let (animations, non_shadowed_anims) = build_animations(&mut ctx, mdl)?;

    let mut root = Map::new();
    root.insert(
        "asset".into(),
        json!({
            "version": "2.0",
            "generator": format!("{CONVERTER_NAME} {CONVERTER_VERSION}"),
        }),
    );
    root.insert("scene".into(), json!(0));
    root.insert("scenes".into(), json!([{ "nodes": [0] }]));
    root.insert("nodes".into(), Value::Array(nodes_json));
    if !ctx.meshes.is_empty() {
        root.insert("meshes".into(), Value::Array(ctx.meshes.clone()));
    }
    if !ctx.materials.is_empty() {
        root.insert("materials".into(), Value::Array(ctx.materials.clone()));
    }
    if !ctx.images.is_empty() {
        let textures: Vec<Value> = (0..ctx.images.len())
            .map(|i| json!({ "source": i, "sampler": 0 }))
            .collect();
        root.insert("images".into(), Value::Array(ctx.images.clone()));
        root.insert("textures".into(), Value::Array(textures));
        root.insert(
            "samplers".into(),
            json!([{ "magFilter": 9729, "minFilter": 9987, "wrapS": 10497, "wrapT": 10497 }]),
        );
    }
    if !ctx.skins.is_empty() {
        root.insert("skins".into(), Value::Array(ctx.skins.clone()));
    }
    if !animations.is_empty() {
        root.insert("animations".into(), Value::Array(animations));
    }
    if !ctx.buffers.is_empty() {
        root.insert(
            "bufferViews".into(),
            Value::Array(ctx.buffers.views().to_vec()),
        );
        root.insert(
            "accessors".into(),
            Value::Array(ctx.buffers.accessors().to_vec()),
        );
        root.insert(
            "buffers".into(),
            json!([{ "byteLength": ctx.buffers.bin().len().next_multiple_of(4) }]),
        );
    }
    root.insert(
        "extras".into(),
        json!({ "kotor": model_extras(mdl, &non_shadowed_anims) }),
    );

    ctx.report.materials = ctx.materials.len();
    let glb = write_glb(&Value::Object(root), ctx.buffers.bin())?;
    Ok(ModelOutput {
        glb,
        textures: ctx.textures,
        supermodel: mdl.header.supermodel.clone(),
        report: ctx.report,
    })
}

/// The node's rest scale: a single-key, single-column scale controller.
fn rest_scale(node: &Node) -> [f32; 3] {
    node.controller(CONTROLLER_SCALE)
        .filter(|c| c.row_count == 1 && c.base_columns() == 1)
        .and_then(|c| c.values.first().copied())
        .filter(|s| s.is_finite() && *s > 0.0)
        .map_or([1.0; 3], |s| [s; 3])
}

fn model_extras(mdl: &Mdl, animations: &[&Animation]) -> Value {
    let anim_json: Vec<Value> = animations
        .iter()
        .map(|a| {
            json!({
                "name": a.name,
                "length": a.length,
                "transition": a.transition_time,
                "root": a.anim_root,
                "events": a.events.iter().map(|e| json!([e.time, e.name])).collect::<Vec<_>>(),
            })
        })
        .collect();
    json!({
        "name": mdl.header.name,
        "engine": mdl.header.engine.label(),
        "classification": mdl.header.classification,
        "supermodel": mdl.header.supermodel,
        "animation_scale": mdl.header.animation_scale,
        "fogged": mdl.header.affected_by_fog,
        "radius": mdl.header.radius,
        "bounding_box": mdl.header.bounding_box,
        "axes": "kotor z-up -> gltf y-up: (x, y, z) -> (x, z, -y)",
        "animations": anim_json,
    })
}

fn node_extras(report: &mut ModelReport, node: &Node) -> Value {
    let mut k = Map::new();
    k.insert("type".into(), json!(node.node_type().label()));
    k.insert("node_number".into(), json!(node.node_number));
    k.insert("flags".into(), json!(node.flags));
    if let Some(l) = &node.light {
        report.lights += 1;
        let mut light = json!({
            "priority": l.priority, "ambient_only": l.ambient_only,
            "dynamic_type": l.dynamic_type, "affect_dynamic": l.affect_dynamic,
            "shadow": l.shadow, "flare": l.flare, "fading": l.fading,
            "flare_radius": l.flare_radius, "flare_textures": l.flare_textures,
            // (converter version 18) The authored flare lists, parallel to the
            // textures: size, position along the lamp-to-screen-centre line and
            // colour shift of each.
            "flare_sizes": l.flare_sizes, "flare_positions": l.flare_positions,
            "flare_color_shifts": l.flare_color_shifts,
        });
        // (converter version 13) The lighting values live in the node's
        // controllers; the first key is the value. An absent (or non-finite)
        // controller leaves its field out.
        if let Some(map) = light.as_object_mut() {
            if let Some(c) = controller_first_row::<3>(node, CONTROLLER_LIGHT_COLOR) {
                map.insert("color".into(), json!(c));
            }
            for (field, id) in [
                ("radius", CONTROLLER_LIGHT_RADIUS),
                ("multiplier", CONTROLLER_LIGHT_MULTIPLIER),
                ("shadow_radius", CONTROLLER_LIGHT_SHADOW_RADIUS),
                (
                    "vertical_displacement",
                    CONTROLLER_LIGHT_VERTICAL_DISPLACEMENT,
                ),
            ] {
                if let Some([v]) = controller_first_row::<1>(node, id) {
                    map.insert(field.into(), json!(v));
                }
            }
        }
        k.insert("light".into(), light);
    }
    if let Some(e) = &node.emitter {
        report.emitters += 1;
        k.insert(
            "emitter".into(),
            json!({
                "update": e.update, "render": e.render, "blend": e.blend,
                "texture": e.texture, "chunk": e.chunk_name,
                "x_grid": e.x_grid, "y_grid": e.y_grid, "two_sided": e.two_sided,
                "loop": e.looping, "render_order": e.render_order, "flags": e.flags,
                "dead_space": e.dead_space, "blast_radius": e.blast_radius,
                "blast_length": e.blast_length, "branch_count": e.branch_count,
                "control_point_smoothing": e.control_point_smoothing,
                "spawn_type": e.spawn_type,
                // (converter version 18) `flags` is read from the right place now
                // (the 4-byte word after the depth texture name); a cache of
                // version 17 or older carries a wrong word and no `depth_texture`.
                "frame_blending": e.frame_blending, "depth_texture": e.depth_texture,
            }),
        );
    }
    if let Some(r) = &node.reference {
        report.references += 1;
        k.insert(
            "reference".into(),
            json!({ "model": r.model, "reattachable": r.reattachable }),
        );
    }
    if let Some(m) = &node.mesh {
        let mut mesh = Map::new();
        mesh.insert("render".into(), json!(m.render));
        mesh.insert("shadow".into(), json!(m.shadow));
        mesh.insert("lightmapped".into(), json!(m.lightmapped));
        mesh.insert("transparency_hint".into(), json!(m.transparency_hint));
        mesh.insert("bitmap".into(), json!(m.bitmap_name()));
        mesh.insert("lightmap".into(), json!(m.lightmap_name()));
        mesh.insert("diffuse".into(), json!(m.diffuse));
        mesh.insert("ambient".into(), json!(m.ambient));
        // (converter version 13) The static self-illumination colour, when not
        // black, for a frontend that makes the surface glow.
        let self_illum = node_self_illum(node);
        if node
            .controller(CONTROLLER_SELF_ILLUM_COLOR)
            .is_some_and(|c| c.row_count > 1)
        {
            report.self_illum_keyed += 1;
        }
        if self_illum.iter().any(|c| *c > 0.0) {
            mesh.insert("self_illum".into(), json!(self_illum));
        }
        if m.animate_uv {
            mesh.insert(
                "uv_animation".into(),
                json!({
                    "direction": m.uv_direction,
                    "jitter": m.uv_jitter,
                    "jitter_speed": m.uv_jitter_speed,
                }),
            );
        }
        if m.aabb.is_some() {
            mesh.insert("aabb".into(), json!(true));
        }
        if let Some(d) = &m.dangly {
            // (converter version 15) The constraints are the mesh's
            // weight attribute when the mesh has one per vertex; a static
            // fallback has no `weight_attribute`.
            let raw_max = d
                .constraints
                .iter()
                .copied()
                .filter(|c| c.is_finite())
                .fold(0.0_f32, f32::max);
            let mut dangly = json!({
                "displacement": d.displacement, "tightness": d.tightness,
                "period": d.period, "constraints": d.constraints.len(),
                "max_constraint": raw_max,
            });
            if dangly_weights(m).is_some()
                && let Some(map) = dangly.as_object_mut()
            {
                map.insert("weight_attribute".into(), json!(DANGLY_WEIGHT_ATTRIBUTE));
            }
            mesh.insert("dangly".into(), dangly);
        }
        k.insert("mesh".into(), Value::Object(mesh));
    }
    let class = node.controller_class();
    let mut statics = Map::new();
    for c in &node.controllers {
        if matches!(
            c.type_id,
            CONTROLLER_POSITION | CONTROLLER_ORIENTATION | CONTROLLER_SCALE
        ) || c.row_count != 1
        {
            continue;
        }
        let Some(row) = c.row(0) else { continue };
        let name = controller_name(class, c.type_id)
            .map_or_else(|| format!("controller_{}", c.type_id), str::to_owned);
        statics.insert(name, json!(row));
    }
    if !statics.is_empty() {
        k.insert("static_controllers".into(), Value::Object(statics));
    }
    Value::Object(k)
}

/// The glTF image of texture `resref`, made on first use; `None` when the
/// texture is missing from the stack (converter version 16: no image entry,
/// no link). The resref still joins the model's texture set, so the cache
/// index lists it as missing.
fn image_for(ctx: &mut Ctx<'_>, resref: &str) -> Option<usize> {
    ctx.textures.insert(resref.to_owned());
    if ctx.options.missing_textures.contains(resref) {
        return None;
    }
    if let Some(&i) = ctx.image_ids.get(resref) {
        return Some(i);
    }
    let uri = format!("{}{}.dds", ctx.options.texture_uri_prefix, resref);
    ctx.images.push(json!({ "uri": uri, "name": resref }));
    let i = ctx.images.len() - 1;
    ctx.image_ids.insert(resref.to_owned(), i);
    Some(i)
}

/// TXI directives that only describe a bitmap font; they are left out of a
/// material's raw `txi`.
const FONT_DIRECTIVES: [&str; 9] = [
    "numchars",
    "fontheight",
    "baselineheight",
    "upperleftcoords",
    "lowerrightcoords",
    "spacingr",
    "spacingb",
    "caretindent",
    "texturewidth",
];

/// The distortion directives, in the order `surface.distort` lists them.
const DISTORT_DIRECTIVES: [&str; 7] = [
    "distort",
    "distortionamplitude",
    "speed",
    "channeltranslate",
    "channelscale",
    "defaultwidth",
    "defaultheight",
];

/// The first value of directive `key` in a TXI, trimmed (keys are lowercase).
fn txi_value<'a>(txi: &'a [(String, String)], key: &str) -> Option<&'a str> {
    txi.iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.trim())
        .filter(|v| !v.is_empty())
}

/// A TXI directive's first number (a finite one).
fn txi_f64(txi: &[(String, String)], key: &str) -> Option<f64> {
    txi_value(txi, key)?
        .split_whitespace()
        .next()?
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
}

/// A number as JSON: an integer when it is whole, otherwise a float.
fn number_json(v: f64) -> Value {
    if v.fract() == 0.0 && v.abs() < 1e9 {
        #[allow(clippy::cast_possible_truncation)]
        return json!(v as i64);
    }
    json!(v)
}

/// A texture resref named by a TXI directive: lowercase, and not `null`.
fn txi_resref(txi: &[(String, String)], key: &str) -> Option<String> {
    txi_value(txi, key)
        .map(str::to_ascii_lowercase)
        .filter(|v| v != "null")
}

/// The environment map a TXI names: `envmaptexture`, else
/// `bumpyshinytexture`.
fn txi_envmap(txi: &[(String, String)]) -> Option<String> {
    txi_resref(txi, "envmaptexture").or_else(|| txi_resref(txi, "bumpyshinytexture"))
}

/// The bump map a TXI names (`bumpmaptexture`), lowercase. The converter
/// examines the pixels of this one texture to tell a height map from a normal
/// map.
#[must_use]
pub fn surface_bump_name(txi: &[(String, String)]) -> Option<String> {
    txi_resref(txi, "bumpmaptexture")
}

/// The textures a TXI names for a surface: the environment map
/// (`envmaptexture`, else `bumpyshinytexture`) and the bump map
/// (`bumpmaptexture`), lowercase, in that order, without repeats. The
/// converter looks these up for [`ModelOptions::surfaces`].
#[must_use]
pub fn surface_texture_names(txi: &[(String, String)]) -> Vec<String> {
    let mut out = Vec::new();
    for name in [txi_envmap(txi), surface_bump_name(txi)]
        .into_iter()
        .flatten()
    {
        if !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

/// The `extras.kotor.surface` object of a material whose bitmap is
/// `bitmap` (converter version 14), or `None` when the bitmap's TXI asks for
/// no environment map, bump map, procedural texture, water or distortion.
/// Adds the textures it names to the model's texture set.
fn surface_for(ctx: &mut Ctx<'_>, bitmap: &str) -> Option<Value> {
    let options = ctx.options;
    let own = options.surfaces.get(bitmap)?;
    let txi = own.txi.as_slice();
    let prefix = options.texture_uri_prefix.as_str();
    let mut s = Map::new();

    // Environment map: a cube map (six faces), or a 2D image.
    if let Some(env) = txi_envmap(txi) {
        ctx.textures.insert(env.clone());
        // (v19) One `.dds` for both kinds; `envmap_kind` says what is in it.
        let (uris, kind): (Vec<String>, Option<&str>) = match options.surfaces.get(&env) {
            Some(t) => (
                vec![format!("{prefix}{env}.dds")],
                Some(if t.kind == TextureKind::Cube {
                    "cube"
                } else {
                    "2d"
                }),
            ),
            None => {
                ctx.report.surface_named_missing += 1;
                (Vec::new(), None)
            }
        };
        s.insert("envmap".into(), json!(env));
        s.insert("envmap_uris".into(), json!(uris));
        if let Some(kind) = kind {
            s.insert("envmap_kind".into(), json!(kind));
        }
        ctx.report.surface_env += 1;
    }

    // Bump map: `bumpmaptexture` only. (`bumpyshinytexture` names a cube map
    // in the K1CP data, never a bump map, so it is the environment map above.)
    if let Some(bump) = surface_bump_name(txi) {
        ctx.textures.insert(bump.clone());
        s.insert("bumpmap".into(), json!(bump));
        let mut scale = 1.0;
        let mut height = false;
        if let Some(t) = options.surfaces.get(&bump) {
            s.insert("bumpmap_uri".into(), json!(format!("{prefix}{bump}.dds")));
            // The scale is the bump texture's own `bumpmapscaling`. Whether it
            // is a height map comes from its pixels, not from `isbumpmap`:
            // in the K1CP data that flag is on colour (normal-map) images as
            // well as on greyscale ones, and some greyscale TGAs lack it. A
            // greyscale image is a height map the frontend turns into
            // normals; a colour image is already a normal map.
            scale = txi_f64(&t.txi, "bumpmapscaling").unwrap_or(1.0);
            height = t.greyscale == Some(true);
        } else {
            ctx.report.surface_named_missing += 1;
        }
        s.insert("bump_scale".into(), json!(scale));
        s.insert("bump_is_height".into(), json!(height));
        ctx.report.surface_bump += 1;
    }

    // Procedural textures: frame cycling and water.
    if let Some(p) = txi_value(txi, "proceduretype") {
        let p = p.to_ascii_lowercase();
        if p != "cycle" && p != "water" {
            ctx.report.surface_other_procedure += 1;
        }
        s.insert("procedure".into(), json!(p));
    }
    let mut cycle = Map::new();
    for key in ["numx", "numy", "fps"] {
        if let Some(v) = txi_f64(txi, key) {
            cycle.insert(key.into(), number_json(v));
        }
    }
    if !cycle.is_empty() {
        s.insert("cycle".into(), Value::Object(cycle));
        ctx.report.surface_cycle += 1;
    }
    if let Some(v) = txi_f64(txi, "wateralpha") {
        s.insert("water_alpha".into(), number_json(v));
        ctx.report.surface_water += 1;
    }
    if txi_value(txi, "distort").is_some() || txi_value(txi, "distortionamplitude").is_some() {
        let mut d = Map::new();
        for key in DISTORT_DIRECTIVES {
            if let Some(v) = txi_f64(txi, key) {
                d.insert(key.into(), number_json(v));
            }
        }
        if !d.is_empty() {
            s.insert("distort".into(), Value::Object(d));
            ctx.report.surface_distort += 1;
        }
    }

    if s.is_empty() {
        return None;
    }
    let raw: Map<String, Value> = txi
        .iter()
        // Not font directives, and not the continuation rows of a matrix
        // directive (`channelscale`, `upperleftcoords`), which the TXI
        // reader turns into keys that start with a digit.
        .filter(|(k, _)| {
            !FONT_DIRECTIVES.contains(&k.as_str())
                && !k.starts_with(|c: char| c.is_ascii_digit() || c == '.' || c == '-')
        })
        .map(|(k, v)| (k.to_ascii_lowercase(), json!(v)))
        .collect();
    s.insert("txi".into(), Value::Object(raw));
    Some(Value::Object(s))
}

fn material_for(ctx: &mut Ctx<'_>, key: MaterialKey) -> usize {
    if let Some(&i) = ctx.material_ids.get(&key) {
        return i;
    }
    let mut pbr = Map::new();
    pbr.insert("metallicFactor".into(), json!(0.0));
    pbr.insert("roughnessFactor".into(), json!(1.0));
    // (converter version 16) A texture that is not in the stack gets no image:
    // a missing diffuse leaves the plain base colour, a missing lightmap
    // leaves the surface unlit by a lightmap.
    let mut bitmap_missing = false;
    let mut lightmap_missing = false;
    if let Some(b) = &key.bitmap {
        if let Some(image) = image_for(ctx, b) {
            pbr.insert("baseColorTexture".into(), json!({ "index": image }));
        } else {
            bitmap_missing = true;
        }
    }
    let mut m = Map::new();
    m.insert(
        "name".into(),
        json!(
            key.bitmap
                .clone()
                .unwrap_or_else(|| "untextured".to_owned())
        ),
    );
    let alpha = f32::from_bits(key.alpha_bits);
    if alpha < 1.0 {
        pbr.insert("baseColorFactor".into(), json!([1.0, 1.0, 1.0, alpha]));
    }
    m.insert("pbrMetallicRoughness".into(), Value::Object(pbr));
    if let Some(l) = &key.lightmap {
        if let Some(image) = image_for(ctx, l) {
            m.insert(
                "occlusionTexture".into(),
                json!({ "index": image, "texCoord": 1 }),
            );
        } else {
            lightmap_missing = true;
        }
    }
    match key.mode {
        AlphaMode::Opaque => {}
        AlphaMode::Mask => {
            m.insert("alphaMode".into(), json!("MASK"));
            m.insert("alphaCutoff".into(), json!(ALPHA_CUTOFF));
        }
        AlphaMode::Blend => {
            m.insert("alphaMode".into(), json!("BLEND"));
        }
    }
    if key.decal {
        m.insert("doubleSided".into(), json!(true));
    }
    let mut kotor = Map::new();
    kotor.insert("bitmap".into(), json!(key.bitmap));
    kotor.insert("lightmap".into(), json!(key.lightmap));
    if bitmap_missing {
        kotor.insert("bitmap_missing".into(), json!(true));
        ctx.report.diffuse_omitted_missing += 1;
        ctx.report.textures_omitted_missing += 1;
    }
    if lightmap_missing {
        kotor.insert("lightmap_missing".into(), json!(true));
        ctx.report.lightmaps_omitted_missing += 1;
        ctx.report.textures_omitted_missing += 1;
    }
    if key.additive {
        kotor.insert("blending".into(), json!("additive"));
    }
    if let Some(bitmap) = &key.bitmap
        && let Some(surface) = surface_for(ctx, bitmap)
    {
        kotor.insert("surface".into(), surface);
    }
    m.insert("extras".into(), json!({ "kotor": kotor }));
    ctx.materials.push(Value::Object(m));
    let i = ctx.materials.len() - 1;
    ctx.material_ids.insert(key, i);
    i
}

fn flatten3(v: &[[f32; 3]]) -> Vec<f32> {
    v.iter().flat_map(|p| kotor_to_gltf_vec3(*p)).collect()
}

/// Magnitude from which a texture coordinate addresses no texel: at 2^24 an
/// `f32` has no fraction left, so the place inside the texture is lost
/// (ADR-0004 section 43). The game's real coordinates stay below 10^4 tiles,
/// minigame camera models reach about 10^6; the broken ones are 10^30 or more.
pub const UV_SAMPLABLE_LIMIT: f32 = 16_777_216.0;

/// Whether a texture coordinate can address a texel: finite, and of a
/// magnitude below [`UV_SAMPLABLE_LIMIT`] on both axes.
pub fn uv_is_samplable(uv: [f32; 2]) -> bool {
    uv.iter()
        .all(|c| c.is_finite() && c.abs() < UV_SAMPLABLE_LIMIT)
}

fn flatten_uv(v: &[[f32; 2]]) -> Vec<f32> {
    v.iter().flat_map(|p| kotor_to_gltf_uv(*p)).collect()
}

/// Builds the glTF mesh (and skin) of a mesh node. Returns the mesh and skin
/// ids, or `None` when the node has nothing to draw.
fn build_mesh(
    ctx: &mut Ctx<'_>,
    mdl: &Mdl,
    node_index: usize,
    node: &Node,
    mesh: &Mesh,
    world: &[Mat4],
) -> Result<Option<(usize, Option<usize>)>, AssetError> {
    let Some(saber) = &mesh.saber else {
        return build_mesh_data(ctx, mdl, node_index, node, mesh, world);
    };
    // A lightsaber blade (converter version 12): the faces are synthesised
    // from the raw arrays and the node then goes through the same path as any
    // other mesh, so its texture, additive blending, render flag and alpha are
    // handled like those of the glow planes. A payload that is not a blade
    // gives no geometry and a counted skip.
    let built = crate::saber::synthesize(saber).and_then(|g| {
        let mut blade = mesh.clone();
        blade.saber = None;
        blade.vertex_count = u16::try_from(g.positions.len()).ok()?;
        blade.positions = g.positions;
        blade.normals = g.normals;
        blade.uvs = [g.uvs, Vec::new(), Vec::new(), Vec::new()];
        blade.faces = g
            .faces
            .into_iter()
            .map(|vertices| cotoroid_formats::mdl::Face {
                normal: [0.0; 3],
                plane_distance: 0.0,
                material: 0,
                adjacent: [u16::MAX; 3],
                vertices,
            })
            .collect();
        Some(blade)
    });
    let result = match built {
        Some(blade) => build_mesh_data(ctx, mdl, node_index, node, &blade, world)?,
        None => None,
    };
    if result.is_some() {
        ctx.report.saber_nodes_exported += 1;
    } else {
        ctx.report.saber_nodes_skipped += 1;
    }
    Ok(result)
}

/// The drawn meshes of a body that name no texture and wait for one from
/// outside (converter version 33, ADR-0004 section 44): each skin, and, in a
/// model none of whose drawn meshes names a texture, each other mesh with
/// texture coordinates. The bones and blockers of other models, which are not
/// drawn, are not among them.
fn unnamed_meshes(mdl: &Mdl) -> Vec<usize> {
    let drawn = |mesh: &Mesh| mesh.render && mesh.aabb.is_none();
    let bare = !mdl.nodes.iter().any(|n| {
        n.mesh
            .as_ref()
            .is_some_and(|m| drawn(m) && m.bitmap_name().is_some())
    });
    mdl.nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| {
            n.mesh.as_ref().is_some_and(|m| {
                drawn(m)
                    && m.bitmap_name().is_none()
                    && !m.uvs[0].is_empty()
                    && (bare || m.skin.is_some())
            })
        })
        .map(|(i, _)| i)
        .collect()
}

/// Whether `mdl` has drawn meshes that name no texture and wait for one from
/// outside, as the bodies `appearance.2da` textures can do.
#[must_use]
pub fn waits_for_texture(mdl: &Mdl) -> bool {
    !unnamed_meshes(mdl).is_empty()
}

/// Gives those meshes the texture `bitmap`, as if the file named it. Returns
/// how many there were.
pub fn dress_unnamed_meshes(mdl: &mut Mdl, bitmap: &str) -> usize {
    let meshes = unnamed_meshes(mdl);
    for i in &meshes {
        if let Some(mesh) = &mut mdl.nodes[*i].mesh {
            bitmap.clone_into(&mut mesh.bitmap);
        }
    }
    meshes.len()
}

/// The mesh path shared by trimeshes and synthesised blades.
fn build_mesh_data(
    ctx: &mut Ctx<'_>,
    mdl: &Mdl,
    node_index: usize,
    node: &Node,
    mesh: &Mesh,
    world: &[Mat4],
) -> Result<Option<(usize, Option<usize>)>, AssetError> {
    // The game draws a mesh only when its render flag is set, it is not the
    // AABB walkmesh, and it has a bitmap (reone 9417f636,
    // src/libs/scene/node/mesh.cpp, MeshSceneNode::shouldRender). Drawing the
    // others puts walkmesh copies and shadow/blocker geometry over the
    // visible surfaces, where they z-fight.
    if !mesh.render || mesh.aabb.is_some() || mesh.bitmap_name().is_none() {
        ctx.report.hidden_meshes_skipped += 1;
        return Ok(None);
    }
    // A node whose alpha controller starts at 0 is not drawn either
    // (`shouldRender`), unless a clip fades it in: `shouldRender` reads the
    // current alpha, so a node a clip keys above 0 is drawn while it plays
    // (converter version 23, ADR-0004 section 33: the start lights of the
    // swoop race). Such a mesh is written at full opacity; its static 0 stays
    // in `extras.kotor.static_controllers`, where the frontend starts from.
    let mut alpha = node_alpha(node);
    if alpha <= 0.0 {
        if !alpha_keyed_above_zero(mdl, &node.name) {
            ctx.report.hidden_meshes_skipped += 1;
            return Ok(None);
        }
        ctx.report.faded_in_meshes += 1;
        alpha = 1.0;
    }
    if mesh.anim_mesh.is_some() {
        ctx.report.anim_mesh_nodes_static += 1;
    }
    let vcount = mesh.positions.len();
    // (converter version 15) A danglymesh's constraints become a per-vertex
    // weight attribute when there is one per vertex; otherwise the mesh is
    // exported static.
    let dangly_weights = dangly_weights(mesh);
    if let Some(d) = &mesh.dangly {
        ctx.report.dangly_meshes += 1;
        match &dangly_weights {
            Some(w) => {
                ctx.report.dangly_meshes_weighted += 1;
                ctx.report.dangly_constraints_exported += w.len() / 2;
            }
            None => {
                ctx.report.dangly_meshes_static += 1;
                ctx.report.dangly_constraints_dropped += d.constraints.len();
            }
        }
    }
    let valid_faces: Vec<[u16; 3]> = mesh
        .faces
        .iter()
        .map(|f| f.vertices)
        .filter(|v| v.iter().all(|&i| usize::from(i) < vcount))
        .collect();
    ctx.report.invalid_faces_dropped += mesh.faces.len() - valid_faces.len();
    // (converter version 32, ADR-0004 section 43) A face with a texture
    // coordinate that addresses no texel is not drawn. Korriban's rooms carry
    // faces with a u of -1e30 or float-max on one corner, stacked exactly on a
    // twin with good coordinates; drawn, they sample noise that crawls as the
    // camera moves.
    let sampled = |v: &[u16; 3]| {
        mesh.uvs[..2].iter().all(|set| {
            set.len() != vcount || v.iter().all(|&i| uv_is_samplable(set[usize::from(i)]))
        })
    };
    let before = valid_faces.len();
    let valid_faces: Vec<[u16; 3]> = valid_faces.into_iter().filter(sampled).collect();
    ctx.report.unsamplable_uv_faces_dropped += before - valid_faces.len();
    if vcount == 0 || valid_faces.is_empty() {
        ctx.report.empty_meshes += 1;
        return Ok(None);
    }

    let mut attributes = Map::new();
    let positions = ctx.buffers.add_f32(
        &flatten3(&mesh.positions),
        3,
        "VEC3",
        true,
        Some(TARGET_ARRAY_BUFFER),
    )?;
    attributes.insert("POSITION".into(), json!(positions));
    if mesh.normals.len() == vcount {
        let a = ctx.buffers.add_f32(
            &flatten3(&mesh.normals),
            3,
            "VEC3",
            false,
            Some(TARGET_ARRAY_BUFFER),
        )?;
        attributes.insert("NORMAL".into(), json!(a));
    }
    let has_uv0 = mesh.uvs[0].len() == vcount;
    let has_uv1 = mesh.uvs[1].len() == vcount;
    if has_uv0 {
        let a = ctx.buffers.add_f32(
            &flatten_uv(&mesh.uvs[0]),
            2,
            "VEC2",
            false,
            Some(TARGET_ARRAY_BUFFER),
        )?;
        attributes.insert("TEXCOORD_0".into(), json!(a));
    }
    if has_uv1 {
        let a = ctx.buffers.add_f32(
            &flatten_uv(&mesh.uvs[1]),
            2,
            "VEC2",
            false,
            Some(TARGET_ARRAY_BUFFER),
        )?;
        attributes.insert("TEXCOORD_1".into(), json!(a));
    }
    if let Some(weights) = &dangly_weights {
        // glTF wants texture coordinate sets contiguous from 0: zero-fill the
        // sets the mesh lacks. The material choice below keeps following the
        // mesh's real second UV set (`has_uv1`).
        let zeros = vec![0.0_f32; vcount * 2];
        for (set, present) in [("TEXCOORD_0", has_uv0), ("TEXCOORD_1", has_uv1)] {
            if !present {
                let a = ctx
                    .buffers
                    .add_f32(&zeros, 2, "VEC2", false, Some(TARGET_ARRAY_BUFFER))?;
                attributes.insert(set.into(), json!(a));
            }
        }
        let a = ctx
            .buffers
            .add_f32(weights, 2, "VEC2", false, Some(TARGET_ARRAY_BUFFER))?;
        attributes.insert(DANGLY_WEIGHT_ATTRIBUTE.into(), json!(a));
    }

    // Skin.
    let mut skin_id = None;
    if let Some(skin) = &mesh.skin {
        match skin_data(ctx, mdl, node_index, skin, vcount, world) {
            Some(data) => {
                let joints = ctx.buffers.add_u16(
                    &data.joint_indices,
                    4,
                    "VEC4",
                    Some(TARGET_ARRAY_BUFFER),
                )?;
                let weights = ctx.buffers.add_f32(
                    &data.weights,
                    4,
                    "VEC4",
                    false,
                    Some(TARGET_ARRAY_BUFFER),
                )?;
                attributes.insert("JOINTS_0".into(), json!(joints));
                attributes.insert("WEIGHTS_0".into(), json!(weights));
                let ibm = ctx
                    .buffers
                    .add_f32(&data.inverse_bind, 16, "MAT4", false, None)?;
                ctx.skins.push(json!({
                    "joints": data.joints,
                    "inverseBindMatrices": ibm,
                    "name": node.name,
                }));
                skin_id = Some(ctx.skins.len() - 1);
                ctx.report.skins_exported += 1;
            }
            None => ctx.report.skins_dropped += 1,
        }
    }

    let indices: Vec<u16> = valid_faces.iter().flatten().copied().collect();
    let index_accessor =
        ctx.buffers
            .add_u16(&indices, 1, "SCALAR", Some(TARGET_ELEMENT_ARRAY_BUFFER))?;
    let traits = mesh
        .bitmap_name()
        .and_then(|b| ctx.options.textures.get(b))
        .copied();
    let mode = alpha_mode(mesh.transparency_hint != 0, alpha, traits.as_ref());
    let material = material_for(
        ctx,
        MaterialKey {
            bitmap: mesh.bitmap_name().map(str::to_owned),
            lightmap: if has_uv1 {
                mesh.lightmap_name().map(str::to_owned)
            } else {
                None
            },
            mode,
            alpha_bits: alpha.to_bits(),
            additive: traits.is_some_and(|t| t.blending == Blending::Additive),
            decal: traits.is_some_and(|t| t.decal),
        },
    );
    ctx.meshes.push(json!({
        "name": node.name,
        "primitives": [{
            "attributes": Value::Object(attributes),
            "indices": index_accessor,
            "material": material,
            "mode": 4,
        }],
    }));
    ctx.report.meshes += 1;
    ctx.report.vertices += vcount;
    ctx.report.triangles += valid_faces.len();
    Ok(Some((ctx.meshes.len() - 1, skin_id)))
}

struct SkinData {
    joints: Vec<usize>,
    inverse_bind: Vec<f32>,
    joint_indices: Vec<u16>,
    weights: Vec<f32>,
}

/// Joint nodes, inverse bind matrices and per-vertex joints and weights of a
/// skin, or `None` when the bone map has a gap or the data is unusable.
fn skin_data(
    _ctx: &Ctx<'_>,
    mdl: &Mdl,
    mesh_node: usize,
    skin: &Skin,
    vcount: usize,
    world: &[Mat4],
) -> Option<SkinData> {
    if skin.bone_weights.len() != vcount || skin.bone_indices.len() != vcount {
        return None;
    }
    let mut by_bone: BTreeMap<usize, usize> = BTreeMap::new();
    for (node, v) in skin.bone_map.iter().enumerate() {
        if node < mdl.nodes.len() && v.is_finite() && *v >= 0.0 && *v < 65_535.0 {
            by_bone.entry(v.round() as usize).or_insert(node);
        }
    }
    let count = by_bone.keys().next_back()? + 1;
    let joints: Vec<usize> = (0..count)
        .map(|b| by_bone.get(&b).copied())
        .collect::<Option<Vec<_>>>()?;
    let mesh_world = world.get(mesh_node)?;
    let mut inverse_bind = Vec::with_capacity(joints.len() * 16);
    for &j in &joints {
        let joint_world = world.get(j)?;
        let ibm = joint_world.inverse_affine()?.mul(mesh_world);
        inverse_bind.extend_from_slice(&ibm.to_f32());
    }
    let mut joint_indices = Vec::with_capacity(vcount * 4);
    let mut weights = Vec::with_capacity(vcount * 4);
    for (w, ix) in skin.bone_weights.iter().zip(&skin.bone_indices) {
        let mut js = [0_u16; 4];
        let mut ws = [0.0_f32; 4];
        for k in 0..4 {
            let (wk, ik) = (w[k], ix[k]);
            if wk.is_finite() && wk > 0.0 && ik.is_finite() && ik >= 0.0 {
                let b = ik.round() as usize;
                if b < count {
                    js[k] = u16::try_from(b).ok()?;
                    ws[k] = wk;
                }
            }
        }
        let sum: f32 = ws.iter().sum();
        if sum > 1e-6 {
            for x in &mut ws {
                *x /= sum;
            }
        } else {
            ws = [1.0, 0.0, 0.0, 0.0];
        }
        joint_indices.extend_from_slice(&js);
        weights.extend_from_slice(&ws);
    }
    Some(SkinData {
        joints,
        inverse_bind,
        joint_indices,
        weights,
    })
}

// ---- animations --------------------------------------------------------------

/// Writes animations (own animations followed by inherited supermodel animations) as glTF clips.
///
fn has_ancestor(nodes: &[Node], mut current: usize, anim_root: &str) -> bool {
    let anim_root_trimmed = anim_root.trim();
    if anim_root_trimmed.is_empty() {
        return true;
    }
    loop {
        if nodes[current].name.eq_ignore_ascii_case(anim_root_trimmed) {
            return true;
        }
        match nodes[current].parent {
            Some(parent) if parent < nodes.len() => current = parent,
            _ => return false,
        }
    }
}

// Channel endpoints are held outside their authored range. This is a provisional
// fallback, separate from the ordinary interior talk-sampling rule.
fn talk_sample_bracket(
    count: usize,
    key_time: impl Fn(usize) -> f32,
    sample_time: f32,
) -> (usize, usize, f32) {
    let mut right = 0;
    while right < count && key_time(right) <= sample_time {
        right += 1;
    }
    if right == 0 {
        return (0, 0, 0.0);
    }
    if right == count {
        return (count - 1, count - 1, 0.0);
    }
    let left = right - 1;
    let alpha = (sample_time - key_time(left)) / (key_time(right) - key_time(left));
    (left, right, alpha)
}

fn sample_talk_position(keys: &[(f32, [f32; 3])], sample_time: f32) -> [f32; 3] {
    let (left, right, alpha) = talk_sample_bracket(keys.len(), |i| keys[i].0, sample_time);
    std::array::from_fn(|i| keys[left].1[i] * (1.0 - alpha) + keys[right].1[i] * alpha)
}

fn sample_talk_rotation(keys: &[OrientationKey], sample_time: f32) -> [f32; 4] {
    let (left, right, alpha) = talk_sample_bracket(keys.len(), |i| keys[i].time, sample_time);
    quat_slerp(
        kotor_to_gltf_quat(keys[left].quaternion),
        kotor_to_gltf_quat(keys[right].quaternion),
        alpha,
    )
}

/// Sub-steps a Bezier position interval is cut into (converter version 10,
/// ADR-0004 section 14): the interval gets `BEZIER_SUBSTEPS - 1` interior keys
/// and the next row's own key ends it.
pub const BEZIER_SUBSTEPS: usize = 8;

/// A model's `animation_scale` as a factor: finite and positive, else 1.
fn sanitize_scale(s: f32) -> f32 {
    if s.is_finite() && s > 0.0 { s } else { 1.0 }
}

/// A point of the cubic Bezier with control points `p0..p3` at fraction `u`.
/// Evaluated in `f64`.
fn cubic_bezier(p: [[f64; 3]; 4], u: f64) -> [f64; 3] {
    let v = 1.0 - u;
    let w = [v * v * v, 3.0 * v * v * u, 3.0 * v * u * u, u * u * u];
    std::array::from_fn(|i| w[0] * p[0][i] + w[1] * p[1][i] + w[2] * p[2][i] + w[3] * p[3][i])
}

/// The (time, delta) keys of a position controller in KotOR space.
///
/// A plain track returns its rows. A Bezier track has nine values per row,
/// `(V, in-tangent, out-tangent)`, both tangents relative to `V` (ADR-0004
/// section 14). Each interval between rows `i` and `i + 1` is the cubic with
/// control points `V_i`, `V_i + out_i`, `V_(i+1) + in_(i+1)`, `V_(i+1)`, cut
/// into [`BEZIER_SUBSTEPS`] linear segments. An interval whose four control
/// points coincide, or contain a value that is not finite, stays one segment.
fn position_keys(c: &Controller) -> Option<Vec<(f32, [f32; 3])>> {
    if !c.is_bezier() {
        return c.vector_keys();
    }
    if c.base_columns() != 3 {
        return None;
    }
    let rows: Vec<&[f32]> = (0..c.times.len())
        .map(|i| c.row(i))
        .collect::<Option<_>>()?;
    let vec = |r: &[f32], o: usize| [f64::from(r[o]), f64::from(r[o + 1]), f64::from(r[o + 2])];
    let mut out: Vec<(f32, [f32; 3])> = Vec::with_capacity(rows.len() * BEZIER_SUBSTEPS);
    for (i, row) in rows.iter().enumerate() {
        out.push((c.times[i], [row[0], row[1], row[2]]));
        let Some(next) = rows.get(i + 1) else {
            break;
        };
        let v0 = vec(row, 0);
        let v1 = vec(next, 0);
        let p = [
            v0,
            std::array::from_fn(|k| v0[k] + vec(row, 6)[k]),
            std::array::from_fn(|k| v1[k] + vec(next, 3)[k]),
            v1,
        ];
        if p.iter().flatten().any(|v| !v.is_finite()) || p.iter().all(|q| *q == p[0]) {
            continue;
        }
        let (t0, t1) = (f64::from(c.times[i]), f64::from(c.times[i + 1]));
        let mut last = c.times[i];
        for s in 1..BEZIER_SUBSTEPS {
            let u = s as f64 / BEZIER_SUBSTEPS as f64;
            let t = (t0 + (t1 - t0) * u) as f32;
            if t <= last || t >= c.times[i + 1] {
                continue;
            }
            let b = cubic_bezier(p, u);
            out.push((t, [b[0] as f32, b[1] as f32, b[2] as f32]));
            last = t;
        }
    }
    Some(out)
}

/// A track is matched by lowercase node name to the node of the same name in
/// this model. Position keys are offsets from the node's rest position (scaled by
/// the product for supermodel animations: this model's
/// `animation_scale` times that of every supermodel before the clip's owner;
/// 1.0 for own animations), orientation and scale keys are absolute; all use
/// linear interpolation. Bezier position rows are densified into linear keys
/// ([`position_keys`]); Bezier scale rows keep their first value (none occur in
/// the shipped content).
///
/// The first animation of a given lowercase name in the chain wins; later animations
/// of the same name are shadowed and skipped before processing tracks. Tracks that
/// name nodes of another model or whose times are not strictly increasing are dropped
/// and counted.
fn build_animations<'a>(
    ctx: &mut Ctx<'a>,
    mdl: &'a Mdl,
) -> Result<(Vec<Value>, Vec<&'a Animation>), AssetError> {
    let mut by_name: BTreeMap<String, usize> = BTreeMap::new();
    for (i, n) in mdl.nodes.iter().enumerate() {
        by_name.entry(n.name.to_ascii_lowercase()).or_insert(i);
    }
    let is_head_model = is_head_only_model(mdl);

    let supermodel_scale = sanitize_scale(mdl.header.animation_scale);

    // a clip owned by supermodel level `k` is scaled by this
    // model's factor times the factor of every level before `k`; the owner's
    // own factor is excluded. `middle` marks a product that includes a middle
    // level whose factor is not 1.
    // The last flag marks a clip the model does not own (a stunt clip or a
    // supermodel's): only those lose their body-dummy tracks on a head model.
    // A creature that merely looks like a head (a kath hound: `head_g`, no
    // `pelvis_g`) keeps its own root motion (ADR-0004 section 37).
    let mut candidates: Vec<(&'a Animation, f32, bool, bool)> = Vec::new();
    candidates.extend(
        ctx.options
            .stunt_animations
            .iter()
            .map(|a| (a, 1.0_f32, false, true)),
    );
    candidates.extend(mdl.animations.iter().map(|a| (a, 1.0_f32, false, false)));
    let mut product = supermodel_scale;
    let mut middle = false;
    for level in &ctx.options.supermodel_chain {
        candidates.extend(level.animations.iter().map(|a| (a, product, middle, true)));
        let factor = sanitize_scale(level.animation_scale);
        if (factor - 1.0).abs() > 1e-6 {
            middle = true;
        }
        product *= factor;
    }

    for (anim, _, _, _) in &candidates {
        let name_lower = anim.name.to_ascii_lowercase();
        if name_lower.starts_with("__cotoroid_lip_pose_") || name_lower == GETUP_BACK_CLIP {
            return Err(AssetError::ReservedAnimationName(anim.name.clone()));
        }
    }

    let mut seen_names: BTreeSet<String> = BTreeSet::new();
    let mut out = Vec::new();
    let mut non_shadowed = Vec::new();
    let mut effective_talk: Option<(&'a Animation, f32, bool)> = None;
    let mut effective_prone: Option<(&'a Animation, f32, bool)> = None;
    let mut effective_crouch: Option<(&'a Animation, f32, bool)> = None;

    for (anim, scale, middle_scaled, inherited) in candidates {
        if !anim.length.is_finite() || anim.length < 0.0 {
            continue;
        }
        let name_lower = anim.name.to_ascii_lowercase();
        if !seen_names.insert(name_lower.clone()) {
            continue;
        }
        if name_lower == "talk" && anim.length > 0.0 {
            effective_talk = Some((anim, scale, inherited));
        }
        if name_lower == LYING_SOURCE {
            effective_prone = Some((anim, scale, inherited));
        }
        if name_lower == CROUCH_SOURCE {
            effective_crouch = Some((anim, scale, inherited));
        }
        ctx.report.animations += 1;
        if middle_scaled {
            ctx.report.inherited_clips_middle_scaled += 1;
        }
        non_shadowed.push(anim);

        let mut channels: Vec<Value> = Vec::new();
        let mut samplers: Vec<Value> = Vec::new();
        // (converter version 11) Keyed controllers of emitter nodes.
        let mut emitter_tracks: Vec<Value> = Vec::new();
        // (converter version 13) Keyed controllers of light nodes.
        let mut light_tracks: Vec<Value> = Vec::new();
        // (converter version 15) Keyed controllers of mesh nodes
        // (self-illumination colour, alpha).
        let mut mesh_tracks: Vec<Value> = Vec::new();
        for track in &anim.nodes {
            let track_name_lower = track.name.to_ascii_lowercase();
            if is_head_model
                && inherited
                && matches!(
                    track_name_lower.as_str(),
                    "cutscenedummy" | "rootdummy" | "torso_g" | "torsoupr_g"
                )
            {
                continue;
            }
            let Some(&target) = by_name.get(track_name_lower.as_str()) else {
                ctx.report.animation_channels_dropped += track
                    .controllers
                    .iter()
                    .filter(|c| {
                        matches!(
                            c.type_id,
                            CONTROLLER_POSITION | CONTROLLER_ORIENTATION | CONTROLLER_SCALE
                        )
                    })
                    .count();
                continue;
            };
            let rest = mdl.nodes[target].position;
            let mut has_position = false;
            let mut has_rotation = false;
            let mut has_scale = false;
            for c in &track.controllers {
                if !matches!(
                    c.type_id,
                    CONTROLLER_POSITION | CONTROLLER_ORIENTATION | CONTROLLER_SCALE
                ) {
                    // Only emitter, light and mesh controllers are exported (as
                    // data in the clip's extras).
                    match mdl.nodes[target].node_type() {
                        NodeType::Emitter => {
                            match controller_track(
                                ControllerClass::Emitter,
                                c,
                                target,
                                &track_name_lower,
                            ) {
                                Some(v) => {
                                    ctx.report.emitter_tracks += 1;
                                    emitter_tracks.push(v);
                                }
                                None => ctx.report.emitter_tracks_dropped += 1,
                            }
                        }
                        NodeType::Light => {
                            match controller_track(
                                ControllerClass::Light,
                                c,
                                target,
                                &track_name_lower,
                            ) {
                                Some(v) => {
                                    ctx.report.light_tracks += 1;
                                    light_tracks.push(v);
                                }
                                None => ctx.report.light_tracks_dropped += 1,
                            }
                        }
                        _ if mdl.nodes[target].mesh.is_some() => {
                            match controller_track(
                                ControllerClass::Mesh,
                                c,
                                target,
                                &track_name_lower,
                            ) {
                                Some(v) => {
                                    ctx.report.mesh_tracks += 1;
                                    mesh_tracks.push(v);
                                }
                                None => ctx.report.mesh_tracks_dropped += 1,
                            }
                        }
                        _ => {}
                    }
                    continue;
                }
                let times = &c.times;
                if times.is_empty()
                    || times.iter().any(|t| !t.is_finite() || *t < 0.0)
                    || times.windows(2).any(|w| w[1] <= w[0])
                {
                    ctx.report.animation_channels_dropped += 1;
                    continue;
                }
                let mut dense_times: Vec<f32> = Vec::new();
                let (path, kind, data): (&str, &str, Vec<f32>) = match c.type_id {
                    CONTROLLER_POSITION => {
                        let Some(keys) = position_keys(c) else {
                            continue;
                        };
                        has_position = true;
                        if c.is_bezier() {
                            ctx.report.bezier_position_tracks += 1;
                        }
                        dense_times = keys.iter().map(|(t, _)| *t).collect();
                        let data = keys
                            .iter()
                            .flat_map(|(_, d)| {
                                kotor_to_gltf_vec3([
                                    rest[0] + d[0] * scale,
                                    rest[1] + d[1] * scale,
                                    rest[2] + d[2] * scale,
                                ])
                            })
                            .collect();
                        ("translation", "VEC3", data)
                    }
                    CONTROLLER_ORIENTATION => {
                        let Some(keys) = c.orientation_keys() else {
                            continue;
                        };
                        has_rotation = true;
                        let mut data: Vec<f32> = Vec::with_capacity(keys.len() * 4);
                        let mut prev: Option<[f32; 4]> = None;
                        for k in &keys {
                            let mut q = kotor_to_gltf_quat(k.quaternion);
                            if let Some(p) = prev {
                                let dot: f32 = p.iter().zip(&q).map(|(a, b)| a * b).sum();
                                if dot < 0.0 {
                                    q = q.map(|v| -v);
                                }
                            }
                            prev = Some(q);
                            data.extend_from_slice(&q);
                        }
                        ("rotation", "VEC4", data)
                    }
                    CONTROLLER_SCALE => {
                        let Some(keys) = c.scalar_keys() else {
                            continue;
                        };
                        has_scale = true;
                        let data = keys.iter().flat_map(|(_, s)| [*s, *s, *s]).collect();
                        ("scale", "VEC3", data)
                    }
                    _ => continue,
                };
                let input = ctx.buffers.add_f32(
                    if dense_times.is_empty() {
                        times
                    } else {
                        &dense_times
                    },
                    1,
                    "SCALAR",
                    true,
                    None,
                )?;
                let output = ctx.buffers.add_f32(
                    &data,
                    if kind == "VEC4" { 4 } else { 3 },
                    kind,
                    false,
                    None,
                )?;
                samplers.push(json!({
                    "input": input, "output": output, "interpolation": "LINEAR"
                }));
                channels.push(json!({
                    "sampler": samplers.len() - 1,
                    "target": { "node": target, "path": path },
                }));
            }
            if (has_rotation || has_scale) && !has_position && rest.iter().any(|v| v.abs() > 1e-6) {
                let times = [0.0_f32];
                let data = kotor_to_gltf_vec3(rest);
                let input = ctx.buffers.add_f32(&times, 1, "SCALAR", true, None)?;
                let output = ctx.buffers.add_f32(&data, 3, "VEC3", false, None)?;
                samplers.push(json!({
                    "input": input, "output": output, "interpolation": "LINEAR"
                }));
                channels.push(json!({
                    "sampler": samplers.len() - 1,
                    "target": { "node": target, "path": "translation" },
                }));
            }
            if (has_position || has_scale) && !has_rotation {
                let rest_rot = mdl.nodes[target].orientation;
                if (rest_rot[0].abs() - 1.0).abs() > 1e-4
                    || rest_rot[1].abs() > 1e-4
                    || rest_rot[2].abs() > 1e-4
                    || rest_rot[3].abs() > 1e-4
                {
                    let times = [0.0_f32];
                    let data = kotor_to_gltf_quat(rest_rot);
                    let input = ctx.buffers.add_f32(&times, 1, "SCALAR", true, None)?;
                    let output = ctx.buffers.add_f32(&data, 4, "VEC4", false, None)?;
                    samplers.push(json!({
                        "input": input, "output": output, "interpolation": "LINEAR"
                    }));
                    channels.push(json!({
                        "sampler": samplers.len() - 1,
                        "target": { "node": target, "path": "rotation" },
                    }));
                }
            }
        }
        if channels.is_empty()
            && emitter_tracks.is_empty()
            && light_tracks.is_empty()
            && mesh_tracks.is_empty()
        {
            continue;
        }
        if channels.is_empty() {
            // A clip that only switches emitters, lights or mesh colours still
            // needs one channel (glTF wants at least one and importers drop an
            // empty animation): hold the first keyed emitter (else light, else
            // mesh) at its rest position.
            if let Some(node) = emitter_tracks
                .first()
                .or_else(|| light_tracks.first())
                .or_else(|| mesh_tracks.first())
                .and_then(|t| t["node"].as_u64())
                .and_then(|n| usize::try_from(n).ok())
            {
                let times = [0.0_f32];
                let data = kotor_to_gltf_vec3(mdl.nodes[node].position);
                let input = ctx.buffers.add_f32(&times, 1, "SCALAR", true, None)?;
                let output = ctx.buffers.add_f32(&data, 3, "VEC3", false, None)?;
                samplers.push(json!({
                    "input": input, "output": output, "interpolation": "LINEAR"
                }));
                channels.push(json!({
                    "sampler": samplers.len() - 1,
                    "target": { "node": node, "path": "translation" },
                }));
            }
        }
        ctx.report.animations_exported += 1;
        ctx.report.animation_channels += channels.len();
        let mut kotor = json!({
            "length": anim.length,
            "transition": anim.transition_time,
            "root": anim.anim_root,
            "events": anim.events.iter().map(|e| json!([e.time, e.name])).collect::<Vec<_>>(),
        });
        if !emitter_tracks.is_empty()
            && let Some(map) = kotor.as_object_mut()
        {
            map.insert("emitter_tracks".into(), Value::Array(emitter_tracks));
        }
        if !light_tracks.is_empty()
            && let Some(map) = kotor.as_object_mut()
        {
            map.insert("light_tracks".into(), Value::Array(light_tracks));
        }
        if !mesh_tracks.is_empty()
            && let Some(map) = kotor.as_object_mut()
        {
            map.insert("mesh_tracks".into(), Value::Array(mesh_tracks));
        }
        out.push(json!({
            "name": anim.name,
            "channels": channels,
            "samplers": samplers,
            "extras": { "kotor": kotor },
        }));
    }

    if let Some((talk, talk_scale, talk_inherited)) = effective_talk {
        enum PoseChannelSource {
            Position {
                target: usize,
                rest: [f32; 3],
                scale: f32,
                keys: Vec<(f32, [f32; 3])>,
            },
            Rotation {
                target: usize,
                keys: Vec<OrientationKey>,
            },
        }

        let mut pose_sources = Vec::new();
        for track in &talk.nodes {
            let track_name_lower = track.name.to_ascii_lowercase();
            if is_head_model
                && talk_inherited
                && matches!(
                    track_name_lower.as_str(),
                    "cutscenedummy" | "rootdummy" | "torso_g" | "torsoupr_g"
                )
            {
                continue;
            }
            let Some(&target) = by_name.get(track_name_lower.as_str()) else {
                continue;
            };
            if !has_ancestor(&mdl.nodes, target, &talk.anim_root) {
                continue;
            }

            for c in &track.controllers {
                let times = &c.times;
                if times.is_empty()
                    || times.iter().any(|t| !t.is_finite() || *t < 0.0)
                    || times.windows(2).any(|w| w[1] <= w[0])
                {
                    continue;
                }
                match c.type_id {
                    CONTROLLER_POSITION => {
                        if let Some(keys) = position_keys(c) {
                            pose_sources.push(PoseChannelSource::Position {
                                target,
                                rest: mdl.nodes[target].position,
                                scale: talk_scale,
                                keys,
                            });
                        }
                    }
                    CONTROLLER_ORIENTATION => {
                        if let Some(keys) = c.orientation_keys().filter(|k| k.len() == times.len())
                        {
                            pose_sources.push(PoseChannelSource::Rotation { target, keys });
                        }
                    }
                    _ => {}
                }
            }
        }

        if !pose_sources.is_empty() {
            let sample_times = [0.0_f32, 1.0 / 60.0];

            for s in 0..16 {
                // shape zero samples L/16, shape 15 samples L.
                // Use the declared source length, never the padded export length.
                let source_time = talk.length * ((s + 1) as f32 / 16.0);
                let mut samplers = Vec::new();
                let mut channels = Vec::new();

                for src in &pose_sources {
                    match src {
                        PoseChannelSource::Position {
                            target,
                            rest,
                            scale,
                            keys,
                        } => {
                            let delta = sample_talk_position(keys, source_time);
                            let world_kotor = [
                                rest[0] + delta[0] * scale,
                                rest[1] + delta[1] * scale,
                                rest[2] + delta[2] * scale,
                            ];
                            let gltf_pos = kotor_to_gltf_vec3(world_kotor);
                            let data = [
                                gltf_pos[0],
                                gltf_pos[1],
                                gltf_pos[2],
                                gltf_pos[0],
                                gltf_pos[1],
                                gltf_pos[2],
                            ];
                            let input =
                                ctx.buffers
                                    .add_f32(&sample_times, 1, "SCALAR", true, None)?;
                            let output = ctx.buffers.add_f32(&data, 3, "VEC3", false, None)?;
                            samplers.push(json!({
                                "input": input,
                                "output": output,
                                "interpolation": "LINEAR"
                            }));
                            channels.push(json!({
                                "sampler": samplers.len() - 1,
                                "target": { "node": target, "path": "translation" },
                            }));
                        }
                        PoseChannelSource::Rotation { target, keys } => {
                            let q = sample_talk_rotation(keys, source_time);
                            let data = [q[0], q[1], q[2], q[3], q[0], q[1], q[2], q[3]];
                            let input =
                                ctx.buffers
                                    .add_f32(&sample_times, 1, "SCALAR", true, None)?;
                            let output = ctx.buffers.add_f32(&data, 4, "VEC4", false, None)?;
                            samplers.push(json!({
                                "input": input,
                                "output": output,
                                "interpolation": "LINEAR"
                            }));
                            channels.push(json!({
                                "sampler": samplers.len() - 1,
                                "target": { "node": target, "path": "rotation" },
                            }));
                        }
                    }
                }

                ctx.report.animations_exported += 1;
                ctx.report.animation_channels += channels.len();
                let clip_name = format!("__cotoroid_lip_pose_{s:02}");
                out.push(json!({
                    "name": clip_name,
                    "channels": channels,
                    "samplers": samplers,
                }));
            }
        }
    }

    if let (
        Some((prone, prone_scale, prone_inherited)),
        Some((crouch, crouch_scale, crouch_inherited)),
    ) = (effective_prone, effective_crouch)
        && let Some(total) = getup_back_length(crouch.length)
    {
        let lying = collect_pose_source(
            mdl,
            &by_name,
            prone,
            prone_scale,
            prone_inherited && is_head_model,
        );
        let rising = collect_pose_source(
            mdl,
            &by_name,
            crouch,
            crouch_scale,
            crouch_inherited && is_head_model,
        );
        let c = crouch_time(crouch.length);
        let mut samplers = Vec::new();
        let mut channels = Vec::new();
        let targets: BTreeSet<usize> = lying
            .pos
            .keys()
            .chain(rising.pos.keys())
            .chain(lying.rot.keys())
            .chain(rising.rot.keys())
            .copied()
            .collect();
        for target in targets {
            let node = &mdl.nodes[target];
            if lying.pos.contains_key(&target) || rising.pos.contains_key(&target) {
                let (times, data) = compose_getup_channel(
                    lying.pos.get(&target).map(Vec::as_slice),
                    rising.pos.get(&target).map(Vec::as_slice),
                    kotor_to_gltf_vec3(node.position),
                    c,
                    total,
                    pose_lerp,
                );
                let input = ctx.buffers.add_f32(&times, 1, "SCALAR", true, None)?;
                let output = ctx.buffers.add_f32(&data, 3, "VEC3", false, None)?;
                samplers.push(json!({
                    "input": input, "output": output, "interpolation": "LINEAR"
                }));
                channels.push(json!({
                    "sampler": samplers.len() - 1,
                    "target": { "node": target, "path": "translation" },
                }));
            }
            if lying.rot.contains_key(&target) || rising.rot.contains_key(&target) {
                let (times, data) = compose_getup_channel(
                    lying.rot.get(&target).map(Vec::as_slice),
                    rising.rot.get(&target).map(Vec::as_slice),
                    kotor_to_gltf_quat(node.orientation),
                    c,
                    total,
                    |keys, t| {
                        let (l, r, a) = talk_sample_bracket(keys.len(), |i| keys[i].0, t);
                        quat_slerp(keys[l].1, keys[r].1, a)
                    },
                );
                let input = ctx.buffers.add_f32(&times, 1, "SCALAR", true, None)?;
                let output = ctx.buffers.add_f32(&data, 4, "VEC4", false, None)?;
                samplers.push(json!({
                    "input": input, "output": output, "interpolation": "LINEAR"
                }));
                channels.push(json!({
                    "sampler": samplers.len() - 1,
                    "target": { "node": target, "path": "rotation" },
                }));
            }
        }
        if !channels.is_empty() {
            ctx.report.animations_exported += 1;
            ctx.report.animation_channels += channels.len();
            out.push(json!({
                "name": GETUP_BACK_CLIP,
                "channels": channels,
                "samplers": samplers,
                "extras": { "kotor": {
                    "length": total,
                    "transition": 0.25,
                    "root": prone.anim_root,
                    "events": Vec::<Value>::new(),
                } },
            }));
        }
    }
    Ok((out, non_shadowed))
}

/// The keys of an animation's position and rotation channels as glTF values
/// (positions with the node's rest position and the supermodel scale added,
/// as the exported clips write them), by target node. Tracks outside the
/// animation root, on nodes this model lacks, or with unusable times are left
/// out, as the lip-pose sources are.
struct PoseSource {
    pos: BTreeMap<usize, Vec<(f32, [f32; 3])>>,
    rot: BTreeMap<usize, Vec<(f32, [f32; 4])>>,
}

fn collect_pose_source(
    mdl: &Mdl,
    by_name: &BTreeMap<String, usize>,
    anim: &Animation,
    scale: f32,
    drop_body_dummies: bool,
) -> PoseSource {
    let mut source = PoseSource {
        pos: BTreeMap::new(),
        rot: BTreeMap::new(),
    };
    for track in &anim.nodes {
        let track_name_lower = track.name.to_ascii_lowercase();
        if drop_body_dummies
            && matches!(
                track_name_lower.as_str(),
                "cutscenedummy" | "rootdummy" | "torso_g" | "torsoupr_g"
            )
        {
            continue;
        }
        let Some(&target) = by_name.get(track_name_lower.as_str()) else {
            continue;
        };
        if !has_ancestor(&mdl.nodes, target, &anim.anim_root) {
            continue;
        }
        let rest = mdl.nodes[target].position;
        for c in &track.controllers {
            let times = &c.times;
            if times.is_empty()
                || times.iter().any(|t| !t.is_finite() || *t < 0.0)
                || times.windows(2).any(|w| w[1] <= w[0])
            {
                continue;
            }
            match c.type_id {
                CONTROLLER_POSITION => {
                    if let Some(keys) = position_keys(c) {
                        let keys = keys
                            .iter()
                            .map(|(t, d)| {
                                (
                                    *t,
                                    kotor_to_gltf_vec3([
                                        rest[0] + d[0] * scale,
                                        rest[1] + d[1] * scale,
                                        rest[2] + d[2] * scale,
                                    ]),
                                )
                            })
                            .collect();
                        source.pos.insert(target, keys);
                    }
                }
                CONTROLLER_ORIENTATION => {
                    if let Some(keys) = c.orientation_keys().filter(|k| k.len() == times.len()) {
                        let keys = keys
                            .iter()
                            .map(|k| (k.time, kotor_to_gltf_quat(k.quaternion)))
                            .collect();
                        source.rot.insert(target, keys);
                    }
                }
                _ => {}
            }
        }
    }
    source
}

/// Linear interpolation of glTF position keys, ends held.
fn pose_lerp(keys: &[(f32, [f32; 3])], t: f32) -> [f32; 3] {
    let (l, r, a) = talk_sample_bracket(keys.len(), |i| keys[i].0, t);
    std::array::from_fn(|i| keys[l].1[i] * (1.0 - a) + keys[r].1[i] * a)
}

/// The composed get-up's keys for one channel: `lying`'s first value
/// at 0, `rising` sampled at `crouch` at [`SIT_UP_SECONDS`], then every key of
/// `rising` after `crouch`, shifted to follow. A source without the channel
/// contributes the node's `rest` value (one key at the end when `rising`
/// lacks it). Four-wide values are made sign-continuous.
fn compose_getup_channel<const N: usize>(
    lying: Option<&[(f32, [f32; N])]>,
    rising: Option<&[(f32, [f32; N])]>,
    rest: [f32; N],
    crouch: f32,
    total: f32,
    sample: impl Fn(&[(f32, [f32; N])], f32) -> [f32; N],
) -> (Vec<f32>, Vec<f32>) {
    let mut keys: Vec<(f32, [f32; N])> = Vec::new();
    keys.push((0.0, lying.map_or(rest, |k| sample(k, 0.0))));
    keys.push((SIT_UP_SECONDS, rising.map_or(rest, |k| sample(k, crouch))));
    match rising {
        Some(k) => {
            for (t, v) in k.iter().filter(|(t, _)| *t > crouch) {
                let shifted = t - crouch + SIT_UP_SECONDS;
                if keys.last().is_some_and(|(last, _)| shifted > *last) {
                    keys.push((shifted, *v));
                }
            }
        }
        None => {
            if total > SIT_UP_SECONDS {
                keys.push((total, rest));
            }
        }
    }
    if N == 4 {
        for i in 1..keys.len() {
            let dot: f32 = keys[i - 1]
                .1
                .iter()
                .zip(&keys[i].1)
                .map(|(a, b)| a * b)
                .sum();
            if dot < 0.0 {
                keys[i].1 = keys[i].1.map(|v| -v);
            }
        }
    }
    let times = keys.iter().map(|(t, _)| *t).collect();
    let data = keys.iter().flat_map(|(_, v)| *v).collect();
    (times, data)
}

/// One keyed controller of an emitter node in an animation, as the entry of a
/// clip's `extras.kotor.emitter_tracks` (converter version 11, ADR-0004
/// section 15): `node` (the glTF node index), `name` (the node's lowercase
/// name), `controller` (the lowercase controller name, from
/// [`controller_name`]), `columns` (values per key), `times` (seconds, strictly
/// increasing) and `values` (`columns` floats per key, row after row). A Bezier
/// row keeps its value and drops its tangents. `None` for an id with no name,
/// or times or values that are empty, not finite or not increasing. Light
/// nodes use the same shape (converter version 13, `extras.kotor.light_tracks`).
fn controller_track(
    class: ControllerClass,
    c: &Controller,
    node: usize,
    name: &str,
) -> Option<Value> {
    let controller = controller_name(class, c.type_id)?;
    let times = &c.times;
    if times.is_empty()
        || times.iter().any(|t| !t.is_finite() || *t < 0.0)
        || times.windows(2).any(|w| w[1] <= w[0])
    {
        return None;
    }
    let columns = usize::from(c.base_columns());
    if columns == 0 {
        return None;
    }
    let mut values: Vec<f32> = Vec::with_capacity(times.len() * columns);
    for i in 0..times.len() {
        let row = c.row(i)?.get(..columns)?;
        if row.iter().any(|v| !v.is_finite()) {
            return None;
        }
        values.extend_from_slice(row);
    }
    Some(json!({
        "node": node,
        "name": name,
        "controller": controller,
        "columns": columns,
        "times": times,
        "values": values,
    }))
}

/// Whether `mdl` is a head on its own: it has `head_g` or `necklwr_g` and no
/// `pelvis_g` or `headhook`. A full-body model that carries its head (the
/// hologram figures, whose appearance rows are `F` models; a kath hound) is not
/// one: its body dummies place it, so a stunt clip must always reach it.
#[must_use]
pub fn is_head_only_model(mdl: &Mdl) -> bool {
    mdl.nodes.iter().any(|n| {
        let name = n.name.to_ascii_lowercase();
        name == "head_g" || name == "necklwr_g"
    }) && !mdl.nodes.iter().any(|n| {
        let name = n.name.to_ascii_lowercase();
        name == "pelvis_g" || name == "headhook"
    })
}

/// (ADR-0033) Whether a head model needs a stunt variant. Returns true only if
/// eligible stunt tracks target nodes present in `head_mdl` after head ancestor
/// dummy filtering (`cutscenedummy`, `rootdummy`, `torso_g`, `torsoupr_g`).
#[must_use]
pub fn head_needs_stunt_variant(head_mdl: &Mdl, stunt_animations: &[Animation]) -> bool {
    let head_nodes: BTreeSet<String> = head_mdl
        .nodes
        .iter()
        .map(|n| n.name.to_ascii_lowercase())
        .collect();
    for anim in stunt_animations {
        for track in &anim.nodes {
            let track_name = track.name.to_ascii_lowercase();
            if matches!(
                track_name.as_str(),
                "cutscenedummy" | "rootdummy" | "torso_g" | "torsoupr_g"
            ) {
                continue;
            }
            if head_nodes.contains(&track_name) {
                return true;
            }
        }
    }
    false
}
