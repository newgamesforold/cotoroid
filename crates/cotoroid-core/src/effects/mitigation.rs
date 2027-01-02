// SPDX-License-Identifier: GPL-3.0-or-later

//! The mitigation pass of a hit, split in two (combat hints, ADR-0047
//! amendment 4): [`World::mitigation_plan`] works out, without changing
//! anything, what each stage of [`World::mitigate_parts`] removes from each
//! part and how the target's finite shields, resistances and reductions
//! would count down; [`World::commit_mitigation`] writes those counters,
//! ends the spent effects and adds to `damage_mitigated`. The pass is the
//! plan then the commit, so its outcomes are those of the single pass it
//! replaced; a read (the combat hint) takes the plan alone.

use std::collections::BTreeMap;

use cotoroid_protocol::{EffectEnd, EntityId};

use super::EffectKind;
use super::rules::passive_damage_resistance;
use crate::world::World;

/// What the stages remove from one part of a hit (see
/// [`World::mitigate_parts`] for the order). Amounts are points; the
/// immunity's is negative when a vulnerability adds damage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PartMitigation {
    /// The part's `DAMAGE_TYPE_*` bits.
    pub damage_type: i32,
    /// The part as it arrives (never below 0).
    pub incoming: i64,
    /// The net stored immunity of the part's type, per cent.
    pub immunity_percent: i64,
    /// Removed by the immunity.
    pub immunity: i64,
    /// Removed by force shields.
    pub shield: i64,
    /// A permanent shield of the part's type stood in its way.
    pub shield_permanent: bool,
    /// Removed by the resistance chosen for the part.
    pub resistance: i64,
    /// Removed by the damage feats (the share of the pain feats, Toughness,
    /// Wookiee Toughness).
    pub feats: i64,
    /// Removed from this part by the reduction.
    pub reduction: i64,
    /// Left.
    pub left: i64,
}

/// What one counted effect would hold after the hit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Counter {
    /// The effect's id (checked when the plan is committed).
    id: u64,
    /// A shield's `remaining`, or a resistance's or reduction's `absorbed`.
    value: i32,
}

/// The whole pass over a hit, worked out without changing anything
/// ([`World::mitigation_plan`]).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MitigationPlan {
    /// Each part, in order.
    pub parts: Vec<PartMitigation>,
    /// What is left of each part, as [`World::mitigate_parts`] returns it.
    pub out: Vec<i32>,
    /// The sum of the parts as they arrive.
    pub start: i64,
    /// The pass ran (the hit had damage and the target something to
    /// mitigate it with); otherwise nothing is counted.
    ran: bool,
    /// The counters that change, by index in the target's effect list.
    counters: BTreeMap<usize, Counter>,
    /// The effects spent, in the order the pass met them (an effect met
    /// again after it was spent is listed again, as the single pass did).
    depleted: Vec<u64>,
}

impl MitigationPlan {
    /// The sum of what is left.
    #[must_use]
    pub fn total(&self) -> i64 {
        self.out.iter().map(|v| i64::from(*v)).sum()
    }

    /// The effects the hit would spend, in order, without repeats.
    #[must_use]
    pub fn spent(&self) -> Vec<u64> {
        let mut out: Vec<u64> = Vec::new();
        for id in &self.depleted {
            if !out.contains(id) {
                out.push(*id);
            }
        }
        out
    }
}

fn clamp(left: &[i64]) -> Vec<i32> {
    left.iter()
        .map(|v| i32::try_from((*v).max(0)).unwrap_or(i32::MAX))
        .collect()
}

