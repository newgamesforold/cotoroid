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

//! The Bink video decoder (xoreos `Bink::BinkVideoTrack`, FFmpeg
//! `libavcodec/bink.c` and `binkdsp.c`), for revisions `f` to `i`.
//!
//! Planes are kept with padding on the right and bottom so that the 16x16
//! scaled blocks of the last block row and column never leave the buffer, and
//! the frame handed out is cropped to the real size.

use super::BikError;
use super::bits::{BitReader, HuffTable};
use super::data::{INTER_QUANT, INTRA_QUANT, PATTERNS, SCAN};

/// Number of bits used to store the first DC value in a bundle.
const DC_START_BITS: u32 = 11;

// Bundle sources.
const SRC_BLOCK_TYPES: usize = 0;
const SRC_SUB_BLOCK_TYPES: usize = 1;
const SRC_COLORS: usize = 2;
const SRC_PATTERN: usize = 3;
const SRC_X_OFF: usize = 4;
const SRC_Y_OFF: usize = 5;
const SRC_INTRA_DC: usize = 6;
const SRC_INTER_DC: usize = 7;
const SRC_RUN: usize = 8;
const SRC_COUNT: usize = 9;

// Block types.
const BLOCK_SKIP: u8 = 0;
const BLOCK_SCALED: u8 = 1;
const BLOCK_MOTION: u8 = 2;
const BLOCK_RUN: u8 = 3;
const BLOCK_RESIDUE: u8 = 4;
const BLOCK_INTRA: u8 = 5;
const BLOCK_FILL: u8 = 6;
const BLOCK_INTER: u8 = 7;
const BLOCK_PATTERN: u8 = 8;
const BLOCK_RAW: u8 = 9;

/// Symbol translation for one Huffman codebook choice.
#[derive(Debug, Clone, Copy)]
struct HuffSyms {
    index: usize,
    symbols: [u8; 16],
}

impl Default for HuffSyms {
    fn default() -> Self {
        let mut symbols = [0u8; 16];
        for (i, s) in symbols.iter_mut().enumerate() {
            *s = i as u8;
        }
        Self { index: 0, symbols }
    }
}

/// Decoded values of one data type for one plane.
#[derive(Debug, Clone)]
struct Bundle {
    count_lengths: [u32; 2],
    count_length: u32,
    huffman: HuffSyms,
    data: Vec<u8>,
    /// End of the decoded data; `None` once the stream said "no more".
    cur_dec: Option<usize>,
    /// Read position.
    cur_ptr: usize,
}

impl Bundle {
    fn new(len: usize) -> Self {
        Self {
            count_lengths: [0; 2],
            count_length: 0,
            huffman: HuffSyms::default(),
            data: vec![0; len],
            cur_dec: Some(0),
            cur_ptr: 0,
        }
    }
}

fn corrupt<T>(what: &'static str) -> Result<T, BikError> {
    Err(BikError::Corrupt(what))
}

fn int_log2(v: u32) -> u32 {
    31 - v.max(1).leading_zeros()
}

/// A decoded frame in 4:2:0 planar layout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YuvFrame {
    pub width: u32,
    pub height: u32,
    /// `stride_y * height` bytes.
    pub y: Vec<u8>,
    /// `stride_uv * ((height + 1) / 2)` bytes.
    pub u: Vec<u8>,
    /// Same layout as `u`.
    pub v: Vec<u8>,
    /// Alpha plane at luma resolution when the movie has alpha.
    pub a: Option<Vec<u8>>,
    pub stride_y: usize,
    pub stride_uv: usize,
}

impl YuvFrame {
    /// Height of the chroma planes in rows.
    pub fn chroma_height(&self) -> usize {
        (self.height as usize).div_ceil(2)
    }
}

#[derive(Debug)]
pub(crate) struct VideoDecoder {
    width: usize,
    height: usize,
    version: u8,
    has_alpha: bool,
    swap_planes: bool,
    /// Luma/alpha pitch and rows (padded).
    pitch: usize,
    rows: usize,
    /// Chroma pitch and rows (padded).
    cpitch: usize,
    crows: usize,
    /// Empty until the first packet is decoded (`ensure_buffers`), so a header
    /// alone cannot force the allocation.
    cur: [Vec<u8>; 4],
    old: [Vec<u8>; 4],
    bundles: Vec<Bundle>,
    /// Length of each bundle's data once allocated.
    bundle_len: usize,
    huff: Vec<HuffTable>,
    col_high: [HuffSyms; 16],
    col_last: usize,
}

