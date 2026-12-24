// SPDX-License-Identifier: GPL-3.0-or-later

//! Serde for a `ChaCha8Rng` as its exact position (ADR-0031 decision 2):
//! the seed, the stream and the word position. Restoring the three gives a
//! generator that produces the same values from there on.

use rand_chacha::ChaCha8Rng;
use rand_chacha::rand_core::SeedableRng;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// The saved position of one ChaCha8 generator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RngPosition {
    /// The 32-byte key.
    pub seed: [u8; 32],
    /// The stream (nonce).
    pub stream: u64,
    /// The word position in the stream (a 68-bit number).
    pub word_pos: u128,
}

impl RngPosition {
    /// The position of `rng`.
    #[must_use]
    pub fn of(rng: &ChaCha8Rng) -> Self {
        Self {
            seed: rng.get_seed(),
            stream: rng.get_stream(),
            word_pos: rng.get_word_pos(),
        }
    }

    /// A generator at this position.
    #[must_use]
    pub fn generator(&self) -> ChaCha8Rng {
        let mut rng = ChaCha8Rng::from_seed(self.seed);
        rng.set_stream(self.stream);
        rng.set_word_pos(self.word_pos);
        rng
    }
}

/// `#[serde(with = "...")]` serializer.
///
/// # Errors
///
/// The serializer's.
pub fn serialize<S: Serializer>(rng: &ChaCha8Rng, s: S) -> Result<S::Ok, S::Error> {
    RngPosition::of(rng).serialize(s)
}

/// `#[serde(with = "...")]` deserializer.
///
/// # Errors
///
/// The deserializer's.
pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<ChaCha8Rng, D::Error> {
    RngPosition::deserialize(d).map(|p| p.generator())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand_chacha::rand_core::RngCore;

    #[test]
    fn a_restored_generator_continues_the_stream() {
        let mut rng = ChaCha8Rng::seed_from_u64(7);
        rng.set_stream(3);
        for _ in 0..13 {
            rng.next_u32();
        }
        let mut copy = RngPosition::of(&rng).generator();
        for _ in 0..100 {
            assert_eq!(rng.next_u64(), copy.next_u64());
        }
    }
}
