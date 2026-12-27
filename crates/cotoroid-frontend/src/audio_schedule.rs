// SPDX-License-Identifier: GPL-3.0-or-later

//! Engine-free repeat scheduling for presentation-only sound objects.
//!
//! The schedule owns a small deterministic PRNG seeded by the frontend from
//! the session seed and entity identity. It does not touch gameplay RNG or
//! emit core events. Time is expressed in authoritative simulation ticks.

/// Core simulation tick rate used to convert content milliseconds to ticks.
pub const AUDIO_TICK_RATE_HZ: u64 = 60;

/// Converts milliseconds to ticks, rounding up so positive delays stay positive.
#[must_use]
pub fn milliseconds_to_ticks(milliseconds: u32) -> u64 {
    (u64::from(milliseconds) * AUDIO_TICK_RATE_HZ).div_ceil(1000)
}

/// Audio settings copied from the resolved sound-object presentation view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepeatSettings {
    /// Candidate resource resrefs, in content order.
    pub resources: Vec<String>,
    /// Base interval between cues in ticks.
    pub interval_ticks: u64,
    /// Uniform interval variation on either side of the base, in ticks.
    pub interval_variation_ticks: u64,
    /// Pitch variation in thousandths around 1.0.
    pub pitch_variation_permille: u16,
    /// Base volume in native UTS units (0–127).
    pub volume: u8,
    /// Volume variation in native UTS units.
    pub volume_variation: u8,
    /// The object is active when the module loads.
    pub active: bool,
    /// Single-buffer continuous mode; the frontend loops the stream directly.
    pub continuous: bool,
    /// Wraps a multi-resource playlist after its last resource.
    pub looping: bool,
    /// Choose resources randomly; when false, cycle through them in order.
    pub random: bool,
    /// Include a deterministic X/Y point around the object.
    pub random_position: bool,
    /// Random X range in millimetres.
    pub random_range_x_mm: u32,
    /// Random Y range in millimetres.
    pub random_range_y_mm: u32,
}

/// One presentation cue emitted when a repeat becomes due.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioRepeatCue {
    /// Authoritative tick when this cue became due.
    pub tick: u64,
    /// Index into [`RepeatSettings::resources`].
    pub resource_index: usize,
    /// Playback pitch as thousandths of the neutral pitch (1000 = 1.0).
    pub pitch_milli: u16,
    /// Playback volume in native UTS units, clamped to 0–127.
    pub volume: u8,
    /// Random X/Y placement offset in millimetres, when enabled.
    pub position_offset_mm: Option<(i32, i32)>,
}

/// Deterministic, engine-free scheduler for one sound object.
#[derive(Debug, Clone)]
pub struct AudioSchedule {
    rng: SplitMix64,
    settings: RepeatSettings,
    next_tick: Option<u64>,
    observed_tick: u64,
    sequential_resource: usize,
    played: Vec<bool>,
    played_count: usize,
}

impl AudioSchedule {
    /// Starts a new session schedule at `now_tick`.
    #[must_use]
    pub fn new(seed: u64, now_tick: u64, settings: RepeatSettings) -> Self {
        let resource_count = settings.resources.len();
        Self {
            rng: SplitMix64::new(seed),
            settings,
            next_tick: None,
            observed_tick: now_tick,
            sequential_resource: 0,
            played: vec![false; resource_count],
            played_count: 0,
        }
    }

    /// Advances to an authoritative tick and returns due playback cues.
    ///
    /// Pausing shifts the next due time by the elapsed ticks, freezing this
    /// schedule. A backwards clock observation is ignored. A due cue suspends
    /// further repeats until the frontend calls [`AudioSchedule::playback_started`]
    /// with the selected stream's measured duration.
    pub fn advance(&mut self, now_tick: u64, paused: bool) -> Vec<AudioRepeatCue> {
        if now_tick <= self.observed_tick {
            return Vec::new();
        }
        let elapsed = now_tick - self.observed_tick;
        self.observed_tick = now_tick;
        if paused {
            self.next_tick = self.next_tick.map(|tick| tick.saturating_add(elapsed));
            return Vec::new();
        }
        if !self.should_schedule() {
            return Vec::new();
        }
        let Some(due_tick) = self.next_tick else {
            return Vec::new();
        };
        if due_tick > now_tick {
            return Vec::new();
        }
        self.next_tick = None;
        vec![self.next_cue(due_tick)]
    }

