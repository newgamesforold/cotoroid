// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]
// Wall-clock timing of a local decode run; not simulation code (ADR-0006).
#![allow(clippy::disallowed_methods)]

//! Bink: random-input robustness through the public API, and (local only) a
//! full decode of every movie in the K1CP-patched reference install.
//!
//! The synthetic header/index/frame tests are in `src/bik/tests.rs`.
//!
//! The movies directory comes from `KOTOR_K1CP_ROOT` (the install root) or
//! from the checkout's own `config/local.paths.toml`, which names the
//! `k1-patched` install; the private test is `#[ignore]`d (it takes a while)
//! and passes without doing anything when the directory is missing. Nothing from the files is printed except counts,
//! sizes and timings.

use std::path::{Path, PathBuf};
use std::time::Instant;

use cotoroid_formats::bik::{BikDecoder, BikMovie};
use proptest::collection::vec;
use proptest::prelude::*;

/// A header that passes validation, followed by arbitrary bytes.
fn framed(rev: u8, w: u32, h: u32, frames: u32, flags: u32, tail: &[u8]) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend_from_slice(&[b'B', b'I', b'K', rev]);
    b.extend_from_slice(&0u32.to_le_bytes());
    b.extend_from_slice(&frames.to_le_bytes());
    b.extend_from_slice(&0u32.to_le_bytes());
    b.extend_from_slice(&frames.to_le_bytes());
    b.extend_from_slice(&w.to_le_bytes());
    b.extend_from_slice(&h.to_le_bytes());
    b.extend_from_slice(&30u32.to_le_bytes());
    b.extend_from_slice(&1u32.to_le_bytes());
    b.extend_from_slice(&flags.to_le_bytes());
    b.extend_from_slice(&0u32.to_le_bytes());
    // Index entries pointing into the tail.
    let table = b.len() + 4 * frames as usize;
    for i in 0..frames {
        b.extend_from_slice(&((table as u32 + i * 7) | 1).to_le_bytes());
    }
    b.extend_from_slice(tail);
    b
}

