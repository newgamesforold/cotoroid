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

//! The Bink audio decoder, DCT and RDFT variants (FFmpeg
//! `libavcodec/binkaudio.c`; xoreos `Bink::BinkAudioTrack` as a cross-check).
//!
//! Samples are computed in float at full scale 1.0, blended across the block
//! overlap in float, and only then rounded to 16 bits (half to even, as
//! libswresample does), so they track FFmpeg's float output to within one
//! least significant bit.
//!
//! Float policy (ADR-0006): file decoding for presentation, not simulation
//! state, so the libm calls are allowed here.
#![allow(clippy::disallowed_methods)]

use super::bits::BitReader;
use super::data::CRITICAL_FREQS;
use super::dct::Dct3;
use super::rdft::{Rdft, RdftKind};
use super::{BikAudioTrack, BikError};

/// Most samples one frame's audio packet may yield (about 12 s of 44.1 kHz
/// stereo), whatever the packet declares. Real packets carry a frame's worth.
pub(crate) const MAX_PACKET_SAMPLES: usize = 1 << 20;
const FLAG_DCT: u16 = 0x1000;
const FLAG_STEREO: u16 = 0x2000;

const RLE_LENGTH_TAB: [usize; 16] = [2, 3, 4, 5, 6, 8, 9, 10, 11, 12, 13, 14, 15, 16, 32, 64];

#[derive(Debug)]
enum Transform {
    Rdft(Rdft),
    Dct(Dct3),
}

/// Decoder state of one audio track.
#[derive(Debug)]
pub(crate) struct AudioDecoder {
    /// Channels the transform works on (1 for RDFT, which interleaves itself).
    channels: usize,
    frame_len: usize,
    overlap_len: usize,
    block_size: usize,
    band_count: usize,
    /// `band_count + 1` even numbers (FFmpeg `bands`).
    bands: Vec<usize>,
    root: f32,
    first: bool,
    /// Last `overlap_len` samples of the previous block, per channel.
    prev: Vec<Vec<f32>>,
    /// Transform output per channel, `frame_len` floats (full scale 1.0).
    coeffs: Vec<Vec<f32>>,
    quant_table: [f32; 96],
    transform: Transform,
}

impl AudioDecoder {
    /// Builds the decoder and the public description of the track.
    pub(crate) fn new(
        index: usize,
        sample_rate: u16,
        flags: u16,
        id: u32,
    ) -> Result<(Self, BikAudioTrack), BikError> {
        let use_dct = flags & FLAG_DCT != 0;
        let out_channels: u16 = if flags & FLAG_STEREO != 0 { 2 } else { 1 };
        let mut rate = u32::from(sample_rate);
        if rate == 0 {
            return Err(BikError::Corrupt("audio sample rate is zero"));
        }
        let mut channels = usize::from(out_channels);
        let mut frame_len_bits: u32 = if rate < 22050 {
            9
        } else if rate < 44100 {
            10
        } else {
            11
        };
        if !use_dct {
            // RDFT audio already interleaves the samples correctly.
            rate *= channels as u32;
            frame_len_bits += channels.ilog2();
            channels = 1;
        }
        let frame_len = 1usize << frame_len_bits;
        let overlap_len = frame_len / 16;
        let block_size = (frame_len - overlap_len) * channels.min(2);
        let rate_half = rate.div_ceil(2) as usize;
        let sqrt_n = (frame_len as f64).sqrt();
        let root = if use_dct {
            frame_len as f64 / (sqrt_n * 32768.0)
        } else {
            2.0 / (sqrt_n * 32768.0)
        } as f32;
        let mut quant_table = [0f32; 96];
        for (i, q) in quant_table.iter_mut().enumerate() {
            // 0.066399999 / log10(e)
            *q = (i as f32 * 0.152_891_65_f32).exp() * root;
        }

        let mut band_count = 1usize;
        while band_count < 25 {
            if rate_half <= usize::from(CRITICAL_FREQS[band_count - 1]) {
                break;
            }
            band_count += 1;
        }
        let mut bands = vec![0usize; band_count + 1];
        bands[0] = 2;
        for i in 1..band_count {
            bands[i] = (usize::from(CRITICAL_FREQS[i - 1]) * frame_len / rate_half) & !1;
        }
        bands[band_count] = frame_len;

        let transform = if use_dct {
            Transform::Dct(Dct3::new(frame_len_bits))
        } else {
            Transform::Rdft(Rdft::new(frame_len_bits, RdftKind::DftC2r))
        };
        let info = BikAudioTrack {
            index,
            id,
            sample_rate: u32::from(sample_rate),
            channels: out_channels,
            use_dct,
            flags,
        };
        Ok((
            Self {
                channels,
                frame_len,
                overlap_len,
                block_size,
                band_count,
                bands,
                root,
                first: true,
                prev: vec![vec![0.0; overlap_len]; channels],
                coeffs: vec![vec![0.0; frame_len]; channels],
                quant_table,
                transform,
            },
            info,
        ))
    }

