// SPDX-License-Identifier: GPL-3.0-or-later

//! Dice over an injected, deterministic source.
//!
//! * [`DiceSpec`] is `NdM+K` (parse with [`str::parse`], print with
//!   [`std::fmt::Display`]).
//! * [`Dice`] is the one thing rules code asks for randomness through.
//! * [`SeededDice`] is the production source: `ChaCha8` seeded from a `u64`,
//!   uniform by rejection sampling (no modulo bias), identical for the same
//!   seed on every run.
//! * [`RecordingDice`] wraps a source and logs every die; [`RecordedDice`]
//!   replays such a log (or a bare list of values) and fails loudly when the
//!   requested die does not match, so a replay cannot silently diverge.
//!
//! There is no wall clock and no unseeded generator anywhere in this module.

use std::collections::VecDeque;
use std::fmt;
use std::str::FromStr;

use rand_chacha::ChaCha8Rng;
use rand_chacha::rand_core::{RngCore, SeedableRng};

/// Most dice one roll may ask for.
pub const MAX_DICE: u32 = 1024;
/// Largest die.
pub const MAX_SIDES: u32 = 1_000_000;

/// Why a roll or a spec was rejected.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum DiceError {
    /// The text is not `NdM`, `dM`, `NdM+K` or `NdM-K`.
    #[error("`{0}` is not a dice expression (expected NdM, NdM+K or NdM-K)")]
    InvalidSpec(String),
    /// A die with no sides.
    #[error("a die must have at least one side")]
    ZeroSides,
    /// A die larger than [`MAX_SIDES`].
    #[error("a die of {0} sides is larger than the limit of {MAX_SIDES}")]
    TooManySides(u32),
    /// More dice than [`MAX_DICE`].
    #[error("{0} dice is more than the limit of {MAX_DICE}")]
    TooManyDice(u32),
    /// A recorded source ran out.
    #[error("the recorded rolls are exhausted (a d{sides} was requested)")]
    Exhausted {
        /// The die that was requested.
        sides: u32,
    },
    /// A recorded value is not a face of the requested die.
    #[error("recorded roll {value} is not a face of a d{sides}")]
    OutOfRange {
        /// The recorded value.
        value: u32,
        /// The die that was requested.
        sides: u32,
    },
    /// A recorded die differs from the one requested.
    #[error("recorded a d{recorded} but a d{requested} was requested")]
    SidesMismatch {
        /// The die in the log.
        recorded: u32,
        /// The die that was requested.
        requested: u32,
    },
}

/// `count` dice of `sides` sides plus `bonus`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize)]
pub struct DiceSpec {
    /// Number of dice (0 is allowed and rolls nothing).
    pub count: u32,
    /// Sides per die.
    pub sides: u32,
    /// Added to the sum.
    pub bonus: i32,
}

impl DiceSpec {
    /// A validated spec.
    ///
    /// # Errors
    ///
    /// [`DiceError::ZeroSides`], [`DiceError::TooManySides`],
    /// [`DiceError::TooManyDice`].
    pub fn new(count: u32, sides: u32, bonus: i32) -> Result<Self, DiceError> {
        let spec = Self {
            count,
            sides,
            bonus,
        };
        spec.validate()?;
        Ok(spec)
    }

    /// Checks the limits.
    ///
    /// # Errors
    ///
    /// As [`DiceSpec::new`].
    pub fn validate(&self) -> Result<(), DiceError> {
        if self.sides == 0 {
            Err(DiceError::ZeroSides)
        } else if self.sides > MAX_SIDES {
            Err(DiceError::TooManySides(self.sides))
        } else if self.count > MAX_DICE {
            Err(DiceError::TooManyDice(self.count))
        } else {
            Ok(())
        }
    }

    /// The smallest possible total (`count + bonus`).
    #[must_use]
    pub fn min(&self) -> i64 {
        i64::from(self.count) + i64::from(self.bonus)
    }

    /// The largest possible total (`count * sides + bonus`).
    #[must_use]
    pub fn max(&self) -> i64 {
        i64::from(self.count) * i64::from(self.sides) + i64::from(self.bonus)
    }
}

impl fmt::Display for DiceSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}d{}", self.count, self.sides)?;
        match self.bonus {
            0 => Ok(()),
            b if b > 0 => write!(f, "+{b}"),
            b => write!(f, "{b}"),
        }
    }
}

impl FromStr for DiceSpec {
    type Err = DiceError;

