// SPDX-License-Identifier: GPL-3.0-or-later

//! Baked smoke flipbooks (ADR-0004 section 30
//! option B1).
//!
//! Each variant is one puff's life simulated by a small 3D smoke solver
//! ([`sim`]) and rendered ([`render`]) into an 8 x 8 flipbook of six-way
//! lightmaps (`<variant>.pos.dds`, `<variant>.neg.dds`) and a motion map
//! (`<variant>.mv.dds`), all BC7 with full mip chains and linear. A
//! `stamp.json` gives the layout. Nothing here reads game content, and the
//! same options give byte-identical files.

pub mod num;
pub mod render;
pub mod sim;

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use crate::AssetError;
use crate::bc::{Encoder, all_opaque, box_mip, encode_level};
use crate::dds::{Dds, StoredFormat, full_chain_len};
use render::{FrameRender, Shading, Volume, render_frame};
use sim::{PuffShape, Sim, SimParams};

/// Version of the smoke baker. Any change to the bytes it writes bumps it; a
/// set with an older version is rebaked by `assets build`.
pub const SMOKE_BAKER_VERSION: u32 = 1;

/// Name of the output folder under the cache root.
pub const SMOKE_DIR: &str = "fx-smoke";

/// Name of the stamp file.
pub const STAMP_FILE: &str = "stamp.json";

/// Default master seed.
pub const DEFAULT_SEED: u64 = 0x5EED_5A0C_E001;

/// Displacement (frame widths per frame) that maps to the ends of the motion
/// map's range.
pub const MV_RANGE: f32 = 0.03;

/// Factor applied to the stored light values.
pub const LIGHT_SCALE: f32 = 1.0;

/// Time between frames, in the solver's time unit.
pub const FRAME_DT: f32 = 0.05;

/// Solver sub-steps per frame.
pub const SUBSTEPS: usize = 2;

/// What to bake.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmokeBakeOptions {
    /// Simulation cells per side.
    pub grid: usize,
    /// Flipbook columns and rows.
    pub frames: [u32; 2],
    /// Lightmap pixels per frame side.
    pub frame_px: u32,
    /// Motion-map pixels per frame side (must divide `frame_px`).
    pub mv_px: u32,
    /// Master seed.
    pub seed: u64,
}

impl Default for SmokeBakeOptions {
    fn default() -> Self {
        Self {
            grid: 128,
            frames: [8, 8],
            frame_px: 256,
            mv_px: 128,
            seed: DEFAULT_SEED,
        }
    }
}

impl SmokeBakeOptions {
    /// Frames in the flipbook.
    #[must_use]
    pub fn frame_count(&self) -> usize {
        self.frames[0] as usize * self.frames[1] as usize
    }

    fn check(&self) -> Result<(), AssetError> {
        let bad = |m: &str| Err(AssetError::Index(format!("smoke bake: {m}")));
        if self.grid < 8 || self.grid > 512 {
            return bad("grid must be 8..=512");
        }
        if self.frames[0] == 0 || self.frames[1] == 0 || self.frame_count() > 1024 {
            return bad("frames must be 1..=1024 in total");
        }
        if self.frame_px < 4 || self.frame_px > 2048 {
            return bad("frame_px must be 4..=2048");
        }
        if self.mv_px == 0 || !self.frame_px.is_multiple_of(self.mv_px) {
            return bad("mv_px must divide frame_px");
        }
        if u64::from(self.frames[0].max(self.frames[1])) * u64::from(self.frame_px) > 16384 {
            return bad("the atlas is over 16384 pixels per side");
        }
        Ok(())
    }

    /// The stamp a bake with these options writes.
    #[must_use]
    pub fn stamp(&self) -> SmokeStamp {
        SmokeStamp {
            baker_version: SMOKE_BAKER_VERSION,
            grid: self.grid as u32,
            frames: self.frames,
            frame_px: self.frame_px,
            mv_px: self.mv_px,
            mv_range: MV_RANGE,
            light_scale: LIGHT_SCALE,
            variants: VARIANTS.iter().map(|v| v.name.to_owned()).collect(),
            seed: self.seed,
        }
    }
}

