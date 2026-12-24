// SPDX-License-Identifier: GPL-3.0-or-later

//! Engine-free half of the Bink movie player (`CotoroidMovie`, in
//! `movie_player_api.rs`): finding a movie by resref, the worker thread that
//! decodes ahead into a bounded ring, and the presentation clock logic.
//!
//! Nothing here touches Godot, so all of it is unit tested.
//!
//! * [`find_movie`] / [`list_movies`] resolve a resref through the profile's
//!   `movies` stream directory (the same [`DirectoryProvider`] layer the
//!   resource stack builds, ADR-0007) without opening a module or any archive.
//! * [`Ring`] is the bounded queue between the decoder thread and the main
//!   thread. The decoder blocks while it is full.
//! * [`Pipeline`] is the main-thread side: [`Pipeline::advance`] picks the
//!   frame for a clock value (dropping frames when behind, holding when
//!   ahead), [`Pipeline::take_audio`] hands out audio, [`Pipeline::finished`]
//!   says when everything was shown and played out.
//! * [`MovieClock`] turns audio progress or wall time into the clock value.
//!
//! Timing is the file's: frame `i` is due at `i * fps_den / fps_num` seconds.
//! A movie's pictures never change what the core decides; this module is
//! presentation only.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;

use cotoroid_formats::bik::{BikDecoder, BikError, BikHeader, YuvFrame};
use cotoroid_resources::{
    DirectoryProvider, ProviderKind, ResRef, ResourceKey, ResourceProvider, ResourceType,
};

use crate::session::resolve_config;

/// Frames the decoder thread may run ahead of the picture on screen.
pub const RING_CAPACITY: usize = 12;

/// The largest movie file read into memory (the real ones are about 30 MB).
pub const MAX_MOVIE_BYTES: u64 = 256 * 1024 * 1024;

// ---------------------------------------------------------------------------
// Finding a movie.
// ---------------------------------------------------------------------------

/// Normalises what a script or menu calls a movie to a resref: trims,
/// lowercases, drops a trailing `.bik`.
#[must_use]
pub fn normalise_name(name: &str) -> String {
    let lower = name.trim().to_ascii_lowercase();
    lower.strip_suffix(".bik").unwrap_or(&lower).to_owned()
}

/// The `movies` folder of an install, however its name is cased.
fn find_movies_dir(root: &Path) -> Option<PathBuf> {
    std::fs::read_dir(root)
        .ok()?
        .flatten()
        .find(|e| {
            e.file_name()
                .to_string_lossy()
                .eq_ignore_ascii_case("movies")
                && e.file_type().is_ok_and(|t| t.is_dir())
        })
        .map(|e| e.path())
}

/// Scans the `movies` directory of the configured content profile (empty
/// `profile` = the configured one), the layer the resource stack calls
/// `movies`. File names are matched ASCII-case-insensitively. When that install
/// has no `movies` folder, that is an error.
///
/// # Errors
///
/// Text for a configuration that cannot be read, or an install without a
/// `movies` folder.
pub fn movies_provider(
    config_file: Option<&Path>,
    search_from: &Path,
    profile: &str,
) -> Result<DirectoryProvider, String> {
    let config = resolve_config(config_file, search_from, profile).map_err(|e| e.0)?;
    let content = config.active_profile();
    // The same layer as the resource stack's: the active install's own
    // `movies` folder, and no other profile's (no silent fallback).
    let dir = find_movies_dir(&content.install_root).ok_or_else(|| {
        format!(
            "the {} install has no movies folder ({})",
            content.id,
            content.install_root.display()
        )
    })?;
    DirectoryProvider::scan("movies", ProviderKind::Stream, &dir, true)
        .map_err(|e| format!("cannot scan the movies folder: {e}"))
}

/// The bytes of movie `name`, read once from the profile's movies layer.
///
/// # Errors
///
/// Text: bad name, no such movie, file too large, unreadable.
pub fn find_movie(
    config_file: Option<&Path>,
    search_from: &Path,
    profile: &str,
    name: &str,
) -> Result<Arc<[u8]>, String> {
    let resref = ResRef::new(&normalise_name(name)).map_err(|e| format!("movie name: {e}"))?;
    let provider = movies_provider(config_file, search_from, profile)?;
    let key = ResourceKey::new(resref, ResourceType::Bik);
    match provider.size(&key) {
        Ok(Some(size)) if size > MAX_MOVIE_BYTES => {
            return Err(format!("movie is {size} bytes, over the limit"));
        }
        Ok(Some(_)) => {}
        Ok(None) => return Err("no such movie".to_owned()),
        Err(e) => return Err(e.to_string()),
    }
    match provider.read(&key) {
        Ok(Some(bytes)) => Ok(Arc::from(bytes)),
        Ok(None) => Err("no such movie".to_owned()),
        Err(e) => Err(e.to_string()),
    }
}

