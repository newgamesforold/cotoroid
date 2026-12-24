// SPDX-License-Identifier: GPL-3.0-or-later

//! `Query::AttackEffectiveness` (ADR-0047 amendment 4): the combat hint.
//! Whether an attack of an actor on a target would be wasted on the
//! target's defences, why, and a better option the actor has. It draws no
//! die, takes no counter and changes no state.
//!
//! # A weapon
//!
//! The average ordinary hit of the round's first main-hand attack (the
//! inputs [`World::attack_inputs`] gives the roll): the middle of the dice,
//! the damage modifiers and the every-hit dice of its properties in the
//! weapon's type, and the typed bonuses of its properties as their own
//! parts, as `hit_parts` splits a hit. That hit goes through
//! [`World::mitigation_plan`], the pass a landed hit takes, at the weapon's
//! damage power. A defender who deflects bolts removes the share of the
//! hits its deflection roll stops (all of them for an assured deflection).
//!
//! # A power or an item
//!
//! The content does not state what a power does, so only what it does say
//! is judged: the target's immunity to the power (`EffectSpellImmunity`),
//! the immunity the power's `spells.2da` `immunitytype` names, and, for a
//! Force power, the chance the target's Force resistance stops it (the
//! `ResistForce` roll counted over its twenty faces). An item (a grenade)
//! is judged by the power it casts, without Force resistance. Anything else
//! a power does (a mind power on a droid, say) is not judged here: the
//! save type is chosen by its script.
//!
//! An `immunitytype` cell is matched by name to the declarations: an
//! `IMMUNITY_TYPE_<cell>` constant when there is one, otherwise the one
//! `DAMAGE_TYPE_*` constant whose name shares the longest beginning (at
//! least [`MIN_NAME_MATCH`] letters) with the cell, whose stored immunity
//! then counts. No power is named in code.
//!
//! # The verdict and the better option
//!
//! `Wasted` when at least [`WASTED_PERCENT`] is removed, `Reduced` from
//! [`REDUCED_PERCENT`], `Full` otherwise (both provisional). For a verdict
//! that is not `Full` the actor's options are judged the same way: the
//! weapons of its pack (and the party's pack) that its main hand may hold,
//! by expected damage; when the attack is `Wasted`, also the hostile Force
//! powers it knows and can pay for now and the hostile items of its
//! quickbar. The best option not itself `Wasted` that does better wins
//! (more expected damage when both are known, else a better verdict), by
//! verdict then expected damage, the first on a tie (weapons by item id,
//! then powers by row, then the quickbar's order).

use std::collections::BTreeSet;

use cotoroid_protocol::{
    AttackPreviewRefusal, AttackRefusal, EffectivenessView, EntityId, HintAlternative, HintAttack,
    HintReason, HintVerdict, ItemId,
};

use super::resolve;
use super::rounds::AttackSpec;
use crate::effects::rules::AttackEffects;
use crate::items::slots;
use crate::world::{World, movable};

/// At least this share of an attack removed is `Wasted` (whole per cent;
/// provisional).
pub const WASTED_PERCENT: u32 = 90;
/// At least this share removed is `Reduced` (whole per cent; provisional).
pub const REDUCED_PERCENT: u32 = 50;
/// The fewest leading letters an `immunitytype` cell must share with a
/// `DAMAGE_TYPE_*` name to be read as that type.
pub const MIN_NAME_MATCH: usize = 4;

/// One attack judged.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Judged {
    verdict: HintVerdict,
    reasons: Vec<HintReason>,
    removed_percent: u32,
    incoming: Option<i32>,
    expected: Option<i32>,
}

impl Judged {
    fn rank(&self) -> u8 {
        match self.verdict {
            HintVerdict::Full => 2,
            HintVerdict::Reduced => 1,
            _ => 0,
        }
    }

    /// Whether this option does better than `current`.
    fn beats(&self, current: &Self) -> bool {
        if self.verdict == HintVerdict::Wasted {
            return false;
        }
        match (self.expected, current.expected) {
            (Some(a), Some(b)) => a > b,
            _ => self.rank() > current.rank(),
        }
    }