impl VideoDecoder {
    pub(crate) fn new(
        width: u32,
        height: u32,
        version: u8,
        has_alpha: bool,
    ) -> Result<Self, BikError> {
        let (w, h) = (width as usize, height as usize);
        let pitch = w.div_ceil(16) * 16 + 16;
        let rows = h.div_ceil(16) * 16 + 16;
        let (cpitch, crows) = (pitch / 2, rows / 2);
        let blocks = w.div_ceil(8) * h.div_ceil(8);
        let mut bundles: Vec<Bundle> = (0..SRC_COUNT).map(|_| Bundle::new(0)).collect();

        let cbw = [(w + 7) >> 3, (w + 15) >> 4];
        let cw = [w, w >> 1];
        for i in 0..2 {
            let width = (cw[i].max(8).div_ceil(8) * 8) as u32;
            let l = |x: u32| int_log2(x + 511) + 1;
            bundles[SRC_BLOCK_TYPES].count_lengths[i] = l(width >> 3);
            bundles[SRC_SUB_BLOCK_TYPES].count_lengths[i] = l(width >> 4);
            bundles[SRC_COLORS].count_lengths[i] = l((cbw[i] * 64) as u32);
            bundles[SRC_INTRA_DC].count_lengths[i] = l(width >> 3);
            bundles[SRC_INTER_DC].count_lengths[i] = l(width >> 3);
            bundles[SRC_X_OFF].count_lengths[i] = l(width >> 3);
            bundles[SRC_Y_OFF].count_lengths[i] = l(width >> 3);
            bundles[SRC_PATTERN].count_lengths[i] = l((cbw[i] << 3) as u32);
            bundles[SRC_RUN].count_lengths[i] = l((cbw[i] * 48) as u32);
        }
        Ok(Self {
            width: w,
            height: h,
            version,
            has_alpha,
            swap_planes: version >= b'h',
            pitch,
            rows,
            cpitch,
            crows,
            cur: Default::default(),
            old: Default::default(),
            bundles,
            bundle_len: blocks * 64,
            huff: HuffTable::all(),
            col_high: [HuffSyms::default(); 16],
            col_last: 0,
        })
    }

    #[cfg(test)]
    pub(crate) fn allocated_bytes(&self) -> usize {
        let bundles: usize = self.bundles.iter().map(|b| b.data.len()).sum();
        self.cur
            .iter()
            .chain(&self.old)
            .map(Vec::len)
            .sum::<usize>()
            + bundles
    }

    /// Allocates the planes and bundles on first use.
    fn ensure_buffers(&mut self) {
        if !self.cur[0].is_empty() {
            return;
        }
        let luma = self.pitch * self.rows;
        let chroma = self.cpitch * self.crows;
        let make = || {
            [
                vec![0u8; luma],
                vec![0u8; chroma],
                vec![0u8; chroma],
                vec![255u8; luma],
            ]
        };
        self.cur = make();
        self.old = make();
        for b in &mut self.bundles {
            b.data = vec![0; self.bundle_len];
        }
    }

    /// Decodes one video packet and returns the frame.
    pub(crate) fn decode(&mut self, packet: &[u8]) -> Result<YuvFrame, BikError> {
        self.ensure_buffers();
        if packet.is_empty() {
            // A frame without video data repeats the previous one.
            return Ok(self.crop(&self.old));
        }
        let mut br = BitReader::new(packet);
        if self.has_alpha {
            if self.version == b'i' {
                br.skip(32);
            }
            self.decode_plane(&mut br, 3, false)?;
        }
        if self.version == b'i' {
            br.skip(32);
        }
        for i in 0..3usize {
            let plane = if i == 0 || !self.swap_planes {
                i
            } else {
                i ^ 3
            };
            self.decode_plane(&mut br, plane, i != 0)?;
            if br.pos() >= br.total_bits() {
                break;
            }
        }
        let frame = self.crop(&self.cur);
        for i in 0..4 {
            std::mem::swap(&mut self.cur[i], &mut self.old[i]);
        }
        Ok(frame)
    }

    fn crop(&self, planes: &[Vec<u8>; 4]) -> YuvFrame {
        let (w, h) = (self.width, self.height);
        let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
        let copy = |plane: &[u8], pitch: usize, pw: usize, ph: usize| {
            let mut out = Vec::with_capacity(pw * ph);
            for row in 0..ph {
                out.extend_from_slice(&plane[row * pitch..row * pitch + pw]);
            }
            out
        };
        YuvFrame {
            width: w as u32,
            height: h as u32,
            y: copy(&planes[0], self.pitch, w, h),
            u: copy(&planes[1], self.cpitch, cw, ch),
            v: copy(&planes[2], self.cpitch, cw, ch),
            a: self.has_alpha.then(|| copy(&planes[3], self.pitch, w, h)),
            stride_y: w,
            stride_uv: cw,
        }
    }

    // ---- bundles -------------------------------------------------------

    fn read_huffman(br: &mut BitReader<'_>, h: &mut HuffSyms) -> Result<(), BikError> {
        h.index = br.bits(4) as usize;
        if h.index == 0 {
            // The first tree always gives raw nibbles.
            h.symbols = HuffSyms::default().symbols;
            return Ok(());
        }
        if br.bit() != 0 {
            // Symbol selection.
            let mut has = [false; 16];
            let mut length = br.bits(3) as usize;
            for i in 0..=length {
                let s = br.bits(4) as u8;
                h.symbols[i] = s;
                has[s as usize] = true;
            }
            for (i, &present) in has.iter().enumerate() {
                if length >= 15 {
                    break;
                }
                if !present {
                    length += 1;
                    h.symbols[length] = i as u8;
                }
            }
            return Ok(());
        }
        // Symbol shuffling.
        let mut tmp1 = [0u8; 16];
        let mut tmp2 = [0u8; 16];
        for (i, t) in tmp1.iter_mut().enumerate() {
            *t = i as u8;
        }
        let (mut input, mut output) = (&mut tmp1, &mut tmp2);
        let depth = br.bits(2);
        for i in 0..=depth {
            let size = 1usize << i;
            let mut j = 0;
            while j < 16 {
                merge_symbols(
                    br,
                    &mut output[j..j + 2 * size],
                    &input[j..j + 2 * size],
                    size,
                );
                j += size << 1;
            }
            std::mem::swap(&mut input, &mut output);
        }
        h.symbols = *input;
        Ok(())
    }

