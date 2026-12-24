// SPDX-License-Identifier: GPL-3.0-or-later

//! `CotoroidMovie`: plays a Bink (`.bik`) movie of the game install. Glue
//! only; the decoding thread, ring, clock and frame choice are in
//! [`crate::movie_player`] and are tested without Godot.
//!
//! It needs no world: it finds `movies/<resref>.bik` through the configured
//! content profile (the same `config/local.paths.toml` search `load_module`
//! uses, ADR-0007's `movies` stream layer, file names matched
//! case-insensitively), so it works for the startup movies and the main
//! menu's Movies item as well as in game.
//!
//! # Pictures
//!
//! Three `L8` textures, made once at `open` and updated in place:
//! `texture_y()` (width x height), `texture_u()` and `texture_v()` (half
//! resolution, rounded up). The shader converts to RGB with BT.601
//! limited-range, the matrix FFmpeg uses for Bink's `yuv420p`:
//!
//! ```text
//! y = (Y - 16/255) * 255/219;  u = (U - 128/255) * 255/224;  v = (V - 128/255) * 255/224
//! r = y + 1.402 v;  g = y - 0.344136 u - 0.714136 v;  b = y + 1.772 u
//! ```
//!
//! (Sample the planes with linear filtering; U and V are half size.)
//!
//! # Sound and time
//!
//! With sound, time follows what the speakers have played: make an
//! `AudioStreamGenerator` whose `mix_rate` is `audio_sample_rate()` and whose
//! `buffer_length` is at least 0.5, play it, and call `update_audio` each
//! frame. Without sound (`has_audio()` false) use `update_wall`.
//!
//! ```gdscript
//! var movie := CotoroidMovie.new()
//! if not movie.open("legal"):              # lowercase or any case, no extension
//!     push_warning(movie.last_error()); return
//! var gen := AudioStreamGenerator.new()
//! gen.mix_rate = movie.audio_sample_rate()
//! gen.buffer_length = 0.5
//! var player := AudioStreamPlayer.new(); player.stream = gen; add_child(player)
//! player.play()                            # start before the first update_audio
//! var playback: AudioStreamGeneratorPlayback = player.get_stream_playback()
//! material.set_shader_parameter("tex_y", movie.texture_y())   # likewise u, v
//!
//! func _process(delta):
//!     var changed: bool
//!     if movie.has_audio():
//!         changed = movie.update_audio(playback, delta)
//!     else:
//!         changed = movie.update_wall(delta)
//!     if movie.finished():
//!         movie.close(); done.emit()
//! ```
//!
//! `update_audio` is `audio_push` plus the clock
//! `(frames pushed - frames still buffered) / sample_rate`, where buffered is
//! the generator's size minus `get_frames_available()`. The size is learned
//! from the first call, so the first `update_audio` must run before the
//! generator holds anything (do not push into the playback yourself). The
//! clock reads in whole mixer chunks, so it advances in small steps; a movie
//! at 29.97 fps is still shown at the right frame. If you prefer your own
//! clock, call `audio_push(playback)` and `update(seconds)` yourself. Wall time
//! takes over when the sound ends before the picture does.
//!
//! Frames behind the clock are dropped (the newest due frame is shown, the
//! decoder never stalls the picture); a frame ahead of it is held. Skipping a
//! movie is `close()`.

#![allow(missing_debug_implementations)] // the type gdext generates for `#[godot_api]` has no Debug

use std::path::PathBuf;
use std::sync::Arc;

use godot::classes::image::Format;
use godot::classes::{
    AudioStreamGeneratorPlayback, IRefCounted, Image, ImageTexture, ProjectSettings, RefCounted,
};
use godot::prelude::*;

use cotoroid_formats::bik::{BikDecoder, YuvFrame};

use crate::movie_player::{
    MovieClock, Pipeline, RING_CAPACITY, Ring, Worker, copy_plane, find_movie, list_movies,
};

#[derive(Debug)]
/// One plane's texture, its image and the buffer the rows are copied into.
struct Plane {
    width: usize,
    height: usize,
    buffer: PackedByteArray,
    image: Gd<Image>,
    texture: Gd<ImageTexture>,
}

impl Plane {
    fn new(width: usize, height: usize, fill: u8) -> Option<Self> {
        let mut buffer = PackedByteArray::new();
        buffer.resize(width * height);
        buffer.fill(fill);
        let image = Image::create_from_data(
            i32::try_from(width).ok()?,
            i32::try_from(height).ok()?,
            false,
            Format::L8,
            &buffer,
        )?;
        let texture = ImageTexture::create_from_image(&image)?;
        Some(Self {
            width,
            height,
            buffer,
            image,
            texture,
        })
    }

