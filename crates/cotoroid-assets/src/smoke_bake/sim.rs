// SPDX-License-Identifier: GPL-3.0-or-later

//! A small 3D stable-fluids smoke solver on a cubic, collocated grid.
//!
//! The domain is the unit cube; cell `i` has its centre at `(i + 0.5) / n`.
//! Velocities are in domain units per unit time. Each step:
//!
//! 1. buoyancy (`buoyancy * heat - weight * density`, along +Y) and vorticity
//!    confinement;
//! 2. pressure projection by red-black SOR towards a *target divergence*
//!    `expansion * heat`, so hot smoke expands (the puff grows), with open
//!    boundaries (pressure 0 outside the box);
//! 3. part of the smoke's mean velocity is removed (the box follows the puff,
//!    which keeps it in frame without changing how it rolls);
//! 4. MacCormack advection of velocity, density and heat (semi-Lagrangian with
//!    trilinear sampling, error-corrected and clamped to the source cell's
//!    range);
//! 5. dilution by the expansion, decay, and a sponge that clears the border.
//!
//! **Determinism.** Every cell's new value is a pure function of the previous
//! arrays, so the parallel loops give the same bits on any thread count. The
//! SOR passes update one colour at a time and read only the other colour, so
//! each pass is order-independent too. The one reduction (the mean velocity)
//! sums per-slice partials in slice order.

use std::sync::atomic::{AtomicU32, Ordering};

use rayon::prelude::*;

use super::num::{exp_det, fbm, mix64, smoothstep};

/// Solver parameters (all in domain units and unit time).
#[derive(Debug, Clone, PartialEq)]
pub struct SimParams {
    /// Cells per side.
    pub n: usize,
    /// Time step of one sub-step.
    pub dt: f32,
    /// Upward acceleration per unit of heat.
    pub buoyancy: f32,
    /// Downward acceleration per unit of density.
    pub weight: f32,
    /// Vorticity-confinement strength (Fedkiw's epsilon, scaled by the cell
    /// size).
    pub vorticity: f32,
    /// Target divergence per unit of heat (how fast hot smoke expands).
    pub expansion: f32,
    /// How much of the expansion thins the density (0 = none, 1 = all;
    /// heat always thins fully).
    pub dilution: f32,
    /// Heat decay rate per unit time.
    pub heat_decay: f32,
    /// Density decay rate per unit time over the whole life.
    pub density_decay: f32,
    /// Extra density decay rate reached at the end of the life (ramped in
    /// from `late_start`).
    pub late_decay: f32,
    /// Life fraction where the extra decay starts.
    pub late_start: f32,
    /// Fraction of the smoke's mean velocity removed each step (0 = fixed
    /// box, 1 = the box follows the puff).
    pub follow: f32,
    /// Red-black SOR iterations per projection.
    pub sor_iters: usize,
    /// SOR over-relaxation factor.
    pub sor_omega: f32,
    /// Velocity smoothing per sub-step (0 = none, 1 = replace by the
    /// neighbours' mean).
    pub smooth: f32,
}

/// The initial puff.
#[derive(Debug, Clone, PartialEq)]
pub struct PuffShape {
    /// Centre in domain units.
    pub center: [f32; 3],
    /// Radius in domain units.
    pub radius: f32,
    /// How much noise bends the outline (fraction of the radius).
    pub lumpiness: f32,
    /// Feature size of the outline noise (domain units).
    pub lump_scale: f32,
    /// Amplitude of the initial turbulent velocity.
    pub swirl: f32,
    /// Feature size of the initial turbulence (domain units).
    pub swirl_scale: f32,
    /// Heat per unit of density at birth.
    pub heat: f32,
    /// Balls around the core that make up the outline.
    pub blobs: u32,
}

/// The fields of a running simulation.
#[derive(Debug)]
pub struct Sim {
    /// Parameters.
    pub params: SimParams,
    /// Velocity components X, Y, Z.
    pub vel: [Vec<f32>; 3],
    /// Smoke density (0 = clear; the birth core is about 1).
    pub density: Vec<f32>,
    /// Heat (drives buoyancy and expansion).
    pub heat: Vec<f32>,
    /// Pressure of the last projection (warm start of the next).
    pressure: Vec<AtomicU32>,
    /// Border ramp per index along one axis (0 at the wall, 1 inside).
    ramp: Vec<f32>,
}

