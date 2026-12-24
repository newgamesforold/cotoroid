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

#![allow(clippy::needless_range_loop)]

//! Bink 1 videos (`.bik`): header, frame index and a frame-by-frame decoder
//! for video (revisions `f` to `i`, with or without alpha) and for the DCT and
//! RDFT audio tracks.
//!
//! The decoder owns its data (an `Arc<[u8]>`), is `Send` and does no I/O, so a
//! worker thread can own it. [`BikDecoder::next_frame`] returns the next video
//! frame as planar 4:2:0 and, for each audio track, the interleaved 16-bit
//! samples the frame's packet carried. Nothing here depends on the clock; the
//! caller paces frames by [`BikHeader::fps_num`] / [`BikHeader::fps_den`].
//!
//! Untrusted input: every read is bounds-checked, sizes are capped
//! ([`MAX_DIMENSION`], frame and track counts against the data length), and a
//! bad stream is a [`BikError`], never a panic.
//!
//! Not supported (xoreos does not either): revisions before `f` (`b`, `d`),
//! revision `k`, and Bink 2 (`KB2*`).

mod audio;
mod bits;
mod data;
mod dct;
mod rdft;
mod video;

use std::sync::Arc;

use thiserror::Error;

pub use video::YuvFrame;

use audio::AudioDecoder;
use video::VideoDecoder;

/// Largest width or height accepted.
pub const MAX_DIMENSION: u32 = 4096;
/// Most audio tracks accepted.
pub const MAX_AUDIO_TRACKS: u32 = 32;

const VIDEO_FLAG_ALPHA: u32 = 0x0010_0000;
const FIXED_HEADER_LEN: usize = 44;

/// Why a Bink file could not be read or decoded.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum BikError {
    #[error("not a Bink file (magic {0:?})")]
    BadMagic([u8; 4]),
    #[error("Bink 2 ({0}) is not supported")]
    Bink2(String),
    #[error("Bink revision {0:?} is not supported")]
    UnsupportedRevision(char),
    #[error("truncated Bink data: {0}")]
    Truncated(&'static str),
    #[error("invalid Bink header: {0}")]
    BadHeader(&'static str),
    #[error("Bink frame index is invalid: {0}")]
    BadFrameIndex(&'static str),
    #[error("corrupt Bink stream: {0}")]
    Corrupt(&'static str),
}

/// One audio track as the header describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BikAudioTrack {
    /// Position in the header.
    pub index: usize,
    /// The track id stored in the header.
    pub id: u32,
    /// Samples per second per channel of the decoded PCM.
    pub sample_rate: u32,
    /// Channels of the decoded PCM (1 or 2); samples are interleaved.
    pub channels: u16,
    /// True for the DCT codec, false for RDFT.
    pub use_dct: bool,
    /// The raw flags word.
    pub flags: u16,
}

/// The file header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BikHeader {
    /// Revision letter of the FourCC (`b'f'` to `b'i'`).
    pub revision: u8,
    pub width: u32,
    pub height: u32,
    pub frame_count: u32,
    pub fps_num: u32,
    pub fps_den: u32,
    /// The raw video flags word.
    pub flags: u32,
    pub has_alpha: bool,
    /// Size in bytes of the largest frame packet.
    pub largest_frame_size: u32,
    pub audio_tracks: Vec<BikAudioTrack>,
}

impl BikHeader {
    /// Frames per second as a float (for display; pace with the integers).
    pub fn fps(&self) -> f64 {
        f64::from(self.fps_num) / f64::from(self.fps_den)
    }

    /// Length of the video in milliseconds, rounded down.
    pub fn duration_millis(&self) -> u64 {
        let num = u128::from(self.frame_count) * 1000 * u128::from(self.fps_den);
        (num / u128::from(self.fps_num.max(1))) as u64
    }
}

/// One entry of the frame index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BikFrameEntry {
    /// Byte offset of the frame packet in the file.
    pub offset: u32,
    /// Size of the packet (audio packets then video).
    pub size: u32,
    pub keyframe: bool,
}

/// A parsed file: header and frame index over the owned bytes.
#[derive(Debug, Clone)]
pub struct BikMovie {
    data: Arc<[u8]>,
    header: BikHeader,
    frames: Vec<BikFrameEntry>,
}