/// Every movie of the profile's movies layer, lowercase resrefs, sorted.
///
/// # Errors
///
/// As [`movies_provider`].
pub fn list_movies(
    config_file: Option<&Path>,
    search_from: &Path,
    profile: &str,
) -> Result<Vec<String>, String> {
    let provider = movies_provider(config_file, search_from, profile)?;
    let keys = provider.keys().map_err(|e| e.to_string())?;
    Ok(keys
        .into_iter()
        .filter(|k| k.restype == ResourceType::Bik)
        .map(|k| k.resref.to_string())
        .collect())
}

// ---------------------------------------------------------------------------
// Frame timing.
// ---------------------------------------------------------------------------

/// Frame rate as the file states it, `num / den` frames per second.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameTiming {
    num: u32,
    den: u32,
}

impl FrameTiming {
    /// A zero numerator or denominator (a malformed header) becomes 30/1.
    #[must_use]
    pub const fn new(num: u32, den: u32) -> Self {
        if num == 0 || den == 0 {
            Self { num: 30, den: 1 }
        } else {
            Self { num, den }
        }
    }

    /// Frames per second.
    #[must_use]
    pub fn fps(self) -> f64 {
        f64::from(self.num) / f64::from(self.den)
    }

    /// When frame `index` is due, in seconds.
    #[must_use]
    pub fn pts(self, index: u64) -> f64 {
        index as f64 * f64::from(self.den) / f64::from(self.num)
    }

    /// The last frame due at `clock` seconds (0 for a clock before frame 0).
    #[must_use]
    pub fn index_at(self, clock: f64) -> u64 {
        if !clock.is_finite() || clock <= 0.0 {
            return 0;
        }
        // A hair of tolerance so a clock of exactly `pts(i)` is never read
        // as frame `i - 1` through rounding.
        let idx = (clock * f64::from(self.num) / f64::from(self.den) + 1e-9).floor();
        if idx >= u64::MAX as f64 {
            u64::MAX
        } else {
            idx as u64
        }
    }
}

// ---------------------------------------------------------------------------
// The ring between the decoder thread and the main thread.
// ---------------------------------------------------------------------------

/// One decoded frame and the audio its packet carried (track 0, interleaved).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Packet {
    /// Frame number in the file.
    pub index: u64,
    /// The picture.
    pub frame: YuvFrame,
    /// Interleaved 16-bit samples; emptied once handed on.
    pub audio: Vec<i16>,
}

#[derive(Debug, Default)]
struct RingState {
    queue: VecDeque<Packet>,
    /// The decoder has no more frames.
    done: bool,
    /// The consumer is gone; the producer must leave.
    stop: bool,
    /// Frames the decoder failed on (skipped).
    errors: u64,
}

/// A bounded queue of decoded packets with blocking push.
#[derive(Debug)]
pub struct Ring {
    capacity: usize,
    state: Mutex<RingState>,
    space: Condvar,
}