    fn upload(&mut self, src: &[u8], stride: usize) {
        if !copy_plane(
            src,
            stride,
            self.width,
            self.height,
            self.buffer.as_mut_slice(),
        ) {
            return;
        }
        let (Ok(w), Ok(h)) = (i32::try_from(self.width), i32::try_from(self.height)) else {
            return;
        };
        self.image.set_data(w, h, false, Format::L8, &self.buffer);
        self.texture.update(&self.image);
    }
}

#[derive(Debug)]
struct Open {
    width: i64,
    height: i64,
    fps: f64,
    duration: f64,
    frame_count: i64,
    has_alpha: bool,
    audio_rate: i64,
    audio_channels: i64,
    pipeline: Pipeline,
    clock: MovieClock,
    planes: [Plane; 3],
    // Dropped after `pipeline` (declaration order), which holds the ring the
    // worker's drop closes.
    _worker: Worker,
}

/// A Bink movie of the install: decoded on its own thread, shown as three
/// luma/chroma textures. See the module documentation for the usage.
#[derive(GodotClass, Debug)]
#[class(base=RefCounted)]
pub struct CotoroidMovie {
    /// Config file for `open`; empty = search `config/local.paths.toml`
    /// upward from the project directory.
    #[export]
    config_file: GString,
    /// Content profile (`k1-patched`, `k1-vanilla`); empty = the configured one.
    #[export]
    profile: GString,
    open: Option<Open>,
    error: GString,
    base: Base<RefCounted>,
}

#[godot_api]
impl IRefCounted for CotoroidMovie {
    fn init(base: Base<RefCounted>) -> Self {
        Self {
            config_file: GString::new(),
            profile: GString::new(),
            open: None,
            error: GString::new(),
            base,
        }
    }
}

impl CotoroidMovie {
    fn search_from() -> PathBuf {
        PathBuf::from(
            ProjectSettings::singleton()
                .globalize_path("res://")
                .to_string(),
        )
    }

    fn config(&self) -> Option<PathBuf> {
        let c = self.config_file.to_string();
        (!c.is_empty()).then(|| PathBuf::from(c))
    }

    fn start(&mut self, bytes: Arc<[u8]>) -> Result<(), String> {
        let decoder = BikDecoder::new(bytes).map_err(|e| format!("not a playable movie: {e}"))?;
        let header = decoder.header().clone();
        let (w, h) = (header.width as usize, header.height as usize);
        let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
        let make =
            |w, h, fill| Plane::new(w, h, fill).ok_or_else(|| "cannot make textures".to_owned());
        // Black in limited range until the first picture arrives.
        let planes = [make(w, h, 16)?, make(cw, ch, 128)?, make(cw, ch, 128)?];
        let ring = Arc::new(Ring::new(RING_CAPACITY));
        let pipeline = Pipeline::new(Arc::clone(&ring), &header);
        let worker = Worker::spawn(decoder, ring, pipeline.audio_format().is_some())?;
        let audio = pipeline.audio_format();
        self.open = Some(Open {
            width: i64::from(header.width),
            height: i64::from(header.height),
            fps: header.fps(),
            duration: header.duration_millis() as f64 / 1000.0,
            frame_count: i64::from(header.frame_count),
            has_alpha: header.has_alpha,
            audio_rate: audio.map_or(0, |a| i64::from(a.sample_rate)),
            audio_channels: audio.map_or(0, |a| i64::from(a.channels)),
            pipeline,
            clock: MovieClock::default(),
            planes,
            _worker: worker,
        });
        Ok(())
    }

    fn present(open: &mut Open) -> bool {
        let clock = open.clock.now();
        let Some(packet) = open.pipeline.advance(clock) else {
            return false;
        };
        let frame: &YuvFrame = &packet.frame;
        let [y, u, v] = &mut open.planes;
        y.upload(&frame.y, frame.stride_y);
        u.upload(&frame.u, frame.stride_uv);
        v.upload(&frame.v, frame.stride_uv);
        true
    }

    fn push_audio(open: &mut Open, playback: &mut Gd<AudioStreamGeneratorPlayback>) -> i64 {
        let available = u64::try_from(playback.get_frames_available()).unwrap_or(0);
        // Learns the generator's size on the first, still empty, call.
        open.clock.audio_buffered(available);
        let frames = open
            .pipeline
            .take_audio(usize::try_from(available).unwrap_or(0));
        if frames.is_empty() {
            return 0;
        }
        let buffer: PackedVector2Array = frames.iter().map(|&(l, r)| Vector2::new(l, r)).collect();
        playback.push_buffer(&buffer);
        i64::try_from(frames.len()).unwrap_or(i64::MAX)
    }
}

