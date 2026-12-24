// SPDX-License-Identifier: GPL-3.0-or-later

//! Character creation's point buy (ADR-0044, provisional values).
//!
//! The six abilities start at [`POINT_BUY_START`] with [`POINT_BUY_POOL`]
//! points to spend, each between [`POINT_BUY_MIN`] and [`POINT_BUY_MAX`].
//! Raising a score by one costs [`ability_step_cost`] of the score before the
//! step: its modifier, at least 1 (one point a step up to 14, two for 15 and
//! 16, three for 17 and 18). Lowering refunds what the matching raise cost.
//! No table carries these numbers; the public sources and reone agree on them, and the class
//! default abilities of the three base classes each spend exactly the pool.
//!
//! Pure integer arithmetic; nothing here names an ability's purpose.

use crate::calc::ability_modifier;

/// The score every ability starts at.
pub const POINT_BUY_START: i32 = 8;
/// The points to spend.
pub const POINT_BUY_POOL: i32 = 30;
/// The lowest score allowed.
pub const POINT_BUY_MIN: i32 = 8;
/// The highest score allowed.
pub const POINT_BUY_MAX: i32 = 18;

/// The cost of raising a score from `score` to `score + 1`:
/// `max(1, modifier(score))`.
#[must_use]
pub fn ability_step_cost(score: i32) -> i32 {
    ability_modifier(score).max(1)
}

/// The points a score costs from [`POINT_BUY_START`]; `None` outside
/// [`POINT_BUY_MIN`]..=[`POINT_BUY_MAX`].
#[must_use]
pub fn ability_score_cost(score: i32) -> Option<i32> {
    if !(POINT_BUY_MIN..=POINT_BUY_MAX).contains(&score) {
        return None;
    }
    Some((POINT_BUY_START..score).map(ability_step_cost).sum())
}

/// The points six scores cost together; `None` when any is out of range.
#[must_use]
pub fn point_buy_cost(scores: [i32; 6]) -> Option<i32> {
    scores
        .iter()
        .map(|s| ability_score_cost(*s))
        .try_fold(0i32, |sum, c| Some(sum + c?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn step_costs_follow_the_modifier_with_a_floor_of_one_cc_2() {
        let steps: Vec<i32> = (8..18).map(ability_step_cost).collect();
        assert_eq!(steps, vec![1, 1, 1, 1, 1, 1, 2, 2, 3, 3]);
        let totals: Vec<Option<i32>> = (7..=19).map(ability_score_cost).collect();
        assert_eq!(
            totals,
            vec![
                None,
                Some(0),
                Some(1),
                Some(2),
                Some(3),
                Some(4),
                Some(5),
                Some(6),
                Some(8),
                Some(10),
                Some(13),
                Some(16),
                None
            ]
        );
        assert_eq!(point_buy_cost([8; 6]), Some(0));
        assert_eq!(point_buy_cost([14, 14, 14, 14, 14, 8]), Some(30));
        assert_eq!(point_buy_cost([18, 8, 8, 8, 8, 19]), None);
        assert_eq!(ability_step_cost(i32::MIN), 1);
    }
}
