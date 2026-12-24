// SPDX-License-Identifier: GPL-3.0-or-later

//! The MDL/MDX reader. See the module docs of [`super`] and
//! `specs/formats/mdl-mdx.md`.

// `chunks_exact` with a constant size is clearer than `as_chunks` for the
// record tables below.
#![allow(clippy::chunks_exact_to_as_chunks)]

use std::collections::BTreeSet;

use super::controller::values_per_row;
use super::{
    Aabb, AabbNode, AnimEvent, Animation, AnimationTiming, Controller, Dangly, Emitter, Engine,
    FILE_HEADER_LEN, Face, Light, MAX_AABB_NODES, MAX_ANIMATIONS, MAX_DEPTH, MAX_EVENTS,
    MAX_FACES_PER_MESH, MAX_FLARES, MAX_NAMES, MAX_NODES, MAX_TOTAL_FACES, MAX_TOTAL_VALUES,
    MAX_TOTAL_VERTICES, MDX_FLAG_NORMAL, MDX_FLAG_TANGENT1, MDX_FLAG_UV1, MDX_FLAG_UV2,
    MDX_FLAG_UV3, MDX_FLAG_UV4, MDX_FLAG_VERTEX, Mdl, MdlError, MdlWarning, MdxOffsets, Mesh,
    ModelHeader, ModelTiming, NODE_FLAG_AABB, NODE_FLAG_ANIM_MESH, NODE_FLAG_DANGLY,
    NODE_FLAG_EMITTER, NODE_FLAG_LIGHT, NODE_FLAG_MESH, NODE_FLAG_REFERENCE, NODE_FLAG_SABER,
    NODE_FLAG_SKIN, NODE_FLAGS_UNSUPPORTED, Node, Reference, Saber, Skin,
};
use crate::text;

type Result<T> = std::result::Result<T, MdlError>;

/// Fixed header: file prefix (12) + geometry header (80) + model header (116).
const HEADERS_LEN: u64 = 208;
const LIGHT_LEN: u64 = 92;
/// Emitter header after the 80-byte node header. The layout was settled from the
/// data (see `read_emitter`); an earlier reader used 216 and read the flags word
/// from inside the depth texture name.
const EMITTER_LEN: u64 = 224;
const REFERENCE_LEN: u64 = 36;
const MESH_LEN_K1: u64 = 332;
const MESH_EXTRA_K2: u64 = 8;
const SKIN_LEN: u64 = 100;
const ANIM_MESH_LEN: u64 = 56;
const DANGLY_LEN: u64 = 28;
const AABB_LEN: u64 = 4;
const FACE_LEN: u64 = 32;
const ANIM_HEADERS_LEN: u64 = 136;
const EVENT_LEN: u64 = 36;
/// Longest node name read (the originals use at most 32 characters).
const NAME_LIMIT: u64 = 64;

fn to_usize(v: u64) -> Option<usize> {
    usize::try_from(v).ok()
}

/// Absolute file offset of a model-data-relative offset.
fn abs(offset: u32) -> u64 {
    FILE_HEADER_LEN as u64 + u64::from(offset)
}

fn fixed_str(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    text::decode(bytes.get(..end).unwrap_or(&[])).to_ascii_lowercase()
}

fn le_u32(c: &[u8]) -> u32 {
    c.first_chunk::<4>().map_or(0, |a| u32::from_le_bytes(*a))
}

fn le_f32(c: &[u8]) -> f32 {
    c.first_chunk::<4>().map_or(0.0, |a| f32::from_le_bytes(*a))
}

/// An `(offset, count)` array definition. The third word of the on-disk
/// triple (a second count) is read and dropped.
#[derive(Debug, Clone, Copy)]
struct ArrayDef {
    offset: u32,
    count: u32,
}

/// Sequential little-endian reader over the whole MDL.
struct Cur<'a> {
    d: &'a [u8],
    pos: u64,
    what: &'static str,
}

impl<'a> Cur<'a> {
    fn at(d: &'a [u8], pos: u64, what: &'static str) -> Self {
        Self { d, pos, what }
    }

    fn take(&mut self, n: u64) -> Result<&'a [u8]> {
        let truncated = MdlError::Truncated {
            what: self.what,
            offset: self.pos,
        };
        let end = self.pos.checked_add(n).ok_or(truncated.clone())?;
        let (start, stop) = (to_usize(self.pos), to_usize(end));
        let slice = match (start, stop) {
            (Some(s), Some(e)) => self.d.get(s..e),
            _ => None,
        };
        let slice = slice.ok_or(truncated)?;
        self.pos = end;
        Ok(slice)
    }

    fn skip(&mut self, n: u64) -> Result<()> {
        self.take(n).map(|_| ())
    }

    fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?.first().copied().unwrap_or(0))
    }

    fn u16(&mut self) -> Result<u16> {
        Ok(self
            .take(2)?
            .first_chunk::<2>()
            .map_or(0, |a| u16::from_le_bytes(*a)))
    }

    fn u32(&mut self) -> Result<u32> {
        Ok(le_u32(self.take(4)?))
    }

    fn i32(&mut self) -> Result<i32> {
        Ok(self.u32()?.cast_signed())
    }

    fn f32(&mut self) -> Result<f32> {
        Ok(le_f32(self.take(4)?))
    }

    fn f32s<const N: usize>(&mut self) -> Result<[f32; N]> {
        let mut out = [0.0_f32; N];
        for v in &mut out {
            *v = self.f32()?;
        }
        Ok(out)
    }

    fn string(&mut self, n: u64) -> Result<String> {
        Ok(fixed_str(self.take(n)?))
    }

    fn array_def(&mut self) -> Result<ArrayDef> {
        let offset = self.u32()?;
        let count = self.u32()?;
        self.skip(4)?;
        Ok(ArrayDef { offset, count })
    }
}

/// Checks that `count` elements of `elem` bytes at `abs_off` lie inside `d`
/// and returns them.
fn array_bytes<'a>(
    d: &'a [u8],
    abs_off: u64,
    count: u64,
    elem: u64,
    what: &'static str,
) -> Result<&'a [u8]> {
    let err = || MdlError::ArrayOutOfRange {
        what,
        offset: abs_off,
        count,
        elem,
        len: d.len() as u64,
    };
    let bytes = count.checked_mul(elem).ok_or_else(err)?;
    if bytes == 0 {
        return Ok(&[]);
    }
    let end = abs_off.checked_add(bytes).ok_or_else(err)?;
    let (s, e) = (
        to_usize(abs_off).ok_or_else(err)?,
        to_usize(end).ok_or_else(err)?,
    );
    d.get(s..e).ok_or_else(err)
}

