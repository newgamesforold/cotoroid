// SPDX-License-Identifier: GPL-3.0-or-later

//! Attack resolution (ADR-0022 decision 4): the d20 against the defence,
//! the critical threat and its confirmation, and the damage, as pure
//! integer arithmetic over the combat dice in one fixed draw order.
//!
//! # The draw order (one attack)
//!
//! 1. the attack d20;
//! 2. only for a hit whose natural roll threatens: the confirmation d20;
//! 3. only for a hit: the weapon's damage dice, one after the other;
//! 4. only for a hit whose weapon carries item-property dice ([`ExtraDamage`]): those dice, in the order the weapon lists them; the
//!    ones that act only on a critical are drawn only for a confirmed one.
//!
//! A miss draws one die, a hit without a threat `1 + dice`, a threat
//! `2 + dice`, and a weapon with no property dice draws nothing more.
//! Rounds resolve in the action phase in handle order (ADR-0012), so a
//! replay draws the same faces for the same attacks.
//!
//! # The rules
//!
//! * A natural 1 misses and a natural 20 hits; otherwise the attack hits
//!   when `d20 + bonus >= defence` (reone `determineAttackResult`; KotOR.js
//!   needs `>`).
//! * A hit threatens a critical when the natural roll is in the weapon's
//!   threat range; the threat is confirmed when the second d20 plus the
//!   same bonus reaches the defence (reone; KotOR.js has no confirmation).
//! * Damage is the dice plus the damage modifiers, at least 1 (reone
//!   `getDamageEffects`), multiplied by the critical multiplier on a
//!   confirmed critical (both references multiply rather than roll again).
//! * Item-property dice that act on every hit (a
//!   damage bonus of dice, against a racial or alignment group) are rolled
//!   and enter the damage as one modifier of source `Effect`, so the
//!   multiplier applies to them as to the flat bonuses. Dice that act only
//!   on a confirmed critical (massive criticals) are rolled after the
//!   multiplier and added to its result unmultiplied; they are listed as a
//!   modifier too, so for such a hit `DamageRoll::total` is the formula
//!   above plus that modifier, not the formula over every modifier.
//! * [`BonusDamage`] rolls after the item-property
//!   dice above, in the order the weapon lists them. A bonus keeps its own
//!   damage type: a part of another type than the weapon's lands as its own
//!   component (`Resolution::typed`), so resistance and immunity read that
//!   type. A flat amount is added once, never multiplied. Dice are rolled once
//!   on a hit and once per critical multiplier on a confirmed critical; the
//!   critical-only kind (massive criticals) is rolled once, only for a
//!   confirmed critical, outside the multiplier.
//! * A target immune to critical hits takes a threatened
//!   critical as an ordinary hit; the confirmation is still drawn.

use cotoroid_protocol::{DamageRoll, Modifier, ModifierSource};

use super::dice::CombatDice;
use super::weapon::WeaponProfile;
use crate::effects::rules::AttackEffects;

/// The d20.
pub const D20: u32 = 20;

/// The outcome of one attack, before the damage lands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolution {
    /// The natural d20.
    pub roll: u32,
    /// The attack bonus.
    pub bonus: i32,
    /// The defence.
    pub defence: i32,
    /// Hits.
    pub hit: bool,
    /// Threatens a critical (a hit only).
    pub threat: bool,
    /// The confirmation d20.
    pub confirm_roll: Option<u32>,
    /// Confirmed critical.
    pub critical: bool,
    /// The damage of a hit.
    pub damage: Option<DamageRoll>,
    /// The parts of `damage.total` that are of another
    /// damage type than the weapon's: type and amount. The rest of the total
    /// is of the weapon's type.
    pub typed: Vec<(i32, i32)>,
    /// The defender's deflection stopped the attack. The
    /// deflection is decided before the defence, so a deflected attack never hits.
    pub deflected: bool,
    /// With `deflected`: the deflection succeeded by DC+6 or more (or was an
    /// assured one with a nonzero parameter), so the result is deflected (9);
    /// otherwise it is parried (8).
    pub deflected_hard: bool,
    /// With `deflected_hard`: the parts, each `(amount, damage type)`, of the
    /// ordinary, non-critical hit the bolt would have been on the defender,
    /// the weapon's own type first. Empty otherwise.
    pub returned: Vec<(i32, i32)>,
}

/// The sum of a modifier list.
#[must_use]
pub fn sum(modifiers: &[Modifier]) -> i32 {
    modifiers
        .iter()
        .fold(0i32, |s, m| s.saturating_add(m.value))
}

/// Whether `natural + bonus` reaches `defence` (at least).
#[must_use]
pub fn reaches(natural: u32, bonus: i32, defence: i32) -> bool {
    i64::from(natural) + i64::from(bonus) >= i64::from(defence)
}

/// Whether a natural d20 hits before any effect: a 1 misses, a 20 hits,
/// the rest compare. The one place the rule is written, for the roll and
/// for the preview.
#[must_use]
pub fn natural_hits(natural: u32, bonus: i32, defence: i32) -> bool {
    natural == D20 || (natural != 1 && reaches(natural, bonus, defence))
}

