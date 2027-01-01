// SPDX-License-Identifier: GPL-3.0-or-later

//! Item properties that act while an item is worn, and the equip
//! restrictions (ADR-0030 amendment, `specs/items.md` section
//! 14).
//!
//! # What an equipped item gives
//!
//! When an item enters a slot, each of its properties is mapped to the
//! existing effect API ([`EffectKind`]) and applied to the wearer as a
//! **permanent** effect; the ids are remembered in [`Grant`]s, and removed
//! again when the item leaves the slot (unequip, displacement, a transfer, a
//! destroy). Because the effects are ordinary effects, the derived view, the
//! save and the transitions need nothing new: the effect lists already
//! travel, and the grants ride in the item layer's own saved state.
//!
//! The property ids are read from the profile's registry by name
//! (`ITEM_PROPERTY_*`), the values from the cost tables
//! ([`super::restrict::PropCosts`]); the subtype is the row of the property's
//! own table, which for the families built here is the same number the
//! engine-action constant uses (ability, skill, saving throw, damage type
//! as a bit, armour class kind).
//!
//! | Family (`ITEM_PROPERTY_*`) | Effect | Where |
//! |---|---|---|
//! | `ABILITY_BONUS`, `DECREASED_ABILITY_SCORE` | ability increase / decrease | any slot |
//! | `AC_BONUS`, `DECREASED_AC` | defence increase / decrease | dodge category on every slot |
//! | `ATTACK_BONUS`, `ATTACK_PENALTY`, `DECREASED_ATTACK_MODIFIER` | attack increase / decrease | a weapon slot |
//! | `ENHANCEMENT_BONUS` | attack and damage increase | a weapon slot |
//! | `DAMAGE_BONUS`, `DECREASED_DAMAGE` | damage increase / decrease | a weapon slot |
//! | `IMPROVED_SAVING_THROW`, `..._SPECIFIC`, `DECREASED_SAVING_THROWS`, `..._SPECIFIC` | saving throw increase / decrease | any slot |
//! | `SKILL_BONUS`, `DECREASED_SKILL_MODIFIER` | skill increase / decrease | any slot |
//! | `BONUS_FEAT` | the feat joins the sheet while worn | any slot |
//! | `IMMUNITY`, `IMMUNITY_DAMAGE_TYPE`, `DAMAGE_RESISTANCE`, `IMPROVED_FORCE_RESISTANCE`, `TRUE_SEEING`, `BLASTER_BOLT_DEFLECT_INCREASE`, `BLASTER_BOLT_DEFLECT_DECREASE` | the matching effect, from the `iprp_*` tables | any slot |
//! | `REGENERATION`, `REGENERATION_FORCE_POINTS` | `Regenerate`, `RegenerateForcePoints`: the `iprp_meleecost.2da` value every round | any slot |
//! | `DISGUISE` | `Disguise`: the subtype is the `appearance.2da` row the wearer shows | any slot |
//!
//! The properties that depend on the target or the roll (the racial and
//! alignment groups, dice, massive criticals, keen, monster damage) and the
//! on-hit properties are not effects: [`super::weapon_props`] and
//! [`super::on_hit`] read them at the hit. A property whose effect the layer
//! does not model (damage reduction and vulnerability, the armour-versus
//! families, light, an extra melee damage type, no damage, ...) is counted by
//! constant name in [`super::ItemStats::unmodelled`] and does nothing.
//!
//! A property that needs an upgrade (`UpgradeType`) is skipped, as
//! ADR-0030 does for the activation property. Weapon-bound
//! properties apply while the item is in the main or off hand; the second
//! weapon set and the creature slots give nothing.
//!
//! # Restrictions
//!
//! [`World::check_equip`] also refuses (party members and the player only):
//! a missing proficiency feat, the wrong body (droid or not, the
//! denied sub-race, a racial limit), a class, feat or alignment limit
//! property, and an off-hand weapon while the main hand holds a weapon that
//! uses both hands. Equipping a main-hand-only weapon puts the off-hand item
//! back in the pack. Nothing here names a module, tag or resref.

use cotoroid_protocol::{CoreEvent, EffectDuration, EntityId};
use serde::{Deserialize, Serialize};

use super::{ItemId, ItemRefusal, slots};
use crate::effects::EffectKind;
use crate::use_actions::ItemProp;
use crate::world::World;

/// What one equipped item gave its wearer (saved state).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grant {
    /// The wearer.
    pub owner: EntityId,
    /// The ids of the effects the item applied.
    #[serde(default)]
    pub effects: Vec<u64>,
    /// Feats the item added to the sheet (the wearer did not have them).
    #[serde(default)]
    pub feats: Vec<i32>,
}

/// The families of property this layer maps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Family {
    AbilityBonus,
    AbilityPenalty,
    AcBonus,
    AcPenalty,
    Enhancement,
    AttackBonus,
    AttackPenalty,
    DamageBonus,
    DamagePenalty,
    SaveElement,
    SaveSpecific,
    SaveElementPenalty,
    SaveSpecificPenalty,
    SkillBonus,
    SkillPenalty,
    Immunity,
    DamageImmunity,
    DamageResistance,
    ForceResistance,
    TrueSeeing,
    BlasterDeflection,
    BlasterDeflectionDecrease,
    Regeneration,
    ForceRegeneration,
    Disguise,
}

