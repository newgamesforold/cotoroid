// SPDX-License-Identifier: GPL-3.0-or-later

//! Model and texture parsing for `formats scan`: MDL (with its MDX), TPC and
//! TGA resources of a container, with structure histograms.
//!
//! Only counts, type names and numeric summaries are produced, never names of
//! textures or nodes, so the output is safe to keep in the context.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use cotoroid_formats::mdl::{ControllerClass, Mdl, MdlWarning, controller_name};
use cotoroid_formats::tga::Tga;
use cotoroid_formats::tpc::TpcInfo;
use cotoroid_resources::{ResourceKey, ResourceType, SharedProvider};
use rayon::prelude::*;

/// Which asset parser a resource goes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssetKind {
    /// A binary model (parsed together with its MDX).
    Mdl,
    /// A model's MDX: counted, and checked to have an MDL in the stack.
    Mdx,
    /// A TPC texture.
    Tpc,
    /// A TGA texture.
    Tga,
    /// A loose TXI text.
    Txi,
}

impl AssetKind {
    /// The kind for a resource type, if it is one we parse.
    #[must_use]
    pub fn from_type(t: ResourceType) -> Option<Self> {
        match t {
            ResourceType::Mdl => Some(Self::Mdl),
            ResourceType::Mdx => Some(Self::Mdx),
            ResourceType::Tpc => Some(Self::Tpc),
            ResourceType::Tga => Some(Self::Tga),
            ResourceType::Txi => Some(Self::Txi),
            _ => None,
        }
    }
}

