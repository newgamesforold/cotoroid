// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Dice: determinism under a fixed seed, ranges, replay of recorded rolls.

use cotoroid_rules::{
    Dice, DiceError, DiceSpec, MAX_DICE, RecordedDice, RecordingDice, SeededDice,
};

fn spec(text: &str) -> DiceSpec {
    text.parse().expect("spec")
}

fn sequence(seed: u64, sides: u32, n: usize) -> Vec<u32> {
    let mut dice = SeededDice::from_seed(seed);
    (0..n).map(|_| dice.roll_die(sides).unwrap()).collect()
}

#[test]
fn the_same_seed_gives_the_same_sequence() {
    assert_eq!(sequence(42, 20, 200), sequence(42, 20, 200));
    assert_eq!(sequence(0, 6, 200), sequence(0, 6, 200));
}

#[test]
fn different_seeds_give_different_sequences() {
    assert_ne!(sequence(1, 20, 64), sequence(2, 20, 64));
}

#[test]
fn the_sequence_is_pinned_for_a_fixed_seed() {
    // Regression pin: the production generator is ChaCha8 seeded with
    // `seed_from_u64`, uniform by rejection sampling. If this changes, every
    // recorded replay changes with it, so it must be a deliberate decision.
    assert_eq!(
        sequence(0, 20, 12),
        [GOLDEN_SEED0_D20.as_slice()].concat(),
        "seed 0, d20"
    );
    assert_eq!(
        sequence(12345, 6, 12),
        [GOLDEN_SEED12345_D6.as_slice()].concat(),
        "seed 12345, d6"
    );
}

const GOLDEN_SEED0_D20: [u32; 12] = [9, 20, 20, 20, 7, 3, 9, 9, 14, 4, 10, 8];
const GOLDEN_SEED12345_D6: [u32; 12] = [6, 6, 3, 5, 4, 6, 5, 4, 3, 4, 5, 6];

#[test]
fn every_roll_is_within_its_die() {
    for sides in [
        1u32, 2, 3, 4, 6, 7, 8, 10, 12, 20, 100, 255, 256, 257, 65_535, 1_000_000,
    ] {
        let mut dice = SeededDice::from_seed(u64::from(sides));
        for _ in 0..500 {
            let v = dice.roll_die(sides).unwrap();
            assert!((1..=sides).contains(&v), "d{sides} gave {v}");
        }
    }
}

#[test]
fn faces_are_roughly_uniform() {
    // Fixed seed, so this is a deterministic check, not a flaky one.
    for sides in [3u32, 6, 20] {
        let mut counts = vec![0u32; sides as usize];
        let mut dice = SeededDice::from_seed(2024);
        let n = 60_000u32;
        for _ in 0..n {
            counts[dice.roll_die(sides).unwrap() as usize - 1] += 1;
        }
        let expected = n / sides;
        for (face, count) in counts.iter().enumerate() {
            let low = expected - expected / 10;
            let high = expected + expected / 10;
            assert!(
                (low..=high).contains(count),
                "d{sides} face {}: {count} not in {low}..={high}",
                face + 1
            );
        }
    }
}

#[test]
fn rolling_a_spec_sums_the_dice_and_adds_the_bonus() {
    let mut dice = RecordedDice::from_values(&[3, 5, 2]);
    let roll = dice.roll(&spec("3d6+4")).unwrap();
    assert_eq!(roll.dice, vec![3, 5, 2]);
    assert_eq!(roll.bonus, 4);
    assert_eq!(roll.total, 14);
    assert_eq!(dice.remaining(), 0);

    let mut dice = RecordedDice::from_values(&[1]);
    assert_eq!(dice.roll(&spec("1d4-3")).unwrap().total, -2);
}

#[test]
fn zero_dice_roll_nothing_and_return_the_bonus() {
    let mut dice = SeededDice::from_seed(1);
    let roll = dice.roll(&spec("0d6+7")).unwrap();
    assert!(roll.dice.is_empty());
    assert_eq!(roll.total, 7);
}

#[test]
fn a_spec_over_the_limits_is_rejected_before_any_die_is_rolled() {
    let mut dice = RecordedDice::from_values(&[1, 2, 3]);
    let too_many = DiceSpec {
        count: MAX_DICE + 1,
        sides: 6,
        bonus: 0,
    };
    assert_eq!(
        dice.roll(&too_many),
        Err(DiceError::TooManyDice(MAX_DICE + 1))
    );
    assert_eq!(dice.remaining(), 3, "nothing consumed");
    let flat = DiceSpec {
        count: 1,
        sides: 0,
        bonus: 0,
    };
    assert_eq!(dice.roll(&flat), Err(DiceError::ZeroSides));
}