/// Property constants this layer maps, with the K1 value used when the
/// profile has no registry.
const FAMILIES: [(&str, i32, Family); 26] = [
    ("ITEM_PROPERTY_ABILITY_BONUS", 0, Family::AbilityBonus),
    (
        "ITEM_PROPERTY_DECREASED_ABILITY_SCORE",
        19,
        Family::AbilityPenalty,
    ),
    ("ITEM_PROPERTY_AC_BONUS", 1, Family::AcBonus),
    ("ITEM_PROPERTY_DECREASED_AC", 20, Family::AcPenalty),
    ("ITEM_PROPERTY_ENHANCEMENT_BONUS", 5, Family::Enhancement),
    ("ITEM_PROPERTY_ATTACK_BONUS", 38, Family::AttackBonus),
    ("ITEM_PROPERTY_ATTACK_PENALTY", 8, Family::AttackPenalty),
    (
        "ITEM_PROPERTY_DECREASED_ATTACK_MODIFIER",
        41,
        Family::AttackPenalty,
    ),
    ("ITEM_PROPERTY_DAMAGE_BONUS", 11, Family::DamageBonus),
    ("ITEM_PROPERTY_DECREASED_DAMAGE", 15, Family::DamagePenalty),
    (
        "ITEM_PROPERTY_IMPROVED_SAVING_THROW",
        26,
        Family::SaveElement,
    ),
    (
        "ITEM_PROPERTY_IMPROVED_SAVING_THROW_SPECIFIC",
        27,
        Family::SaveSpecific,
    ),
    (
        "ITEM_PROPERTY_DECREASED_SAVING_THROWS",
        33,
        Family::SaveElementPenalty,
    ),
    (
        "ITEM_PROPERTY_DECREASED_SAVING_THROWS_SPECIFIC",
        34,
        Family::SaveSpecificPenalty,
    ),
    ("ITEM_PROPERTY_SKILL_BONUS", 36, Family::SkillBonus),
    (
        "ITEM_PROPERTY_DECREASED_SKILL_MODIFIER",
        21,
        Family::SkillPenalty,
    ),
    ("ITEM_PROPERTY_IMMUNITY", 24, Family::Immunity),
    (
        "ITEM_PROPERTY_IMMUNITY_DAMAGE_TYPE",
        14,
        Family::DamageImmunity,
    ),
    (
        "ITEM_PROPERTY_DAMAGE_RESISTANCE",
        17,
        Family::DamageResistance,
    ),
    (
        "ITEM_PROPERTY_IMPROVED_FORCE_RESISTANCE",
        25,
        Family::ForceResistance,
    ),
    ("ITEM_PROPERTY_TRUE_SEEING", 47, Family::TrueSeeing),
    (
        "ITEM_PROPERTY_BLASTER_BOLT_DEFLECT_INCREASE",
        55,
        Family::BlasterDeflection,
    ),
    (
        "ITEM_PROPERTY_BLASTER_BOLT_DEFLECT_DECREASE",
        56,
        Family::BlasterDeflectionDecrease,
    ),
    ("ITEM_PROPERTY_REGENERATION", 35, Family::Regeneration),
    (
        "ITEM_PROPERTY_REGENERATION_FORCE_POINTS",
        54,
        Family::ForceRegeneration,
    ),
    ("ITEM_PROPERTY_DISGUISE", 59, Family::Disguise),
];

/// `ITEM_PROPERTY_BONUS_FEAT`.
const BONUS_FEAT: (&str, i32) = ("ITEM_PROPERTY_BONUS_FEAT", 9);

/// Property constants that are known and not modelled today, for the
/// counters (name, K1 value).
const UNMODELLED: [(&str, i32); 7] = [
    ("ITEM_PROPERTY_AC_BONUS_VS_ALIGNMENT_GROUP", 2),
    ("ITEM_PROPERTY_AC_BONUS_VS_DAMAGE_TYPE", 3),
    ("ITEM_PROPERTY_AC_BONUS_VS_RACIAL_GROUP", 4),
    ("ITEM_PROPERTY_DAMAGE_REDUCTION", 16),
    ("ITEM_PROPERTY_DAMAGE_VULNERABILITY", 18),
    ("ITEM_PROPERTY_EXTRA_MELEE_DAMAGE_TYPE", 22),
    ("ITEM_PROPERTY_LIGHT", 29),
];

/// The regeneration properties restore their value when
/// the effect's clock is strictly greater than 6000 ms (360 ticks): the first
/// step past it, 361 ticks, and every 361 ticks after (each request resets
/// the effect's reference). No combat condition.
const REGENERATION_INTERVAL_TICKS: i32 = 361;

/// `ITEM_PROPERTY_ON_HIT_PROPERTIES`: acts when the weapon hits.
pub(super) const ON_HIT: (&str, i32) = ("ITEM_PROPERTY_ON_HIT_PROPERTIES", 32);

/// The limitation properties (checked at equip, not effects).
const LIMIT_ALIGNMENT: (&str, i32) = ("ITEM_PROPERTY_USE_LIMITATION_ALIGNMENT_GROUP", 43);
const LIMIT_CLASS: (&str, i32) = ("ITEM_PROPERTY_USE_LIMITATION_CLASS", 44);
const LIMIT_RACE: (&str, i32) = ("ITEM_PROPERTY_USE_LIMITATION_RACIAL_TYPE", 45);
const LIMIT_FEAT: (&str, i32) = ("ITEM_PROPERTY_USE_LIMITATION_FEAT", 57);
/// KotOR II's own limits and its armour upgrade, by their rows in
/// `itempropdef.2da` (no script constant names them; KotOR I's table ends
/// before the first).
pub(super) const LIMIT_GENDER: i32 = 60;
/// `UseLimitationPC`.
pub(super) const LIMIT_MEMBER: i32 = 62;
/// `DEXBonusMax`.
pub(super) const ARMOUR_DEX_BONUS: i32 = 68;
/// `UseLimitationAttribute`.
pub(super) const LIMIT_ABILITY: i32 = 69;

