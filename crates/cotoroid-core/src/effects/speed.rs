// SPDX-License-Identifier: GPL-3.0-or-later
//! The movement rate factor of a creature (ADR-0026
//! amendment 18).
//!
//! Each creature holds one factor, in thousandths, limited to 0.125 to 1.5
//! whenever it is stored. An applied speed effect multiplies it; a removed one
//! recomputes it from 1.0 over what remains, by addition, so the order of
//! events can change the result. Haste and Slow never touch it directly: they
//! count against each other, and only when the sign of the count changes does
//! a hidden state join or leave (a speed change of 150 or 50, and the Defence
//! in [`crate::effects::rules`]). Neither removes the other, and the hidden
//! states are not on the effect list.
//!
//! The research describes a float; thousandths, truncated toward zero, keep
//! the simulation in integers.

use cotoroid_protocol::EntityId;

use super::{EffectKind, EffectWorld, SPEED_PERMILLE_RANGE};

/// The hidden Haste state's speed increase (a 1.5 factor).
const HIDDEN_HASTE_PERCENT: i64 = 150;
/// The hidden Slow state's speed decrease (a 0.5 factor).
const HIDDEN_SLOW_PERCENT: i64 = 50;

/// What a speed effect is about to change: the factor and the sign of the
/// Haste and Slow count before it.
#[derive(Debug, Clone, Copy)]
pub(super) struct SpeedWatch {
    factor: i64,
    sign: i32,
}

/// The percentage stored for an increase: a kind keeps the bonus of the
/// constructor's declaration (below 100, 100 is added), and a stored value
/// below 100 is raised to 100.
fn stored_increase(percent: i32) -> i64 {
    (100i64 + i64::from(percent)).max(100)
}

fn limited(factor: i64) -> i64 {
    factor.clamp(SPEED_PERMILLE_RANGE.0, SPEED_PERMILLE_RANGE.1)
}

fn scaled(factor: i64, percent: i64) -> i64 {
    factor.saturating_mul(percent) / 100
}

impl EffectWorld {
    /// Haste effects minus Slow effects on `id`, as a sign: above 0 hasted,
    /// below 0 slowed.
    #[must_use]
    pub fn haste_sign(&self, id: EntityId) -> i32 {
        self.of(id)
            .iter()
            .fold(0i32, |n, e| match e.kind {
                EffectKind::Haste => n.saturating_add(1),
                EffectKind::Slow => n.saturating_sub(1),
                _ => n,
            })
            .signum()
    }

    /// The factor the rule of a removal gives: 1.0, plus each remaining
    /// increase's whole stored percentage, minus each remaining decrease, and
    /// the hidden state of the present sign; limited.
    fn speed_from_remaining(&self, id: EntityId) -> i64 {
        let sum = self.of(id).iter().fold(1_000i64, |s, e| match e.kind {
            EffectKind::SpeedIncrease { percent } => {
                s.saturating_add(stored_increase(percent).saturating_mul(10))
            }
            EffectKind::SpeedDecrease { percent } => {
                s.saturating_sub(i64::from(percent).saturating_mul(10))
            }
            _ => s,
        });
        limited(match self.haste_sign(id) {
            1 => sum.saturating_add(HIDDEN_HASTE_PERCENT * 10),
            -1 => sum.saturating_sub(HIDDEN_SLOW_PERCENT * 10),
            _ => sum,
        })
    }

    /// The movement multiplier of `id`, in thousandths, limited to
    /// [`SPEED_PERMILLE_RANGE`]. A creature with no factor stored (it never
    /// changed, or the save is from before the factor existed) reads the
    /// effects on it.
    #[must_use]
    pub fn speed_permille(&self, id: EntityId) -> i64 {
        limited(
            self.speed_factors
                .get(&id)
                .copied()
                .unwrap_or_else(|| self.speed_from_remaining(id)),
        )
    }

    fn store_speed(&mut self, id: EntityId, factor: i64) {
        let moving = self.of(id).iter().any(|e| bears_on_speed(&e.kind));
        if moving {
            self.speed_factors.insert(id, limited(factor));
        } else {
            self.speed_factors.remove(&id);
        }
    }

    /// The state before an effect of `kind` arrives or leaves; `None` for a
    /// kind that does not bear on the factor.
    pub(super) fn speed_watch(&self, id: EntityId, kind: &EffectKind) -> Option<SpeedWatch> {
        bears_on_speed(kind).then(|| SpeedWatch {
            factor: self.speed_permille(id),
            sign: self.haste_sign(id),
        })
    }

    /// The hidden states follow a change of the count. A hidden state that
    /// leaves is a removal; one that joins is an application.
    fn speed_follows_count(&mut self, id: EntityId, watch: SpeedWatch) {
        let sign = self.haste_sign(id);
        if sign == watch.sign {
            return;
        }
        let factor = if watch.sign != 0 {
            self.speed_from_remaining(id)
        } else if sign > 0 {
            scaled(watch.factor, HIDDEN_HASTE_PERCENT)
        } else {
            scaled(watch.factor, 100 - HIDDEN_SLOW_PERCENT)
        };
        self.store_speed(id, factor);
    }

    /// An effect of `kind` has just been added to the list.
    pub(super) fn speed_applied(&mut self, id: EntityId, kind: EffectKind, watch: SpeedWatch) {
        match kind {
            EffectKind::SpeedIncrease { percent } => {
                self.store_speed(id, scaled(watch.factor, stored_increase(percent)));
            }
            EffectKind::SpeedDecrease { percent } => {
                self.store_speed(id, scaled(watch.factor, 100 - i64::from(percent)));
            }
            _ => self.speed_follows_count(id, watch),
        }
    }

