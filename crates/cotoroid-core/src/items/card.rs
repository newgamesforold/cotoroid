// SPDX-License-Identifier: GPL-3.0-or-later

//! The numbers an item screen shows next to an item: the weapon's damage dice and type, its critical data, an
//! armour's base defence and Dexterity cap, the attack, damage and defence
//! the item's properties add, and each property as a line of text.
//!
//! Read-only and presentation: nothing here is saved, hashed or sent in an
//! event. The figures come from the item's `baseitems.2da` row (through the
//! rules handle) and from the same property families the equip code maps to
//! effects (`properties.rs`), so a screen that subtracts two cards shows what
//! the core would give. Properties that wait for an upgrade that is not
//! installed count for nothing and are not listed.

use super::ItemId;
use super::properties::{ARMOUR_DEX_BONUS, Family, LIMIT_ABILITY, LIMIT_GENDER, LIMIT_MEMBER};
use super::propnames::PropertyWords;
use crate::world::World;

/// The figures of one item.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ItemCard {
    /// The damage dice `(count, sides)` of a weapon.
    pub dice: Option<(u32, u32)>,
    /// `damageflags` of the base item (a mask of `DAMAGE_TYPE_*` bits).
    pub damage_flags: Option<i64>,
    /// The lowest natural d20 that threatens a critical (20: only a 20).
    pub crit_from: Option<i32>,
    /// The critical multiplier.
    pub crit_multiplier: Option<i32>,
    /// A ranged weapon.
    pub ranged: bool,
    /// `baseac` of an armour base item (`None` for other items).
    pub base_defence: Option<i32>,
    /// The Dexterity bonus cap of an armour (`None`: no cap).
    pub dex_cap: Option<i32>,
    /// Attack the properties add (negative for a penalty).
    pub attack_bonus: i32,
    /// Damage the properties add per hit, the flat part.
    pub damage_bonus: i32,
    /// Dice of damage the properties add per hit, `(count, sides)` each.
    pub damage_dice: Vec<(u32, u32)>,
    /// Defence the properties add.
    pub defence_bonus: i32,
    /// Every active property as a line of text.
    pub properties: Vec<String>,
    /// The direction of each line of `properties` (same length and order):
    /// 1 when a higher number is better, -1 for a penalty (a higher number is
    /// worse; having the property is bad), 0 when unknown or neutral. Lets a
    /// screen compare two items without reading the wording.
    pub property_signs: Vec<i8>,
    /// What each line of `properties` is made of (same length and order), for
    /// a screen with words of its own.
    pub property_parts: Vec<PropertyParts>,
}

/// What a property does, for a screen that says it in its own words.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum PropertyKind {
    AbilityBonus,
    AbilityPenalty,
    Defence,
    DefencePenalty,
    DefenceAgainstAlignment,
    DefenceAgainstRace,
    Enhancement,
    Attack,
    AttackPenalty,
    AttackAgainstAlignment,
    AttackAgainstRace,
    Damage,
    DamagePenalty,
    DamageAgainstAlignment,
    DamageAgainstRace,
    DamageOnCritical,
    /// A share of a type of damage that is taken away.
    DamageImmunity,
    /// So much of a type of damage is taken away from each hit.
    DamageResistance,
    Immunity,
    ForceResistance,
    /// Saves against a cause, and one of the three saves (or all).
    SaveAgainst,
    SaveAgainstPenalty,
    Save,
    SavePenalty,
    Skill,
    SkillPenalty,
    BlasterDeflection,
    Regeneration,
    ForceRegeneration,
    Keen,
    OnHit,
    Feat,
    NeedsFeat,
    NeedsAlignment,
    NeedsClass,
    NeedsRace,
    NeedsGender,
    /// Only for one person.
    NeedsPerson,
    NeedsAbility,
    DexterityCap,
    /// What it does when it is used.
    Use,
    /// What kind of mine it is.
    Trap,
    /// Anything else. The words of the game say what.
    #[default]
    Other,
}

/// One property, part by part.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PropertyParts {
    pub kind: PropertyKind,
    /// The row of the table of what it is about, whose names are in `words`.
    pub subtype: i32,
    /// The number of its value, without a sign.
    pub amount: Option<i32>,
    pub words: PropertyWords,
}

impl World {
    /// The card of an item; `None` for an unknown item. A benched
    /// companion's worn item has one too (the upgrade bench lists it,
    /// ADR-0030 amendment 16).
    #[must_use]
    pub fn item_card(&self, id: ItemId) -> Option<ItemCard> {
        let item = self.item(id).or_else(|| self.benched_item(id))?;
        Some(self.card_of(item))
    }