/// `GoodEvil` at or above this is the light side, at or below
/// [`DARK_AT_OR_BELOW`] the dark side, between neutral.
pub const LIGHT_AT_OR_ABOVE: i32 = 60;
/// See [`LIGHT_AT_OR_ABOVE`].
pub const DARK_AT_OR_BELOW: i32 = 40;

/// The `IMMUNITY_TYPE_*` constants a row of `iprp_immunity.2da` stands for,
/// by its label. A label not listed gives none.
fn immunity_constants(label: &str) -> &'static [(&'static str, i32)] {
    match label {
        "backstab" => &[("IMMUNITY_TYPE_SNEAK_ATTACK", 30)],
        "lvl/ab_drain" => &[
            ("IMMUNITY_TYPE_ABILITY_DECREASE", 19),
            ("IMMUNITY_TYPE_NEGATIVE_LEVEL", 29),
        ],
        "mindspells" => &[("IMMUNITY_TYPE_MIND_SPELLS", 1)],
        "poison" => &[("IMMUNITY_TYPE_POISON", 2)],
        "disease" => &[("IMMUNITY_TYPE_DISEASE", 3)],
        "fear" => &[("IMMUNITY_TYPE_FEAR", 4)],
        "knockdown" => &[("IMMUNITY_TYPE_KNOCKDOWN", 28)],
        "paralysis" => &[("IMMUNITY_TYPE_PARALYSIS", 6)],
        "critical_hits" => &[("IMMUNITY_TYPE_CRITICAL_HIT", 31)],
        "death_magic" => &[("IMMUNITY_TYPE_DEATH", 32)],
        _ => &[],
    }
}

/// How a slot uses weapon-bound properties.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SlotRole {
    MainHand,
    OffHand,
    Body,
    Other,
    /// The second weapon set and the natural weapons, whose properties are
    /// read when they strike. The creature armour slot is not one of these: a
    /// hide has no form and holds nothing but its properties.
    Inert,
}

const fn role_of(slot: u8) -> SlotRole {
    match slot {
        slots::RIGHT_WEAPON => SlotRole::MainHand,
        slots::LEFT_WEAPON => SlotRole::OffHand,
        slots::BODY | slots::CREATURE_ARMOUR => SlotRole::Body,
        slots::RIGHT_WEAPON_2
        | slots::LEFT_WEAPON_2
        | slots::CREATURE_LEFT
        | slots::CREATURE_RIGHT
        | slots::CREATURE_BODY => SlotRole::Inert,
        _ => SlotRole::Other,
    }
}

impl World {
    pub(super) fn prop_family(&self, id: i32) -> Option<Family> {
        FAMILIES
            .iter()
            .find(|(n, f, _)| self.script_constant(n, *f) == id)
            .map(|(_, _, fam)| *fam)
    }

    pub(super) fn prop_is(&self, id: i32, constant: (&str, i32)) -> bool {
        self.script_constant(constant.0, constant.1) == id
    }

    /// The number a property's `CostValue` row gives.
    pub(super) fn prop_value(&self, p: &ItemProp) -> Option<i32> {
        self.items
            .stat
            .table
            .costs()
            .row(p.cost_table?, p.cost_value?)
            .and_then(|r| r.value)
    }