    fn key(&self) -> (u8, i32) {
        (self.rank(), self.expected.unwrap_or(i32::MIN))
    }
}

/// The verdict for a removed share.
fn verdict_of(removed_percent: u32) -> HintVerdict {
    if removed_percent >= WASTED_PERCENT {
        HintVerdict::Wasted
    } else if removed_percent >= REDUCED_PERCENT {
        HintVerdict::Reduced
    } else {
        HintVerdict::Full
    }
}

/// Two shares removed one after the other, whole per cent.
fn combine(a: u32, b: u32) -> u32 {
    let (a, b) = (a.min(100), b.min(100));
    100 - (100 - a) * (100 - b) / 100
}

fn to_i32(v: i64) -> i32 {
    i32::try_from(v.clamp(i64::from(i32::MIN), i64::from(i32::MAX))).unwrap_or(i32::MAX)
}

/// The defence a weapon's worth is judged against, before the actor's hit
/// dice are added (`main_hand_worth`): a foe of about the actor's level.
/// Provisional.
const REFERENCE_DEFENCE_BASE: i32 = 10;

/// The parts of the average ordinary hit of `spec`: `(amount, type)`, the
/// weapon's type first, as `hit_parts` splits a hit.
fn average_parts(spec: &AttackSpec) -> Vec<(i32, i32)> {
    let w = &spec.weapon;
    // In halves, so that the middle of a die is whole.
    let dice = i64::from(w.dice.min(cotoroid_rules::MAX_DICE));
    let mut halves = dice
        .saturating_mul(i64::from(w.base_factor.max(1)))
        .saturating_mul(i64::from(w.sides) + 1);
    halves = halves.saturating_add(2 * i64::from(resolve::sum(&spec.damage)));
    for e in spec.extra.iter().filter(|e| !e.critical_only) {
        let n = i64::from(e.count.min(cotoroid_rules::MAX_DICE));
        halves = halves.saturating_add(n.saturating_mul(i64::from(e.sides) + 1));
    }
    // `damage_total`: at least 1.
    let mut weapon = halves.max(2) / 2;
    let mut typed: Vec<(i32, i64)> = Vec::new();
    for b in spec.bonus_damage.iter().filter(|b| !b.on_critical_only) {
        let mut halves = 2 * i64::from(b.flat);
        if let Some((count, sides)) = b.dice {
            let n = i64::from(count.min(cotoroid_rules::MAX_DICE));
            halves = halves.saturating_add(n.saturating_mul(i64::from(sides.max(1)) + 1));
        }
        let amount = halves / 2;
        if amount == 0 {
            continue;
        }
        if b.damage_type == 0 || b.damage_type == w.damage_type {
            weapon = weapon.saturating_add(amount);
        } else if let Some(part) = typed.iter_mut().find(|(t, _)| *t == b.damage_type) {
            part.1 = part.1.saturating_add(amount);
        } else {
            typed.push((b.damage_type, amount));
        }
    }
    let mut parts = vec![(to_i32(weapon), w.damage_type)];
    parts.extend(typed.into_iter().map(|(t, a)| (to_i32(a), t)));
    parts
}

/// The leading letters `a` and `b` share, ignoring case and `_`.
fn shared_start(a: &str, b: &str) -> usize {
    let norm = |s: &str| -> Vec<char> {
        s.chars()
            .filter(|c| *c != '_' && !c.is_whitespace())
            .map(|c| c.to_ascii_uppercase())
            .collect()
    };
    norm(a)
        .iter()
        .zip(norm(b).iter())
        .take_while(|(x, y)| x == y)
        .count()
}

/// What an `immunitytype` cell names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ImmunityClass {
    /// An `IMMUNITY_TYPE_*` value.
    Effect(i32),
    /// A `DAMAGE_TYPE_*` value.
    Damage(i32),
}