#[godot_api]
impl CotoroidMovie {
    /// Opens movie `resref` (any case, `.bik` optional) of the configured
    /// install and starts decoding. Any movie open before is closed. False
    /// when the movie is missing or cannot be played; `last_error()` says why.
    #[func]
    fn open(&mut self, resref: GString) -> bool {
        self.close();
        let name = resref.to_string();
        let result = find_movie(
            self.config().as_deref(),
            &Self::search_from(),
            &self.profile.to_string(),
            &name,
        )
        .and_then(|bytes| self.start(bytes));
        self.finish_open(result, &name)
    }

    /// Opens a movie from its file bytes (tests, downloaded content). False
    /// when they are not a playable Bink file.
    #[func]
    fn open_bytes(&mut self, data: PackedByteArray) -> bool {
        self.close();
        let bytes: Arc<[u8]> = Arc::from(data.as_slice());
        let result = self.start(bytes);
        self.finish_open(result, "<bytes>")
    }

    /// The resrefs of every movie of the install (lowercase, sorted), for a
    /// Movies menu. Empty when no content is configured (`last_error()` says why).
    #[func]
    fn list(&mut self) -> PackedStringArray {
        let listed = list_movies(
            self.config().as_deref(),
            &Self::search_from(),
            &self.profile.to_string(),
        );
        match listed {
            Ok(names) => {
                self.error = GString::new();
                names.iter().map(|s| GString::from(s.as_str())).collect()
            }
            Err(message) => {
                self.error = GString::from(message.as_str());
                PackedStringArray::new()
            }
        }
    }

    /// Why the last `open` failed (empty after a success).
    #[func]
    fn last_error(&self) -> GString {
        self.error.clone()
    }

    /// Whether a movie is open.
    #[func]
    fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Stops decoding, joins the thread and forgets the movie. The textures
    /// already handed out stay valid, showing the last picture.
    #[func]
    fn close(&mut self) {
        self.open = None;
    }

    /// Picture width in pixels (0 when closed).
    #[func]
    fn width(&self) -> i64 {
        self.open.as_ref().map_or(0, |o| o.width)
    }

    /// Picture height in pixels (0 when closed).
    #[func]
    fn height(&self) -> i64 {
        self.open.as_ref().map_or(0, |o| o.height)
    }

    /// Frames per second (0 when closed).
    #[func]
    fn fps(&self) -> f64 {
        self.open.as_ref().map_or(0.0, |o| o.fps)
    }

    /// Frames in the file.
    #[func]
    fn frame_count(&self) -> i64 {
        self.open.as_ref().map_or(0, |o| o.frame_count)
    }

    /// Length in seconds.
    #[func]
    fn duration_seconds(&self) -> f64 {
        self.open.as_ref().map_or(0.0, |o| o.duration)
    }

    /// Whether the movie has sound (track 0 is used).
    #[func]
    fn has_audio(&self) -> bool {
        self.open.as_ref().is_some_and(|o| o.audio_rate > 0)
    }

    /// Sound sample rate in Hz (0 without sound).
    #[func]
    fn audio_sample_rate(&self) -> i64 {
        self.open.as_ref().map_or(0, |o| o.audio_rate)
    }

    /// Channels of the sound in the file (0 without sound); `audio_push`
    /// always delivers stereo.
    #[func]
    fn audio_channels(&self) -> i64 {
        self.open.as_ref().map_or(0, |o| o.audio_channels)
    }

    /// Whether the file carries an alpha plane. It is decoded but not
    /// uploaded; none of the game's movies has one.
    #[func]
    fn has_alpha(&self) -> bool {
        self.open.as_ref().is_some_and(|o| o.has_alpha)
    }

    /// The luma plane (`L8`, width x height). Null when closed.
    #[func]
    fn texture_y(&self) -> Option<Gd<ImageTexture>> {
        self.open.as_ref().map(|o| o.planes[0].texture.clone())
    }

    /// The CPU copy of the luma picture on `texture_y()`, for a still or a
    /// check (a headless Godot has no GPU texture to read back). Null when
    /// closed.
    #[func]
    fn luma_image(&self) -> Option<Gd<Image>> {
        self.open.as_ref().map(|o| o.planes[0].image.clone())
    }

    /// The blue-difference chroma plane (`L8`, half resolution).
    #[func]
    fn texture_u(&self) -> Option<Gd<ImageTexture>> {
        self.open.as_ref().map(|o| o.planes[1].texture.clone())
    }