/// `stamp.json` (ADR-0004 section 30.2).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SmokeStamp {
    /// [`SMOKE_BAKER_VERSION`] of the baker that wrote the set.
    pub baker_version: u32,
    /// Simulation cells per side.
    pub grid: u32,
    /// Flipbook `[columns, rows]`.
    pub frames: [u32; 2],
    /// Lightmap pixels per frame side.
    pub frame_px: u32,
    /// Motion-map pixels per frame side.
    pub mv_px: u32,
    /// Motion-map range: `d = (rg - 0.5) * 2 * mv_range` frame widths.
    pub mv_range: f32,
    /// Factor the stored light values carry.
    pub light_scale: f32,
    /// Variant names, in order.
    pub variants: Vec<String>,
    /// Master seed.
    pub seed: u64,
}

/// One variant's look.
#[derive(Debug, Clone, PartialEq)]
pub struct VariantSpec {
    /// File-name stem.
    pub name: &'static str,
    /// Salt mixed into the master seed.
    pub salt: u64,
    /// The birth puff.
    pub shape: PuffShape,
    /// Solver settings (`n` is replaced by the bake's grid).
    pub sim: SimParams,
    /// Extinction per unit density per domain unit.
    pub sigma: f32,
}

const fn base_sim() -> SimParams {
    SimParams {
        n: 0,
        dt: FRAME_DT / SUBSTEPS as f32,
        buoyancy: 0.25,
        weight: 0.0,
        vorticity: 0.5,
        expansion: 10.0,
        dilution: 0.4,
        heat_decay: 1.2,
        density_decay: 0.1,
        late_decay: 6.0,
        late_start: 0.4,
        follow: 0.95,
        sor_iters: 40,
        sor_omega: 1.7,
        smooth: 0.1,
    }
}

/// The variants, in stamp order.
pub const VARIANTS: [VariantSpec; 3] = [
    VariantSpec {
        name: "billow",
        salt: 1,
        shape: PuffShape {
            center: [0.5, 0.5, 0.5],
            radius: 0.2,
            lumpiness: 0.25,
            lump_scale: 0.1,
            swirl: 0.2,
            swirl_scale: 0.1,
            heat: 1.0,
            blobs: 24,
        },
        sim: SimParams {
            vorticity: 0.8,
            expansion: 8.0,
            ..base_sim()
        },
        sigma: 100.0,
    },
    VariantSpec {
        name: "curl",
        salt: 2,
        shape: PuffShape {
            center: [0.5, 0.5, 0.5],
            radius: 0.19,
            lumpiness: 0.35,
            lump_scale: 0.1,
            swirl: 0.6,
            swirl_scale: 0.14,
            heat: 0.9,
            blobs: 10,
        },
        sim: SimParams {
            vorticity: 1.0,
            expansion: 9.0,
            ..base_sim()
        },
        sigma: 80.0,
    },
    VariantSpec {
        name: "rise",
        salt: 3,
        shape: PuffShape {
            center: [0.5, 0.46, 0.5],
            radius: 0.18,
            lumpiness: 0.25,
            lump_scale: 0.1,
            swirl: 0.25,
            swirl_scale: 0.12,
            heat: 1.1,
            blobs: 18,
        },
        sim: SimParams {
            buoyancy: 1.1,
            follow: 0.72,
            vorticity: 0.7,
            expansion: 8.5,
            ..base_sim()
        },
        sigma: 95.0,
    },
];

/// The shading shared by every variant (`sigma` comes from the variant).
#[must_use]
pub fn shading(sigma: f32) -> Shading {
    Shading {
        sigma,
        albedo: 1.0,
        light_scale: LIGHT_SCALE,
        ms_a: 0.5,
        ms_b: 0.5,
        ms_octaves: 3,
    }
}

/// Per-variant statistics.
#[derive(Debug, Clone, PartialEq)]
pub struct VariantStats {
    /// Mean coverage of each flipbook row (over every pixel of its frames).
    pub row_coverage: Vec<f32>,
    /// Largest displacement component of a covered motion texel (frame widths).
    pub max_mv: f32,
    /// Fraction of covered motion texels with a component outside the range.
    pub mv_clipped: f32,
    /// Fraction of covered lightmap texels whose light was clamped at 1.
    pub light_clipped: f32,
}