    fn read_bundle(&mut self, br: &mut BitReader<'_>, source: usize) -> Result<(), BikError> {
        if source == SRC_COLORS {
            for i in 0..16 {
                Self::read_huffman(br, &mut self.col_high[i])?;
            }
            self.col_last = 0;
        }
        if source != SRC_INTRA_DC && source != SRC_INTER_DC {
            Self::read_huffman(br, &mut self.bundles[source].huffman)?;
        }
        self.bundles[source].cur_dec = Some(0);
        self.bundles[source].cur_ptr = 0;
        Ok(())
    }

    #[inline]
    fn huff_symbol(&self, br: &mut BitReader<'_>, h: &HuffSyms) -> Result<u8, BikError> {
        let s = self.huff[h.index].symbol(br)?;
        Ok(h.symbols[s as usize])
    }

    fn get_u8(&mut self, src: usize) -> Result<u8, BikError> {
        let b = &mut self.bundles[src];
        match b.data.get(b.cur_ptr) {
            Some(&v) => {
                b.cur_ptr += 1;
                Ok(v)
            }
            None => corrupt("bundle read out of bounds"),
        }
    }

    fn get_i16(&mut self, src: usize) -> Result<i16, BikError> {
        let b = &mut self.bundles[src];
        match b.data.get(b.cur_ptr..b.cur_ptr + 2) {
            Some(s) => {
                b.cur_ptr += 2;
                Ok(i16::from_le_bytes([s[0], s[1]]))
            }
            None => corrupt("bundle read out of bounds"),
        }
    }

    /// Reads the count of the next batch of values; 0 when nothing is to be read.
    fn read_bundle_count(&mut self, br: &mut BitReader<'_>, src: usize) -> usize {
        let b = &mut self.bundles[src];
        match b.cur_dec {
            Some(dec) if dec <= b.cur_ptr => {
                let n = br.bits(b.count_length) as usize;
                if n == 0 {
                    b.cur_dec = None;
                }
                n
            }
            _ => 0,
        }
    }

    fn read_runs(&mut self, br: &mut BitReader<'_>) -> Result<(), BikError> {
        let src = SRC_RUN;
        let n = self.read_bundle_count(br, src);
        if n == 0 {
            return Ok(());
        }
        let mut dec = self.bundles[src].cur_dec.unwrap_or(0);
        let end = dec + n;
        if end > self.bundles[src].data.len() {
            return corrupt("run value went out of bounds");
        }
        if br.bit() != 0 {
            let v = br.bits(4) as u8;
            self.bundles[src].data[dec..end].fill(v);
            dec = end;
        } else {
            let hs = self.bundles[src].huffman;
            while dec < end {
                let v = self.huff_symbol(br, &hs)?;
                self.bundles[src].data[dec] = v;
                dec += 1;
            }
        }
        self.bundles[src].cur_dec = Some(dec);
        br.check()
    }

    fn read_motion_values(&mut self, br: &mut BitReader<'_>, src: usize) -> Result<(), BikError> {
        let n = self.read_bundle_count(br, src);
        if n == 0 {
            return Ok(());
        }
        let mut dec = self.bundles[src].cur_dec.unwrap_or(0);
        let end = dec + n;
        if end > self.bundles[src].data.len() {
            return corrupt("too many motion values");
        }
        if br.bit() != 0 {
            let mut v = br.bits(4) as u8;
            if v != 0 {
                let sign = -(br.bit() as i32);
                v = ((i32::from(v) ^ sign) - sign) as u8;
            }
            self.bundles[src].data[dec..end].fill(v);
            self.bundles[src].cur_dec = Some(end);
            return br.check();
        }
        let hs = self.bundles[src].huffman;
        loop {
            let mut v = self.huff_symbol(br, &hs)?;
            if v != 0 {
                let sign = -(br.bit() as i32);
                v = ((i32::from(v) ^ sign) - sign) as u8;
            }
            self.bundles[src].data[dec] = v;
            dec += 1;
            if dec >= end {
                break;
            }
        }
        self.bundles[src].cur_dec = Some(dec);
        br.check()
    }

    fn read_block_types(&mut self, br: &mut BitReader<'_>, src: usize) -> Result<(), BikError> {
        const RLE_LENS: [usize; 4] = [4, 8, 12, 32];
        let n = self.read_bundle_count(br, src);
        if n == 0 {
            return Ok(());
        }
        let mut dec = self.bundles[src].cur_dec.unwrap_or(0);
        let end = dec + n;
        if end > self.bundles[src].data.len() {
            return corrupt("too many block type values");
        }
        if br.bit() != 0 {
            let v = br.bits(4) as u8;
            self.bundles[src].data[dec..end].fill(v);
            self.bundles[src].cur_dec = Some(end);
            return br.check();
        }
        let hs = self.bundles[src].huffman;
        let mut last = 0u8;
        loop {
            let v = self.huff_symbol(br, &hs)?;
            if v < 12 {
                last = v;
                self.bundles[src].data[dec] = v;
                dec += 1;
            } else {
                let run = RLE_LENS[usize::from(v - 12)];
                if end - dec < run {
                    return corrupt("block type run out of bounds");
                }
                self.bundles[src].data[dec..dec + run].fill(last);
                dec += run;
            }
            if dec >= end {
                break;
            }
        }
        self.bundles[src].cur_dec = Some(dec);
        br.check()
    }

