// SPDX-License-Identifier: GPL-3.0-or-later
//
// Rust port for Cotoroid of the Bink decoder in FFmpeg (libavformat/bink.c,
// libavcodec/bink.c, binkdsp.c, binkdata.h, binkaudio.c and the transforms they
// use), commit ea624d1, LGPL-2.1-or-later. Cross-checked against
// the xoreos port (src/video/bink.cpp, src/common/{fft,rdft,dct}.cpp, commit
// 6774724d5c05e09ce0d01e00b8b62f956ddcb74b, GPL-3.0-or-later), which is itself
// based on FFmpeg:
//
// xoreos - A reimplementation of BioWare's Aurora engine
// xoreos is the legal property of its developers, whose names can be found in
// the AUTHORS file distributed with the xoreos source distribution. xoreos is
// free software released under the GNU General Public License, version 3 or
// (at your option) any later version.
//
// Based on the Bink implementation in FFmpeg (<https://ffmpeg.org/>), which is
// released under the terms of version 2.1 or later of the GNU Lesser General
// Public License. The original copyright notes in the FFmpeg files
// libavformat/bink.c, libavcodec/bink.c, libavcodec/binkdata.h,
// libavcodec/binkdsp.c, libavcodec/binkdsp.h, libavcodec/binkaudio.c,
// libavcodec/fft_template.c, libavcodec/rdft.c and libavcodec/dct.c read:
//
//   Bink demuxer
//   Copyright (c) 2008-2010 Peter Ross (pross@xvid.org)
//   Copyright (c) 2009 Daniel Verkamp (daniel@drv.nu)
//
//   Bink video decoder
//   Copyright (c) 2009 Konstantin Shishkov
//   Copyright (C) 2011 Peter Ross <pross@xvid.org>
//
//   Bink DSP routines
//   Copyright (c) 2009 Konstantin Shishkov
//
//   Bink Audio decoder
//   Copyright (c) 2007-2011 Peter Ross (pross@xvid.org)
//   Copyright (c) 2009 Daniel Verkamp (daniel@drv.nu)
//
//   FFT/IFFT transforms
//   Copyright (c) 2008 Loren Merritt
//   Copyright (c) 2002 Fabrice Bellard
//   Partly based on libdjbfft by D. J. Bernstein
//
//   (I)RDFT transforms
//   Copyright (c) 2009 Alex Converse <alex dot converse at gmail dot com>
//
//   (I)DCT Transforms
//   Copyright (c) 2009 Peter Ross <pross@xvid.org>
//   Copyright (c) 2010 Alex Converse <alex.converse@gmail.com>
//   Copyright (c) 2010 Vitor Sessak
//
//   FFmpeg is free software; you can redistribute it and/or modify it under
//   the terms of the GNU Lesser General Public License as published by the
//   Free Software Foundation; either version 2.1 of the License, or (at your
//   option) any later version. FFmpeg is distributed in the hope that it will
//   be useful, but WITHOUT ANY WARRANTY; without even the implied warranty of
//   MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.
//

//! Split-radix FFT and the complex-to-real DFT, ported from xoreos
//! `src/common/{fft,rdft}.cpp` (FFmpeg `fft_template.c`, `rdft.c`).
//!
//! Complex data is stored as interleaved `f32` pairs, as the C code does for
//! the real-transform packing. The twiddle tables are computed here in double
//! precision instead of being the six-digit constants xoreos ships.
//!
//! Float policy (ADR-0006): this is file decoding for presentation, not
//! simulation state, so the libm calls are allowed here.
#![allow(clippy::disallowed_methods)]

use std::f64::consts::PI;

/// `cos(2 pi i / 2^bits)` for the first half period, mirrored as FFmpeg's
/// `ff_cos_tabs` are: `2^(bits-1)` entries.
pub(crate) fn cos_table(bits: u32) -> Vec<f32> {
    let m = 1usize << bits;
    let freq = 2.0 * PI / m as f64;
    let mut tab = vec![0f32; m / 2];
    for (i, t) in tab.iter_mut().enumerate().take(m / 4) {
        *t = (i as f64 * freq).cos() as f32;
    }
    // tab[m / 4] stays exactly 0 (cos of a quarter turn).
    for i in 1..(m / 4) {
        tab[m / 2 - i] = tab[i];
    }
    tab
}

