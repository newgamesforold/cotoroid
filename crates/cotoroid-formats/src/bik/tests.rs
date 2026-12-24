// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Synthetic Bink files built by hand: no game content.

use super::*;

/// Writes bits LSB first, as the Bink bit stream reads them.
#[derive(Default)]
struct BitWriter {
    bytes: Vec<u8>,
    nbits: usize,
}

impl BitWriter {
    fn put(&mut self, value: u32, n: u32) {
        // Values wider than 32 bits are zero beyond bit 31.
        let mut extra = n.saturating_sub(32);
        while extra > 0 {
            let k = extra.min(32);
            self.put(0, k);
            extra -= k;
        }
        for i in 0..n.min(32) {
            if self.nbits.is_multiple_of(8) {
                self.bytes.push(0);
            }
            if (value >> i) & 1 != 0 {
                let last = self.bytes.len() - 1;
                self.bytes[last] |= 1 << (self.nbits % 8);
            }
            self.nbits += 1;
        }
    }

    fn pad_to(mut self, len: usize) -> Vec<u8> {
        self.bytes.resize(len.max(self.bytes.len()), 0);
        self.bytes
    }
}

struct Frame {
    audio: Vec<Vec<u8>>,
    video: Vec<u8>,
}

struct Spec {
    magic: [u8; 4],
    width: u32,
    height: u32,
    fps: (u32, u32),
    flags: u32,
    /// `(sample rate, flags)`
    audio: Vec<(u16, u16)>,
    frames: Vec<Frame>,
}

impl Spec {
    fn new(magic: &[u8; 4], width: u32, height: u32, frames: Vec<Frame>) -> Self {
        Self {
            magic: *magic,
            width,
            height,
            fps: (2997, 100),
            flags: 0,
            audio: Vec::new(),
            frames,
        }
    }

    fn build(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&self.magic);
        let put = |out: &mut Vec<u8>, v: u32| out.extend_from_slice(&v.to_le_bytes());
        put(&mut out, 0); // file size, patched below
        put(&mut out, self.frames.len() as u32);
        put(&mut out, 0); // largest frame, patched below
        put(&mut out, self.frames.len() as u32);
        put(&mut out, self.width);
        put(&mut out, self.height);
        put(&mut out, self.fps.0);
        put(&mut out, self.fps.1);
        put(&mut out, self.flags);
        put(&mut out, self.audio.len() as u32);
        for _ in &self.audio {
            put(&mut out, 0x1000); // max packet size, unused
        }
        for &(rate, flags) in &self.audio {
            out.extend_from_slice(&rate.to_le_bytes());
            out.extend_from_slice(&flags.to_le_bytes());
        }
        for i in 0..self.audio.len() {
            put(&mut out, 100 + i as u32);
        }
        let packets: Vec<Vec<u8>> = self
            .frames
            .iter()
            .map(|f| {
                let mut p = Vec::new();
                for a in &f.audio {
                    p.extend_from_slice(&(a.len() as u32).to_le_bytes());
                    p.extend_from_slice(a);
                }
                p.extend_from_slice(&f.video);
                p
            })
            .collect();
        let mut offset = out.len() + 4 * packets.len();
        for (i, p) in packets.iter().enumerate() {
            put(&mut out, offset as u32 | u32::from(i == 0));
            offset += p.len();
        }
        for p in &packets {
            out.extend_from_slice(p);
        }
        let total = out.len() as u32;
        out[4..8].copy_from_slice(&(total - 8).to_le_bytes());
        let largest = packets.iter().map(Vec::len).max().unwrap_or(0) as u32;
        out[12..16].copy_from_slice(&largest.to_le_bytes());
        out
    }
}

