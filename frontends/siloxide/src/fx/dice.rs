// SPDX-License-Identifier: GPL-3.0-or-later
//! Chance for what is only seen. The dice of the game are the core's.

/// Numbers that look random and are the same in every run.
#[derive(Debug, Clone, Copy)]
pub struct Dice(u32);

impl Dice {
    #[must_use]
    pub fn new(seed: u32) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9) | 1)
    }

    /// Any number, for things that take a seed.
    pub fn seed(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }

    pub fn between(&mut self, least: f32, most: f32) -> f32 {
        let share = (self.seed() >> 8) as f32 / (1 << 24) as f32;
        least + (most - least) * share
    }

    /// From 0 to 1.
    pub fn share(&mut self) -> f32 {
        self.between(0.0, 1.0)
    }

    /// One way or the other.
    pub fn sign(&mut self) -> f32 {
        if self.seed() & 256 == 0 { 1.0 } else { -1.0 }
    }

    pub fn below(&mut self, count: usize) -> usize {
        if count == 0 {
            0
        } else {
            (self.seed() >> 8) as usize % count
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_stays_within_bounds_and_repeats_itself() {
        let (mut one, mut other) = (Dice::new(7), Dice::new(7));
        let mut most: f32 = 0.0;
        for _ in 0..1000 {
            let value = one.between(-2.0, 3.0);
            assert!((-2.0..=3.0).contains(&value));
            assert_eq!(value, other.between(-2.0, 3.0));
            most = most.max(value);
        }
        assert!(most > 2.5, "{most}");
    }
}