    /// The card of an item value (an item as it would be, for a preview).
    pub(crate) fn card_of(&self, item: &super::Item) -> ItemCard {
        let mut card = ItemCard::default();
        let base = u32::try_from(item.base_item).ok().and_then(|b| {
            self.rules
                .as_ref()?
                .base_items
                .get(cotoroid_rules::BaseItemId(b))
        });
        if let Some(row) = base {
            card.dice = row.damage.map(|d| (d.count, d.sides));
            card.damage_flags = row.damage_flags;
            card.crit_from = row.critical_threat_range().map(|(lo, _)| lo);
            card.crit_multiplier = row.critical_multiplier;
            card.ranged = row.ranged;
            if row.damage.is_none() {
                card.base_defence = row.base_ac.filter(|ac| *ac > 0);
                card.dex_cap = row.dex_cap().map(|cap| cap + self.dex_bonus_of(item));
            }
        }
        for p in &self.live_props(item) {
            let magnitude = self.prop_value(p).map_or(0, i32::abs);
            match self.prop_family(p.name) {
                Some(Family::AttackBonus) => card.attack_bonus += magnitude,
                Some(Family::AttackPenalty) => card.attack_bonus -= magnitude,
                Some(Family::Enhancement) => {
                    card.attack_bonus += magnitude;
                    if (1..=5).contains(&magnitude) {
                        card.damage_bonus += magnitude;
                    }
                }
                // The cost value is a row of the damage cost table: 1 to 5 are
                // flat, the rest dice.
                Some(Family::DamageBonus) => {
                    if let Some(row) = self.damage_bonus_row(p) {
                        card.damage_bonus += row.flat;
                        card.damage_dice.extend(row.dice);
                    }
                }
                Some(Family::DamagePenalty) if (1..=5).contains(&magnitude) => {
                    card.damage_bonus -= magnitude;
                }
                Some(Family::AcBonus) => card.defence_bonus += magnitude,
                Some(Family::AcPenalty) => card.defence_bonus -= magnitude,
                _ => {}
            }
            if let Some(words) = self.property_words(
                p.name,
                p.subtype,
                p.cost_table.unwrap_or(-1),
                p.cost_value.unwrap_or(-1),
            ) {
                card.properties.push(words.line());
                card.property_parts.push(PropertyParts {
                    kind: self.property_kind(p.name),
                    subtype: p.subtype,
                    amount: self.prop_value(p).map(i32::abs),
                    words,
                });
                card.property_signs
                    .push(property_direction(self.prop_family(p.name)));
            }
        }
        card
    }

    /// What kind of property a row of `itempropdef.2da` is.
    #[must_use]
    pub fn property_kind(&self, id: i32) -> PropertyKind {
        /// What only KotOR II has.
        const SECOND: [(i32, PropertyKind); 4] = [
            (LIMIT_GENDER, PropertyKind::NeedsGender),
            (LIMIT_MEMBER, PropertyKind::NeedsPerson),
            (ARMOUR_DEX_BONUS, PropertyKind::DexterityCap),
            (LIMIT_ABILITY, PropertyKind::NeedsAbility),
        ];
        if let Some(kind) = self.prop_family(id).and_then(PropertyKind::of) {
            return kind;
        }
        let own = KINDS
            .iter()
            .find(|(name, value, _)| self.script_constant(name, *value) == id)
            .map(|(_, _, kind)| *kind);
        let second = || {
            let found = SECOND.iter().find(|(row, _)| *row == id);
            found.map(|(_, kind)| *kind)
        };
        own.or_else(second).unwrap_or_default()
    }
}

/// Kinds of property that the equip code has no family for: the script
/// constant, its value, and the kind.
const KINDS: [(&str, i32, PropertyKind); 16] = {
    use PropertyKind::*;
    [
        (
            "ITEM_PROPERTY_AC_BONUS_VS_ALIGNMENT_GROUP",
            2,
            DefenceAgainstAlignment,
        ),
        (
            "ITEM_PROPERTY_AC_BONUS_VS_RACIAL_GROUP",
            4,
            DefenceAgainstRace,
        ),
        ("ITEM_PROPERTY_BONUS_FEAT", 9, Feat),
        ("ITEM_PROPERTY_ACTIVATE_ITEM", 10, Use),
        (
            "ITEM_PROPERTY_DAMAGE_BONUS_VS_ALIGNMENT_GROUP",
            12,
            DamageAgainstAlignment,
        ),
        (
            "ITEM_PROPERTY_DAMAGE_BONUS_VS_RACIAL_GROUP",
            13,
            DamageAgainstRace,
        ),
        ("ITEM_PROPERTY_KEEN", 28, Keen),
        ("ITEM_PROPERTY_ON_HIT_PROPERTIES", 32, OnHit),
        (
            "ITEM_PROPERTY_ATTACK_BONUS_VS_ALIGNMENT_GROUP",
            39,
            AttackAgainstAlignment,
        ),
        (
            "ITEM_PROPERTY_ATTACK_BONUS_VS_RACIAL_GROUP",
            40,
            AttackAgainstRace,
        ),
        (
            "ITEM_PROPERTY_USE_LIMITATION_ALIGNMENT_GROUP",
            43,
            NeedsAlignment,
        ),
        ("ITEM_PROPERTY_USE_LIMITATION_CLASS", 44, NeedsClass),
        ("ITEM_PROPERTY_USE_LIMITATION_RACIAL_TYPE", 45, NeedsRace),
        ("ITEM_PROPERTY_TRAP", 46, Trap),
        ("ITEM_PROPERTY_MASSIVE_CRITICALS", 49, DamageOnCritical),
        ("ITEM_PROPERTY_USE_LIMITATION_FEAT", 57, NeedsFeat),
    ]
};