    fn read_patterns(&mut self, br: &mut BitReader<'_>) -> Result<(), BikError> {
        let src = SRC_PATTERN;
        let n = self.read_bundle_count(br, src);
        if n == 0 {
            return Ok(());
        }
        let mut dec = self.bundles[src].cur_dec.unwrap_or(0);
        let end = dec + n;
        if end > self.bundles[src].data.len() {
            return corrupt("too many pattern values");
        }
        let hs = self.bundles[src].huffman;
        while dec < end {
            let lo = self.huff_symbol(br, &hs)?;
            let hi = self.huff_symbol(br, &hs)?;
            self.bundles[src].data[dec] = lo | (hi << 4);
            dec += 1;
        }
        self.bundles[src].cur_dec = Some(dec);
        br.check()
    }

    fn color_value(&mut self, br: &mut BitReader<'_>) -> Result<u8, BikError> {
        let hs = self.col_high[self.col_last];
        self.col_last = usize::from(self.huff_symbol(br, &hs)?);
        let lo_hs = self.bundles[SRC_COLORS].huffman;
        let lo = self.huff_symbol(br, &lo_hs)?;
        let mut v = ((self.col_last as u8) << 4) | lo;
        if self.version != b'i' {
            let sign = i32::from(v as i8) >> 7;
            v = ((((i32::from(v) & 0x7F) ^ sign) - sign) + 0x80) as u8;
        }
        Ok(v)
    }

    fn read_colors(&mut self, br: &mut BitReader<'_>) -> Result<(), BikError> {
        let src = SRC_COLORS;
        let n = self.read_bundle_count(br, src);
        if n == 0 {
            return Ok(());
        }
        let mut dec = self.bundles[src].cur_dec.unwrap_or(0);
        let end = dec + n;
        if end > self.bundles[src].data.len() {
            return corrupt("too many color values");
        }
        if br.bit() != 0 {
            let v = self.color_value(br)?;
            self.bundles[src].data[dec..end].fill(v);
            self.bundles[src].cur_dec = Some(end);
            return br.check();
        }
        while dec < end {
            let v = self.color_value(br)?;
            self.bundles[src].data[dec] = v;
            dec += 1;
        }
        self.bundles[src].cur_dec = Some(dec);
        br.check()
    }

    fn read_dcs(
        &mut self,
        br: &mut BitReader<'_>,
        src: usize,
        start_bits: u32,
        has_sign: bool,
    ) -> Result<(), BikError> {
        let mut length = self.read_bundle_count(br, src);
        if length == 0 {
            return Ok(());
        }
        let dec = self.bundles[src].cur_dec.unwrap_or(0);
        if dec + length * 2 > self.bundles[src].data.len() {
            return corrupt("DC values went out of bounds");
        }
        let mut dest = dec;
        let put = |b: &mut Bundle, at: &mut usize, v: i32| {
            let bytes = (v as i16).to_le_bytes();
            b.data[*at] = bytes[0];
            b.data[*at + 1] = bytes[1];
            *at += 2;
        };

        let mut v = br.bits(start_bits - u32::from(has_sign)) as i32;
        if v != 0 && has_sign {
            let sign = -(br.bit() as i32);
            v = (v ^ sign) - sign;
        }
        put(&mut self.bundles[src], &mut dest, v);
        length -= 1;

        let mut i = 0;
        while i < length {
            let length2 = (length - i).min(8);
            let bsize = br.bits(4);
            if bsize != 0 {
                for _ in 0..length2 {
                    let mut v2 = br.bits(bsize) as i32;
                    if v2 != 0 {
                        let sign = -(br.bit() as i32);
                        v2 = (v2 ^ sign) - sign;
                    }
                    v += v2;
                    if !(-32768..=32767).contains(&v) {
                        return corrupt("DC value went out of bounds");
                    }
                    put(&mut self.bundles[src], &mut dest, v);
                }
            } else {
                for _ in 0..length2 {
                    put(&mut self.bundles[src], &mut dest, v);
                }
            }
            i += 8;
        }
        self.bundles[src].cur_dec = Some(dest);
        br.check()
    }

    // ---- planes --------------------------------------------------------

    fn decode_plane(
        &mut self,
        br: &mut BitReader<'_>,
        plane: usize,
        is_chroma: bool,
    ) -> Result<(), BikError> {
        let mut dest = std::mem::take(&mut self.cur[plane]);
        let prev = std::mem::take(&mut self.old[plane]);
        let r = self.decode_plane_into(br, &mut dest, &prev, is_chroma);
        self.cur[plane] = dest;
        self.old[plane] = prev;
        r
    }

