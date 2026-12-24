// SPDX-License-Identifier: GPL-3.0-or-later

//! The weapon properties that act at the moment of a hit (`specs/items.md` section 17).
//!
//! Section 14's worn properties are permanent effects on the wearer. These
//! depend on the target or on the roll, so they are read from the weapon of
//! the attacking hand when the round is planned
//! ([`World::attack_inputs`](crate::World), which `Query::AttackPreview`
//! reads too) and enter the combat resolver by the paths it has: attack
//! modifiers, damage modifiers, dice ([`ExtraDamage`]) and the threat range.
//!
//! | Property (`ITEM_PROPERTY_*`) | Reads | Gives |
//! |---|---|---|
//! | `ENHANCEMENT_BONUS_VS_RACIAL_GROUP`, `..._VS_ALIGNMENT_GROUP` | subtype: a `racialtypes.2da` row or an `iprp_aligngrp.2da` row; cost: `iprp_meleecost.2da` `value` | attack bonus, and a damage bonus for values 1 to 5, against a target in the group (as `ENHANCEMENT_BONUS`) |
//! | `ATTACK_BONUS_VS_RACIAL_GROUP`, `..._VS_ALIGNMENT_GROUP` | the same | attack bonus against a target in the group |
//! | `DAMAGE_BONUS_VS_RACIAL_GROUP`, `..._VS_ALIGNMENT_GROUP` | subtype as above; cost: a row of `iprp_damagecost.2da` | the row's flat value (rows 1 to 5) or dice, against a target in the group |
//! | `DAMAGE_BONUS` | subtype: the damage type; cost: a row of `iprp_damagecost.2da` | the bonus keeps its own damage type; rows 1 to 5 add their flat value once (not multiplied), rows 6 to 10 roll 1d4, 1d6, 1d8, 1d10, 2d6 once on a hit and once per critical multiplier on a confirmed critical |
//! | `MASSIVE_CRITICALS` | cost: a row of `iprp_damagecost.2da` | rows 1 to 5 add 1 to 5, rows 6 to 10 roll 1d4 to 2d6, once, outside the multiplier, on a confirmed critical only |
//! | `KEEN` | none | adds one base width to the threat width (see `plan_attacks`) |
//! | `NO_DAMAGE` | none | the weapon's base dice subtotal is zero; later modifiers still apply |
//! | `MONSTER_DAMAGE` | cost: a row of `iprp_monstcost.2da` (`numdice`, `die`) | the damage dice of a natural weapon whose base item has none |
//!
//! A property an upgrade brings acts while the upgrade is installed
//! ([`World::live_props`]).
//! The racial subtype is the target's race (`racialtypes.2da` row =
//! `RACIAL_TYPE_*`); the alignment groups use the light/dark thresholds of the item properties; a
//! target with no sheet is in no racial group and only in the group `All`.
//! The damage type of a racial or alignment bonus (`Param1Value`) is not separated:
//! the bonus joins the weapon's damage and its type.
//!
//! Nothing here names a module, tag or resref of the game.

use std::collections::BTreeMap;

use cotoroid_protocol::{EntityId, Modifier, ModifierSource};

use super::properties::{alignment_group_matches, damage_type_bit};
use super::{ItemId, equipped_weapon, slots};
use crate::combat::resolve::{BonusDamage, ExtraDamage};
use crate::use_actions::ItemProp;
use crate::world::World;

/// The families read at the hit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum HitFamily {
    EnhancementRacial,
    EnhancementAlignment,
    AttackRacial,
    AttackAlignment,
    DamageRacial,
    DamageAlignment,
    DamageDice,
    MassiveCriticals,
    Keen,
    MonsterDamage,
    NoDamage,
    Enhancement,
}

