// SPDX-License-Identifier: GPL-3.0-or-later

//! Lips that follow what a voice says (ADR-0071).
//!
//! A line's words come from its subtitle, their sounds from a [dictionary](lexicon), and the times of the sounds from
//! the [voice](acoustic). From them the jaw, the lips and the tongue each get [a curve of their own](movement), which
//! [a head](head) turns into its bones. The games' own LIP files have no part in it.
//!
//! Making a line takes some hundredths of a second, so a frontend does it on a thread of its own. Nothing here plays or
//! draws, and nothing decides how long a line is.
#![allow(clippy::disallowed_methods)] // Presentation only: ADR-0006.

mod acoustic;
mod fourier;
mod head;
mod lexicon;
pub mod mouths;
mod movement;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use acoustic::{Model, RATE};
use lexicon::Lexicon;
use movement::Movement;

use crate::lip_style::{self, Span};

pub use head::{BonePose, Head};

/// How early the mouth moves, in seconds. Its curves already start towards a sound before it is heard.
const LEAD: f32 = 0.05;
/// A line is at most this long, in seconds.
const LONGEST: usize = 120;

struct Tools {
    lexicon: Lexicon,
    model: Model,
}

/// The dictionary and the model, which are read at the first use.
fn tools() -> Option<&'static Tools> {
    static TOOLS: OnceLock<Option<Tools>> = OnceLock::new();
    TOOLS
        .get_or_init(|| {
            Some(Tools {
                lexicon: Lexicon::own().ok()?,
                model: Model::own()?,
            })
        })
        .as_ref()
}

/// How a mouth says a line.
#[derive(Debug, Clone, PartialEq)]
pub struct Speech(Movement);

/// How a line is said, and the heads that say it.
#[derive(Debug, Clone)]
pub struct Said {
    /// What the mouth does.
    pub speech: Speech,
    /// For each model that was asked about, its head if it has a mouth.
    pub heads: Vec<Option<Arc<Head>>>,
}

/// What is found in a voice.
#[derive(Debug, Clone, Default)]
pub struct Heard {
    /// `None` when the voice does not say the text, or no model has a mouth for it: then its LIP file is to be played.
    pub said: Option<Said>,
    /// The pauses between its words, only when there is nothing in `said`.
    pub pauses: Vec<Span>,
}

/// Listens to a voice: samples of one channel, `rate` a second. `text` is what it should say, and `models` are the
/// converted models of who speaks. This takes some hundredths of a second, so it belongs on a thread of its own.
#[must_use]
pub fn listen(text: Option<&str>, samples: &[f32], rate: u32, models: &[Option<PathBuf>]) -> Heard {
    let said = text.and_then(|text| {
        let heads: Vec<_> = models.iter().map(|file| head(file.as_deref()?)).collect();
        let speech = heads
            .iter()
            .any(Option::is_some)
            .then(|| Speech::new(text, samples, rate))??;
        Some(Said { speech, heads })
    });
    let pauses = if said.is_none() {
        lip_style::pauses(samples.iter().copied(), rate)
    } else {
        Vec::new()
    };
    Heard { said, pauses }
}

/// The voice at the rate of the model, in the range of 16 bits.
fn resampled(samples: &[f32], rate: u32) -> Vec<f32> {
    let step = f64::from(rate) / RATE as f64;
    let count = (samples.len() as f64 / step) as usize;
    (0..count.min(LONGEST * RATE))
        .map(|at| {
            let place = at as f64 * step;
            let before = place as usize;
            let share = place.fract() as f32;
            let sample = |at: usize| {
                samples
                    .get(at)
                    .or(samples.last())
                    .copied()
                    .filter(|own| own.is_finite())
                    .unwrap_or(0.0)
            };
            (sample(before) * (1.0 - share) + sample(before + 1) * share) * 32_767.0
        })
        .collect()
}

impl Speech {
    /// How a mouth says `subtitle` with this voice: samples of one channel from -1 to 1, `rate` a second.
    ///
    /// `None` if the voice does not say it, as with alien speech, or if there is nothing to say. The subtitle has to be
    /// English.
    #[must_use]
    pub fn new(subtitle: &str, samples: &[f32], rate: u32) -> Option<Self> {
        let tools = tools()?;
        let words = tools.lexicon.words(subtitle);
        if words.is_empty() || rate == 0 || samples.len() > LONGEST * rate as usize {
            return None;
        }
        let ways: Vec<_> = words.iter().map(|word| tools.lexicon.ways(word)).collect();
        let samples = resampled(samples, rate);
        let sounds = tools.model.sounds(&samples, &ways)?;
        Some(Self(Movement::of(&sounds, &samples)))
    }