impl World {
    /// `Query::AttackEffectiveness`: whether `attack` of `actor` on `target`
    /// would be wasted, why, and a better option (see the module docs).
    ///
    /// # Errors
    ///
    /// The actor or target is unknown, `Attack` would refuse the target, the
    /// mode does not fit the actor, or the power or item is not the actor's
    /// to use (`Unavailable`).
    pub fn attack_effectiveness(
        &self,
        actor: EntityId,
        target: EntityId,
        attack: HintAttack,
    ) -> Result<EffectivenessView, AttackPreviewRefusal> {
        if !self.entities.get(&actor).is_some_and(|e| movable(e.kind)) {
            return Err(AttackPreviewRefusal::UnknownActor);
        }
        if !self.entities.contains_key(&target) {
            return Err(AttackPreviewRefusal::UnknownTarget);
        }
        if let Some(r) = self.attack_refusal(actor, target, true) {
            return Err(AttackPreviewRefusal::Attack(r));
        }
        let judged = match attack {
            HintAttack::Weapon { mode } => {
                let mode = match mode {
                    Some(m) => Some(self.validate_mode(actor, m).map_err(|_| {
                        AttackPreviewRefusal::Attack(AttackRefusal::ModeUnavailable)
                    })?),
                    None => None,
                };
                self.judge_weapon_in_hand(actor, target, mode)
                    .ok_or(AttackPreviewRefusal::UnknownActor)?
            }
            HintAttack::Power { power } => {
                if !self.knows_power(actor, power) || self.power(power).is_none() {
                    return Err(AttackPreviewRefusal::Unavailable);
                }
                self.judge_power(actor, target, power, true)
            }
            HintAttack::Item { item } => {
                let spell = self
                    .party_item(actor, item)
                    .then(|| self.item_activation_spell(item))
                    .flatten()
                    .filter(|s| self.power(*s).is_some())
                    .ok_or(AttackPreviewRefusal::Unavailable)?;
                self.judge_power(actor, target, spell, false)
            }
            _ => return Err(AttackPreviewRefusal::Unavailable),
        };
        let better = if judged.verdict == HintVerdict::Full {
            None
        } else {
            self.better_option(actor, target, attack, &judged)
        };
        Ok(EffectivenessView {
            actor,
            target,
            attack,
            verdict: judged.verdict,
            reasons: judged.reasons,
            removed_percent: judged.removed_percent,
            incoming: judged.incoming,
            expected: judged.expected,
            better,
        })
    }

    /// Whether `item` is in `actor`'s possession or the party's pack.
    fn party_item(&self, actor: EntityId, item: ItemId) -> bool {
        self.items.store.get(item).is_some_and(|it| {
            let owner = it.location.owner();
            owner == actor || (self.control.in_party(owner) && self.control.in_party(actor))
        })
    }

    /// The weapon `actor` holds now (or a test profile), judged exactly on
    /// the inputs a round rolls from.
    fn judge_weapon_in_hand(
        &self,
        actor: EntityId,
        target: EntityId,
        mode: Option<super::ModeUse>,
    ) -> Option<Judged> {
        let weapon = self.weapon_profile(actor);
        let inputs = self.attack_inputs(actor, target, &weapon, mode);
        let spec = inputs.specs.first()?;
        let power = self.weapon_damage_power(actor, false);
        Some(self.judge_hit(target, spec, &inputs.defence, &inputs.fx, power))
    }

    /// `item` (not in hand) judged as if `actor` held it in the main hand,
    /// with no mode: its own profile, properties and damage power; the rest
    /// of the actor as it is now.
    fn judge_weapon_item(&self, actor: EntityId, target: EntityId, item: ItemId) -> Option<Judged> {
        let profile = self.item_weapon_profile(item)?;
        let (bonus, damage, _) = self.attack_modifiers(actor, &profile);
        let off = self.off_hand_beside(actor, Some(item));
        let mut spec = self
            .plan_attacks_beside(actor, &profile, off, None, &bonus, &damage)
            .into_iter()
            .next()?;
        let props = self.weapon_hit_props(item, target);
        props.add_to(&mut spec.bonus, &mut spec.damage);
        spec.extra.extend(props.dice);
        spec.bonus_damage = props.bonus;
        if self.has_no_damage(item) {
            spec.weapon.dice = 0;
        }
        spec.extra.extend(self.mastery_dice(actor));
        let (mut defence, _) = self.defence_modifiers(target);
        let mut fx = self.attack_effects(actor, target, profile.ranged);
        // As a round would: the forms of both sides.
        let mut specs = vec![spec];
        self.push_target_bonuses(actor, target, &mut specs);
        self.apply_form_combat(actor, target, &mut specs, &mut defence, &mut fx);
        let spec = specs.swap_remove(0);
        let power = self.item_damage_power(item);
        Some(self.judge_hit(target, &spec, &defence, &fx, power))
    }