/// Property constants read at the hit, with the K1 value used when the
/// profile has no registry.
const HIT_FAMILIES: [(&str, i32, HitFamily); 12] = [
    (
        "ITEM_PROPERTY_ENHANCEMENT_BONUS_VS_RACIAL_GROUP",
        7,
        HitFamily::EnhancementRacial,
    ),
    (
        "ITEM_PROPERTY_ENHANCEMENT_BONUS_VS_ALIGNMENT_GROUP",
        6,
        HitFamily::EnhancementAlignment,
    ),
    (
        "ITEM_PROPERTY_ATTACK_BONUS_VS_RACIAL_GROUP",
        40,
        HitFamily::AttackRacial,
    ),
    (
        "ITEM_PROPERTY_ATTACK_BONUS_VS_ALIGNMENT_GROUP",
        39,
        HitFamily::AttackAlignment,
    ),
    (
        "ITEM_PROPERTY_DAMAGE_BONUS_VS_RACIAL_GROUP",
        13,
        HitFamily::DamageRacial,
    ),
    (
        "ITEM_PROPERTY_DAMAGE_BONUS_VS_ALIGNMENT_GROUP",
        12,
        HitFamily::DamageAlignment,
    ),
    ("ITEM_PROPERTY_DAMAGE_BONUS", 11, HitFamily::DamageDice),
    (
        "ITEM_PROPERTY_MASSIVE_CRITICALS",
        49,
        HitFamily::MassiveCriticals,
    ),
    ("ITEM_PROPERTY_KEEN", 28, HitFamily::Keen),
    ("ITEM_PROPERTY_MONSTER_DAMAGE", 51, HitFamily::MonsterDamage),
    ("ITEM_PROPERTY_NO_DAMAGE", 31, HitFamily::NoDamage),
    ("ITEM_PROPERTY_ENHANCEMENT_BONUS", 5, HitFamily::Enhancement),
];

/// One row of the damage cost table, read for a bonus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct DamageRow {
    pub flat: i32,
    pub dice: Option<(u32, u32)>,
}

/// What a weapon's properties add to one attack on one target.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct HitProps {
    /// The attack bonus.
    pub attack: i32,
    /// The flat damage bonus.
    pub damage: i32,
    /// The dice.
    pub dice: Vec<ExtraDamage>,
    /// The typed bonuses of `DAMAGE_BONUS` and
    /// the massive criticals.
    pub bonus: Vec<BonusDamage>,
}

impl HitProps {
    /// Adds the bonuses to an attack's modifier lists (`bonus`, `damage`),
    /// each as one `Effect` modifier when it is not zero.
    pub(crate) fn add_to(&self, bonus: &mut Vec<Modifier>, damage: &mut Vec<Modifier>) {
        if self.attack != 0 {
            bonus.push(Modifier {
                source: ModifierSource::Effect,
                value: self.attack,
            });
        }
        if self.damage != 0 {
            damage.push(Modifier {
                source: ModifierSource::Effect,
                value: self.damage,
            });
        }
    }
}

impl World {
    fn hit_family(&self, id: i32) -> Option<HitFamily> {
        HIT_FAMILIES
            .iter()
            .find(|(n, f, _)| self.script_constant(n, *f) == id)
            .map(|(_, _, fam)| *fam)
    }

    /// Whether `id` is a property read at the hit (so it is not an effect
    /// and not a counted, unmodelled one).
    pub(super) fn is_hit_property(&self, p: &ItemProp) -> bool {
        match self.hit_family(p.name) {
            Some(HitFamily::DamageDice) => self.damage_bonus_row(p).is_some(),
            Some(_) => true,
            None => false,
        }
    }

    /// The dice a `DAMAGE_BONUS` row stands for (`None` for a flat row, or
    /// when the cost tables were not loaded).
    pub(super) fn damage_dice_of(&self, p: &ItemProp) -> Option<(u32, u32)> {
        self.items
            .stat
            .table
            .costs()
            .row(p.cost_table?, p.cost_value?)?
            .dice
    }

    /// What a row of `iprp_damagecost.2da` gives:
    /// rows 1 to 5 their flat value, a row of dice (6 to 10) its dice; `None`
    /// for any other row.
    pub(super) fn damage_bonus_row(&self, p: &ItemProp) -> Option<DamageRow> {
        if let Some(dice) = self.damage_dice_of(p) {
            return Some(DamageRow {
                flat: 0,
                dice: Some(dice),
            });
        }
        p.cost_value
            .filter(|r| (1..=5).contains(r))
            .map(|flat| DamageRow { flat, dice: None })
    }

    /// The item of the hand an attack is made with: the equipped weapon (or
    /// natural weapon) for the main hand, the left-hand item for the off
    /// hand (the double weapon itself when the left hand holds nothing).
    pub(crate) fn hand_item(&self, actor: EntityId, off_hand: bool) -> Option<ItemId> {
        if off_hand {
            self.items
                .store
                .equipped(actor, slots::LEFT_WEAPON)
                .or_else(|| equipped_weapon(self, actor))
        } else {
            equipped_weapon(self, actor)
        }
    }

    /// The live properties of `item` that are read at the hit, with their
    /// family (an upgrade the property needs must be installed).
    fn live_hit_properties(&self, item: ItemId) -> Vec<(HitFamily, ItemProp)> {
        let Some(it) = self.items.store.get(item) else {
            return Vec::new();
        };
        self.live_props(it)
            .into_iter()
            .filter_map(|p| self.hit_family(p.name).map(|f| (f, p)))
            .collect()
    }