/// `(histogram name, key)` increments produced by parsing one resource.
type Tags = Vec<(&'static str, String)>;

/// The result of parsing one asset.
#[derive(Debug)]
pub struct AssetOutcome {
    /// The resource.
    pub key: ResourceKey,
    /// Parser used.
    pub kind: AssetKind,
    /// `Ok` with histogram increments and maxima, or the parser's error text.
    pub result: Result<AssetFacts, String>,
}

/// What a successful parse contributes to the statistics.
#[derive(Debug, Default)]
pub struct AssetFacts {
    tags: Tags,
    maxima: Vec<(&'static str, u64)>,
    sums: Vec<(&'static str, u64)>,
}

/// Parses every model and texture among `keys` (read from `provider`).
#[must_use]
pub fn scan_assets(
    provider: &SharedProvider,
    keys: &[ResourceKey],
    pairing: &[SharedProvider],
) -> Vec<AssetOutcome> {
    let targets: Vec<(ResourceKey, AssetKind)> = keys
        .iter()
        .filter_map(|k| AssetKind::from_type(k.restype).map(|kind| (*k, kind)))
        .collect();
    targets
        .par_iter()
        .map(|(key, kind)| AssetOutcome {
            key: *key,
            kind: *kind,
            result: parse_asset(provider, pairing, key, *kind),
        })
        .collect()
}

fn parse_asset(
    provider: &SharedProvider,
    pairing: &[SharedProvider],
    key: &ResourceKey,
    kind: AssetKind,
) -> Result<AssetFacts, String> {
    let bytes = match provider.read(key) {
        Ok(Some(b)) => b,
        Ok(None) => return Err("listed by the provider but not readable".to_owned()),
        Err(e) => return Err(format!("read error: {e}")),
    };
    match kind {
        AssetKind::Mdl => {
            let mdx_key = ResourceKey::new(key.resref, ResourceType::Mdx);
            let mdx = read_mdx(provider, pairing, &mdx_key)?;
            let mdx_present = mdx.is_some();
            let mdl =
                Mdl::parse(&bytes, mdx.as_deref().unwrap_or(&[])).map_err(|e| e.to_string())?;
            Ok(model_facts(&mdl, mdx_present))
        }
        AssetKind::Mdx => {
            let mdl_key = ResourceKey::new(key.resref, ResourceType::Mdl);
            let has_mdl = std::iter::once(provider)
                .chain(pairing.iter())
                .any(|p| p.size(&mdl_key).ok().flatten().is_some());
            if !has_mdl {
                return Err("MDX without an MDL in the stack".to_owned());
            }
            let mut f = AssetFacts::default();
            f.sums.push(("mdx.bytes", bytes.len() as u64));
            tag(&mut f.tags, "mdx.pairing", "paired with an MDL");
            Ok(f)
        }
        AssetKind::Tpc => {
            let info = TpcInfo::parse(&bytes).map_err(|e| e.to_string())?;
            Ok(tpc_facts(&info, &bytes))
        }
        AssetKind::Tga => {
            let tga = Tga::parse(&bytes).map_err(|e| e.to_string())?;
            Ok(tga_facts(&tga))
        }
        AssetKind::Txi => Ok(txi_facts(&bytes)),
    }
}

/// Reads the MDX of a model: from the model's own container first, then from the
/// `pairing` providers in precedence order (the engine looks both files up
/// through the resource stack independently).
fn read_mdx(
    provider: &SharedProvider,
    pairing: &[SharedProvider],
    key: &ResourceKey,
) -> Result<Option<Vec<u8>>, String> {
    for p in std::iter::once(provider).chain(pairing.iter()) {
        match p.read(key) {
            Ok(Some(bytes)) => return Ok(Some(bytes)),
            Ok(None) => {}
            Err(e) => return Err(format!("read error (mdx): {e}")),
        }
    }
    Ok(None)
}

fn tag(tags: &mut Tags, group: &'static str, key: impl Into<String>) {
    tags.push((group, key.into()));
}

fn warning_label(w: &MdlWarning) -> &'static str {
    match w {
        MdlWarning::UnknownEngine(_) => "unknown-engine",
        MdlWarning::ModelDataSizeMismatch { .. } => "model-data-size-mismatch",
        MdlWarning::NodeCountMismatch { .. } => "node-count-mismatch",
        MdlWarning::NameIndexOutOfRange { .. } => "name-index-out-of-range",
        MdlWarning::FaceIndexOutOfRange { .. } => "face-index-out-of-range",
        MdlWarning::IndexArrayMismatch { .. } => "index-array-mismatch",
        MdlWarning::PositionsFromMdl { .. } => "positions-from-mdl",
        MdlWarning::ExtraIndexArrays { .. } => "extra-index-arrays",
        MdlWarning::EmitterHeaderOverlap { .. } => "emitter-header-overlap",
        _ => "other",
    }
}

fn class_label(c: ControllerClass) -> &'static str {
    match c {
        ControllerClass::Base => "base",
        ControllerClass::Light => "light",
        ControllerClass::Emitter => "emitter",
        ControllerClass::Mesh => "mesh",
    }
}

/// Range facts of a danglymesh's per-vertex constraints (counts and buckets
/// only).
fn dangly_constraint_facts(t: &mut Tags, maxima: &mut Vec<(&'static str, u64)>, v: &[f32]) {
    if v.is_empty() {
        return;
    }
    if v.iter().any(|x| !x.is_finite()) {
        tag(t, "dangly.constraint-values", "not finite");
        return;
    }
    let (lo, hi) = v
        .iter()
        .fold((f32::MAX, f32::MIN), |(lo, hi), &x| (lo.min(x), hi.max(x)));
    let bucket = |x: f32| {
        if x < 0.0 {
            "below 0"
        } else if x <= 1.0 {
            "0..=1"
        } else if x <= 255.0 {
            "1..=255"
        } else {
            "above 255"
        }
    };
    tag(t, "dangly.constraint-min", bucket(lo));
    tag(t, "dangly.constraint-max", bucket(hi));
    tag(
        t,
        "dangly.constraint-shape",
        if hi <= 0.0 {
            "all zero"
        } else if hi <= 1.0 {
            "largest above 0 and at most 1"
        } else if lo >= 255.0 {
            "all 255 or more"
        } else if lo > 0.0 {
            "smallest above 0, largest above 1"
        } else {
            "smallest 0, largest above 1"
        },
    );
    if v.iter().any(|x| *x > 255.0) {
        tag(t, "dangly.constraint-over-255", "yes");
    }
    tag(
        t,
        "dangly.constraint-values",
        if v.iter().all(|x| x.fract() == 0.0) {
            "whole numbers"
        } else {
            "fractional"
        },
    );
    maxima.push(("max.dangly-constraint", hi.max(0.0).round() as u64));
}

/// Facts of a keyed (more than one row) self-illumination or alpha controller
/// on a mesh node of the base geometry: row count, whether the keys start at
/// zero, the span in whole seconds and whether the last row repeats the first
/// (a loop).
fn keyed_mesh_controller_facts(t: &mut Tags, c: &cotoroid_formats::mdl::Controller) {
    let name = if c.type_id == 100 {
        "selfillum"
    } else {
        "alpha"
    };
    tag(t, "meshkey.base", format!("{name}: {} rows", c.row_count));
    let first = c.times.first().copied().unwrap_or(0.0);
    let last = c.times.last().copied().unwrap_or(0.0);
    tag(
        t,
        "meshkey.base.first-time",
        format!("{name}: {}", if first == 0.0 { "zero" } else { "not zero" }),
    );
    tag(
        t,
        "meshkey.base.span-seconds",
        format!("{name}: {:.1}", last - first),
    );
    let cols = usize::from(c.base_columns());
    let rows: Vec<&[f32]> = (0..c.times.len()).filter_map(|i| c.row(i)).collect();
    let verdict = match (rows.first(), rows.last()) {
        (Some(a), Some(b)) if a.len() >= cols && b.len() >= cols => {
            let same = |x: &[f32], y: &[f32]| {
                x.iter()
                    .zip(y)
                    .take(cols)
                    .all(|(p, q)| (p - q).abs() < 1e-4)
            };
            if rows.windows(2).all(|w| same(w[0], w[1])) {
                "constant"
            } else if same(a, b) {
                "last row repeats the first"
            } else {
                "last row differs from the first"
            }
        }
        _ => "unreadable",
    };
    tag(t, "meshkey.base.loop", format!("{name}: {verdict}"));
}

/// Facts of the self-illumination (100) and alpha (132) controllers that an
/// animation of this model keys on one of this model's mesh nodes: row count,
/// whether the keys start at zero, whether they end at the animation's
/// length, whether the last row repeats the first, and a coarse name class of
/// the animation (no game strings). Counts only.
fn animation_mesh_key_facts(t: &mut Tags, mdl: &Mdl, a: &cotoroid_formats::mdl::Animation) -> bool {
    let mut any_keyed = false;
    let name_class = if a.name.starts_with("animloop") {
        "animloop*"
    } else if a.name == "default" {
        "default"
    } else {
        "other"
    };
    for track in &a.nodes {
        let is_mesh = mdl
            .nodes
            .iter()
            .any(|n| n.name.eq_ignore_ascii_case(&track.name) && n.mesh.is_some());
        if !is_mesh {
            continue;
        }
        for c in &track.controllers {
            if !matches!(c.type_id, 100 | 132) {
                continue;
            }
            let name = if c.type_id == 100 {
                "selfillum"
            } else {
                "alpha"
            };
            tag(t, "animmesh.controller", name);
            tag(
                t,
                "animmesh.rows",
                format!(
                    "{name}: {}",
                    if c.row_count > 1 { "keyed" } else { "single" }
                ),
            );
            if c.row_count <= 1 {
                continue;
            }
            any_keyed = true;
            tag(t, "animmesh.keyed-rows", format!("{name}: {}", c.row_count));
            let first = c.times.first().copied().unwrap_or(0.0);
            let last = c.times.last().copied().unwrap_or(0.0);
            tag(
                t,
                "animmesh.first-time",
                format!("{name}: {}", if first == 0.0 { "zero" } else { "not zero" }),
            );
            tag(
                t,
                "animmesh.last-time",
                format!(
                    "{name}: {}",
                    if (last - a.length).abs() < 1e-3 {
                        "equals the clip length"
                    } else if last < a.length {
                        "before the clip length"
                    } else {
                        "after the clip length"
                    }
                ),
            );
            let cols = usize::from(c.base_columns());
            let rows: Vec<&[f32]> = (0..c.times.len()).filter_map(|i| c.row(i)).collect();
            let verdict = match (rows.first(), rows.last()) {
                (Some(x), Some(y)) if x.len() >= cols && y.len() >= cols => {
                    let same = |p: &[f32], q: &[f32]| {
                        p.iter()
                            .zip(q)
                            .take(cols)
                            .all(|(u, v)| (u - v).abs() < 1e-4)
                    };
                    if rows.windows(2).all(|w| same(w[0], w[1])) {
                        "constant"
                    } else if same(x, y) {
                        "last row repeats the first"
                    } else {
                        "last row differs from the first"
                    }
                }
                _ => "unreadable",
            };
            tag(t, "animmesh.loop", format!("{name}: {verdict}"));
            tag(t, "animmesh.clip-name", format!("{name}: {name_class}"));
            tag(
                t,
                "animmesh.encoding",
                format!(
                    "{name}: {}",
                    if c.is_bezier() { "bezier" } else { "linear" }
                ),
            );
        }
    }
    any_keyed
}

/// Structure facts of a parsed model.
#[must_use]
pub fn model_facts(mdl: &Mdl, mdx_present: bool) -> AssetFacts {
    let mut f = AssetFacts::default();
    let t = &mut f.tags;
    tag(t, "model.engine", mdl.header.engine.label());
    tag(
        t,
        "model.classification",
        mdl.header.classification.to_string(),
    );
    tag(
        t,
        "model.mdx",
        if mdx_present { "present" } else { "absent" },
    );
    tag(
        t,
        "model.supermodel",
        if mdl.header.supermodel.is_some() {
            "named"
        } else {
            "none"
        },
    );
    for w in &mdl.warnings {
        tag(t, "model.warning", warning_label(w));
    }
    let mut number_matches = 0_u64;
    let mut vertices = 0_u64;
    let mut faces = 0_u64;
    for (i, n) in mdl.nodes.iter().enumerate() {
        tag(t, "node.type", n.node_type().label());
        tag(t, "node.flags", format!("{:#06x}", n.flags));
        if usize::from(n.node_number) == i {
            number_matches += 1;
        }
        for c in &n.controllers {
            let class = n.controller_class();
            let name = controller_name(class, c.type_id).unwrap_or("unknown");
            tag(
                t,
                "controller.type",
                format!("{}:{}:{}", class_label(class), c.type_id, name),
            );
            tag(
                t,
                "controller.columns",
                format!("{}:{}", c.type_id, c.column_count),
            );
            if c.is_compressed_orientation() {
                tag(t, "controller.encoding", "compressed-quaternion");
            }
            if c.is_bezier() {
                tag(t, "controller.encoding", "bezier");
            }
            tag(
                t,
                "controller.rows",
                if c.row_count == 1 { "single" } else { "keyed" },
            );
            if class == ControllerClass::Mesh && matches!(c.type_id, 100 | 132) && c.row_count > 1 {
                keyed_mesh_controller_facts(t, c);
            }
        }
        if let Some(e) = &n.emitter {
            emitter_facts(t, e);
        }
        if let Some(l) = &n.light {
            light_flare_facts(t, l);
        }
        if let Some(m) = &n.mesh {
            vertices += u64::from(m.vertex_count);
            faces += m.faces.len() as u64;
            tag(t, "mesh.mdx-flags", format!("{:#06x}", m.mdx_data_flags));
            tag(t, "mesh.mdx-stride", m.mdx_vertex_size.to_string());
            tag(t, "mesh.texture-count", m.texture_count.to_string());
            tag(
                t,
                "mesh.lightmap",
                if m.lightmap_name().is_some() {
                    "named"
                } else {
                    "none"
                },
            );
            tag(
                t,
                "mesh.bitmap",
                if m.bitmap_name().is_some() {
                    "named"
                } else {
                    "none"
                },
            );
            if m.vertex_count > 0 && m.positions.is_empty() {
                tag(t, "mesh.problem", "vertices-without-positions");
            }
            if m.vertex_count > 0 && m.normals.is_empty() {
                tag(t, "mesh.problem", "vertices-without-normals");
            }
            if m.vertex_count > 0 && m.uvs[0].is_empty() {
                tag(t, "mesh.problem", "vertices-without-uv1");
            }
            if !m.colors.is_empty() {
                tag(t, "mesh.attribute", "vertex-colors");
            }
            if !m.uvs[1].is_empty() {
                tag(t, "mesh.attribute", "uv2");
            }
            if !m.tangent_space.is_empty() {
                tag(t, "mesh.attribute", "tangent-space");
            }
            if let Some(s) = &m.skin {
                tag(t, "skin.table-entries", s.bone_rotations.len().to_string());
                tag(
                    t,
                    "skin.arrays",
                    if s.bone_weights.is_empty() {
                        "no-weights"
                    } else {
                        "weights"
                    },
                );
            }
            if let Some(d) = &m.dangly {
                tag(
                    t,
                    "dangly.constraints",
                    if d.constraints.is_empty() { "0" } else { ">0" },
                );
                tag(
                    t,
                    "dangly.constraint-count",
                    if d.constraints.len() == m.positions.len() {
                        "equals vertex count"
                    } else {
                        "differs from vertex count"
                    },
                );
                dangly_constraint_facts(t, &mut f.maxima, &d.constraints);
            }
            if let Some(a) = &m.aabb {
                f.sums.push(("aabb.nodes", a.nodes.len() as u64));
            }
            if m.saber.is_some() {
                tag(t, "mesh.attribute", "saber");
            }
            if m.anim_mesh.is_some() {
                tag(t, "mesh.attribute", "anim-mesh");
            }
            f.maxima
                .push(("max.vertices-per-mesh", u64::from(m.vertex_count)));
            f.maxima.push(("max.faces-per-mesh", m.faces.len() as u64));
        }
    }
    f.sums.push(("nodes", mdl.nodes.len() as u64));
    f.sums.push(("nodes.number-equals-index", number_matches));
    f.sums.push(("vertices", vertices));
    f.sums.push(("faces", faces));
    f.maxima.push(("max.nodes", mdl.nodes.len() as u64));
    f.sums.push(("animations", mdl.animations.len() as u64));
    f.maxima
        .push(("max.animations", mdl.animations.len() as u64));
    let mut model_has_mesh_keys = false;
    for a in &mdl.animations {
        model_has_mesh_keys |= animation_mesh_key_facts(&mut f.tags, mdl, a);
        f.sums.push(("animation.events", a.events.len() as u64));
        f.sums.push(("animation.nodes", a.nodes.len() as u64));
        f.maxima
            .push(("max.animation-events", a.events.len() as u64));
        for n in &a.nodes {
            f.sums
                .push(("animation.controllers", n.controllers.len() as u64));
            tag(&mut f.tags, "animnode.flags", format!("{:#06x}", n.flags));
            let class = n.controller_class();
            for c in &n.controllers {
                let name = controller_name(class, c.type_id).unwrap_or("unknown");
                tag(
                    &mut f.tags,
                    "animcontroller.type",
                    format!(
                        "{}:{}:{}:cols{}",
                        class_label(class),
                        c.type_id,
                        name,
                        c.column_count
                    ),
                );
                let rows = if c.row_count == 1 { "single" } else { "keyed" };
                tag(&mut f.tags, "animcontroller.rows", rows);
                if c.is_compressed_orientation() {
                    tag(
                        &mut f.tags,
                        "animcontroller.encoding",
                        "compressed-quaternion",
                    );
                }
                if c.is_bezier() {
                    tag(&mut f.tags, "animcontroller.encoding", "bezier");
                }
            }
        }
    }
    if model_has_mesh_keys {
        tag(
            &mut f.tags,
            "animmesh.models",
            "with a keyed self-illumination or alpha",
        );
    }
    f
}

fn tpc_facts(i: &TpcInfo, bytes: &[u8]) -> AssetFacts {
    let mut f = AssetFacts::default();
    let t = &mut f.tags;
    tag(t, "tpc.format", i.format.name());
    tag(
        t,
        "tpc.mips",
        format!("{}/{}", i.mip_count, i.header_mip_count),
    );
    tag(t, "tpc.layers", i.layer_count.to_string());
    tag(t, "tpc.size", format!("{}x{}", i.width, i.height));
    if i.alpha_test != 0.0 {
        tag(t, "tpc.flag", "alpha-test-nonzero");
    }
    if !i.data_size_matches {
        tag(t, "tpc.flag", "data-size-differs");
    }
    if i.has_txi {
        tag(t, "tpc.flag", "txi");
        let start = bytes.len().saturating_sub(i.txi_len);
        txi_tags(t, &bytes[start..]);
    }
    f.maxima
        .push(("max.tpc-dimension", u64::from(i.width.max(i.height))));
    f.sums.push(("tpc.pixel-bytes", i.pixel_bytes));
    f
}

/// Facts of a loose TXI: see [`txi_tags`].
fn txi_facts(bytes: &[u8]) -> AssetFacts {
    let mut f = AssetFacts::default();
    txi_tags(&mut f.tags, bytes);
    f
}

/// Histograms of a TXI text read from its raw lines (the parser lower-cases
/// keys, so capitals are counted here): `txi.blending-spelling` (the exact
/// value of each `blending` line when it is one of the six spellings of
/// `additive` or `punchthrough` the survey asked about, else `other`),
/// `txi.key-case` (per directive line) and `txi.file-key-case` (per file).
/// Counts only, no names.
fn txi_tags(t: &mut Tags, bytes: &[u8]) {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    let text = String::from_utf8_lossy(&bytes[..end]);
    let mut capitals = false;
    let mut any = false;
    for line in text
        .split(['\n', '\r'])
        .map(str::trim)
        .filter(|l| !l.is_empty())
    {
        let (key, value) = match line.split_once(char::is_whitespace) {
            Some((k, v)) => (k, v.trim()),
            None => (line, ""),
        };
        if !key.starts_with(|c: char| c.is_ascii_alphabetic()) {
            continue;
        }
        any = true;
        let has_capitals = key.bytes().any(|b| b.is_ascii_uppercase());
        capitals |= has_capitals;
        tag(
            t,
            "txi.key-case",
            if has_capitals {
                "has capitals"
            } else {
                "lowercase"
            },
        );
        if key.eq_ignore_ascii_case("blending") {
            let spelling = match value {
                "additive" | "Additive" | "ADDITIVE" | "punchthrough" | "Punchthrough" => value,
                _ => "other",
            };
            tag(t, "txi.blending-spelling", spelling);
        }
    }
    if any {
        tag(
            t,
            "txi.file-key-case",
            if capitals {
                "some key has capitals"
            } else {
                "all keys lowercase"
            },
        );
    }
}

fn tga_facts(g: &Tga) -> AssetFacts {
    let mut f = AssetFacts::default();
    let t = &mut f.tags;
    tag(t, "tga.bpp", g.source_bits_per_pixel.to_string());
    tag(t, "tga.rle", g.rle.to_string());
    tag(t, "tga.greyscale", g.greyscale.to_string());
    tag(t, "tga.alpha", g.has_alpha.to_string());
    tag(t, "tga.size", format!("{}x{}", g.width, g.height));
    if g.is_cube_map() {
        tag(t, "tga.flag", "cube-map-shape");
    }
    f.maxima
        .push(("max.tga-dimension", u64::from(g.width.max(g.height))));
    f
}

/// Accumulated asset statistics of a profile scan.
#[derive(Debug, Default)]
pub struct AssetStats {
    /// Histograms: name, then key, then count.
    pub hist: BTreeMap<&'static str, BTreeMap<String, u64>>,
    /// Maxima.
    pub maxima: BTreeMap<&'static str, u64>,
    /// Sums.
    pub sums: BTreeMap<&'static str, u64>,
}

impl AssetStats {
    /// Adds one successful parse.
    pub fn absorb(&mut self, facts: &AssetFacts) {
        for (group, key) in &facts.tags {
            *self
                .hist
                .entry(group)
                .or_default()
                .entry(key.clone())
                .or_insert(0) += 1;
        }
        for (name, v) in &facts.maxima {
            let e = self.maxima.entry(name).or_insert(0);
            *e = (*e).max(*v);
        }
        for (name, v) in &facts.sums {
            *self.sums.entry(name).or_insert(0) += v;
        }
    }

    /// True when nothing was recorded.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.hist.is_empty() && self.sums.is_empty()
    }

    /// Text rendering (counts only). Histograms are sorted by key; very long
    /// ones are cut to the 40 largest entries.
    #[must_use]
    pub fn render(&self) -> String {
        let mut out = String::new();
        if self.is_empty() {
            return out;
        }
        let _ = writeln!(out, "asset structure (counts over parsed resources):");
        for (name, v) in &self.sums {
            let _ = writeln!(out, "  sum {name}: {v}");
        }
        for (name, v) in &self.maxima {
            let _ = writeln!(out, "  {name}: {v}");
        }
        for (group, entries) in &self.hist {
            let _ = writeln!(out, "  {group} ({} distinct):", entries.len());
            let mut rows: Vec<(&String, &u64)> = entries.iter().collect();
            if rows.len() > 120 {
                rows.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
                rows.truncate(120);
                rows.sort_by(|a, b| a.0.cmp(b.0));
            }
            for (k, n) in rows {
                let _ = writeln!(out, "    {k}: {n}");
            }
        }
        out
    }
}

/// Histograms of an emitter's header words (counts only, no game strings).
fn emitter_facts(t: &mut Tags, e: &cotoroid_formats::mdl::Emitter) {
    tag(t, "emitter.flags-word", format!("{:#010x}", e.flags));
    for (bit, name) in EMITTER_FLAG_NAMES {
        if e.flags & bit != 0 {
            tag(t, "emitter.flag-bit", *name);
        }
    }
    if e.flags & !EMITTER_FLAGS_KNOWN != 0 {
        tag(t, "emitter.flag-bit", "unknown high bits");
    }
    tag(t, "emitter.render-order", e.render_order.to_string());
    tag(t, "emitter.frame-blending", e.frame_blending.to_string());
    tag(
        t,
        "emitter.depth-texture",
        if e.depth_texture.is_empty() {
            "empty"
        } else if e.depth_texture == "null" {
            "null"
        } else {
            "named"
        },
    );
}

/// Bits of the emitter flags word, named after the reference engines' list.
const EMITTER_FLAG_NAMES: &[(u32, &str)] = &[
    (0x0001, "p2p"),
    (0x0002, "p2p_sel"),
    (0x0004, "affected_wind"),
    (0x0008, "tinted"),
    (0x0010, "bounce"),
    (0x0020, "random"),
    (0x0040, "inherit"),
    (0x0080, "inherit_vel"),
    (0x0100, "inherit_local"),
    (0x0200, "splat"),
    (0x0400, "inherit_part"),
    (0x0800, "depth_texture"),
];
const EMITTER_FLAGS_KNOWN: u32 = 0x0FFF;

/// Histograms of a light's flare lists (counts and numbers only).
fn light_flare_facts(t: &mut Tags, l: &cotoroid_formats::mdl::Light) {
    if l.flare_textures.is_empty() && l.flare_sizes.is_empty() {
        return;
    }
    tag(
        t,
        "light.flare-lists",
        format!(
            "textures {}, sizes {}, positions {}, shifts {}",
            l.flare_textures.len(),
            l.flare_sizes.len(),
            l.flare_positions.len(),
            l.flare_color_shifts.len()
        ),
    );
    tag(t, "light.flare-radius", format!("{:.0}", l.flare_radius));
    if l.flare_sizes.len() > 1 {
        let list = |v: &[f32]| {
            v.iter()
                .map(|x| format!("{x:.2}"))
                .collect::<Vec<_>>()
                .join(" ")
        };
        tag(
            t,
            "light.flare-sequence",
            format!(
                "sizes {}; positions {}",
                list(&l.flare_sizes),
                list(&l.flare_positions)
            ),
        );
    }
    for s in &l.flare_color_shifts {
        tag(
            t,
            "light.flare-shift",
            format!("{:.2} {:.2} {:.2}", s[0], s[1], s[2]),
        );
    }
    for s in &l.flare_sizes {
        tag(t, "light.flare-size", format!("{s:.2}"));
    }
    for p in &l.flare_positions {
        tag(t, "light.flare-position", format!("{p:.2}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stats_accumulate_and_render() {
        let mut stats = AssetStats::default();
        let facts = AssetFacts {
            tags: vec![("tpc.format", "dxt1".into()), ("tpc.format", "dxt5".into())],
            maxima: vec![("max.x", 3)],
            sums: vec![("n", 2)],
        };
        stats.absorb(&facts);
        stats.absorb(&facts);
        assert_eq!(stats.hist["tpc.format"]["dxt1"], 2);
        assert_eq!(stats.maxima["max.x"], 3);
        assert_eq!(stats.sums["n"], 4);
        let text = stats.render();
        assert!(text.contains("dxt1: 2"));
        assert!(text.contains("sum n: 4"));
    }

    #[test]
    fn kinds_map_from_resource_types() {
        assert_eq!(
            AssetKind::from_type(ResourceType::Mdl),
            Some(AssetKind::Mdl)
        );
        assert_eq!(
            AssetKind::from_type(ResourceType::Tpc),
            Some(AssetKind::Tpc)
        );
        assert_eq!(
            AssetKind::from_type(ResourceType::Tga),
            Some(AssetKind::Tga)
        );
        assert_eq!(
            AssetKind::from_type(ResourceType::Mdx),
            Some(AssetKind::Mdx)
        );
        assert_eq!(AssetKind::from_type(ResourceType::Wav), None);
    }

    #[test]
    fn txi_facts_count_blending_spellings_and_key_capitals() {
        let mut stats = AssetStats::default();
        stats.absorb(&txi_facts(
            b"Blending Additive\r\nbumpmaptexture x\nBLENDING additive \n",
        ));
        stats.absorb(&txi_facts(b"blending punchthrough\0blending ADDITIVE"));
        stats.absorb(&txi_facts(b"blending  Weird\n"));
        let b = &stats.hist["txi.blending-spelling"];
        assert_eq!(
            (b["Additive"], b["additive"], b["punchthrough"], b["other"]),
            (1, 1, 1, 1)
        );
        assert!(!b.contains_key("ADDITIVE"));
        let k = &stats.hist["txi.key-case"];
        assert_eq!((k["has capitals"], k["lowercase"]), (2, 3));
        let f = &stats.hist["txi.file-key-case"];
        assert_eq!(
            (f["some key has capitals"], f["all keys lowercase"]),
            (1, 2)
        );
    }
}