    /// The effect kinds a property gives in `slot`, or `None` for one that
    /// gives none (counted by the caller).
    fn property_kinds(&self, slot: u8, p: &ItemProp) -> Vec<EffectKind> {
        let Some(family) = self.prop_family(p.name) else {
            return Vec::new();
        };
        let role = role_of(slot);
        let weapon = matches!(role, SlotRole::MainHand | SlotRole::OffHand);
        let value = self.prop_value(p).unwrap_or(0);
        let magnitude = value.abs();
        let attack_kind = if role == SlotRole::OffHand {
            self.script_constant("ATTACK_BONUS_OFFHAND", 2)
        } else {
            self.script_constant("ATTACK_BONUS_ONHAND", 1)
        };
        let all_damage = self.script_constant("AC_VS_DAMAGE_TYPE_ALL", 8199);
        match family {
            Family::AbilityBonus if magnitude > 0 => vec![EffectKind::AbilityIncrease {
                ability: p.subtype,
                amount: magnitude,
            }],
            Family::AbilityPenalty if magnitude > 0 => vec![EffectKind::AbilityDecrease {
                ability: p.subtype,
                amount: magnitude,
            }],
            Family::AcBonus if magnitude > 0 => vec![EffectKind::DefenceIncrease {
                amount: magnitude,
                // every slot is the dodge category: summed, uncapped.
                modify_type: self.script_constant("AC_DODGE_BONUS", 0),
                damage_type: all_damage,
            }],
            Family::AcPenalty if magnitude > 0 => vec![EffectKind::DefenceDecrease {
                amount: magnitude,
                // the dodge category, like the bonus.
                modify_type: self.script_constant("AC_DODGE_BONUS", 0),
                damage_type: all_damage,
            }],
            Family::AttackBonus if weapon && magnitude > 0 => vec![EffectKind::AttackIncrease {
                amount: magnitude,
                modifier_type: attack_kind,
            }],
            Family::AttackPenalty if weapon && magnitude > 0 => vec![EffectKind::AttackDecrease {
                amount: magnitude,
                modifier_type: attack_kind,
            }],
            Family::Enhancement if weapon && magnitude > 0 => {
                // The damage of values 1 to 5 is read at the
                // hit, added once and not multiplied.
                vec![EffectKind::AttackIncrease {
                    amount: magnitude,
                    modifier_type: attack_kind,
                }]
            }
            // A row of dice is read at the hit, not applied as a
            // flat effect (the derived view does not roll).
            // Rows 1 to 10 keep their damage type and are read
            // at the hit too: the dice are rolled, the flat rows added once.
            Family::DamageBonus if weapon && self.damage_bonus_row(p).is_some() => Vec::new(),
            Family::DamageBonus if weapon => match p.cost_value {
                // The damage cost table's row is the `DAMAGE_BONUS_*` value.
                Some(row) if row > 0 => vec![EffectKind::DamageIncrease {
                    bonus: row,
                    damage_type: damage_type_bit(p.subtype),
                }],
                _ => Vec::new(),
            },
            Family::DamagePenalty if weapon && (1..=5).contains(&magnitude) => {
                vec![EffectKind::DamageDecrease {
                    penalty: magnitude,
                    damage_type: self.script_constant("DAMAGE_TYPE_UNIVERSAL", 8),
                }]
            }
            Family::SaveElement if magnitude > 0 => vec![EffectKind::SaveIncrease {
                save: self.script_constant("SAVING_THROW_ALL", 0),
                amount: magnitude,
                save_type: p.subtype,
            }],
            Family::SaveSpecific if magnitude > 0 => vec![EffectKind::SaveIncrease {
                save: p.subtype,
                amount: magnitude,
                save_type: self.script_constant("SAVING_THROW_TYPE_ALL", 0),
            }],
            Family::SaveElementPenalty if magnitude > 0 => vec![EffectKind::SaveDecrease {
                save: self.script_constant("SAVING_THROW_ALL", 0),
                amount: magnitude,
                save_type: p.subtype,
            }],
            Family::SaveSpecificPenalty if magnitude > 0 => vec![EffectKind::SaveDecrease {
                save: p.subtype,
                amount: magnitude,
                save_type: self.script_constant("SAVING_THROW_TYPE_ALL", 0),
            }],
            Family::SkillBonus if magnitude > 0 => vec![EffectKind::SkillIncrease {
                skill: p.subtype,
                amount: magnitude,
            }],
            Family::SkillPenalty if magnitude > 0 => vec![EffectKind::SkillDecrease {
                skill: p.subtype,
                amount: magnitude,
            }],
            // The subtype row of `iprp_immunity.2da` names what
            // the wearer is immune to; each constant it maps to is one
            // immunity effect.
            Family::Immunity => self
                .items
                .stat
                .table
                .meanings()
                .immunity_label(p.subtype)
                .map_or(&[][..], immunity_constants)
                .iter()
                .map(|(name, fallback)| EffectKind::Immunity {
                    immunity: self.script_constant(name, *fallback),
                })
                .collect(),
            // The cost value is the per cent of the damage of
            // the subtype's type that is removed.
            Family::DamageImmunity
                if immunity_percent(p, magnitude) > 0 && damage_type_bit(p.subtype) != 0 =>
            {
                vec![EffectKind::DamageImmunityIncrease {
                    damage_type: damage_type_bit(p.subtype),
                    percent: immunity_percent(p, magnitude).min(100),
                }]
            }
            // The cost value is the points taken off each hit
            // of the subtype's type, with no limit.
            Family::DamageResistance
                if resistance_amount(p, magnitude) > 0 && damage_type_bit(p.subtype) != 0 =>
            {
                vec![EffectKind::DamageResistance {
                    damage_type: damage_type_bit(p.subtype),
                    amount: resistance_amount(p, magnitude),
                    limit: 0,
                    absorbed: 0,
                }]
            }
            // The cost value is the resistance number.
            Family::ForceResistance if magnitude > 0 => {
                vec![EffectKind::ForceResistanceIncrease { value: magnitude }]
            }
            Family::TrueSeeing => vec![EffectKind::TrueSeeing],
            // The cost value of
            // `iprp_meleecost.2da` is the hit points (or Force points)
            // restored every 6 s and a tick.
            Family::Regeneration if magnitude > 0 => vec![EffectKind::Regenerate {
                amount: magnitude,
                interval_ticks: REGENERATION_INTERVAL_TICKS,
            }],
            Family::ForceRegeneration if magnitude > 0 => {
                vec![EffectKind::RegenerateForcePoints {
                    amount: magnitude,
                    interval_ticks: REGENERATION_INTERVAL_TICKS,
                }]
            }
            // The subtype is the `appearance.2da` row the wearer shows
            // (the property's subtype table is `appearance`); the cost value
            // is unused. The effect is `EffectDisguise`; presentation reads it
            // through `World::effective_appearance`.
            Family::Disguise if p.subtype >= 0 => vec![EffectKind::Disguise {
                appearance: p.subtype,
            }],
            // The unit of the cost value is not in the content.
            Family::BlasterDeflection if magnitude > 0 => {
                vec![EffectKind::BlasterDeflectionIncrease {
                    percent: magnitude.min(100),
                }]
            }
            // The decrease kind adds its value to the roll like
            // the increase kind does.
            Family::BlasterDeflectionDecrease if magnitude > 0 => {
                vec![EffectKind::BlasterDeflectionDecrease {
                    percent: magnitude.min(100),
                }]
            }
            _ => Vec::new(),
        }
    }

