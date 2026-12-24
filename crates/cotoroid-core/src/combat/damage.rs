// SPDX-License-Identifier: GPL-3.0-or-later

//! Damage and death (ADR-0022 decision 6).
//!
//! # Damage ([`World::apply_damage`])
//!
//! Damage lowers the current hit points on the creature's sheet (base
//! state, ADR-0019 decision 6):
//!
//! * a creature with its **plot** flag loses nothing (`prevented: Plot`);
//! * with its **minimum-one-hit-point** flag it stops at 1
//!   (`prevented: MinOneHp`; reone `DamageEffect::applyTo`, xoreos
//!   `executeAttack`, KotOR.js `subtractHP`);
//! * hit points never go below 0 (reone);
//! * the target records the source as its last damager, attacker and
//!   hostile actor, and the damage by type;
//! * `Damaged` is emitted; at 0 hit points the creature **dies**,
//!   otherwise its `OnDamaged` is queued due now (the killing blow fires
//!   `OnDeath` and not `OnDamaged`, KotOR.js `onDamaged`).
//!
//! **Difficulty**: the damage sum of a creature in the
//! active party is scaled by the game difficulty after mitigation and before
//! temporary hit points absorb it ([`World::difficulty_adjusted`]); nonparty
//! creatures take it unchanged, and direct hit-point changes are not damage.
//!
//! Damage to an object without a sheet, to a sheet without hit-point data,
//! or to a creature that is already dead is ignored and counted.
//!
//! # Death ([`World::kill`])
//!
//! * The creature's queue is cleared: its interactions are reported
//!   `Cancelled(Death)` and its attacks `ActorDead`; its steer ends with
//!   `SteerStopped { Death }` and any path stops.
//! * `Died` is emitted with the killer, the die animation starts, and the
//!   creature's `OnDeath` is queued due now; the killer is recorded
//!   (`GetLastKiller`).
//! * The creature stays in the world as a corpse (not destroyed): `GetIsDead`
//!   is true, attacks on it end `TargetDead` at their next step,
//!   interactions with it fail `NotAvailable(Dead)`.
//! * A conversation it owns or speaks in is **not** ended (content often
//!   starts one from `OnDeath`); the case is counted
//!   (`deaths_in_conversation`).
//! * Locks are not touched (ADR-0014 decision 5 releases a lock only by its
//!   own rule).

use cotoroid_protocol::{
    AttackEndReason, CancelCause, CoreEvent, DamageCause, DamagePrevented, DeathCause, EntityId,
    PlayContext, ScriptHook, ScriptObject, SteerStopReason,
};

use super::{DIE_ANIMATIONS, bump};
use crate::locomotion::Locomotion;
use crate::world::World;

impl World {
    /// Applies `amount` of damage of `damage_type` to `target` (see the
    /// module docs). Returns whether the target died.
    pub(crate) fn apply_damage(
        &mut self,
        target: EntityId,
        source: Option<EntityId>,
        amount: i32,
        damage_type: i32,
        cause: DamageCause,
    ) -> bool {
        let normal = self.script_constant("DAMAGE_POWER_NORMAL", 0);
        self.apply_damage_powered(target, source, amount, damage_type, normal, cause)
    }

    /// [`World::apply_damage`] with the damage power (`DAMAGE_POWER_*`) of the
    /// source, which decides whether a damage reduction applies.
    pub(crate) fn apply_damage_powered(
        &mut self,
        target: EntityId,
        source: Option<EntityId>,
        amount: i32,
        damage_type: i32,
        power: i32,
        cause: DamageCause,
    ) -> bool {
        self.apply_damage_parts(target, source, &[(amount, damage_type)], power, cause)
    }

    /// The parts of the hit of `actor`'s `action` that lands now with `amount`
    /// in all: the typed parts its roll kept, taken out of
    /// the total, and the rest in the weapon's `damage_type`.
    pub(crate) fn hit_parts(
        &mut self,
        actor: EntityId,
        action: cotoroid_protocol::ActionId,
        off_hand: bool,
        amount: i32,
        damage_type: i32,
    ) -> Vec<(i32, i32)> {
        let now = self.now();
        let typed = self.combat.take_typed(actor, action, off_hand, now);
        let others: i32 = typed.iter().fold(0i32, |s, (_, a)| s.saturating_add(*a));
        let mut parts = vec![(amount.saturating_sub(others).max(0), damage_type)];
        // The kept parts are (type, amount); a hit's parts are (amount, type).
        parts.extend(typed.into_iter().map(|(t, a)| (a, t)));
        parts
    }

    /// Applies a hit of several damage types (the first is the weapon's): each
    /// part passes through immunity and resistance by its own type, the
    /// reductions take what is left of the sum, and the creature loses the
    /// total once. Returns whether the target died.
    pub(crate) fn apply_damage_parts(
        &mut self,
        target: EntityId,
        source: Option<EntityId>,
        parts: &[(i32, i32)],
        power: i32,
        cause: DamageCause,
    ) -> bool {
        self.apply_damage_from(target, source, parts, power, cause, false)
    }