impl Ring {
    /// A ring holding at most `capacity` packets (at least 1).
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            state: Mutex::new(RingState::default()),
            space: Condvar::new(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, RingState> {
        // A producer that panicked must not take the main thread with it.
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Adds a packet, waiting while the ring is full. False when the ring was
    /// stopped (the packet is dropped).
    pub fn push_blocking(&self, packet: Packet) -> bool {
        let mut state = self.lock();
        while state.queue.len() >= self.capacity && !state.stop {
            state = self
                .space
                .wait(state)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        if state.stop {
            return false;
        }
        state.queue.push_back(packet);
        true
    }

    /// Adds a packet only if there is room (tests, and bounds checks).
    pub fn try_push(&self, packet: Packet) -> bool {
        let mut state = self.lock();
        if state.stop || state.queue.len() >= self.capacity {
            return false;
        }
        state.queue.push_back(packet);
        true
    }

    /// The decoder has produced everything it will.
    pub fn mark_done(&self) {
        self.lock().done = true;
    }

    /// Counts a frame the decoder failed on.
    pub fn note_error(&self) {
        self.lock().errors += 1;
    }

    /// Whether the consumer has asked the producer to leave.
    #[must_use]
    pub fn is_stopped(&self) -> bool {
        self.lock().stop
    }

    /// Asks the producer to leave.
    pub fn stop(&self) {
        self.lock().stop = true;
        self.space.notify_all();
    }

    /// Packets waiting.
    #[must_use]
    pub fn len(&self) -> usize {
        self.lock().queue.len()
    }

    /// True when no packet waits.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The most packets the ring holds.
    #[must_use]
    pub const fn capacity(&self) -> usize {
        self.capacity
    }

    /// Frames the decoder failed on.
    #[must_use]
    pub fn errors(&self) -> u64 {
        self.lock().errors
    }

    /// Whether the decoder is finished.
    #[must_use]
    pub fn is_done(&self) -> bool {
        self.lock().done
    }
}

/// The decoder thread: owns the decoder, fills the ring, joins on drop.
#[derive(Debug)]
pub struct Worker {
    ring: Arc<Ring>,
    handle: Option<JoinHandle<()>>,
}

impl Worker {
    /// Starts decoding `decoder` into `ring` (track 0's audio).
    ///
    /// # Errors
    ///
    /// Text when the thread cannot be created.
    pub fn spawn(
        mut decoder: BikDecoder,
        ring: Arc<Ring>,
        has_audio: bool,
    ) -> Result<Self, String> {
        let thread_ring = Arc::clone(&ring);
        let handle = std::thread::Builder::new()
            .name("cotoroid-movie".into())
            .spawn(move || {
                // A panic in the decoder must end the movie, not unwind into
                // the engine.
                let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    decode_loop(&thread_ring, has_audio, || {
                        let index = decoder.next_index() as u64;
                        (index, decoder.next_frame())
                    });
                }));
                if run.is_err() {
                    thread_ring.note_error();
                }
                thread_ring.mark_done();
            })
            .map_err(|e| format!("cannot start the decoder thread: {e}"))?;
        Ok(Self {
            ring,
            handle: Some(handle),
        })
    }
}

/// What one decoder step returns: the frame number tried and its outcome.
type Step = (u64, Result<Option<(YuvFrame, Vec<Vec<i16>>)>, BikError>);