/// Whether a deflection d20 plus `extra` meets the
/// attacker's d20 plus its attack bonus. A tie is the defender's.
fn beats(deflection: u32, extra: i32, natural: u32, bonus: i32) -> bool {
    i64::from(deflection) + i64::from(extra) >= i64::from(natural) + i64::from(bonus)
}

/// How many of the 20 faces of a deflection roll fail against `natural`.
fn undeflected(natural: u32, bonus: i32, effects: &AttackEffects) -> u32 {
    effects.deflection.map_or(D20, |extra| {
        (1..=D20)
            .filter(|d| !beats(*d, extra, natural, bonus))
            .fold(0, |n, _| n + 1)
    })
}

/// The damage of a hit: the dice and the modifiers, at least 1, times the
/// critical multiplier. The one place the rule is written, for the roll and
/// for the preview's range.
#[must_use]
pub fn damage_total(rolled: i64, damage_modifiers: &[Modifier], multiplier: u32) -> i32 {
    let base = rolled
        .saturating_add(i64::from(sum(damage_modifiers)))
        .max(1);
    let total = base.saturating_mul(i64::from(multiplier));
    i32::try_from(total.clamp(1, i64::from(i32::MAX))).unwrap_or(i32::MAX)
}

/// Dice an item property adds to the damage of a hit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExtraDamage {
    /// How many dice.
    pub count: u32,
    /// Faces of each.
    pub sides: u32,
    /// Acts only on a confirmed critical, and is not multiplied.
    pub critical_only: bool,
}

impl ExtraDamage {
    /// The least and most the dice add.
    #[must_use]
    pub fn range(&self) -> (i64, i64) {
        let n = i64::from(self.count.min(cotoroid_rules::MAX_DICE));
        (n, n.saturating_mul(i64::from(self.sides)))
    }
}

/// A damage bonus of a weapon property that keeps its
/// own damage type and is not multiplied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BonusDamage {
    /// The damage type; 0 is the weapon's own.
    pub damage_type: i32,
    /// A flat amount, added once.
    pub flat: i32,
    /// Dice (count, faces): rolled once on a hit, once per critical
    /// multiplier on a confirmed critical (once for a critical-only bonus).
    pub dice: Option<(u32, u32)>,
    /// Acts only on a confirmed critical, once, outside the multiplier.
    pub on_critical_only: bool,
}

/// The most times a bonus die is rolled for one critical (a sanity bound).
const MAX_MULTIPLIER_ROLLS: u32 = 16;

impl BonusDamage {
    /// How many times its dice are rolled.
    fn rolls(&self, multiplier: u32, critical: bool) -> u32 {
        if critical && !self.on_critical_only {
            multiplier.clamp(1, MAX_MULTIPLIER_ROLLS)
        } else {
            1
        }
    }

    /// The least and most it adds on a hit (`critical`: a confirmed critical
    /// of `multiplier`).
    #[must_use]
    pub fn range(&self, multiplier: u32, critical: bool) -> (i64, i64) {
        if self.on_critical_only && !critical {
            return (0, 0);
        }
        let times = i64::from(self.rolls(multiplier, critical));
        let flat = i64::from(self.flat);
        let (lo, hi) = self.dice.map_or((0, 0), |(count, sides)| {
            let n = i64::from(count.min(cotoroid_rules::MAX_DICE));
            (n, n.saturating_mul(i64::from(sides.max(1))))
        });
        (
            flat + lo.saturating_mul(times),
            flat + hi.saturating_mul(times),
        )
    }
}

/// The odds of one attack, worked out exactly over the twenty faces of the
/// d20 with the same rules as [`resolve_with`] and without drawing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Odds {
    /// The chance to hit, whole per cent (nearest).
    pub hit_percent: u32,
    /// The lowest natural d20 that hits before the effects (2 to 20).
    pub needed_roll: u32,
    /// The chance of a confirmed critical, whole per cent (nearest).
    pub critical_percent: u32,
    /// The damage of a hit, least and most.
    pub damage: (i32, i32),
    /// The damage of a confirmed critical, least and most.
    pub critical_damage: (i32, i32),
    /// (ADR-0056) The exact chance to hit, out of [`HIT_WEIGHT_SCALE`]:
    /// `hit_percent` before rounding.
    pub hit_weight: u32,
    /// (ADR-0056) The exact chance of a confirmed critical, out of
    /// [`CRITICAL_WEIGHT_SCALE`]: `critical_percent` before rounding (0 for a
    /// target immune to criticals).
    pub critical_weight: u32,
}

/// The scale of [`Odds::hit_weight`]: per cent times the twenty faces.
pub const HIT_WEIGHT_SCALE: u32 = 100 * D20;

/// The scale of [`Odds::critical_weight`]: [`HIT_WEIGHT_SCALE`] times the
/// twenty faces of the confirmation roll.
pub const CRITICAL_WEIGHT_SCALE: u32 = HIT_WEIGHT_SCALE * D20;