    /// What changes in the effects on `owner` if `item` went into `slot`: the
    /// ids of the effects that would go (the ones of the item there, and of an
    /// off-hand item a weapon for both hands pushes out) and the effects the
    /// item would bring. Pure.
    pub(super) fn effects_of_a_swap(
        &self,
        owner: EntityId,
        item: ItemId,
        slot: u8,
    ) -> (Vec<u64>, Vec<EffectKind>) {
        let mut out: Vec<ItemId> = self.items.store.equipped(owner, slot).into_iter().collect();
        if slot == slots::RIGHT_WEAPON
            && self
                .base_item_of(item)
                .is_some_and(|row| uses_both_hands(row, slot, slots::LEFT_WEAPON))
        {
            out.extend(self.items.store.equipped(owner, slots::LEFT_WEAPON));
        }
        let without = out
            .iter()
            .filter_map(|i| self.items.granted.get(i))
            .flat_map(|g| g.effects.iter().copied())
            .collect();
        let with = self.items.store.get(item).map_or_else(Vec::new, |it| {
            self.live_props(it)
                .iter()
                .flat_map(|p| self.property_kinds(slot, p))
                .collect()
        });
        (without, with)
    }

    pub(super) fn count_property(&mut self, key: &str) {
        *self
            .items
            .stats
            .unmodelled
            .entry(key.to_owned())
            .or_insert(0) += 1;
    }

    /// Gives the wearer what the properties of `item` (just placed in `slot`
    /// of `owner`) give. Replaces any grant the item already had.
    /// (v45) The attack bonus `item` gives its wearer while worn in `slot`:
    /// its attack properties less its penalties, the ones an uninstalled
    /// upgrade gates left out, as [`Self::apply_item_properties`] would apply
    /// them. Pure (the equipment comparison reads it).
    pub(crate) fn worn_attack_bonus(&self, item: ItemId, slot: u8) -> i32 {
        let Some(it) = self.items.store.get(item) else {
            return 0;
        };
        self.live_props(it)
            .iter()
            .flat_map(|p| self.property_kinds(slot, p))
            .map(|k| match k {
                EffectKind::AttackIncrease { amount, .. } => amount,
                EffectKind::AttackDecrease { amount, .. } => -amount,
                _ => 0,
            })
            .sum()
    }

    /// What `item` adds to its wearer's defence while worn in `slot`: its defence
    /// properties less its penalties, read as [`Self::worn_attack_bonus`] reads
    /// the attack ones. Pure (the equipment comparison reads it).
    pub(crate) fn worn_defence_bonus(&self, item: ItemId, slot: u8) -> i32 {
        let Some(it) = self.items.store.get(item) else {
            return 0;
        };
        self.live_props(it)
            .iter()
            .flat_map(|p| self.property_kinds(slot, p))
            .map(|k| match k {
                EffectKind::DefenceIncrease { amount, .. } => amount,
                EffectKind::DefenceDecrease { amount, .. } => -amount,
                _ => 0,
            })
            .sum()
    }

    pub(crate) fn apply_item_properties(&mut self, owner: EntityId, item: ItemId, slot: u8) {
        self.remove_item_properties(item);
        let Some((props, waiting, from_upgrades)) = self.items.store.get(item).map(|i| {
            let props = self.live_props(i);
            let gated = i.props.iter().filter(|p| p.upgrade.is_some()).count();
            let plain = i.props.len() - gated;
            let (from_upgrades, waiting) = if self.upgrades_carry_properties() {
                (props.len() - plain, gated)
            } else {
                (props.len() - plain, i.props.len() - props.len())
            };
            (props, waiting, from_upgrades)
        }) else {
            return;
        };
        if props.is_empty() && waiting == 0 || role_of(slot) == SlotRole::Inert {
            if !props.is_empty() || waiting > 0 {
                self.count_property("property:inactive_slot");
            }
            return;
        }
        let mut grant = Grant {
            owner,
            effects: Vec::new(),
            feats: Vec::new(),
        };
        // A property that needs an upgrade acts while that upgrade is
        // installed in the item (ADR-0030 amendment 5); the others are counted.
        for _ in 0..waiting {
            self.count_property("property:needs_upgrade");
        }
        for _ in 0..from_upgrades {
            self.count_property("property:upgrade_active");
        }
        for p in &props {
            if self.prop_is(p.name, BONUS_FEAT) {
                if let Some(s) = self.sheet_mut(owner)
                    && p.subtype >= 0
                    && !s.progression.has_feat(p.subtype)
                {
                    s.progression.feats.push(p.subtype);
                    grant.feats.push(p.subtype);
                }
                continue;
            }
            let kinds = self.property_kinds(slot, p);
            if kinds.is_empty() {
                self.count_unmapped(p, slot);
                continue;
            }
            for kind in kinds {
                if let Some(id) =
                    self.test_apply_effect(owner, kind, EffectDuration::Permanent, 0, Some(owner))
                {
                    grant.effects.push(id);
                    *self
                        .items
                        .stats
                        .unmodelled
                        .entry("property:applied".to_owned())
                        .or_insert(0) += 1;
                } else {
                    self.count_property("property:effect_refused");
                }
            }
        }
        if !grant.effects.is_empty() || !grant.feats.is_empty() {
            self.items.granted.insert(item, grant);
        }
    }

