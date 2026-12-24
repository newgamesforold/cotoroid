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
use super::properties::Family;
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
            if let Some(line) = self.property_text(
                p.name,
                p.subtype,
                p.cost_table.unwrap_or(-1),
                p.cost_value.unwrap_or(-1),
            ) {
                card.properties.push(line);
                card.property_signs
                    .push(property_direction(self.prop_family(p.name)));
            }
        }
        card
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