fn split_radix_permutation(i: i64, n: i64, inverse: bool) -> i64 {
    if n <= 2 {
        return i & 1;
    }
    let m = n >> 1;
    if i & m == 0 {
        return split_radix_permutation(i, m, inverse) * 2;
    }
    let m = m >> 1;
    if inverse == (i & m == 0) {
        split_radix_permutation(i, m, inverse) * 4 + 1
    } else {
        split_radix_permutation(i, m, inverse) * 4 - 1
    }
}

/// A complex FFT of `2^bits` points over interleaved `f32` data.
#[derive(Debug)]
pub(crate) struct Fft {
    bits: u32,
    rev: Vec<u16>,
    tmp: Vec<f32>,
    /// `cos_table(t)` for `t` in `4..=bits` (empty below 4).
    cos: Vec<Vec<f32>>,
}

impl Fft {
    pub(crate) fn new(bits: u32, inverse: bool) -> Self {
        debug_assert!((2..=16).contains(&bits));
        let n = 1usize << bits;
        let mut rev = vec![0u16; n];
        for i in 0..n {
            let k =
                ((-split_radix_permutation(i as i64, n as i64, inverse)) & (n as i64 - 1)) as usize;
            rev[k] = i as u16;
        }
        let cos = (0..=bits.max(4))
            .map(|t| if t >= 4 { cos_table(t) } else { Vec::new() })
            .collect();
        Self {
            bits,
            rev,
            tmp: vec![0.0; n * 2],
            cos,
        }
    }

    pub(crate) fn permute(&mut self, z: &mut [f32]) {
        let np = 1usize << self.bits;
        for j in 0..np {
            let d = self.rev[j] as usize;
            self.tmp[2 * d] = z[2 * j];
            self.tmp[2 * d + 1] = z[2 * j + 1];
        }
        z[..2 * np].copy_from_slice(&self.tmp[..2 * np]);
    }

    pub(crate) fn calc(&self, z: &mut [f32]) {
        self.fft(&mut z[..2usize << self.bits], self.bits);
    }

    fn fft(&self, z: &mut [f32], t: u32) {
        match t {
            2 => fft4(z),
            3 => fft8(z),
            4 => self.fft16(z),
            _ => {
                let n = 1usize << t;
                let n2 = n / 2;
                let n4 = n / 4;
                self.fft(&mut z[..2 * n2], t - 1);
                self.fft(&mut z[2 * n2..2 * (n2 + n4)], t - 2);
                self.fft(&mut z[2 * (n2 + n4)..2 * n], t - 2);
                pass(z, &self.cos[t as usize], n4 / 2);
            }
        }
    }

    fn fft16(&self, z: &mut [f32]) {
        fft8(&mut z[..16]);
        fft4(&mut z[16..24]);
        fft4(&mut z[24..32]);
        let c = &self.cos[4];
        let sqrthalf = std::f32::consts::FRAC_1_SQRT_2;
        transform_zero(z, 0, 4, 8, 12);
        transform(z, 2, 6, 10, 14, sqrthalf, sqrthalf);
        transform(z, 1, 5, 9, 13, c[1], c[3]);
        transform(z, 3, 7, 11, 15, c[3], c[1]);
    }
}

#[inline]
fn butterflies(z: &mut [f32], i0: usize, i1: usize, i2: usize, i3: usize, t: [f32; 4]) {
    // t = [t1, t2, t5, t6]
    let [t1, t2, mut t5, mut t6] = t;
    let t3 = t5 - t1;
    t5 += t1;
    let (a0r, a0i, a1r, a1i) = (z[2 * i0], z[2 * i0 + 1], z[2 * i1], z[2 * i1 + 1]);
    z[2 * i2] = a0r - t5;
    z[2 * i0] = a0r + t5;
    z[2 * i3 + 1] = a1i - t3;
    z[2 * i1 + 1] = a1i + t3;
    let t4 = t2 - t6;
    t6 += t2;
    z[2 * i3] = a1r - t4;
    z[2 * i1] = a1r + t4;
    z[2 * i2 + 1] = a0i - t6;
    z[2 * i0 + 1] = a0i + t6;
}