fn read_f32s(d: &[u8], abs_off: u64, count: u64, what: &'static str) -> Result<Vec<f32>> {
    Ok(array_bytes(d, abs_off, count, 4, what)?
        .chunks_exact(4)
        .map(le_f32)
        .collect())
}

fn read_u32s(d: &[u8], abs_off: u64, count: u64, what: &'static str) -> Result<Vec<u32>> {
    Ok(array_bytes(d, abs_off, count, 4, what)?
        .chunks_exact(4)
        .map(le_u32)
        .collect())
}

fn read_vec3s(d: &[u8], abs_off: u64, count: u64, what: &'static str) -> Result<Vec<[f32; 3]>> {
    Ok(array_bytes(d, abs_off, count, 12, what)?
        .chunks_exact(12)
        .map(|c| {
            [
                le_f32(c),
                le_f32(c.get(4..).unwrap_or(&[])),
                le_f32(c.get(8..).unwrap_or(&[])),
            ]
        })
        .collect())
}

fn check_count(what: &'static str, count: u32, max: usize) -> Result<usize> {
    let n = usize::try_from(count).unwrap_or(usize::MAX);
    if n > max {
        return Err(MdlError::TooMany {
            what,
            count: u64::from(count),
            max: max as u64,
        });
    }
    Ok(n)
}

/// Running totals that cap what a model may decode.
#[derive(Debug, Default)]
struct Budget {
    vertices: u64,
    faces: u64,
    values: u64,
}

impl Budget {
    fn vertices(&mut self, n: u64) -> Result<()> {
        self.vertices = self.vertices.saturating_add(n);
        if self.vertices > MAX_TOTAL_VERTICES {
            return Err(MdlError::BudgetExceeded { what: "vertices" });
        }
        Ok(())
    }

    fn faces(&mut self, n: u64) -> Result<()> {
        self.faces = self.faces.saturating_add(n);
        if self.faces > MAX_TOTAL_FACES {
            return Err(MdlError::BudgetExceeded { what: "faces" });
        }
        Ok(())
    }

    fn values(&mut self, n: u64) -> Result<()> {
        self.values = self.values.saturating_add(n);
        if self.values > MAX_TOTAL_VALUES {
            return Err(MdlError::BudgetExceeded {
                what: "controller and table values",
            });
        }
        Ok(())
    }
}

/// Everything read from the three leading headers.
struct Headers {
    header: ModelHeader,
    names_def: ArrayDef,
    anim_def: ArrayDef,
    warnings: Vec<MdlWarning>,
}

fn read_headers(mdl: &[u8]) -> Result<Headers> {
    let len = mdl.len() as u64;
    if len < HEADERS_LEN {
        return Err(MdlError::TooShort { len });
    }
    let mut c = Cur::at(mdl, 0, "file header");
    let zero = c.u32()?;
    if zero != 0 {
        return Err(MdlError::NotBinary(zero));
    }
    let mdl_data_size = c.u32()?;
    let mdx_data_size = c.u32()?;

    c.what = "geometry header";
    let fp1 = c.u32()?;
    let fp2 = c.u32()?;
    let name = c.string(32)?;
    let root_node_offset = c.u32()?;
    let node_count = c.u32()?;
    c.skip(24)?;
    let ref_count = c.u32()?;
    let geometry_type = c.u8()?;
    c.skip(3)?;

    c.what = "model header";
    let classification = c.u8()?;
    let subclassification = c.u8()?;
    let smoothing_byte = c.u8()?;
    let fog = c.u8()?;
    let child_model_count = c.u32()?;
    let anim_def = c.array_def()?;
    c.skip(4)?;
    let bounding_box = c.f32s::<6>()?;
    let radius = c.f32()?;
    let animation_scale = c.f32()?;
    let supermodel_name = c.string(32)?;
    let anim_root_offset = c.u32()?;
    c.skip(4)?;
    let mdx_size = c.u32()?;
    let mdx_offset = c.u32()?;
    let names_def = c.array_def()?;

    let engine = Engine::from_func_ptr(fp1);
    let mut warnings = Vec::new();
    match engine {
        Engine::K1Xbox | Engine::K2Xbox => return Err(MdlError::UnsupportedEngine(fp1)),
        Engine::Unknown(p) => warnings.push(MdlWarning::UnknownEngine(p)),
        Engine::K1Pc | Engine::K2Pc => {}
    }
    let actual = len.saturating_sub(FILE_HEADER_LEN as u64);
    if u64::from(mdl_data_size) != actual {
        warnings.push(MdlWarning::ModelDataSizeMismatch {
            declared: mdl_data_size,
            actual,
        });
    }
    let supermodel = if supermodel_name.is_empty() || supermodel_name == "null" {
        None
    } else {
        Some(supermodel_name)
    };
    Ok(Headers {
        header: ModelHeader {
            name,
            engine,
            function_pointers: [fp1, fp2],
            mdl_data_size,
            mdx_data_size,
            root_node_offset,
            node_count,
            ref_count,
            geometry_type,
            classification,
            subclassification,
            smoothing_byte,
            affected_by_fog: fog != 0,
            child_model_count,
            bounding_box,
            radius,
            animation_scale,
            supermodel,
            anim_root_offset,
            mdx_offset,
            mdx_size,
        },
        names_def,
        anim_def,
        warnings,
    })
}

fn read_names(mdl: &[u8], def: ArrayDef) -> Result<Vec<String>> {
    let n = check_count("node names", def.count, MAX_NAMES)?;
    let offsets = read_u32s(mdl, abs(def.offset), n as u64, "node name offsets")?;
    let mut names = Vec::with_capacity(n);
    for off in offsets {
        let start = abs(off);
        // A name that starts outside the file is an error; one that runs into
        // the end of the file is cut there.
        let Some(s) = to_usize(start).filter(|&s| s < mdl.len()) else {
            return Err(MdlError::OffsetOutOfRange {
                what: "node name",
                offset: start,
                len: mdl.len() as u64,
            });
        };
        let tail = mdl.get(s..).unwrap_or(&[]);
        let limit = to_usize(NAME_LIMIT).unwrap_or(64).min(tail.len());
        names.push(fixed_str(tail.get(..limit).unwrap_or(&[])));
    }
    Ok(names)
}