    /// The sample count a packet declares in its first word, capped at
    /// [`MAX_PACKET_SAMPLES`]; 0 for a packet too short to carry the word.
    pub(crate) fn declared_samples(packet: &[u8]) -> usize {
        let Some(word) = packet.get(..4) else {
            return 0;
        };
        let bytes = u32::from_le_bytes([word[0], word[1], word[2], word[3]]) as usize;
        (bytes / 2).min(MAX_PACKET_SAMPLES)
    }

    /// Decodes one frame's audio packet and appends the interleaved samples.
    pub(crate) fn decode_packet(
        &mut self,
        packet: &[u8],
        out: &mut Vec<i16>,
    ) -> Result<(), BikError> {
        if packet.len() < 4 {
            return Ok(());
        }
        // The first word is the byte count of the samples this packet yields. It
        // bounds the output: a hostile packet of cheap blocks cannot amplify
        // beyond what it declares (and `MAX_PACKET_SAMPLES`).
        let limit = Self::declared_samples(packet);
        let start = out.len();
        let mut br = BitReader::new(&packet[4..]);
        while br.pos() < br.total_bits() && out.len() - start < limit {
            self.block(&mut br)?;
            let ch = self.channels;
            for i in 0..self.block_size / ch {
                for c in 0..ch {
                    out.push(float_to_i16(self.coeffs[c][i]));
                }
            }
            // The next block starts on a 32-bit boundary.
            br.align32();
        }
        Ok(())
    }

    fn block(&mut self, br: &mut BitReader<'_>) -> Result<(), BikError> {
        if matches!(self.transform, Transform::Dct(_)) {
            br.skip(2);
        }
        for c in 0..self.channels {
            let mut coeffs = std::mem::take(&mut self.coeffs[c]);
            let r = self.read_coeffs(br, &mut coeffs);
            if r.is_ok() {
                match &mut self.transform {
                    Transform::Dct(dct) => {
                        coeffs[0] /= 0.5;
                        dct.calc(&mut coeffs);
                    }
                    Transform::Rdft(rdft) => rdft.calc(&mut coeffs),
                }
            }
            self.coeffs[c] = coeffs;
            r?;
        }
        br.check()?;

        let channels = self.channels;
        let count = self.overlap_len * channels;
        for c in 0..channels {
            if !self.first {
                for i in 0..self.overlap_len {
                    let j = c + i * channels;
                    let a = self.prev[c][i] * (count - j) as f32;
                    let b = self.coeffs[c][i] * j as f32;
                    self.coeffs[c][i] = (a + b) / count as f32;
                }
            }
            let start = self.frame_len - self.overlap_len;
            self.prev[c].copy_from_slice(&self.coeffs[c][start..]);
        }
        self.first = false;
        Ok(())
    }

