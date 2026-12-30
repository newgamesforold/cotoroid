// SPDX-License-Identifier: GPL-3.0-or-later

//! From the times of a line's sounds to how the jaw, the lips and the tongue move, each by itself.
//!
//! No row of mouth poses: every part of the mouth has a curve of its own.
//!
//! 1. **Parts.** A sound asks only something of the parts that make it. T asks for the tongue, and leaves the lips to
//!    the vowels around it.
//! 2. **Priority.** What must be seen is a gate that nothing outweighs: lips shut for m p b, the lower lip under the
//!    teeth for f v, the teeth together for s sh. The rest is a mix of the sounds near by, weighted by how much each
//!    cares (after Cohen and Massaro, 1993).
//! 3. **Strength.** A vowel opens the mouth by how loud, long and stressed it is.
//! 4. **Overlap.** Each part has its own reach in time: the lips round early for "oo", and shut fast.
//!
//! Lengths are in mm on a face of usual size, times in seconds. `tooling/lip-tracks/movement.py` is the same in Python,
//! with each idea left out by turns.

use super::acoustic::{Aligned, RATE};
use super::fourier::Fourier;
use super::lexicon::SOUNDS;

/// Seconds between two places of the mouth.
const STEP: f32 = 1.0 / 60.0;
/// Gap of the teeth; how much more the lips are apart than the teeth; corners outward; lips forward; the tip of the
/// tongue up and forward.
const PARTS: usize = 6;
type Parts = [f32; PARTS];

const NEUTRAL: Parts = [2.5, 2.0, -1.0, 0.0, 0.0, -2.0];
const REST: Parts = [1.5, 0.0, 0.0, 0.0, 0.0, 0.0];
/// How long before and after a sound each part is drawn to it.
const BEFORE: Parts = [0.075, 0.075, 0.11, 0.15, 0.05, 0.05];
const AFTER: Parts = [0.075, 0.075, 0.08, 0.08, 0.05, 0.05];

/// The mouth comes to rest in a silence of at least this.
const PAUSE: f32 = 0.25;
/// The teeth are at most this far apart for s and sh.
const BITE: f32 = 1.0;

/// What a sound asks of each part, and how much it cares (0: not at all).
#[derive(Debug, Clone, Copy)]
struct Shape {
    asks: Parts,
    cares: Parts,
}

const fn vowel(asks: Parts) -> Shape {
    Shape {
        asks,
        cares: [1.0, 1.0, 1.0, 1.0, 0.5, 0.5],
    }
}

const AH: Shape = vowel([9.5, 2.5, -4.0, 0.0, -3.0, -4.0]);
const EH: Shape = vowel([6.0, 2.8, 0.5, 0.0, 0.0, -2.0]);
const EE: Shape = vowel([2.8, 3.0, 3.0, -1.0, -2.0, -5.0]);
const UH: Shape = Shape {
    asks: [4.0, 2.2, -1.5, 0.0, 0.0, -2.0],
    cares: [0.6, 0.6, 0.35, 0.35, 0.3, 0.3],
};
const OH: Shape = Shape {
    asks: [6.0, 1.5, -10.0, 4.0, -2.0, -6.0],
    cares: [1.0, 1.0, 1.5, 1.5, 0.5, 0.5],
};
const OO: Shape = Shape {
    asks: [3.0, 1.0, -12.0, 5.5, -2.0, -6.0],
    cares: [1.0, 1.2, 2.0, 2.0, 0.5, 0.5],
};
const PRESS: Shape = Shape {
    asks: [2.0, 0.0, 0.0, 0.0, 0.0, 0.0],
    cares: [0.9, 0.0, 0.0, 0.1, 0.0, 0.0],
};
const TUCK: Shape = Shape {
    asks: [3.0, 0.0, -1.0, 0.0, -2.0, -5.0],
    cares: [0.9, 0.0, 0.3, 0.3, 0.2, 0.2],
};
const TH: Shape = Shape {
    asks: [3.5, 2.0, 0.0, 0.0, 4.0, 9.0],
    cares: [0.6, 0.15, 0.05, 0.05, 3.0, 3.0],
};
const TONGUE: Shape = Shape {
    asks: [3.0, 2.0, 0.0, 0.0, 5.0, -1.0],
    cares: [0.3, 0.08, 0.0, 0.0, 3.0, 3.0],
};
const TEETH: Shape = Shape {
    asks: [0.7, 3.5, 0.5, 0.0, -2.0, -7.0],
    cares: [1.0, 0.3, 0.15, 0.1, 2.0, 2.0],
};
const PUSH: Shape = Shape {
    asks: [1.2, 5.0, -8.0, 5.0, -2.0, -7.0],
    cares: [1.0, 0.6, 1.3, 1.6, 2.0, 2.0],
};
const R: Shape = Shape {
    asks: [3.0, 1.8, -5.0, 2.5, 3.0, -4.0],
    cares: [0.4, 0.3, 0.6, 0.7, 2.0, 2.0],
};
const W: Shape = Shape {
    asks: [2.8, 0.2, -12.0, 6.0, 0.0, -4.0],
    cares: [0.8, 2.0, 2.5, 2.5, 0.5, 0.5],
};
const BACK: Shape = Shape {
    asks: [3.5, 2.2, 0.0, 0.0, 0.0, -6.0],
    cares: [0.15, 0.04, 0.0, 0.0, 1.0, 1.0],
};