/// A 16x16 BIKi video packet: the top two 8x8 luma blocks are filled with
/// 0xAB, everything else is skipped (black).
fn fill_packet() -> Vec<u8> {
    let mut w = BitWriter::default();
    w.put(0, 32); // revision i: 32 bits before the planes
    // Y plane: Huffman selections of the sources (all tree 0).
    for _ in 0..2 {
        w.put(0, 4); // block types, sub block types
    }
    w.put(0, 16 * 4); // high-nibble trees of the colours
    for _ in 0..4 {
        w.put(0, 4); // colours, patterns, x and y offsets
    }
    w.put(0, 4); // runs
    // Block row 0.
    w.put(2, 10); // two block types
    w.put(1, 1); // all the same
    w.put(6, 4); // fill
    w.put(0, 10); // no sub block types
    w.put(2, 10); // two colours
    w.put(1, 1); // all the same
    w.put(0xA, 4); // high nibble
    w.put(0xB, 4); // low nibble
    w.put(0, 10 * 6); // patterns, x, y, intra DC, inter DC, runs
    // Block row 1: nothing new (blocks skipped).
    w.put(0, 10 * 9);
    // Everything after is zero bits: empty chroma planes of skipped blocks.
    w.pad_to(256)
}

fn silent_packet() -> Vec<u8> {
    vec![0u8; 256]
}

fn two_frame_movie() -> Vec<u8> {
    Spec::new(
        b"BIKi",
        16,
        16,
        vec![
            Frame {
                audio: vec![],
                video: fill_packet(),
            },
            Frame {
                audio: vec![],
                video: silent_packet(),
            },
        ],
    )
    .build()
}

#[test]
fn header_and_index_parse() {
    let mut spec = Spec::new(
        b"BIKh",
        640,
        272,
        vec![
            Frame {
                audio: vec![vec![0; 8], vec![0; 12]],
                video: vec![0; 20],
            },
            Frame {
                audio: vec![vec![], vec![]],
                video: vec![0; 4],
            },
            Frame {
                audio: vec![vec![0; 4], vec![0; 4]],
                video: vec![],
            },
        ],
    );
    spec.flags = VIDEO_FLAG_ALPHA;
    spec.audio = vec![(44100, 0x7000), (22050, 0x0000)];
    let movie = BikMovie::parse(spec.build()).unwrap();
    let h = movie.header();
    assert_eq!(h.revision, b'h');
    assert_eq!((h.width, h.height, h.frame_count), (640, 272, 3));
    assert_eq!((h.fps_num, h.fps_den), (2997, 100));
    assert!(h.has_alpha);
    assert_eq!(h.audio_tracks.len(), 2);
    assert_eq!(h.audio_tracks[0].sample_rate, 44100);
    assert_eq!(h.audio_tracks[0].channels, 2);
    assert!(h.audio_tracks[0].use_dct);
    assert_eq!(h.audio_tracks[1].sample_rate, 22050);
    assert_eq!(h.audio_tracks[1].channels, 1);
    assert!(!h.audio_tracks[1].use_dct);
    assert_eq!(h.audio_tracks[1].id, 101);
    assert_eq!(movie.frames().len(), 3);
    assert!(movie.frames()[0].keyframe);
    assert!(!movie.frames()[1].keyframe);
    assert_eq!(movie.frames()[0].size, 8 + 4 + 12 + 4 + 20);
    assert_eq!(movie.frames()[1].size, 8 + 4);
    let last = movie.frames()[2];
    assert_eq!(
        u64::from(last.offset) + u64::from(last.size),
        spec.build().len() as u64
    );
    // 3 frames at 29.97 fps.
    assert_eq!(movie.duration_millis(), 3 * 1000 * 100 / 2997);
}

#[test]
fn fill_block_frame_decodes() {
    let mut dec = BikDecoder::new(two_frame_movie()).unwrap();
    let (frame, audio) = dec.next_frame().unwrap().unwrap();
    assert!(audio.is_empty());
    assert_eq!((frame.width, frame.height), (16, 16));
    assert_eq!((frame.stride_y, frame.stride_uv), (16, 8));
    assert_eq!(frame.y.len(), 256);
    assert_eq!(frame.u.len(), 64);
    assert_eq!(frame.v.len(), 64);
    assert!(frame.a.is_none());
    assert!(frame.y[..128].iter().all(|&p| p == 0xAB));
    assert!(frame.y[128..].iter().all(|&p| p == 0));
    // The chroma planes read no new values, so (as in the original decoder)
    // they reuse what the bundles still hold from the luma plane.
    assert!(frame.u.iter().chain(&frame.v).all(|&p| p == 0xAB));
    // The second frame skips every block: it repeats the first.
    let (frame2, _) = dec.next_frame().unwrap().unwrap();
    assert_eq!(frame2.y, frame.y);
    assert!(dec.next_frame().unwrap().is_none());
    assert_eq!(dec.next_index(), 2);
    // Rewind starts over from a blank state.
    dec.rewind().unwrap();
    let (again, _) = dec.next_frame().unwrap().unwrap();
    assert_eq!(again, frame);
}