    /// An effect of `kind` has just left the list.
    pub(super) fn speed_left(&mut self, id: EntityId, kind: EffectKind, watch: SpeedWatch) {
        match kind {
            EffectKind::SpeedIncrease { .. } | EffectKind::SpeedDecrease { .. } => {
                let factor = self.speed_from_remaining(id);
                self.store_speed(id, factor);
            }
            _ => self.speed_follows_count(id, watch),
        }
    }
}

const fn bears_on_speed(kind: &EffectKind) -> bool {
    matches!(
        kind,
        EffectKind::SpeedIncrease { .. }
            | EffectKind::SpeedDecrease { .. }
            | EffectKind::Haste
            | EffectKind::Slow
    )
}

#[cfg(test)]
mod tests {
    use cotoroid_protocol::EffectDuration;

    use super::super::Effect;
    use super::*;

    fn id() -> EntityId {
        EntityId::new(1, 0)
    }

    fn effect(n: u64, kind: EffectKind) -> Effect {
        Effect {
            id: n,
            kind,
            creator: None,
            spell_id: -1,
            duration: EffectDuration::Permanent,
            expires: None,
            sub_type: 0,
            link: None,
            source: None,
            applied: 0,
            icon: None,
        }
    }

    fn apply(w: &mut EffectWorld, kind: EffectKind) -> u64 {
        let watch = w.speed_watch(id(), &kind).expect("a speed kind");
        w.next_id += 1;
        let n = w.next_id;
        w.lists.entry(id()).or_default().push(effect(n, kind));
        w.speed_applied(id(), kind, watch);
        n
    }

    fn remove(w: &mut EffectWorld, n: u64) {
        let at = w.of(id()).iter().position(|e| e.id == n).expect("effect");
        let kind = w.of(id())[at].kind;
        let watch = w.speed_watch(id(), &kind).expect("a speed kind");
        w.lists.get_mut(&id()).expect("list").remove(at);
        w.speed_left(id(), kind, watch);
    }

    const fn up(percent: i32) -> EffectKind {
        EffectKind::SpeedIncrease { percent }
    }

    const fn down(percent: i32) -> EffectKind {
        EffectKind::SpeedDecrease { percent }
    }

    #[test]
    fn applications_multiply_and_each_is_limited_before_the_next() {
        for (kinds, want) in [
            (vec![up(20)], 1_200),
            (vec![down(50)], 500),
            (vec![up(20), down(50)], 600),
            (vec![up(50), up(50)], 1_500),
            // The order changes the result: the limit falls between.
            (vec![up(99), down(50)], 750),
            (vec![down(50), up(99)], 995),
            (vec![down(95)], 125),
        ] {
            let mut w = EffectWorld::default();
            for k in &kinds {
                apply(&mut w, *k);
            }
            assert_eq!(w.speed_permille(id()), want, "{kinds:?}");
        }
    }

    #[test]
    fn a_removal_recomputes_by_adding_the_whole_stored_percentage() {
        let mut w = EffectWorld::default();
        let a = apply(&mut w, up(10));
        let b = apply(&mut w, down(20));
        assert_eq!(w.speed_permille(id()), 880);
        // 1.0 + 1.1 is limited to 1.5, though the increase alone gave 1.1.
        remove(&mut w, b);
        assert_eq!(w.speed_permille(id()), 1_500);
        remove(&mut w, a);
        assert_eq!(w.speed_permille(id()), 1_000);
        assert!(w.speed_factors.is_empty(), "nothing left to remember");
    }

    #[test]
    fn a_decrease_left_alone_after_a_removal_subtracts_from_one() {
        let mut w = EffectWorld::default();
        let a = apply(&mut w, down(20));
        apply(&mut w, down(30));
        assert_eq!(w.speed_permille(id()), 560);
        remove(&mut w, a);
        assert_eq!(w.speed_permille(id()), 700);
    }

    #[test]
    fn haste_and_slow_cancel_by_count_and_stay_on_the_list() {
        let mut w = EffectWorld::default();
        let h = apply(&mut w, EffectKind::Haste);
        assert_eq!((w.speed_permille(id()), w.haste_sign(id())), (1_500, 1));
        let s = apply(&mut w, EffectKind::Slow);
        assert_eq!((w.speed_permille(id()), w.haste_sign(id())), (1_000, 0));
        assert_eq!(w.of(id()).len(), 2, "neither removes the other");
        let h2 = apply(&mut w, EffectKind::Haste);
        assert_eq!((w.speed_permille(id()), w.haste_sign(id())), (1_500, 1));
        remove(&mut w, h2);
        remove(&mut w, h);
        assert_eq!((w.speed_permille(id()), w.haste_sign(id())), (500, -1));
        remove(&mut w, s);
        assert_eq!(w.speed_permille(id()), 1_000);
    }

    #[test]
    fn a_second_haste_does_not_move_the_factor() {
        let mut w = EffectWorld::default();
        apply(&mut w, down(50));
        apply(&mut w, EffectKind::Haste);
        assert_eq!(w.speed_permille(id()), 750);
        apply(&mut w, EffectKind::Haste);
        assert_eq!(w.speed_permille(id()), 750);
    }

    #[test]
    fn a_hasted_creature_goes_to_the_limit_after_any_removal() {
        let mut w = EffectWorld::default();
        let d = apply(&mut w, down(10));
        apply(&mut w, EffectKind::Haste);
        assert_eq!(w.speed_permille(id()), 1_350);
        remove(&mut w, d);
        assert_eq!(w.speed_permille(id()), 1_500);
    }

    #[test]
    fn an_old_save_with_no_factor_reads_the_effects_on_the_creature() {
        let mut w = EffectWorld::default();
        w.lists.insert(id(), vec![effect(1, EffectKind::Slow)]);
        assert_eq!(w.speed_permille(id()), 500);
    }
}