    /// The damage power of a blow by `actor`'s hand: the
    /// greatest live `ENHANCEMENT_BONUS` value of the hand's weapon (the value
    /// read, upgrade-gated), mapped by
    /// [`World::damage_power_of_enhancement`]; `DAMAGE_POWER_NORMAL` with no
    /// weapon or no enhancement.
    pub(crate) fn weapon_damage_power(&self, actor: EntityId, off_hand: bool) -> i32 {
        let value = self
            .hand_item(actor, off_hand)
            .map_or(0, |item| self.enhancement_value(item));
        self.damage_power_of_enhancement(value)
    }

    /// (Combat hints) [`Self::weapon_damage_power`] of `item` as if it were
    /// in the hand.
    pub(crate) fn item_damage_power(&self, item: ItemId) -> i32 {
        self.damage_power_of_enhancement(self.enhancement_value(item))
    }

    /// The greatest live `ENHANCEMENT_BONUS` value of `item` (0 for none).
    fn enhancement_value(&self, item: ItemId) -> i32 {
        self.live_hit_properties(item)
            .iter()
            .filter(|(f, _)| *f == HitFamily::Enhancement)
            .map(|(_, p)| self.hit_value(p))
            .max()
            .unwrap_or(0)
    }

    /// The number a property's cost row gives (`iprp_meleecost.2da`'s
    /// `value`).
    fn hit_value(&self, p: &ItemProp) -> i32 {
        self.prop_value(p).unwrap_or(0).max(0)
    }

    /// Whether the item's property list makes its weapon keen.
    pub(crate) fn is_keen(&self, item: ItemId) -> bool {
        self.live_hit_properties(item)
            .iter()
            .any(|(f, _)| *f == HitFamily::Keen)
    }

    /// Whether the item makes its weapon deal no base damage (`NO_DAMAGE`).
    pub(crate) fn has_no_damage(&self, item: ItemId) -> bool {
        self.live_hit_properties(item)
            .iter()
            .any(|(f, _)| *f == HitFamily::NoDamage)
    }

    /// The dice a natural weapon gets from its monster-damage property (the
    /// first live one that gives dice).
    pub(crate) fn monster_damage_dice(&self, item: ItemId) -> Option<(u32, u32)> {
        let costs = self.items.stat.table.costs();
        self.live_hit_properties(item)
            .into_iter()
            .filter(|(f, _)| *f == HitFamily::MonsterDamage)
            .find_map(|(_, p)| costs.row(p.cost_table?, p.cost_value?)?.dice)
    }

    /// What `item`'s properties add to an attack on `target`.
    pub(crate) fn weapon_hit_props(&self, item: ItemId, target: EntityId) -> HitProps {
        let sheet = self.sheet(target);
        self.weapon_hit_props_on(item, sheet.map(|s| s.race), sheet.map(|s| s.good_evil))
    }