impl PropertyKind {
    fn of(family: Family) -> Option<Self> {
        Some(match family {
            Family::AbilityBonus => Self::AbilityBonus,
            Family::AbilityPenalty => Self::AbilityPenalty,
            Family::AcBonus => Self::Defence,
            Family::AcPenalty => Self::DefencePenalty,
            Family::Enhancement => Self::Enhancement,
            Family::AttackBonus => Self::Attack,
            Family::AttackPenalty => Self::AttackPenalty,
            Family::DamageBonus => Self::Damage,
            Family::DamagePenalty => Self::DamagePenalty,
            Family::SaveElement => Self::SaveAgainst,
            Family::SaveSpecific => Self::Save,
            Family::SaveElementPenalty => Self::SaveAgainstPenalty,
            Family::SaveSpecificPenalty => Self::SavePenalty,
            Family::SkillBonus => Self::Skill,
            Family::SkillPenalty => Self::SkillPenalty,
            Family::Immunity => Self::Immunity,
            Family::DamageImmunity => Self::DamageImmunity,
            Family::DamageResistance => Self::DamageResistance,
            Family::ForceResistance => Self::ForceResistance,
            // The decrease kind adds its value to the roll, like the increase.
            Family::BlasterDeflection | Family::BlasterDeflectionDecrease => {
                Self::BlasterDeflection
            }
            Family::Regeneration => Self::Regeneration,
            Family::ForceRegeneration => Self::ForceRegeneration,
            Family::TrueSeeing | Family::Disguise => return None,
        })
    }
}

/// Whether a bigger number on a property is better (1), worse (-1) or the
/// family says nothing about it (0). The penalty families are the "lower is
/// better" ones: the property itself is a drawback.
fn property_direction(family: Option<Family>) -> i8 {
    match family {
        Some(
            Family::AbilityPenalty
            | Family::AcPenalty
            | Family::AttackPenalty
            | Family::DamagePenalty
            | Family::SaveElementPenalty
            | Family::SaveSpecificPenalty
            | Family::SkillPenalty,
        ) => -1,
        Some(
            Family::AbilityBonus
            | Family::AcBonus
            | Family::Enhancement
            | Family::AttackBonus
            | Family::DamageBonus
            | Family::SaveElement
            | Family::SaveSpecific
            | Family::SkillBonus
            | Family::DamageResistance
            | Family::ForceResistance
            | Family::BlasterDeflection
            // The decrease kind adds its value to the roll, like the increase.
            | Family::BlasterDeflectionDecrease
            | Family::Regeneration
            | Family::ForceRegeneration,
        ) => 1,
        Some(Family::Immunity | Family::DamageImmunity | Family::TrueSeeing | Family::Disguise)
        | None => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bonus_reads_up_and_a_penalty_reads_down() {
        assert_eq!(property_direction(Some(Family::AbilityBonus)), 1);
        assert_eq!(property_direction(Some(Family::AcBonus)), 1);
        assert_eq!(property_direction(Some(Family::AbilityPenalty)), -1);
        assert_eq!(property_direction(Some(Family::AcPenalty)), -1);
        assert_eq!(property_direction(Some(Family::AttackPenalty)), -1);
        assert_eq!(property_direction(Some(Family::DamagePenalty)), -1);
        assert_eq!(property_direction(Some(Family::SaveElementPenalty)), -1);
        assert_eq!(property_direction(Some(Family::SaveSpecificPenalty)), -1);
        assert_eq!(property_direction(Some(Family::SkillPenalty)), -1);
        assert_eq!(property_direction(Some(Family::Immunity)), 0);
        assert_eq!(property_direction(None), 0);
    }
}