fn animation_offsets(mdl: &[u8], def: ArrayDef) -> Result<Vec<u32>> {
    let n = check_count("animations", def.count, MAX_ANIMATIONS)?;
    read_u32s(mdl, abs(def.offset), n as u64, "animation offsets")
}

/// What the animation record at `offset` says before its node tree.
struct AnimRecord {
    name: String,
    root_offset: u32,
    node_count: u32,
    timing: AnimationTiming,
}

fn read_anim_record(mdl: &[u8], offset: u32) -> Result<AnimRecord> {
    let at = abs(offset);
    // Check the whole fixed part first so a short record is one clear error.
    array_bytes(mdl, at, 1, ANIM_HEADERS_LEN, "animation header")?;
    let mut c = Cur::at(mdl, at, "animation header");
    c.skip(8)?;
    let name = c.string(32)?;
    let root_offset = c.u32()?;
    let node_count = c.u32()?;
    c.skip(24 + 4 + 1 + 3)?;
    let length = c.f32()?;
    let transition = c.f32()?;
    let anim_root = c.string(32)?;
    let events_def = c.array_def()?;
    let n = check_count("animation events", events_def.count, MAX_EVENTS)?;
    let raw = array_bytes(
        mdl,
        abs(events_def.offset),
        n as u64,
        EVENT_LEN,
        "animation events",
    )?;
    let events = raw
        .chunks_exact(36)
        .map(|c| AnimEvent {
            time: le_f32(c),
            name: fixed_str(c.get(4..).unwrap_or(&[])),
        })
        .collect();
    Ok(AnimRecord {
        timing: AnimationTiming {
            name: name.clone(),
            length_s: length,
            transition_s: transition,
            anim_root,
            events,
        },
        name,
        root_offset,
        node_count,
    })
}

pub(super) fn parse_timing(mdl: &[u8]) -> Result<ModelTiming> {
    let h = read_headers(mdl)?;
    let offsets = animation_offsets(mdl, h.anim_def)?;
    let mut animations = Vec::with_capacity(offsets.len());
    for off in offsets {
        animations.push(read_anim_record(mdl, off)?.timing);
    }
    Ok(ModelTiming {
        header: h.header,
        animations,
    })
}

struct Ctx<'a> {
    mdl: &'a [u8],
    mdx: &'a [u8],
    k2: bool,
    names: Vec<String>,
    budget: Budget,
    warnings: Vec<MdlWarning>,
}

struct Tree {
    nodes: Vec<Node>,
    visited: BTreeSet<u32>,
}

pub(super) fn parse(mdl: &[u8], mdx: &[u8]) -> Result<Mdl> {
    let h = read_headers(mdl)?;
    let names = read_names(mdl, h.names_def)?;
    let mut ctx = Ctx {
        mdl,
        mdx,
        k2: h.header.engine == Engine::K2Pc,
        names,
        budget: Budget::default(),
        warnings: h.warnings,
    };
    let nodes = read_tree(&mut ctx, h.header.root_node_offset, false)?;
    if usize::try_from(h.header.node_count).ok() != Some(nodes.len()) {
        ctx.warnings.push(MdlWarning::NodeCountMismatch {
            declared: h.header.node_count,
            found: nodes.len(),
        });
    }
    let anim_offsets = animation_offsets(mdl, h.anim_def)?;
    let mut animations = Vec::with_capacity(anim_offsets.len());
    for off in anim_offsets {
        let rec = read_anim_record(mdl, off)?;
        let nodes = read_tree(&mut ctx, rec.root_offset, true)?;
        animations.push(Animation {
            name: rec.name,
            length: rec.timing.length_s,
            transition_time: rec.timing.transition_s,
            anim_root: rec.timing.anim_root,
            events: rec.timing.events,
            node_count: rec.node_count,
            nodes,
        });
    }
    Ok(Mdl {
        header: h.header,
        names: ctx.names,
        nodes,
        animations,
        warnings: ctx.warnings,
    })
}

pub(super) fn parse_animations(mdl: &[u8]) -> Result<(ModelHeader, Vec<Animation>)> {
    let h = read_headers(mdl)?;
    let names = read_names(mdl, h.names_def)?;
    let mut ctx = Ctx {
        mdl,
        mdx: &[],
        k2: h.header.engine == Engine::K2Pc,
        names,
        budget: Budget::default(),
        warnings: h.warnings,
    };
    let anim_offsets = animation_offsets(mdl, h.anim_def)?;
    let mut animations = Vec::with_capacity(anim_offsets.len());
    for off in anim_offsets {
        let rec = read_anim_record(mdl, off)?;
        let nodes = read_tree(&mut ctx, rec.root_offset, true)?;
        animations.push(Animation {
            name: rec.name,
            length: rec.timing.length_s,
            transition_time: rec.timing.transition_s,
            anim_root: rec.timing.anim_root,
            events: rec.timing.events,
            node_count: rec.node_count,
            nodes,
        });
    }
    Ok((h.header, animations))
}

fn read_tree(ctx: &mut Ctx<'_>, root: u32, animation: bool) -> Result<Vec<Node>> {
    let mut tree = Tree {
        nodes: Vec::new(),
        visited: BTreeSet::new(),
    };
    read_node(ctx, &mut tree, root, None, 0, animation)?;
    Ok(tree.nodes)
}