/// How a sound is made.
#[derive(Debug, Clone, Copy)]
enum Kind {
    Vowel(Shape),
    Glide(Shape, Shape),
    /// The lips shut.
    Press,
    /// The lower lip goes under the upper teeth.
    Tuck,
    /// The teeth nearly meet.
    Bite(Shape),
    Other(Shape),
    /// Silence, and a breath.
    Nothing,
}

fn kind(sound: u8) -> Kind {
    match SOUNDS[usize::from(sound)] {
        "AA" => Kind::Vowel(AH),
        "AE" | "EH" => Kind::Vowel(EH),
        "IY" => Kind::Vowel(EE),
        "IH" | "AH" => Kind::Vowel(UH),
        "AO" => Kind::Vowel(OH),
        "UW" | "UH" => Kind::Vowel(OO),
        "AY" => Kind::Glide(AH, EE),
        "AW" => Kind::Glide(AH, OO),
        "OW" => Kind::Glide(OH, OO),
        "EY" => Kind::Glide(EH, EE),
        "OY" => Kind::Glide(OH, EE),
        "P" | "B" | "M" => Kind::Press,
        "F" | "V" => Kind::Tuck,
        "TH" | "DH" => Kind::Other(TH),
        "T" | "D" | "N" | "L" => Kind::Other(TONGUE),
        "S" | "Z" => Kind::Bite(TEETH),
        "SH" | "ZH" | "CH" | "JH" => Kind::Bite(PUSH),
        "R" | "ER" => Kind::Other(R),
        "W" => Kind::Other(W),
        "K" | "G" | "NG" | "Y" => Kind::Other(BACK),
        _ => Kind::Nothing,
    }
}

/// A sound of a line. `strength` counts for vowels, and `shut` is when the lips really were, if it could be heard.
#[derive(Debug, Clone, Copy)]
struct Sound {
    sound: u8,
    start: f32,
    end: f32,
    strength: f32,
    shut: Option<(f32, f32)>,
}

/// The mouth at one moment. Lengths are in mm on a face of usual size.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Mouth {
    pub(crate) teeth: f32,
    /// The height of the opening between the lips. Below 0 they are pressed together.
    pub(crate) opening: f32,
    /// Each corner outward.
    pub(crate) wide: f32,
    /// The lips forward.
    pub(crate) out: f32,
    /// The tip of the tongue up and forward.
    pub(crate) tongue: [f32; 2],
    /// How much the lower lip is under the upper teeth, from 0 to 1.
    pub(crate) tuck: f32,
}

impl Mouth {
    fn mixed(self, other: Self, share: f32) -> Self {
        let mix = |a: f32, b: f32| a + (b - a) * share;
        Self {
            teeth: mix(self.teeth, other.teeth),
            opening: mix(self.opening, other.opening),
            wide: mix(self.wide, other.wide),
            out: mix(self.out, other.out),
            tongue: [
                mix(self.tongue[0], other.tongue[0]),
                mix(self.tongue[1], other.tongue[1]),
            ],
            tuck: mix(self.tuck, other.tuck),
        }
    }
}