    fn count_unmapped(&mut self, p: &ItemProp, slot: u8) {
        if self.prop_is(p.name, LIMIT_ALIGNMENT)
            || self.prop_is(p.name, LIMIT_CLASS)
            || self.prop_is(p.name, LIMIT_RACE)
            || self.prop_is(p.name, LIMIT_FEAT)
            || matches!(
                p.name,
                LIMIT_GENDER | LIMIT_MEMBER | LIMIT_ABILITY | ARMOUR_DEX_BONUS
            )
            // Acts when the weapon lands a hit, not while worn.
            || self.prop_is(p.name, ON_HIT)
            // The properties read at the hit act from a weapon slot.
            || (self.is_hit_property(p)
                && matches!(role_of(slot), SlotRole::MainHand | SlotRole::OffHand))
            || p.name ==self.script_constant("ITEM_PROPERTY_ACTIVATE_ITEM", 10)
        {
            return;
        }
        if let Some(family) = self.prop_family(p.name) {
            let why = if matches!(
                family,
                Family::AttackBonus
                    | Family::AttackPenalty
                    | Family::Enhancement
                    | Family::DamageBonus
                    | Family::DamagePenalty
            ) && !matches!(role_of(slot), SlotRole::MainHand | SlotRole::OffHand)
            {
                "property:weapon_bound_outside_a_weapon_slot"
            } else if matches!(family, Family::Immunity) {
                "property:no_meaning"
            } else {
                "property:no_value"
            };
            self.count_property(why);
            return;
        }
        let name = UNMODELLED
            .iter()
            .find(|(n, f)| self.script_constant(n, *f) == p.name)
            .map_or_else(
                || format!("property:id_{}", p.name),
                |(n, _)| format!("property:{}", n.trim_start_matches("ITEM_PROPERTY_")),
            );
        self.count_property(&name);
    }

    /// Takes back what `item` gave: its effects and the feats it added.
    pub(crate) fn remove_item_properties(&mut self, item: ItemId) {
        let Some(grant) = self.items.granted.remove(&item) else {
            return;
        };
        for id in grant.effects {
            let _ = self.test_remove_effect(grant.owner, id);
        }
        if let Some(s) = self.sheet_mut(grant.owner) {
            s.progression.feats.retain(|f| !grant.feats.contains(f));
        }
    }

    /// Gives `owner` what every item in its slots gives (a load, a spawn, a
    /// member arriving in a module).
    pub(crate) fn apply_equipped_properties(&mut self, owner: EntityId) {
        // What a creature already wears is not a change of
        // its Constitution: the current hit points stay as loaded.
        let hit_points = self.sheet(owner).map(|s| s.hit_points);
        for (slot, item) in self.items.store.equipment(owner) {
            self.apply_item_properties(owner, item, slot);
        }
        if let (Some(hp), Some(s)) = (hit_points, self.sheet_mut(owner)) {
            s.hit_points = hp;
        }
    }

    /// Edits the sheet of `id` (tests and tools only: a feat, a race, an
    /// alignment). `false` for an entity without a sheet.
    #[doc(hidden)]
    pub fn test_edit_sheet(
        &mut self,
        id: EntityId,
        edit: impl FnOnce(&mut crate::creature::CreatureSheet),
    ) -> bool {
        match self.sheet_mut(id) {
            Some(s) => {
                edit(s);
                true
            }
            None => false,
        }
    }

    /// What the equipped `item` gave, if anything.
    #[must_use]
    pub fn item_grant(&self, item: ItemId) -> Option<&Grant> {
        self.items.granted.get(&item)
    }

    /// The restriction checks of an equip (see the module docs). They apply
    /// to the player and the party; a creature a script dresses is not
    /// checked.
    pub(crate) fn check_restrictions(
        &self,
        owner: EntityId,
        item: ItemId,
        slot: u8,
    ) -> Result<(), ItemRefusal> {
        let Some(it) = self.items.store.get(item) else {
            return Err(ItemRefusal::NoSuchItem);
        };
        let table = &self.items.stat.table;
        let row = table.get(it.base_item);
        if let Some(row) = row {
            self.check_hands(owner, row, slot)?;
        }
        if !self.control.in_party(owner) {
            return Ok(());
        }
        let Some(sheet) = self.sheet(owner) else {
            return Ok(());
        };
        if let Some(row) = row {
            let r = &row.restrict;
            // Only the first listed required feat decides;
            // the all-proficiency feat passes the gate.
            if let Some(first) = r.req_feats.first()
                && !sheet.progression.has_feat(*first)
                && !self.has_all_proficiency(owner)
            {
                return Err(ItemRefusal::NotProficient);
            }
            // 0 anyone, 1 the Human racial group, 2 the
            // Droid racial group; any other value fails.
            let wrong_body = match r.droid_or_human {
                0 => false,
                1 => sheet.race != self.script_constant("RACIAL_TYPE_HUMAN", 6),
                2 => sheet.race != self.script_constant("RACIAL_TYPE_DROID", 5),
                _ => true,
            };
            if wrong_body {
                return Err(ItemRefusal::WrongBody);
            }
            if let Ok(sub) = u32::try_from(sheet.subrace)
                && sub < 32
                && r.deny_subrace & (1 << sub) != 0
            {
                return Err(ItemRefusal::WrongBody);
            }
        }
        self.check_limitations(owner, sheet, &self.live_props(it))
    }