fn read_node(
    ctx: &mut Ctx<'_>,
    tree: &mut Tree,
    offset: u32,
    parent: Option<usize>,
    depth: usize,
    animation: bool,
) -> Result<usize> {
    if depth > MAX_DEPTH {
        return Err(MdlError::TooDeep);
    }
    if tree.nodes.len() >= MAX_NODES {
        return Err(MdlError::TooMany {
            what: "nodes",
            count: tree.nodes.len() as u64 + 1,
            max: MAX_NODES as u64,
        });
    }
    if !tree.visited.insert(offset) {
        return Err(MdlError::NodeRevisited { offset });
    }
    let node_abs = abs(offset);
    if to_usize(node_abs).is_none_or(|s| s >= ctx.mdl.len()) {
        return Err(MdlError::OffsetOutOfRange {
            what: "node record",
            offset: node_abs,
            len: ctx.mdl.len() as u64,
        });
    }
    let mut c = Cur::at(ctx.mdl, node_abs, "node header");
    let flags = c.u16()?;
    let node_number = c.u16()?;
    let name_index = c.u16()?;
    c.skip(2 + 4 + 4)?;
    let position = c.f32s::<3>()?;
    let orientation = c.f32s::<4>()?;
    let child_def = c.array_def()?;
    let controller_def = c.array_def()?;
    let data_def = c.array_def()?;
    let payload_start = c.pos;

    if flags & NODE_FLAGS_UNSUPPORTED != 0 {
        return Err(MdlError::UnsupportedNodeFlags { offset, flags });
    }

    let index = tree.nodes.len();
    let name = match ctx.names.get(usize::from(name_index)) {
        Some(n) => n.clone(),
        None => {
            ctx.warnings.push(MdlWarning::NameIndexOutOfRange {
                node: index,
                name_index,
            });
            String::new()
        }
    };

    let controllers = read_controllers(ctx, index, controller_def, data_def)?;
    let children_n = check_count("node children", child_def.count, MAX_NODES)?;
    let child_offsets = read_u32s(
        ctx.mdl,
        abs(child_def.offset),
        children_n as u64,
        "node children",
    )?;

    let mut node = Node {
        offset,
        flags,
        node_number,
        name_index,
        name,
        parent,
        children: Vec::with_capacity(child_offsets.len()),
        position,
        orientation,
        controllers,
        light: None,
        emitter: None,
        reference: None,
        mesh: None,
        payload_skipped: animation,
    };
    if !animation {
        read_payload(ctx, index, payload_start, &mut node)?;
        if node.emitter.is_some() {
            let header_end =
                payload_start + if node.light.is_some() { LIGHT_LEN } else { 0 } + EMITTER_LEN;
            let inside =
                |d: ArrayDef| d.count > 0 && (payload_start..header_end).contains(&abs(d.offset));
            if inside(child_def) || inside(controller_def) || inside(data_def) {
                ctx.warnings
                    .push(MdlWarning::EmitterHeaderOverlap { node: index });
            }
        }
    }
    tree.nodes.push(node);

    let mut children = Vec::with_capacity(child_offsets.len());
    for child in child_offsets {
        // Offset 0 is the geometry header, never a node: a null child pointer
        // is left behind when a model tool drops a node (the movie-style
        // hologram mod's `S_HoloDodonna` has one in each of its animations).
        // It names no child; the rest of the model reads as usual.
        if child == 0 {
            ctx.warnings
                .push(MdlWarning::NullChildOffset { node: index });
            continue;
        }
        children.push(read_node(
            ctx,
            tree,
            child,
            Some(index),
            depth + 1,
            animation,
        )?);
    }
    if let Some(n) = tree.nodes.get_mut(index) {
        n.children = children;
    }
    Ok(index)
}

fn read_controllers(
    ctx: &mut Ctx<'_>,
    node: usize,
    key_def: ArrayDef,
    data_def: ArrayDef,
) -> Result<Vec<Controller>> {
    let key_n = check_count("controllers", key_def.count, usize::from(u16::MAX))?;
    if key_n == 0 {
        return Ok(Vec::new());
    }
    let keys = array_bytes(
        ctx.mdl,
        abs(key_def.offset),
        key_n as u64,
        16,
        "controller keys",
    )?;
    let data = read_f32s(
        ctx.mdl,
        abs(data_def.offset),
        u64::from(data_def.count),
        "controller data",
    )?;
    ctx.budget.values(data.len() as u64)?;
    let mut out = Vec::with_capacity(key_n);
    for k in keys.chunks_exact(16) {
        let type_id = le_u32(k);
        let (link, rows, time_index, data_index) = (
            u16_at(k, 4),
            usize::from(u16_at(k, 6)),
            usize::from(u16_at(k, 8)),
            usize::from(u16_at(k, 10)),
        );
        let columns = k.get(12).copied().unwrap_or(0);
        let per_row = values_per_row(type_id, columns);
        let out_of_range = || MdlError::ControllerOutOfRange {
            node,
            controller: type_id,
        };
        let times = data
            .get(time_index..time_index.checked_add(rows).ok_or_else(out_of_range)?)
            .ok_or_else(out_of_range)?
            .to_vec();
        let n_values = rows.checked_mul(per_row).ok_or_else(out_of_range)?;
        let values = data
            .get(data_index..data_index.checked_add(n_values).ok_or_else(out_of_range)?)
            .ok_or_else(out_of_range)?
            .to_vec();
        ctx.budget.values((times.len() + values.len()) as u64)?;
        out.push(Controller {
            type_id,
            link,
            row_count: u16::try_from(rows).unwrap_or(u16::MAX),
            time_index: u16::try_from(time_index).unwrap_or(u16::MAX),
            data_index: u16::try_from(data_index).unwrap_or(u16::MAX),
            column_count: columns,
            times,
            values,
        });
    }
    Ok(out)
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    b.get(at..)
        .and_then(|s| s.first_chunk::<2>())
        .map_or(0, |a| u16::from_le_bytes(*a))
}