/// How the mouth moves over a line.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Movement {
    mouths: Vec<Mouth>,
}

/// 1 from start to end, with a smooth way there and back.
fn gate(time: f32, (start, end): (f32, f32), rise: f32, fall: f32) -> f32 {
    let way = ((time - start) / rise).min((end - time) / fall) + 1.0;
    let way = way.clamp(0.0, 1.0);
    way * way * (3.0 - 2.0 * way)
}

/// How far a vowel opens the mouth: 1 is a usual one. `louder` is how much louder than usual it is, in dB.
fn strength(louder: f32, held: f32, is_weak: bool) -> f32 {
    let loud = (1.0 + 0.05 * louder).clamp(0.6, 1.35);
    let long = (held.max(0.0) / 0.09).powf(0.35).clamp(0.75, 1.15);
    (loud * long * if is_weak { 0.9 } else { 1.15 }).clamp(0.45, 1.35)
}

/// Where nobody speaks: before the line, after it, and in its long pauses.
fn rests(sounds: &[Sound], length: f32) -> Vec<(f32, f32)> {
    let mut spoken = sounds.iter().filter(|own| own.sound != 0);
    let (before, after) = (-9.0, length + 9.0);
    let Some(first) = spoken.next() else {
        return vec![(before, after)];
    };
    let last = spoken.next_back().unwrap_or(first);
    let inner = sounds
        .iter()
        .filter(|own| own.sound == 0 && own.start > first.start && own.end < last.end);
    let mut found = vec![(before, first.start), (last.end, after)];
    found.extend(
        inner
            .filter(|own| own.end - own.start >= PAUSE)
            .map(|own| (own.start, own.end)),
    );
    found
}

/// Something that draws the mouth to a shape, fully there from start to end.
struct Pull {
    shape: Shape,
    start: f32,
    end: f32,
}

fn pulls(own: &Sound) -> Vec<Pull> {
    let held = own.end - own.start;
    let pull = |shape: Shape, from: f32, to: f32| Pull {
        shape,
        start: own.start + from * held,
        end: own.start + to * held,
    };
    let strong = |shape: Shape| Shape {
        asks: std::array::from_fn(|part| {
            NEUTRAL[part] + (shape.asks[part] - NEUTRAL[part]) * own.strength
        }),
        ..shape
    };
    match kind(own.sound) {
        Kind::Vowel(shape) => vec![pull(strong(shape), 0.25, 0.75)],
        Kind::Glide(first, second) => vec![
            pull(strong(first), 0.15, 0.45),
            pull(strong(second), 0.8, 0.95),
        ],
        Kind::Press => vec![pull(PRESS, 0.2, 0.8)],
        Kind::Tuck => vec![pull(TUCK, 0.2, 0.8)],
        Kind::Bite(shape) | Kind::Other(shape) => vec![pull(shape, 0.2, 0.8)],
        Kind::Nothing => Vec::new(),
    }
}