    fn decode_plane_into(
        &mut self,
        br: &mut BitReader<'_>,
        dest: &mut [u8],
        prev: &[u8],
        is_chroma: bool,
    ) -> Result<(), BikError> {
        let (w, h) = (self.width, self.height);
        let (block_w, block_h) = if is_chroma {
            ((w + 15) >> 4, (h + 15) >> 4)
        } else {
            ((w + 7) >> 3, (h + 7) >> 3)
        };
        let pitch = if is_chroma { self.cpitch } else { self.pitch };
        debug_assert!(dest.len() >= pitch * if is_chroma { self.crows } else { self.rows });
        // Motion sources may start anywhere up to the last block (FFmpeg `ref_end`).
        let limit = 8 * (block_w - 1) + 8 * (block_h - 1) * pitch;

        for i in 0..SRC_COUNT {
            self.bundles[i].count_length = self.bundles[i].count_lengths[usize::from(is_chroma)];
            self.read_bundle(br, i)?;
        }

        for by in 0..block_h {
            self.read_block_types(br, SRC_BLOCK_TYPES)?;
            self.read_block_types(br, SRC_SUB_BLOCK_TYPES)?;
            self.read_colors(br)?;
            self.read_patterns(br)?;
            self.read_motion_values(br, SRC_X_OFF)?;
            self.read_motion_values(br, SRC_Y_OFF)?;
            self.read_dcs(br, SRC_INTRA_DC, DC_START_BITS, false)?;
            self.read_dcs(br, SRC_INTER_DC, DC_START_BITS, true)?;
            self.read_runs(br)?;

            let mut bx = 0;
            while bx < block_w {
                let pos = 8 * by * pitch + 8 * bx;
                let bt = self.get_u8(SRC_BLOCK_TYPES)?;
                // A 16x16 block on an odd line is part of the block above.
                if ((by | bx) & 1) != 0 && bt == BLOCK_SCALED {
                    bx += 2;
                    continue;
                }
                let mut ctx = Ctx {
                    dest,
                    prev,
                    pitch,
                    pos,
                    limit,
                };
                match bt {
                    BLOCK_SKIP => ctx.skip(),
                    BLOCK_SCALED => {
                        self.block_scaled(br, &mut ctx)?;
                        bx += 1;
                    }
                    BLOCK_MOTION => self.block_motion(&mut ctx)?,
                    BLOCK_RUN => self.block_run(br, &mut ctx)?,
                    BLOCK_RESIDUE => self.block_residue(br, &mut ctx)?,
                    BLOCK_INTRA => {
                        let mut block = [0i32; 64];
                        block[0] = i32::from(self.get_i16(SRC_INTRA_DC)?);
                        read_dct_coeffs(br, &mut block, true)?;
                        idct_put(&mut ctx, &mut block);
                    }
                    BLOCK_FILL => {
                        let v = self.get_u8(SRC_COLORS)?;
                        ctx.fill(v);
                    }
                    BLOCK_INTER => {
                        self.block_motion(&mut ctx)?;
                        let mut block = [0i32; 64];
                        block[0] = i32::from(self.get_i16(SRC_INTER_DC)?);
                        read_dct_coeffs(br, &mut block, false)?;
                        idct(&mut block);
                        ctx.add(&block);
                    }
                    BLOCK_PATTERN => self.block_pattern(&mut ctx)?,
                    BLOCK_RAW => self.block_raw(&mut ctx)?,
                    _ => return corrupt("unknown block type"),
                }
                bx += 1;
                br.check()?;
            }
        }
        // The next plane starts on a 32-bit boundary.
        br.align32();
        br.check()
    }

    fn block_scaled(&mut self, br: &mut BitReader<'_>, ctx: &mut Ctx<'_>) -> Result<(), BikError> {
        let bt = self.get_u8(SRC_SUB_BLOCK_TYPES)?;
        match bt {
            BLOCK_RUN => {
                let scan = &PATTERNS[br.bits(4) as usize];
                let mut i = 0usize;
                let mut s = 0usize;
                loop {
                    let run = usize::from(self.get_u8(SRC_RUN)?) + 1;
                    i += run;
                    if i > 64 {
                        return corrupt("run went out of bounds");
                    }
                    if br.bit() != 0 {
                        let v = self.get_u8(SRC_COLORS)?;
                        for _ in 0..run {
                            ctx.put2(usize::from(scan[s]), v);
                            s += 1;
                        }
                    } else {
                        for _ in 0..run {
                            let v = self.get_u8(SRC_COLORS)?;
                            ctx.put2(usize::from(scan[s]), v);
                            s += 1;
                        }
                    }
                    if i >= 63 {
                        break;
                    }
                }
                if i == 63 {
                    let v = self.get_u8(SRC_COLORS)?;
                    ctx.put2(usize::from(scan[s]), v);
                }
            }
            BLOCK_INTRA => {
                let mut block = [0i32; 64];
                block[0] = i32::from(self.get_i16(SRC_INTRA_DC)?);
                read_dct_coeffs(br, &mut block, true)?;
                idct(&mut block);
                for (idx, &v) in block.iter().enumerate() {
                    ctx.put2(idx, v as u8);
                }
            }
            BLOCK_FILL => {
                let v = self.get_u8(SRC_COLORS)?;
                for row in 0..16 {
                    let at = ctx.pos + row * ctx.pitch;
                    ctx.dest[at..at + 16].fill(v);
                }
            }
            BLOCK_PATTERN => {
                let col = [self.get_u8(SRC_COLORS)?, self.get_u8(SRC_COLORS)?];
                for j in 0..8 {
                    let mut v = self.get_u8(SRC_PATTERN)?;
                    for i in 0..8 {
                        ctx.put2(j * 8 + i, col[usize::from(v & 1)]);
                        v >>= 1;
                    }
                }
            }
            BLOCK_RAW => {
                for j in 0..8 {
                    for i in 0..8 {
                        let v = self.get_u8(SRC_COLORS)?;
                        ctx.put2(j * 8 + i, v);
                    }
                }
            }
            _ => return corrupt("invalid 16x16 block type"),
        }
        Ok(())
    }

    fn block_motion(&mut self, ctx: &mut Ctx<'_>) -> Result<(), BikError> {
        let x_off = self.get_u8(SRC_X_OFF)? as i8;
        let y_off = self.get_u8(SRC_Y_OFF)? as i8;
        let src = ctx.pos as isize + y_off as isize * ctx.pitch as isize + x_off as isize;
        if src < 0 || src as usize > ctx.limit || src as usize + 7 * ctx.pitch + 8 > ctx.prev.len()
        {
            return corrupt("motion copy out of bounds");
        }
        let src = src as usize;
        for j in 0..8 {
            let d = ctx.pos + j * ctx.pitch;
            let s = src + j * ctx.pitch;
            ctx.dest[d..d + 8].copy_from_slice(&ctx.prev[s..s + 8]);
        }
        Ok(())
    }