    /// (v45, `ItemOptions` comparison) What `item`, or the bare hand for
    /// `None`, is worth in `actor`'s main hand: the expected damage of the
    /// round it would give with no mode, in twentieths of a hit point,
    /// against a reference defence of [`REFERENCE_DEFENCE_BASE`] plus the
    /// actor's hit dice. The attack bonus and the average hit are the ones a
    /// round would roll from, the weapon's properties included (as
    /// `judge_weapon_item` reads them); a property that depends on the
    /// target's race or alignment is judged against the actor itself, since
    /// no target is named. The off hand is the one `item` would have beside it:
    /// its own other end for a double weapon, none when it uses both hands,
    /// else the one in use.
    pub(crate) fn main_hand_worth(&self, actor: EntityId, item: Option<ItemId>) -> Option<i64> {
        let profile = match item {
            Some(i) => self.item_weapon_profile(i)?,
            None => self.weapon_profile(actor),
        };
        // A worn weapon's attack properties are effects on its wearer: the
        // held one's are in the actor now, a candidate's are not.
        let held = self.items.store.equipped(actor, slots::RIGHT_WEAPON);
        let worn_shift = if item == held {
            0
        } else {
            item.map_or(0, |i| self.worn_attack_bonus(i, slots::RIGHT_WEAPON))
                - held.map_or(0, |h| self.worn_attack_bonus(h, slots::RIGHT_WEAPON))
        };
        // So are those of a left-hand weapon that `item` would displace.
        let left = self.items.store.equipped(actor, slots::LEFT_WEAPON);
        let keeps_left = item == held || !item.is_some_and(|i| self.item_uses_both_hands(i));
        let worn_shift = worn_shift
            - left
                .filter(|_| !keeps_left)
                .map_or(0, |l| self.worn_attack_bonus(l, slots::LEFT_WEAPON));
        let left = left.filter(|_| keeps_left);
        // Dueling is in the attack bonus below by the
        // weapon in hand; it counts by the one judged.
        let worn_shift =
            worn_shift + self.dueling_rank_with(actor, item) - self.dueling_rank_with(actor, held);
        let off = self.off_hand_beside(actor, item);
        let (bonus, damage, _) = self.attack_modifiers(actor, &profile);
        let reference =
            REFERENCE_DEFENCE_BASE + self.sheet(actor).map_or(1, |s| s.hit_dice().max(1));
        let mut worth = 0i64;
        for mut spec in self.plan_attacks_beside(actor, &profile, off, None, &bonus, &damage) {
            let hand = if spec.off_hand { left.or(item) } else { item };
            if let Some(i) = hand {
                let props = self.weapon_hit_props(i, actor);
                props.add_to(&mut spec.bonus, &mut spec.damage);
                spec.extra.extend(props.dice);
                spec.bonus_damage = props.bonus;
                if self.has_no_damage(i) {
                    spec.weapon.dice = 0;
                }
            }
            let average: i64 = average_parts(&spec)
                .iter()
                .map(|(a, _)| i64::from(*a))
                .sum();
            // A natural 1 misses and a natural 20 hits: 1..=19 faces of 20.
            let faces =
                i64::from((21 + resolve::sum(&spec.bonus) + worn_shift - reference).clamp(1, 19));
            worth = worth.saturating_add(faces.saturating_mul(average));
        }
        Some(worth)
    }