    fn read_coeffs(&self, br: &mut BitReader<'_>, coeffs: &mut [f32]) -> Result<(), BikError> {
        coeffs[0] = read_float(br) * self.root;
        coeffs[1] = read_float(br) * self.root;

        let mut quant = [0f32; 26];
        for q in quant.iter_mut().take(self.band_count) {
            let value = br.bits(8) as usize;
            *q = self.quant_table[value.min(95)];
        }

        let mut k = 0usize;
        let mut q = quant[0];
        let frame_len = self.frame_len;
        let mut i = 2usize;
        while i < frame_len {
            let mut j = if br.bit() != 0 {
                i + RLE_LENGTH_TAB[br.bits(4) as usize] * 8
            } else {
                i + 8
            };
            j = j.min(frame_len);

            let width = br.bits(4);
            if width == 0 {
                coeffs[i..j].fill(0.0);
                i = j;
                while k < self.band_count && self.bands[k] < i {
                    q = quant[k];
                    k += 1;
                }
            } else {
                while i < j {
                    if k < self.band_count && self.bands[k] == i {
                        q = quant[k];
                        k += 1;
                    }
                    let coeff = br.bits(width);
                    coeffs[i] = if coeff != 0 {
                        if br.bit() != 0 {
                            -q * coeff as f32
                        } else {
                            q * coeff as f32
                        }
                    } else {
                        0.0
                    };
                    i += 1;
                }
            }
            br.check()?;
        }
        Ok(())
    }
}

/// A float stored as 5 bits of exponent, 23 bits of mantissa and a sign.
fn read_float(br: &mut BitReader<'_>) -> f32 {
    let power = br.bits(5);
    let mantissa = br.bits(23) as f32;
    // mantissa * 2^(power - 23); the exponent field is in 104..=135.
    let scale = f32::from_bits((127 + power - 23) << 23);
    let f = mantissa * scale;
    if br.bit() != 0 { -f } else { f }
}

/// Float (full scale 1.0) to 16 bits, rounding half to even as libswresample.
fn float_to_i16(v: f32) -> i16 {
    ((v * 32768.0).round_ties_even() as i32).clamp(-32768, 32767) as i16
}

#[cfg(test)]
impl AudioDecoder {
    /// Byte length of a packet (size word included) holding exactly `blocks`
    /// all-zero blocks.
    pub(crate) fn silent_packet_len(&self, blocks: usize) -> usize {
        let dct_bits = if matches!(self.transform, Transform::Dct(_)) {
            2
        } else {
            0
        };
        let per_channel = 58 + 8 * self.band_count + 5 * (self.frame_len - 2).div_ceil(8);
        let bits = dct_bits + self.channels * per_channel;
        4 + blocks * bits.div_ceil(32) * 4
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn float_layout() {
        // 5 bits power, 23 bits mantissa, 1 sign bit.
        let word: u64 = 23 | (5 << 5);
        assert_eq!(read_float(&mut BitReader::new(&word.to_le_bytes())), 5.0);
        let word: u64 = 2 | (0x40_0000 << 5) | (1u64 << 28);
        assert_eq!(read_float(&mut BitReader::new(&word.to_le_bytes())), -2.0);
    }

    #[test]
    fn rounding_is_half_to_even_and_clamps() {
        assert_eq!(float_to_i16(0.5 / 32768.0), 0);
        assert_eq!(float_to_i16(1.5 / 32768.0), 2);
        assert_eq!(float_to_i16(2.0), 32767);
        assert_eq!(float_to_i16(-2.0), -32768);
    }

    #[test]
    fn silent_packet_decodes_to_silence() {
        for flags in [0u16, FLAG_STEREO, FLAG_DCT, FLAG_DCT | FLAG_STEREO] {
            for rate in [11025u16, 22050, 44100] {
                let (mut dec, info) = AudioDecoder::new(0, rate, flags, 0).unwrap();
                assert_eq!(info.use_dct, flags & FLAG_DCT != 0);
                // Zero floats and zero widths give zero coefficients.
                let mut packet = vec![0u8; dec.silent_packet_len(3)];
                // The size word declares the three blocks, as a real packet does.
                let declared = (3 * dec.block_size * 2) as u32;
                packet[..4].copy_from_slice(&declared.to_le_bytes());
                let mut out = Vec::new();
                dec.decode_packet(&packet, &mut out).unwrap();
                assert_eq!(out.len(), 3 * dec.block_size);
                assert!(out.iter().all(|&s| s == 0), "{flags:x} {rate}");
            }
        }
    }

    #[test]
    fn hostile_packet_is_an_error_or_finishes() {
        let (mut dec, _) = AudioDecoder::new(0, 44100, FLAG_DCT, 0).unwrap();
        let packet = vec![0xFFu8; 4 + 40];
        let mut out = Vec::new();
        let _ = dec.decode_packet(&packet, &mut out);
    }
}