    /// Selects and returns the initial clip with deterministic playback
    /// variations. After the frontend loads it and measures its duration, it
    /// calls [`AudioSchedule::playback_started`] to arm the next repeat.
    pub fn start(&mut self, start_tick: u64) -> Option<AudioRepeatCue> {
        if !self.settings.active || self.settings.resources.is_empty() {
            return None;
        }
        Some(self.next_cue(start_tick))
    }

    /// Arms the next playlist item at `start_tick + duration_ticks + sampled delay`.
    /// The frontend calls this when it starts the initial or repeated clip,
    /// using the duration of the prepared stream and selected resource index.
    pub fn playback_started(
        &mut self,
        start_tick: u64,
        duration_ticks: u64,
        resource_index: usize,
    ) {
        self.observed_tick = self.observed_tick.max(start_tick);
        if resource_index >= self.played.len() {
            self.next_tick = None;
            return;
        }
        if !self.played[resource_index] {
            self.played[resource_index] = true;
            self.played_count += 1;
        }
        self.sequential_resource = (resource_index + 1) % self.played.len();
        if !self.should_schedule() {
            self.next_tick = None;
            return;
        }
        let delay = sample_interval(&mut self.rng, &self.settings).max(1);
        self.next_tick = Some(
            start_tick
                .saturating_add(duration_ticks)
                .saturating_add(delay),
        );
    }

    /// Enables or disables future repeats without replacing the seeded RNG.
    pub fn set_active(&mut self, active: bool) {
        self.settings.active = active;
        if !active {
            self.next_tick = None;
        }
    }

    fn should_schedule(&self) -> bool {
        if !self.settings.active || self.settings.resources.is_empty() {
            return false;
        }
        if self.settings.resources.len() == 1 && self.settings.continuous {
            return false;
        }
        self.settings.looping || self.played_count < self.played.len()
    }

    fn next_cue(&mut self, tick: u64) -> AudioRepeatCue {
        let resource_index = if self.settings.random {
            if self.settings.looping {
                (self.rng.next() % self.settings.resources.len() as u64) as usize
            } else {
                let remaining = self.played.iter().filter(|played| !**played).count();
                let mut selected = (self.rng.next() % remaining as u64) as usize;
                self.played
                    .iter()
                    .position(|played| {
                        if *played {
                            false
                        } else if selected == 0 {
                            true
                        } else {
                            selected -= 1;
                            false
                        }
                    })
                    .unwrap_or(0)
            }
        } else {
            if self.settings.looping {
                self.sequential_resource % self.settings.resources.len()
            } else {
                self.played
                    .iter()
                    .enumerate()
                    .skip(self.sequential_resource)
                    .find_map(|(index, played)| (!played).then_some(index))
                    .unwrap_or(0)
            }
        };
        let pitch_delta = sample_signed(
            &mut self.rng,
            u64::from(self.settings.pitch_variation_permille),
        );
        let pitch_milli = (1000i64 + pitch_delta).clamp(1, i64::from(u16::MAX)) as u16;
        let volume_delta = sample_signed(&mut self.rng, u64::from(self.settings.volume_variation));
        let volume = (i64::from(self.settings.volume) + volume_delta).clamp(0, 127) as u8;
        let position_offset_mm = self.settings.random_position.then(|| {
            let x = sample_signed(
                &mut self.rng,
                u64::from(self.settings.random_range_x_mm.min(i32::MAX as u32)),
            );
            let y = sample_signed(
                &mut self.rng,
                u64::from(self.settings.random_range_y_mm.min(i32::MAX as u32)),
            );
            (x as i32, y as i32)
        });
        AudioRepeatCue {
            tick,
            resource_index,
            pitch_milli,
            volume,
            position_offset_mm,
        }
    }
}

fn sample_interval(rng: &mut SplitMix64, settings: &RepeatSettings) -> u64 {
    let variation = settings.interval_variation_ticks;
    let low = settings.interval_ticks.saturating_sub(variation).max(1);
    let high = settings.interval_ticks.saturating_add(variation).max(low);
    low.saturating_add(rng.range(high.saturating_sub(low).saturating_add(1)))
}

fn sample_signed(rng: &mut SplitMix64, magnitude: u64) -> i64 {
    let magnitude = magnitude.min(i64::MAX as u64) as i64;
    rng.range((magnitude as u64).saturating_mul(2).saturating_add(1)) as i64 - magnitude
}