/// One baked variant: uncompressed atlases (top row first) and statistics.
#[derive(Debug, Clone)]
pub struct VariantBake {
    /// Variant name.
    pub name: String,
    /// Atlas side in pixels (lightmaps).
    pub atlas_px: [u32; 2],
    /// `pos` RGBA8.
    pub pos: Vec<u8>,
    /// `neg` RGBA8.
    pub neg: Vec<u8>,
    /// Motion-map atlas side in pixels.
    pub mv_atlas_px: [u32; 2],
    /// Motion map RGBA8.
    pub mv: Vec<u8>,
    /// Statistics.
    pub stats: VariantStats,
}

/// A whole bake.
#[derive(Debug, Clone)]
pub struct SmokeBake {
    /// The stamp to write.
    pub stamp: SmokeStamp,
    /// The variants, in stamp order.
    pub variants: Vec<VariantBake>,
}

fn to_u8(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// Simulates and renders the frames of one puff, in order.
#[must_use]
pub fn simulate_frames(opts: &SmokeBakeOptions, spec: &VariantSpec) -> Vec<FrameRender> {
    let frames = opts.frame_count();
    let mut params = spec.sim.clone();
    params.n = opts.grid;
    let mut sim = Sim::new(params);
    sim.seed_puff(&spec.shape, num::mix64(opts.seed ^ num::mix64(spec.salt)));
    let shade = shading(spec.sigma);
    let steps_total = (frames.max(2) - 1) * SUBSTEPS;
    let mut step = 0;
    // One step before the first frame so its velocity is projected.
    sim.step(0.0);
    let mut out = Vec::with_capacity(frames);
    for f in 0..frames {
        if f > 0 {
            for _ in 0..SUBSTEPS {
                step += 1;
                sim.step(step as f32 / steps_total as f32);
            }
        }
        let vol = Volume {
            n: sim.n(),
            density: &sim.density,
            vel: [&sim.vel[0], &sim.vel[1]],
        };
        out.push(render_frame(
            &vol,
            &shade,
            opts.frame_px as usize,
            opts.mv_px as usize,
            FRAME_DT,
        ));
    }
    out
}

/// Fills every texel where `covered` is false with the value of its nearest
/// covered texel (breadth-first, 4-connected, raster order), or `empty` when
/// nothing is covered. `px` holds `w * h` texels of `C` channels; channels
/// in `keep` are left alone.
pub fn dilate<const C: usize>(
    px: &mut [[u8; C]],
    covered: &[bool],
    w: usize,
    h: usize,
    keep: &[usize],
    empty: [u8; C],
) {
    let mut done = covered.to_vec();
    let mut queue: VecDeque<usize> = (0..w * h).filter(|&i| covered[i]).collect();
    if queue.is_empty() {
        for p in px.iter_mut() {
            for c in 0..C {
                if !keep.contains(&c) {
                    p[c] = empty[c];
                }
            }
        }
        return;
    }
    while let Some(i) = queue.pop_front() {
        let (x, y) = (i % w, i / w);
        let mut nb = [usize::MAX; 4];
        if x > 0 {
            nb[0] = i - 1;
        }
        if x + 1 < w {
            nb[1] = i + 1;
        }
        if y > 0 {
            nb[2] = i - w;
        }
        if y + 1 < h {
            nb[3] = i + w;
        }
        for j in nb {
            if j != usize::MAX && !done[j] {
                done[j] = true;
                let src = px[i];
                for c in 0..C {
                    if !keep.contains(&c) {
                        px[j][c] = src[c];
                    }
                }
                queue.push_back(j);
            }
        }
    }
}

/// Copies a `fw x fw` frame into the atlas at frame index `f`.
fn blit(atlas: &mut [u8], atlas_w: usize, frame: &[[u8; 4]], fw: usize, cols: usize, f: usize) {
    let (cx, cy) = (f % cols, f / cols);
    for y in 0..fw {
        let row = (cy * fw + y) * atlas_w + cx * fw;
        for x in 0..fw {
            atlas[(row + x) * 4..(row + x) * 4 + 4].copy_from_slice(&frame[y * fw + x]);
        }
    }
}

/// Bakes one variant into atlases.
#[must_use]
pub fn bake_variant(opts: &SmokeBakeOptions, spec: &VariantSpec) -> VariantBake {
    let frames = simulate_frames(opts, spec);
    pack_variant(opts, spec.name, &frames)
}

/// Packs rendered frames into the three atlases and computes statistics.
#[must_use]
pub fn pack_variant(opts: &SmokeBakeOptions, name: &str, frames: &[FrameRender]) -> VariantBake {
    let cols = opts.frames[0] as usize;
    let rows = opts.frames[1] as usize;
    let fw = opts.frame_px as usize;
    let mw = opts.mv_px as usize;
    let (aw, ah) = (cols * fw, rows * fw);
    let (mvw, mvh) = (cols * mw, rows * mw);
    let mut pos = vec![0_u8; aw * ah * 4];
    let mut neg = vec![0_u8; aw * ah * 4];
    let mut mv = vec![0_u8; mvw * mvh * 4];
    let mut row_cov = vec![0.0_f64; rows];
    let mut max_mv = 0.0_f32;
    let (mut mv_covered, mut mv_clip) = (0_u64, 0_u64);
    let (mut lit_covered, mut lit_clip) = (0_u64, 0_u64);
    let neutral = to_u8(0.5);
    for (f, fr) in frames.iter().enumerate() {
        let n = fw * fw;
        let covered: Vec<bool> = fr.alpha.iter().map(|&a| a > 0.0).collect();
        let mut p: Vec<[u8; 4]> = (0..n)
            .map(|i| {
                [
                    to_u8(fr.light[0][i]),
                    to_u8(fr.light[1][i]),
                    to_u8(fr.light[2][i]),
                    to_u8(fr.alpha[i]),
                ]
            })
            .collect();
        let mut q: Vec<[u8; 4]> = (0..n)
            .map(|i| {
                [
                    to_u8(fr.light[3][i]),
                    to_u8(fr.light[4][i]),
                    to_u8(fr.light[5][i]),
                    255,
                ]
            })
            .collect();
        for (i, _) in covered.iter().enumerate().filter(|(_, c)| **c) {
            lit_covered += 1;
            if fr.light.iter().any(|l| l[i] >= 1.0) {
                lit_clip += 1;
            }
        }
        // A texel whose coverage rounds to 0 still counts as covered for the
        // colour (it carries the computed light), so dilation starts from it.
        dilate(
            &mut p,
            &covered,
            fw,
            fw,
            &[3],
            [neutral, neutral, neutral, 0],
        );
        dilate(
            &mut q,
            &covered,
            fw,
            fw,
            &[3],
            [neutral, neutral, neutral, 255],
        );
        blit(&mut pos, aw, &p, fw, cols, f);
        blit(&mut neg, aw, &q, fw, cols, f);
        row_cov[f / cols] += fr.alpha.iter().map(|&a| f64::from(a)).sum::<f64>() / n as f64;

        let last = f + 1 == frames.len();
        let mcov: Vec<bool> = fr
            .mv_alpha
            .iter()
            .map(|&a| a >= render::MIN_COVERAGE)
            .collect();
        let mut m: Vec<[u8; 4]> = fr
            .mv
            .iter()
            .zip(&mcov)
            .map(|(d, &c)| {
                if last || !c {
                    return [neutral, neutral, 0, 255];
                }
                mv_covered += 1;
                let big = d[0].abs().max(d[1].abs());
                max_mv = max_mv.max(big);
                if big > MV_RANGE {
                    mv_clip += 1;
                }
                let enc = |v: f32| to_u8(0.5 + v / (2.0 * MV_RANGE));
                [enc(d[0]), enc(d[1]), 0, 255]
            })
            .collect();
        if !last {
            dilate(&mut m, &mcov, mw, mw, &[2, 3], [neutral, neutral, 0, 255]);
        }
        blit(&mut mv, mvw, &m, mw, cols, f);
    }
    let ratio = |a: u64, b: u64| if b == 0 { 0.0 } else { a as f32 / b as f32 };
    VariantBake {
        name: name.to_owned(),
        atlas_px: [aw as u32, ah as u32],
        pos,
        neg,
        mv_atlas_px: [mvw as u32, mvh as u32],
        mv,
        stats: VariantStats {
            row_coverage: row_cov.iter().map(|&c| (c / cols as f64) as f32).collect(),
            max_mv,
            mv_clipped: ratio(mv_clip, mv_covered),
            light_clipped: ratio(lit_clip, lit_covered),
        },
    }
}

/// Bakes every variant.
///
/// # Errors
///
/// [`AssetError::Index`] when the options are out of range.
pub fn bake(opts: &SmokeBakeOptions) -> Result<SmokeBake, AssetError> {
    bake_with(opts, |_| {})
}

/// [`bake`], calling `progress` after each variant.
///
/// # Errors
///
/// [`AssetError::Index`] when the options are out of range.
pub fn bake_with(
    opts: &SmokeBakeOptions,
    mut progress: impl FnMut(&VariantBake),
) -> Result<SmokeBake, AssetError> {
    opts.check()?;
    let mut variants = Vec::with_capacity(VARIANTS.len());
    for spec in &VARIANTS {
        let v = bake_variant(opts, spec);
        progress(&v);
        variants.push(v);
    }
    Ok(SmokeBake {
        stamp: opts.stamp(),
        variants,
    })
}

/// Encodes a top-row-first RGBA8 image as a linear BC7 DDS with a full mip
/// chain (box-filtered).
///
/// # Errors
///
/// [`AssetError::Dds`] if the container cannot be built.
pub fn encode_dds(rgba: &[u8], width: u32, height: u32) -> Result<Vec<u8>, AssetError> {
    let alpha = !all_opaque(rgba);
    let mips = full_chain_len(width, height);
    let mut levels = Vec::with_capacity(mips as usize);
    let (mut w, mut h) = (width, height);
    let mut cur = rgba.to_vec();
    for level in 0..mips {
        levels.push(encode_level(Encoder::Bc7 { alpha }, &cur, w, h));
        if level + 1 < mips {
            let (nw, nh, next) = box_mip(&cur, w, h);
            (w, h, cur) = (nw, nh, next);
        }
    }
    Dds {
        format: StoredFormat::Bc7,
        srgb: false,
        width,
        height,
        faces: vec![levels],
    }
    .write()
}

/// The file names of a set, in write order (stamp last).
#[must_use]
pub fn set_files(stamp: &SmokeStamp) -> Vec<String> {
    let mut out = Vec::new();
    for v in &stamp.variants {
        out.push(format!("{v}.pos.dds"));
        out.push(format!("{v}.neg.dds"));
        out.push(format!("{v}.mv.dds"));
    }
    out.push(STAMP_FILE.to_owned());
    out
}

/// Encodes a bake into its files (name, bytes), in [`set_files`] order.
///
/// # Errors
///
/// DDS or JSON errors.
pub fn encode_set(bake: &SmokeBake) -> Result<Vec<(String, Vec<u8>)>, AssetError> {
    let mut out = Vec::new();
    for v in &bake.variants {
        let [aw, ah] = v.atlas_px;
        let [mw, mh] = v.mv_atlas_px;
        out.push((format!("{}.pos.dds", v.name), encode_dds(&v.pos, aw, ah)?));
        out.push((format!("{}.neg.dds", v.name), encode_dds(&v.neg, aw, ah)?));
        out.push((format!("{}.mv.dds", v.name), encode_dds(&v.mv, mw, mh)?));
    }
    let mut json = serde_json::to_vec_pretty(&bake.stamp)
        .map_err(|e| AssetError::Index(format!("smoke stamp: {e}")))?;
    json.push(b'\n');
    out.push((STAMP_FILE.to_owned(), json));
    Ok(out)
}

fn sibling(dir: &Path, suffix: &str) -> PathBuf {
    let name = dir
        .file_name()
        .map_or_else(|| SMOKE_DIR.into(), |n| n.to_string_lossy().into_owned());
    dir.with_file_name(format!(".{name}.{suffix}"))
}

/// Writes encoded files into `dir`: first into a temporary sibling folder,
/// which is then renamed into place (an older set is moved aside first and
/// removed after), so a reader never sees a half-written set.
///
/// # Errors
///
/// I/O errors.
pub fn write_set(files: &[(String, Vec<u8>)], dir: &Path) -> Result<(), AssetError> {
    let tmp = sibling(dir, "partial");
    let old = sibling(dir, "old");
    if let Some(parent) = dir.parent() {
        std::fs::create_dir_all(parent).map_err(|e| AssetError::io("create", parent, &e))?;
    }
    for stale in [&tmp, &old] {
        if stale.exists() {
            std::fs::remove_dir_all(stale).map_err(|e| AssetError::io("remove", stale, &e))?;
        }
    }
    std::fs::create_dir_all(&tmp).map_err(|e| AssetError::io("create", &tmp, &e))?;
    for (name, bytes) in files {
        let p = tmp.join(name);
        std::fs::write(&p, bytes).map_err(|e| AssetError::io("write", &p, &e))?;
    }
    if dir.exists() {
        std::fs::rename(dir, &old).map_err(|e| AssetError::io("rename", dir, &e))?;
    }
    if let Err(e) = std::fs::rename(&tmp, dir) {
        // Put the old set back so the frontend keeps a readable one.
        let _ = std::fs::rename(&old, dir);
        return Err(AssetError::io("rename", &tmp, &e));
    }
    if old.exists() {
        std::fs::remove_dir_all(&old).map_err(|e| AssetError::io("remove", &old, &e))?;
    }
    Ok(())
}

/// Reads `stamp.json` in `dir`, if it is there and parses.
#[must_use]
pub fn read_stamp(dir: &Path) -> Option<SmokeStamp> {
    let bytes = std::fs::read(dir.join(STAMP_FILE)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Whether `dir` holds a complete set baked with exactly these options by
/// this baker version.
#[must_use]
pub fn set_matches(dir: &Path, opts: &SmokeBakeOptions) -> bool {
    let want = opts.stamp();
    read_stamp(dir).is_some_and(|s| s == want)
        && set_files(&want).iter().all(|f| dir.join(f).is_file())
}

/// Why `assets build` should bake the set in `dir`, or `None` when it is
/// present, complete and from this baker version or newer.
#[must_use]
pub fn needs_bake(dir: &Path) -> Option<&'static str> {
    if !dir.is_dir() {
        return Some("missing");
    }
    let Some(stamp) = read_stamp(dir) else {
        return Some("no readable stamp");
    };
    if stamp.baker_version < SMOKE_BAKER_VERSION {
        return Some("older baker version");
    }
    if !set_files(&stamp).iter().all(|f| dir.join(f).is_file()) {
        return Some("incomplete");
    }
    None
}

/// Lights a lightmap pair for a preview: key light from upper-left-front
/// plus a little ambient, composited over mid-grey. Returns RGB8 (gamma
/// approximated by a square root).
#[must_use]
pub fn preview_lit(pos: &[u8], neg: &[u8], light_scale: f32) -> Vec<u8> {
    // Direction towards the light: left, up, front; weights are the squared
    // components (they sum to 1).
    let wts = [0.0_f32, 0.45, 0.25, 0.30, 0.0, 0.0]; // +X +Y +Z -X -Y -Z
    let ambient = 0.12;
    let key = 1.1;
    let mut out = Vec::with_capacity(pos.len() / 4 * 3);
    for (p, q) in pos.as_chunks::<4>().0.iter().zip(neg.as_chunks::<4>().0) {
        let ch = [p[0], p[1], p[2], q[0], q[1], q[2]].map(|v| f32::from(v) / 255.0 / light_scale);
        let mut l = 0.0;
        let mut avg = 0.0;
        for k in 0..6 {
            l += wts[k] * ch[k];
            avg += ch[k] / 6.0;
        }
        let c = key * l + ambient * avg;
        let a = f32::from(p[3]) / 255.0;
        let grey = 0.18;
        let v = c * a + grey * (1.0 - a);
        let g = to_u8(v.max(0.0).sqrt());
        out.extend_from_slice(&[g, g, g]);
    }
    out
}

/// Encodes an RGB8 image as PNG.
///
/// # Errors
///
/// [`AssetError::Png`] on encoder errors.
pub fn png_rgb(rgb: &[u8], width: u32, height: u32) -> Result<Vec<u8>, AssetError> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, width, height);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_color(png::ColorType::Rgb);
        enc.set_compression(png::Compression::Fast);
        let mut w = enc
            .write_header()
            .map_err(|e| AssetError::Png(e.to_string()))?;
        w.write_image_data(rgb)
            .map_err(|e| AssetError::Png(e.to_string()))?;
    }
    Ok(out)
}