    fn block_run(&mut self, br: &mut BitReader<'_>, ctx: &mut Ctx<'_>) -> Result<(), BikError> {
        let scan = &PATTERNS[br.bits(4) as usize];
        let mut i = 0usize;
        let mut s = 0usize;
        loop {
            let run = usize::from(self.get_u8(SRC_RUN)?) + 1;
            i += run;
            if i > 64 {
                return corrupt("run went out of bounds");
            }
            if br.bit() != 0 {
                let v = self.get_u8(SRC_COLORS)?;
                for _ in 0..run {
                    ctx.put1(usize::from(scan[s]), v);
                    s += 1;
                }
            } else {
                for _ in 0..run {
                    let v = self.get_u8(SRC_COLORS)?;
                    ctx.put1(usize::from(scan[s]), v);
                    s += 1;
                }
            }
            if i >= 63 {
                break;
            }
        }
        if i == 63 {
            let v = self.get_u8(SRC_COLORS)?;
            ctx.put1(usize::from(scan[s]), v);
        }
        Ok(())
    }

    fn block_residue(&mut self, br: &mut BitReader<'_>, ctx: &mut Ctx<'_>) -> Result<(), BikError> {
        self.block_motion(ctx)?;
        let v = br.bits(7) as i32;
        let mut block = [0i16; 64];
        read_residue(br, &mut block, v)?;
        ctx.add(&block.map(i32::from));
        Ok(())
    }

    fn block_pattern(&mut self, ctx: &mut Ctx<'_>) -> Result<(), BikError> {
        let col = [self.get_u8(SRC_COLORS)?, self.get_u8(SRC_COLORS)?];
        for j in 0..8 {
            let mut v = self.get_u8(SRC_PATTERN)?;
            let at = ctx.pos + j * ctx.pitch;
            for i in 0..8 {
                ctx.dest[at + i] = col[usize::from(v & 1)];
                v >>= 1;
            }
        }
        Ok(())
    }

    fn block_raw(&mut self, ctx: &mut Ctx<'_>) -> Result<(), BikError> {
        let b = &mut self.bundles[SRC_COLORS];
        let Some(data) = b.data.get(b.cur_ptr..b.cur_ptr + 64) else {
            return corrupt("raw block out of bounds");
        };
        for j in 0..8 {
            let at = ctx.pos + j * ctx.pitch;
            ctx.dest[at..at + 8].copy_from_slice(&data[j * 8..j * 8 + 8]);
        }
        b.cur_ptr += 64;
        Ok(())
    }
}

/// The block being decoded.
struct Ctx<'a> {
    dest: &'a mut [u8],
    prev: &'a [u8],
    pitch: usize,
    /// Offset of the block's top-left pixel (in both planes).
    pos: usize,
    /// Highest allowed start of a motion source.
    limit: usize,
}

impl Ctx<'_> {
    fn skip(&mut self) {
        for j in 0..8 {
            let at = self.pos + j * self.pitch;
            self.dest[at..at + 8].copy_from_slice(&self.prev[at..at + 8]);
        }
    }

    fn fill(&mut self, v: u8) {
        for j in 0..8 {
            let at = self.pos + j * self.pitch;
            self.dest[at..at + 8].fill(v);
        }
    }

    /// Sets the pixel at scan index `idx` (row-major 8x8) of the block.
    #[inline]
    fn put1(&mut self, idx: usize, v: u8) {
        self.dest[self.pos + (idx & 7) + (idx >> 3) * self.pitch] = v;
    }

    /// Sets the 2x2 pixels covering scan index `idx` of a 16x16 block.
    #[inline]
    fn put2(&mut self, idx: usize, v: u8) {
        let at = self.pos + (idx & 7) * 2 + (idx >> 3) * 2 * self.pitch;
        self.dest[at] = v;
        self.dest[at + 1] = v;
        self.dest[at + self.pitch] = v;
        self.dest[at + self.pitch + 1] = v;
    }

    fn add(&mut self, block: &[i32; 64]) {
        for j in 0..8 {
            let at = self.pos + j * self.pitch;
            for i in 0..8 {
                self.dest[at + i] = self.dest[at + i].wrapping_add(block[j * 8 + i] as u8);
            }
        }
    }
}

fn merge_symbols(br: &mut BitReader<'_>, dst: &mut [u8], src: &[u8], size: usize) {
    let (mut s1, mut s2) = (0usize, size);
    let (mut n1, mut n2) = (size, size);
    let mut d = 0;
    loop {
        if br.bit() == 0 {
            dst[d] = src[s1];
            s1 += 1;
            n1 -= 1;
        } else {
            dst[d] = src[s2];
            s2 += 1;
            n2 -= 1;
        }
        d += 1;
        if n1 == 0 || n2 == 0 {
            break;
        }
    }
    while n1 > 0 {
        dst[d] = src[s1];
        d += 1;
        s1 += 1;
        n1 -= 1;
    }
    while n2 > 0 {
        dst[d] = src[s2];
        d += 1;
        s2 += 1;
        n2 -= 1;
    }
}

/// Dequantises one coefficient (FFmpeg `unquantize_dct_coeffs`): the product is
/// taken unsigned, then shifted as a signed value; nothing is clipped.
fn dequant(input: i32, quant: u32) -> i32 {
    ((input as u32).wrapping_mul(quant) as i32) >> 11
}

