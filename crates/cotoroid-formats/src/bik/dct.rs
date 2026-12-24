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

//! DCT-III, ported from xoreos `src/common/dct.cpp` (FFmpeg `dct.c`); only
//! the variant the Bink DCT audio uses.
//!
//! Float policy (ADR-0006): file decoding for presentation, not simulation
//! state, so the libm calls are allowed here.
#![allow(clippy::disallowed_methods)]

use std::f64::consts::PI;

use super::rdft::{Rdft, RdftKind, cos_table};

/// DCT-III of `2^bits` floats.
#[derive(Debug)]
pub(crate) struct Dct3 {
    bits: u32,
    tcos: Vec<f32>,
    csc2: Vec<f32>,
    rdft: Rdft,
}

impl Dct3 {
    pub(crate) fn new(bits: u32) -> Self {
        let n = 1usize << bits;
        let csc2 = (0..n / 2)
            .map(|i| (0.5 / (PI / (2 * n) as f64 * (2 * i + 1) as f64).sin()) as f32)
            .collect();
        Self {
            bits,
            tcos: cos_table(bits + 2),
            csc2,
            rdft: Rdft::new(bits, RdftKind::IdftC2r),
        }
    }

    pub(crate) fn calc(&mut self, data: &mut [f32]) {
        let n = 1usize << self.bits;
        let data = &mut data[..n];
        let next = data[n - 1];
        let inv_n = 1.0f32 / n as f32;
        let mut i = n - 2;
        while i >= 2 {
            let val1 = data[i];
            let val2 = data[i - 1] - data[i + 1];
            // cos(pi i / 2n) and sin(pi i / 2n)
            let c = self.tcos[i];
            let s = self.tcos[n - i];
            data[i] = c * val1 + s * val2;
            data[i + 1] = s * val1 - c * val2;
            i -= 2;
        }
        data[1] = 2.0 * next;
        self.rdft.calc(data);
        for i in 0..(n / 2) {
            let tmp1 = data[i] * inv_n;
            let tmp2 = data[n - i - 1] * inv_n;
            let csc = self.csc2[i] * (tmp1 - tmp2);
            data[i] = (tmp1 + tmp2) + csc;
            data[n - i - 1] = (tmp1 + tmp2) - csc;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dct3_matches_the_cosine_sum_up_to_a_constant() {
        // x[k] = X[0] / 2 + sum_{j >= 1} X[j] cos(pi j (2k + 1) / 2n), scaled.
        for bits in 4..=9u32 {
            let n = 1usize << bits;
            let input: Vec<f32> = (0..n)
                .map(|i| (((i * 7 + 3) % 11) as f32 - 5.0) / (1.0 + i as f32 * 0.1))
                .collect();
            let mut data = input.clone();
            Dct3::new(bits).calc(&mut data);
            let reference = |k: usize| -> f64 {
                let mut acc = f64::from(input[0]) * 0.5;
                for (j, &v) in input.iter().enumerate().skip(1) {
                    acc +=
                        f64::from(v) * (PI * j as f64 * (2 * k + 1) as f64 / (2 * n) as f64).cos();
                }
                acc
            };
            let scale = f64::from(data[0]) / reference(0);
            assert!(scale.abs() > 1e-6, "bits {bits}");
            for k in 0..n {
                let want = reference(k) * scale;
                assert!(
                    (f64::from(data[k]) - want).abs() < 1e-3 * (1.0 + want.abs()),
                    "bits {bits} k {k}: {} vs {want} (scale {scale})",
                    data[k]
                );
            }
        }
    }
}