/// [`Odds`] of an attack with `weapon`; consumes nothing.
#[must_use]
pub fn odds(
    weapon: &WeaponProfile,
    bonus_modifiers: &[Modifier],
    defence_modifiers: &[Modifier],
    damage_modifiers: &[Modifier],
    effects: &AttackEffects,
) -> Odds {
    odds_with(
        weapon,
        bonus_modifiers,
        defence_modifiers,
        damage_modifiers,
        effects,
        &[],
    )
}

/// [`odds`] for a weapon whose properties add dice (`extra`).
#[must_use]
pub fn odds_with(
    weapon: &WeaponProfile,
    bonus_modifiers: &[Modifier],
    defence_modifiers: &[Modifier],
    damage_modifiers: &[Modifier],
    effects: &AttackEffects,
    extra: &[ExtraDamage],
) -> Odds {
    odds_full(
        weapon,
        bonus_modifiers,
        defence_modifiers,
        damage_modifiers,
        effects,
        extra,
        &[],
    )
}

/// [`odds_with`] for a weapon whose properties also add typed bonuses.
#[must_use]
pub fn odds_full(
    weapon: &WeaponProfile,
    bonus_modifiers: &[Modifier],
    defence_modifiers: &[Modifier],
    damage_modifiers: &[Modifier],
    effects: &AttackEffects,
    extra: &[ExtraDamage],
    bonuses: &[BonusDamage],
) -> Odds {
    let effects = &effects.for_weapon(weapon.damage_type);
    let bonus = sum(bonus_modifiers);
    let defence = sum(defence_modifiers);
    let miss = u32::try_from(effects.miss_percent.clamp(0, 100)).unwrap_or(0);
    // The weight of a face out of 100: it is not deflected, it hits and the
    // miss chance spares it.
    let weight = |natural: u32| -> u32 {
        if effects.deflected {
            0
        } else if effects.assured {
            100 * undeflected(natural, bonus, effects) / D20
        } else if natural_hits(natural, bonus, defence) {
            (100 - miss) * undeflected(natural, bonus, effects) / D20
        } else {
            0
        }
    };
    // A form's confirmation bonus counts on the second d20
    // only.
    let confirm_bonus = bonus.saturating_add(effects.confirm_bonus);
    let confirms = (1..=D20)
        .filter(|c| reaches(*c, confirm_bonus, defence))
        .count();
    let confirms = u32::try_from(confirms).unwrap_or(0);
    let (mut hit, mut crit) = (0u32, 0u32);
    for natural in 1..=D20 {
        let w = weight(natural);
        hit += w;
        if weapon.threatens(natural) {
            crit += w * confirms;
        }
    }
    let needed_roll = (2..=D20)
        .find(|n| natural_hits(*n, bonus, defence))
        .unwrap_or(D20);
    let dice = i64::from(weapon.dice.min(cotoroid_rules::MAX_DICE));
    let dice = dice.saturating_mul(i64::from(weapon.base_factor.max(1)));
    let (mut low, mut high) = (dice, dice.saturating_mul(i64::from(weapon.sides)));
    let (mut crit_low, mut crit_high) = (0i64, 0i64);
    for e in extra {
        let (lo, hi) = e.range();
        if e.critical_only {
            crit_low += lo;
            crit_high += hi;
        } else {
            low += lo;
            high += hi;
        }
    }
    let multiplier = weapon.multiplier.max(1);
    let immune = effects.critical_immune;
    // The typed bonuses, unmultiplied, on a hit and on a
    // confirmed critical.
    let (mut hit_low, mut hit_high, mut bonus_crit_low, mut bonus_crit_high) = (0, 0, 0, 0);
    for b in bonuses {
        let (lo, hi) = b.range(multiplier, false);
        hit_low += lo;
        hit_high += hi;
        let (lo, hi) = b.range(multiplier, true);
        bonus_crit_low += lo;
        bonus_crit_high += hi;
    }
    let clamp32 = |v: i64| i32::try_from(v.clamp(0, i64::from(i32::MAX))).unwrap_or(i32::MAX);
    let on_hit = |rolled: i64, bonus: i64| {
        damage_total(rolled, damage_modifiers, 1).saturating_add(clamp32(bonus))
    };
    let on_crit = |rolled: i64, extra: i64, bonus: i64, bonus_hit: i64| {
        if immune {
            on_hit(rolled, bonus_hit)
        } else {
            damage_total(rolled, damage_modifiers, multiplier)
                .saturating_add(clamp32(extra))
                .saturating_add(clamp32(bonus))
        }
    };
    Odds {
        hit_percent: (hit + D20 / 2) / D20,
        needed_roll,
        critical_percent: if immune {
            0
        } else {
            (crit * 100 + 20_000) / 40_000
        },
        damage: (on_hit(low, hit_low), on_hit(high, hit_high)),
        critical_damage: (
            on_crit(low, crit_low, bonus_crit_low, hit_low),
            on_crit(high, crit_high, bonus_crit_high, hit_high),
        ),
        hit_weight: hit,
        critical_weight: if immune { 0 } else { crit },
    }
}