fn read_payload(ctx: &mut Ctx<'_>, index: usize, start: u64, node: &mut Node) -> Result<()> {
    let flags = node.flags;
    let node_offset = node.offset;
    let has = |bit: u16| flags & bit != 0;
    let mut pos = start;

    if has(NODE_FLAG_LIGHT) {
        node.light = Some(read_light(ctx, pos)?);
        pos += LIGHT_LEN;
    }
    if has(NODE_FLAG_EMITTER) {
        node.emitter = Some(read_emitter(ctx, pos)?);
        pos += EMITTER_LEN;
    }
    if has(NODE_FLAG_REFERENCE) {
        let mut c = Cur::at(ctx.mdl, pos, "reference header");
        node.reference = Some(Reference {
            model: c.string(32)?,
            reattachable: c.u32()?,
        });
        pos += REFERENCE_LEN;
    }
    let extras = flags
        & (NODE_FLAG_SKIN
            | NODE_FLAG_ANIM_MESH
            | NODE_FLAG_DANGLY
            | NODE_FLAG_AABB
            | NODE_FLAG_SABER);
    if !has(NODE_FLAG_MESH) {
        if extras != 0 {
            return Err(MdlError::InconsistentNodeFlags {
                offset: node_offset,
                flags,
            });
        }
        return Ok(());
    }

    let (mut mesh, defs, mesh_len) = read_mesh_header(ctx, pos)?;
    pos += mesh_len;
    let mut skin_header = None;
    if has(NODE_FLAG_SKIN) {
        skin_header = Some(read_skin_header(ctx, pos)?);
        pos += SKIN_LEN;
    }
    if has(NODE_FLAG_ANIM_MESH) {
        let raw = array_bytes(ctx.mdl, pos, 1, ANIM_MESH_LEN, "animated mesh header")?;
        mesh.anim_mesh = Some(raw.to_vec());
        pos += ANIM_MESH_LEN;
    }
    if has(NODE_FLAG_DANGLY) {
        mesh.dangly = Some(read_dangly(ctx, pos)?);
        pos += DANGLY_LEN;
    }
    if has(NODE_FLAG_AABB) {
        let mut c = Cur::at(ctx.mdl, pos, "aabb header");
        let root_offset = c.u32()?;
        mesh.aabb = Some(read_aabb(ctx.mdl, root_offset)?);
        pos += AABB_LEN;
    }

    if has(NODE_FLAG_SABER) {
        mesh.saber = Some(read_saber(ctx, pos, mesh.vertex_count)?);
        // The blade faces are synthesised by the engines; the file's own face
        // list is not used.
        node.mesh = Some(mesh);
        return Ok(());
    }

    let skin_arrays = read_vertices(ctx, index, &mut mesh, skin_header.as_ref())?;
    read_faces(ctx, index, &mut mesh, &defs)?;
    if let Some(header) = skin_header {
        let (weights, indices) = skin_arrays.unwrap_or_default();
        mesh.skin = Some(finish_skin(ctx, &header, weights, indices)?);
    }
    node.mesh = Some(mesh);
    Ok(())
}

fn read_light(ctx: &mut Ctx<'_>, pos: u64) -> Result<Light> {
    let mut c = Cur::at(ctx.mdl, pos, "light header");
    let flare_radius = c.f32()?;
    c.skip(12)?;
    let sizes = c.array_def()?;
    let positions = c.array_def()?;
    let shifts = c.array_def()?;
    let textures = c.array_def()?;
    let priority = c.u32()?;
    let ambient_only = c.u32()?;
    let dynamic_type = c.u32()?;
    let affect_dynamic = c.u32()?;
    let shadow = c.u32()?;
    let flare = c.u32()?;
    let fading = c.u32()?;

    let n_sizes = check_count("light flare sizes", sizes.count, MAX_FLARES)?;
    let n_pos = check_count("light flare positions", positions.count, MAX_FLARES)?;
    let n_shift = check_count("light flare colour shifts", shifts.count, MAX_FLARES)?;
    let n_tex = check_count("light flare textures", textures.count, MAX_FLARES)?;
    let flare_sizes = read_f32s(ctx.mdl, abs(sizes.offset), n_sizes as u64, "flare sizes")?;
    let flare_positions = read_f32s(
        ctx.mdl,
        abs(positions.offset),
        n_pos as u64,
        "flare positions",
    )?;
    let flare_color_shifts = read_vec3s(
        ctx.mdl,
        abs(shifts.offset),
        n_shift as u64,
        "flare colour shifts",
    )?;
    let tex_offsets = read_u32s(
        ctx.mdl,
        abs(textures.offset),
        n_tex as u64,
        "flare texture offsets",
    )?;
    let mut flare_textures = Vec::with_capacity(n_tex);
    for off in tex_offsets {
        let mut s = Cur::at(ctx.mdl, abs(off), "flare texture name");
        flare_textures.push(s.string(12)?);
    }
    ctx.budget
        .values((n_sizes + n_pos + n_shift * 3 + n_tex) as u64)?;
    Ok(Light {
        flare_radius,
        priority,
        ambient_only,
        dynamic_type,
        affect_dynamic,
        shadow,
        flare,
        fading,
        flare_sizes,
        flare_positions,
        flare_color_shifts,
        flare_textures,
    })
}

fn read_emitter(ctx: &mut Ctx<'_>, pos: u64) -> Result<Emitter> {
    array_bytes(ctx.mdl, pos, 1, EMITTER_LEN, "emitter header")?;
    let mut c = Cur::at(ctx.mdl, pos, "emitter header");
    let dead_space = c.f32()?;
    let blast_radius = c.f32()?;
    let blast_length = c.f32()?;
    let branch_count = c.u32()?;
    let control_point_smoothing = c.f32()?;
    let x_grid = c.u32()?;
    let y_grid = c.u32()?;
    let spawn_type = c.u32()?;
    let update = c.string(32)?;
    let render = c.string(32)?;
    let blend = c.string(32)?;
    let texture = c.string(32)?;
    let chunk_name = c.string(16)?;
    let two_sided = c.u32()?;
    let looping = c.u32()?;
    let render_order = c.u16()?;
    let frame_blending = c.u8()?;
    let depth_texture = c.string(32)?;
    c.skip(1)?;
    let flags = c.u32()?;
    Ok(Emitter {
        dead_space,
        blast_radius,
        blast_length,
        branch_count,
        control_point_smoothing,
        x_grid,
        y_grid,
        spawn_type,
        update,
        render,
        blend,
        texture,
        chunk_name,
        two_sided,
        looping,
        render_order,
        frame_blending,
        depth_texture,
        flags,
    })
}

/// Array definitions of a mesh header that are used after the header is read.
struct MeshDefs {
    faces: ArrayDef,
    index_counts: ArrayDef,
    index_offsets: ArrayDef,
    inverted: ArrayDef,
}

