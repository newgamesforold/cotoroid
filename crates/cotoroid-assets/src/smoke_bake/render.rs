// SPDX-License-Identifier: GPL-3.0-or-later

//! Renders one flipbook frame from a density volume: six axis-aligned
//! lightmaps, coverage and a motion map.
//!
//! The camera is orthographic and looks along -Z; the frame covers the whole
//! domain in X and Y (+X right, +Y up). Extinction is `sigma * density` per
//! domain unit. For each of the six lights the optical depth from every
//! voxel to the box's face on the light's side is a running sum along that
//! grid axis (half of the voxel's own cell included), and multiple scattering
//! is approximated by Wrenninge-style octaves,
//! `sum_k a^k exp(-b^k tau) / sum_k a^k`, so a thin, fully lit layer scatters
//! `albedo`. The view ray is integrated front to back at voxel spacing with
//! bilinear sampling in X and Y.

use rayon::prelude::*;

use super::num::exp_det;
use super::sim::at;

/// The six lights in channel order: `pos` R, G, B then `neg` R, G, B.
pub const LIGHTS: [&str; 6] = ["+X", "+Y", "+Z", "-X", "-Y", "-Z"];

/// A volume to render. Velocities are in domain units per unit time.
#[derive(Debug, Clone, Copy)]
pub struct Volume<'a> {
    /// Cells per side.
    pub n: usize,
    /// Density, `n^3` cells, index `(z * n + y) * n + x`.
    pub density: &'a [f32],
    /// Velocity X and Y components (Z is along the view and not stored).
    pub vel: [&'a [f32]; 2],
}

/// How the smoke scatters light.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shading {
    /// Extinction per unit of density per domain unit.
    pub sigma: f32,
    /// Single-scattering albedo.
    pub albedo: f32,
    /// Factor applied before storing (the stamp's `light_scale`).
    pub light_scale: f32,
    /// Multiple-scattering octave contribution factor `a`.
    pub ms_a: f32,
    /// Multiple-scattering octave extinction factor `b`.
    pub ms_b: f32,
    /// Number of octaves (1 = single scattering only).
    pub ms_octaves: u32,
}

/// Coverage below this is treated as empty (half of one 8-bit step).
pub const MIN_COVERAGE: f32 = 0.5 / 255.0;

/// One rendered frame.
#[derive(Debug, Clone)]
pub struct FrameRender {
    /// Lightmap pixels per side.
    pub px: usize,
    /// Per light (see [`LIGHTS`]): scattered light divided by coverage, times
    /// `light_scale`, clamped to [0, 1]; 0 where there is no coverage.
    /// Row-major, top row first.
    pub light: [Vec<f32>; 6],
    /// Coverage (alpha), top row first.
    pub alpha: Vec<f32>,
    /// Motion-map pixels per side.
    pub mv_px: usize,
    /// Displacement over one frame interval in frame widths, u right and v
    /// down (unclipped); zero where the block has no coverage.
    pub mv: Vec<[f32; 2]>,
    /// Mean coverage of each motion-map block.
    pub mv_alpha: Vec<f32>,
}