fn movement(sounds: &[Sound], length: f32) -> Movement {
    let rests = rests(sounds, length);
    let mut pulls: Vec<Pull> = sounds.iter().flat_map(pulls).collect();
    pulls.extend(rests.iter().map(|(start, end)| {
        let start = start + 0.08;
        Pull {
            shape: Shape {
                asks: REST,
                cares: [1.0; PARTS],
            },
            start,
            end: (end - 0.16).max(start),
        }
    }));
    let count = (length / STEP).ceil().max(0.0) as usize + 1;
    let mouths = (0..count).map(|at| {
        let time = at as f32 * STEP;
        let (mut total, mut weight) = (NEUTRAL.map(|own| own * 1e-9), [1e-9; PARTS]);
        for pull in &pulls {
            let (before, after) = ((pull.start - time).max(0.0), (time - pull.end).max(0.0));
            if before.max(after) > 0.6 {
                continue;
            }
            for part in 0..PARTS {
                let far = before / BEFORE[part] + after / AFTER[part];
                let own = pull.shape.cares[part] * (-far * far).exp();
                total[part] += own * pull.shape.asks[part];
                weight[part] += own;
            }
        }
        let parts: Parts = std::array::from_fn(|part| total[part] / weight[part]);

        let resting = rests
            .iter()
            .map(|(start, end)| gate(time, (start + 0.14, end - 0.12), 0.16, 0.10));
        let mut shut = resting.fold(0.0, f32::max);
        let (mut tuck, mut bite) = (0.0_f32, 0.0_f32);
        for own in sounds
            .iter()
            .filter(|own| own.start < time + 0.4 && own.end > time - 0.4)
        {
            match kind(own.sound) {
                Kind::Press => {
                    // The end of a p or b is its burst, with the lips apart again.
                    let share = if SOUNDS[usize::from(own.sound)] == "M" {
                        1.0
                    } else {
                        0.6
                    };
                    let until = (own.start + share * (own.end - own.start)).max(own.start + 0.035);
                    shut = shut.max(gate(
                        time,
                        own.shut.unwrap_or((own.start, until)),
                        0.07,
                        0.055,
                    ));
                }
                Kind::Tuck => {
                    tuck = tuck.max(gate(
                        time,
                        (own.start, own.end.max(own.start + 0.04)),
                        0.07,
                        0.06,
                    ))
                }
                Kind::Bite(_) => bite = bite.max(gate(time, (own.start, own.end), 0.075, 0.07)),
                _ => {}
            }
        }
        let [teeth, part, wide, out, up, forward] = parts;
        let teeth = teeth.min(BITE) * bite + teeth * (1.0 - bite);
        let free = (teeth + part).max(0.5) * (1.0 - tuck) + 1.5 * tuck;
        Mouth {
            teeth,
            opening: free * (1.0 - shut) - shut,
            wide,
            out,
            tongue: [up, forward],
            tuck,
        }
    });
    Movement {
        mouths: mouths.collect(),
    }
}

impl Movement {
    /// How the mouth moves for a voice whose sounds are known. `samples` are at `RATE`, in the range of 16 bits.
    pub(crate) fn of(sounds: &[Aligned], samples: &[f32]) -> Self {
        let level = |start: f32, end: f32| {
            let first = (start * 100.0) as usize;
            let mut levels: Vec<f32> = (first..((end * 100.0) as usize).max(first + 1))
                .filter_map(|at| samples.get(at * RATE / 100..))
                .map(|rest| &rest[..rest.len().min(400)])
                .filter(|own| !own.is_empty())
                .map(|own| {
                    20.0 * ((own.iter().map(|sample| sample * sample).sum::<f32>()
                        / own.len() as f32)
                        .sqrt()
                        + 30.0)
                        .log10()
                })
                .collect();
            levels.sort_by(f32::total_cmp);
            levels.get(levels.len() * 4 / 5).copied()
        };
        let is_vowel = |own: &Aligned| {
            matches!(kind(own.sound), Kind::Vowel(_) | Kind::Glide(..))
                || SOUNDS[usize::from(own.sound)] == "ER"
        };
        let levels: Vec<Option<f32>> = sounds
            .iter()
            .map(|own| is_vowel(own).then(|| level(own.start, own.end))?)
            .collect();
        let mut sorted: Vec<f32> = levels.iter().copied().flatten().collect();
        sorted.sort_by(f32::total_cmp);
        let usual = sorted.get(sorted.len() / 2).copied().unwrap_or(0.0);
        let ear = Ear::new();
        let heard: Vec<Sound> = sounds
            .iter()
            .zip(levels)
            .map(|(own, level)| Sound {
                sound: own.sound,
                start: own.start,
                end: own.end,
                strength: level.map_or(1.0, |level| {
                    strength(level - usual, own.end - own.start, own.is_weak)
                }),
                shut: if matches!(SOUNDS[usize::from(own.sound)], "P" | "B") {
                    ear.closure(samples, own.start, own.end)
                } else {
                    None
                },
            })
            .collect();
        movement(&heard, samples.len() as f32 / RATE as f32)
    }

    pub(crate) fn from_rows(rows: &[[f32; 7]]) -> Self {
        let mouth = |&[teeth, opening, wide, out, up, forward, tuck]: &[f32; 7]| Mouth {
            teeth,
            opening,
            wide,
            out,
            tongue: [up, forward],
            tuck,
        };
        Self {
            mouths: rows.iter().map(mouth).collect(),
        }
    }

