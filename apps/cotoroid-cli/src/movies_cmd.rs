// SPDX-License-Identifier: GPL-3.0-or-later

//! `movies list` and `movies check`: the Bink movies (`.bik`) of the resource
//! stack of the active profile.
//!
//! * `movies list` prints one line per movie, sorted by resref: size in bytes,
//!   dimensions, frame rate (as `num/den` and decimal), frame count, duration
//!   and the audio tracks (sample rate, channels, DCT or RDFT). Then a total.
//! * `movies check` decodes every frame of every movie and prints the frames
//!   decoded, the frame errors and the audio samples per track. It exits
//!   non-zero on any frame error, any open error, or a decoded frame count
//!   that differs from the header's.
//!
//! Only resrefs and numbers are printed, never content.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::process::ExitCode;

use anyhow::Context;
use clap::{Args, Subcommand};
use cotoroid_formats::bik::{BikAudioTrack, BikDecoder, BikHeader, BikMovie};
use cotoroid_resources::provider::ResourceKey;
use cotoroid_resources::{ResourceManager, ResourceType, StackOptions};

use crate::context::{ConfigArgs, load_from_cwd};

/// Arguments of `movies`.
#[derive(Debug, Args)]
pub struct MoviesArgs {
    #[command(subcommand)]
    kind: MoviesKind,
}

#[derive(Debug, Subcommand)]
enum MoviesKind {
    /// One line per movie: size, dimensions, frame rate, frames, duration, audio tracks.
    List,
    /// Decode every frame of every movie; fail on frame errors or a frame count mismatch.
    Check,
}

/// Opens the active profile's stack and returns the distinct `.bik` keys of
/// every layer, sorted by resref.
fn open_movies(config_args: &ConfigArgs) -> anyhow::Result<(ResourceManager, Vec<ResourceKey>)> {
    let loaded = load_from_cwd(config_args)?;
    let profile = loaded.config.active_profile();
    let (manager, _report) = ResourceManager::open_profile(&profile, StackOptions::default())
        .with_context(|| format!("cannot open the {} profile", profile.id))?;
    let mut keys = BTreeSet::new();
    for provider in manager.providers() {
        for key in provider.keys()? {
            if key.restype == ResourceType::Bik {
                keys.insert(key);
            }
        }
    }
    Ok((manager, keys.into_iter().collect()))
}

/// The bytes of the winning entry of `key`.
fn movie_bytes(manager: &ResourceManager, key: &ResourceKey) -> anyhow::Result<Vec<u8>> {
    let resolved = manager
        .resolve(key)?
        .with_context(|| format!("{key} is listed but does not resolve"))?;
    Ok(resolved.bytes)
}

/// `mm:ss.mmm` for a duration in milliseconds (minutes are not capped).
#[must_use]
pub fn format_duration(millis: u64) -> String {
    let minutes = millis / 60_000;
    let seconds = (millis % 60_000) / 1000;
    let rest = millis % 1000;
    format!("{minutes:02}:{seconds:02}.{rest:03}")
}