/// Optical depth from each voxel towards each light (in [`LIGHTS`] order).
fn optical_depths(n: usize, sigma: &[f32]) -> [Vec<f32>; 6] {
    let len = n * n * n;
    let nn = n * n;
    let h = 1.0 / n as f32;
    let mut px = vec![0.0_f32; len];
    let mut nx = vec![0.0_f32; len];
    let mut py = vec![0.0_f32; len];
    let mut ny = vec![0.0_f32; len];
    // X and Y run inside one z slab.
    px.par_chunks_mut(nn)
        .zip(nx.par_chunks_mut(nn))
        .zip(py.par_chunks_mut(nn).zip(ny.par_chunks_mut(nn)))
        .enumerate()
        .for_each(|(z, ((px, nx), (py, ny)))| {
            let s = &sigma[z * nn..(z + 1) * nn];
            for y in 0..n {
                let mut acc = 0.0;
                for x in (0..n).rev() {
                    let v = s[y * n + x];
                    px[y * n + x] = (acc + 0.5 * v) * h;
                    acc += v;
                }
                let mut acc = 0.0;
                for x in 0..n {
                    let v = s[y * n + x];
                    nx[y * n + x] = (acc + 0.5 * v) * h;
                    acc += v;
                }
            }
            for x in 0..n {
                let mut acc = 0.0;
                for y in (0..n).rev() {
                    let v = s[y * n + x];
                    py[y * n + x] = (acc + 0.5 * v) * h;
                    acc += v;
                }
                let mut acc = 0.0;
                for y in 0..n {
                    let v = s[y * n + x];
                    ny[y * n + x] = (acc + 0.5 * v) * h;
                    acc += v;
                }
            }
        });
    // Z runs across slabs: walk the slabs in order, each in parallel.
    let mut pz = vec![0.0_f32; len];
    let mut nz = vec![0.0_f32; len];
    let mut acc = vec![0.0_f32; nn];
    for z in (0..n).rev() {
        let s = &sigma[z * nn..(z + 1) * nn];
        pz[z * nn..(z + 1) * nn]
            .par_iter_mut()
            .zip(acc.par_iter_mut())
            .zip(s.par_iter())
            .for_each(|((o, a), v)| {
                *o = (*a + 0.5 * v) * h;
                *a += v;
            });
    }
    acc.iter_mut().for_each(|a| *a = 0.0);
    for z in 0..n {
        let s = &sigma[z * nn..(z + 1) * nn];
        nz[z * nn..(z + 1) * nn]
            .par_iter_mut()
            .zip(acc.par_iter_mut())
            .zip(s.par_iter())
            .for_each(|((o, a), v)| {
                *o = (*a + 0.5 * v) * h;
                *a += v;
            });
    }
    [px, py, pz, nx, ny, nz]
}

/// Per-voxel record: extinction, the six lights' arriving fraction, and the
/// X/Y velocity.
type Voxel = [f32; 9];