    pub(crate) fn rows(&self) -> Vec<[f32; 7]> {
        let row = |own: &Mouth| {
            let [up, forward] = own.tongue;
            [
                own.teeth,
                own.opening,
                own.wide,
                own.out,
                up,
                forward,
                own.tuck,
            ]
        };
        self.mouths.iter().map(row).collect()
    }

    /// How long the line is, in seconds.
    pub(crate) fn length(&self) -> f32 {
        self.mouths.len().saturating_sub(1) as f32 * STEP
    }

    /// The mouth at a time of the line. It is shut before the line and after it.
    pub(crate) fn at(&self, time: f32) -> Mouth {
        let Some(last) = self.mouths.len().checked_sub(1) else {
            return Mouth {
                opening: -1.0,
                ..Mouth::default()
            };
        };
        let at = (time.max(0.0) / STEP).min(last as f32);
        let before = at as usize;
        self.mouths[before].mixed(self.mouths[(before + 1).min(last)], at.fract())
    }
}

/// Hears when lips touch and part: the voice falls silent above 1.2 kHz when they touch and bursts when they part.
struct Ear {
    fourier: Fourier,
    window: Vec<f32>,
}

impl Ear {
    const HOP: usize = 40;
    const WINDOW: usize = 160;
    const SIDE: usize = 8;

    fn new() -> Self {
        let turn = std::f32::consts::TAU / (Self::WINDOW - 1) as f32;
        let window = (0..Self::WINDOW)
            .map(|at| 0.5 - 0.5 * (turn * at as f32).cos())
            .collect();
        Self {
            fourier: Fourier::new(256),
            window,
        }
    }

    /// When the lips touch and part around a p or b said about from `start` to `end`.
    fn closure(&self, samples: &[f32], start: f32, end: f32) -> Option<(f32, f32)> {
        let rate = RATE as f32;
        let first = ((start - 0.25) * rate).max(0.0) as usize;
        let own = samples.get(first..(((end + 0.15) * rate) as usize).min(samples.len()))?;
        let mut power = Vec::new();
        let mut loud: Vec<f32> = Vec::new();
        for at in (0..own.len().saturating_sub(Self::WINDOW)).step_by(Self::HOP) {
            self.fourier.power(
                own[at..]
                    .iter()
                    .zip(&self.window)
                    .map(|(sample, window)| sample * window),
                &mut power,
            );
            // From 1250 Hz on.
            loud.push(10.0 * (power[20..].iter().sum::<f32>() + 1e3).log10());
        }
        if loud.len() < 40 {
            return None;
        }
        let time = |at: usize| (first + at * Self::HOP + Self::WINDOW / 2) as f32 / rate;
        let side = Self::SIDE;
        let rise = |at: usize| {
            if at < side || at + side >= loud.len() {
                return 0.0;
            }
            let sum = |own: &[f32]| own.iter().sum::<f32>();
            (sum(&loud[at..at + side]) - sum(&loud[at - side..at])) / side as f32
        };
        let between =
            |from: f32, to: f32| (0..loud.len()).filter(move |at| (from..to).contains(&time(*at)));
        let part =
            between(start - 0.03, end + 0.05).max_by(|a, b| rise(*a).total_cmp(&rise(*b)))?;
        let touch = between(time(part) - 0.16, time(part) - 0.025)
            .min_by(|a, b| rise(*a).total_cmp(&rise(*b)))?;
        (rise(part) > 8.0 && rise(touch) < -6.0).then(|| (time(touch), time(part)))
    }
}

#[cfg(test)]
mod tests {
    use super::super::lexicon::sound;
    use super::*;

    /// Made-up sounds of the same length, after half a second of silence and before another.
    fn say(names: &[&str], held: f32, strength: f32) -> Movement {
        let own = |name: &str, start: f32, end: f32| Sound {
            sound: sound(name),
            start,
            end,
            strength,
            shut: None,
        };
        let end = 0.5 + held * names.len() as f32;
        let mut sounds = vec![own("sil", 0.0, 0.5)];
        sounds.extend(
            names
                .iter()
                .enumerate()
                .map(|(at, name)| own(name, 0.5 + held * at as f32, 0.5 + held * (at + 1) as f32)),
        );
        sounds.push(own("sil", end, end + 0.5));
        movement(&sounds, end + 0.5)
    }