impl World {
    /// [`World::mitigate_parts`] worked out without changing anything: what
    /// each stage removes from each part, what is left, and the counters
    /// the commit would write. A pure read of the world.
    #[must_use]
    pub fn mitigation_plan(
        &self,
        target: EntityId,
        parts: &[(i32, i32)],
        power: i32,
    ) -> MitigationPlan {
        let mut left: Vec<i64> = parts.iter().map(|p| i64::from(p.0.max(0))).collect();
        let total = |left: &[i64]| left.iter().sum::<i64>();
        // A hit lists the weapon's own damage first.
        let own = |left: &[i64]| left.first().copied().unwrap_or(0);
        let start = total(&left);
        let mut plan = MitigationPlan {
            parts: parts
                .iter()
                .zip(&left)
                .map(|(p, l)| PartMitigation {
                    damage_type: p.1,
                    incoming: *l,
                    left: *l,
                    ..PartMitigation::default()
                })
                .collect(),
            start,
            ..MitigationPlan::default()
        };
        let feats = self.damage_feats(target);
        let feats_resist = passive_damage_resistance(&feats, start, own(&left)) > 0;
        if start <= 0 || (!self.effects.lists.contains_key(&target) && !feats_resist) {
            plan.out = clamp(&left);
            return plan;
        }
        plan.ran = true;
        let list = self.effects.of(target);
        let mut shields: BTreeMap<usize, (u64, i32)> = BTreeMap::new();
        let mut depleted = Vec::new();
        // The parts that reach the resistance stage.
        let mut stood = Vec::new();
        for (i, (_, damage_type)) in parts.iter().enumerate() {
            if left[i] <= 0 {
                continue;
            }
            let record = &mut plan.parts[i];
            let percent = self.stored_immunity(target, *damage_type);
            record.immunity_percent = percent;
            let before = left[i];
            left[i] = match percent {
                0 => left[i],
                p if p > 0 => (left[i] - (left[i] * p / 100).max(1)).max(0),
                p => left[i] * (100 - p) / 100,
            };
            record.immunity = before - left[i];
            // A force shield soaks first.
            let before = left[i];
            record.shield_permanent = left[i] > 0
                && list.iter().any(|e| {
                    matches!(e.kind, EffectKind::ForceShield { mask, permanent: true, .. }
                        if mask & damage_type != 0)
                });
            left[i] = self.shields_take(target, left[i], *damage_type, &mut shields, &mut depleted);
            record.shield = before - left[i];
            stood.push(i);
        }
        let feats_step = |left: &mut [i64], parts: &mut [PartMitigation]| {
            // Once a hit, all its parts together: the first part gives first.
            let mut take = passive_damage_resistance(&feats, total(left), own(left)).max(0);
            for (part, record) in left.iter_mut().zip(parts) {
                let here = (*part).min(take);
                *part -= here;
                take -= here;
                record.feats = here;
            }
        };
        let feats_first = self.game.traits().resistance_after_feats;
        if feats_first {
            feats_step(&mut left, &mut plan.parts);
        }
        for i in stood {
            let damage_type = parts[i].1;
            // A resistance applies to the damage
            // types it shares a bit with. `DAMAGE_TYPE_UNIVERSAL` is one type
            // (NWN's magical bit), not every type: K1CP's 50-point universal
            // resistances on ordinary foes (the Shadowlands Mandalorians, the
            // Yavin Trandoshans) would otherwise soak every lightsaber hit.
            let matches = |effect_type: i32| effect_type & damage_type != 0;
            // The single greatest matching resistance,
            // unlimited or finite; a finite limit caps what it subtracts and
            // its capacity falls by that. A greater amount of another type
            // is no candidate.
            let chosen = list
                .iter()
                .enumerate()
                .filter_map(|(n, e)| match e.kind {
                    EffectKind::DamageResistance {
                        damage_type: t,
                        amount,
                        ..
                    } if matches(t) => Some((n, amount)),
                    _ => None,
                })
                .fold(None::<(usize, i32)>, |best, c| match best {
                    Some(b) if b.1 >= c.1 => Some(b),
                    _ => Some(c),
                })
                .map(|(n, _)| n);
            let before = left[i];
            if let Some((n, e)) = chosen.and_then(|n| list.get(n).map(|e| (n, e)))
                && let EffectKind::DamageResistance {
                    amount,
                    limit,
                    absorbed,
                    ..
                } = e.kind
            {
                let amount = i64::from(amount.max(0));
                if limit <= 0 {
                    left[i] = (left[i] - amount).max(0);
                } else {
                    let absorbed = plan.counters.get(&n).map_or(absorbed, |c| c.value);
                    let room = i64::from(limit.saturating_sub(absorbed).max(0));
                    let take = left[i].min(amount).min(room);
                    left[i] -= take;
                    let now = absorbed.saturating_add(i32::try_from(take).unwrap_or(0));
                    plan.counters.insert(
                        n,
                        Counter {
                            id: e.id,
                            value: now,
                        },
                    );
                    if now >= limit {
                        depleted.push(e.id);
                    }
                }
            }
            plan.parts[i].resistance = before - left[i];
        }
        if !feats_first {
            feats_step(&mut left, &mut plan.parts);
        }
        // The greatest reduction whose threshold the
        // incoming power does not meet (power < threshold); the first on a tie.
        let chosen = list
            .iter()
            .enumerate()
            .filter_map(|(n, e)| match e.kind {
                EffectKind::DamageReduction {
                    amount,
                    power: threshold,
                    ..
                } if power < threshold => Some((n, amount)),
                _ => None,
            })
            .fold(None::<(usize, i32)>, |best, c| match best {
                Some(b) if b.1 >= c.1 => Some(b),
                _ => Some(c),
            })
            .map(|(n, _)| n);
        if let Some((n, e)) = chosen.and_then(|n| list.get(n).map(|e| (n, e)))
            && let EffectKind::DamageReduction {
                amount,
                limit,
                absorbed,
                ..
            } = e.kind
            && total(&left) > 0
        {
            let sum = total(&left);
            let room = if limit > 0 {
                i64::from(limit.saturating_sub(absorbed).max(0))
            } else {
                i64::MAX
            };
            let mut take = sum.min(i64::from(amount.max(0))).min(room);
            let now = absorbed.saturating_add(i32::try_from(take).unwrap_or(0));
            plan.counters.insert(
                n,
                Counter {
                    id: e.id,
                    value: now,
                },
            );
            if limit > 0 && now >= limit {
                depleted.push(e.id);
            }
            for (part, record) in left.iter_mut().zip(plan.parts.iter_mut()) {
                let here = (*part).min(take);
                *part -= here;
                take -= here;
                record.reduction = here;
            }
        }
        for (n, (id, value)) in shields {
            plan.counters.insert(n, Counter { id, value });
        }
        for (record, l) in plan.parts.iter_mut().zip(&left) {
            record.left = (*l).max(0);
        }
        plan.depleted = depleted;
        plan.out = clamp(&left);
        plan
    }