fn read_mesh_header(ctx: &mut Ctx<'_>, pos: u64) -> Result<(Mesh, MeshDefs, u64)> {
    let len = MESH_LEN_K1 + if ctx.k2 { MESH_EXTRA_K2 } else { 0 };
    array_bytes(ctx.mdl, pos, 1, len, "mesh header")?;
    let mut c = Cur::at(ctx.mdl, pos, "mesh header");
    c.skip(8)?;
    let faces = c.array_def()?;
    let bounding_box = c.f32s::<6>()?;
    let radius = c.f32()?;
    let average = c.f32s::<3>()?;
    let diffuse = c.f32s::<3>()?;
    let ambient = c.f32s::<3>()?;
    let transparency_hint = c.u32()?;
    let bitmap = c.string(32)?;
    let lightmap = c.string(32)?;
    let texture3 = c.string(12)?;
    let texture4 = c.string(12)?;
    let index_counts = c.array_def()?;
    let index_offsets = c.array_def()?;
    let inverted = c.array_def()?;
    c.skip(12 + 8)?;
    let animate_uv = c.u32()? != 0;
    let uv_direction = c.f32s::<2>()?;
    let uv_jitter = c.f32()?;
    let uv_jitter_speed = c.f32()?;
    let mdx_vertex_size = c.u32()?;
    let mdx_data_flags = c.u32()?;
    let vertices = c.i32()?;
    let normals = c.i32()?;
    let colors = c.i32()?;
    let uv = [c.i32()?, c.i32()?, c.i32()?, c.i32()?];
    let tangent = [c.i32()?, c.i32()?, c.i32()?, c.i32()?];
    let vertex_count = c.u16()?;
    let texture_count = c.u16()?;
    let lightmapped = c.u8()? != 0;
    let rotate_texture = c.u8()? != 0;
    let background_geometry = c.u8()? != 0;
    let shadow = c.u8()? != 0;
    let beaming = c.u8()? != 0;
    let render = c.u8()? != 0;
    c.skip(2)?;
    let total_area = c.f32()?;
    c.skip(4)?;
    if ctx.k2 {
        c.skip(MESH_EXTRA_K2)?;
    }
    let mdx_data_offset = c.u32()?;
    let mdl_vertices_offset = c.u32()?;

    let mesh = Mesh {
        bounding_box,
        radius,
        average,
        diffuse,
        ambient,
        transparency_hint,
        bitmap,
        lightmap,
        texture3,
        texture4,
        animate_uv,
        uv_direction,
        uv_jitter,
        uv_jitter_speed,
        mdx_vertex_size,
        mdx_data_flags,
        mdx_offsets: MdxOffsets {
            vertices,
            normals,
            colors,
            uv,
            tangent,
        },
        vertex_count,
        texture_count,
        lightmapped,
        rotate_texture,
        background_geometry,
        shadow,
        beaming,
        render,
        total_area,
        mdx_data_offset,
        mdl_vertices_offset,
        faces: Vec::new(),
        index_count: None,
        inverted_counter: None,
        positions: Vec::new(),
        normals: Vec::new(),
        colors: Vec::new(),
        uvs: [Vec::new(), Vec::new(), Vec::new(), Vec::new()],
        tangent_space: Vec::new(),
        skin: None,
        dangly: None,
        aabb: None,
        saber: None,
        anim_mesh: None,
    };
    let defs = MeshDefs {
        faces,
        index_counts,
        index_offsets,
        inverted,
    };
    Ok((mesh, defs, len))
}

/// The skin header fields needed to finish a skin after the vertices.
struct SkinHeader {
    weights_offset: u32,
    indices_offset: u32,
    bone_map: ArrayDef,
    rotations: ArrayDef,
    translations: ArrayDef,
    bone_parts: [u16; 17],
}

fn read_skin_header(ctx: &mut Ctx<'_>, pos: u64) -> Result<SkinHeader> {
    let mut c = Cur::at(ctx.mdl, pos, "skin header");
    c.skip(12)?;
    let weights_offset = c.u32()?;
    let indices_offset = c.u32()?;
    let bone_map_offset = c.u32()?;
    let bone_map_count = c.u32()?;
    let rotations = c.array_def()?;
    let translations = c.array_def()?;
    c.skip(12)?;
    let mut bone_parts = [0_u16; 17];
    for p in &mut bone_parts {
        *p = c.u16()?;
    }
    Ok(SkinHeader {
        weights_offset,
        indices_offset,
        bone_map: ArrayDef {
            offset: bone_map_offset,
            count: bone_map_count,
        },
        rotations,
        translations,
        bone_parts,
    })
}

fn finish_skin(
    ctx: &mut Ctx<'_>,
    h: &SkinHeader,
    bone_weights: Vec<[f32; 4]>,
    bone_indices: Vec<[f32; 4]>,
) -> Result<Skin> {
    let n_map = check_count("skin bone map", h.bone_map.count, MAX_NODES)?;
    let n_q = check_count("skin bone rotations", h.rotations.count, MAX_NODES)?;
    let n_t = check_count("skin bone translations", h.translations.count, MAX_NODES)?;
    ctx.budget.values((n_map + 4 * n_q + 3 * n_t) as u64)?;
    let bone_map = read_f32s(
        ctx.mdl,
        abs(h.bone_map.offset),
        n_map as u64,
        "skin bone map",
    )?;
    let rotations = array_bytes(
        ctx.mdl,
        abs(h.rotations.offset),
        n_q as u64,
        16,
        "skin bone rotations",
    )?;
    let bone_rotations = rotations
        .chunks_exact(16)
        .map(|c| {
            [
                le_f32(c),
                le_f32(c.get(4..).unwrap_or(&[])),
                le_f32(c.get(8..).unwrap_or(&[])),
                le_f32(c.get(12..).unwrap_or(&[])),
            ]
        })
        .collect();
    let bone_translations = read_vec3s(
        ctx.mdl,
        abs(h.translations.offset),
        n_t as u64,
        "skin bone translations",
    )?;
    Ok(Skin {
        bone_weights,
        bone_indices,
        mdx_weights_offset: h.weights_offset,
        mdx_indices_offset: h.indices_offset,
        bone_map,
        bone_rotations,
        bone_translations,
        bone_parts: h.bone_parts,
    })
}

fn read_dangly(ctx: &mut Ctx<'_>, pos: u64) -> Result<Dangly> {
    let mut c = Cur::at(ctx.mdl, pos, "danglymesh header");
    let constraints_def = c.array_def()?;
    let displacement = c.f32()?;
    let tightness = c.f32()?;
    let period = c.f32()?;
    let positions_offset = c.u32()?;
    let n = check_count(
        "danglymesh constraints",
        constraints_def.count,
        usize::from(u16::MAX),
    )?;
    ctx.budget.values(4 * n as u64)?;
    let constraints = read_f32s(
        ctx.mdl,
        abs(constraints_def.offset),
        n as u64,
        "danglymesh constraints",
    )?;
    let positions = read_vec3s(
        ctx.mdl,
        abs(positions_offset),
        n as u64,
        "danglymesh positions",
    )?;
    Ok(Dangly {
        constraints,
        displacement,
        tightness,
        period,
        positions,
    })
}