    /// The damage of a bolt sent back to `shooter` (ADR-0022 amendment 42):
    /// its immunity and resistance cut it, its damage reduction does not. It
    /// counts as caused by the shooter itself. Returns whether it died.
    pub(crate) fn apply_returned_damage(
        &mut self,
        shooter: EntityId,
        amount: i32,
        damage_type: i32,
        cause: DamageCause,
    ) -> bool {
        // A reduction only takes damage whose power is below its own.
        let past_reductions = i32::MAX;
        self.apply_damage_from(
            shooter,
            Some(shooter),
            &[(amount, damage_type)],
            past_reductions,
            cause,
            true,
        )
    }

    /// [`World::apply_damage_parts`]; `returned` for a creature's own bolt sent
    /// back to it, which makes it its own last damager, leaves its last
    /// attacker alone and clears its last hostile actor.
    fn apply_damage_from(
        &mut self,
        target: EntityId,
        source: Option<EntityId>,
        parts: &[(i32, i32)],
        power: i32,
        cause: DamageCause,
        returned: bool,
    ) -> bool {
        let damage_type = parts.first().map_or(0, |p| p.1);
        let amount: i32 = parts.iter().fold(0i32, |s, p| s.saturating_add(p.0));
        // A door or placeable with hit points takes the hit by its own rule
        // (ADR-0030).
        if let Some(destroyed) = self.damage_object(target, source, amount, damage_type, cause) {
            return destroyed;
        }
        // A party member takes no damage during a
        // conversation, from any source; no event, no `OnDamaged`.
        if self.party_shielded(target) {
            bump(&mut self.combat.stats.conversation_party, "damage_shielded");
            return false;
        }
        let tick = self.tick();
        self.perception.discovered.insert(target);
        if let Some(src) = source {
            self.perception.discovered.insert(src);
        }
        let Some(sheet) = self.sheet(target) else {
            self.combat.stats.damage_ignored += 1;
            return false;
        };
        if sheet.max_hit_points <= 0 {
            self.combat.stats.damage_ignored += 1;
            return false;
        }
        if sheet.is_dead() {
            self.combat.stats.damage_to_dead += 1;
            return false;
        }
        let (plot, min_one, before) = (sheet.plot, sheet.min_one_hp, sheet.hit_points);
        // damage immunity, resistance and reduction.
        let mitigated = self.mitigate_parts(target, parts, power);
        let amount: i32 = mitigated.iter().fold(0i32, |s, a| s.saturating_add(*a));
        // the difficulty scales what an active-party
        // creature takes, after mitigation and before temporary hit points.
        let amount = self.difficulty_adjusted(target, amount);
        let floor = if min_one { 1 } else { 0 };
        let (after, prevented) = if plot {
            (before, Some(DamagePrevented::Plot))
        } else {
            let raw = before.saturating_sub(amount);
            if raw < floor {
                (
                    floor.min(before),
                    min_one.then_some(DamagePrevented::MinOneHp),
                )
            } else {
                (raw, None)
            }
        };
        if let Some(s) = self.sheet_mut(target) {
            s.hit_points = after;
        }
        let applied = before.saturating_sub(after).max(0);
        // Temporary hit points are spent first (ADR-0026).
        self.spend_temporary_hit_points(target, applied);
        {
            let stats = &mut self.combat.stats;
            stats.damage_events += 1;
            stats.damage_applied = stats.damage_applied.saturating_add(i64::from(applied));
            if let Some(p) = prevented {
                bump(
                    &mut stats.prevented,
                    match p {
                        DamagePrevented::Plot => "plot",
                        DamagePrevented::MinOneHp => "min_one_hp",
                        _ => "other",
                    },
                );
            }
        }
        {
            let c = self.combatant_mut(target);
            if let Some(s) = source {
                c.last_damager = Some(s);
                if returned {
                    c.last_hostile_actor = None;
                } else {
                    c.last_attacker = Some(s);
                    c.last_hostile_actor = Some(s);
                }
            }
            c.damage_by_type.clear();
            for (part, left) in parts.iter().zip(&mitigated) {
                *c.damage_by_type.entry(part.1).or_insert(0) += *left;
            }
            c.total_damage = amount;
        }
        self.out.push(CoreEvent::Damaged {
            tick,
            target,
            source,
            cause,
            amount,
            damage_type,
            applied,
            prevented,
            hit_points: after,
        });
        let dead = self
            .sheet(target)
            .is_some_and(crate::creature::CreatureSheet::is_dead);
        if dead {
            self.kill(target, source, DeathCause::Damage);
        } else if amount > 0 {
            // The run of a returned bolt names no attacker of its own.
            let by = source.filter(|_| !returned);
            self.queue_assault_hook(target, ScriptHook::Damaged, by);
        }
        dead
    }

