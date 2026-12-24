// SPDX-License-Identifier: GPL-3.0-or-later

//! Fuzz target: arbitrary bytes into the Bink reader and decoder. Parsing and
//! decoding frames must not panic or overflow; a decoded frame has the size
//! the header promised.
//!
//! Two paths: the raw bytes as a file (mostly dies in the header check), and
//! the bytes wrapped in a valid synthetic header, so the video decoder, the
//! audio decoder (all four transforms) and frames after the first are reached.

#![no_main]

use cotoroid_formats::bik::BikDecoder;
use libfuzzer_sys::fuzz_target;

/// Frames decoded per case: enough to reach inter-frame and audio-overlap
/// state, few enough to stay fast.
const FRAMES: usize = 8;

fn decode_all(bytes: &[u8]) {
    let Ok(mut dec) = BikDecoder::new(bytes) else {
        return;
    };
    let h = dec.header().clone();
    let _ = h.duration_millis();
    for _ in 0..FRAMES {
        match dec.next_frame() {
            Ok(Some((frame, pcm))) => {
                assert_eq!((frame.width, frame.height), (h.width, h.height));
                assert_eq!(frame.y.len(), (h.width * h.height) as usize);
                assert_eq!(pcm.len(), h.audio_tracks.len());
            }
            Ok(None) => break,
            Err(_) => {}
        }
    }
    let _ = dec.audio_errors();
    let _ = dec.rewind();
}

/// A syntactically valid file around the fuzz bytes: the first bytes pick the
/// revision, size, alpha and audio track; the rest are cut into frames, each
/// a fuzz-sized audio packet (with its size word) followed by the video packet.
fn wrap(data: &[u8]) -> Option<Vec<u8>> {
    if data.len() < 10 {
        return None;
    }
    let revision = b"fghi"[usize::from(data[0] & 3)];
    let width = 8 + u32::from(data[1]) % 120;
    let height = 8 + u32::from(data[2]) % 120;
    let audio_flags = [0u16, 0x2000, 0x1000, 0x3000][usize::from(data[3] & 3)];
    let rate = u16::from_le_bytes([data[4], data[5]]).max(1000);
    let has_audio = data[3] & 4 != 0;
    let alpha = data[3] & 8 != 0;
    let chunk = 16 + usize::from(data[6]) * 8;
    let audio_share = usize::from(data[7]).max(1);
    let body = &data[8..];

    let mut packets: Vec<Vec<u8>> = Vec::new();
    for piece in body.chunks(chunk).take(FRAMES) {
        let mut p = Vec::new();
        let cut = piece.len() * audio_share / 256;
        let (audio, video) = piece.split_at(cut);
        if has_audio {
            p.extend_from_slice(&(audio.len() as u32).to_le_bytes());
            p.extend_from_slice(audio);
        }
        p.extend_from_slice(video);
        packets.push(p);
    }
    if packets.is_empty() {
        return None;
    }

    let mut out = Vec::new();
    let put = |out: &mut Vec<u8>, v: u32| out.extend_from_slice(&v.to_le_bytes());
    out.extend_from_slice(&[b'B', b'I', b'K', revision]);
    put(&mut out, 0);
    put(&mut out, packets.len() as u32);
    put(
        &mut out,
        packets.iter().map(Vec::len).max().unwrap_or(0) as u32,
    );
    put(&mut out, packets.len() as u32);
    put(&mut out, width);
    put(&mut out, height);
    put(&mut out, 30);
    put(&mut out, 1);
    put(&mut out, if alpha { 0x0010_0000 } else { 0 });
    put(&mut out, u32::from(has_audio));
    if has_audio {
        put(&mut out, 0x1000);
        out.extend_from_slice(&rate.to_le_bytes());
        out.extend_from_slice(&audio_flags.to_le_bytes());
        put(&mut out, 1);
    }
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
    Some(out)
}

fuzz_target!(|data: &[u8]| {
    decode_all(data);
    if let Some(bytes) = wrap(data) {
        decode_all(&bytes);
    }
});