#[test]
fn odd_sizes_are_cropped() {
    for (w, h) in [(1u32, 1u32), (17, 9), (33, 31), (100, 20)] {
        let movie = Spec::new(
            b"BIKi",
            w,
            h,
            vec![Frame {
                audio: vec![],
                video: vec![0u8; 4096],
            }],
        )
        .build();
        let mut dec = BikDecoder::new(movie).unwrap();
        let (f, _) = dec.next_frame().unwrap().unwrap();
        assert_eq!(f.y.len(), (w * h) as usize, "{w}x{h}");
        let (cw, ch) = (w.div_ceil(2) as usize, h.div_ceil(2) as usize);
        assert_eq!(f.u.len(), cw * ch);
        assert_eq!(f.stride_uv, cw);
        assert_eq!(f.chroma_height(), ch);
    }
}

#[test]
fn alpha_plane_is_returned() {
    let mut spec = Spec::new(
        b"BIKi",
        16,
        16,
        vec![Frame {
            audio: vec![],
            video: vec![0u8; 1024],
        }],
    );
    spec.flags = VIDEO_FLAG_ALPHA;
    let mut dec = BikDecoder::new(spec.build()).unwrap();
    let (f, _) = dec.next_frame().unwrap().unwrap();
    assert_eq!(f.a.as_ref().map(Vec::len), Some(256));
}

#[test]
fn audio_packets_come_back_per_track() {
    let probe = |rate, flags| AudioDecoder::new(0, rate, flags, 0).unwrap().0;
    // The size word declares the samples, as it does in a real packet.
    let dct = probe(44100, 0x3000);
    let dct_packet = counted_packet(&dct, 2, 2 * 1920 * 2);
    let rdft = probe(22050, 0x0000);
    let rdft_packet = counted_packet(&rdft, 2, 2 * 960);
    let mut spec = Spec::new(
        b"BIKi",
        16,
        16,
        vec![
            Frame {
                // 4 bytes of sample count, then two silent blocks.
                audio: vec![dct_packet, vec![]],
                video: silent_packet(),
            },
            Frame {
                audio: vec![vec![], rdft_packet],
                video: silent_packet(),
            },
        ],
    );
    spec.audio = vec![(44100, 0x3000), (22050, 0x0000)];
    let mut dec = BikDecoder::new(spec.build()).unwrap();
    let (_, pcm) = dec.next_frame().unwrap().unwrap();
    assert_eq!(pcm.len(), 2);
    // DCT stereo at 44.1 kHz: block = (2048 - 128) * 2 samples.
    assert_eq!(pcm[0].len(), 2 * 1920 * 2);
    assert!(!pcm[0].is_empty());
    assert!(pcm[0].iter().all(|&s| s == 0));
    assert!(pcm[1].is_empty());
    let (_, pcm) = dec.next_frame().unwrap().unwrap();
    assert!(pcm[0].is_empty());
    // RDFT mono at 22.05 kHz: frame 1024, overlap 64.
    assert_eq!(pcm[1].len(), 2 * 960);
    assert!(!pcm[1].is_empty());
}

#[test]
fn decoder_is_send() {
    fn is_send<T: Send>() {}
    is_send::<BikDecoder>();
    is_send::<BikMovie>();
}