    /// [`Self::weapon_hit_props`] on a target of `race` and alignment
    /// `good_evil`; `None` for a target that is not named, which is in no
    /// racial group and only in the alignment group `All`.
    pub(crate) fn weapon_hit_props_on(
        &self,
        item: ItemId,
        race: Option<i32>,
        good_evil: Option<i32>,
    ) -> HitProps {
        let in_racial = |p: &ItemProp| race == Some(p.subtype);
        let in_alignment = |p: &ItemProp| match good_evil {
            Some(ge) => alignment_group_matches(p.subtype, ge),
            None => p.subtype == 0,
        };
        let mut out = HitProps::default();
        // Group bonuses sharing a group kind (racial or
        // alignment) and a subtype keep only the greatest: one attack value and
        // one damage contribution per key. Different keys add. A damage
        // contribution is a flat value or a row of dice; the greater is the one
        // with the greater average (twice the flat value, or count * (sides + 1)),
        // and on a tie the first stays.
        let mut group_attack: BTreeMap<(bool, i32), i32> = BTreeMap::new();
        let mut group_damage: BTreeMap<(bool, i32), (i64, GroupDamage)> = BTreeMap::new();
        for (family, p) in self.live_hit_properties(item) {
            match family {
                HitFamily::EnhancementRacial | HitFamily::EnhancementAlignment => {
                    let hit = if family == HitFamily::EnhancementRacial {
                        in_racial(&p)
                    } else {
                        in_alignment(&p)
                    };
                    let value = self.hit_value(&p);
                    let key = (family == HitFamily::EnhancementAlignment, p.subtype);
                    if hit && value > 0 {
                        keep_greatest(&mut group_attack, key, value);
                        if (1..=5).contains(&value) {
                            keep_greatest_damage(&mut group_damage, key, GroupDamage::Flat(value));
                        }
                    }
                }
                HitFamily::AttackRacial | HitFamily::AttackAlignment => {
                    let hit = if family == HitFamily::AttackRacial {
                        in_racial(&p)
                    } else {
                        in_alignment(&p)
                    };
                    if hit {
                        let key = (family == HitFamily::AttackAlignment, p.subtype);
                        keep_greatest(&mut group_attack, key, self.hit_value(&p));
                    }
                }
                HitFamily::DamageRacial | HitFamily::DamageAlignment => {
                    let hit = if family == HitFamily::DamageRacial {
                        in_racial(&p)
                    } else {
                        in_alignment(&p)
                    };
                    if hit {
                        let key = (family == HitFamily::DamageAlignment, p.subtype);
                        if let Some((count, sides)) = self.damage_dice_of(&p) {
                            keep_greatest_damage(
                                &mut group_damage,
                                key,
                                GroupDamage::Dice(count, sides),
                            );
                        } else if let Some(row) = p.cost_value.filter(|r| (1..=5).contains(r)) {
                            keep_greatest_damage(&mut group_damage, key, GroupDamage::Flat(row));
                        }
                    }
                }
                HitFamily::DamageDice => {
                    if let Some(row) = self.damage_bonus_row(&p) {
                        out.bonus.push(BonusDamage {
                            damage_type: damage_type_bit(p.subtype),
                            flat: row.flat,
                            dice: row.dice,
                            on_critical_only: false,
                        });
                    }
                }
                HitFamily::MassiveCriticals => {
                    if let Some(row) = self.damage_bonus_row(&p) {
                        out.bonus.push(BonusDamage {
                            damage_type: 0,
                            flat: row.flat,
                            dice: row.dice,
                            on_critical_only: true,
                        });
                    }
                }
                // The attack bonus is the worn effect; the
                // damage of values 1 to 5 is added once, never multiplied, in the
                // weapon's own type.
                HitFamily::Enhancement => {
                    let value = self.hit_value(&p);
                    if (1..=5).contains(&value) {
                        out.bonus.push(BonusDamage {
                            damage_type: 0,
                            flat: value,
                            dice: None,
                            on_critical_only: false,
                        });
                    }
                }
                HitFamily::Keen | HitFamily::MonsterDamage | HitFamily::NoDamage => {}
            }
        }
        out.attack = out
            .attack
            .saturating_add(group_attack.values().sum::<i32>());
        for (_, g) in group_damage.into_values() {
            match g {
                GroupDamage::Flat(v) => out.damage = out.damage.saturating_add(v),
                GroupDamage::Dice(count, sides) => out.dice.push(ExtraDamage {
                    count,
                    sides,
                    critical_only: false,
                }),
            }
        }
        out
    }
}

/// One group damage contribution.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GroupDamage {
    Flat(i32),
    Dice(u32, u32),
}

impl GroupDamage {
    /// Twice the average, so flat values and dice compare as integers.
    fn score(self) -> i64 {
        match self {
            Self::Flat(v) => 2 * i64::from(v),
            Self::Dice(count, sides) => i64::from(count) * (i64::from(sides) + 1),
        }
    }
}

/// Keeps the greater of the value held under `key` and `value`.
fn keep_greatest(map: &mut BTreeMap<(bool, i32), i32>, key: (bool, i32), value: i32) {
    let slot = map.entry(key).or_insert(value);
    *slot = (*slot).max(value);
}

/// Keeps the contribution with the greater average under `key`; the first
/// stays on a tie.
fn keep_greatest_damage(
    map: &mut BTreeMap<(bool, i32), (i64, GroupDamage)>,
    key: (bool, i32),
    value: GroupDamage,
) {
    let score = value.score();
    match map.get(&key) {
        Some((held, _)) if *held >= score => {}
        _ => {
            map.insert(key, (score, value));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hit_families_have_no_repeated_constant() {
        let mut names: Vec<&str> = HIT_FAMILIES.iter().map(|f| f.0).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), HIT_FAMILIES.len());
        let mut ids: Vec<i32> = HIT_FAMILIES.iter().map(|f| f.1).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), HIT_FAMILIES.len());
    }

    #[test]
    fn the_modifiers_of_nothing_add_nothing() {
        let (mut b, mut d) = (Vec::new(), Vec::new());
        HitProps::default().add_to(&mut b, &mut d);
        assert!(b.is_empty() && d.is_empty());
        HitProps {
            attack: 2,
            damage: 3,
            dice: Vec::new(),
            bonus: Vec::new(),
        }
        .add_to(&mut b, &mut d);
        assert_eq!((b[0].value, d[0].value), (2, 3));
    }
}