    /// An average hit of `spec` on `target` through its defences.
    fn judge_hit(
        &self,
        target: EntityId,
        spec: &AttackSpec,
        defence: &[cotoroid_protocol::Modifier],
        fx: &AttackEffects,
        power: i32,
    ) -> Judged {
        let fx = &fx.for_weapon(spec.weapon.damage_type);
        let parts = average_parts(spec);
        let plan = self.mitigation_plan(target, &parts, power);
        let incoming = plan.start;
        let after = plan.total();
        // The share of the hits the defender's deflection stops.
        let deflected = if fx.deflected {
            100
        } else if fx.deflection.is_some() {
            let odds = |fx: &AttackEffects| {
                resolve::odds_full(
                    &spec.weapon,
                    &spec.bonus,
                    defence,
                    &spec.damage,
                    fx,
                    &spec.extra,
                    &spec.bonus_damage,
                )
                .hit_percent
            };
            let open = odds(&AttackEffects {
                deflection: None,
                ..*fx
            });
            let with = odds(fx);
            (with.min(open) * 100)
                .checked_div(open)
                .map_or(0, |kept| 100 - kept)
        } else {
            0
        };
        let expected = after.saturating_mul(i64::from(100 - deflected)) / 100;
        let mitigated = if incoming > 0 {
            u32::try_from(((incoming - after) * 100 / incoming).clamp(0, 100)).unwrap_or(0)
        } else {
            0
        };
        let removed_percent = combine(mitigated, deflected);
        let mut reasons = Vec::new();
        let mut seen = BTreeSet::new();
        for p in &plan.parts {
            if (p.shield > 0 || p.shield_permanent) && seen.insert((0, p.damage_type)) {
                reasons.push(HintReason::Shield {
                    damage_type: p.damage_type,
                });
            }
        }
        for p in &plan.parts {
            if p.immunity > 0 && seen.insert((1, p.damage_type)) {
                reasons.push(HintReason::Immune {
                    damage_type: p.damage_type,
                });
            }
        }
        let resisted: i64 = plan.parts.iter().map(|p| p.resistance + p.feats).sum();
        if resisted > 0 {
            reasons.push(HintReason::Resisted {
                amount: to_i32(resisted),
            });
        }
        let reduced: i64 = plan.parts.iter().map(|p| p.reduction).sum();
        if reduced > 0 {
            reasons.push(HintReason::DamageReduction {
                amount: to_i32(reduced),
            });
        }
        if deflected > 0 {
            reasons.push(HintReason::Deflected);
        }
        let verdict = if fx.deflected {
            HintVerdict::Wasted
        } else {
            verdict_of(removed_percent)
        };
        Judged {
            verdict,
            reasons,
            removed_percent,
            incoming: Some(to_i32(incoming)),
            expected: Some(to_i32(expected)),
        }
    }

    /// Power `spell` of `caster` on `target`, by what the content states
    /// (see the module docs); `force`: a Force power, which Force
    /// resistance may stop.
    fn judge_power(&self, caster: EntityId, target: EntityId, spell: i32, force: bool) -> Judged {
        let mut reasons = Vec::new();
        let mut removed = 0u32;
        if self.spell_immune_to(target, spell) {
            reasons.push(HintReason::SpellImmune);
            removed = 100;
        }
        match self.power_immunity_class(spell) {
            Some(ImmunityClass::Effect(immunity)) if self.is_immune_to(target, immunity) => {
                reasons.push(HintReason::EffectImmune {
                    immunity_type: immunity,
                });
                removed = 100;
            }
            Some(ImmunityClass::Damage(damage_type)) => {
                let percent = self.stored_immunity(target, damage_type).clamp(0, 100);
                if percent > 0 {
                    reasons.push(HintReason::Immune { damage_type });
                    removed = combine(removed, u32::try_from(percent).unwrap_or(0));
                }
            }
            _ => {}
        }
        if force {
            let percent = self.force_resist_percent(caster, target, spell);
            if percent > 0 {
                reasons.push(HintReason::ForceResisted { percent });
                removed = combine(removed, percent);
            }
        }
        Judged {
            verdict: verdict_of(removed),
            reasons,
            removed_percent: removed,
            incoming: None,
            expected: None,
        }
    }

