// SPDX-License-Identifier: GPL-3.0-or-later

//! The two ways a mouth follows a LIP (ADR-0034, amendment 8).
//!
//! [`LipStyle::Original`] is the original game's lip sync as far as it is known. [`LipStyle::Enhanced`]
//! plays the same file with three differences: each shape is shown where the head's artist keyed it, the
//! mouth follows the voice that is heard instead of the frame time, and it shuts in the pauses of a line.
//!
//! Nothing here plays or draws: a frontend decodes the voice and poses the head.

/// How many mouth shapes there are.
pub const SHAPES: usize = 16;
/// The shape with the lips pressed shut (m, p, b).
const SHUT: u8 = 11;
/// The artists' keys are at least this far apart, in seconds.
const KEY_STEP: f32 = 1.0 / 30.0;

/// A pause is at least this long, in seconds.
const SHORTEST: f32 = 0.25;
/// A pause is this much quieter than the loud parts of its line, as a ratio of amplitudes (30 dB).
const QUIET: f32 = 0.031_622_776;
/// The loudness is measured this often in a second.
const STEPS: usize = 100;
/// The mouth is shut this long after the voice stops, and until this long before it goes on.
const CLOSE: f32 = 0.04;
const OPEN: f32 = 0.14;
/// The keys of the games' files come 0.125 s before the middle of their sounds, and our own mouth 0.05 s before.
const EARLY: f32 = 0.075;

/// Farther than this from the voice, in seconds, the mouth jumps to it.
const JUMP: f32 = 0.15;
/// How much of its distance to the voice the mouth makes up in a second.
const CATCH_UP: f32 = 6.0;

/// A stretch of a voice, from and to, in seconds.
pub type Span = (f32, f32);

/// How a mouth follows its LIP.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LipStyle {
    /// As the original does.
    #[default]
    Original,
    /// At the artists' poses, on the clock of the voice, and shut in pauses.
    Enhanced,
}

impl LipStyle {
    /// The style of a setting's key. Anything unknown is the original's.
    #[must_use]
    pub fn from_key(key: &str) -> Self {
        if key == "enhanced" {
            Self::Enhanced
        } else {
            Self::Original
        }
    }

    /// Where in a `talk` clip of this length the pose of a shape is, in seconds.
    ///
    /// The original's rule is `length * (shape + 1) / 16`. The keys of the heads are at `length * shape / 15`,
    /// 1/30 s apart; a clip with fewer keys has the first ones and ends early.
    #[must_use]
    pub fn pose_time(self, shape: usize, length: f32) -> f32 {
        let shape = shape.min(SHAPES - 1) as f32;
        let time = match self {
            Self::Original => length * (shape + 1.0) / SHAPES as f32,
            Self::Enhanced => shape * (length / (SHAPES - 1) as f32).max(KEY_STEP),
        };
        time.min(length)
    }
}

/// The pauses between the words of a voice. `samples` are of one channel, `rate` a second. What is silent before
/// the first word and after the last is not among them.
#[must_use]
pub fn pauses(samples: impl IntoIterator<Item = f32>, rate: u32) -> Vec<Span> {
    let step = (rate as usize / STEPS).max(1);
    let seconds = step as f32 / rate.max(1) as f32;
    let (mut levels, mut sum, mut count) = (Vec::new(), 0.0_f32, 0);
    for sample in samples {
        sum += if sample.is_finite() {
            sample * sample
        } else {
            0.0
        };
        count += 1;
        if count == step {
            levels.push((sum / step as f32).sqrt());
            (sum, count) = (0.0, 0);
        }
    }
    let mut sorted = levels.clone();
    sorted.sort_by(f32::total_cmp);
    let Some(loud) = sorted.get(sorted.len() * 95 / 100) else {
        return Vec::new();
    };
    let limit = loud * QUIET;
    let mut found = Vec::new();
    let mut last_heard = None;
    for (at, level) in levels.iter().enumerate() {
        if *level <= limit {
            continue;
        }
        if let Some(last) = last_heard {
            let span = ((last + 1) as f32 * seconds, at as f32 * seconds);
            if span.1 - span.0 >= SHORTEST {
                found.push(span);
            }
        }
        last_heard = Some(at);
    }
    found
}

/// The keys of a LIP as far ahead of the voice as `speech` moves a mouth, and shut in these pauses. The first and the
/// last key stay, which a LIP needs. Keys that are not in the order of time are left as they are.
#[must_use]
pub fn shut_in_pauses(times: &[f32], shapes: &[u8], pauses: &[Span]) -> (Vec<f32>, Vec<u8>) {
    let (mut times, mut shapes) = (times.to_vec(), shapes.to_vec());
    if times.len() < 2 || times.len() != shapes.len() || !times.is_sorted() {
        return (times, shapes);
    }
    let last = times.len() - 1;
    let end = times[last];
    for time in &mut times[1..last] {
        *time = (*time + EARLY).min(end);
    }
    for (from, to) in pauses {
        let (shut, open) = (from + CLOSE, to - OPEN);
        let last = times.len() - 1;
        if !(times[0] < shut && shut < open && open < times[last]) {
            continue;
        }
        let first = times.partition_point(|time| time <= from).max(1);
        let after = times.partition_point(|time| *time < open).max(first);
        times.splice(first..after, [shut, open]);
        shapes.splice(first..after, [SHUT; 2]);
    }
    (times, shapes)
}