/// Linear index of cell `(x, y, z)`.
#[inline]
#[must_use]
pub fn at(n: usize, x: usize, y: usize, z: usize) -> usize {
    (z * n + y) * n + x
}

/// Trilinear sampling corners and weights.
struct Tri {
    i: [usize; 8],
    w: [f32; 8],
}

#[inline]
fn axis(n: usize, g: f32) -> (usize, usize, f32) {
    let max = (n - 1) as f32;
    let g = g.clamp(0.0, max);
    let i0 = (g.floor() as usize).min(n.saturating_sub(2));
    let i1 = (i0 + 1).min(n - 1);
    (i0, i1, g - i0 as f32)
}

#[inline]
fn tri(n: usize, p: [f32; 3]) -> Tri {
    let (x0, x1, fx) = axis(n, p[0]);
    let (y0, y1, fy) = axis(n, p[1]);
    let (z0, z1, fz) = axis(n, p[2]);
    let (gx, gy, gz) = (1.0 - fx, 1.0 - fy, 1.0 - fz);
    Tri {
        i: [
            at(n, x0, y0, z0),
            at(n, x1, y0, z0),
            at(n, x0, y1, z0),
            at(n, x1, y1, z0),
            at(n, x0, y0, z1),
            at(n, x1, y0, z1),
            at(n, x0, y1, z1),
            at(n, x1, y1, z1),
        ],
        w: [
            gx * gy * gz,
            fx * gy * gz,
            gx * fy * gz,
            fx * fy * gz,
            gx * gy * fz,
            fx * gy * fz,
            gx * fy * fz,
            fx * fy * fz,
        ],
    }
}

#[inline]
fn sample(f: &[f32], t: &Tri) -> f32 {
    let mut s = 0.0;
    for k in 0..8 {
        s += t.w[k] * f[t.i[k]];
    }
    s
}

#[inline]
fn min_max(f: &[f32], t: &Tri) -> (f32, f32) {
    let mut lo = f32::INFINITY;
    let mut hi = f32::NEG_INFINITY;
    for &i in &t.i {
        lo = lo.min(f[i]);
        hi = hi.max(f[i]);
    }
    (lo, hi)
}

/// Fills several arrays slab by slab (one z slice per task). `f(z, slabs)`
/// receives the z-th slice of every output.
pub(crate) fn par_fill<F>(n: usize, outs: &mut [Vec<f32>], f: F)
where
    F: Fn(usize, &mut [&mut [f32]]) + Sync,
{
    let nn = n * n;
    let mut iters: Vec<_> = outs.iter_mut().map(|o| o.chunks_mut(nn)).collect();
    let mut per_z: Vec<Vec<&mut [f32]>> = Vec::with_capacity(n);
    for _ in 0..n {
        per_z.push(
            iters
                .iter_mut()
                .map(|it| it.next().unwrap_or_default())
                .collect(),
        );
    }
    per_z
        .into_par_iter()
        .enumerate()
        .for_each(|(z, mut s)| f(z, &mut s));
}

/// Fills one array slab by slab: `f(z, y, x)` gives each cell.
pub(crate) fn par_map<F>(n: usize, out: &mut [f32], f: F)
where
    F: Fn(usize, usize, usize) -> f32 + Sync,
{
    out.par_chunks_mut(n * n).enumerate().for_each(|(z, slab)| {
        for y in 0..n {
            for x in 0..n {
                slab[y * n + x] = f(x, y, z);
            }
        }
    });
}