#[inline]
fn transform(z: &mut [f32], i0: usize, i1: usize, i2: usize, i3: usize, wre: f32, wim: f32) {
    let (a2r, a2i, a3r, a3i) = (z[2 * i2], z[2 * i2 + 1], z[2 * i3], z[2 * i3 + 1]);
    let t1 = a2r * wre + a2i * wim;
    let t2 = a2i * wre - a2r * wim;
    let t5 = a3r * wre - a3i * wim;
    let t6 = a3i * wre + a3r * wim;
    butterflies(z, i0, i1, i2, i3, [t1, t2, t5, t6]);
}

#[inline]
fn transform_zero(z: &mut [f32], i0: usize, i1: usize, i2: usize, i3: usize) {
    let t = [z[2 * i2], z[2 * i2 + 1], z[2 * i3], z[2 * i3 + 1]];
    butterflies(z, i0, i1, i2, i3, t);
}

/// `z[0..8n-1]` (complex), `w[1..2n-1]`.
fn pass(z: &mut [f32], wre: &[f32], n: usize) {
    let o1 = 2 * n;
    let o2 = 4 * n;
    let o3 = 6 * n;
    let mut zi = 0usize;
    let mut wre_i = 0usize;
    let mut wim_i = o1;
    let mut left = n - 1;
    transform_zero(z, zi, zi + o1, zi + o2, zi + o3);
    transform(
        z,
        zi + 1,
        zi + o1 + 1,
        zi + o2 + 1,
        zi + o3 + 1,
        wre[wre_i + 1],
        wre[wim_i - 1],
    );
    loop {
        zi += 2;
        wre_i += 2;
        wim_i -= 2;
        transform(z, zi, zi + o1, zi + o2, zi + o3, wre[wre_i], wre[wim_i]);
        transform(
            z,
            zi + 1,
            zi + o1 + 1,
            zi + o2 + 1,
            zi + o3 + 1,
            wre[wre_i + 1],
            wre[wim_i - 1],
        );
        left -= 1;
        if left == 0 {
            break;
        }
    }
}

fn fft4(z: &mut [f32]) {
    // Complex element k is z[2k] (re), z[2k + 1] (im).
    let (z0r, z1r, z2r, z3r) = (z[0], z[2], z[4], z[6]);
    let (z0i, z1i, z2i, z3i) = (z[1], z[3], z[5], z[7]);
    let t3 = z0r - z1r;
    let t1 = z0r + z1r;
    let t8 = z3r - z2r;
    let t6 = z3r + z2r;
    z[4] = t1 - t6;
    z[0] = t1 + t6;
    let t4 = z0i - z1i;
    let t2 = z0i + z1i;
    let t7 = z2i - z3i;
    let t5 = z2i + z3i;
    z[7] = t4 - t8;
    z[3] = t4 + t8;
    z[6] = t3 - t7;
    z[2] = t3 + t7;
    z[5] = t2 - t5;
    z[1] = t2 + t5;
}

fn fft8(z: &mut [f32]) {
    fft4(&mut z[..8]);
    let t1 = z[8] + z[10];
    z[10] = z[8] - z[10];
    let t2 = z[9] + z[11];
    z[11] = z[9] - z[11];
    let t3 = z[12] + z[14];
    z[14] = z[12] - z[14];
    let t4 = z[13] + z[15];
    z[15] = z[13] - z[15];
    let t8 = t3 - t1;
    let t1 = t3 + t1;
    let t7 = t2 - t4;
    let t2 = t2 + t4;
    let a = z[0];
    z[8] = a - t1;
    z[0] = a + t1;
    let a = z[1];
    z[9] = a - t2;
    z[1] = a + t2;
    let a = z[4];
    z[12] = a - t7;
    z[4] = a + t7;
    let a = z[5];
    z[13] = a - t8;
    z[5] = a + t8;
    let s = std::f32::consts::FRAC_1_SQRT_2;
    transform(z, 1, 3, 5, 7, s, s);
}