/// Preview images of a variant: the whole lit atlas at half size, and a
/// strip of `strip` frames spread over the life at full size. Returns
/// `(name, png)` pairs.
///
/// # Errors
///
/// PNG errors.
pub fn previews(
    v: &VariantBake,
    opts: &SmokeBakeOptions,
    strip: usize,
) -> Result<Vec<(String, Vec<u8>)>, AssetError> {
    let [aw, ah] = v.atlas_px;
    let lit = preview_lit(&v.pos, &v.neg, LIGHT_SCALE);
    // Half-size atlas.
    let (hw, hh) = ((aw / 2).max(1) as usize, (ah / 2).max(1) as usize);
    let mut half = vec![0_u8; hw * hh * 3];
    for y in 0..hh {
        for x in 0..hw {
            for c in 0..3 {
                let s = |xx: usize, yy: usize| u32::from(lit[(yy * aw as usize + xx) * 3 + c]);
                let sum = s(2 * x, 2 * y)
                    + s(2 * x + 1, 2 * y)
                    + s(2 * x, 2 * y + 1)
                    + s(2 * x + 1, 2 * y + 1);
                half[(y * hw + x) * 3 + c] = ((sum + 2) / 4) as u8;
            }
        }
    }
    let fw = opts.frame_px as usize;
    let cols = opts.frames[0] as usize;
    let total = opts.frame_count();
    let strip = strip.clamp(1, total);
    let mut sw = vec![0_u8; strip * fw * fw * 3];
    for k in 0..strip {
        let f = if strip == 1 {
            0
        } else {
            k * (total - 1) / (strip - 1)
        };
        let (cx, cy) = (f % cols, f / cols);
        for y in 0..fw {
            for x in 0..fw {
                let src = ((cy * fw + y) * aw as usize + cx * fw + x) * 3;
                let dst = (y * strip * fw + k * fw + x) * 3;
                sw[dst..dst + 3].copy_from_slice(&lit[src..src + 3]);
            }
        }
    }
    // The six lights of the middle frame side by side (+X +Y +Z -X -Y -Z),
    // over black, with the same square-root gamma.
    let mid = total / 2;
    let (cx, cy) = (mid % cols, mid / cols);
    let mut ch = vec![0_u8; 6 * fw * fw * 3];
    for k in 0..6 {
        let (src_map, c) = if k < 3 { (&v.pos, k) } else { (&v.neg, k - 3) };
        for y in 0..fw {
            for x in 0..fw {
                let s = ((cy * fw + y) * aw as usize + cx * fw + x) * 4;
                let a = f32::from(v.pos[s + 3]) / 255.0;
                let val = f32::from(src_map[s + c]) / 255.0 * a;
                let g = to_u8(val.sqrt());
                let dst = (y * 6 * fw + k * fw + x) * 3;
                ch[dst..dst + 3].copy_from_slice(&[g, g, g]);
            }
        }
    }
    // Motion map preview: |d| as brightness, direction in red/green.
    let [mw, mh] = v.mv_atlas_px;
    let mut mvp = Vec::with_capacity((mw * mh * 3) as usize);
    for p in v.mv.as_chunks::<4>().0 {
        mvp.extend_from_slice(&[p[0], p[1], 128]);
    }
    Ok(vec![
        (
            format!("{}.atlas.png", v.name),
            png_rgb(&half, hw as u32, hh as u32)?,
        ),
        (
            format!("{}.strip.png", v.name),
            png_rgb(&sw, (strip * fw) as u32, fw as u32)?,
        ),
        (format!("{}.mv.png", v.name), png_rgb(&mvp, mw, mh)?),
        (
            format!("{}.channels.png", v.name),
            png_rgb(&ch, (6 * fw) as u32, fw as u32)?,
        ),
    ])
}