fn read_coef_value(br: &mut BitReader<'_>, bits: i32, mask: i32) -> i32 {
    if bits == 0 {
        1 - ((br.bit() as i32) << 1)
    } else {
        let t = (br.bits(bits as u32) as i32) | mask;
        let sign = -(br.bit() as i32);
        (t ^ sign) - sign
    }
}

/// Reads the 8x8 block of DCT coefficients.
fn read_dct_coeffs(
    br: &mut BitReader<'_>,
    block: &mut [i32; 64],
    is_intra: bool,
) -> Result<(), BikError> {
    let mut coef_idx = [0usize; 64];
    let mut coef_count = 0usize;
    let mut list_start = 64usize;
    let mut list_end = 64usize;
    let mut coef_list = [0usize; 128];
    let mut mode_list = [0u8; 128];
    for (c, m) in [(4, 0), (24, 0), (44, 0), (1, 3), (2, 3), (3, 3)] {
        coef_list[list_end] = c;
        mode_list[list_end] = m;
        list_end += 1;
    }

    let mut bits = br.bits(4) as i32 - 1;
    let mut mask = 1i32 << bits.max(0);
    while bits >= 0 {
        let mut list_pos = list_start;
        while list_pos < list_end {
            if (mode_list[list_pos] == 0 && coef_list[list_pos] == 0) || br.bit() == 0 {
                list_pos += 1;
                continue;
            }
            let mut ccoef = coef_list[list_pos];
            let mode = mode_list[list_pos];
            match mode {
                0 | 2 => {
                    if mode == 0 {
                        coef_list[list_pos] = ccoef + 4;
                        mode_list[list_pos] = 1;
                    } else {
                        coef_list[list_pos] = 0;
                        mode_list[list_pos] = 0;
                        list_pos += 1;
                    }
                    for _ in 0..4 {
                        if ccoef >= 64 {
                            return corrupt("DCT coefficient index out of range");
                        }
                        if br.bit() != 0 {
                            if list_start == 0 {
                                return corrupt("DCT coefficient list overflow");
                            }
                            list_start -= 1;
                            coef_list[list_start] = ccoef;
                            mode_list[list_start] = 3;
                        } else {
                            let t = read_coef_value(br, bits, mask);
                            block[usize::from(SCAN[ccoef])] = t;
                            coef_idx[coef_count] = ccoef;
                            coef_count += 1;
                        }
                        ccoef += 1;
                    }
                }
                1 => {
                    mode_list[list_pos] = 2;
                    for _ in 0..3 {
                        ccoef += 4;
                        if list_end >= 128 {
                            return corrupt("DCT coefficient list overflow");
                        }
                        coef_list[list_end] = ccoef;
                        mode_list[list_end] = 2;
                        list_end += 1;
                    }
                }
                _ => {
                    if ccoef >= 64 {
                        return corrupt("DCT coefficient index out of range");
                    }
                    let t = read_coef_value(br, bits, mask);
                    block[usize::from(SCAN[ccoef])] = t;
                    coef_idx[coef_count] = ccoef;
                    coef_count += 1;
                    coef_list[list_pos] = 0;
                    mode_list[list_pos] = 0;
                    list_pos += 1;
                }
            }
        }
        br.check()?;
        mask >>= 1;
        bits -= 1;
    }

    let quant_idx = br.bits(4) as usize;
    let quant = if is_intra {
        &INTRA_QUANT[quant_idx]
    } else {
        &INTER_QUANT[quant_idx]
    };
    block[0] = dequant(block[0], quant[0]);
    for &idx in &coef_idx[..coef_count] {
        let at = usize::from(SCAN[idx]);
        block[at] = dequant(block[at], quant[idx]);
    }
    Ok(())
}