/// Resolves one attack with `weapon`, drawing from `dice` in the order of
/// the module docs.
pub fn resolve(
    dice: &mut CombatDice,
    weapon: &WeaponProfile,
    bonus_modifiers: &[Modifier],
    defence_modifiers: &[Modifier],
    damage_modifiers: &[Modifier],
) -> Resolution {
    resolve_with(
        dice,
        weapon,
        bonus_modifiers,
        defence_modifiers,
        damage_modifiers,
        &AttackEffects::default(),
    )
}

/// [`resolve`] with the effects on the attack: an assured hit
/// hits whatever the roll; a deflected attack misses whatever the roll; a hit
/// with a miss chance draws one d100 right after the attack d20 and misses
/// when it is at most the chance. With no effect the draws are exactly
/// [`resolve`]'s.
pub fn resolve_with(
    dice: &mut CombatDice,
    weapon: &WeaponProfile,
    bonus_modifiers: &[Modifier],
    defence_modifiers: &[Modifier],
    damage_modifiers: &[Modifier],
    effects: &AttackEffects,
) -> Resolution {
    resolve_with_extra(
        dice,
        weapon,
        bonus_modifiers,
        defence_modifiers,
        damage_modifiers,
        effects,
        &[],
    )
}

/// [`resolve_with`] for a weapon whose properties add dice (`extra`, drawn
/// after the weapon's own dice; see the module docs).
pub fn resolve_with_extra(
    dice: &mut CombatDice,
    weapon: &WeaponProfile,
    bonus_modifiers: &[Modifier],
    defence_modifiers: &[Modifier],
    damage_modifiers: &[Modifier],
    effects: &AttackEffects,
    extra: &[ExtraDamage],
) -> Resolution {
    resolve_full(
        dice,
        weapon,
        bonus_modifiers,
        defence_modifiers,
        damage_modifiers,
        effects,
        extra,
        &[],
    )
}

/// [`resolve_with_extra`] for a weapon whose properties also add typed
/// bonuses (`bonuses`, drawn after `extra`; see the module docs).
#[allow(clippy::too_many_arguments)]
pub fn resolve_full(
    dice: &mut CombatDice,
    weapon: &WeaponProfile,
    bonus_modifiers: &[Modifier],
    defence_modifiers: &[Modifier],
    damage_modifiers: &[Modifier],
    effects: &AttackEffects,
    extra: &[ExtraDamage],
    bonuses: &[BonusDamage],
) -> Resolution {
    let effects = &effects.for_weapon(weapon.damage_type);
    let bonus = sum(bonus_modifiers);
    let defence = sum(defence_modifiers);
    let roll = dice.roll(D20);
    // Deflection comes before the Defence, the
    // threat and the confirmation, and a success ends the attack. The roll
    // is drawn only for a defender who may attempt it.
    // A success is parried (8) from DC to DC+5 and deflected (9) from DC+6.
    let rolled_margin = if effects.deflected {
        None
    } else {
        effects.deflection.and_then(|extra| {
            let margin =
                i64::from(dice.roll(D20)) + i64::from(extra) - i64::from(roll) - i64::from(bonus);
            (margin >= 0).then_some(margin)
        })
    };
    let deflected = effects.deflected || rolled_margin.is_some();
    let deflected_hard =
        (effects.deflected && effects.deflected_hard) || rolled_margin.is_some_and(|m| m >= 6);
    let mut hit = !deflected && (effects.assured || natural_hits(roll, bonus, defence));
    if hit && effects.miss_percent > 0 && !effects.assured {
        let chance = u32::try_from(effects.miss_percent.clamp(0, 100)).unwrap_or(0);
        if dice.roll(100) <= chance {
            hit = false;
        }
    }
    let threat = hit && weapon.threatens(roll);
    let confirm_roll = threat.then(|| dice.roll(D20));
    let confirm_bonus = bonus.saturating_add(effects.confirm_bonus);
    let critical = confirm_roll.is_some_and(|c| reaches(c, confirm_bonus, defence))
        && !effects.critical_immune;
    let (damage, typed) = if hit {
        let (damage, typed) = roll_damage(dice, weapon, damage_modifiers, extra, bonuses, critical);
        (Some(damage), typed)
    } else {
        (None, Vec::new())
    };
    // A bolt sent back carries what an ordinary hit would have done. The dice
    // are drawn for that result alone, last, so nothing else moves.
    let returned = if deflected_hard {
        let (damage, typed) = roll_damage(dice, weapon, damage_modifiers, extra, bonuses, false);
        let others = typed.iter().fold(0i32, |s, (_, a)| s.saturating_add(*a));
        let mut parts = vec![(
            damage.total.saturating_sub(others).max(0),
            damage.damage_type,
        )];
        parts.extend(typed.into_iter().map(|(t, a)| (a, t)));
        parts
    } else {
        Vec::new()
    };
    Resolution {
        roll,
        bonus,
        defence,
        hit,
        threat,
        confirm_roll,
        critical,
        damage,
        typed,
        deflected,
        deflected_hard,
        returned,
    }
}