    /// How much better the voice fits the words than the same sounds the other way round, for `tooling/lip-tracks`.
    #[doc(hidden)]
    #[must_use]
    pub fn margin(subtitle: &str, samples: &[f32], rate: u32) -> Option<f32> {
        let tools = tools()?;
        let ways: Vec<_> = tools
            .lexicon
            .words(subtitle)
            .iter()
            .map(|word| tools.lexicon.ways(word))
            .collect();
        tools
            .model
            .sounds_and_margin(&resampled(samples, rate), &ways)
            .map(|(_, margin)| margin)
    }

    /// The curves of the mouth, 60 places a second, for `tooling/lip-tracks`.
    #[doc(hidden)]
    #[must_use]
    pub fn rows(&self) -> Vec<[f32; 7]> {
        self.0.rows()
    }

    /// How long the voice is, in seconds.
    #[must_use]
    pub fn length(&self) -> f32 {
        self.0.length()
    }

    /// The bones of a head when so many seconds of the voice were heard.
    #[must_use]
    pub fn pose(&self, head: &Head, heard: f32) -> Vec<BonePose> {
        head.pose(self.0.at(heard + LEAD))
    }
}

/// Whether all of these heads were measured already, so that [`head`] need not read a file.
#[must_use]
pub fn are_measured(models: &[Option<PathBuf>]) -> bool {
    let heads = heads().lock().unwrap_or_else(PoisonError::into_inner);
    models.iter().flatten().all(|file| heads.contains_key(file))
}

type Heads = BTreeMap<PathBuf, Option<Arc<Head>>>;

fn heads() -> &'static Mutex<Heads> {
    static HEADS: OnceLock<Mutex<Heads>> = OnceLock::new();
    HEADS.get_or_init(Mutex::default)
}

/// The head of a converted model, or `None` if it has no mouth that can be moved. Every file is measured once.
#[must_use]
pub fn head(file: &Path) -> Option<Arc<Head>> {
    let heads = heads();
    if let Some(known) = heads
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(file)
    {
        return known.clone();
    }
    // Not under the lock: another line may ask for another head.
    let own = crate::game_files::read(file)
        .ok()
        .and_then(|bytes| Head::read(&bytes))
        .map(Arc::new);
    heads
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(file.to_owned(), own.clone());
    own
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dictionary_and_the_model_of_cotoroid_are_read() {
        assert!(tools().is_some());
    }

    #[test]
    fn a_voice_that_says_nothing_has_no_speech() {
        assert_eq!(Speech::new("", &[0.1; 16_000], 16_000), None);
        assert_eq!(Speech::new("Hello there.", &[], 44_100), None);
        assert_eq!(Speech::new("Hello there.", &[0.0; 500], 44_100), None);
        assert_eq!(Speech::new("Hello there.", &[0.0; 500], 0), None);
        // A steady tone fits no words better than any others.
        let tone: Vec<f32> = (0..48_000)
            .map(|at| (at as f32 * 0.05).sin() * 0.3)
            .collect();
        assert_eq!(Speech::new("Hello there, my friend.", &tone, 24_000), None);
        assert_eq!(
            Speech::new("Hello there.", &[f32::NAN; 24_000], 24_000),
            None
        );
    }

    #[test]
    fn a_voice_keeps_its_length_at_any_rate() {
        for rate in [16_000, 22_050, 48_000] {
            let own = resampled(&vec![0.5; rate as usize], rate);
            assert!(own.len().abs_diff(RATE) <= 1 && (own[100] - 16_383.5).abs() < 0.1);
        }
    }

    #[test]
    fn a_voice_without_words_is_only_searched_for_pauses() {
        let tone = |at: usize| {
            if (8_000..16_000).contains(&at) {
                0.0
            } else {
                (at as f32 * 0.05).sin() * 0.3
            }
        };
        let voice: Vec<f32> = (0..24_000).map(tone).collect();
        for text in [None, Some("Hello there.")] {
            let heard = listen(
                text,
                &voice,
                16_000,
                &[Some(PathBuf::from("no such file.glb")), None],
            );
            assert!(heard.said.is_none() && heard.pauses.len() == 1, "{text:?}");
        }
    }

    #[test]
    fn a_file_that_is_no_head_is_none() {
        assert!(head(Path::new("no such file.glb")).is_none());
    }
}