/// Reads the 8x8 residue block after motion compensation.
fn read_residue(
    br: &mut BitReader<'_>,
    block: &mut [i16; 64],
    mut masks_count: i32,
) -> Result<(), BikError> {
    let mut nz_coeff = [0usize; 64];
    let mut nz_count = 0usize;
    let mut list_start = 64usize;
    let mut list_end = 64usize;
    let mut coef_list = [0usize; 128];
    let mut mode_list = [0u8; 128];
    for (c, m) in [(4, 0), (24, 0), (44, 0), (0, 2)] {
        coef_list[list_end] = c;
        mode_list[list_end] = m;
        list_end += 1;
    }

    let mut mask = 1i32 << br.bits(3);
    while mask != 0 {
        for i in 0..nz_count {
            if br.bit() == 0 {
                continue;
            }
            let at = nz_coeff[i];
            block[at] = if block[at] < 0 {
                block[at].wrapping_sub(mask as i16)
            } else {
                block[at].wrapping_add(mask as i16)
            };
            masks_count -= 1;
            if masks_count < 0 {
                return Ok(());
            }
        }
        let mut list_pos = list_start;
        while list_pos < list_end {
            if (coef_list[list_pos] == 0 && mode_list[list_pos] == 0) || br.bit() == 0 {
                list_pos += 1;
                continue;
            }
            let mut ccoef = coef_list[list_pos];
            let mode = mode_list[list_pos];
            match mode {
                0 | 2 => {
                    if mode == 0 {
                        coef_list[list_pos] = ccoef + 4;
                        mode_list[list_pos] = 1;
                    } else {
                        coef_list[list_pos] = 0;
                        mode_list[list_pos] = 0;
                        list_pos += 1;
                    }
                    for _ in 0..4 {
                        if ccoef >= 64 || nz_count >= 64 {
                            return corrupt("residue coefficient index out of range");
                        }
                        if br.bit() != 0 {
                            if list_start == 0 {
                                return corrupt("residue coefficient list overflow");
                            }
                            list_start -= 1;
                            coef_list[list_start] = ccoef;
                            mode_list[list_start] = 3;
                        } else {
                            let at = usize::from(SCAN[ccoef]);
                            nz_coeff[nz_count] = at;
                            nz_count += 1;
                            let sign = -(br.bit() as i32);
                            block[at] = ((mask ^ sign) - sign) as i16;
                            masks_count -= 1;
                            if masks_count < 0 {
                                return Ok(());
                            }
                        }
                        ccoef += 1;
                    }
                }
                1 => {
                    mode_list[list_pos] = 2;
                    for _ in 0..3 {
                        ccoef += 4;
                        if list_end >= 128 {
                            return corrupt("residue coefficient list overflow");
                        }
                        coef_list[list_end] = ccoef;
                        mode_list[list_end] = 2;
                        list_end += 1;
                    }
                }
                _ => {
                    if ccoef >= 64 || nz_count >= 64 {
                        return corrupt("residue coefficient index out of range");
                    }
                    let at = usize::from(SCAN[ccoef]);
                    nz_coeff[nz_count] = at;
                    nz_count += 1;
                    let sign = -(br.bit() as i32);
                    block[at] = ((mask ^ sign) - sign) as i16;
                    coef_list[list_pos] = 0;
                    mode_list[list_pos] = 0;
                    list_pos += 1;
                    masks_count -= 1;
                    if masks_count < 0 {
                        return Ok(());
                    }
                }
            }
        }
        br.check()?;
        mask >>= 1;
    }
    Ok(())
}

const A1: i32 = 2896; // (1/sqrt(2)) << 12
const A2: i32 = 2217;
const A3: i32 = 3784;
const A4: i32 = -5352;

/// FFmpeg's `MUL`: unsigned product, signed shift.
#[inline]
fn mul(x: i32, y: i32) -> i32 {
    ((x as u32).wrapping_mul(y as u32) as i32) >> 11
}

/// One 8-point IDCT butterfly (`IDCT_TRANSFORM` of binkdsp.c); wrapping, like
/// the C `int` arithmetic on hostile input.
#[inline]
fn idct8(s: [i32; 8]) -> [i32; 8] {
    let a0 = s[0].wrapping_add(s[4]);
    let a1 = s[0].wrapping_sub(s[4]);
    let a2 = s[2].wrapping_add(s[6]);
    let a3 = mul(A1, s[2].wrapping_sub(s[6]));
    let a4 = s[5].wrapping_add(s[3]);
    let a5 = s[5].wrapping_sub(s[3]);
    let a6 = s[1].wrapping_add(s[7]);
    let a7 = s[1].wrapping_sub(s[7]);
    let b0 = a4.wrapping_add(a6);
    let b1 = mul(A3, a5.wrapping_add(a7));
    let b2 = mul(A4, a5).wrapping_sub(b0).wrapping_add(b1);
    let b3 = mul(A1, a6.wrapping_sub(a4)).wrapping_sub(b2);
    let b4 = mul(A2, a7).wrapping_add(b3).wrapping_sub(b1);
    let w = i32::wrapping_add;
    let s_ = i32::wrapping_sub;
    [
        w(w(a0, a2), b0),
        w(s_(w(a1, a3), a2), b2),
        w(w(s_(a1, a3), a2), b3),
        s_(s_(a0, a2), b4),
        w(s_(a0, a2), b4),
        s_(w(s_(a1, a3), a2), b3),
        s_(s_(w(a1, a3), a2), b2),
        s_(w(a0, a2), b0),
    ]
}

fn idct_cols(block: &[i32; 64]) -> [i32; 64] {
    let mut temp = [0i32; 64];
    for i in 0..8 {
        let col = |k: usize| block[i + 8 * k];
        if (1..8).all(|k| col(k) == 0) {
            for k in 0..8 {
                temp[i + 8 * k] = block[i];
            }
        } else {
            let out = idct8([
                col(0),
                col(1),
                col(2),
                col(3),
                col(4),
                col(5),
                col(6),
                col(7),
            ]);
            for k in 0..8 {
                temp[i + 8 * k] = out[k];
            }
        }
    }
    temp
}

#[inline]
fn idct_row(temp: &[i32; 64], row: usize) -> [i32; 8] {
    let r = |k: usize| temp[row * 8 + k];
    let mut out = idct8([r(0), r(1), r(2), r(3), r(4), r(5), r(6), r(7)]);
    for v in &mut out {
        *v = v.wrapping_add(0x7F) >> 8;
    }
    out
}

/// In-place inverse DCT.
fn idct(block: &mut [i32; 64]) {
    let temp = idct_cols(block);
    for row in 0..8 {
        let out = idct_row(&temp, row);
        block[row * 8..row * 8 + 8].copy_from_slice(&out);
    }
}

/// Inverse DCT written straight into the plane.
fn idct_put(ctx: &mut Ctx<'_>, block: &mut [i32; 64]) {
    let temp = idct_cols(block);
    for row in 0..8 {
        let out = idct_row(&temp, row);
        let at = ctx.pos + row * ctx.pitch;
        for k in 0..8 {
            ctx.dest[at + k] = out[k] as u8;
        }
    }
}