/// The decoder thread's loop, with the decoder behind `next` so the stop path
/// can be tested.
fn decode_loop(ring: &Ring, has_audio: bool, mut next: impl FnMut() -> Step) {
    loop {
        let (index, step) = next();
        match step {
            Ok(Some((frame, mut audio))) => {
                let track0 = if has_audio && !audio.is_empty() {
                    audio.swap_remove(0)
                } else {
                    Vec::new()
                };
                let packet = Packet {
                    index,
                    frame,
                    audio: track0,
                };
                if !ring.push_blocking(packet) {
                    return;
                }
            }
            Ok(None) => return,
            Err(_) => {
                ring.note_error();
                // The consumer may have left while frames kept failing; a push
                // is the only other place the stop is seen.
                if ring.is_stopped() {
                    return;
                }
            }
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.ring.stop();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

// ---------------------------------------------------------------------------
// The main-thread side.
// ---------------------------------------------------------------------------

/// What a movie's audio looks like to the player.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudioFormat {
    /// Samples per second per channel.
    pub sample_rate: u32,
    /// Channels in track 0.
    pub channels: u16,
}

/// Counters for tests and logs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stats {
    /// Pictures handed to the screen.
    pub shown: u64,
    /// Pictures skipped because the clock had passed them.
    pub dropped: u64,
    /// Audio frames handed out.
    pub audio_pushed: u64,
}

/// Consumes the ring on the main thread.
#[derive(Debug)]
pub struct Pipeline {
    ring: Arc<Ring>,
    timing: FrameTiming,
    frame_count: u64,
    audio: Option<AudioFormat>,
    /// Audio of packets already taken from the ring or pulled early, waiting
    /// to be handed out; interleaved.
    backlog: VecDeque<i16>,
    /// Index of the picture on screen.
    shown: Option<u64>,
    stats: Stats,
}

impl Pipeline {
    /// A pipeline over `ring` for a movie with `header`.
    #[must_use]
    pub fn new(ring: Arc<Ring>, header: &BikHeader) -> Self {
        let audio = header.audio_tracks.first().map(|t| AudioFormat {
            sample_rate: t.sample_rate,
            channels: t.channels.max(1),
        });
        Self {
            ring,
            timing: FrameTiming::new(header.fps_num, header.fps_den),
            frame_count: u64::from(header.frame_count),
            audio,
            backlog: VecDeque::new(),
            shown: None,
            stats: Stats::default(),
        }
    }

    /// The frame timing.
    #[must_use]
    pub const fn timing(&self) -> FrameTiming {
        self.timing
    }

    /// The audio format, if the movie has sound.
    #[must_use]
    pub const fn audio_format(&self) -> Option<AudioFormat> {
        self.audio
    }

    /// Counters.
    #[must_use]
    pub const fn stats(&self) -> Stats {
        self.stats
    }

    /// Index of the picture on screen.
    #[must_use]
    pub const fn shown_index(&self) -> Option<u64> {
        self.shown
    }

    /// Whether the first picture has been decoded (the clock may start).
    #[must_use]
    pub fn started(&self) -> bool {
        self.shown.is_some() || !self.ring.is_empty()
    }

    /// Moves to the picture due at `clock`: takes every waiting packet whose
    /// frame is due, keeps the audio of each, and returns the newest picture
    /// (the ones before it count as dropped). `None` when nothing newer is due
    /// or the decoder has not got there yet (the old picture stays: it holds
    /// when ahead, and never stalls when behind).
    pub fn advance(&mut self, clock: f64) -> Option<Packet> {
        let last = self.frame_count.saturating_sub(1);
        let target = self.timing.index_at(clock).min(last);
        let mut newest: Option<Packet> = None;
        let mut taken = 0_u64;
        {
            let mut state = self.ring.lock();
            while state.queue.front().is_some_and(|p| p.index <= target) {
                let Some(mut packet) = state.queue.pop_front() else {
                    break;
                };
                self.backlog.extend(std::mem::take(&mut packet.audio));
                taken += 1;
                newest = Some(packet);
            }
        }
        if taken > 0 {
            self.ring.space.notify_all();
            self.stats.dropped += taken - 1;
            self.stats.shown += 1;
            self.shown = newest.as_ref().map(|p| p.index);
        }
        newest
    }

    /// Hands out up to `max_frames` audio frames as stereo `(left, right)`
    /// floats in -1..1 (mono is duplicated, extra channels beyond two are
    /// ignored). Audio of packets still in the ring is taken too, so sound can
    /// run ahead of the picture by up to the ring's length.
    pub fn take_audio(&mut self, max_frames: usize) -> Vec<(f32, f32)> {
        let Some(format) = self.audio else {
            return Vec::new();
        };
        {
            let mut state = self.ring.lock();
            for packet in &mut state.queue {
                self.backlog.extend(std::mem::take(&mut packet.audio));
            }
        }
        let channels = usize::from(format.channels);
        let frames = (self.backlog.len() / channels).min(max_frames);
        let mut out = Vec::with_capacity(frames);
        for _ in 0..frames {
            let left = self.backlog.pop_front().unwrap_or(0);
            let right = if channels == 1 {
                left
            } else {
                self.backlog.pop_front().unwrap_or(0)
            };
            for _ in 2..channels {
                self.backlog.pop_front();
            }
            out.push((f32::from(left) / 32768.0, f32::from(right) / 32768.0));
        }
        self.stats.audio_pushed += frames as u64;
        out
    }

    /// True when no more audio will come: the decoder is done and the backlog
    /// holds less than one frame. Only meaningful after a [`take_audio`] call
    /// that pulled everything the ring held.
    ///
    /// [`take_audio`]: Self::take_audio
    #[must_use]
    pub fn audio_exhausted(&self) -> bool {
        match self.audio {
            None => true,
            Some(f) => self.ring.is_done() && self.backlog.len() < usize::from(f.channels),
        }
    }

    /// Audio frames handed out so far.
    #[must_use]
    pub const fn audio_pushed(&self) -> u64 {
        self.stats.audio_pushed
    }

    /// Everything was shown and, with sound, handed to the player: the
    /// decoder is done, nothing waits in the ring and no audio is left.
    /// (Sound already handed over may still be playing; see
    /// `MovieClock::audio_buffered`.)
    #[must_use]
    pub fn finished(&self) -> bool {
        let video = self.ring.is_done() && self.ring.is_empty();
        let sound = self.audio.is_none_or(|f| {
            self.backlog.len() < usize::from(f.channels) && self.ring_audio_empty()
        });
        video && sound
    }

    fn ring_audio_empty(&self) -> bool {
        self.ring.lock().queue.iter().all(|p| p.audio.is_empty())
    }

    /// The ring (for the glue's stats).
    #[must_use]
    pub const fn ring(&self) -> &Arc<Ring> {
        &self.ring
    }
}

// ---------------------------------------------------------------------------
// The clock.
// ---------------------------------------------------------------------------

/// The movie's presentation time. Never goes backwards.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MovieClock {
    now: f64,
    /// Most `get_frames_available()` seen: the generator's buffer size.
    capacity: u64,
}

