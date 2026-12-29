// SPDX-License-Identifier: GPL-3.0-or-later

//! When each sound of a line is said.
//!
//! Every sound is three states in a row and silence is one of the same kind; what a state sounds like is a mixture of
//! Gaussians over 39 numbers taken every 10 ms (mel-frequency cepstra and their first and second differences, levelled
//! over the line). A line is aligned by the best path through the states of its words (Viterbi), with an optional
//! silence before, between and after them. `tooling/lip-tracks/train.py` learned the model.

use super::fourier::Fourier;
use super::lexicon::{SOUNDS, Way};

/// Samples a second.
pub(crate) const RATE: usize = 16_000;
/// Seconds between two rows of numbers.
pub(crate) const FRAME: f32 = 0.01;
const WINDOW: usize = 400;
const HOP: usize = 160;
const SIZE: usize = 512;
const BANDS: usize = 26;
const KEPT: usize = 13;
/// How many numbers a frame has.
const NUMBERS: usize = 3 * KEPT;
/// Scores are never as low as this.
const NEVER: f32 = -1e9;

const MODEL: &[u8] = include_bytes!("../../data/speech-model.bin");

type Row = [f32; NUMBERS];

fn mel_filters() -> Vec<Vec<f32>> {
    let mel = |hertz: f64| 2595.0 * (1.0 + hertz / 700.0).log10();
    let (low, high) = (mel(60.0), mel(7600.0));
    let bin = |edge: usize| {
        let mel = low + (high - low) * edge as f64 / (BANDS + 1) as f64;
        ((SIZE + 1) as f64 * 700.0 * (10.0_f64.powf(mel / 2595.0) - 1.0) / RATE as f64) as usize
    };
    (0..BANDS)
        .map(|band| {
            let left = bin(band);
            let middle = bin(band + 1).max(left + 1);
            let right = bin(band + 2).max(middle + 1);
            let mut filter = vec![0.0; SIZE / 2 + 1];
            for (at, own) in filter.iter_mut().enumerate() {
                if (left..middle).contains(&at) {
                    *own = (at - left) as f32 / (middle - left) as f32;
                } else if (middle..right).contains(&at) {
                    *own = 1.0 - (at - middle) as f32 / (right - middle) as f32;
                }
            }
            filter
        })
        .collect()
}

/// The change from row to row, as the middle between the rows on both sides.
fn change(rows: &[[f32; KEPT]]) -> Vec<[f32; KEPT]> {
    let last = rows.len() - 1;
    (0..rows.len())
        .map(|at| {
            let (before, after) = (at.saturating_sub(1), (at + 1).min(last));
            let steps = (after - before).max(1) as f32;
            std::array::from_fn(|own| (rows[after][own] - rows[before][own]) / steps)
        })
        .collect()
}