fn drain(bytes: Vec<u8>) {
    if let Ok(mut dec) = BikDecoder::new(bytes) {
        let _ = dec.header().duration_millis();
        for _ in 0..8 {
            match dec.next_frame() {
                Ok(Some(_)) | Err(_) => {}
                Ok(None) => break,
            }
        }
        let _ = dec.rewind();
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn random_bytes_never_panic(bytes in vec(any::<u8>(), 0..2000)) {
        drain(bytes.clone());
        let _ = BikMovie::parse(bytes);
    }

    #[test]
    fn random_bytes_behind_a_valid_header_never_panic(
        rev in prop::sample::select(vec![b'f', b'g', b'h', b'i']),
        w in 1u32..120,
        h in 1u32..90,
        frames in 1u32..5,
        alpha in any::<bool>(),
        tail in vec(any::<u8>(), 0..3000),
    ) {
        let flags = if alpha { 0x0010_0000 } else { 0 };
        drain(framed(rev, w, h, frames, flags, &tail));
    }

    #[test]
    fn low_entropy_bytes_reach_deeper_paths(
        rev in prop::sample::select(vec![b'f', b'i']),
        w in 8u32..64,
        h in 8u32..64,
        tail in vec(0u8..4, 0..3000),
    ) {
        drain(framed(rev, w, h, 2, 0, &tail));
    }

    #[test]
    fn corrupting_any_byte_of_a_valid_file_never_panics(
        at in 0usize..400,
        value in any::<u8>(),
    ) {
        let mut bytes = framed(b'i', 16, 16, 2, 0, &[0u8; 300]);
        let at = at % bytes.len();
        bytes[at] = value;
        drain(bytes);
    }
}

fn child_ci(dir: &Path, name: &str) -> Option<PathBuf> {
    let exact = dir.join(name);
    if exact.exists() {
        return Some(exact);
    }
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .find(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(name))
        .map(|e| e.path())
}

fn movies_dir() -> Option<PathBuf> {
    let root = std::env::var_os("KOTOR_K1CP_ROOT")
        .map(PathBuf::from)
        .or_else(|| {
            cotoroid_resources::developer_install(
                Path::new(env!("CARGO_MANIFEST_DIR")),
                cotoroid_resources::ProfileId::K1Patched,
            )
        })?;
    let dir = child_ci(&root, "movies")?;
    dir.is_dir().then_some(dir)
}

#[derive(Default)]
struct AudioStats {
    samples: u64,
    peak: i32,
    clipped: u64,
    sum_sq: f64,
    sum_diff_sq: f64,
    last: i32,
}

impl AudioStats {
    fn add(&mut self, pcm: &[i16]) {
        for &s in pcm {
            let s = i32::from(s);
            self.samples += 1;
            self.peak = self.peak.max(s.abs());
            self.clipped += u64::from(s == 32767 || s == -32768);
            self.sum_sq += f64::from(s) * f64::from(s);
            let d = f64::from(s - self.last);
            self.sum_diff_sq += d * d;
            self.last = s;
        }
    }
}

/// Decodes every frame and audio packet of every movie.
#[test]
#[ignore = "needs the private k1cp install; decodes about two gigabytes of video"]
fn every_movie_decodes_without_error() {
    let Some(dir) = movies_dir() else {
        eprintln!("SKIPPED: a config/local.paths.toml naming the k1-patched install is needed");
        return;
    };
    let mut names: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("bik")))
        .collect();
    names.sort();
    if names.is_empty() {
        eprintln!("bik: skipped, movies directory is empty");
        return;
    }

    let mut total_frames = 0u64;
    for path in &names {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let bytes = std::fs::read(path).unwrap();
        let started = Instant::now();
        let mut dec = BikDecoder::new(bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
        let header = dec.header().clone();
        let mut stats: Vec<AudioStats> = header
            .audio_tracks
            .iter()
            .map(|_| AudioStats::default())
            .collect();
        let mut frames = 0u32;
        let mut first_y: Option<Vec<u8>> = None;
        let mut differing = 0u32;
        let (mut y_min, mut y_max) = (255u8, 0u8);
        let mut y_mean_sum = 0f64;
        loop {
            match dec.next_frame() {
                Ok(Some((frame, pcm))) => {
                    assert_eq!((frame.width, frame.height), (header.width, header.height));
                    assert_eq!(frame.y.len(), (header.width * header.height) as usize);
                    assert_eq!(pcm.len(), header.audio_tracks.len());
                    for (s, p) in stats.iter_mut().zip(&pcm) {
                        s.add(p);
                    }
                    y_min = y_min.min(*frame.y.iter().min().unwrap());
                    y_max = y_max.max(*frame.y.iter().max().unwrap());
                    y_mean_sum +=
                        frame.y.iter().map(|&p| f64::from(p)).sum::<f64>() / frame.y.len() as f64;
                    match &first_y {
                        None => first_y = Some(frame.y),
                        Some(f) => differing += u32::from(*f != frame.y),
                    }
                    frames += 1;
                }
                Ok(None) => break,
                Err(e) => panic!("{name}: frame {frames}: {e}"),
            }
        }
        let ms = started.elapsed().as_millis();
        assert_eq!(frames, header.frame_count, "{name}");
        total_frames += u64::from(frames);
        if header.frame_count > 3 {
            assert!(differing > 0, "{name}: every frame identical");
            assert!(y_max > y_min, "{name}: flat video");
        }
        let mean = y_mean_sum / f64::from(frames);
        let mut audio_desc = String::new();
        for (t, s) in header.audio_tracks.iter().zip(&stats) {
            let seconds = s.samples as f64 / (f64::from(t.sample_rate) * f64::from(t.channels));
            let video_seconds = header.duration_millis() as f64 / 1000.0;
            assert!(
                (seconds - video_seconds).abs() < 1.0 + video_seconds * 0.05,
                "{name}: audio {seconds:.2} s against video {video_seconds:.2} s"
            );
            let rms = (s.sum_sq / s.samples.max(1) as f64).sqrt();
            let rough = (s.sum_diff_sq / s.sum_sq.max(1.0)).sqrt();
            assert!(
                (s.clipped as f64) < 0.02 * s.samples as f64,
                "{name}: clipping {} of {}",
                s.clipped,
                s.samples
            );
            audio_desc.push_str(&format!(
                " [{} Hz x{} {} {:.1}s rms {:.0} peak {} rough {:.2}]",
                t.sample_rate,
                t.channels,
                if t.use_dct { "dct" } else { "rdft" },
                seconds,
                rms,
                s.peak,
                rough
            ));
        }
        eprintln!(
            "bik {name}: rev {} {}x{} {}/{} fps, {frames} frames, {} ms decode, Y mean {mean:.0}{}{}",
            header.revision as char,
            header.width,
            header.height,
            header.fps_num,
            header.fps_den,
            ms,
            if header.has_alpha { " alpha" } else { "" },
            audio_desc,
        );
    }
    eprintln!("bik: {} movies, {total_frames} frames decoded", names.len());
}