#[test]
fn header_errors() {
    let good = two_frame_movie();
    assert!(BikMovie::parse(good.clone()).is_ok());

    assert_eq!(
        BikMovie::parse(Vec::new()).unwrap_err(),
        BikError::Truncated("magic")
    );
    let mut bad = good.clone();
    bad[..4].copy_from_slice(b"RIFF");
    assert_eq!(
        BikMovie::parse(bad).unwrap_err(),
        BikError::BadMagic(*b"RIFF")
    );
    let mut bad = good.clone();
    bad[..4].copy_from_slice(b"KB2i");
    assert!(matches!(BikMovie::parse(bad), Err(BikError::Bink2(_))));
    for rev in *b"bdkaz" {
        let mut bad = good.clone();
        bad[3] = rev;
        assert_eq!(
            BikMovie::parse(bad).unwrap_err(),
            BikError::UnsupportedRevision(char::from(rev))
        );
    }
    // Every strict prefix of a valid file is an error, not a panic.
    for len in 0..good.len() {
        let r = BikMovie::parse(good[..len].to_vec());
        if let Ok(m) = r {
            // Only when the index still fits; decoding must then not panic.
            let _ = m
                .decoder()
                .map(|mut d| while let Ok(Some(_)) = d.next_frame() {});
        }
    }
    // Zero and absurd sizes.
    let patch = |at: usize, v: u32| {
        let mut b = good.clone();
        b[at..at + 4].copy_from_slice(&v.to_le_bytes());
        BikMovie::parse(b).unwrap_err()
    };
    assert_eq!(
        patch(20, 0),
        BikError::BadHeader("video dimensions out of range")
    );
    assert_eq!(
        patch(24, 0),
        BikError::BadHeader("video dimensions out of range")
    );
    assert_eq!(
        patch(20, 0x1000_0000),
        BikError::BadHeader("video dimensions out of range")
    );
    assert_eq!(
        patch(24, MAX_DIMENSION + 1),
        BikError::BadHeader("video dimensions out of range")
    );
    assert_eq!(patch(28, 0), BikError::BadHeader("frame rate is zero"));
    assert_eq!(patch(32, 0), BikError::BadHeader("frame rate is zero"));
    assert_eq!(patch(8, 0), BikError::BadHeader("no frames"));
    assert_eq!(
        patch(12, u32::MAX),
        BikError::BadHeader("largest frame is bigger than the file")
    );
    assert_eq!(
        patch(40, MAX_AUDIO_TRACKS + 1),
        BikError::BadHeader("too many audio tracks")
    );
    // A frame count the data cannot hold.
    assert_eq!(
        patch(8, u32::MAX),
        BikError::BadFrameIndex("index does not fit in the file")
    );
    assert_eq!(
        patch(8, 1_000_000),
        BikError::BadFrameIndex("index does not fit in the file")
    );
}

#[test]
fn frame_index_errors() {
    let good = two_frame_movie();
    // Index starts at 44; patch the second offset to precede the first.
    let mut bad = good.clone();
    bad[48..52].copy_from_slice(&50u32.to_le_bytes());
    assert!(matches!(
        BikMovie::parse(bad),
        Err(BikError::BadFrameIndex(_))
    ));
    // Offset beyond the end of the file.
    let mut bad = good.clone();
    bad[48..52].copy_from_slice(&0x7FFF_FFF0u32.to_le_bytes());
    assert!(matches!(
        BikMovie::parse(bad),
        Err(BikError::BadFrameIndex(_))
    ));
    // First frame inside the header.
    let mut bad = good;
    bad[44..48].copy_from_slice(&0u32.to_le_bytes());
    assert!(matches!(
        BikMovie::parse(bad),
        Err(BikError::BadFrameIndex(_))
    ));
}

#[test]
fn audio_packet_longer_than_the_frame_is_an_error() {
    let mut spec = Spec::new(
        b"BIKi",
        16,
        16,
        vec![Frame {
            audio: vec![vec![0u8; 8]],
            video: silent_packet(),
        }],
    );
    spec.audio = vec![(44100, 0x1000)];
    let mut bytes = spec.build();
    // The audio length word is the first word of the frame packet.
    let off = u32::from_le_bytes(bytes[56..60].try_into().unwrap()) as usize & !1;
    bytes[off..off + 4].copy_from_slice(&0xFFFF_FFF0u32.to_le_bytes());
    let mut dec = BikDecoder::new(bytes).unwrap();
    assert_eq!(
        dec.next_frame().unwrap_err(),
        BikError::Corrupt("audio packet too big for the frame")
    );
    // The decoder moved on.
    assert!(dec.next_frame().unwrap().is_none());
}

