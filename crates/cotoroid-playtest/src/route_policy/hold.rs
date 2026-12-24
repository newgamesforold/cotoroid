// SPDX-License-Identifier: GPL-3.0-or-later

//! (route-v185) Supplies the plan holds back (`hold TAG:N`) for the step that
//! says `@needs:reserve`, and the Force points a step waits for (`@force:N`).
//!
//! A bot that uses the best it has in every fight meets the last one with the
//! least: the shields and the strong healing items were gone an hour before.

use super::*;

impl RoutePolicy {
    /// Whether the step worked on may use what the plan holds back.
    pub(super) fn reserve_open(&self) -> bool {
        self.goals
            .as_ref()
            .and_then(goals::GoalState::milestone)
            .is_some_and(|m| {
                m.hints.iter().any(|h| {
                    matches!(h, crate::goals::GoalHint::Needs(w) if w.eq_ignore_ascii_case("reserve"))
                })
            })
    }

    /// How many of the items with this tag the plan holds back, if any.
    pub(super) fn plan_hold(&self, tag: &str) -> Option<u32> {
        self.goals.as_ref()?.plan.hold(tag)
    }

    /// The units of this tag in the party's pack.
    fn units_of(f: &Frame<'_>, tag: &str) -> u32 {
        f.inventory_items
            .iter()
            .filter(|it| it.tag.eq_ignore_ascii_case(tag))
            .map(|it| it.stack.max(1))
            .sum()
    }

    /// Whether this pack item is one of the last the plan holds back.
    pub(super) fn held_back(&self, f: &Frame<'_>, it: &ItemView) -> bool {
        !self.reserve_open()
            && self
                .plan_hold(&it.tag)
                .is_some_and(|n| Self::units_of(f, &it.tag) <= n)
    }

    /// Whether the item worn in this slot is one of them: it counts only while
    /// the pack alone does not hold enough.
    pub(super) fn worn_held_back(&self, f: &Frame<'_>, slot: u8) -> bool {
        !self.reserve_open()
            && f.leader_equipped_tags.get(&slot).is_some_and(|tag| {
                self.plan_hold(tag)
                    .is_some_and(|n| Self::units_of(f, tag) < n)
            })
    }

    /// The share of its Force points the leader still has to regain before the
    /// step goes on, with the points it has; none once the wait was given up.
    pub(super) fn force_wanted(&self, f: &Frame<'_>) -> Option<i32> {
        if self.powers.regen_has_given_up() {
            return None;
        }
        let g = self.goals.as_ref()?;
        if g.run_begun {
            return None;
        }
        let percent = g.milestone()?.hints.iter().find_map(|h| match h {
            crate::goals::GoalHint::Force(p) => i32::try_from(*p).ok(),
            _ => None,
        })?;
        let (points, most) = self.powers.points_and_most(f.leader)?;
        (most > 0 && points * 100 < most * percent).then_some(points)
    }
}