    /// The red-difference chroma plane (`L8`, half resolution).
    #[func]
    fn texture_v(&self) -> Option<Gd<ImageTexture>> {
        self.open.as_ref().map(|o| o.planes[2].texture.clone())
    }

    /// Pushes the sound that fits into `playback` (as many stereo frames as
    /// `get_frames_available()` allows; mono is duplicated) and returns how
    /// many frames were pushed. Does not touch the clock.
    #[func]
    fn audio_push(&mut self, mut playback: Gd<AudioStreamGeneratorPlayback>) -> i64 {
        match self.open.as_mut() {
            Some(open) => Self::push_audio(open, &mut playback),
            None => 0,
        }
    }

    /// Shows the picture due at `clock_seconds` (movie time; never moves
    /// backwards). True when the picture on the textures changed.
    #[func]
    fn update(&mut self, clock_seconds: f64) -> bool {
        let Some(open) = self.open.as_mut() else {
            return false;
        };
        open.clock.observe(clock_seconds);
        Self::present(open)
    }

    /// Wall-clock driving for movies without sound: adds `delta` seconds
    /// (once the first picture is decoded) and shows the due picture.
    #[func]
    fn update_wall(&mut self, delta: f64) -> bool {
        let Some(open) = self.open.as_mut() else {
            return false;
        };
        let started = open.pipeline.started();
        open.clock.tick_wall(delta, started);
        Self::present(open)
    }

    /// Sound-driven update: `audio_push`, then the clock from what the
    /// generator has played, then the due picture. `delta` is only used when
    /// the sound ended before the picture. Without sound it is
    /// `update_wall(delta)`. True when the picture changed.
    #[func]
    fn update_audio(&mut self, mut playback: Gd<AudioStreamGeneratorPlayback>, delta: f64) -> bool {
        let Some(open) = self.open.as_mut() else {
            return false;
        };
        let Some(format) = open.pipeline.audio_format() else {
            let started = open.pipeline.started();
            open.clock.tick_wall(delta, started);
            return Self::present(open);
        };
        Self::push_audio(open, &mut playback);
        let available = u64::try_from(playback.get_frames_available()).unwrap_or(0);
        let buffered = open.clock.audio_buffered(available);
        let exhausted = open.pipeline.audio_exhausted();
        let pushed = open.pipeline.audio_pushed();
        open.clock
            .tick_audio(pushed, buffered, format.sample_rate, exhausted, delta);
        Self::present(open)
    }

    /// The movie time in seconds the last update reached.
    #[func]
    fn clock_seconds(&self) -> f64 {
        self.open.as_ref().map_or(0.0, |o| o.clock.now())
    }

    /// True when every picture was shown and, with sound, every sound frame
    /// was pushed (up to the generator's buffer, 0.5 s, may still be
    /// playing: wait that long before freeing the player if the tail matters).
    /// False when closed.
    #[func]
    fn finished(&self) -> bool {
        self.open.as_ref().is_some_and(|o| o.pipeline.finished())
    }

    /// Index of the picture on the textures, -1 before the first.
    #[func]
    fn current_frame(&self) -> i64 {
        self.open
            .as_ref()
            .and_then(|o| o.pipeline.shown_index())
            .map_or(-1, |i| i64::try_from(i).unwrap_or(i64::MAX))
    }

    /// Pictures put on the textures so far.
    #[func]
    fn frames_shown(&self) -> i64 {
        self.open.as_ref().map_or(0, |o| {
            i64::try_from(o.pipeline.stats().shown).unwrap_or(i64::MAX)
        })
    }

    /// Pictures skipped because the clock had passed them.
    #[func]
    fn frames_dropped(&self) -> i64 {
        self.open.as_ref().map_or(0, |o| {
            i64::try_from(o.pipeline.stats().dropped).unwrap_or(i64::MAX)
        })
    }

    /// Frames the decoder failed on (they are skipped).
    #[func]
    fn decode_errors(&self) -> i64 {
        self.open.as_ref().map_or(0, |o| {
            i64::try_from(o.pipeline.ring().errors()).unwrap_or(i64::MAX)
        })
    }
}

impl CotoroidMovie {
    fn finish_open(&mut self, result: Result<(), String>, name: &str) -> bool {
        match result {
            Ok(()) => {
                self.error = GString::new();
                true
            }
            Err(message) => {
                godot_warn!("CotoroidMovie: cannot open movie `{name}`");
                self.error = GString::from(message.as_str());
                self.open = None;
                false
            }
        }
    }
}