    fn from_str(text: &str) -> Result<Self, DiceError> {
        let invalid = || DiceError::InvalidSpec(text.to_owned());
        let compact: String = text.chars().filter(|c| !c.is_whitespace()).collect();
        let lower = compact.to_ascii_lowercase();
        let (count_text, rest) = lower.split_once('d').ok_or_else(invalid)?;
        let count = if count_text.is_empty() {
            1
        } else {
            count_text.parse::<u32>().map_err(|_| invalid())?
        };
        let (sides_text, bonus) = match rest.find(['+', '-']) {
            None => (rest, 0),
            Some(at) => {
                let (s, b) = rest.split_at(at);
                let magnitude = b[1..].parse::<i32>().map_err(|_| invalid())?;
                if b[1..].starts_with(['+', '-']) {
                    return Err(invalid());
                }
                (
                    s,
                    if b.starts_with('-') {
                        -magnitude
                    } else {
                        magnitude
                    },
                )
            }
        };
        if sides_text.is_empty() || !sides_text.bytes().all(|b| b.is_ascii_digit()) {
            return Err(invalid());
        }
        let sides = sides_text.parse::<u32>().map_err(|_| invalid())?;
        Self::new(count, sides, bonus)
    }
}

/// The result of rolling a [`DiceSpec`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Roll {
    /// Each die, in the order rolled.
    pub dice: Vec<u32>,
    /// The spec's bonus.
    pub bonus: i32,
    /// Sum of the dice plus the bonus.
    pub total: i64,
}

/// A source of die rolls.
pub trait Dice {
    /// Rolls one die with `sides` faces; the result is in `1..=sides`.
    ///
    /// # Errors
    ///
    /// [`DiceError::ZeroSides`] for a die with no faces; a recorded source
    /// also fails when its log is exhausted or does not match.
    fn roll_die(&mut self, sides: u32) -> Result<u32, DiceError>;

    /// Rolls a spec: its dice in order, then adds the bonus.
    ///
    /// # Errors
    ///
    /// As [`DiceSpec::validate`] and [`Dice::roll_die`].
    fn roll(&mut self, spec: &DiceSpec) -> Result<Roll, DiceError> {
        spec.validate()?;
        let mut dice = Vec::with_capacity(spec.count as usize);
        let mut total = i64::from(spec.bonus);
        for _ in 0..spec.count {
            let value = self.roll_die(spec.sides)?;
            total += i64::from(value);
            dice.push(value);
        }
        Ok(Roll {
            dice,
            bonus: spec.bonus,
            total,
        })
    }
}

/// The seeded production source.
#[derive(Debug, Clone)]
pub struct SeededDice {
    rng: ChaCha8Rng,
}

impl SeededDice {
    /// A source whose whole sequence is determined by `seed`.
    #[must_use]
    pub fn from_seed(seed: u64) -> Self {
        Self {
            rng: ChaCha8Rng::seed_from_u64(seed),
        }
    }

    /// A source on stream `stream` of the generator seeded with `seed`.
    /// Streams of one seed are independent sequences, so a world can keep
    /// its combat dice apart from its other draws (stream 0 is
    /// [`SeededDice::from_seed`]'s).
    #[must_use]
    pub fn from_seed_stream(seed: u64, stream: u64) -> Self {
        let mut rng = ChaCha8Rng::seed_from_u64(seed);
        rng.set_stream(stream);
        Self { rng }
    }

    /// The number of 32-bit words this source has drawn on its stream (the
    /// position a save stores to resume it).
    #[must_use]
    pub fn word_position(&self) -> u128 {
        self.rng.get_word_pos()
    }

    /// The generator, at its current position (a Cotoroid save stores its
    /// seed, stream and word position; ADR-0031).
    #[must_use]
    pub fn generator(&self) -> &ChaCha8Rng {
        &self.rng
    }

    /// A source continuing `rng` from its position (restoring a save).
    #[must_use]
    pub fn from_generator(rng: ChaCha8Rng) -> Self {
        Self { rng }
    }
}

impl Dice for SeededDice {
    fn roll_die(&mut self, sides: u32) -> Result<u32, DiceError> {
        if sides == 0 {
            return Err(DiceError::ZeroSides);
        }
        // Rejection sampling: accept only draws below the largest multiple of
        // `sides` that fits in 32 bits, so every face is equally likely.
        let sides64 = u64::from(sides);
        let limit = (1u64 << 32) / sides64 * sides64;
        loop {
            let draw = u64::from(self.rng.next_u32());
            if draw < limit {
                let face = u32::try_from(draw % sides64).unwrap_or(0);
                return Ok(face + 1);
            }
        }
    }
}

/// One die in a roll log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RolledDie {
    /// Faces of the die that was rolled.
    pub sides: u32,
    /// The face that came up.
    pub value: u32,
}

/// Wraps a source and records every die it hands out.
#[derive(Debug, Clone)]
pub struct RecordingDice<D> {
    inner: D,
    log: Vec<RolledDie>,
}

impl<D: Dice> RecordingDice<D> {
    /// Wraps `inner` with an empty log.
    #[must_use]
    pub fn new(inner: D) -> Self {
        Self {
            inner,
            log: Vec::new(),
        }
    }

