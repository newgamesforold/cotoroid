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

//! Little-endian, LSB-first bit reader and the Bink Huffman trees.
//!
//! The reader mirrors xoreos' `BitStream32LELSB`: the stream is a sequence of
//! 32-bit little-endian words whose bits are handed out from the least
//! significant one, which is the same as bit `i` of byte `i / 8` in order.
//! Reading past the end yields zero bits and sets the overrun state instead
//! of failing; decoders check [`BitReader::overrun`] at block granularity.

use super::BikError;
use super::data::{HUFFMAN_CODES, HUFFMAN_LENGTHS};

/// Bit reader over a byte slice.
#[derive(Debug, Clone)]
pub(crate) struct BitReader<'a> {
    data: &'a [u8],
    /// Position in bits.
    pos: usize,
    /// Bits that count as inside the stream (the length rounded up to a word).
    limit: usize,
}

impl<'a> BitReader<'a> {
    pub(crate) fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            limit: data.len().div_ceil(4).saturating_mul(32),
        }
    }

    /// Position in bits.
    pub(crate) fn pos(&self) -> usize {
        self.pos
    }

    /// Size in bits of the whole stream.
    pub(crate) fn total_bits(&self) -> usize {
        self.data.len() * 8
    }

    /// True when more bits were consumed than the stream holds.
    pub(crate) fn overrun(&self) -> bool {
        self.pos > self.limit
    }

    pub(crate) fn check(&self) -> Result<(), BikError> {
        if self.overrun() {
            Err(BikError::Truncated("bit stream"))
        } else {
            Ok(())
        }
    }

    /// Looks at the next `n` (at most 32) bits without consuming them.
    #[inline]
    fn peek(&self, n: u32) -> u32 {
        debug_assert!(n <= 32);
        let byte = self.pos >> 3;
        let shift = (self.pos & 7) as u32;
        let mut buf = [0u8; 8];
        if let Some(src) = self.data.get(byte..) {
            let k = src.len().min(8);
            buf[..k].copy_from_slice(&src[..k]);
        }
        let v = u64::from_le_bytes(buf) >> shift;
        if n == 32 {
            v as u32
        } else {
            (v as u32) & ((1u32 << n) - 1)
        }
    }

    /// Reads `n` bits (0 to 32).
    #[inline]
    pub(crate) fn bits(&mut self, n: u32) -> u32 {
        if n == 0 {
            return 0;
        }
        let v = self.peek(n);
        self.pos = self.pos.saturating_add(n as usize);
        v
    }

    #[inline]
    pub(crate) fn bit(&mut self) -> u32 {
        self.bits(1)
    }

    /// Skips `n` bits.
    pub(crate) fn skip(&mut self, n: usize) {
        self.pos = self.pos.saturating_add(n);
    }

    /// Skips to the next 32-bit boundary.
    pub(crate) fn align32(&mut self) {
        let r = self.pos & 0x1F;
        if r != 0 {
            self.skip(32 - r);
        }
    }
}

/// One of the sixteen static Huffman codebooks, as a lookup table indexed by
/// the next `MAX_BITS` bits of the stream.
#[derive(Debug, Clone)]
pub(crate) struct HuffTable {
    /// `(symbol, length)`; length 0 marks a bit pattern no code starts with.
    entries: [(u8, u8); 1 << MAX_BITS],
}

const MAX_BITS: u32 = 7;

impl HuffTable {
    fn build(index: usize) -> Self {
        let mut entries = [(0u8, 0u8); 1 << MAX_BITS];
        for sym in 0..16usize {
            let len = u32::from(HUFFMAN_LENGTHS[index][sym]);
            let code = HUFFMAN_CODES[index][sym] as usize;
            if len == 0 || len > MAX_BITS {
                continue;
            }
            // The first bit read is the lowest bit of the code.
            let mut fill = 0usize;
            while fill < (1usize << (MAX_BITS - len)) {
                entries[code | (fill << len)] = (sym as u8, len as u8);
                fill += 1;
            }
        }
        Self { entries }
    }

    /// The sixteen codebooks.
    pub(crate) fn all() -> Vec<HuffTable> {
        (0..16).map(Self::build).collect()
    }

    /// Reads one symbol (0..16, before the per-bundle translation).
    #[inline]
    pub(crate) fn symbol(&self, br: &mut BitReader<'_>) -> Result<u8, BikError> {
        let (sym, len) = self.entries[br.peek(MAX_BITS) as usize];
        if len == 0 {
            return Err(BikError::Corrupt("unknown Huffman code"));
        }
        br.skip(len as usize);
        Ok(sym)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_lsb_first_across_words() {
        let data = [0b1010_0101u8, 0xFF, 0x00, 0x80, 0x01, 0, 0, 0];
        let mut br = BitReader::new(&data);
        assert_eq!(br.bits(4), 0b0101);
        assert_eq!(br.bits(4), 0b1010);
        assert_eq!(br.bits(8), 0xFF);
        assert_eq!(br.bits(8), 0);
        assert_eq!(br.bits(8), 0x80);
        assert_eq!(br.bit(), 1);
        assert_eq!(br.pos(), 33);
        assert!(!br.overrun());
        assert_eq!(br.bits(32), 0);
        assert_eq!(br.bits(32), 0);
        assert!(br.overrun());
        assert!(br.check().is_err());
    }

    #[test]
    fn huffman_tree_zero_is_four_bit_nibbles() {
        let tables = HuffTable::all();
        let data = [0x21u8, 0x43, 0, 0];
        let mut br = BitReader::new(&data);
        for expect in [1u8, 2, 3, 4] {
            assert_eq!(tables[0].symbol(&mut br).unwrap(), expect);
        }
    }

    #[test]
    fn every_code_round_trips() {
        let tables = HuffTable::all();
        for (i, table) in tables.iter().enumerate() {
            for sym in 0..16usize {
                let len = u32::from(HUFFMAN_LENGTHS[i][sym]);
                let code = HUFFMAN_CODES[i][sym];
                let bytes = (code << 3).to_le_bytes();
                let mut br = BitReader::new(&bytes);
                br.skip(3);
                assert_eq!(table.symbol(&mut br).unwrap() as usize, sym, "{i}/{sym}");
                assert_eq!(br.pos(), 3 + len as usize);
            }
        }
    }
}