/// Where the mouth is after `delta` seconds when `heard` seconds of its voice have been heard. It goes on evenly
/// and nears the voice, never backwards, and waits until something is heard. Far from the voice, it jumps to it.
#[must_use]
pub fn follow(at: f32, delta: f32, heard: f32) -> f32 {
    if delta <= 0.0 || heard <= 0.0 {
        return at;
    }
    let next = at + delta;
    let off = heard - next;
    if off.abs() > JUMP {
        return heard;
    }
    (next + off * (delta * CATCH_UP).min(1.0)).max(at)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A voice of tones and silences, by their lengths in seconds. It begins with a tone.
    fn voice(lengths: &[f32], rate: u32) -> Vec<f32> {
        let mut samples = Vec::new();
        for (index, length) in lengths.iter().enumerate() {
            let volume = if index % 2 == 0 { 0.5 } else { 0.001 };
            let count = (length * rate as f32) as usize;
            samples.extend((0..count).map(|at| if at % 8 < 4 { volume } else { -volume }));
        }
        samples
    }

    fn near(a: f32, b: f32, within: f32) -> bool {
        (a - b).abs() <= within
    }

    #[test]
    fn the_original_reads_between_the_keys_and_enhanced_at_them() {
        for shape in 0..SHAPES {
            let original = LipStyle::Original.pose_time(shape, 0.5);
            assert!(near(original, 0.5 * (shape + 1) as f32 / 16.0, 1e-6));
            let enhanced = LipStyle::Enhanced.pose_time(shape, 0.5);
            assert!(near(enhanced, shape as f32 / 30.0, 1e-6));
        }
        assert_eq!(LipStyle::Original.pose_time(200, 0.5), 0.5);
        assert_eq!(LipStyle::Enhanced.pose_time(200, 0.5), 0.5);
    }

    #[test]
    fn a_clip_with_fifteen_keys_shows_its_last_for_the_last_shape() {
        let length = 14.0 / 30.0;
        assert!(near(
            LipStyle::Enhanced.pose_time(11, length),
            11.0 / 30.0,
            1e-6
        ));
        assert_eq!(LipStyle::Enhanced.pose_time(14, length), length);
        assert_eq!(LipStyle::Enhanced.pose_time(15, length), length);
        // The keys of a slower clip are farther apart.
        assert!(near(LipStyle::Enhanced.pose_time(3, 1.5), 0.3, 1e-6));
    }

    #[test]
    fn only_the_long_silences_inside_a_line_are_pauses() {
        for rate in [11_025, 22_050, 48_000] {
            let samples = voice(&[0.0, 0.5, 1.0, 0.1, 0.6, 0.4, 0.8, 0.9], rate);
            let found = pauses(samples, rate);
            assert_eq!(found.len(), 1, "{found:?}");
            assert!(near(found[0].0, 2.2, 0.03) && near(found[0].1, 2.6, 0.03));
        }
    }

    #[test]
    fn a_voice_without_sound_has_no_pauses() {
        assert!(pauses([], 48_000).is_empty());
        assert!(pauses([0.0; 48_000], 48_000).is_empty());
        assert!(pauses([f32::NAN; 48_000], 48_000).is_empty());
        assert!(pauses([0.5; 100], 0).is_empty());
    }

    #[test]
    fn the_mouth_is_shut_in_a_pause_and_opens_before_it_ends() {
        let times = [0.0, 0.9, 1.2, 1.5, 1.95, 3.0];
        let shapes = [2, 3, 2, 2, 4, 0];
        let (new_times, new_shapes) = shut_in_pauses(&times, &shapes, &[(1.0, 2.0)]);
        assert_eq!(new_shapes, [2, 3, 11, 11, 4, 0]);
        // The keys are 75 ms later than in the file, where the pause leaves them.
        let wanted = [0.0, 0.975, 1.04, 1.86, 2.025, 3.0];
        assert!(
            new_times.iter().zip(wanted).all(|(a, b)| near(*a, b, 1e-5)),
            "{new_times:?}"
        );
    }

    #[test]
    fn the_ends_of_a_track_stay_whatever_the_pauses() {
        let (times, shapes) = ([0.0, 1.0], [3, 5]);
        for pause in [
            (-1.0, 0.5),
            (0.8, 2.0),
            (0.2, 0.3),
            (f32::NAN, 1.0),
            (2.0, 3.0),
        ] {
            let (new_times, new_shapes) = shut_in_pauses(&times, &shapes, &[pause]);
            assert_eq!(
                (new_times[0], new_times.last()),
                (0.0, Some(&1.0)),
                "{pause:?}"
            );
            assert_eq!(
                (new_shapes[0], new_shapes.last()),
                (3, Some(&5)),
                "{pause:?}"
            );
            assert!(new_times.is_sorted());
        }
        let backwards = shut_in_pauses(&[0.0, 2.0, 1.0, 3.0], &[1, 2, 3, 4], &[(0.5, 2.5)]);
        assert_eq!(backwards.1, [1, 2, 3, 4]);
    }

    #[test]
    fn the_mouth_nears_the_voice_and_does_not_go_back() {
        let delta = 1.0 / 60.0;
        // The voice is heard 60 ms late, as behind a sound device.
        let (mut at, mut heard) = (0.0, -0.06);
        for _ in 0..120 {
            heard += delta;
            let next = follow(at, delta, heard);
            assert!(next >= at);
            at = next;
        }
        assert!(near(at, heard, 0.002), "{at} {heard}");
    }

    #[test]
    fn the_mouth_waits_for_the_voice_and_jumps_after_a_hitch() {
        assert_eq!(follow(0.0, 0.1, 0.0), 0.0);
        assert_eq!(follow(1.0, 0.0, 1.1), 1.0);
        assert_eq!(follow(1.0, 0.016, 2.0), 2.0);
        assert_eq!(follow(2.0, 0.016, 1.0), 1.0);
    }
}