/// Advects `fields` through `vel` over `dt` (MacCormack, clamped). Returns
/// the new fields in the same order.
#[must_use]
pub fn advect(n: usize, vel: &[Vec<f32>; 3], fields: &[&[f32]], dt: f32) -> Vec<Vec<f32>> {
    let k = fields.len();
    let scale = dt * n as f32;
    let len = n * n * n;
    let trace = |x: usize, y: usize, z: usize, sign: f32| -> Tri {
        let c = at(n, x, y, z);
        tri(
            n,
            [
                x as f32 - sign * scale * vel[0][c],
                y as f32 - sign * scale * vel[1][c],
                z as f32 - sign * scale * vel[2][c],
            ],
        )
    };
    // Forward semi-Lagrangian step.
    let mut fwd = vec![vec![0.0_f32; len]; k];
    par_fill(n, &mut fwd, |z, outs| {
        for y in 0..n {
            for x in 0..n {
                let t = trace(x, y, z, 1.0);
                for (o, f) in outs.iter_mut().zip(fields) {
                    o[y * n + x] = sample(f, &t);
                }
            }
        }
    });
    // Backward step of the forward result, error correction and clamp.
    let mut out = vec![vec![0.0_f32; len]; k];
    let fwd_ref = &fwd;
    par_fill(n, &mut out, |z, outs| {
        for y in 0..n {
            for x in 0..n {
                let c = at(n, x, y, z);
                let tb = trace(x, y, z, -1.0);
                let tf = trace(x, y, z, 1.0);
                for (j, o) in outs.iter_mut().enumerate() {
                    let back = sample(&fwd_ref[j], &tb);
                    let (lo, hi) = min_max(fields[j], &tf);
                    let v = fwd_ref[j][c] + 0.5 * (fields[j][c] - back);
                    o[y * n + x] = v.clamp(lo, hi);
                }
            }
        }
    });
    out
}

impl Sim {
    /// An empty simulation.
    #[must_use]
    pub fn new(params: SimParams) -> Self {
        let n = params.n;
        let len = n * n * n;
        let hard = (n as f32 * 0.016).ceil().max(1.0);
        let fade = (n as f32 * 0.06).ceil().max(1.0);
        let ramp = (0..n)
            .map(|i| {
                let d = i.min(n - 1 - i) as f32;
                ((d + 1.0 - hard) / fade).clamp(0.0, 1.0)
            })
            .collect();
        Self {
            params,
            vel: [vec![0.0; len], vec![0.0; len], vec![0.0; len]],
            density: vec![0.0; len],
            heat: vec![0.0; len],
            pressure: (0..len).map(|_| AtomicU32::new(0)).collect(),
            ramp,
        }
    }

    /// Cells per side.
    #[must_use]
    pub fn n(&self) -> usize {
        self.params.n
    }