#[test]
fn spec_roll_matches_manual_die_rolls() {
    let mut a = SeededDice::from_seed(9);
    let mut b = SeededDice::from_seed(9);
    let roll = a.roll(&spec("4d8+1")).unwrap();
    let manual: Vec<u32> = (0..4).map(|_| b.roll_die(8).unwrap()).collect();
    assert_eq!(roll.dice, manual);
    assert_eq!(roll.total, i64::from(manual.iter().sum::<u32>()) + 1);
}

#[test]
fn recorded_rolls_replay_a_seeded_session_exactly() {
    let script = ["1d20+5", "2d6+3", "1d100", "3d4-1", "1d20"];
    let mut recording = RecordingDice::new(SeededDice::from_seed(77));
    let original: Vec<_> = script
        .iter()
        .map(|s| recording.roll(&spec(s)).unwrap())
        .collect();
    assert_eq!(recording.log().len(), 1 + 2 + 1 + 3 + 1);
    let log = recording.into_log();

    let mut replay = RecordedDice::from_log(&log);
    let replayed: Vec<_> = script
        .iter()
        .map(|s| replay.roll(&spec(s)).unwrap())
        .collect();
    assert_eq!(original, replayed);
    assert_eq!(replay.remaining(), 0);
    // The log is also stable across independent runs of the same seed.
    let mut again = RecordingDice::new(SeededDice::from_seed(77));
    for s in script {
        again.roll(&spec(s)).unwrap();
    }
    assert_eq!(again.log(), log.as_slice());
}

#[test]
fn replay_fails_loudly_instead_of_diverging() {
    // Exhausted.
    let mut dice = RecordedDice::from_values(&[4]);
    assert_eq!(dice.roll_die(6), Ok(4));
    assert_eq!(dice.roll_die(6), Err(DiceError::Exhausted { sides: 6 }));

    // A value that is not a face of the requested die.
    assert_eq!(
        RecordedDice::from_values(&[7]).roll_die(6),
        Err(DiceError::OutOfRange { value: 7, sides: 6 })
    );
    assert_eq!(
        RecordedDice::from_values(&[0]).roll_die(6),
        Err(DiceError::OutOfRange { value: 0, sides: 6 })
    );

    // A log recorded with a d20 cannot be replayed into a d6.
    let mut recording = RecordingDice::new(SeededDice::from_seed(1));
    recording.roll_die(20).unwrap();
    let mut replay = RecordedDice::from_log(recording.log());
    assert_eq!(
        replay.roll_die(6),
        Err(DiceError::SidesMismatch {
            recorded: 20,
            requested: 6
        })
    );
}

#[test]
fn a_failed_recorded_roll_does_not_log_anything() {
    let mut recording = RecordingDice::new(RecordedDice::from_values(&[9]));
    assert!(recording.roll_die(6).is_err());
    assert!(recording.log().is_empty());
}

#[test]
fn dice_can_be_used_through_a_trait_object() {
    fn attack_roll(dice: &mut dyn Dice) -> i64 {
        dice.roll(&spec("1d20+2")).unwrap().total
    }
    assert_eq!(attack_roll(&mut RecordedDice::from_values(&[13])), 15);
    let mut seeded = SeededDice::from_seed(5);
    let total = attack_roll(&mut seeded);
    assert!((3..=22).contains(&total));
}

#[test]
fn seeded_dice_match_an_independent_derivation_from_the_raw_stream() {
    use rand_chacha::ChaCha8Rng;
    use rand_chacha::rand_core::{RngCore, SeedableRng};

    for (seed, sides) in [(0u64, 20u32), (1, 6), (99, 3), (7, 1_000_000), (5, 1)] {
        let mut raw = ChaCha8Rng::seed_from_u64(seed);
        let mut dice = SeededDice::from_seed(seed);
        // Largest multiple of `sides` not above 2^32; draws at or above it are
        // discarded, the rest map to `draw % sides + 1`.
        let limit = (1u64 << 32) / u64::from(sides) * u64::from(sides);
        for _ in 0..2000 {
            let expected = loop {
                let draw = u64::from(raw.next_u32());
                if draw < limit {
                    break u32::try_from(draw % u64::from(sides)).unwrap() + 1;
                }
            };
            assert_eq!(dice.roll_die(sides), Ok(expected), "seed {seed} d{sides}");
        }
    }
}