/// The numbers of every 10 ms of a line. `samples` are at `RATE`, in the range of 16 bits.
fn features(samples: &[f32]) -> Vec<Row> {
    if samples.len() < WINDOW {
        return Vec::new();
    }
    let filters = mel_filters();
    let cosines: Vec<[f64; BANDS]> = (0..KEPT)
        .map(|kept| {
            std::array::from_fn(|band| {
                (std::f64::consts::PI / BANDS as f64 * (band as f64 + 0.5) * kept as f64).cos()
            })
        })
        .collect();
    let hamming: Vec<f32> = (0..WINDOW)
        .map(|at| 0.54 - 0.46 * (std::f32::consts::TAU * at as f32 / (WINDOW - 1) as f32).cos())
        .collect();
    let fourier = Fourier::new(SIZE);
    let mut power = Vec::new();
    let mut rows: Vec<[f32; KEPT]> = Vec::new();
    for start in (0..=samples.len() - WINDOW).step_by(HOP) {
        let lifted = (start..start + WINDOW).map(|at| {
            samples[at]
                - at.checked_sub(1)
                    .map_or(0.0, |before| 0.97 * samples[before])
        });
        fourier.power(
            lifted.zip(&hamming).map(|(sample, window)| sample * window),
            &mut power,
        );
        let loud: Vec<f64> = filters
            .iter()
            .map(|filter| {
                f64::from(
                    filter
                        .iter()
                        .zip(&power)
                        .map(|(share, own)| share * own)
                        .sum::<f32>()
                        + 1.0,
                )
                .ln()
            })
            .collect();
        rows.push(std::array::from_fn(|kept| {
            cosines[kept]
                .iter()
                .zip(&loud)
                .map(|(cos, own)| cos * own)
                .sum::<f64>() as f32
        }));
    }
    for own in 0..KEPT {
        let count = rows.len() as f64;
        let mean = rows.iter().map(|row| f64::from(row[own])).sum::<f64>() / count;
        let spread = (rows
            .iter()
            .map(|row| (f64::from(row[own]) - mean).powi(2))
            .sum::<f64>()
            / count)
            .sqrt()
            + 1e-3;
        for row in &mut rows {
            row[own] = ((f64::from(row[own]) - mean) / spread) as f32;
        }
    }
    let first = change(&rows);
    let second = change(&first);
    let all = rows.iter().zip(&first).zip(&second);
    all.map(|((row, first), second)| {
        std::array::from_fn(|at| match at / KEPT {
            0 => row[at],
            1 => 2.0 * first[at % KEPT],
            _ => 2.0 * second[at % KEPT],
        })
    })
    .collect()
}

/// What the states sound like.
#[derive(Debug)]
pub(crate) struct Model {
    mixtures: usize,
    /// Of every mixture of every state: its constant, then half the precision and the precision times the mean.
    constants: Vec<f32>,
    halves: Vec<Row>,
    slopes: Vec<Row>,
}

/// A line that was scored under every state of its words.
#[derive(Debug)]
struct Scores {
    /// The place of each state in a row, or none for a state that no word of the line has.
    place: Vec<Option<usize>>,
    width: usize,
    all: Vec<f32>,
}

impl Scores {
    fn at(&self, frame: usize, state: usize) -> f32 {
        self.place[state].map_or(NEVER, |place| self.all[frame * self.width + place])
    }
}

/// A sound of a line, with its times in seconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Aligned {
    pub(crate) sound: u8,
    pub(crate) is_weak: bool,
    pub(crate) start: f32,
    pub(crate) end: f32,
}

/// One step of the way through a line: a state, and the sound it belongs to. No sound for a silence.
#[derive(Debug, Clone, Copy)]
struct Step {
    state: usize,
    word: usize,
    sound: Option<usize>,
}

impl Model {
    /// The model that comes with Cotoroid.
    pub(crate) fn own() -> Option<Self> {
        Self::read(MODEL)
    }

    /// The count of mixtures, then for each of them its weight, its means and its variances, as little-endian numbers.
    fn read(bytes: &[u8]) -> Option<Self> {
        let (count, rest) = bytes.split_first_chunk::<4>()?;
        let mixtures = u32::from_le_bytes(*count) as usize;
        let wide = 1 + 2 * NUMBERS;
        if mixtures == 0
            || rest.len() != 3 * SOUNDS.len() * mixtures.checked_mul(wide)?.checked_mul(4)?
        {
            return None;
        }
        let mut model = Self {
            mixtures,
            constants: Vec::new(),
            halves: Vec::new(),
            slopes: Vec::new(),
        };
        for mixture in rest.chunks_exact(4 * wide) {
            let number = |at: usize| {
                f32::from_le_bytes([
                    mixture[4 * at],
                    mixture[4 * at + 1],
                    mixture[4 * at + 2],
                    mixture[4 * at + 3],
                ])
            };
            let precision: Row = std::array::from_fn(|own| 1.0 / number(1 + NUMBERS + own));
            let mean: Row = std::array::from_fn(|own| number(1 + own));
            let spread: f32 = (0..NUMBERS)
                .map(|own| mean[own] * mean[own] * precision[own] - precision[own].ln())
                .sum();
            model.constants.push(number(0).ln() - 0.5 * spread);
            model.halves.push(precision.map(|own| 0.5 * own));
            model
                .slopes
                .push(std::array::from_fn(|own| mean[own] * precision[own]));
        }
        Some(model)
    }