fn read_saber(ctx: &mut Ctx<'_>, pos: u64, vertex_count: u16) -> Result<Saber> {
    let mut c = Cur::at(ctx.mdl, pos, "lightsaber header");
    let positions_offset = c.u32()?;
    let uvs_offset = c.u32()?;
    let normals_offset = c.u32()?;
    let n = u64::from(vertex_count);
    ctx.budget.vertices(n)?;
    let positions = read_vec3s(ctx.mdl, abs(positions_offset), n, "lightsaber positions")?;
    let uvs = array_bytes(ctx.mdl, abs(uvs_offset), n, 8, "lightsaber uvs")?
        .chunks_exact(8)
        .map(|c| [le_f32(c), le_f32(c.get(4..).unwrap_or(&[]))])
        .collect();
    let normals = read_vec3s(ctx.mdl, abs(normals_offset), n, "lightsaber normals")?;
    Ok(Saber {
        positions,
        uvs,
        normals,
    })
}

fn read_aabb(mdl: &[u8], root_offset: u32) -> Result<Aabb> {
    let mut nodes = Vec::new();
    let mut seen = BTreeSet::new();
    let mut stack = vec![root_offset];
    while let Some(offset) = stack.pop() {
        if nodes.len() >= MAX_AABB_NODES {
            return Err(MdlError::TooMany {
                what: "aabb nodes",
                count: nodes.len() as u64 + 1,
                max: MAX_AABB_NODES as u64,
            });
        }
        if !seen.insert(offset) {
            return Err(MdlError::NodeRevisited { offset });
        }
        let mut c = Cur::at(mdl, abs(offset), "aabb node");
        let bounding_box = c.f32s::<6>()?;
        let left = c.u32()?;
        let right = c.u32()?;
        let face = c.i32()?;
        let plane = c.u32()?;
        nodes.push(AabbNode {
            bounding_box,
            left,
            right,
            face,
            plane,
        });
        if face == -1 {
            stack.push(right);
            stack.push(left);
        }
    }
    Ok(Aabb { root_offset, nodes })
}

/// Reads the per-vertex data of a mesh from the MDX (positions, normals,
/// colours, UVs, tangent space and, for skins, bone weights and indices), or
/// the positions from the MDL when the MDX holds none. Returns the skin arrays.
#[allow(clippy::type_complexity)]
fn read_vertices(
    ctx: &mut Ctx<'_>,
    node: usize,
    mesh: &mut Mesh,
    skin: Option<&SkinHeader>,
) -> Result<Option<(Vec<[f32; 4]>, Vec<[f32; 4]>)>> {
    let n = usize::from(mesh.vertex_count);
    if n == 0 {
        return Ok(None);
    }
    ctx.budget.vertices(n as u64)?;
    let flags = mesh.mdx_data_flags;
    let o = mesh.mdx_offsets;
    let stride = u64::from(mesh.mdx_vertex_size);

    // An attribute is present when its flag is set and its offset is not -1.
    let attr = |flag: u32, off: i32| -> Option<u64> {
        if flag != 0 && flags & flag == 0 {
            return None;
        }
        u64::try_from(off).ok()
    };
    let positions = attr(MDX_FLAG_VERTEX, o.vertices);
    let normals = attr(MDX_FLAG_NORMAL, o.normals);
    let colors = attr(0, o.colors);
    let uv_flags = [MDX_FLAG_UV1, MDX_FLAG_UV2, MDX_FLAG_UV3, MDX_FLAG_UV4];
    let uvs: Vec<Option<u64>> = uv_flags
        .iter()
        .zip(o.uv)
        .map(|(f, off)| attr(*f, off))
        .collect();
    let tangent = attr(MDX_FLAG_TANGENT1, o.tangent[0]);
    let skin_offsets = skin.map(|s| {
        let ok = |v: u32| (v != u32::MAX).then_some(u64::from(v));
        (ok(s.weights_offset), ok(s.indices_offset))
    });
    let weights_at = skin_offsets.and_then(|s| s.0);
    let indices_at = skin_offsets.and_then(|s| s.1);

    let checks: [(&'static str, Option<u64>, u64); 9] = [
        ("positions", positions, 12),
        ("normals", normals, 12),
        ("colors", colors, 12),
        ("uv1", uvs.first().copied().flatten(), 8),
        ("uv2", uvs.get(1).copied().flatten(), 8),
        ("uv3", uvs.get(2).copied().flatten(), 8),
        ("uv4", uvs.get(3).copied().flatten(), 8),
        ("tangent space", tangent, 36),
        ("bone weights", weights_at, 16),
    ];
    let mut max_end = 0_u64;
    for (name, at, size) in checks
        .iter()
        .chain(std::iter::once(&("bone indices", indices_at, 16)))
    {
        if let Some(at) = at {
            let end = at.saturating_add(*size);
            if end > stride {
                return Err(MdlError::MdxAttributeOutOfRange {
                    node,
                    attribute: name,
                });
            }
            max_end = max_end.max(end);
        }
    }

    let mut skin_arrays = None;
    if max_end > 0 {
        let base = u64::from(mesh.mdx_data_offset);
        let mdx_len = ctx.mdx.len() as u64;
        let out_of_range = || MdlError::MdxOutOfRange { node, mdx_len };
        let last_row = base
            .checked_add(
                (n as u64 - 1)
                    .checked_mul(stride)
                    .ok_or_else(out_of_range)?,
            )
            .ok_or_else(out_of_range)?;
        if last_row.checked_add(max_end).ok_or_else(out_of_range)? > mdx_len {
            return Err(out_of_range());
        }
        let row = |i: usize| -> usize { to_usize(base + i as u64 * stride).unwrap_or(0) };
        let f3 = |at: usize| -> [f32; 3] { f32_array::<3>(ctx.mdx, at) };
        if let Some(a) = positions {
            mesh.positions = (0..n).map(|i| f3(row(i) + a as usize)).collect();
        }
        if let Some(a) = normals {
            mesh.normals = (0..n).map(|i| f3(row(i) + a as usize)).collect();
        }
        if let Some(a) = colors {
            mesh.colors = (0..n).map(|i| f3(row(i) + a as usize)).collect();
        }
        for (set, at) in uvs.iter().enumerate() {
            if let (Some(a), Some(dst)) = (at, mesh.uvs.get_mut(set)) {
                *dst = (0..n)
                    .map(|i| f32_array::<2>(ctx.mdx, row(i) + *a as usize))
                    .collect();
            }
        }
        if let Some(a) = tangent {
            mesh.tangent_space = (0..n)
                .map(|i| f32_array::<9>(ctx.mdx, row(i) + a as usize))
                .collect();
        }
        if let (Some(w), Some(ix)) = (weights_at, indices_at) {
            let weights = (0..n)
                .map(|i| f32_array::<4>(ctx.mdx, row(i) + w as usize))
                .collect();
            let indices = (0..n)
                .map(|i| f32_array::<4>(ctx.mdx, row(i) + ix as usize))
                .collect();
            skin_arrays = Some((weights, indices));
        }
    }
    if mesh.positions.is_empty() {
        // No MDX positions: use the copy of the positions stored in the MDL.
        if let Ok(p) = read_vec3s(
            ctx.mdl,
            abs(mesh.mdl_vertices_offset),
            n as u64,
            "mesh positions",
        ) {
            mesh.positions = p;
            ctx.warnings.push(MdlWarning::PositionsFromMdl { node });
        }
    }
    Ok(skin_arrays)
}

fn f32_array<const N: usize>(d: &[u8], at: usize) -> [f32; N] {
    let mut out = [0.0_f32; N];
    for (k, v) in out.iter_mut().enumerate() {
        *v = d.get(at + 4 * k..).map_or(0.0, le_f32);
    }
    out
}

fn read_faces(ctx: &mut Ctx<'_>, node: usize, mesh: &mut Mesh, defs: &MeshDefs) -> Result<()> {
    let n = check_count("mesh faces", defs.faces.count, MAX_FACES_PER_MESH)?;
    ctx.budget.faces(n as u64)?;
    let raw = array_bytes(
        ctx.mdl,
        abs(defs.faces.offset),
        n as u64,
        FACE_LEN,
        "mesh faces",
    )?;
    mesh.faces = raw
        .chunks_exact(32)
        .map(|c| Face {
            normal: f32_array::<3>(c, 0),
            plane_distance: le_f32(c.get(12..).unwrap_or(&[])),
            material: le_u32(c.get(16..).unwrap_or(&[])),
            adjacent: [u16_at(c, 20), u16_at(c, 22), u16_at(c, 24)],
            vertices: [u16_at(c, 26), u16_at(c, 28), u16_at(c, 30)],
        })
        .collect();

    let first_word = |def: ArrayDef, what: &'static str| -> Option<u32> {
        if def.count == 0 {
            return None;
        }
        read_u32s(ctx.mdl, abs(def.offset), 1, what)
            .ok()
            .and_then(|v| v.first().copied())
    };
    mesh.index_count = first_word(defs.index_counts, "mesh index count");
    mesh.inverted_counter = first_word(defs.inverted, "mesh inverted counter");
    if defs.index_offsets.count > 1 {
        ctx.warnings.push(MdlWarning::ExtraIndexArrays {
            node,
            count: defs.index_offsets.count,
        });
    }
    if n > 0 && defs.index_offsets.count >= 1 {
        let matches = first_word(defs.index_offsets, "mesh index array offset")
            .and_then(|off| read_indices(ctx.mdl, off, n))
            .is_some_and(|idx| {
                idx.iter()
                    .zip(mesh.faces.iter().flat_map(|f| f.vertices))
                    .all(|(a, b)| *a == b)
            });
        if !matches {
            ctx.warnings.push(MdlWarning::IndexArrayMismatch { node });
        }
    }
    let bad = mesh
        .faces
        .iter()
        .filter(|f| f.vertices.iter().any(|&v| v >= mesh.vertex_count))
        .count();
    if bad > 0 {
        ctx.warnings
            .push(MdlWarning::FaceIndexOutOfRange { node, faces: bad });
    }
    Ok(())
}