fn le32(d: &[u8], at: usize) -> Result<u32, BikError> {
    d.get(at..at + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .ok_or(BikError::Truncated("header"))
}

fn le16(d: &[u8], at: usize) -> Result<u16, BikError> {
    d.get(at..at + 2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .ok_or(BikError::Truncated("header"))
}

impl BikMovie {
    /// Parses the header and the frame index.
    pub fn parse(bytes: impl Into<Arc<[u8]>>) -> Result<Self, BikError> {
        let data: Arc<[u8]> = bytes.into();
        let d: &[u8] = &data;
        if d.len() < 4 {
            return Err(BikError::Truncated("magic"));
        }
        let magic = [d[0], d[1], d[2], d[3]];
        if &magic[..3] == b"KB2" {
            return Err(BikError::Bink2(
                String::from_utf8_lossy(&magic).into_owned(),
            ));
        }
        if &magic[..3] != b"BIK" {
            return Err(BikError::BadMagic(magic));
        }
        let revision = magic[3];
        if !matches!(revision, b'f' | b'g' | b'h' | b'i') {
            return Err(BikError::UnsupportedRevision(char::from(revision)));
        }
        if d.len() < FIXED_HEADER_LEN {
            return Err(BikError::Truncated("header"));
        }

        let frame_count = le32(d, 8)?;
        let largest_frame_size = le32(d, 12)?;
        if u64::from(largest_frame_size) > d.len() as u64 {
            return Err(BikError::BadHeader("largest frame is bigger than the file"));
        }
        // Offset 16 repeats the frame count (FFmpeg skips it).
        let width = le32(d, 20)?;
        let height = le32(d, 24)?;
        let fps_num = le32(d, 28)?;
        let fps_den = le32(d, 32)?;
        let flags = le32(d, 36)?;
        let audio_count = le32(d, 40)?;

        if width == 0 || height == 0 || width > MAX_DIMENSION || height > MAX_DIMENSION {
            return Err(BikError::BadHeader("video dimensions out of range"));
        }
        if fps_num == 0 || fps_den == 0 {
            return Err(BikError::BadHeader("frame rate is zero"));
        }
        if frame_count == 0 {
            return Err(BikError::BadHeader("no frames"));
        }
        if audio_count > MAX_AUDIO_TRACKS {
            return Err(BikError::BadHeader("too many audio tracks"));
        }

        let mut pos = FIXED_HEADER_LEN;
        let mut audio_tracks = Vec::new();
        if audio_count > 0 {
            let n = audio_count as usize;
            // Per track: max packet size (skipped), then rate and flags, then ids.
            let rates_at = pos + 4 * n;
            let ids_at = rates_at + 4 * n;
            for i in 0..n {
                let rate = le16(d, rates_at + 4 * i)?;
                let aflags = le16(d, rates_at + 4 * i + 2)?;
                let id = le32(d, ids_at + 4 * i)?;
                let (_, info) = AudioDecoder::new(i, rate, aflags, id)?;
                audio_tracks.push(info);
            }
            pos = ids_at + 4 * n;
        }

        // The index needs 4 bytes per frame; refuse counts the file cannot hold.
        let index_len = (frame_count as usize)
            .checked_mul(4)
            .ok_or(BikError::BadFrameIndex("frame count overflows"))?;
        if pos.checked_add(index_len).is_none_or(|end| end > d.len()) {
            return Err(BikError::BadFrameIndex("index does not fit in the file"));
        }
        let mut offsets = Vec::with_capacity(frame_count as usize);
        let mut keys = Vec::with_capacity(frame_count as usize);
        for i in 0..frame_count as usize {
            let raw = le32(d, pos + 4 * i)?;
            offsets.push(raw & !1);
            keys.push(raw & 1 != 0);
        }
        let mut frames = Vec::with_capacity(offsets.len());
        for i in 0..offsets.len() {
            let start = offsets[i];
            let end = offsets.get(i + 1).copied().unwrap_or(d.len() as u32);
            if (d.len() as u64) > u64::from(u32::MAX) {
                return Err(BikError::BadFrameIndex("file too large"));
            }
            if end <= start {
                return Err(BikError::BadFrameIndex("offsets are not increasing"));
            }
            if end as usize > d.len() || (start as usize) < pos + index_len {
                return Err(BikError::BadFrameIndex("frame lies outside the file"));
            }
            frames.push(BikFrameEntry {
                offset: start,
                size: end - start,
                keyframe: keys[i],
            });
        }

        Ok(Self {
            header: BikHeader {
                revision,
                width,
                height,
                frame_count,
                fps_num,
                fps_den,
                flags,
                has_alpha: flags & VIDEO_FLAG_ALPHA != 0,
                largest_frame_size,
                audio_tracks,
            },
            data,
            frames,
        })
    }

    pub fn header(&self) -> &BikHeader {
        &self.header
    }

    /// The frame index.
    pub fn frames(&self) -> &[BikFrameEntry] {
        &self.frames
    }

    /// Length of the video in milliseconds.
    pub fn duration_millis(&self) -> u64 {
        self.header.duration_millis()
    }

    /// A fresh decoder positioned at the first frame, sharing these bytes.
    pub fn decoder(&self) -> Result<BikDecoder, BikError> {
        BikDecoder::from_movie(self.clone())
    }

    /// Splits a frame packet into one packet per audio track and the video
    /// packet.
    fn split_packet(&self, index: usize) -> Result<(Vec<&[u8]>, &[u8]), BikError> {
        let entry = self.frames.get(index).ok_or(BikError::Truncated("frame"))?;
        let packet = &self.data[entry.offset as usize..(entry.offset + entry.size) as usize];
        let mut pos = 0usize;
        let mut audio = Vec::with_capacity(self.header.audio_tracks.len());
        for _ in &self.header.audio_tracks {
            let len =
                le32(packet, pos).map_err(|_| BikError::Corrupt("audio packet header"))? as usize;
            pos += 4;
            let end = pos
                .checked_add(len)
                .filter(|&e| e <= packet.len())
                .ok_or(BikError::Corrupt("audio packet too big for the frame"))?;
            audio.push(&packet[pos..end]);
            pos = end;
        }
        Ok((audio, &packet[pos..]))
    }
}

/// Frame-by-frame decoder owning the file data. `Send`, so a worker thread
/// can own it.
#[derive(Debug)]
pub struct BikDecoder {
    movie: BikMovie,
    video: VideoDecoder,
    audio: Vec<AudioDecoder>,
    next: usize,
    audio_errors: u64,
}

impl BikDecoder {
    /// Parses `bytes` and builds a decoder at the first frame.
    pub fn new(bytes: impl Into<Arc<[u8]>>) -> Result<Self, BikError> {
        Self::from_movie(BikMovie::parse(bytes)?)
    }

    fn from_movie(movie: BikMovie) -> Result<Self, BikError> {
        let h = &movie.header;
        let video = VideoDecoder::new(h.width, h.height, h.revision, h.has_alpha)?;
        let mut audio = Vec::with_capacity(h.audio_tracks.len());
        for t in &h.audio_tracks {
            let rate =
                u16::try_from(t.sample_rate).map_err(|_| BikError::Corrupt("audio sample rate"))?;
            audio.push(AudioDecoder::new(t.index, rate, t.flags, t.id)?.0);
        }
        Ok(Self {
            movie,
            video,
            audio,
            next: 0,
            audio_errors: 0,
        })
    }

    pub fn header(&self) -> &BikHeader {
        self.movie.header()
    }

    /// Audio packets that failed to decode so far. The frame's picture still
    /// comes back and the lost samples are silence, so a failure is counted
    /// here rather than returned.
    pub const fn audio_errors(&self) -> u64 {
        self.audio_errors
    }

    pub fn movie(&self) -> &BikMovie {
        &self.movie
    }

    /// Index of the frame [`next_frame`](Self::next_frame) will decode.
    pub fn next_index(&self) -> usize {
        self.next
    }

    /// Decodes the next frame: the video and, per audio track (in header
    /// order), the interleaved samples of that frame's audio packet (empty
    /// when the packet carried none). `Ok(None)` after the last frame. After
    /// an error the decoder moves on to the following frame. A damaged audio packet is not
    /// an error of the frame: see [`audio_errors`](Self::audio_errors).
    #[allow(clippy::type_complexity)]
    pub fn next_frame(&mut self) -> Result<Option<(YuvFrame, Vec<Vec<i16>>)>, BikError> {
        if self.next >= self.movie.frames.len() {
            return Ok(None);
        }
        let index = self.next;
        self.next += 1;
        let (audio_packets, video_packet) = self.movie.split_packet(index)?;
        let mut pcm = Vec::with_capacity(self.audio.len());
        for (dec, packet) in self.audio.iter_mut().zip(audio_packets) {
            let mut out = Vec::new();
            if dec.decode_packet(packet, &mut out).is_err() {
                // Keep the picture and the audio clock: the blocks that decoded
                // stay, the rest of the declared samples are silence.
                self.audio_errors += 1;
                let declared = AudioDecoder::declared_samples(packet);
                if out.len() < declared {
                    out.resize(declared, 0);
                }
            }
            pcm.push(out);
        }
        let frame = self.video.decode(video_packet)?;
        Ok(Some((frame, pcm)))
    }

    /// Goes back to the first frame, resetting all decoder state.
    pub fn rewind(&mut self) -> Result<(), BikError> {
        *self = Self::from_movie(self.movie.clone())?;
        Ok(())
    }

    /// Alias of [`rewind`](Self::rewind).
    pub fn seek_to_start(&mut self) -> Result<(), BikError> {
        self.rewind()
    }
}

#[cfg(test)]
mod tests;