/// The audio tracks as `22050Hz 2ch dct, ...`.
fn render_tracks(tracks: &[BikAudioTrack]) -> String {
    tracks
        .iter()
        .map(|t| {
            format!(
                "{}Hz {}ch {}",
                t.sample_rate,
                t.channels,
                if t.use_dct { "dct" } else { "rdft" }
            )
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// One `movies list` line for a parsed movie. Pure.
#[must_use]
pub fn render_list_line(name: &str, bytes: u64, header: &BikHeader) -> String {
    format!(
        "{name:<16} {bytes:>12} bytes  {w}x{h}  {num}/{den} fps ({fps:.3})  {frames} frames  {dur}  audio {n} [{tracks}]",
        w = header.width,
        h = header.height,
        num = header.fps_num,
        den = header.fps_den,
        fps = header.fps(),
        frames = header.frame_count,
        dur = format_duration(header.duration_millis()),
        n = header.audio_tracks.len(),
        tracks = render_tracks(&header.audio_tracks),
    )
}

/// Result of decoding one movie in `movies check`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckRow {
    pub name: String,
    /// Frame count from the header.
    pub header_frames: u32,
    /// Frames that decoded without error.
    pub frames_decoded: u64,
    /// Frames whose decode returned an error.
    pub frame_errors: u64,
    /// Interleaved audio samples per track, in header order.
    pub audio_samples: Vec<u64>,
    /// The first error message, if any frame failed.
    pub first_error: Option<String>,
    /// Set when the movie does not open at all.
    pub open_error: Option<String>,
}

impl CheckRow {
    /// True when the movie opened, every frame decoded and the frame count
    /// matches the header.
    #[must_use]
    pub fn passed(&self) -> bool {
        self.open_error.is_none()
            && self.frame_errors == 0
            && self.frames_decoded == u64::from(self.header_frames)
    }
}

/// Decodes every frame of one movie. Never panics on malformed input: errors
/// are counted and the decoder moves on.
#[must_use]
pub fn check_movie(name: &str, bytes: Vec<u8>) -> CheckRow {
    let mut row = CheckRow {
        name: name.to_owned(),
        header_frames: 0,
        frames_decoded: 0,
        frame_errors: 0,
        audio_samples: Vec::new(),
        first_error: None,
        open_error: None,
    };
    let mut decoder = match BikDecoder::new(bytes) {
        Ok(decoder) => decoder,
        Err(e) => {
            row.open_error = Some(e.to_string());
            return row;
        }
    };
    row.header_frames = decoder.header().frame_count;
    row.audio_samples = vec![0; decoder.header().audio_tracks.len()];
    loop {
        match decoder.next_frame() {
            Ok(Some((_frame, pcm))) => {
                row.frames_decoded += 1;
                for (total, track) in row.audio_samples.iter_mut().zip(&pcm) {
                    *total += track.len() as u64;
                }
            }
            Ok(None) => break,
            Err(e) => {
                row.frame_errors += 1;
                row.first_error.get_or_insert_with(|| e.to_string());
            }
        }
    }
    row
}

/// Runs `movies`.
///
/// # Errors
///
/// Configuration and opening errors, and I/O errors from providers.
pub fn run(args: &MoviesArgs, config_args: &ConfigArgs) -> anyhow::Result<ExitCode> {
    match args.kind {
        MoviesKind::List => run_list(config_args),
        MoviesKind::Check => run_check(config_args),
    }
}

fn run_list(config_args: &ConfigArgs) -> anyhow::Result<ExitCode> {
    let (manager, keys) = open_movies(config_args)?;
    let mut out = String::new();
    let mut total_bytes = 0u64;
    let mut total_millis = 0u64;
    let mut unreadable = 0usize;
    for key in &keys {
        let name = key.resref.to_string_lossy().into_owned();
        let bytes = movie_bytes(&manager, key)?;
        let size = bytes.len() as u64;
        total_bytes += size;
        match BikMovie::parse(bytes) {
            Ok(movie) => {
                total_millis += movie.header().duration_millis();
                let _ = writeln!(out, "{}", render_list_line(&name, size, movie.header()));
            }
            Err(e) => {
                unreadable += 1;
                let _ = writeln!(out, "{name:<16} {size:>12} bytes  unreadable: {e}");
            }
        }
    }
    print!("{out}");
    print_total(keys.len(), unreadable, total_bytes, total_millis);
    Ok(if unreadable == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn print_total(count: usize, unreadable: usize, bytes: u64, millis: u64) {
    let unread = if unreadable == 0 {
        String::new()
    } else {
        format!(", {unreadable} unreadable")
    };
    println!(
        "total: {count} movies{unread}, {bytes} bytes, {}",
        format_duration(millis)
    );
}

fn run_check(config_args: &ConfigArgs) -> anyhow::Result<ExitCode> {
    let (manager, keys) = open_movies(config_args)?;
    let mut failed = 0usize;
    let mut frames_total = 0u64;
    let mut errors_total = 0u64;
    let mut mismatched = 0usize;
    let mut open_failed = 0usize;
    let mut samples_total: Vec<u64> = Vec::new();
    for key in &keys {
        let name = key.resref.to_string_lossy().into_owned();
        let bytes = movie_bytes(&manager, key)?;
        let row = check_movie(&name, bytes);
        frames_total += row.frames_decoded;
        errors_total += row.frame_errors;
        if row.open_error.is_some() {
            open_failed += 1;
        } else if row.frames_decoded != u64::from(row.header_frames) {
            mismatched += 1;
        }
        if samples_total.len() < row.audio_samples.len() {
            samples_total.resize(row.audio_samples.len(), 0);
        }
        for (total, n) in samples_total.iter_mut().zip(&row.audio_samples) {
            *total += n;
        }
        let verdict = if row.passed() { "ok" } else { "FAIL" };
        if !row.passed() {
            failed += 1;
        }
        if let Some(e) = &row.open_error {
            println!("{name:<16} open failed: {e}  FAIL");
            continue;
        }
        let samples: Vec<String> = row
            .audio_samples
            .iter()
            .enumerate()
            .map(|(i, n)| format!("track{i} {n}"))
            .collect();
        println!(
            "{name:<16} frames {}/{}  errors {}  audio samples [{}]  {verdict}",
            row.frames_decoded,
            row.header_frames,
            row.frame_errors,
            samples.join(", "),
        );
        if let Some(e) = &row.first_error {
            println!("  first error: {e}");
        }
    }
    let audio_total: Vec<String> = samples_total
        .iter()
        .enumerate()
        .map(|(i, n)| format!("track{i} {n}"))
        .collect();
    println!(
        "total: {} movies, {failed} failed, {frames_total} frames decoded, {errors_total} frame errors, {mismatched} frame count mismatches, {open_failed} failed to open, audio samples [{}]",
        keys.len(),
        audio_total.join(", "),
    );
    Ok(if failed == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_formats::bik::BikAudioTrack;

    fn header() -> BikHeader {
        BikHeader {
            revision: b'i',
            width: 640,
            height: 480,
            frame_count: 300,
            fps_num: 30_000,
            fps_den: 1001,
            flags: 0,
            has_alpha: false,
            largest_frame_size: 0,
            audio_tracks: vec![BikAudioTrack {
                index: 0,
                id: 0,
                sample_rate: 22_050,
                channels: 2,
                use_dct: true,
                flags: 0,
            }],
        }
    }

    #[test]
    fn duration_is_mm_ss_mmm() {
        assert_eq!(format_duration(0), "00:00.000");
        assert_eq!(format_duration(61_005), "01:01.005");
        assert_eq!(format_duration(3_723_456), "62:03.456");
    }

    #[test]
    fn list_line_has_the_numbers_and_tracks() {
        let line = render_list_line("sample", 1234, &header());
        assert_eq!(
            line,
            "sample                   1234 bytes  640x480  30000/1001 fps (29.970)  300 frames  00:10.010  audio 1 [22050Hz 2ch dct]"
        );
    }

    #[test]
    fn garbage_bytes_fail_to_open_without_panicking() {
        let row = check_movie("junk", vec![1, 2, 3]);
        assert!(row.open_error.is_some());
        assert!(!row.passed());
    }
}