    /// The damage `target` takes at the current
    /// difficulty: `floor(amount * permille / 1000)` for a creature in the
    /// active party, `amount` unchanged for anyone else, at Normal, and when the
    /// content has no multiplier (neutral 1.0). The multiplier is the
    /// per-mille of `difficultyopt.2da` row Easy 0, Normal 1, Difficult 2, read
    /// through the rules tables; integer arithmetic only (ADR-0006).
    ///
    /// Provisional: research gives no rule for a hit that floors to 0 (1
    /// damage on Easy); the floor is kept and the hit then does 0.
    fn difficulty_adjusted(&mut self, target: EntityId, amount: i32) -> i32 {
        if amount <= 0 || self.settings.difficulty.is_normal() || !self.control.in_party(target) {
            return amount;
        }
        let permille = self
            .rules
            .as_deref()
            .map_or(cotoroid_rules::NEUTRAL_PERMILLE, |r| {
                r.difficulty.permille(self.settings.difficulty.table_row())
            });
        let scaled = i64::from(amount) * i64::from(permille) / 1000;
        let scaled = i32::try_from(scaled).unwrap_or(i32::MAX);
        if scaled != amount {
            let stats = &mut self.combat.stats;
            stats.damage_difficulty_adjusted = stats.damage_difficulty_adjusted.saturating_add(1);
        }
        scaled
    }

    /// `EffectDeath`: kills `target` unless its plot or minimum-one-hit-point
    /// flag prevents it (counted). Returns whether it died.
    pub(crate) fn apply_death_effect(
        &mut self,
        target: EntityId,
        source: Option<EntityId>,
    ) -> bool {
        let Some(sheet) = self.sheet(target) else {
            self.combat.stats.damage_ignored += 1;
            return false;
        };
        if sheet.max_hit_points <= 0 {
            self.combat.stats.damage_ignored += 1;
            return false;
        }
        if sheet.is_dead() {
            self.combat.stats.damage_to_dead += 1;
            return false;
        }
        if sheet.plot || sheet.min_one_hp {
            self.combat.stats.deaths_prevented += 1;
            return false;
        }
        if let Some(s) = self.sheet_mut(target) {
            s.hit_points = 0;
        }
        if let Some(s) = source {
            let c = self.combatant_mut(target);
            c.last_attacker = Some(s);
            c.last_hostile_actor = Some(s);
        }
        self.kill(target, source, DeathCause::Effect);
        true
    }

    /// A creature dies (see the module docs).
    pub(crate) fn kill(&mut self, target: EntityId, killer: Option<EntityId>, cause: DeathCause) {
        let tick = self.tick();
        self.combat.stats.deaths += 1;
        if let PlayContext::Conversation { owner, speaker } = self.control.context()
            && (owner == ScriptObject::Entity(target) || speaker == Some(target))
        {
            self.combat.stats.deaths_in_conversation += 1;
        }
        self.cancel_interactions(target, CancelCause::Death);
        self.combat.cancel_reactions_for(target);
        self.report_attacks(target, AttackEndReason::ActorDead, |_| true);
        self.drop_orders(target, cotoroid_protocol::OrderDropReason::ActorDead);
        if let Some(o) = self
            .script
            .as_deref_mut()
            .and_then(|s| s.objects.get_mut(&target))
        {
            o.actions.clear();
        }
        self.replace_locomotion(target, Locomotion::Idle, Some(SteerStopReason::Death));
        {
            let c = self.combatant_mut(target);
            c.killer = killer;
            c.combat_until = None;
        }
        self.out.push(CoreEvent::Died {
            tick,
            entity: target,
            killer,
            cause,
        });
        // Poison and the other harmful lasting effects end with the life.
        self.clear_effects_at_death(target);
        self.note_player_death(target);
        self.award_kill_experience(target, killer);
        let die = self.die_animation(target);
        self.out.push(CoreEvent::AnimationStarted {
            tick,
            entity: target,
            animation: die.0,
            looping: false,
            speed_milli: 1000,
            ticks: Some(die.1),
        });
        self.queue_hook(target, ScriptHook::Death);
        // The body fades (ADR-0025 amendment 6).
        self.queue_corpse_fade(target, die.1);
    }

    /// The die animation of `target`'s model and its length in ticks (one
    /// second when the model does not have it).
    fn die_animation(&self, target: EntityId) -> (String, u64) {
        let model = self
            .script
            .as_deref()
            .and_then(|s| s.animations.get(&target));
        model
            .and_then(|m| {
                DIE_ANIMATIONS.iter().find_map(|n| {
                    m.length(n).map(|l| {
                        (
                            (*n).to_owned(),
                            crate::script::animation::scaled_ticks(l, 1000),
                        )
                    })
                })
            })
            .unwrap_or_else(|| {
                (
                    DIE_ANIMATIONS
                        .first()
                        .copied()
                        .unwrap_or_default()
                        .to_owned(),
                    crate::script::animation::UNAVAILABLE_ANIMATION_TICKS,
                )
            })
    }
}