    fn score(&self, frame: &Row, state: usize) -> f32 {
        let own = state * self.mixtures..(state + 1) * self.mixtures;
        own.map(|at| {
            let (half, slope) = (&self.halves[at], &self.slopes[at]);
            // Eight sums side by side, which a processor does at once.
            let mut sums = [0.0_f32; 8];
            for start in (0..NUMBERS).step_by(8) {
                for lane in 0..(NUMBERS - start).min(8) {
                    let number = frame[start + lane];
                    sums[lane] += number * (slope[start + lane] - number * half[start + lane]);
                }
            }
            self.constants[at] + sums.iter().sum::<f32>()
        })
        .fold(NEVER, f32::max)
    }

    fn scores(&self, frames: &[Row], sounds: impl Iterator<Item = u8>) -> Scores {
        let mut place = vec![None; 3 * SOUNDS.len()];
        let mut states = vec![0];
        place[0] = Some(0);
        for state in
            sounds.flat_map(|sound| (0..3).map(move |third| 3 * usize::from(sound) + third))
        {
            if place[state].is_none() {
                place[state] = Some(states.len());
                states.push(state);
            }
        }
        let all = frames
            .iter()
            .flat_map(|frame| states.iter().map(|state| self.score(frame, *state)))
            .collect();
        Scores {
            place,
            width: states.len(),
            all,
        }
    }

    /// The step of every frame on the best way, and the score of the whole. Silences may be left out if `skips`.
    fn best_path(
        scores: &Scores,
        frames: std::ops::Range<usize>,
        steps: &[Step],
        skips: bool,
    ) -> Option<(Vec<usize>, f32)> {
        let count = steps.len();
        let may_skip = |step: usize| skips && steps[step].sound.is_none();
        let start = frames.start;
        let mut best = vec![NEVER; count];
        best[0] = scores.at(start, steps[0].state);
        if count > 1 && may_skip(0) {
            best[1] = scores.at(start, steps[1].state);
        }
        let mut came = vec![0_u8; frames.len() * count];
        for frame in frames.clone().skip(1) {
            let row = &mut came[(frame - start) * count..][..count];
            // From the last step on, so that what a step came from is still that of the frame before.
            for step in (0..count).rev() {
                let mut own = (best[step], 0);
                if step > 0 && best[step - 1] > own.0 {
                    own = (best[step - 1], 1);
                }
                if step > 1 && may_skip(step - 1) && best[step - 2] > own.0 {
                    own = (best[step - 2], 2);
                }
                best[step] = own.0 + scores.at(frame, steps[step].state);
                row[step] = own.1;
            }
        }
        let mut step = count - 1;
        if step > 0 && may_skip(step) && best[step - 1] > best[step] {
            step -= 1;
        }
        let total = best[step];
        if total <= NEVER / 2.0 {
            return None;
        }
        let mut path = vec![0; frames.len()];
        for (frame, own) in path.iter_mut().enumerate().rev() {
            *own = step;
            step -= usize::from(came[frame * count + step]);
        }
        Some((path, total))
    }

    fn align(
        scores: &Scores,
        frames: usize,
        words: &[&Way],
    ) -> Option<(Vec<Step>, Vec<usize>, f32)> {
        let silence = Step {
            state: 0,
            word: 0,
            sound: None,
        };
        let mut steps = vec![silence];
        for (word, way) in words.iter().enumerate() {
            for (at, said) in way.iter().enumerate() {
                steps.extend((0..3).map(|third| Step {
                    state: 3 * usize::from(said.sound) + third,
                    word,
                    sound: Some(at),
                }));
            }
            steps.push(silence);
        }
        let (path, total) = Self::best_path(scores, 0..frames, &steps, true)?;
        Some((steps, path, total))
    }

