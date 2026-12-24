// SPDX-License-Identifier: GPL-3.0-or-later
//! Jedi deflection of blaster bolts (ADR-0022 amendment
//! 23): who may attempt it and what is added to the roll. The roll itself is
//! in [`crate::combat::resolve`].
//!
//! KotOR II asks more (amendment 40, `GameTraits::
//! deflection_weighs_weapon_and_feats`): the shot must do energy damage, a
//! deflection decrease subtracts, a script's deflection effect counts like an
//! item's, the weapon master's Deflect feat adds 1
//! and 1 more for every two levels of the class after the first, and the
//! shooter's highest Precise Shot tier subtracts 2 to 10.
//!
//! Nothing here names a module, tag or resref. The feats and base items are
//! found by their script constants, with the row as a fallback.

use cotoroid_protocol::{EntityId, Facing};

use super::EffectKind;
use crate::world::World;

/// The Jedi Defense chain, highest first: constant, row, what it adds to the
/// roll. The highest held counts; they do not add up.
const JEDI_DEFENSE: [(&str, i32, i32); 3] = [
    ("FEAT_MASTER_JEDI_DEFENSE", 24, 6),
    ("FEAT_ADVANCED_JEDI_DEFENSE", 1, 3),
    ("FEAT_JEDI_DEFENSE", 55, 0),
];

/// The base items that allow an attempt.
const LIGHTSABERS: [(&str, i32); 3] = [
    ("BASE_ITEM_LIGHTSABER", 8),
    ("BASE_ITEM_DOUBLE_BLADED_LIGHTSABER", 9),
    ("BASE_ITEM_SHORT_LIGHTSABER", 10),
];

/// The weapon master's Deflect feat and class, by constant and row.
const DEFLECT_FEAT: (&str, i32) = ("FEAT_DEFLECT", 168);
const WEAPON_MASTER: (&str, i32) = ("CLASS_TYPE_JEDIWEAPONMASTER", 11);

/// KotOR II's Precise Shot chain, highest first: row, what it takes off a
/// deflection of the holder's bolt. By row alone: the game's script constants
/// name the first tiers twice, once for rows no one can take.
const PRECISE_SHOT: [(i32, i32); 5] = [(244, 10), (243, 8), (242, 6), (241, 4), (240, 2)];

/// The powers during which a defender cannot deflect: its saber is thrown.
const LIGHTSABER_THROWS: [(&str, i32); 2] = [
    ("FORCE_POWER_LIGHT_SABER_THROW", 49),
    ("FORCE_POWER_LIGHT_SABER_THROW_ADVANCED", 4),
];

/// Whether two creatures face roughly toward each other: the dot product of
/// their orientations is 0 or less, an angle of at least a quarter turn.
#[must_use]
pub fn faces_toward(defender: Facing, attacker: Facing) -> bool {
    let apart = defender.0.wrapping_sub(attacker.0);
    (Facing::QUARTER_TURN..=Facing::QUARTER_TURN.wrapping_mul(3)).contains(&apart)
}

impl World {
    /// What the Jedi Defense chain adds to the roll of `id`; `None` when it
    /// holds none of the three feats.
    fn jedi_defense_bonus(&self, id: EntityId) -> Option<i32> {
        JEDI_DEFENSE
            .iter()
            .find(|(name, row, _)| self.has_feat(id, self.script_constant(name, *row)))
            .map(|(_, _, bonus)| *bonus)
    }

    /// Whether `base_item` is one of the three lightsaber bases (also read
    /// by the workbench: a lightsaber has two crystal slots).
    pub(crate) fn is_lightsaber_base(&self, base_item: i32) -> bool {
        LIGHTSABERS
            .iter()
            .any(|(name, row)| base_item == self.script_constant(name, *row))
    }

    /// The first item template in the world's static data whose base item is
    /// a lightsaber (a single-bladed one when there is one), by name. The
    /// static data always holds the sabers of `upcrystals.2da`.
    /// Preview tools use it to arm a caster; `None` when
    /// the profile has no lightsaber template.
    #[must_use]
    pub fn lightsaber_template(&self) -> Option<String> {
        let single = self.script_constant(LIGHTSABERS[0].0, LIGHTSABERS[0].1);
        let templates = &self.items.stat.templates;
        templates
            .iter()
            .find(|(_, uti)| uti.base_item == single)
            .or_else(|| {
                templates
                    .iter()
                    .find(|(_, uti)| self.is_lightsaber_base(uti.base_item))
            })
            .map(|(name, _)| name.clone())
    }

    /// The model of a lightsaber somebody or something in the world has: in a
    /// hand, a pack or a container (the lowest item id). A frontend gets
    /// the look of a lit blade ready from it before the first one is drawn.
    #[must_use]
    pub fn lightsaber_model_present(&self) -> Option<String> {
        self.items
            .store
            .iter()
            .filter(|(_, item)| self.is_lightsaber_base(item.base_item))
            .find_map(|(id, _)| self.item_model_resref(id))
    }

    pub(crate) fn holds_lightsaber(&self, id: EntityId) -> bool {
        [false, true].iter().any(|off_hand| {
            self.hand_item(id, *off_hand)
                .and_then(|item| self.items.store.get(item))
                .is_some_and(|it| self.is_lightsaber_base(it.base_item))
        })
    }