/// Which complex-to-real transform.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RdftKind {
    /// `DFT_C2R`: the Bink RDFT audio.
    DftC2r,
    /// `IDFT_C2R`: inside the DCT-III.
    IdftC2r,
}

/// Complex-to-real DFT (the only direction the Bink audio needs).
#[derive(Debug)]
pub(crate) struct Rdft {
    bits: u32,
    inverse: bool,
    sign_convention: f32,
    fft: Fft,
    tcos: Vec<f32>,
    tsin: Vec<f32>,
}

impl Rdft {
    pub(crate) fn new(bits: u32, kind: RdftKind) -> Self {
        debug_assert!((4..=16).contains(&bits));
        let inverse = kind == RdftKind::IdftC2r;
        let sign_convention = if kind == RdftKind::DftC2r { 1.0 } else { -1.0 };
        let n = 1usize << bits;
        // tsin(i) = sin(i * theta) with theta = -2 pi / n for DFT_C2R and
        // +2 pi / n for IDFT_C2R (xoreos' sine table plus its n/4 offset).
        let theta = if kind == RdftKind::DftC2r { -1.0 } else { 1.0 } * 2.0 * PI / n as f64;
        let tcos = (0..=(n / 4))
            .map(|i| (i as f64 * theta).cos() as f32)
            .collect();
        let tsin = (0..=(n / 4))
            .map(|i| (i as f64 * theta).sin() as f32)
            .collect();
        Self {
            bits,
            inverse,
            sign_convention,
            fft: Fft::new(bits - 1, inverse),
            tcos,
            tsin,
        }
    }