impl MovieClock {
    /// Current time in seconds.
    #[must_use]
    pub const fn now(&self) -> f64 {
        self.now
    }

    /// Takes a time the caller keeps itself; never goes backwards.
    pub fn observe(&mut self, time: f64) -> f64 {
        if time.is_finite() {
            self.now = self.now.max(time);
        }
        self.now
    }

    /// Wall-clock driving, for movies without sound or when the caller keeps
    /// its own time: advance by `delta` seconds, but only once the first
    /// picture exists (a slow start never makes the movie skip its opening).
    pub fn tick_wall(&mut self, delta: f64, started: bool) -> f64 {
        if started && delta.is_finite() && delta > 0.0 {
            self.now += delta;
        }
        self.now
    }

    /// Records the generator's `get_frames_available()` and returns how many
    /// frames sit unplayed in it. The first call (before anything is pushed)
    /// sees an empty buffer and so learns its size.
    pub fn audio_buffered(&mut self, available: u64) -> u64 {
        self.capacity = self.capacity.max(available);
        self.capacity - available.min(self.capacity)
    }

    /// Audio driving: position is frames pushed minus frames still buffered,
    /// over the sample rate. When the sound is over (`exhausted` and nothing
    /// buffered) the clock goes on by `delta` of wall time so a picture track
    /// longer than the sound still finishes. Returns the new time.
    pub fn tick_audio(
        &mut self,
        pushed: u64,
        buffered: u64,
        sample_rate: u32,
        exhausted: bool,
        delta: f64,
    ) -> f64 {
        let position = pushed.saturating_sub(buffered) as f64 / f64::from(sample_rate.max(1));
        if exhausted && buffered == 0 {
            let base = self.now.max(position);
            self.now = base
                + if delta.is_finite() && delta > 0.0 {
                    delta
                } else {
                    0.0
                };
        } else {
            self.now = self.now.max(position);
        }
        self.now
    }
}

// ---------------------------------------------------------------------------
// Plane copies.
// ---------------------------------------------------------------------------