    /// When the sounds of a line are said. `ways` has the pronunciations of each word, and `samples` are at `RATE` in the
    /// range of 16 bits. `None` if the voice is too short for the words, or does not say them.
    pub(crate) fn sounds(&self, samples: &[f32], ways: &[Vec<Way>]) -> Option<Vec<Aligned>> {
        let (sounds, margin) = self.sounds_and_margin(samples, ways)?;
        (margin >= SAYS_IT).then_some(sounds)
    }

    /// The sounds, and how much better the voice fits them than it fits the same ones the other way round.
    pub(crate) fn sounds_and_margin(
        &self,
        samples: &[f32],
        ways: &[Vec<Way>],
    ) -> Option<(Vec<Aligned>, f32)> {
        let frames = features(samples);
        if ways.is_empty() || frames.len() < 4 {
            return None;
        }
        let scores = self.scores(
            &frames,
            ways.iter().flatten().flatten().map(|said| said.sound),
        );
        let first: Vec<&Way> = ways.iter().map(|own| &own[0]).collect();
        let (steps, path, _) = Self::align(&scores, frames.len(), &first)?;
        // For each word, the way that fits its stretch of the voice best.
        let chosen: Vec<&Way> = ways
            .iter()
            .enumerate()
            .map(|(word, own)| {
                let is_own =
                    |step: &usize| steps[*step].sound.is_some() && steps[*step].word == word;
                let (Some(from), Some(to)) =
                    (path.iter().position(is_own), path.iter().rposition(is_own))
                else {
                    return &own[0];
                };
                let stretch = from.saturating_sub(2)..(to + 3).min(frames.len());
                let mut best = (NEVER, &own[0]);
                for way in own
                    .iter()
                    .filter(|way| own.len() > 1 && 3 * way.len() <= stretch.len())
                {
                    let steps: Vec<Step> = (0..3 * way.len())
                        .map(|at| Step {
                            state: 3 * usize::from(way[at / 3].sound) + at % 3,
                            word,
                            sound: Some(at / 3),
                        })
                        .collect();
                    if let Some((_, score)) =
                        Self::best_path(&scores, stretch.clone(), &steps, false)
                        && score > best.0
                    {
                        best = (score, way);
                    }
                }
                best.1
            })
            .collect();
        let (steps, path, total) = Self::align(&scores, frames.len(), &chosen)?;
        let backwards: Vec<Way> = chosen
            .iter()
            .rev()
            .map(|way| way.iter().rev().copied().collect())
            .collect();
        let (_, _, other) =
            Self::align(&scores, frames.len(), &backwards.iter().collect::<Vec<_>>())?;
        let spoken = path
            .iter()
            .filter(|step| steps[**step].sound.is_some())
            .count()
            .max(1);

        let mut found: Vec<Aligned> = Vec::new();
        let mut before = None;
        for (frame, step) in path.iter().enumerate() {
            let own = &steps[*step];
            let first = own.sound.map_or(*step, |_| step - own.state % 3);
            let end = (frame + 1) as f32 * FRAME;
            if before == Some(first) {
                if let Some(last) = found.last_mut() {
                    last.end = end;
                }
            } else {
                let said = own.sound.map(|at| chosen[own.word][at]);
                found.push(Aligned {
                    sound: said.map_or(0, |said| said.sound),
                    is_weak: said.is_some_and(|said| said.is_weak),
                    start: frame as f32 * FRAME,
                    end,
                });
            }
            before = Some(first);
        }
        Some((found, (total - other) / spoken as f32))
    }
}

/// A voice that says its words fits them better than the same sounds the other way round by at least this much a frame.
/// Measured on both games: see ADR-0071.
const SAYS_IT: f32 = 1.0;