    /// Writes what `plan` (made by [`World::mitigation_plan`] for `target`
    /// on the world as it is now) says: the counters of the target's finite
    /// shields, resistances and reductions, the end of those spent, and
    /// `damage_mitigated`. Returns what is left of each part.
    pub(crate) fn commit_mitigation(
        &mut self,
        target: EntityId,
        plan: &MitigationPlan,
    ) -> Vec<i32> {
        if !plan.ran {
            return plan.out.clone();
        }
        if let Some(list) = self.effects.lists.get_mut(&target) {
            for (n, c) in &plan.counters {
                let Some(e) = list.get_mut(*n).filter(|e| e.id == c.id) else {
                    continue;
                };
                match &mut e.kind {
                    EffectKind::ForceShield { remaining, .. } => *remaining = c.value,
                    EffectKind::DamageResistance { absorbed, .. }
                    | EffectKind::DamageReduction { absorbed, .. } => *absorbed = c.value,
                    _ => {}
                }
            }
        }
        for id in &plan.depleted {
            self.remove_effect_group(target, *id, EffectEnd::Depleted);
        }
        let after = plan.total();
        self.effects.stats.damage_mitigated = self
            .effects
            .stats
            .damage_mitigated
            .saturating_add(plan.start.saturating_sub(after));
        plan.out.clone()
    }
}

#[cfg(test)]
mod tests {
    use cotoroid_protocol::{EffectDuration, EntityId, EntityKind, Facing, Position};

    use crate::effects::EffectKind;
    use crate::effects::remaining::{ShieldRow, ShieldTable};
    use crate::world::World;

    const BLASTER: i32 = 4096;
    const ION: i32 = 128;

    /// A creature with two finite shields, a finite and an unlimited
    /// resistance, a finite reduction and a partial immunity.
    fn guarded() -> (World, EntityId) {
        let mut w = World::new(1);
        w.set_shield_table(ShieldTable::from_rows(vec![
            ShieldRow {
                damage_flags: BLASTER | ION,
                amount: 20,
                permanent: false,
                visual: None,
            },
            ShieldRow {
                damage_flags: BLASTER,
                amount: 5,
                permanent: false,
                visual: None,
            },
        ]));
        let id = w.spawn(
            EntityKind::Creature,
            Position::new(0, 0, 0),
            Facing(0),
            1,
            None,
        );
        assert!(w.set_sheet(id, crate::creature::CreatureSheet::default()));
        for kind in [
            EffectKind::ForceShield {
                shield: 0,
                mask: 0,
                remaining: 0,
                permanent: false,
            },
            EffectKind::ForceShield {
                shield: 1,
                mask: 0,
                remaining: 0,
                permanent: false,
            },
            EffectKind::DamageResistance {
                damage_type: BLASTER,
                amount: 5,
                limit: 8,
                absorbed: 0,
            },
            EffectKind::DamageResistance {
                damage_type: ION,
                amount: 3,
                limit: 0,
                absorbed: 0,
            },
            EffectKind::DamageReduction {
                amount: 4,
                power: 2,
                limit: 10,
                absorbed: 0,
            },
            EffectKind::DamageImmunityIncrease {
                damage_type: ION,
                percent: 25,
            },
        ] {
            w.test_apply_effect(id, kind, EffectDuration::Permanent, 0, None)
                .expect("kept");
        }
        // The second shield replaced the first; put the
        // first back in front of it, as an older save may hold both, so the
        // pass over several shields stays covered.
        let list = w.effects.lists.get_mut(&id).expect("effects");
        let mut first = list[0].clone();
        first.id = 1;
        first.kind = EffectKind::ForceShield {
            shield: 0,
            mask: BLASTER | ION,
            remaining: 20,
            permanent: false,
        };
        list.insert(0, first);
        (w, id)
    }