#[test]
fn garbage_video_never_panics() {
    // Deterministic pseudo-random packets of many sizes through every revision.
    let mut state = 0x1234_5678u32;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state
    };
    for rev in *b"fghi" {
        for round in 0..60u32 {
            let len = 4 + (next() % 3000) as usize;
            let video: Vec<u8> = (0..len)
                .map(|_| {
                    // Mix zero runs and noise so deeper paths are reached.
                    if round % 3 == 0 {
                        next() as u8 & 0x0F
                    } else {
                        next() as u8
                    }
                })
                .collect();
            let (w, h) = (8 + next() % 90, 8 + next() % 70);
            let mut spec = Spec::new(
                &[b'B', b'I', b'K', rev],
                w,
                h,
                vec![Frame {
                    audio: vec![],
                    video,
                }],
            );
            spec.flags = if round % 5 == 0 { VIDEO_FLAG_ALPHA } else { 0 };
            if let Ok(mut dec) = BikDecoder::new(spec.build()) {
                let _ = dec.next_frame();
            }
        }
    }
}

#[test]
fn garbage_audio_never_panics() {
    let mut state = 0x9E37_79B9u32;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state
    };
    for flags in [0u16, 0x2000, 0x1000, 0x3000] {
        for round in 0..40 {
            let len = 4 + (next() % 4000) as usize;
            let packet: Vec<u8> = (0..len)
                .map(|_| {
                    if round % 2 == 0 {
                        next() as u8
                    } else {
                        next() as u8 & 0x1F
                    }
                })
                .collect();
            let mut spec = Spec::new(
                b"BIKi",
                16,
                16,
                vec![Frame {
                    audio: vec![packet],
                    video: silent_packet(),
                }],
            );
            spec.audio = vec![(8000 + (next() % 50000) as u16, flags)];
            if let Ok(mut dec) = BikDecoder::new(spec.build()) {
                let _ = dec.next_frame();
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Audit items A5 and A11.
// ---------------------------------------------------------------------------

/// A silent packet of `blocks` blocks whose size word declares `samples`
/// 16-bit samples.
fn counted_packet(dec: &AudioDecoder, blocks: usize, samples: u32) -> Vec<u8> {
    let mut p = vec![0u8; dec.silent_packet_len(blocks)];
    p[..4].copy_from_slice(&(samples * 2).to_le_bytes());
    p
}

#[test]
fn a5_declared_sample_count_bounds_the_output() {
    let mut dec = AudioDecoder::new(0, 44100, 0x3000, 0).unwrap().0;
    // DCT stereo at 44.1 kHz: 3840 samples a block.
    let block = 3840u32;
    // Five blocks of data, but the word declares two: two come out.
    let packet = counted_packet(&dec, 5, 2 * block);
    let mut out = Vec::new();
    dec.decode_packet(&packet, &mut out).unwrap();
    assert_eq!(out.len(), 2 * block as usize);
    // A word that matches the data decodes everything, as before.
    let mut dec = AudioDecoder::new(0, 44100, 0x3000, 0).unwrap().0;
    let packet = counted_packet(&dec, 3, 3 * block);
    let mut out = Vec::new();
    dec.decode_packet(&packet, &mut out).unwrap();
    assert_eq!(out.len(), 3 * block as usize);
}

#[test]
fn a5_a_huge_declared_count_is_still_capped() {
    // Mono 8 kHz RDFT: 480-sample blocks from about 60 bytes each.
    let mut dec = AudioDecoder::new(0, 8000, 0x0000, 0).unwrap().0;
    let blocks = 4000;
    let mut packet = vec![0u8; dec.silent_packet_len(blocks)];
    packet[..4].copy_from_slice(&0xFFFF_FFF0u32.to_le_bytes());
    let mut out = Vec::new();
    dec.decode_packet(&packet, &mut out).unwrap();
    assert!(out.len() > 1000, "decoded something: {}", out.len());
    assert!(out.len() <= (1 << 20) + 4096, "capped: {}", out.len());
}

/// A one-frame stereo DCT movie whose audio packet is cut off mid-block, so
/// the audio decoder reports an error, and whose video is a valid fill frame.
fn broken_audio_movie() -> Vec<u8> {
    let dec = AudioDecoder::new(0, 44100, 0x3000, 0).unwrap().0;
    let mut audio = counted_packet(&dec, 2, 2 * 3840);
    // Keep the first block and half of the second.
    let one = dec.silent_packet_len(1);
    audio.truncate(one + (dec.silent_packet_len(2) - one) / 2);
    let mut spec = Spec::new(
        b"BIKi",
        16,
        16,
        vec![
            Frame {
                audio: vec![audio],
                video: fill_packet(),
            },
            Frame {
                audio: vec![vec![]],
                video: silent_packet(),
            },
        ],
    );
    spec.audio = vec![(44100, 0x3000)];
    spec.build()
}

#[test]
fn a11c_an_audio_error_keeps_the_video_frame_and_the_audio_clock() {
    let mut dec = BikDecoder::new(broken_audio_movie()).unwrap();
    let (frame, pcm) = dec
        .next_frame()
        .expect("the frame survives its audio error")
        .unwrap();
    assert_eq!(frame.y[0], 0xAB, "the video of the frame decoded");
    // The declared two blocks, with the lost one as silence.
    assert_eq!(pcm[0].len(), 2 * 3840);
    assert!(pcm[0][3840..].iter().all(|&s| s == 0));
    assert_eq!(dec.audio_errors(), 1);
    // The decoder carries on with the next frame.
    assert!(dec.next_frame().unwrap().is_some());
}

#[test]
fn a11a_a_tiny_file_does_not_allocate_the_frame_buffers_up_front() {
    let spec = Spec::new(
        b"BIKi",
        MAX_DIMENSION,
        MAX_DIMENSION,
        vec![Frame {
            audio: vec![],
            video: silent_packet(),
        }],
    );
    let bytes = spec.build();
    assert!(bytes.len() < 400);
    let dec = BikDecoder::new(bytes).unwrap();
    assert_eq!(dec.video.allocated_bytes(), 0);
}

#[test]
fn a11a_the_buffers_appear_on_the_first_frame_and_output_is_unchanged() {
    let mut dec = BikDecoder::new(two_frame_movie()).unwrap();
    assert_eq!(dec.video.allocated_bytes(), 0);
    let (f, _) = dec.next_frame().unwrap().unwrap();
    assert!(dec.video.allocated_bytes() > 0);
    assert_eq!(f.y[0], 0xAB);
    assert_eq!(f.y[7 * 16 + 15], 0xAB);
    assert_eq!(f.y[8 * 16], 0);
}

#[test]
fn garbage_audio_and_later_frames_never_panic() {
    // Several frames in a row, each with noisy audio and video, through every
    // revision and audio transform: state carried between frames (overlap,
    // previous picture) is exercised, and the output stays bounded.
    let mut state = 0xC0FF_EE11u32;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state
    };
    for rev in *b"fghi" {
        for flags in [0u16, 0x2000, 0x1000, 0x3000] {
            for round in 0..6 {
                let frames: Vec<Frame> = (0..6)
                    .map(|_| {
                        let noise = |next: &mut dyn FnMut() -> u32, len: usize, mask: u8| {
                            (0..len).map(|_| next() as u8 & mask).collect::<Vec<u8>>()
                        };
                        let mask = if round % 2 == 0 { 0xFF } else { 0x0F };
                        let alen = 4 + (next() % 1500) as usize;
                        let vlen = 8 + (next() % 1500) as usize;
                        Frame {
                            audio: vec![noise(&mut next, alen, mask)],
                            video: noise(&mut next, vlen, mask),
                        }
                    })
                    .collect();
                let mut spec = Spec::new(
                    &[b'B', b'I', b'K', rev],
                    8 + next() % 60,
                    8 + next() % 60,
                    frames,
                );
                spec.audio = vec![(8000 + (next() % 50000) as u16, flags)];
                let Ok(mut dec) = BikDecoder::new(spec.build()) else {
                    continue;
                };
                let mut frames_seen = 0;
                while let Ok(step) = dec.next_frame() {
                    let Some((_, pcm)) = step else { break };
                    frames_seen += 1;
                    assert!(pcm[0].len() <= audio::MAX_PACKET_SAMPLES + 8192);
                }
                assert!(frames_seen <= 6);
            }
        }
    }
}
