// SPDX-License-Identifier: GPL-3.0-or-later

//! How strong each frequency of a short stretch of sound is.

/// A Fourier transform of `size` samples, a power of two.
#[derive(Debug)]
pub(crate) struct Fourier {
    turns: Vec<(f32, f32)>,
    size: usize,
}

impl Fourier {
    pub(crate) fn new(size: usize) -> Self {
        assert!(size.is_power_of_two() && size > 1);
        let turns = (0..size / 2).map(|at| {
            let angle = -std::f64::consts::TAU * at as f64 / size as f64;
            (angle.cos() as f32, angle.sin() as f32)
        });
        Self {
            turns: turns.collect(),
            size,
        }
    }

    /// The power of the frequencies from 0 to half the rate. `samples` may be shorter than the transform.
    pub(crate) fn power(&self, samples: impl Iterator<Item = f32>, power: &mut Vec<f32>) {
        let bits = self.size.trailing_zeros();
        let mut own = vec![(0.0_f32, 0.0_f32); self.size];
        for (at, sample) in samples.take(self.size).enumerate() {
            own[at.reverse_bits() >> (usize::BITS - bits)].0 = sample;
        }
        let mut half = 1;
        while half < self.size {
            let step = self.size / (2 * half);
            for block in own.chunks_exact_mut(2 * half) {
                let (left, right) = block.split_at_mut(half);
                for (at, (a, b)) in left.iter_mut().zip(right).enumerate() {
                    let (cos, sin) = self.turns[at * step];
                    let turned = (b.0 * cos - b.1 * sin, b.0 * sin + b.1 * cos);
                    *b = (a.0 - turned.0, a.1 - turned.1);
                    *a = (a.0 + turned.0, a.1 + turned.1);
                }
            }
            half *= 2;
        }
        power.clear();
        power.extend(
            own[..=self.size / 2]
                .iter()
                .map(|(re, im)| re * re + im * im),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tone_is_found_at_its_frequency() {
        let tone = |at: usize| (std::f32::consts::TAU * 5.0 * at as f32 / 64.0).cos();
        let mut power = Vec::new();
        Fourier::new(64).power((0..64).map(tone), &mut power);
        assert_eq!(power.len(), 33);
        assert!((power[5] - 1024.0).abs() < 0.1);
        assert!(
            power
                .iter()
                .enumerate()
                .all(|(at, own)| at == 5 || *own < 0.01)
        );
    }
}
