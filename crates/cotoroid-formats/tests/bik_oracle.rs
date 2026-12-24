// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used, clippy::chunks_exact_to_as_chunks)]

//! Bink acceptance test against a dev-only FFmpeg build (local only).
//!
//! For every `.bik` in the K1CP-patched reference install's `movies/` folder,
//! FFmpeg decodes the video to raw planar 4:2:0 (`yuva420p` with alpha) and
//! the audio of each track to raw 32-bit float; the output is read from a pipe
//! and compared with this crate's decoder frame by frame. Nothing is written
//! into the repository; the summary goes to `bik_oracle/oracle.txt` under
//! the test target's temp folder (`CARGO_TARGET_TMPDIR`), and its path is
//! printed.
//!
//! * Video must match byte for byte.
//! * Audio must have the same number of samples, and each sample may differ by
//!   at most one 16-bit step: FFmpeg's float output is rounded to 16 bits here
//!   (half to even, as libswresample does), and the transforms are not
//!   bit-identical float code, so a last-place float difference can flip a
//!   rounding.
//!
//! The movies come from `KOTOR_K1CP_ROOT` or the checkout's own
//! `config/local.paths.toml` (the `k1-patched` install). The FFmpeg binary
//! comes from `COTOROID_FFMPEG`, else `tools/ffmpeg/bin/ffmpeg.exe` under the
//! `lab_root` of that file, else `PATH`. The test is `#[ignore]`d (slow) and
//! skips (a `SKIPPED:` line) when the binary or the movies are missing.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use cotoroid_formats::bik::BikDecoder;