    /// The dice rolled so far.
    #[must_use]
    pub fn log(&self) -> &[RolledDie] {
        &self.log
    }

    /// Unwraps into the log.
    #[must_use]
    pub fn into_log(self) -> Vec<RolledDie> {
        self.log
    }
}

impl<D: Dice> Dice for RecordingDice<D> {
    fn roll_die(&mut self, sides: u32) -> Result<u32, DiceError> {
        let value = self.inner.roll_die(sides)?;
        self.log.push(RolledDie { sides, value });
        Ok(value)
    }
}

/// Replays recorded rolls in order.
#[derive(Debug, Clone, Default)]
pub struct RecordedDice {
    queue: VecDeque<(Option<u32>, u32)>,
}

impl RecordedDice {
    /// Replays bare values; each must be a face of the die requested when it
    /// is consumed.
    #[must_use]
    pub fn from_values(values: &[u32]) -> Self {
        Self {
            queue: values.iter().map(|v| (None, *v)).collect(),
        }
    }

    /// Replays a log; each requested die must also have the logged number of
    /// sides.
    #[must_use]
    pub fn from_log(log: &[RolledDie]) -> Self {
        Self {
            queue: log.iter().map(|d| (Some(d.sides), d.value)).collect(),
        }
    }

    /// Rolls left in the log.
    #[must_use]
    pub fn remaining(&self) -> usize {
        self.queue.len()
    }
}

impl Dice for RecordedDice {
    fn roll_die(&mut self, sides: u32) -> Result<u32, DiceError> {
        if sides == 0 {
            return Err(DiceError::ZeroSides);
        }
        let Some((recorded_sides, value)) = self.queue.pop_front() else {
            return Err(DiceError::Exhausted { sides });
        };
        if let Some(recorded) = recorded_sides
            && recorded != sides
        {
            return Err(DiceError::SidesMismatch {
                recorded,
                requested: sides,
            });
        }
        if value == 0 || value > sides {
            return Err(DiceError::OutOfRange { value, sides });
        }
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streams_of_one_seed_are_distinct_and_reproducible() {
        let draw =
            |d: &mut SeededDice| -> Vec<u32> { (0..8).map(|_| d.roll_die(20).unwrap()).collect() };
        let base = draw(&mut SeededDice::from_seed(7));
        assert_eq!(draw(&mut SeededDice::from_seed_stream(7, 0)), base);
        let two = draw(&mut SeededDice::from_seed_stream(7, 2));
        assert_ne!(two, base);
        assert_eq!(draw(&mut SeededDice::from_seed_stream(7, 2)), two);
        let mut d = SeededDice::from_seed_stream(7, 2);
        assert_eq!(d.word_position(), 0);
        d.roll_die(20).unwrap();
        assert!(d.word_position() >= 1);
    }

    #[test]
    fn parse_and_display_round_trip() {
        for (text, count, sides, bonus) in [
            ("1d20", 1, 20, 0),
            ("d20", 1, 20, 0),
            ("2d6+3", 2, 6, 3),
            ("3D8-2", 3, 8, -2),
            (" 2 d 10 + 1 ", 2, 10, 1),
            ("0d4", 0, 4, 0),
        ] {
            let spec: DiceSpec = text.parse().unwrap();
            assert_eq!(
                spec,
                DiceSpec {
                    count,
                    sides,
                    bonus
                },
                "{text}"
            );
            let again: DiceSpec = spec.to_string().parse().unwrap();
            assert_eq!(again, spec);
        }
    }

    #[test]
    fn bad_specs_are_rejected() {
        for text in [
            "",
            "d",
            "2d",
            "2x6",
            "d0",
            "2d6+",
            "2d6++1",
            "2d6+-1",
            "-1d6",
            "2d6+x",
            "1025d6",
            "1d1000001",
            "d6+99999999999",
        ] {
            assert!(text.parse::<DiceSpec>().is_err(), "{text:?}");
        }
    }

    #[test]
    fn min_and_max() {
        let spec = DiceSpec::new(2, 6, 3).unwrap();
        assert_eq!((spec.min(), spec.max()), (5, 15));
        let negative = DiceSpec::new(1, 4, -9).unwrap();
        assert_eq!((negative.min(), negative.max()), (-8, -5));
    }

    #[test]
    fn d1_is_always_one() {
        let mut dice = SeededDice::from_seed(3);
        for _ in 0..50 {
            assert_eq!(dice.roll_die(1), Ok(1));
        }
    }

    #[test]
    fn zero_sides_is_an_error() {
        assert_eq!(
            SeededDice::from_seed(0).roll_die(0),
            Err(DiceError::ZeroSides)
        );
        assert_eq!(
            RecordedDice::from_values(&[1]).roll_die(0),
            Err(DiceError::ZeroSides)
        );
    }
}
