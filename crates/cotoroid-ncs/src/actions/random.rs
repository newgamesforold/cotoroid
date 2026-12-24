// SPDX-License-Identifier: GPL-3.0-or-later

//! `Random` and the dice routines `d2`, `d3`, `d4`, `d6`, `d8`, `d10`, `d12`,
//! `d20` and `d100`.
//!
//! All randomness comes from the host's [`ScriptRng`] (`ActionEnv::rng`), so
//! a replay with the same generator state reproduces every result.
//!
//! # Semantics
//!
//! * `Random(n)` is a uniform integer in `0..n` for `n > 0`. For `n <= 0` it
//!   is `0` (the prototype comment: "Return value on error: 0"; reone does
//!   the same) and **consumes no random numbers**.
//! * `dN(k)` is the total of `k` rolls of an `N`-sided die, each uniform in
//!   `1..=N`. The prototype comment says that a count below one is treated as
//!   one, so `dN(0)` and `dN(-5)` roll once (reone and KotOR.js agree).
//! * **Bound.** A script can pass any `int` as the count, so the count is
//!   capped at [`MAX_DICE_PER_CALL`] (10,000): `d6(i32::MAX)` rolls 10,000
//!   dice. The cap is far above anything a rules routine rolls, keeps one
//!   call to a bounded amount of work, and keeps the total inside an `i32`
//!   (10,000 x 100 = 1,000,000).
//!
//! # Random numbers consumed (replay contract)
//!
//! Each roll is exactly one [`ScriptRng::below`] call, with bound `n` for
//! `Random(n)` (`n > 0`) and bound `N` for a die. `below` is unbiased by
//! rejection sampling, so it consumes one `next_u32` and, rarely, a few more
//! (a draw is rejected when it falls in the `2^32 mod bound` smallest
//! values); how many is a pure function of the generator state. Thus:
//!
//! | call | `below` calls |
//! |------|---------------|
//! | `Random(n)`, `n > 0` | 1 |
//! | `Random(n)`, `n <= 0` | 0 |
//! | `dN(k)` | `min(max(k, 1), 10,000)` |
//!
//! Changing any of this changes every recorded replay; do so only through an
//! ADR.

use crate::binding::BindError;
use crate::nss::NssType;
use crate::vm::{ActionCall, HostError, HostValue};

use super::{ActionBinder, ActionEnv, ScriptRng, add, int_arg};

/// The most dice one `dN` call rolls; larger counts are clamped to this.
pub const MAX_DICE_PER_CALL: i32 = 10_000;

/// A uniform integer in `0..max_exclusive` for `max_exclusive > 0`, else `0`
/// (without touching `rng`). One [`ScriptRng::below`] call.
pub fn random_below(rng: &mut dyn ScriptRng, max_exclusive: i32) -> i32 {
    match u32::try_from(max_exclusive) {
        Ok(bound) if bound > 0 => i32::try_from(rng.below(bound)).unwrap_or(0),
        _ => 0,
    }
}

/// The total of `count` rolls of a `sides`-sided die (each uniform in
/// `1..=sides`). A `count` below one rolls once; a `count` above
/// [`MAX_DICE_PER_CALL`] rolls that many. `sides == 0` is not a die: the
/// result is `0` and `rng` is untouched. The total saturates at
/// `i32::MAX` (it cannot overflow for the sides the game uses).
///
/// One [`ScriptRng::below`] call per roll.
pub fn roll_dice(rng: &mut dyn ScriptRng, sides: u32, count: i32) -> i32 {
    if sides == 0 {
        return 0;
    }
    let rolls = count.clamp(1, MAX_DICE_PER_CALL);
    let mut total: u64 = 0;
    for _ in 0..rolls {
        total += u64::from(rng.below(sides)) + 1;
    }
    i32::try_from(total).unwrap_or(i32::MAX)
}