    /// The class, race, feat, alignment and KotOR II limits among `props`,
    /// the live properties of an item ([`World::live_props`]): a limit that
    /// comes with an upgrade counts while the upgrade is installed.
    pub(crate) fn check_limitations(
        &self,
        owner: EntityId,
        sheet: &crate::creature::CreatureSheet,
        props: &[ItemProp],
    ) -> Result<(), ItemRefusal> {
        // Class and race limits: one entry that matches is
        // enough; every feat limit and every alignment limit must match;
        // every kind that is present must be met.
        let mut seen = [false; 4];
        let mut met = [false; 4];
        let mut all_met = [true; 4];
        for p in props {
            let (kind, ok) = if self.prop_is(p.name, LIMIT_CLASS) {
                (0, sheet.classes.iter().any(|c| c.class == p.subtype))
            } else if self.prop_is(p.name, LIMIT_RACE) {
                (1, sheet.race == p.subtype)
            } else if self.prop_is(p.name, LIMIT_FEAT) {
                (2, sheet.progression.has_feat(p.subtype))
            } else if self.prop_is(p.name, LIMIT_ALIGNMENT) {
                (3, alignment_group_matches(p.subtype, sheet.good_evil))
            } else {
                continue;
            };
            seen[kind] = true;
            if matches!(kind, 2 | 3) {
                all_met[kind] &= ok;
            } else {
                met[kind] |= ok;
            }
        }
        if seen[0] && !met[0] {
            return Err(ItemRefusal::ClassLimit);
        }
        if seen[1] && !met[1] {
            return Err(ItemRefusal::WrongBody);
        }
        if seen[2] && !all_met[2] {
            return Err(ItemRefusal::FeatLimit);
        }
        if seen[3] && !all_met[3] {
            return Err(ItemRefusal::AlignmentLimit);
        }
        self.check_kotor_ii_limits(owner, sheet, props)
    }

    /// KotOR II's own limits (ADR-0030 amendment 21): the members an item is
    /// for (one listed is enough), the gender, and the least score of an
    /// ability (each must hold). The score is the base one: no effect or
    /// worn item counts. An item already worn stays
    /// on when a score falls.
    fn check_kotor_ii_limits(
        &self,
        owner: EntityId,
        sheet: &crate::creature::CreatureSheet,
        props: &[ItemProp],
    ) -> Result<(), ItemRefusal> {
        let mut for_members = false;
        let mut for_owner = false;
        for p in props {
            match p.name {
                LIMIT_MEMBER => {
                    for_members = true;
                    for_owner |= match self.items.stat.table.meanings().member(p.subtype) {
                        Some(None) => self.player() == Some(owner),
                        Some(Some(tag)) => self
                            .script
                            .as_deref()
                            .and_then(|s| s.obj(cotoroid_protocol::ScriptObject::Entity(owner)))
                            .is_some_and(|o| o.tag.as_bytes().eq_ignore_ascii_case(tag.as_bytes())),
                        None => false,
                    };
                }
                LIMIT_GENDER if sheet.gender != p.subtype => return Err(ItemRefusal::WrongBody),
                LIMIT_ABILITY => {
                    let least = self.prop_value(p).unwrap_or(0);
                    if Self::base_score(sheet, p.subtype) < least {
                        return Err(ItemRefusal::AbilityLimit);
                    }
                }
                _ => {}
            }
        }
        if for_members && !for_owner {
            return Err(ItemRefusal::WrongBody);
        }
        Ok(())
    }

    /// The base score of an ability (0 to 5: strength to charisma in the
    /// rules' order); one that names none is never too low.
    fn base_score(sheet: &crate::creature::CreatureSheet, ability: i32) -> i32 {
        usize::try_from(ability)
            .ok()
            .and_then(|i| sheet.abilities.to_array().get(i).copied())
            .unwrap_or(i32::MAX)
    }

    /// What an item's properties add to the Dexterity its armour lets through
    /// (KotOR II's `DEXBonusMax`).
    pub(crate) fn armour_dex_bonus(&self, item: ItemId) -> i32 {
        self.items
            .store
            .get(item)
            .map_or(0, |it| self.dex_bonus_of(it))
    }

    pub(super) fn dex_bonus_of(&self, it: &super::Item) -> i32 {
        self.live_props(it)
            .iter()
            .filter(|p| p.name == ARMOUR_DEX_BONUS)
            .filter_map(|p| self.prop_value(p))
            .sum()
    }

    /// The two-hand rule: an off-hand item is refused while the main hand
    /// holds a weapon the off hand cannot go with.
    fn check_hands(
        &self,
        owner: EntityId,
        row: &super::BaseItemRow,
        slot: u8,
    ) -> Result<(), ItemRefusal> {
        let (main_slot, off_slot) = match slot {
            slots::LEFT_WEAPON => (slots::RIGHT_WEAPON, slots::LEFT_WEAPON),
            slots::LEFT_WEAPON_2 => (slots::RIGHT_WEAPON_2, slots::LEFT_WEAPON_2),
            _ => return Ok(()),
        };
        if !row.is_weapon() || !row.allows(off_slot) {
            return Ok(());
        }
        let main_two_handed = self
            .items
            .store
            .equipped(owner, main_slot)
            .and_then(|m| self.base_item_of(m))
            .is_some_and(|r| uses_both_hands(r, main_slot, off_slot));
        if main_two_handed {
            return Err(ItemRefusal::OffHandBlocked);
        }
        Ok(())
    }

    /// Whether `item` is a weapon that uses both hands: put in the main hand
    /// it empties the off hand, and while it is there the off hand refuses
    /// (`OffHandBlocked`). Read by the frontends' item panels.
    #[must_use]
    pub fn item_uses_both_hands(&self, item: ItemId) -> bool {
        self.base_item_of(item)
            .is_some_and(|r| uses_both_hands(r, slots::RIGHT_WEAPON, slots::LEFT_WEAPON))
    }