/// Renders one frame at `frame_px` (lightmaps) and `mv_px` (motion map, which
/// must divide `frame_px`). `frame_dt` is the time between frames.
///
/// # Panics
///
/// If `mv_px` is 0 or does not divide `frame_px`, or the volume's arrays are
/// not `n^3` long.
#[must_use]
pub fn render_frame(
    vol: &Volume<'_>,
    shading: &Shading,
    frame_px: usize,
    mv_px: usize,
    frame_dt: f32,
) -> FrameRender {
    let n = vol.n;
    let len = n * n * n;
    assert!(vol.density.len() == len && vol.vel[0].len() == len && vol.vel[1].len() == len);
    assert!(
        mv_px > 0 && frame_px.is_multiple_of(mv_px),
        "mv_px must divide frame_px"
    );
    let sigma: Vec<f32> = vol
        .density
        .par_iter()
        .map(|d| d.max(0.0) * shading.sigma)
        .collect();
    let taus = optical_depths(n, &sigma);
    // Octave weights.
    let octaves = shading.ms_octaves.max(1) as usize;
    let mut ak = Vec::with_capacity(octaves);
    let mut bk = Vec::with_capacity(octaves);
    let (mut a, mut b) = (1.0_f32, 1.0_f32);
    for _ in 0..octaves {
        ak.push(a);
        bk.push(b);
        a *= shading.ms_a;
        b *= shading.ms_b;
    }
    let norm: f32 = ak.iter().sum();
    let ms = |tau: f32| -> f32 {
        let mut s = 0.0;
        for k in 0..octaves {
            s += ak[k] * exp_det(-bk[k] * tau);
        }
        s / norm
    };
    let voxels: Vec<Voxel> = (0..len)
        .into_par_iter()
        .map(|i| {
            let s = sigma[i];
            if s <= 0.0 {
                return [0.0; 9];
            }
            [
                s,
                ms(taus[0][i]),
                ms(taus[1][i]),
                ms(taus[2][i]),
                ms(taus[3][i]),
                ms(taus[4][i]),
                ms(taus[5][i]),
                vol.vel[0][i],
                vol.vel[1][i],
            ]
        })
        .collect();
    drop(taus);
    // Occupied z range per column, to skip empty rays.
    let ranges: Vec<(usize, usize)> = (0..n * n)
        .into_par_iter()
        .map(|c| {
            let (x, y) = (c % n, c / n);
            let mut lo = usize::MAX;
            let mut hi = 0;
            for z in 0..n {
                if sigma[at(n, x, y, z)] > 0.0 {
                    lo = lo.min(z);
                    hi = z;
                }
            }
            (lo, hi)
        })
        .collect();
    let h = 1.0 / n as f32;
    let albedo = shading.albedo;
    let axis = |p: usize| -> (usize, usize, f32) {
        // Pixel centre in grid coordinates.
        let g = ((p as f32 + 0.5) / frame_px as f32 * n as f32 - 0.5).clamp(0.0, (n - 1) as f32);
        let i0 = (g.floor() as usize).min(n.saturating_sub(2));
        let i1 = (i0 + 1).min(n - 1);
        (i0, i1, g - i0 as f32)
    };
    // Per pixel: six scattered sums, alpha, and the alpha-weighted velocity.
    let pixels: Vec<[f32; 9]> = (0..frame_px * frame_px)
        .into_par_iter()
        .map(|pi| {
            let (pxx, pyy) = (pi % frame_px, pi / frame_px);
            let (x0, x1, fx) = axis(pxx);
            // Image rows run top-down; grid Y runs up.
            let (y0, y1, fy) = axis(frame_px - 1 - pyy);
            let cols = [y0 * n + x0, y0 * n + x1, y1 * n + x0, y1 * n + x1];
            let w = [
                (1.0 - fx) * (1.0 - fy),
                fx * (1.0 - fy),
                (1.0 - fx) * fy,
                fx * fy,
            ];
            let mut zlo = usize::MAX;
            let mut zhi = 0;
            for &c in &cols {
                let (l, hh) = ranges[c];
                if l != usize::MAX {
                    zlo = zlo.min(l);
                    zhi = zhi.max(hh);
                }
            }
            let mut out = [0.0_f32; 9];
            if zlo == usize::MAX {
                return out;
            }
            let mut t = 1.0_f32;
            // Front to back: the camera is on the +Z side.
            for z in (zlo..=zhi).rev() {
                let mut v = [0.0_f32; 9];
                for k in 0..4 {
                    let vox = &voxels[z * n * n + cols[k]];
                    for (vj, xj) in v.iter_mut().zip(vox) {
                        *vj += w[k] * xj;
                    }
                }
                if v[0] <= 0.0 {
                    continue;
                }
                let a = 1.0 - exp_det(-v[0] * h);
                let c = t * a;
                // The light values were weighted by sigma-free bilinear
                // weights; empty corners pull them down, so renormalise by
                // the weight of the occupied corners.
                let mut wo = 0.0;
                for k in 0..4 {
                    if voxels[z * n * n + cols[k]][0] > 0.0 {
                        wo += w[k];
                    }
                }
                let inv = if wo > 0.0 { 1.0 / wo } else { 0.0 };
                for j in 0..6 {
                    out[j] += c * albedo * v[1 + j] * inv;
                }
                out[7] += c * v[7] * inv;
                out[8] += c * v[8] * inv;
                t *= 1.0 - a;
                if t < 1e-5 {
                    t = 0.0;
                    break;
                }
            }
            out[6] = 1.0 - t;
            out
        })
        .collect();
    let mut light: [Vec<f32>; 6] = std::array::from_fn(|_| vec![0.0; frame_px * frame_px]);
    let mut alpha = vec![0.0; frame_px * frame_px];
    for (i, p) in pixels.iter().enumerate() {
        let al = p[6];
        if al < MIN_COVERAGE {
            continue;
        }
        alpha[i] = al;
        for j in 0..6 {
            light[j][i] = (p[j] / al * shading.light_scale).clamp(0.0, 1.0);
        }
    }
    // Motion map: alpha-weighted mean velocity over each block.
    let block = frame_px / mv_px;
    let mut mv = vec![[0.0_f32; 2]; mv_px * mv_px];
    let mut mv_alpha = vec![0.0_f32; mv_px * mv_px];
    for by in 0..mv_px {
        for bx in 0..mv_px {
            let mut s = [0.0_f32; 3];
            for yy in 0..block {
                for xx in 0..block {
                    let p = &pixels[(by * block + yy) * frame_px + bx * block + xx];
                    s[0] += p[6];
                    s[1] += p[7];
                    s[2] += p[8];
                }
            }
            let i = by * mv_px + bx;
            let mean = s[0] / (block * block) as f32;
            mv_alpha[i] = mean;
            if mean >= MIN_COVERAGE {
                // One frame is one domain unit wide; v runs down the image.
                mv[i] = [s[1] / s[0] * frame_dt, -(s[2] / s[0]) * frame_dt];
            }
        }
    }
    FrameRender {
        px: frame_px,
        light,
        alpha,
        mv_px,
        mv,
        mv_alpha,
    }
}