    fn counters(w: &World, id: EntityId) -> Vec<(u64, i32)> {
        w.effects_of(id)
            .iter()
            .filter_map(|e| match e.kind {
                EffectKind::ForceShield { remaining, .. } => Some((e.id, remaining)),
                EffectKind::DamageResistance { absorbed, .. }
                | EffectKind::DamageReduction { absorbed, .. } => Some((e.id, absorbed)),
                _ => None,
            })
            .collect()
    }

    /// The outcomes the single mitigation pass gave before it was split:
    /// both shields spent by the first part (one listed twice as spent), the
    /// finite resistance and reduction counting down over three hits.
    #[test]
    fn the_split_pass_keeps_the_outcomes_of_the_single_pass() {
        let (mut w, id) = guarded();
        let ids: Vec<u64> = w.effects_of(id).iter().map(|e| e.id).collect();
        let (resist, reduce) = (ids[2], ids[4]);
        // The plan alone changes nothing and says what the pass will do.
        let before = (w.effects_of(id).to_vec(), w.effect_stats().clone());
        let plan = w.mitigation_plan(id, &[(30, BLASTER), (10, ION), (6, 1)], 0);
        assert_eq!(
            (w.effects_of(id).to_vec(), w.effect_stats().clone()),
            before
        );
        assert_eq!(plan.out, vec![0, 1, 6]);
        assert_eq!(plan.spent(), vec![ids[0], ids[1]]);
        let p = plan.parts;
        assert_eq!((p[0].shield, p[0].resistance, p[0].left), (25, 5, 0));
        assert_eq!((p[1].immunity, p[1].resistance, p[1].reduction), (2, 3, 4));
        assert_eq!((p[2].left, p[2].reduction), (6, 0));
        let out = w.mitigate_parts(id, &[(30, BLASTER), (10, ION), (6, 1)], 0);
        assert_eq!(out, vec![0, 1, 6]);
        assert_eq!(
            counters(&w, id),
            vec![(resist, 5), (ids[3], 0), (reduce, 4)]
        );
        assert_eq!(w.effect_stats().damage_mitigated, 39);
        assert_eq!(w.mitigate_parts(id, &[(10, BLASTER)], 0), vec![3]);
        assert_eq!(counters(&w, id), vec![(ids[3], 0), (reduce, 8)]);
        assert_eq!(w.mitigate_parts(id, &[(10, BLASTER)], 0), vec![8]);
        assert_eq!(counters(&w, id), vec![(ids[3], 0)]);
        assert_eq!(w.effect_stats().damage_mitigated, 48);
        // A power at the reduction's threshold passes it.
        assert_eq!(w.mitigate_parts(id, &[(4, ION)], 2), vec![0]);
    }

    /// A shield row with a `resistance` cap gives up that much per hit, and a
    /// `vulnerflags` type drains the pool twice over what it absorbed; the
    /// shield ends when the pool reaches zero, absorbing no more than it held.
    #[test]
    fn a_shield_row_caps_each_hit_and_drains_double_for_vulnerable_types() {
        let mut w = World::new(1);
        w.set_shield_table(
            ShieldTable::from_rows(vec![ShieldRow {
                damage_flags: BLASTER | ION,
                amount: 20,
                permanent: false,
                visual: None,
            }])
            .with_limits(0, 6, ION),
        );
        let id = w.spawn(
            EntityKind::Creature,
            Position::new(0, 0, 0),
            Facing(0),
            1,
            None,
        );
        assert!(w.set_sheet(id, crate::creature::CreatureSheet::default()));
        w.test_apply_effect(
            id,
            EffectKind::ForceShield {
                shield: 0,
                mask: 0,
                remaining: 0,
                permanent: false,
            },
            EffectDuration::Permanent,
            0,
            None,
        )
        .expect("kept");
        let pool = |w: &World| match w.effects_of(id)[0].kind {
            EffectKind::ForceShield { remaining, .. } => remaining,
            _ => -1,
        };
        // A hit of 10 gives up the cap of 6; 4 goes through.
        assert_eq!(w.mitigate_parts(id, &[(10, BLASTER)], 0), vec![4]);
        assert_eq!(pool(&w), 14);
        // A vulnerable type: 6 absorbed, 12 drained.
        assert_eq!(w.mitigate_parts(id, &[(10, ION)], 0), vec![4]);
        assert_eq!(pool(&w), 2);
        // The pool holds 2: only 2 is absorbed, and the shield ends.
        assert_eq!(w.mitigate_parts(id, &[(5, BLASTER)], 0), vec![3]);
        assert!(
            w.effects_of(id)
                .iter()
                .all(|e| !matches!(e.kind, EffectKind::ForceShield { .. }))
        );
    }
}