    /// Which family of weapons `item` belongs to (`None`: no weapon that is
    /// wielded). Read by the frontends' item lists.
    #[must_use]
    pub fn item_weapon_family(&self, item: ItemId) -> Option<super::WeaponFamily> {
        let base = self.item(item)?.base_item;
        if self.is_lightsaber_base(base) {
            return Some(super::WeaponFamily::Lightsaber);
        }
        super::WeaponFamily::of_wield(self.base_item_of(item)?.weapon_wield?)
    }

    /// Equipping a weapon that uses both hands empties the off hand of its
    /// set; returns the item put back in the pack.
    pub(crate) fn empty_off_hand_for(
        &mut self,
        owner: EntityId,
        item: ItemId,
        slot: u8,
    ) -> Option<ItemId> {
        let off_slot = match slot {
            slots::RIGHT_WEAPON => slots::LEFT_WEAPON,
            slots::RIGHT_WEAPON_2 => slots::LEFT_WEAPON_2,
            _ => return None,
        };
        let row = self.base_item_of(item)?;
        if !uses_both_hands(row, slot, off_slot) {
            return None;
        }
        let off = self.items.store.equipped(owner, off_slot)?;
        self.remove_item_properties(off);
        let held = self.add_to_inventory_as(off, owner, super::ops::Arrival::TakenOff);
        self.items.stats.unequips += 1;
        let tick = self.tick();
        self.out.push(CoreEvent::ItemUnequipped {
            tick,
            owner,
            item: off,
            slot: off_slot,
            held_as: held,
        });
        Some(off)
    }
}

/// A weapon uses both hands when it is a weapon that fits the main hand and
/// not the off hand of its set (the data's own statement: two-handed swords,
/// double weapons and rifles list the main hand only).
fn uses_both_hands(row: &super::BaseItemRow, main_slot: u8, off_slot: u8) -> bool {
    row.is_weapon() && row.allows(main_slot) && !row.allows(off_slot)
}

/// The `DAMAGE_TYPE_*` bit of a damage-type subtype row (`1 << row`).
/// The per cent a damage-immunity cost value stands for
/// when the cost table gives none: values 1 to 7 are 5, 10, 25, 50, 75, 90 and
/// 100. A value the table does give wins.
const IMMUNITY_PERCENTS: [i32; 7] = [5, 10, 25, 50, 75, 90, 100];

/// The points a damage-resistance cost value stands for
/// when the cost table gives none: values 1 to 6 are 5, 10, 15, 20, 25 and 30.
const RESISTANCE_AMOUNTS: [i32; 6] = [5, 10, 15, 20, 25, 30];

fn fixed_value(p: &ItemProp, table: &[i32]) -> i32 {
    p.cost_value
        .and_then(|v| usize::try_from(v).ok())
        .and_then(|v| v.checked_sub(1))
        .and_then(|i| table.get(i))
        .copied()
        .unwrap_or(0)
}

fn immunity_percent(p: &ItemProp, from_table: i32) -> i32 {
    if from_table > 0 {
        from_table
    } else {
        fixed_value(p, &IMMUNITY_PERCENTS)
    }
}

fn resistance_amount(p: &ItemProp, from_table: i32) -> i32 {
    if from_table > 0 {
        from_table
    } else {
        fixed_value(p, &RESISTANCE_AMOUNTS)
    }
}

pub(super) fn damage_type_bit(subtype: i32) -> i32 {
    u32::try_from(subtype)
        .ok()
        .filter(|s| *s < 31)
        .map_or(0, |s| 1 << s)
}

/// Whether a creature's alignment is in the group (`iprp_aligngrp`: 0 all,
/// 1 neutral, 2 light, 3 dark).
pub(super) fn alignment_group_matches(group: i32, good_evil: i32) -> bool {
    match group {
        1 => good_evil > DARK_AT_OR_BELOW && good_evil < LIGHT_AT_OR_ABOVE,
        2 => good_evil >= LIGHT_AT_OR_ABOVE,
        3 => good_evil <= DARK_AT_OR_BELOW,
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn damage_type_subtypes_are_bits() {
        assert_eq!(damage_type_bit(0), 1);
        assert_eq!(damage_type_bit(2), 4);
        assert_eq!(damage_type_bit(12), 4096);
        assert_eq!(damage_type_bit(-1), 0);
        assert_eq!(damage_type_bit(40), 0);
    }

    #[test]
    fn alignment_groups_split_the_scale() {
        assert!(alignment_group_matches(0, 0) && alignment_group_matches(0, 100));
        assert!(alignment_group_matches(2, 100) && !alignment_group_matches(2, 50));
        assert!(alignment_group_matches(3, 0) && !alignment_group_matches(3, 50));
        assert!(alignment_group_matches(1, 50) && !alignment_group_matches(1, 90));
    }

    #[test]
    fn a_main_hand_only_weapon_uses_both_hands() {
        let row = |mask: u32| super::super::BaseItemRow {
            label: String::new(),
            equipable_slots: mask,
            max_stack: 1,
            ranged: false,
            dice: Some((1, 6)),
            critical_threat: None,
            critical_multiplier: None,
            weapon_type: None,
            item_class: None,
            weapon_wield: None,
            item_type: None,
            cost_per_mille: None,
            restrict: super::super::restrict::ItemRestrict::default(),
        };
        assert!(uses_both_hands(&row(0x10), 4, 5));
        assert!(!uses_both_hands(&row(0x30), 4, 5), "a one-hander");
        assert!(!uses_both_hands(&row(0x2), 4, 5), "armour is no weapon");
    }

    #[test]
    fn the_family_table_has_no_repeated_constant() {
        let mut names: Vec<&str> = FAMILIES.iter().map(|f| f.0).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), FAMILIES.len());
    }
}