    /// In-place transform of `2^bits` floats.
    pub(crate) fn calc(&mut self, data: &mut [f32]) {
        let n = 1usize << self.bits;
        let data = &mut data[..n];
        let k1 = 0.5f32;
        let k2 = 0.5f32 - if self.inverse { 1.0 } else { 0.0 };
        if !self.inverse {
            self.fft.permute(data);
            self.fft.calc(data);
        }
        let ev_re = data[0];
        data[0] = ev_re + data[1];
        data[1] = ev_re - data[1];
        let mut i = 1;
        while i < (n >> 2) {
            let i1 = 2 * i;
            let i2 = n - i1;
            let ev_re = k1 * (data[i1] + data[i2]);
            let od_im = -k2 * (data[i1] - data[i2]);
            let ev_im = k1 * (data[i1 + 1] - data[i2 + 1]);
            let od_re = k2 * (data[i1 + 1] + data[i2 + 1]);
            let (c, s) = (self.tcos[i], self.tsin[i]);
            data[i1] = ev_re + od_re * c - od_im * s;
            data[i1 + 1] = ev_im + od_im * c + od_re * s;
            data[i2] = ev_re - od_re * c + od_im * s;
            data[i2 + 1] = -ev_im + od_im * c + od_re * s;
            i += 1;
        }
        data[2 * i + 1] *= self.sign_convention;
        if self.inverse {
            data[0] *= k1;
            data[1] *= k1;
            self.fft.permute(data);
            self.fft.calc(data);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reference DFT in double precision; `sign` is the exponent sign.
    fn dft(x: &[(f64, f64)], sign: f64) -> Vec<(f64, f64)> {
        let n = x.len();
        (0..n)
            .map(|k| {
                let mut re = 0.0;
                let mut im = 0.0;
                for (j, &(xr, xi)) in x.iter().enumerate() {
                    let a = sign * 2.0 * PI * ((j * k) % n) as f64 / n as f64;
                    re += xr * a.cos() - xi * a.sin();
                    im += xr * a.sin() + xi * a.cos();
                }
                (re, im)
            })
            .collect()
    }

    fn signal(n: usize) -> Vec<(f64, f64)> {
        (0..n)
            .map(|i| {
                let t = i as f64;
                (
                    (t * 0.37).sin() + 0.25 * (t * 1.9).cos(),
                    (t * 0.11).cos() - 0.5,
                )
            })
            .collect()
    }

    #[test]
    fn fft_matches_reference_dft_in_both_directions() {
        for bits in 2..=9u32 {
            for inverse in [false, true] {
                let n = 1usize << bits;
                let x = signal(n);
                let mut z: Vec<f32> = x.iter().flat_map(|&(r, i)| [r as f32, i as f32]).collect();
                let mut fft = Fft::new(bits, inverse);
                fft.permute(&mut z);
                fft.calc(&mut z);
                let expect = dft(&x, if inverse { 1.0 } else { -1.0 });
                for (k, &(er, ei)) in expect.iter().enumerate() {
                    assert!(
                        (f64::from(z[2 * k]) - er).abs() < 1e-3,
                        "bits {bits} inverse {inverse} k {k}"
                    );
                    assert!(
                        (f64::from(z[2 * k + 1]) - ei).abs() < 1e-3,
                        "bits {bits} inverse {inverse} k {k}"
                    );
                }
            }
        }
    }

    #[test]
    fn idft_c2r_inverts_a_real_spectrum() {
        // The packed half spectrum of a real signal goes in; the signal comes
        // out, scaled by a constant.
        for bits in 4..=9u32 {
            let n = 1usize << bits;
            let x: Vec<f64> = (0..n)
                .map(|i| ((i as f64) * 0.21).sin() + 0.3 * ((i as f64) * 1.3).cos())
                .collect();
            let spec = dft(&x.iter().map(|&v| (v, 0.0)).collect::<Vec<_>>(), -1.0);
            let mut packed = pack(&spec);
            Rdft::new(bits, RdftKind::IdftC2r).calc(&mut packed);
            let scale = f64::from(packed[0]) / x[0];
            assert!(scale.abs() > 0.1);
            for (i, &v) in x.iter().enumerate() {
                assert!(
                    (f64::from(packed[i]) - v * scale).abs() < 2e-3 * scale.abs(),
                    "bits {bits} i {i}"
                );
            }
        }
    }

    #[test]
    fn dft_c2r_gives_the_packed_forward_spectrum() {
        // Bink's RDFT audio: despite the name this maps a real vector to the
        // packed half spectrum of its forward DFT.
        for bits in 4..=9u32 {
            let n = 1usize << bits;
            let x: Vec<f64> = (0..n)
                .map(|i| ((i as f64) * 0.17).cos() - 0.4 * ((i as f64) * 0.9).sin())
                .collect();
            let mut want = pack(&dft(&x.iter().map(|&v| (v, 0.0)).collect::<Vec<_>>(), -1.0));
            let mut data: Vec<f32> = x.iter().map(|&v| v as f32).collect();
            Rdft::new(bits, RdftKind::DftC2r).calc(&mut data);
            // FFmpeg only applies the sign convention to the element at n/2 + 1,
            // which is the opposite of the forward spectrum for this variant.
            want[n / 2 + 1] = -want[n / 2 + 1];
            for i in 0..n {
                assert!(
                    (f64::from(data[i]) - f64::from(want[i])).abs() < 2e-3 * (n as f64).sqrt(),
                    "bits {bits} i {i}: {} vs {}",
                    data[i],
                    want[i]
                );
            }
        }
    }

    /// Packs a half spectrum as [Re X0, Re X(n/2), Re X1, Im X1, ...].
    fn pack(spec: &[(f64, f64)]) -> Vec<f32> {
        let n = spec.len();
        let mut packed = vec![0f32; n];
        packed[0] = spec[0].0 as f32;
        packed[1] = spec[n / 2].0 as f32;
        for k in 1..n / 2 {
            packed[2 * k] = spec[k].0 as f32;
            packed[2 * k + 1] = spec[k].1 as f32;
        }
        packed
    }
}