    /// The chance, whole per cent, that `target`'s Force resistance stops
    /// power `spell` of `caster`: the faces of the `ResistForce` d20 for
    /// which `d20 + caster level < resistance` ([`World::force_caster_level`]).
    #[must_use]
    pub fn force_resist_percent(&self, caster: EntityId, target: EntityId, spell: i32) -> u32 {
        let resistance = i64::from(self.force_resistance(target));
        if resistance <= 0 {
            return 0;
        }
        let level = i64::from(self.force_caster_level(Some(caster), spell));
        let faces = (resistance - level - 1).clamp(0, 20);
        u32::try_from(faces * 5).unwrap_or(0)
    }

    /// What the `immunitytype` cell of power `spell` names (see the module
    /// docs), if anything.
    fn power_immunity_class(&self, spell: i32) -> Option<ImmunityClass> {
        let row = self
            .rules
            .as_deref()?
            .spells
            .get(cotoroid_rules::SpellId(u32::try_from(spell).ok()?))?;
        let cell = row
            .extra
            .get("immunitytype")
            .and_then(|c| c.as_deref())
            .map(str::trim)
            .filter(|c| !c.is_empty() && *c != "****")?;
        let registry = self.script.as_ref()?.engine.registry();
        let int = |name: &str| match registry.resolve_const(name) {
            Some(cotoroid_ncs::nss::ConstValue::Int(v)) => Some(*v),
            _ => None,
        };
        let upper: String = cell
            .chars()
            .map(|c| {
                if c == ' ' {
                    '_'
                } else {
                    c.to_ascii_uppercase()
                }
            })
            .collect();
        if let Some(v) = int(&format!("IMMUNITY_TYPE_{upper}")) {
            return Some(ImmunityClass::Effect(v));
        }
        let mut best: Option<(usize, i32)> = None;
        let mut tied = false;
        for c in registry.constants() {
            let Some(suffix) = c.name.strip_prefix("DAMAGE_TYPE_") else {
                continue;
            };
            let Some(value) = int(&c.name) else {
                continue;
            };
            let n = shared_start(suffix, cell);
            if n < MIN_NAME_MATCH {
                continue;
            }
            match best {
                Some((m, v)) if n < m || (n == m && v == value) => {}
                Some((m, _)) if n == m => tied = true,
                _ => {
                    best = Some((n, value));
                    tied = false;
                }
            }
        }
        best.filter(|_| !tied)
            .map(|(_, v)| ImmunityClass::Damage(v))
    }