fn read_indices(mdl: &[u8], offset: u32, faces: usize) -> Option<Vec<u16>> {
    let raw = array_bytes(mdl, abs(offset), 3 * faces as u64, 2, "mesh indices").ok()?;
    Some(raw.chunks_exact(2).map(|c| u16_at(c, 0)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncated_inputs_are_errors() {
        assert!(matches!(
            Mdl::parse(&[], &[]),
            Err(MdlError::TooShort { len: 0 })
        ));
        assert!(matches!(
            ModelTiming::parse(&[0; 100]),
            Err(MdlError::TooShort { .. })
        ));
        let mut ascii = vec![0_u8; 300];
        ascii[0] = 1;
        assert!(matches!(
            Mdl::parse(&ascii, &[]),
            Err(MdlError::NotBinary(1))
        ));
    }

    #[test]
    fn fixed_strings_cut_at_nul_and_lowercase() {
        assert_eq!(fixed_str(b"AbC\0junk"), "abc");
        assert_eq!(fixed_str(b"NoNul"), "nonul");
        assert_eq!(fixed_str(b""), "");
    }

    #[test]
    fn array_bytes_rejects_overflow_and_overrun() {
        let d = [0_u8; 16];
        assert!(array_bytes(&d, 0, 4, 4, "t").is_ok());
        assert!(array_bytes(&d, 0, 5, 4, "t").is_err());
        assert!(array_bytes(&d, u64::MAX, 1, 4, "t").is_err());
        assert!(array_bytes(&d, 0, u64::MAX, 4, "t").is_err());
        // Empty arrays are fine wherever they claim to be.
        assert!(array_bytes(&d, 1_000, 0, 4, "t").is_ok());
    }

    #[test]
    fn parse_animations_reads_headers_and_anims_without_mdx() {
        use super::super::synthetic::{SynAnimation, SyntheticModel};
        let mut m = SyntheticModel::new("test");
        m.animations.push(SynAnimation {
            name: "walk".into(),
            length: 1.5,
            transition: 0.25,
            root: "test".into(),
            events: vec![(0.5, "foot".into())],
            nodes: vec![("test".into(), None, vec![])],
        });
        let (mdl, mdx) = m.build();
        let full = Mdl::parse(&mdl, &mdx).unwrap();
        let (h, anims) = Mdl::parse_animations(&mdl).unwrap();
        assert_eq!(h.name, "test");
        assert_eq!(anims.len(), 1);
        assert_eq!(anims[0].name, "walk");
        assert_eq!(anims[0].length, 1.5);
        assert_eq!(anims[0].events.len(), 1);
        assert_eq!(anims[0].events[0].name, "foot");
        assert_eq!(anims, full.animations);
    }
}