    #[test]
    fn every_sound_but_silence_and_breath_moves_the_mouth() {
        for (at, name) in SOUNDS.iter().enumerate() {
            let is_nothing = matches!(kind(at as u8), Kind::Nothing);
            assert_eq!(is_nothing, matches!(*name, "sil" | "HH"), "{name}");
        }
    }

    #[test]
    fn lips_stay_round_through_a_sound_of_the_tongue() {
        assert!(say(&["UW", "T", "UW"], 0.1, 1.0).at(0.65).out > 4.5);
    }

    #[test]
    fn lips_shut_for_m_p_b_however_short_or_loud() {
        for name in ["M", "P", "B"] {
            for held in [0.03, 0.06, 0.12] {
                let line = say(&["AA", name, "AA"], held, 1.35);
                let least = (0..=10)
                    .map(|at| line.at(0.5 + held * (1.0 + at as f32 / 10.0)).opening)
                    .fold(9.0, f32::min);
                assert!(least < 0.0, "{name} of {held} s: {least}");
            }
        }
    }

    #[test]
    fn a_closure_that_was_heard_is_when_the_lips_are_shut() {
        let own = |name, start, end, shut| Sound {
            sound: sound(name),
            start,
            end,
            strength: 1.0,
            shut,
        };
        let line = movement(
            &[
                own("AA", 0.0, 0.3, None),
                own("B", 0.3, 0.4, Some((0.35, 0.42))),
                own("AA", 0.4, 0.8, None),
            ],
            0.8,
        );
        assert!(
            [0.35, 0.4, 0.417]
                .iter()
                .all(|time| line.at(*time).opening < -0.85)
        );
        assert!(line.at(0.6).opening > 5.0);
    }

    #[test]
    fn teeth_nearly_meet_for_s_between_open_vowels() {
        assert!(say(&["AA", "S", "AA"], 0.1, 1.0).at(0.65).teeth <= 1.01);
    }

    #[test]
    fn a_loud_long_vowel_opens_wider_than_a_quiet_short_one() {
        let opening = |strength| say(&["T", "AA", "T"], 0.1, strength).at(0.65).opening;
        assert!(opening(1.3) > 1.4 * opening(0.5));
        assert!(strength(6.0, 0.15, false) > 1.2 * strength(-6.0, 0.05, true));
    }

    #[test]
    fn lips_round_earlier_than_they_shut() {
        assert!(say(&["AA", "UW"], 0.2, 1.0).at(0.65).out > 0.5);
        assert!(say(&["AA", "M"], 0.2, 1.0).at(0.6).opening > 5.0);
    }

    #[test]
    fn the_mouth_is_shut_before_a_line_after_it_and_in_its_pauses() {
        let line = say(&["AA", "T", "AA"], 0.1, 1.0);
        for time in [-1.0, 0.0, line.length(), 99.0] {
            assert!(line.at(time).opening < -0.9, "at {time}");
        }
        assert!((line.length() - 1.3).abs() < STEP + 1e-4);
        let nothing = movement(&[], 1.0);
        assert!(nothing.at(0.5).opening < -0.9);
    }

    #[test]
    fn a_burst_after_a_silence_is_heard_as_a_closure() {
        // Noise, 60 ms of nothing, and noise again.
        let mut seed = 7_u32;
        let samples: Vec<f32> = (0..RATE)
            .map(|at| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let is_shut = (8000..8960).contains(&at);
                if is_shut {
                    0.0
                } else {
                    (seed >> 16) as f32 / 16.0 - 2048.0
                }
            })
            .collect();
        let (touch, part) = Ear::new().closure(&samples, 0.5, 0.58).expect("a closure");
        assert!(
            (touch - 0.5).abs() < 0.01 && (part - 0.56).abs() < 0.01,
            "{touch} {part}"
        );
        assert!(Ear::new().closure(&samples[..100], 0.5, 0.58).is_none());
    }
}