/// Copies a `width x height` window of a plane with row pitch `stride` into
/// `dst` (tightly packed, `width * height` bytes). Short source rows (a
/// malformed frame) leave zeros. Returns false when `dst` has the wrong size.
pub fn copy_plane(src: &[u8], stride: usize, width: usize, height: usize, dst: &mut [u8]) -> bool {
    if dst.len() != width * height {
        return false;
    }
    if width == 0 {
        return true;
    }
    if stride == width && src.len() >= dst.len() {
        dst.copy_from_slice(&src[..dst.len()]);
        return true;
    }
    for (row, out) in dst.chunks_exact_mut(width).enumerate().take(height) {
        let start = row * stride;
        match src.get(start..start + width) {
            Some(line) => out.copy_from_slice(line),
            None => out.fill(0),
        }
    }
    true
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use cotoroid_formats::bik::BikAudioTrack;

    fn header(fps_num: u32, fps_den: u32, frames: u32, audio: Option<(u32, u16)>) -> BikHeader {
        BikHeader {
            revision: b'i',
            width: 4,
            height: 4,
            frame_count: frames,
            fps_num,
            fps_den,
            flags: 0,
            has_alpha: false,
            largest_frame_size: 0,
            audio_tracks: audio
                .map(|(sample_rate, channels)| BikAudioTrack {
                    index: 0,
                    id: 0,
                    sample_rate,
                    channels,
                    use_dct: false,
                    flags: 0,
                })
                .into_iter()
                .collect(),
        }
    }

    fn frame() -> YuvFrame {
        YuvFrame {
            width: 4,
            height: 4,
            y: vec![0; 16],
            u: vec![0; 4],
            v: vec![0; 4],
            a: None,
            stride_y: 4,
            stride_uv: 2,
        }
    }

    fn packet(index: u64, audio: Vec<i16>) -> Packet {
        Packet {
            index,
            frame: frame(),
            audio,
        }
    }

    #[test]
    fn a11b_a_stopped_ring_ends_the_decoder_even_when_every_frame_fails() {
        let ring = Ring::new(2);
        ring.stop();
        let mut calls = 0u64;
        decode_loop(&ring, false, || {
            calls += 1;
            // A hostile file: millions of frames, every one an error.
            if calls > 5_000_000 {
                return (calls, Ok(None));
            }
            (calls, Err(BikError::Corrupt("test")))
        });
        assert!(
            calls <= 1,
            "the loop kept decoding after stop: {calls} calls"
        );
        assert_eq!(ring.errors(), 1);
    }

    fn pipeline(frames: u32, audio: Option<(u32, u16)>, cap: usize) -> (Pipeline, Arc<Ring>) {
        let ring = Arc::new(Ring::new(cap));
        let p = Pipeline::new(Arc::clone(&ring), &header(30000, 1001, frames, audio));
        (p, ring)
    }

    #[test]
    fn pts_follows_the_fps_fraction() {
        let t = FrameTiming::new(30000, 1001);
        assert!((t.fps() - 29.97).abs() < 0.01);
        assert_eq!(t.pts(0), 0.0);
        assert!((t.pts(30) - 1.001).abs() < 1e-9);
        assert_eq!(t.index_at(0.0), 0);
        assert_eq!(t.index_at(-1.0), 0);
        assert_eq!(t.index_at(f64::NAN), 0);
        // exactly on a frame's due time is that frame
        for i in [1_u64, 7, 29, 30, 1000, 4321] {
            assert_eq!(t.index_at(t.pts(i)), i, "frame {i}");
        }
        assert_eq!(t.index_at(t.pts(5) + 0.001), 5);
        assert_eq!(t.index_at(t.pts(6) - 0.001), 5);
    }

    #[test]
    fn a_malformed_rate_falls_back() {
        assert_eq!(FrameTiming::new(0, 5).fps(), 30.0);
        assert_eq!(FrameTiming::new(5, 0).fps(), 30.0);
    }

    #[test]
    fn names_are_normalised() {
        assert_eq!(normalise_name(" LIVE_1a.BIK "), "live_1a");
        assert_eq!(normalise_name("Legal"), "legal");
    }

    #[test]
    fn a_frame_that_is_due_is_shown_and_a_future_one_waits() {
        let (mut p, ring) = pipeline(10, None, 4);
        assert!(p.advance(0.0).is_none());
        assert!(ring.try_push(packet(0, vec![])));
        assert!(ring.try_push(packet(1, vec![])));
        assert_eq!(p.advance(0.0).map(|f| f.index), Some(0));
        // ahead of the clock: hold
        assert!(p.advance(0.01).is_none());
        assert_eq!(p.shown_index(), Some(0));
        assert_eq!(p.advance(p.timing().pts(1)).map(|f| f.index), Some(1));
        assert_eq!(p.stats().shown, 2);
        assert_eq!(p.stats().dropped, 0);
    }

    #[test]
    fn behind_the_clock_drops_to_the_newest_due_frame() {
        let (mut p, ring) = pipeline(20, None, 8);
        for i in 0..6 {
            assert!(ring.try_push(packet(i, vec![])));
        }
        let t = p.timing().pts(4) + 0.001;
        assert_eq!(p.advance(t).map(|f| f.index), Some(4));
        assert_eq!(p.stats().dropped, 4);
        assert_eq!(p.stats().shown, 1);
        assert_eq!(ring.len(), 1);
        // frame 5 was not due
        assert!(p.advance(t).is_none());
    }

    #[test]
    fn a_clock_past_the_end_shows_the_last_frame_and_finishes() {
        let (mut p, ring) = pipeline(3, None, 8);
        for i in 0..3 {
            assert!(ring.try_push(packet(i, vec![])));
        }
        assert!(!p.finished());
        ring.mark_done();
        assert!(!p.finished(), "frames are still waiting");
        assert_eq!(p.advance(1000.0).map(|f| f.index), Some(2));
        assert!(p.finished());
    }

    #[test]
    fn an_empty_movie_is_finished_when_the_decoder_is() {
        let (p, ring) = pipeline(0, None, 2);
        assert!(!p.finished());
        ring.mark_done();
        assert!(p.finished());
    }

    #[test]
    fn the_ring_is_bounded() {
        let ring = Ring::new(2);
        assert_eq!(ring.capacity(), 2);
        assert!(ring.try_push(packet(0, vec![])));
        assert!(ring.try_push(packet(1, vec![])));
        assert!(!ring.try_push(packet(2, vec![])));
        assert_eq!(ring.len(), 2);
        assert_eq!(Ring::new(0).capacity(), 1);
    }

    #[test]
    fn a_blocked_producer_wakes_when_the_consumer_takes_a_frame_and_leaves_on_stop() {
        let ring = Arc::new(Ring::new(1));
        assert!(ring.push_blocking(packet(0, vec![])));
        let producer = {
            let ring = Arc::clone(&ring);
            std::thread::spawn(move || ring.push_blocking(packet(1, vec![])))
        };
        let mut p = Pipeline::new(Arc::clone(&ring), &header(30, 1, 5, None));
        // the consumer takes frame 0, the producer's frame 1 goes in
        assert_eq!(p.advance(0.0).map(|f| f.index), Some(0));
        assert!(producer.join().unwrap());
        assert_eq!(ring.len(), 1);
        // a full ring and a stop: the producer returns false
        let blocked = {
            let ring = Arc::clone(&ring);
            std::thread::spawn(move || ring.push_blocking(packet(2, vec![])))
        };
        ring.stop();
        assert!(!blocked.join().unwrap());
    }

    #[test]
    fn audio_is_converted_and_counted() {
        let (mut p, ring) = pipeline(10, Some((48000, 2)), 4);
        assert!(ring.try_push(packet(0, vec![16384, -16384, 32767, -32768])));
        let out = p.take_audio(10);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0], (0.5, -0.5));
        assert!((out[1].0 - 0.999_969).abs() < 1e-5);
        assert_eq!(out[1].1, -1.0);
        assert_eq!(p.audio_pushed(), 2);
        // nothing twice
        assert!(p.take_audio(10).is_empty());
    }

    #[test]
    fn mono_is_duplicated_and_extra_channels_ignored() {
        let (mut p, ring) = pipeline(10, Some((22050, 1)), 4);
        assert!(ring.try_push(packet(0, vec![8192, -8192])));
        assert_eq!(p.take_audio(8), vec![(0.25, 0.25), (-0.25, -0.25)]);
        let (mut p, ring) = pipeline(10, Some((22050, 3)), 4);
        assert!(ring.try_push(packet(0, vec![8192, 16384, 111, -8192, -16384, 222])));
        assert_eq!(p.take_audio(8), vec![(0.25, 0.5), (-0.25, -0.5)]);
    }

    #[test]
    fn audio_respects_the_room_asked_for_and_keeps_the_rest() {
        let (mut p, ring) = pipeline(10, Some((48000, 2)), 4);
        assert!(ring.try_push(packet(0, vec![1, 1, 2, 2, 3, 3])));
        assert_eq!(p.take_audio(2).len(), 2);
        assert_eq!(p.take_audio(0).len(), 0);
        assert_eq!(p.take_audio(5).len(), 1);
        assert_eq!(p.audio_pushed(), 3);
    }

    #[test]
    fn dropped_frames_keep_their_sound() {
        let (mut p, ring) = pipeline(20, Some((48000, 2)), 8);
        for i in 0..5 {
            assert!(ring.try_push(packet(i, vec![100, 100, 100, 100])));
        }
        // far behind: only frame 4 is shown, but 5 packets of sound survive
        assert_eq!(p.advance(p.timing().pts(4)).map(|f| f.index), Some(4));
        assert_eq!(p.stats().dropped, 4);
        assert_eq!(p.take_audio(100).len(), 10);
    }

    #[test]
    fn sound_runs_ahead_of_the_picture() {
        let (mut p, ring) = pipeline(20, Some((48000, 2)), 8);
        for i in 0..3 {
            assert!(ring.try_push(packet(i, vec![5, 5])));
        }
        // nothing shown yet, all three packets' audio is available
        assert_eq!(p.take_audio(100).len(), 3);
        assert_eq!(p.advance(0.0).map(|f| f.index), Some(0));
        // frame 0's audio is not given twice
        assert!(p.take_audio(100).is_empty());
    }

    #[test]
    fn finished_waits_for_the_sound_to_be_handed_over() {
        let (mut p, ring) = pipeline(1, Some((48000, 2)), 4);
        assert!(ring.try_push(packet(0, vec![1, 1, 2, 2])));
        ring.mark_done();
        assert_eq!(p.advance(0.0).map(|f| f.index), Some(0));
        assert!(!p.finished(), "two audio frames are still waiting");
        assert!(!p.audio_exhausted());
        assert_eq!(p.take_audio(1).len(), 1);
        assert!(!p.finished());
        assert_eq!(p.take_audio(1).len(), 1);
        assert!(p.finished());
        assert!(p.audio_exhausted());
    }

    #[test]
    fn wall_clock_waits_for_the_first_picture() {
        let mut c = MovieClock::default();
        assert_eq!(c.tick_wall(0.5, false), 0.0);
        assert_eq!(c.tick_wall(0.25, true), 0.25);
        assert_eq!(c.tick_wall(-1.0, true), 0.25);
        assert_eq!(c.tick_wall(f64::NAN, true), 0.25);
    }

    #[test]
    fn audio_clock_is_pushed_minus_buffered() {
        let mut c = MovieClock::default();
        // empty generator of 24000 frames: learns its size
        assert_eq!(c.audio_buffered(24000), 0);
        // 12000 pushed, nothing consumed yet: 12000 buffered
        let buffered = c.audio_buffered(12000);
        assert_eq!(buffered, 12000);
        assert_eq!(c.tick_audio(12000, buffered, 48000, false, 0.0), 0.0);
        // 6000 consumed
        let buffered = c.audio_buffered(18000);
        assert_eq!(buffered, 6000);
        assert!((c.tick_audio(12000, buffered, 48000, false, 0.0) - 0.125).abs() < 1e-12);
        // never backwards
        assert!((c.tick_audio(12000, 9000, 48000, false, 0.0) - 0.125).abs() < 1e-12);
    }

    #[test]
    fn the_clock_runs_on_after_the_sound_ends() {
        let mut c = MovieClock::default();
        let t = c.tick_audio(48000, 0, 48000, true, 0.1);
        assert!((t - 1.1).abs() < 1e-12);
        let t = c.tick_audio(48000, 0, 48000, true, 0.1);
        assert!((t - 1.2).abs() < 1e-12);
        // still buffered: no extrapolation
        let mut c = MovieClock::default();
        let t = c.tick_audio(48000, 4800, 48000, true, 0.1);
        assert!((t - 0.9).abs() < 1e-12);
    }

    #[test]
    fn planes_are_copied_without_the_stride_padding() {
        let src = [1, 2, 3, 9, 4, 5, 6, 9];
        let mut dst = [0_u8; 6];
        assert!(copy_plane(&src, 4, 3, 2, &mut dst));
        assert_eq!(dst, [1, 2, 3, 4, 5, 6]);
        let mut dst = [0_u8; 6];
        assert!(copy_plane(&[1, 2, 3, 4, 5, 6], 3, 3, 2, &mut dst));
        assert_eq!(dst, [1, 2, 3, 4, 5, 6]);
        // truncated source leaves zeros, wrong destination is refused
        let mut dst = [7_u8; 6];
        assert!(copy_plane(&[1, 2, 3, 9], 4, 3, 2, &mut dst));
        assert_eq!(dst, [1, 2, 3, 0, 0, 0]);
        assert!(!copy_plane(&src, 4, 3, 2, &mut [0_u8; 5]));
    }

    #[test]
    fn a_missing_movie_is_an_error_not_a_panic() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("paths.toml");
        std::fs::write(&cfg, "").unwrap();
        // whatever the configuration says, a bad name or no install is Err
        assert!(find_movie(Some(&cfg), dir.path(), "", "").is_err());
        assert!(find_movie(Some(&cfg), dir.path(), "", "no_such_movie").is_err());
    }
}