    /// Whether the weapon in `id`'s right-hand slot is a
    /// lightsaber (base items 8, 9 and 10): what a lightsaber form needs.
    /// The left hand does not count.
    pub(crate) fn holds_right_hand_lightsaber(&self, id: EntityId) -> bool {
        self.items
            .store
            .equipped(id, crate::items::slots::RIGHT_WEAPON)
            .and_then(|item| self.items.store.get(item))
            .is_some_and(|it| self.is_lightsaber_base(it.base_item))
    }

    fn throwing_lightsaber(&self, id: EntityId) -> bool {
        self.front_cast(id).is_some_and(|(_, cast)| {
            LIGHTSABER_THROWS
                .iter()
                .any(|(name, row)| cast.spell == self.script_constant(name, *row))
        })
    }

    /// Whether `target` may attempt to deflect a ranged attack of
    /// `attacker`. Attacking, casting and being flat-footed do not stop it.
    #[must_use]
    pub fn can_deflect(&self, attacker: EntityId, target: EntityId) -> bool {
        let facing = |id| self.entities.get(&id).map(|e| e.facing);
        self.jedi_defense_bonus(target).is_some()
            && self.sheet(target).is_some_and(|s| s.hit_points > 0)
            && !self.effects.helpless(target)
            && self.holds_lightsaber(target)
            && !self.throwing_lightsaber(target)
            && matches!((facing(target), facing(attacker)), (Some(d), Some(a)) if faces_toward(d, a))
    }

    /// The value of the blaster deflection effects on `id`. KotOR I: those an
    /// equipped item gave, decreases added like increases; a script's adds
    /// nothing. KotOR II: every one, decreases subtracted.
    fn effect_deflection(&self, id: EntityId) -> i32 {
        let granted: Vec<u64> = self
            .items
            .granted
            .values()
            .filter(|g| g.owner == id)
            .flat_map(|g| g.effects.iter().copied())
            .collect();
        let second = self.game.traits().deflection_weighs_weapon_and_feats;
        self.effects
            .of(id)
            .iter()
            .filter(|e| second || granted.contains(&e.id))
            .fold(0i32, |s, e| match e.kind {
                EffectKind::BlasterDeflectionDecrease { percent } if second => {
                    s.saturating_sub(percent)
                }
                EffectKind::BlasterDeflectionIncrease { percent }
                | EffectKind::BlasterDeflectionDecrease { percent } => s.saturating_add(percent),
                _ => s,
            })
    }

    /// What `id` adds to its deflection d20: the chain's
    /// bonus, the base attack bonus of its classes, its deflection effects and
    /// the weapon master's feat. No ability modifier and no level.
    #[must_use]
    pub fn deflection_bonus(&self, id: EntityId) -> i32 {
        let base = self.derived(id).map_or(0, |d| d.values.base_attack_bonus);
        self.jedi_defense_bonus(id)
            .unwrap_or(0)
            .saturating_add(base)
            .saturating_add(self.effect_deflection(id))
            .saturating_add(self.weapon_master_deflection(id))
    }

    /// What the weapon master's Deflect feat adds to the roll of `id`: half
    /// the levels of the class, rounded up.
    fn weapon_master_deflection(&self, id: EntityId) -> i32 {
        if !self.game.traits().deflection_weighs_weapon_and_feats
            || !self.has_feat(id, self.script_constant(DEFLECT_FEAT.0, DEFLECT_FEAT.1))
        {
            return 0;
        }
        let class = self.script_constant(WEAPON_MASTER.0, WEAPON_MASTER.1);
        self.sheet(id).map_or(0, |s| {
            let levels = s
                .classes
                .iter()
                .filter(|c| c.class == class)
                .fold(0i32, |n, c| n.saturating_add(i32::from(c.level).max(0)));
            levels.saturating_add(1) / 2
        })
    }

    /// What the feats of `shooter` take off a deflection of its bolt.
    pub(crate) fn deflection_hindrance(&self, shooter: EntityId) -> i32 {
        if !self.game.traits().deflection_weighs_weapon_and_feats {
            return 0;
        }
        PRECISE_SHOT
            .iter()
            .find(|(row, _)| self.has_feat(shooter, *row))
            .map_or(0, |(_, penalty)| *penalty)
    }

    /// The damage types of the weapons whose bolts can be deflected, 0 for
    /// every weapon's ([`super::rules::AttackEffects::deflectable`]).
    pub(crate) fn deflectable_damage(&self) -> i32 {
        if self.game.traits().deflection_weighs_weapon_and_feats {
            self.script_constant("DAMAGE_TYPE_BLASTER", 4096)
        } else {
            0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opposed_facings_allow_it_and_a_quarter_turn_is_the_limit() {
        let at = |d: u16, a: u16| faces_toward(Facing(d), Facing(a));
        assert!(at(0, 32_768), "face to face");
        assert!(at(0, 16_384), "a quarter turn");
        assert!(at(0, 49_152), "a quarter turn the other way");
        assert!(at(60_000, 27_232), "across the wrap");
        assert!(!at(0, 0), "from behind");
        assert!(!at(0, 16_383));
        assert!(!at(0, 49_153));
    }
}