fn random_h<S: ActionEnv>(env: &mut S, call: ActionCall<'_>) -> Result<HostValue, HostError> {
    let max = int_arg(&call, 0)?;
    Ok(HostValue::Int(random_below(env.rng(), max)))
}

fn die_h<S: ActionEnv, const SIDES: u32>(
    env: &mut S,
    call: ActionCall<'_>,
) -> Result<HostValue, HostError> {
    let count = int_arg(&call, 0)?;
    Ok(HostValue::Int(roll_dice(env.rng(), SIDES, count)))
}

pub(super) fn register<S: ActionEnv>(binder: &mut ActionBinder<S>) -> Result<(), BindError> {
    use NssType::Int;
    add(binder, "Random", Int, &[Int], random_h::<S>)?;
    add(binder, "d2", Int, &[Int], die_h::<S, 2>)?;
    add(binder, "d3", Int, &[Int], die_h::<S, 3>)?;
    add(binder, "d4", Int, &[Int], die_h::<S, 4>)?;
    add(binder, "d6", Int, &[Int], die_h::<S, 6>)?;
    add(binder, "d8", Int, &[Int], die_h::<S, 8>)?;
    add(binder, "d10", Int, &[Int], die_h::<S, 10>)?;
    add(binder, "d12", Int, &[Int], die_h::<S, 12>)?;
    add(binder, "d20", Int, &[Int], die_h::<S, 20>)?;
    add(binder, "d100", Int, &[Int], die_h::<S, 100>)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A generator that returns one fixed value and counts the draws.
    struct Fixed {
        value: u32,
        draws: usize,
    }

    impl ScriptRng for Fixed {
        fn next_u32(&mut self) -> u32 {
            self.draws += 1;
            self.value
        }
    }

    #[test]
    fn a_die_with_no_sides_is_zero_and_draws_nothing() {
        let mut rng = Fixed { value: 7, draws: 0 };
        assert_eq!(roll_dice(&mut rng, 0, 5), 0);
        assert_eq!(rng.draws, 0);
    }

    #[test]
    fn counts_are_clamped_between_one_and_the_cap() {
        for (count, rolls) in [
            (i32::MIN, 1),
            (-1, 1),
            (0, 1),
            (1, 1),
            (7, 7),
            (MAX_DICE_PER_CALL, 10_000),
            (MAX_DICE_PER_CALL + 1, 10_000),
            (i32::MAX, 10_000),
        ] {
            // 5 is above the rejection threshold of a d6 (2^32 mod 6 = 4),
            // so it is accepted and gives face 5 % 6 + 1 = 6.
            let mut rng = Fixed { value: 5, draws: 0 };
            let total = roll_dice(&mut rng, 6, count);
            assert_eq!(rng.draws, rolls, "count {count}");
            assert_eq!(total, 6 * i32::try_from(rolls).unwrap(), "count {count}");
        }
    }

    #[test]
    fn the_total_saturates_instead_of_overflowing() {
        let mut rng = Fixed {
            value: u32::MAX - 1,
            draws: 0,
        };
        // Each roll is `u32::MAX`; ten thousand of them do not fit an i32.
        assert_eq!(roll_dice(&mut rng, u32::MAX, i32::MAX), i32::MAX);
        assert_eq!(rng.draws, 10_000);
    }

    #[test]
    fn random_below_needs_a_positive_bound() {
        for bound in [0, -1, i32::MIN] {
            let mut rng = Fixed { value: 3, draws: 0 };
            assert_eq!(random_below(&mut rng, bound), 0);
            assert_eq!(rng.draws, 0);
        }
        let mut rng = Fixed { value: 3, draws: 0 };
        assert_eq!(random_below(&mut rng, 1), 0);
        assert_eq!(rng.draws, 1);
        let mut rng = Fixed { value: 3, draws: 0 };
        assert_eq!(random_below(&mut rng, i32::MAX), 3);
    }
}