/// The `lab_root` the checkout's `config/local.paths.toml` names, where a dev
/// FFmpeg build may sit under `tools/ffmpeg`. `None` in a plain clone.
fn lab_root() -> Option<PathBuf> {
    let file = cotoroid_resources::find_config_file(Path::new(env!("CARGO_MANIFEST_DIR")))?;
    let paths = cotoroid_resources::load_config_file(&file).ok()??;
    let env = cotoroid_resources::process_env();
    let lab = paths.lab_root.filter(|l| !l.trim().is_empty())?;
    Some(match lab.strip_prefix('~') {
        Some(rest) => {
            cotoroid_resources::home_from_env(&env)?.join(rest.trim_start_matches(['/', '\\']))
        }
        None => PathBuf::from(lab),
    })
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

fn find_on_path(names: &[&str]) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        for name in names {
            let cand = dir.join(name);
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    None
}

fn ffmpeg() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("COTOROID_FFMPEG").map(PathBuf::from) {
        return p.is_file().then_some(p);
    }
    if let Some(lab) = lab_root() {
        for name in ["ffmpeg.exe", "ffmpeg"] {
            let cand = lab.join("tools/ffmpeg/bin").join(name);
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    find_on_path(if cfg!(windows) {
        &["ffmpeg.exe", "ffmpeg"]
    } else {
        &["ffmpeg"]
    })
}

fn spawn(ff: &Path, movie: &Path, args: &[&str]) -> std::process::Child {
    Command::new(ff)
        .args(["-nostdin", "-v", "error", "-i"])
        .arg(movie)
        .args(args)
        .arg("-")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap()
}

/// Reads up to `buf.len()` bytes; returns how many arrived before the end.
fn read_full(r: &mut impl Read, buf: &mut [u8]) -> usize {
    let mut got = 0;
    while got < buf.len() {
        match r.read(&mut buf[got..]) {
            Ok(0) | Err(_) => break,
            Ok(n) => got += n,
        }
    }
    got
}

/// `None` when the video matches, else a description of the first difference.
fn compare_video(ff: &Path, path: &Path, bytes: &[u8]) -> Option<String> {
    let mut dec = BikDecoder::new(bytes.to_vec()).unwrap();
    let h = dec.header().clone();
    let pix = if h.has_alpha { "yuva420p" } else { "yuv420p" };
    let mut child = spawn(
        ff,
        path,
        &[
            "-map",
            "0:v:0",
            "-fps_mode",
            "passthrough",
            "-pix_fmt",
            pix,
            "-f",
            "rawvideo",
        ],
    );
    let mut out = child.stdout.take().unwrap();
    let (w, hh) = (h.width as usize, h.height as usize);
    let (cw, ch) = (w.div_ceil(2), hh.div_ceil(2));
    let frame_len = w * hh + 2 * cw * ch + if h.has_alpha { w * hh } else { 0 };
    let mut theirs = vec![0u8; frame_len];
    let mut index = 0usize;
    let result = loop {
        let ours = match dec.next_frame() {
            Ok(Some((f, _))) => f,
            Ok(None) => {
                let extra = read_full(&mut out, &mut theirs[..1]);
                break (extra != 0).then(|| format!("FFmpeg has more frames than {index}"));
            }
            Err(e) => break Some(format!("frame {index}: our decoder failed: {e}")),
        };
        let got = read_full(&mut out, &mut theirs);
        if got != frame_len {
            break Some(format!(
                "frame {index}: FFmpeg ended ({got} of {frame_len} bytes)"
            ));
        }
        let mut mine = Vec::with_capacity(frame_len);
        mine.extend_from_slice(&ours.y);
        mine.extend_from_slice(&ours.u);
        mine.extend_from_slice(&ours.v);
        if let Some(a) = &ours.a {
            mine.extend_from_slice(a);
        }
        if mine != theirs {
            let first = mine.iter().zip(&theirs).position(|(a, b)| a != b).unwrap();
            let bad = mine.iter().zip(&theirs).filter(|(a, b)| a != b).count();
            let max = mine
                .iter()
                .zip(&theirs)
                .map(|(&a, &b)| i32::from(a).abs_diff(i32::from(b)))
                .max()
                .unwrap();
            let plane = if first < w * hh {
                "Y"
            } else if first < w * hh + cw * ch {
                "U"
            } else if first < w * hh + 2 * cw * ch {
                "V"
            } else {
                "A"
            };
            break Some(format!(
                "frame {index}: {bad} of {frame_len} bytes differ (max {max}), first in {plane} at byte {first}"
            ));
        }
        index += 1;
    };
    drop(out);
    let _ = child.kill();
    let _ = child.wait();
    result
}

/// `None` when the audio matches, else a description.
fn compare_audio(ff: &Path, path: &Path, bytes: &[u8], track: usize) -> Option<String> {
    let mut dec = BikDecoder::new(bytes.to_vec()).unwrap();
    let t = dec.header().audio_tracks[track].clone();
    let sel = format!("0:a:{track}");
    let mut child = spawn(
        ff,
        path,
        &["-map", &sel, "-f", "f32le", "-acodec", "pcm_f32le"],
    );
    let mut out = child.stdout.take().unwrap();
    let mut theirs = Vec::new();
    out.read_to_end(&mut theirs).unwrap();
    let _ = child.wait();
    let theirs: Vec<f32> = theirs
        .chunks_exact(4)
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect();

    let mut at = 0usize;
    let mut worst = 0f32;
    let mut off_by_more = 0usize;
    let mut first_bad: Option<usize> = None;
    let mut frame = 0usize;
    let mut total = 0usize;
    loop {
        match dec.next_frame() {
            Ok(Some((_, pcm))) => {
                for &s in &pcm[track] {
                    total += 1;
                    if let Some(&f) = theirs.get(at) {
                        let d = ((f * 32768.0).clamp(-32768.0, 32767.0) - f32::from(s)).abs();
                        worst = worst.max(d);
                        if d > 1.0 {
                            off_by_more += 1;
                            first_bad.get_or_insert(frame);
                        }
                    }
                    at += 1;
                }
                frame += 1;
            }
            Ok(None) => break,
            Err(e) => return Some(format!("track {track}: frame {frame}: {e}")),
        }
    }
    let rate = f64::from(t.sample_rate) * f64::from(t.channels);
    if total != theirs.len() {
        return Some(format!(
            "track {track}: {total} samples, FFmpeg {} ({:+.3} s)",
            theirs.len(),
            (total as f64 - theirs.len() as f64) / rate
        ));
    }
    if off_by_more > 0 {
        return Some(format!(
            "track {track}: {off_by_more} of {total} samples off by more than one step (max {worst:.2}), first in frame {}",
            first_bad.unwrap()
        ));
    }
    None
}

#[test]
#[ignore = "needs the private k1cp install and a dev FFmpeg build; slow"]
fn every_movie_matches_ffmpeg() {
    let (Some(dir), Some(ff)) = (movies_dir(), ffmpeg()) else {
        eprintln!(
            "SKIPPED: a config/local.paths.toml naming the k1-patched install and an FFmpeg binary are needed"
        );
        return;
    };
    let mut names: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("bik")))
        .collect();
    names.sort();

    let only = std::env::var("COTOROID_BIK_ONLY").ok();
    let mut report = String::new();
    let mut failures = 0usize;
    for path in &names {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if only.as_ref().is_some_and(|o| !name.contains(o.as_str())) {
            continue;
        }
        let bytes = std::fs::read(path).unwrap();
        let tracks = BikDecoder::new(bytes.clone())
            .unwrap()
            .header()
            .audio_tracks
            .len();
        let mut notes = Vec::new();
        if let Some(d) = compare_video(&ff, path, &bytes) {
            notes.push(format!("video {d}"));
        }
        for t in 0..tracks {
            if let Some(d) = compare_audio(&ff, path, &bytes, t) {
                notes.push(format!("audio {d}"));
            }
        }
        let line = if notes.is_empty() {
            format!("{name}: matched ({tracks} audio tracks)")
        } else {
            failures += 1;
            format!("{name}: DIFFERS: {}", notes.join("; "))
        };
        eprintln!("{line}");
        report.push_str(&line);
        report.push('\n');
    }
    let out_dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("bik_oracle");
    if std::fs::create_dir_all(&out_dir).is_ok() {
        let out = out_dir.join("oracle.txt");
        if std::fs::write(&out, &report).is_ok() {
            eprintln!("bik oracle: summary written to {}", out.display());
        }
    }
    assert_eq!(
        failures, 0,
        "{failures} movies differ from FFmpeg:\n{report}"
    );
}