/// The damage roll of a hit: the weapon's dice, then the property dice, then
/// the typed bonuses. Returns the roll and the parts of its total that are of
/// another damage type than the weapon's, each `(type, amount)`.
fn roll_damage(
    dice: &mut CombatDice,
    weapon: &WeaponProfile,
    damage_modifiers: &[Modifier],
    extra: &[ExtraDamage],
    bonuses: &[BonusDamage],
    critical: bool,
) -> (DamageRoll, Vec<(i32, i32)>) {
    let mut typed: Vec<(i32, i32)> = Vec::new();
    let faces: Vec<u32> = (0..weapon.dice.min(cotoroid_rules::MAX_DICE))
        .map(|_| dice.roll(weapon.sides))
        .collect();
    let rolled = faces
        .iter()
        .fold(0i64, |s, f| s.saturating_add(i64::from(*f)));
    let multiplier = if critical {
        weapon.multiplier.max(1)
    } else {
        1
    };
    let (mut every_hit, mut on_critical) = (0i64, 0i64);
    for e in extra {
        if e.critical_only && !critical {
            continue;
        }
        let n = e.count.min(cotoroid_rules::MAX_DICE);
        let sum = (0..n).fold(0i64, |s, _| {
            s.saturating_add(i64::from(dice.roll(e.sides.max(1))))
        });
        if e.critical_only {
            on_critical = on_critical.saturating_add(sum);
        } else {
            every_hit = every_hit.saturating_add(sum);
        }
    }
    // The typed bonuses: never multiplied; their dice are
    // rolled once per critical multiplier on a confirmed critical.
    let mut unmultiplied: Vec<i64> = Vec::new();
    for b in bonuses {
        if b.on_critical_only && !critical {
            continue;
        }
        let mut amount = i64::from(b.flat);
        if let Some((count, sides)) = b.dice {
            for _ in 0..b.rolls(weapon.multiplier.max(1), critical) {
                for _ in 0..count.min(cotoroid_rules::MAX_DICE) {
                    amount = amount.saturating_add(i64::from(dice.roll(sides.max(1))));
                }
            }
        }
        if amount == 0 {
            continue;
        }
        unmultiplied.push(amount);
        if b.damage_type == 0 || b.damage_type == weapon.damage_type {
            // The weapon's own type: part of the total, no separate part.
        } else if let Some(part) = typed.iter_mut().find(|(t, _)| *t == b.damage_type) {
            part.1 = part
                .1
                .saturating_add(i32::try_from(amount).unwrap_or(i32::MAX));
        } else {
            typed.push((b.damage_type, i32::try_from(amount).unwrap_or(i32::MAX)));
        }
    }
    let mut modifiers = damage_modifiers.to_vec();
    // A balanced creature's dice count `base_factor` times: the
    // rest of the product stands beside the faces as a bonus.
    let repeated = rolled.saturating_mul(i64::from(weapon.base_factor.max(1)) - 1);
    if repeated != 0 {
        modifiers.push(Modifier {
            source: ModifierSource::Effect,
            value: i32::try_from(repeated).unwrap_or(i32::MAX),
        });
    }
    if every_hit != 0 {
        modifiers.push(Modifier {
            source: ModifierSource::Effect,
            value: i32::try_from(every_hit).unwrap_or(i32::MAX),
        });
    }
    // The multiplied modifiers end here; the critical-only dice and the
    // typed bonuses follow, unmultiplied.
    let multiplied = modifiers.len();
    let mut after = on_critical;
    if on_critical != 0 {
        modifiers.push(Modifier {
            source: ModifierSource::Effect,
            value: i32::try_from(on_critical).unwrap_or(i32::MAX),
        });
    }
    for amount in &unmultiplied {
        after = after.saturating_add(*amount);
        modifiers.push(Modifier {
            source: ModifierSource::Effect,
            value: i32::try_from(*amount).unwrap_or(i32::MAX),
        });
    }
    let total = damage_total(rolled, &modifiers[..multiplied], multiplier)
        .saturating_add(i32::try_from(after).unwrap_or(i32::MAX));
    let roll = DamageRoll {
        dice: faces,
        sides: weapon.sides,
        modifiers,
        multiplier,
        total,
        damage_type: weapon.damage_type,
    };
    (roll, typed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_protocol::{ModifierSource, WeaponSource};

    fn m(value: i32) -> Vec<Modifier> {
        vec![Modifier {
            source: ModifierSource::BaseAttackBonus,
            value,
        }]
    }

    fn forced(faces: &[u32]) -> CombatDice {
        let mut d = CombatDice::new(0);
        d.force(faces.iter().copied());
        d
    }

    fn sword() -> WeaponProfile {
        WeaponProfile {
            source: WeaponSource::Test,
            dice: 2,
            sides: 6,
            damage_type: 4,
            threat: 2,
            multiplier: 3,
            ranged: false,
            range_mm: 2_000,
            gap_mm: None,
            base_factor: 1,
        }
    }

    fn may_deflect(extra: i32) -> AttackEffects {
        AttackEffects {
            deflection: Some(extra),
            ..AttackEffects::default()
        }
    }

    fn roll(faces: &[u32], bonus: i32, fx: &AttackEffects) -> (Resolution, u64) {
        let w = sword();
        let mut d = forced(faces);
        let r = resolve_with(&mut d, &w, &m(bonus), &m(10), &[], fx);
        (r, d.draws())
    }

    #[test]
    fn a_deflection_meets_the_attack_total_and_a_tie_is_the_defenders() {
        // The attacker's 12 + 3 = 15; the deflection 10 + 5 ties it.
        let (r, draws) = roll(&[12, 10], 3, &may_deflect(5));
        assert!(!r.hit && r.damage.is_none());
        assert_eq!(draws, 2, "no Defence roll, threat or damage follows");
        // One short: the attack goes on to the Defence and hits.
        let (r, _) = roll(&[12, 9, 4, 4], 3, &may_deflect(5));
        assert!(r.hit);
    }

    #[test]
    fn a_deflection_is_parried_up_to_five_over_the_difficulty_and_deflected_from_six() {
        // The attacker's 12 + 3 = 15; deflection d20 + 5.
        for (face, parried) in [(10, true), (15, true), (16, false), (20, false)] {
            let (r, _) = roll(&[12, face], 3, &may_deflect(5));
            assert!(r.deflected && !r.hit, "face {face}");
            assert_eq!(r.deflected_hard, !parried, "face {face}");
        }
        let (r, _) = roll(&[12, 9, 4, 4], 3, &may_deflect(5));
        assert!(
            !r.deflected && !r.deflected_hard,
            "a failed roll is no deflection"
        );
    }

    #[test]
    fn only_a_deflected_bolt_rolls_damage_to_send_back_and_never_a_critical_one() {
        // Parried: no die after the deflection.
        let (r, draws) = roll(&[12, 10], 3, &may_deflect(5));
        assert!(r.deflected && r.returned.is_empty());
        assert_eq!(draws, 2);
        // Deflected, from a natural 20: the two dice once, unmultiplied.
        let (r, draws) = roll(&[20, 20, 4, 5], 3, &may_deflect(20));
        assert!(r.deflected_hard && !r.critical && r.damage.is_none());
        assert_eq!((r.returned, draws), (vec![(9, 4)], 4));
        // A hit sends nothing back.
        let (r, _) = roll(&[12, 1, 4, 4], 3, &may_deflect(0));
        assert!(r.hit && r.returned.is_empty());
    }

    #[test]
    fn an_assured_deflection_is_parried_or_deflected_by_its_parameter() {
        for hard in [false, true] {
            let fx = AttackEffects {
                deflected: true,
                deflected_hard: hard,
                ..AttackEffects::default()
            };
            let (r, draws) = roll(&[12], 3, &fx);
            assert!(r.deflected && !r.hit);
            assert_eq!(r.deflected_hard, hard);
            // No deflection roll; a bolt sent back rolls its two damage dice.
            assert_eq!(draws, if hard { 3 } else { 1 });
        }
    }

    #[test]
    fn a_natural_twenty_only_adds_twenty_to_the_difficulty() {
        let (r, _) = roll(&[20, 20], 0, &may_deflect(0));
        assert!(!r.hit, "20 meets 20");
    }

    #[test]
    fn no_roll_is_drawn_for_a_defender_who_may_not_attempt_it() {
        let (r, draws) = roll(&[8], 0, &AttackEffects::default());
        assert!(!r.hit);
        assert_eq!(draws, 1);
    }

    #[test]
    fn only_a_bolt_of_the_named_damage_type_is_deflected() {
        let energy_only = AttackEffects {
            deflectable: 4096,
            ..may_deflect(100)
        };
        let assured = AttackEffects {
            deflected: true,
            deflection: None,
            ..energy_only
        };
        for (damage_type, deflects) in [(4096, true), (2048, false), (1024, false)] {
            assert_eq!(
                energy_only.for_weapon(damage_type).deflection.is_some(),
                deflects
            );
            assert_eq!(assured.for_weapon(damage_type).deflected, deflects);
        }
        // With no type named every weapon's bolt is.
        assert!(may_deflect(1).for_weapon(2048).deflection.is_some());
        // The roll and the odds read it: an ion bolt draws no deflection.
        let ion = WeaponProfile {
            damage_type: 2048,
            ..WeaponProfile::unarmed(1)
        };
        let o = odds(&ion, &m(0), &m(10), &[], &energy_only);
        assert_eq!(o.hit_percent, 55);
    }

    #[test]
    fn the_odds_count_the_deflection_roll() {
        let w = sword();
        // A plain 15-to-hit face set, and one where the defender always wins.
        let o = odds(&w, &m(0), &m(10), &[], &may_deflect(100));
        assert_eq!(o.hit_percent, 0);
        let o = odds(&w, &m(0), &m(10), &[], &may_deflect(-100));
        assert_eq!(o.hit_percent, 55, "as with no deflection");
    }
    #[test]
    fn natural_one_misses_natural_twenty_hits_and_the_rest_compares_with_at_least() {
        let u = WeaponProfile::unarmed(1);
        let r = resolve(&mut forced(&[1]), &u, &m(50), &m(10), &[]);
        assert!(!r.hit && r.damage.is_none(), "a natural 1 misses");
        let r = resolve(&mut forced(&[20, 1, 3]), &u, &m(-50), &m(10), &[]);
        assert!(r.hit && r.threat && !r.critical, "a natural 20 hits");
        assert_eq!(r.damage.as_ref().map(|d| d.total), Some(3));
        let r = resolve(&mut forced(&[9, 2]), &u, &m(1), &m(10), &[]);
        assert!(r.hit, "9 + 1 >= 10 hits");
        let r = resolve(&mut forced(&[8]), &u, &m(1), &m(10), &[]);
        assert!(!r.hit, "8 + 1 < 10 misses");
    }

    #[test]
    fn a_balanced_creatures_dice_count_several_times_and_the_rest_once() {
        let w = WeaponProfile {
            base_factor: 3,
            ..sword()
        };
        // 4 + 5 three times, plus 1.
        let r = resolve(&mut forced(&[12, 4, 5]), &w, &m(0), &m(12), &m(1));
        let d = r.damage.unwrap();
        assert_eq!((d.dice.clone(), d.total), (vec![4, 5], 28));
        assert_eq!(
            d.dice.iter().sum::<u32>() as i32 + sum(&d.modifiers),
            28,
            "the parts shown add up"
        );
        // A critical multiplies the whole.
        let r = resolve(&mut forced(&[19, 15, 4, 5]), &w, &m(0), &m(12), &m(1));
        assert_eq!(r.damage.unwrap().total, 84);
    }

    #[test]
    fn a_confirmed_threat_multiplies_the_damage() {
        let w = sword();
        // 19 threatens (threat 2), the confirmation 15 + 0 >= 12 confirms.
        let r = resolve(&mut forced(&[19, 15, 4, 5]), &w, &m(0), &m(12), &m(1));
        assert!(r.hit && r.threat && r.critical);
        let d = r.damage.unwrap();
        assert_eq!((d.dice.clone(), d.multiplier, d.total), (vec![4, 5], 3, 30));
        // An unconfirmed threat: normal damage.
        let r = resolve(&mut forced(&[19, 2, 4, 5]), &w, &m(0), &m(12), &m(1));
        assert!(r.threat && !r.critical);
        assert_eq!(r.damage.unwrap().total, 10);
        // 18 does not threaten: no confirmation is drawn.
        let mut d = forced(&[18, 6, 6]);
        let r = resolve(&mut d, &w, &m(0), &m(12), &[]);
        assert!(r.hit && !r.threat && r.confirm_roll.is_none());
        assert_eq!(d.draws(), 3);
    }

    #[test]
    fn the_odds_keep_a_natural_one_and_twenty_and_follow_the_effects() {
        let w = sword();
        let none = AttackEffects::default();
        // A huge bonus still misses on a 1; a hopeless one still hits on a 20.
        let o = odds(&w, &m(100), &m(10), &[], &none);
        assert_eq!((o.hit_percent, o.needed_roll), (95, 2));
        let o = odds(&w, &m(-100), &m(10), &[], &none);
        assert_eq!((o.hit_percent, o.needed_roll), (5, 20));
        // 10 + 0 >= 10: a 10 and up hits, eleven faces of twenty.
        let o = odds(&w, &m(0), &m(10), &[], &none);
        assert_eq!((o.hit_percent, o.needed_roll), (55, 10));
        let assured = AttackEffects {
            assured: true,
            ..none
        };
        assert_eq!(odds(&w, &m(-100), &m(10), &[], &assured).hit_percent, 100);
        let deflected = AttackEffects {
            deflected: true,
            assured: true,
            ..none
        };
        assert_eq!(odds(&w, &m(100), &m(10), &[], &deflected).hit_percent, 0);
        let half = AttackEffects {
            miss_percent: 50,
            ..none
        };
        assert_eq!(odds(&w, &m(100), &m(10), &[], &half).hit_percent, 48);
    }

    #[test]
    fn the_damage_range_is_the_dice_and_the_modifiers_at_least_one_times_the_multiplier() {
        let w = sword();
        let o = odds(&w, &m(0), &m(10), &m(1), &AttackEffects::default());
        assert_eq!((o.damage, o.critical_damage), ((3, 13), (9, 39)));
        let o = odds(&w, &m(0), &m(10), &m(-20), &AttackEffects::default());
        assert_eq!(o.damage, (1, 1));
        // Every resolved total lies in the range.
        for seed in 0..50 {
            let mut d = CombatDice::new(seed);
            let r = resolve(&mut d, &w, &m(0), &m(10), &m(1));
            if let Some(dmg) = r.damage {
                let (lo, hi) = if r.critical { (9, 39) } else { (3, 13) };
                assert!((lo..=hi).contains(&dmg.total));
            }
        }
    }

    #[test]
    fn damage_is_at_least_one() {
        let u = WeaponProfile::unarmed(1);
        let r = resolve(&mut forced(&[15, 1]), &u, &m(0), &m(10), &m(-5));
        assert_eq!(r.damage.unwrap().total, 1);
    }

    fn dice(count: u32, sides: u32, critical_only: bool) -> ExtraDamage {
        ExtraDamage {
            count,
            sides,
            critical_only,
        }
    }

    fn with_extra(faces: &[u32], extra: &[ExtraDamage], fx: &AttackEffects) -> Resolution {
        resolve_with_extra(
            &mut forced(faces),
            &sword(),
            &m(0),
            &m(12),
            &m(1),
            fx,
            extra,
        )
    }

    #[test]
    fn item_dice_are_drawn_after_the_weapon_dice_and_join_the_multiplied_sum() {
        // 15 hits and does not threaten; the sword's two dice are 4 and 5, the
        // property's 1d6 is 3: (4 + 5 + 1 + 3) times 1.
        let r = with_extra(
            &[15, 4, 5, 3],
            &[dice(1, 6, false)],
            &AttackEffects::default(),
        );
        let d = r.damage.unwrap();
        assert_eq!((d.dice.clone(), d.total), (vec![4, 5], 13));
        assert_eq!(d.modifiers.last().map(|m| m.value), Some(3));
        // On a critical the dice are multiplied: (4 + 5 + 1 + 3) times 3.
        let r = with_extra(
            &[19, 15, 4, 5, 3],
            &[dice(1, 6, false)],
            &AttackEffects::default(),
        );
        assert!(r.critical);
        assert_eq!(r.damage.unwrap().total, 39);
    }

    #[test]
    fn critical_dice_are_drawn_only_for_a_confirmed_critical_and_are_not_multiplied() {
        let massive = [dice(2, 6, true)];
        let none = AttackEffects::default();
        // Confirmed: (4 + 5 + 1) times 3 plus 2 and 6.
        let r = with_extra(&[19, 15, 4, 5, 2, 6], &massive, &none);
        assert_eq!(r.damage.unwrap().total, 30 + 8);
        // Not confirmed, and an ordinary hit: nothing drawn for them.
        let mut d = forced(&[19, 2, 4, 5]);
        let r = resolve_with_extra(&mut d, &sword(), &m(0), &m(12), &m(1), &none, &massive);
        assert!(r.threat && !r.critical);
        assert_eq!((r.damage.unwrap().total, d.draws()), (10, 4));
    }

    #[test]
    fn a_target_immune_to_critical_hits_takes_a_threat_as_a_hit_but_the_roll_is_drawn() {
        let immune = AttackEffects {
            critical_immune: true,
            ..AttackEffects::default()
        };
        let mut d = forced(&[19, 15, 4, 5]);
        let r = resolve_with(&mut d, &sword(), &m(0), &m(12), &m(1), &immune);
        assert!(r.threat && !r.critical && r.confirm_roll == Some(15));
        let dmg = r.damage.unwrap();
        assert_eq!((dmg.multiplier, dmg.total, d.draws()), (1, 10, 4));
        // The odds know it too.
        let o = odds_with(&sword(), &m(0), &m(12), &m(1), &immune, &[]);
        assert_eq!(o.critical_percent, 0);
        assert_eq!(o.critical_damage, o.damage);
    }

    #[test]
    fn a_confirmation_bonus_counts_on_the_second_roll_only() {
        let juyo = AttackEffects {
            confirm_bonus: 4,
            ..AttackEffects::default()
        };
        // 19 threatens; the confirmation 9 + 0 misses 12, 9 + 4 reaches it.
        let mut d = forced(&[19, 9, 4, 5]);
        let r = resolve_with(
            &mut d,
            &sword(),
            &m(0),
            &m(12),
            &m(1),
            &AttackEffects::default(),
        );
        assert!(r.threat && !r.critical);
        let mut d = forced(&[19, 9, 4, 5]);
        let r = resolve_with(&mut d, &sword(), &m(0), &m(12), &m(1), &juyo);
        assert!(r.threat && r.critical && d.draws() == 4, "no extra draw");
        // The attack roll itself is not helped: 9 + 0 against 12 misses.
        let mut d = forced(&[9]);
        assert!(!resolve_with(&mut d, &sword(), &m(0), &m(12), &m(1), &juyo).hit);
        // The odds: confirming faces 12..20 (9) become 8..20 (13).
        let plain = odds_with(
            &sword(),
            &m(0),
            &m(12),
            &m(1),
            &AttackEffects::default(),
            &[],
        );
        let with = odds_with(&sword(), &m(0), &m(12), &m(1), &juyo, &[]);
        assert_eq!(plain.hit_percent, with.hit_percent);
        assert_eq!(with.critical_weight * 9, plain.critical_weight * 13);
    }

    #[test]
    fn the_odds_widen_the_damage_by_the_dice_of_the_properties() {
        let none = AttackEffects::default();
        let plain = odds(&sword(), &m(0), &m(10), &m(1), &none);
        let extra = [dice(1, 6, false), dice(2, 6, true)];
        let o = odds_with(&sword(), &m(0), &m(10), &m(1), &none, &extra);
        // A hit gains 1d6; a critical gains it times the multiplier plus 2d6.
        assert_eq!(o.damage, (plain.damage.0 + 1, plain.damage.1 + 6));
        assert_eq!(
            o.critical_damage,
            (
                plain.critical_damage.0 + 3 + 2,
                plain.critical_damage.1 + 18 + 12
            )
        );
        assert_eq!(odds_with(&sword(), &m(0), &m(10), &m(1), &none, &[]), plain);
    }
}