    /// Seeds the puff: a lumpy ball of density and heat and a turbulent
    /// velocity field around it.
    pub fn seed_puff(&mut self, shape: &PuffShape, seed: u64) {
        let n = self.n();
        let inv = 1.0 / n as f32;
        let s_lump = mix64(seed ^ 0x6C75_6D70);
        let s_var = mix64(seed ^ 0x7661_7269);
        let s_vel = [
            mix64(seed ^ 0x7665_6C78),
            mix64(seed ^ 0x7665_6C79),
            mix64(seed ^ 0x7665_6C7A),
        ];
        let world = |x: usize, y: usize, z: usize| {
            [
                (x as f32 + 0.5) * inv,
                (y as f32 + 0.5) * inv,
                (z as f32 + 0.5) * inv,
            ]
        };
        let ball = |p: [f32; 3]| {
            let d = [
                p[0] - shape.center[0],
                p[1] - shape.center[1],
                p[2] - shape.center[2],
            ];
            (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
        };
        let ls = 1.0 / shape.lump_scale;
        // The body is a union of overlapping balls (a cauliflower outline),
        // each edge bent by noise.
        let rnd = |i: u64, k: u64| (mix64(seed ^ mix64(i * 8 + k)) >> 40) as f32 / 16_777_216.0;
        let mut blobs: Vec<([f32; 3], f32)> = vec![(shape.center, shape.radius * 0.62)];
        for b in 0..u64::from(shape.blobs) {
            let mut dir = [
                rnd(b, 0) * 2.0 - 1.0,
                rnd(b, 1) * 2.0 - 1.0,
                rnd(b, 2) * 2.0 - 1.0,
            ];
            let l = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2])
                .sqrt()
                .max(1e-3);
            dir = [dir[0] / l, dir[1] / l, dir[2] / l];
            let rb = shape.radius * (0.32 + 0.26 * rnd(b, 4));
            let off = (shape.radius - rb) * (0.55 + 0.45 * rnd(b, 3));
            blobs.push((
                [
                    shape.center[0] + dir[0] * off,
                    shape.center[1] + dir[1] * off,
                    shape.center[2] + dir[2] * off,
                ],
                rb,
            ));
        }
        let mut density = std::mem::take(&mut self.density);
        par_map(n, &mut density, |x, y, z| {
            let p = world(x, y, z);
            let q = [p[0] * ls, p[1] * ls, p[2] * ls];
            let bend = 1.0 + shape.lumpiness * fbm(s_lump, q, 3);
            let mut edge = 0.0_f32;
            for (c, rb) in &blobs {
                let d = [p[0] - c[0], p[1] - c[1], p[2] - c[2]];
                let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                edge = edge.max(smoothstep(1.0, 0.7, l / (rb * bend).max(1e-4)));
            }
            let var = 0.8 + 0.2 * fbm(s_var, [q[0] * 2.0, q[1] * 2.0, q[2] * 2.0], 2);
            edge * var
        });
        self.density = density;
        let heat: Vec<f32> = self.density.iter().map(|d| d * shape.heat).collect();
        self.heat = heat;
        let ss = 1.0 / shape.swirl_scale;
        let mut vel = std::mem::take(&mut self.vel);
        for (c, v) in vel.iter_mut().enumerate() {
            par_map(n, v, |x, y, z| {
                let p = world(x, y, z);
                let near = smoothstep(2.0, 1.0, ball(p) / shape.radius);
                near * shape.swirl * fbm(s_vel[c], [p[0] * ss, p[1] * ss, p[2] * ss], 3)
            });
        }
        self.vel = vel;
    }

    /// One sub-step at life fraction `life` (0 at birth, 1 at the end).
    pub fn step(&mut self, life: f32) {
        self.add_forces();
        self.confine_vorticity();
        self.smooth_velocity();
        self.project();
        self.follow();
        let n = self.n();
        let dt = self.params.dt;
        let mut adv = advect(
            n,
            &self.vel,
            &[
                &self.vel[0],
                &self.vel[1],
                &self.vel[2],
                &self.density,
                &self.heat,
            ],
            dt,
        )
        .into_iter();
        for vel in &mut self.vel {
            *vel = adv.next().unwrap_or_default();
        }
        self.density = adv.next().unwrap_or_default();
        self.heat = adv.next().unwrap_or_default();
        self.dissipate(life);
    }

    /// Pulls each velocity towards the mean of its six neighbours by `smooth`
    /// (a little viscosity that damps the grid-scale checkerboard a
    /// collocated grid's projection cannot see).
    fn smooth_velocity(&mut self) {
        let k = self.params.smooth;
        if k <= 0.0 {
            return;
        }
        let n = self.n();
        let lo = |i: usize| i.saturating_sub(1);
        let hi = |i: usize| (i + 1).min(n - 1);
        let src = std::mem::take(&mut self.vel);
        let mut out: Vec<Vec<f32>> = (0..3).map(|_| vec![0.0; n * n * n]).collect();
        par_fill(n, &mut out, |z, outs| {
            for y in 0..n {
                for x in 0..n {
                    let i = y * n + x;
                    for (c, o) in outs.iter_mut().enumerate() {
                        let f = &src[c];
                        let s = f[at(n, lo(x), y, z)]
                            + f[at(n, hi(x), y, z)]
                            + f[at(n, x, lo(y), z)]
                            + f[at(n, x, hi(y), z)]
                            + f[at(n, x, y, lo(z))]
                            + f[at(n, x, y, hi(z))];
                        let v = f[at(n, x, y, z)];
                        o[i] = v + k * (s / 6.0 - v);
                    }
                }
            }
        });
        let mut it = out.into_iter();
        for vel in &mut self.vel {
            *vel = it.next().unwrap_or_default();
        }
    }

    fn add_forces(&mut self) {
        let p = &self.params;
        let (dt, b, w) = (p.dt, p.buoyancy, p.weight);
        let (d, h) = (&self.density, &self.heat);
        self.vel[1]
            .par_iter_mut()
            .zip(d.par_iter().zip(h.par_iter()))
            .for_each(|(v, (d, h))| *v += dt * (b * h - w * d));
    }

    fn confine_vorticity(&mut self) {
        let n = self.n();
        let eps = self.params.vorticity;
        if eps <= 0.0 {
            return;
        }
        let half = 0.5 * n as f32;
        let len = n * n * n;
        let vel = &self.vel;
        let lo = |i: usize| i.saturating_sub(1);
        let hi = |i: usize| (i + 1).min(n - 1);
        // Pass 1: the curl and its magnitude.
        let mut w = vec![vec![0.0_f32; len]; 4];
        par_fill(n, &mut w, |z, outs| {
            for y in 0..n {
                for x in 0..n {
                    let ddx = |f: &[f32]| (f[at(n, hi(x), y, z)] - f[at(n, lo(x), y, z)]) * half;
                    let ddy = |f: &[f32]| (f[at(n, x, hi(y), z)] - f[at(n, x, lo(y), z)]) * half;
                    let ddz = |f: &[f32]| (f[at(n, x, y, hi(z))] - f[at(n, x, y, lo(z))]) * half;
                    let wx = ddy(&vel[2]) - ddz(&vel[1]);
                    let wy = ddz(&vel[0]) - ddx(&vel[2]);
                    let wz = ddx(&vel[1]) - ddy(&vel[0]);
                    let i = y * n + x;
                    outs[0][i] = wx;
                    outs[1][i] = wy;
                    outs[2][i] = wz;
                    outs[3][i] = (wx * wx + wy * wy + wz * wz).sqrt();
                }
            }
        });
        // Pass 2: f = eps * h * (N x w), N the normalised gradient of |w|.
        let scale = eps / n as f32 * self.params.dt;
        let w = &w;
        let mut out: Vec<Vec<f32>> = Vec::from(std::mem::take(&mut self.vel));
        par_fill(n, &mut out, |z, outs| {
            for y in 0..n {
                for x in 0..n {
                    let m = &w[3];
                    let gx = (m[at(n, hi(x), y, z)] - m[at(n, lo(x), y, z)]) * half;
                    let gy = (m[at(n, x, hi(y), z)] - m[at(n, x, lo(y), z)]) * half;
                    let gz = (m[at(n, x, y, hi(z))] - m[at(n, x, y, lo(z))]) * half;
                    let len = (gx * gx + gy * gy + gz * gz).sqrt() + 1e-5;
                    let (nx, ny, nz) = (gx / len, gy / len, gz / len);
                    let c = at(n, x, y, z);
                    let (wx, wy, wz) = (w[0][c], w[1][c], w[2][c]);
                    let i = y * n + x;
                    outs[0][i] += scale * (ny * wz - nz * wy);
                    outs[1][i] += scale * (nz * wx - nx * wz);
                    outs[2][i] += scale * (nx * wy - ny * wx);
                }
            }
        });
        let mut it = out.into_iter();
        for vel in &mut self.vel {
            *vel = it.next().unwrap_or_default();
        }
    }

    /// Makes the velocity's divergence `expansion * heat` (open boundaries).
    fn project(&mut self) {
        let n = self.n();
        let len = n * n * n;
        let half = 0.5 * n as f32;
        let h2 = 1.0 / (n as f32 * n as f32);
        let expansion = self.params.expansion;
        let vel = &self.vel;
        let heat = &self.heat;
        // Velocity outside the box equals the boundary cell's (zero gradient).
        let lo = |i: usize| i.saturating_sub(1);
        let hi = |i: usize| (i + 1).min(n - 1);
        let mut rhs = vec![0.0_f32; len];
        par_map(n, &mut rhs, |x, y, z| {
            let div = (vel[0][at(n, hi(x), y, z)] - vel[0][at(n, lo(x), y, z)]
                + vel[1][at(n, x, hi(y), z)]
                - vel[1][at(n, x, lo(y), z)]
                + vel[2][at(n, x, y, hi(z))]
                - vel[2][at(n, x, y, lo(z))])
                * half;
            (div - expansion * heat[at(n, x, y, z)]) * h2
        });
        let p = &self.pressure;
        let omega = self.params.sor_omega;
        let load = |i: usize| f32::from_bits(p[i].load(Ordering::Relaxed));
        for _ in 0..self.params.sor_iters {
            for colour in 0..2 {
                (0..n).into_par_iter().for_each(|z| {
                    for y in 0..n {
                        let start = (colour + y + z) % 2;
                        for x in (start..n).step_by(2) {
                            let mut s = 0.0;
                            if x > 0 {
                                s += load(at(n, x - 1, y, z));
                            }
                            if x + 1 < n {
                                s += load(at(n, x + 1, y, z));
                            }
                            if y > 0 {
                                s += load(at(n, x, y - 1, z));
                            }
                            if y + 1 < n {
                                s += load(at(n, x, y + 1, z));
                            }
                            if z > 0 {
                                s += load(at(n, x, y, z - 1));
                            }
                            if z + 1 < n {
                                s += load(at(n, x, y, z + 1));
                            }
                            let c = at(n, x, y, z);
                            let gs = (s - rhs[c]) / 6.0;
                            let old = load(c);
                            let new = old + omega * (gs - old);
                            p[c].store(new.to_bits(), Ordering::Relaxed);
                        }
                    }
                });
            }
        }
        let pv: Vec<f32> = (0..len).map(load).collect();
        // Pressure outside the box is 0.
        let pat = |x: isize, y: isize, z: isize| -> f32 {
            let m = n as isize;
            if x < 0 || y < 0 || z < 0 || x >= m || y >= m || z >= m {
                0.0
            } else {
                pv[at(n, x as usize, y as usize, z as usize)]
            }
        };
        let mut out: Vec<Vec<f32>> = Vec::from(std::mem::take(&mut self.vel));
        par_fill(n, &mut out, |z, outs| {
            let zi = z as isize;
            for y in 0..n {
                let yi = y as isize;
                for x in 0..n {
                    let xi = x as isize;
                    let i = y * n + x;
                    outs[0][i] -= (pat(xi + 1, yi, zi) - pat(xi - 1, yi, zi)) * half;
                    outs[1][i] -= (pat(xi, yi + 1, zi) - pat(xi, yi - 1, zi)) * half;
                    outs[2][i] -= (pat(xi, yi, zi + 1) - pat(xi, yi, zi - 1)) * half;
                }
            }
        });
        let mut it = out.into_iter();
        for vel in &mut self.vel {
            *vel = it.next().unwrap_or_default();
        }
    }

    /// The density-weighted mean velocity of the smoke (summed per slice, then
    /// in slice order).
    #[must_use]
    pub fn mean_velocity(&self) -> [f32; 3] {
        let n = self.n();
        let nn = n * n;
        let partial: Vec<[f64; 4]> = (0..n)
            .into_par_iter()
            .map(|z| {
                let mut s = [0.0_f64; 4];
                for i in z * nn..(z + 1) * nn {
                    let d = f64::from(self.density[i]);
                    s[0] += d;
                    s[1] += d * f64::from(self.vel[0][i]);
                    s[2] += d * f64::from(self.vel[1][i]);
                    s[3] += d * f64::from(self.vel[2][i]);
                }
                s
            })
            .collect();
        let mut s = [0.0_f64; 4];
        for p in &partial {
            for k in 0..4 {
                s[k] += p[k];
            }
        }
        if s[0] <= 1e-12 {
            return [0.0; 3];
        }
        [
            (s[1] / s[0]) as f32,
            (s[2] / s[0]) as f32,
            (s[3] / s[0]) as f32,
        ]
    }

    fn follow(&mut self) {
        let f = self.params.follow;
        if f <= 0.0 {
            return;
        }
        let m = self.mean_velocity();
        for (c, v) in self.vel.iter_mut().enumerate() {
            let shift = f * m[c];
            v.par_iter_mut().for_each(|x| *x -= shift);
        }
    }

    fn dissipate(&mut self, life: f32) {
        let n = self.n();
        let p = &self.params;
        let dt = p.dt;
        let rate = p.density_decay + p.late_decay * smoothstep(p.late_start, 1.0, life);
        let d_decay = exp_det(-rate * dt);
        let h_decay = exp_det(-p.heat_decay * dt);
        let expansion = p.expansion;
        let dilution = p.dilution;
        let ramp = &self.ramp;
        let mut out = vec![
            std::mem::take(&mut self.density),
            std::mem::take(&mut self.heat),
        ];
        par_fill(n, &mut out, |z, outs| {
            for y in 0..n {
                for x in 0..n {
                    let i = y * n + x;
                    let r = ramp[x] * ramp[y] * ramp[z];
                    let h = outs[1][i].max(0.0);
                    let dil = 1.0 / (1.0 + dt * expansion * h);
                    let d_dil = 1.0 / (1.0 + dt * expansion * h * dilution);
                    outs[0][i] = (outs[0][i] * d_dil * d_decay * r).max(0.0);
                    outs[1][i] = h * dil * h_decay * r;
                }
            }
        });
        let mut it = out.into_iter();
        self.density = it.next().unwrap_or_default();
        self.heat = it.next().unwrap_or_default();
    }
}