    /// The best option of `actor` against `target` that does better than
    /// `current` (see the module docs).
    fn better_option(
        &self,
        actor: EntityId,
        target: EntityId,
        attack: HintAttack,
        current: &Judged,
    ) -> Option<HintAlternative> {
        let mut options: Vec<(HintAlternative, Judged)> = Vec::new();
        let in_hand = self.hand_item(actor, false);
        let is_weapon = matches!(attack, HintAttack::Weapon { .. });
        // The weapon in hand, for a power or item judged.
        if !is_weapon
            && let Some(item) = in_hand
            && let Some(j) = self.judge_weapon_in_hand(actor, target, None)
        {
            options.push((HintAlternative::Weapon { item }, j));
        }
        // The weapons the main hand may take, by id.
        let mut owners = vec![actor];
        if self.control.in_party(actor) {
            owners.extend(self.party_pack_holders());
        }
        let pack: BTreeSet<ItemId> = owners
            .iter()
            .flat_map(|o| self.items.store.inventory(*o).iter().copied())
            .collect();
        for item in pack {
            if Some(item) == in_hand || self.check_equip(actor, item, slots::RIGHT_WEAPON).is_err()
            {
                continue;
            }
            if let Some(j) = self.judge_weapon_item(actor, target, item) {
                options.push((HintAlternative::Weapon { item }, j));
            }
        }
        if current.verdict == HintVerdict::Wasted {
            let current_power = match attack {
                HintAttack::Power { power } => Some(power),
                HintAttack::Item { item } => self.item_activation_spell(item),
                _ => None,
            };
            if !self.is_silenced(actor) {
                for power in self.known_powers(actor) {
                    if Some(power) == current_power
                        || !self.power(power).is_some_and(|p| p.hostile)
                        || !self.can_afford(actor, power)
                    {
                        continue;
                    }
                    options.push((
                        HintAlternative::Power { power },
                        self.judge_power(actor, target, power, true),
                    ));
                }
            }
            for entry in self.quickbar_view(actor) {
                if !entry.hostile || Some(entry.power) == current_power {
                    continue;
                }
                options.push((
                    HintAlternative::Item { item: entry.item },
                    self.judge_power(actor, target, entry.power, false),
                ));
            }
        }
        options
            .into_iter()
            .filter(|(_, j)| j.beats(current))
            .fold(None::<(HintAlternative, Judged)>, |best, c| match best {
                Some(b) if b.1.key() >= c.1.key() => Some(b),
                _ => Some(c),
            })
            .map(|(a, _)| a)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::combat::WeaponProfile;
    use crate::combat::resolve::{BonusDamage, ExtraDamage};
    use cotoroid_protocol::WeaponSource;

    fn spec(dice: u32, sides: u32, damage_type: i32) -> AttackSpec {
        AttackSpec {
            off_hand: false,
            weapon: WeaponProfile {
                source: WeaponSource::Test,
                dice,
                sides,
                damage_type,
                threat: 1,
                multiplier: 2,
                ranged: false,
                range_mm: 2_000,
                gap_mm: None,
                base_factor: 1,
            },
            bonus: Vec::new(),
            damage: Vec::new(),
            extra: Vec::new(),
            bonus_damage: Vec::new(),
        }
    }

    #[test]
    fn the_average_hit_splits_like_a_hit() {
        // 2d6 (7) plus 1d4 every hit (2.5): 9 in halves 19 -> 9.
        let mut s = spec(2, 6, 4);
        s.extra.push(ExtraDamage {
            count: 1,
            sides: 4,
            critical_only: false,
        });
        s.extra.push(ExtraDamage {
            count: 2,
            sides: 6,
            critical_only: true,
        });
        s.bonus_damage = vec![
            BonusDamage {
                damage_type: 0,
                flat: 2,
                dice: None,
                on_critical_only: false,
            },
            BonusDamage {
                damage_type: 128,
                flat: 0,
                dice: Some((1, 6)),
                on_critical_only: false,
            },
            BonusDamage {
                damage_type: 128,
                flat: 1,
                dice: None,
                on_critical_only: false,
            },
            BonusDamage {
                damage_type: 256,
                flat: 5,
                dice: None,
                on_critical_only: true,
            },
        ];
        assert_eq!(average_parts(&s), vec![(11, 4), (4, 128)]);
        // A weapon that rolls nothing still deals at least 1.
        assert_eq!(average_parts(&spec(0, 6, 4)), vec![(1, 4)]);
    }

    #[test]
    fn the_verdict_thresholds_are_pinned() {
        assert_eq!((WASTED_PERCENT, REDUCED_PERCENT), (90, 50));
        assert_eq!(verdict_of(100), HintVerdict::Wasted);
        assert_eq!(verdict_of(90), HintVerdict::Wasted);
        assert_eq!(verdict_of(89), HintVerdict::Reduced);
        assert_eq!(verdict_of(50), HintVerdict::Reduced);
        assert_eq!(verdict_of(49), HintVerdict::Full);
        assert_eq!(combine(50, 50), 75);
        assert_eq!(combine(100, 0), 100);
    }

    #[test]
    fn names_match_by_their_shared_start() {
        assert_eq!(shared_start("ELECTRICAL", "Electricity"), 8);
        assert_eq!(shared_start("FIRE", "Fire"), 4);
        assert_eq!(shared_start("MIND_AFFECTING", "Mind Affecting"), 13);
        assert_eq!(shared_start("COLD", "Fire"), 0);
    }
}