/// Small fixed algorithm so schedule output stays independent of platform RNGs.
#[derive(Debug, Clone)]
struct SplitMix64(u64);

impl SplitMix64 {
    const fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut value = self.0;
        value = (value ^ (value >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        value ^ (value >> 31)
    }

    fn range(&mut self, upper_exclusive: u64) -> u64 {
        if upper_exclusive <= 1 {
            0
        } else {
            self.next() % upper_exclusive
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> RepeatSettings {
        RepeatSettings {
            resources: vec!["one".into(), "two".into(), "three".into()],
            interval_ticks: 4,
            interval_variation_ticks: 2,
            pitch_variation_permille: 120,
            volume: 70,
            volume_variation: 15,
            active: true,
            continuous: true,
            looping: false,
            random: true,
            random_position: true,
            random_range_x_mm: 20,
            random_range_y_mm: 30,
        }
    }

    #[test]
    fn same_seed_and_tick_sequence_produce_identical_cues() {
        let mut a = AudioSchedule::new(0x51eed, 10, settings());
        let mut b = AudioSchedule::new(0x51eed, 10, settings());
        let initial_a = a.start(10).unwrap();
        let initial_b = b.start(10).unwrap();
        assert_eq!(initial_a, initial_b);
        a.playback_started(10, 2, initial_a.resource_index);
        b.playback_started(10, 2, initial_b.resource_index);
        let mut cues_a = Vec::new();
        let mut cues_b = Vec::new();
        for tick in 11..80 {
            for cue in a.advance(tick, false) {
                a.playback_started(cue.tick, 2, cue.resource_index);
                cues_a.push(cue);
            }
            for cue in b.advance(tick, false) {
                b.playback_started(cue.tick, 2, cue.resource_index);
                cues_b.push(cue);
            }
        }
        assert_eq!(cues_a, cues_b);
        assert!(cues_a.len() >= 2);
    }

    #[test]
    fn cues_stay_within_resource_pitch_volume_and_interval_bounds() {
        let mut schedule = AudioSchedule::new(42, 0, settings());
        let initial = schedule.start(0).unwrap();
        schedule.playback_started(0, 3, initial.resource_index);
        let mut cues = vec![initial];
        for tick in 1..100 {
            for cue in schedule.advance(tick, false) {
                schedule.playback_started(cue.tick, 3, cue.resource_index);
                cues.push(cue);
            }
        }
        assert!(!cues.is_empty());
        for cue in &cues {
            assert!(cue.resource_index < 3);
            assert!((880..=1120).contains(&cue.pitch_milli));
            assert!((55..=85).contains(&cue.volume));
            let (x, y) = cue.position_offset_mm.unwrap();
            assert!((-20..=20).contains(&x));
            assert!((-30..=30).contains(&y));
        }
        for pair in cues.windows(2) {
            assert!((5..=9).contains(&(pair[1].tick - pair[0].tick)));
        }
    }

    #[test]
    fn pause_shifts_due_time_and_does_not_emit_cues() {
        let mut cfg = settings();
        cfg.interval_ticks = 5;
        cfg.interval_variation_ticks = 0;
        let mut schedule = AudioSchedule::new(7, 100, cfg);
        let initial = schedule.start(100).unwrap();
        schedule.playback_started(100, 2, initial.resource_index);
        assert!(schedule.advance(104, true).is_empty());
        assert!(schedule.advance(109, true).is_empty());
        assert!(schedule.advance(113, false).is_empty());
        assert!(schedule.advance(115, false).is_empty());
        let due = schedule.advance(116, false);
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].tick, 116);
    }

    #[test]
    fn sequential_choice_and_disabled_random_position_are_supported() {
        let mut cfg = settings();
        cfg.random = false;
        cfg.random_position = false;
        cfg.looping = true;
        cfg.interval_ticks = 1;
        cfg.interval_variation_ticks = 0;
        let mut schedule = AudioSchedule::new(9, 0, cfg);
        let initial = schedule.start(0).unwrap();
        schedule.playback_started(0, 0, initial.resource_index);
        let mut cues = vec![initial];
        for tick in 1..5 {
            for cue in schedule.advance(tick, false) {
                schedule.playback_started(cue.tick, 0, cue.resource_index);
                cues.push(cue);
            }
        }
        assert_eq!(
            cues.iter()
                .map(|cue| cue.resource_index)
                .collect::<Vec<_>>(),
            [0, 1, 2, 0, 1]
        );
        assert!(cues.iter().all(|cue| cue.position_offset_mm.is_none()));
    }

    #[test]
    fn nonlooping_playlist_plays_remaining_clips_and_stops() {
        let mut cfg = settings();
        cfg.random = false;
        cfg.random_position = false;
        cfg.interval_ticks = 1;
        cfg.interval_variation_ticks = 0;
        let mut schedule = AudioSchedule::new(23, 0, cfg);
        let initial = schedule.start(0).unwrap();
        schedule.playback_started(0, 0, initial.resource_index);
        let mut indices = Vec::new();
        for tick in 1..10 {
            for cue in schedule.advance(tick, false) {
                indices.push(cue.resource_index);
                schedule.playback_started(cue.tick, 0, cue.resource_index);
            }
        }
        assert_eq!(indices, [1, 2]);
        assert!(schedule.advance(20, false).is_empty());
    }

    #[test]
    fn single_continuous_clip_uses_native_loop_without_scheduler_repeats() {
        let mut cfg = settings();
        cfg.resources.truncate(1);
        let mut schedule = AudioSchedule::new(29, 0, cfg);
        let initial = schedule.start(0).unwrap();
        schedule.playback_started(0, 5, initial.resource_index);
        assert!(schedule.advance(100, false).is_empty());
    }

    #[test]
    fn one_clip_looping_without_continuous_repeats_after_the_interval() {
        let mut cfg = settings();
        cfg.resources.truncate(1);
        cfg.continuous = false;
        cfg.looping = true;
        cfg.interval_ticks = 2;
        cfg.interval_variation_ticks = 0;
        let mut schedule = AudioSchedule::new(30, 0, cfg);
        let initial = schedule.start(0).unwrap();
        schedule.playback_started(0, 5, initial.resource_index);
        assert!(schedule.advance(6, false).is_empty());
        let repeated = schedule.advance(7, false).pop().unwrap();
        assert_eq!(repeated.resource_index, 0);
    }

    #[test]
    fn runtime_stop_clears_due_time_and_restart_keeps_rng_state() {
        let mut cfg = settings();
        cfg.random = false;
        cfg.interval_ticks = 2;
        cfg.interval_variation_ticks = 0;
        let mut schedule = AudioSchedule::new(31, 0, cfg.clone());
        let mut reference = AudioSchedule::new(31, 0, cfg);
        let initial = schedule.start(0).unwrap();
        let reference_initial = reference.start(0).unwrap();
        assert_eq!(initial, reference_initial);
        schedule.playback_started(0, 0, initial.resource_index);
        reference.playback_started(0, 0, reference_initial.resource_index);
        schedule.set_active(false);
        assert!(schedule.advance(10, false).is_empty());
        schedule.set_active(true);
        let restarted = schedule.start(10).unwrap();
        let reference_restart = reference.start(10).unwrap();
        assert_eq!(restarted, reference_restart);
        schedule.playback_started(10, 0, restarted.resource_index);
        reference.playback_started(10, 0, reference_restart.resource_index);
        let cue = schedule.advance(12, false).pop().unwrap();
        let reference_cue = reference.advance(12, false).pop().unwrap();
        assert_eq!(cue, reference_cue);
    }

    #[test]
    fn empty_resources_and_backwards_ticks_are_noops() {
        let mut cfg = settings();
        cfg.resources.clear();
        let mut schedule = AudioSchedule::new(3, 10, cfg);
        assert!(schedule.start(10).is_none());
        assert!(schedule.advance(20, false).is_empty());
        assert!(schedule.advance(19, false).is_empty());
    }

    #[test]
    fn active_gate_and_millisecond_conversion_match_core_ticks() {
        assert_eq!(milliseconds_to_ticks(0), 0);
        assert_eq!(milliseconds_to_ticks(1), 1);
        assert_eq!(milliseconds_to_ticks(16), 1);
        assert_eq!(milliseconds_to_ticks(17), 2);
        assert_eq!(milliseconds_to_ticks(1000), 60);

        let mut cfg = settings();
        cfg.active = false;
        let mut schedule = AudioSchedule::new(101, 0, cfg);
        assert!(schedule.start(0).is_none());
        assert!(schedule.advance(100, false).is_empty());
        schedule.set_active(true);
        let initial = schedule.start(100).unwrap();
        schedule.playback_started(100, 0, initial.resource_index);
        assert!(!schedule.advance(110, false).is_empty());
    }
}
