// SPDX-License-Identifier: GPL-3.0-or-later

//! The weapon input of an attack (ADR-0022 decision 5): the damage dice,
//! the damage type, the critical threat and multiplier, ranged or melee,
//! and the reach.
//!
//! **Equipment (ADR-0025).** [`World::weapon_profile`] reads the weapon
//! [`crate::items::equipped_weapon`] names (the unarmed default without one,
//! or a profile a test installed). The profile of an equipped weapon is
//! [`WeaponProfile::from_base_item`] of its `baseitems.2da` row (through the
//! rules handle), and a creature weapon (a claw or bite slot) is the same
//! with [`WeaponSource::CreatureWeapon`].
//!
//! Unarmed default: one d4 of bludgeoning damage
//! (KotOR.js `CombatAttackData.calculateDamage`), a critical threat only on
//! a natural 20 and a multiplier of 2 (reone and KotOR.js agree), melee,
//! reach [`MELEE_RANGE_MM`] (the gap rule of [`World::attack_range_mm`] for
//! two bodies). reone deals 1 point and xoreos `1 + STR`
//! instead.

use cotoroid_protocol::{EntityId, WeaponSource};
use cotoroid_rules::BaseItemRow;
use serde::{Deserialize, Serialize};

use crate::world::World;

/// **Provisional** melee reach where a fighter has no body radius (two bodies
/// have the gap rule, [`World::attack_range_mm`]): 2 m of ground distance (reone
/// `kDefaultAttackRange`, KotOR.js `ActionPhysicalAttacks` 2.0; xoreos 1 m); pinned by `the_melee_reach_is_pinned`.
pub const MELEE_RANGE_MM: i64 = 2_000;

/// **Provisional** least gap between the edges of two melee fighters' bodies at
/// which a melee attack starts, in millimetres. A melee weapon's gap is its
/// row's `prefattackdist` (0.5 m on the sword rows of the shipped
/// `baseitems.2da`) but never less than this, and this is the gap of the
/// unarmed default and of a row without one. 0.62 m puts two humans (0.4 m
/// bodies) at most 1.42 m apart (0.6 m, 1.4 m apart, was
/// "really close"; 0.8 m, 1.6 m apart, was found still too far apart;
/// at 0.5 m, 1.3 m apart, the bodies overlap in the lunge, which reaches
/// 0.68 m; at 2 m the blades stop short). The attack range is this plus the
/// two body radii ([`World::attack_range_mm`]).
pub const MELEE_GAP_MM: i64 = 620;

/// **Provisional** reach of a ranged weapon whose base item gives none:
/// 15 m (KotOR.js `ActionPhysicalAttacks`).
pub const RANGED_RANGE_MM: i64 = 15_000;

/// The unarmed damage die.
pub const UNARMED_DIE: u32 = 4;

/// `DAMAGE_TYPE_BLUDGEONING` when the registry does not declare it (the
/// value both profiles carry).
const BLUDGEONING_FALLBACK: i32 = 1;

/// What an attack rolls with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WeaponProfile {
    /// Where it comes from.
    pub source: WeaponSource,
    /// Damage dice.
    pub dice: u32,
    /// Faces per die.
    pub sides: u32,
    /// The damage type (`DAMAGE_TYPE_*` bits).
    pub damage_type: i32,
    /// `critthreat`: the natural d20 values `21 - n ..= 20` threaten.
    pub threat: i32,
    /// `crithitmult`.
    pub multiplier: u32,
    /// What the sum of the damage dice is multiplied by before anything is
    /// added (a KotOR II creature with a multiplier set); 1 for every
    /// other weapon.
    pub base_factor: u32,
    /// Ranged (Dexterity to hit, no Strength to damage).
    pub ranged: bool,
    /// Reach: ground distance in millimetres.
    pub range_mm: i64,
    /// Melee only: the preferred gap between the two fighters' bodies,
    /// edge to edge (`prefattackdist`), in millimetres. With it, and with a
    /// body radius for both fighters, the reach is the two radii plus this
    /// gap ([`World::attack_range_mm`]); without it (or without a radius)
    /// `range_mm` is the distance between the centres.
    pub gap_mm: Option<i64>,
}

impl WeaponProfile {
    /// The unarmed default with damage type `bludgeoning`.
    #[must_use]
    pub const fn unarmed(bludgeoning: i32) -> Self {
        Self {
            source: WeaponSource::Unarmed,
            dice: 1,
            sides: UNARMED_DIE,
            damage_type: bludgeoning,
            threat: 1,
            multiplier: 2,
            base_factor: 1,
            ranged: false,
            range_mm: MELEE_RANGE_MM,
            gap_mm: Some(MELEE_GAP_MM),
        }
    }

    /// The profile of a weapon's `baseitems.2da` row: `numdice`/`dietoroll`,
    /// `damageflags`, `critthreat`, `crithitmult`, `rangedweapon` and
    /// `maxattackrange` (thousandths of a metre are millimetres). `None` for
    /// a row with no damage dice (not a weapon). Missing critical data take
    /// the unarmed values (a threat of 1, a multiplier of 2, as reone and
    /// KotOR.js default).
    #[must_use]
    pub fn from_base_item(row: &BaseItemRow, source: WeaponSource) -> Option<Self> {
        let damage = row.damage?;
        let range_mm = match (row.ranged, row.max_attack_range_x1000) {
            (true, Some(r)) if r > 0 => i64::from(r),
            (true, _) => RANGED_RANGE_MM,
            (false, _) => MELEE_RANGE_MM,
        };
        let gap_mm = (!row.ranged).then(|| {
            row.preferred_attack_distance_x1000
                .filter(|g| *g >= 0)
                .map_or(MELEE_GAP_MM, |g| i64::from(g).max(MELEE_GAP_MM))
        });
        Some(Self {
            source,
            dice: damage.count,
            sides: damage.sides.max(1),
            damage_type: row
                .damage_flags
                .and_then(|f| i32::try_from(f).ok())
                .unwrap_or(BLUDGEONING_FALLBACK),
            threat: row.critical_threat.unwrap_or(1).clamp(1, 20),
            multiplier: row
                .critical_multiplier
                .and_then(|m| u32::try_from(m).ok())
                .filter(|m| *m >= 1)
                .unwrap_or(2),
            base_factor: 1,
            ranged: row.ranged,
            range_mm,
            gap_mm,
        })
    }

    /// Whether a natural d20 threatens a critical.
    #[must_use]
    pub const fn threatens(&self, natural: u32) -> bool {
        let n = if self.threat < 1 {
            1
        } else if self.threat > 20 {
            20
        } else {
            self.threat
        };
        natural <= 20 && natural as i32 > 20 - n
    }
}

impl World {
    /// How close `actor` must stand to `target` to swing `weapon` at it, as
    /// the ground distance between their centres in millimetres.
    ///
    /// A ranged weapon, and a melee weapon without a gap, reach
    /// `weapon.range_mm`. A melee weapon with one (`prefattackdist`, edge to
    /// edge) reaches the two body radii plus the gap, so the fighters stop
    /// with their blades meeting instead of 2 m apart whatever their size. A
    /// large creature is reached, and reaches, from as far as its body keeps
    /// others off (ADR-0015 amendment 33; until then `range_mm` was the most).
    /// A fighter with no body radius (no rules, no appearance row) falls back
    /// to `range_mm`.
    #[must_use]
    pub fn attack_range_mm(
        &self,
        actor: EntityId,
        target: EntityId,
        weapon: &WeaponProfile,
    ) -> i64 {
        if weapon.ranged {
            return weapon.range_mm;
        }
        match (
            weapon.gap_mm,
            self.body_radius_mm(actor),
            self.body_radius_mm(target),
        ) {
            (Some(gap), Some(a), Some(t)) => gap + a + t,
            _ => weapon.range_mm,
        }
    }

    /// The weapon `creature` attacks with now (see the module docs: the
    /// unarmed default until items exist; a test may install a profile).
    #[must_use]
    pub fn weapon_profile(&self, creature: EntityId) -> WeaponProfile {
        if let Some(p) = self.combat.test_weapons.get(&creature) {
            return *p;
        }
        self.equipped_weapon_profile(creature).unwrap_or_else(|| {
            WeaponProfile::unarmed(
                self.script_constant("DAMAGE_TYPE_BLUDGEONING", BLUDGEONING_FALLBACK),
            )
        })
    }

    /// The profile of the item [`crate::items::equipped_weapon`] names, from
    /// its `baseitems.2da` row through the rules handle: an item in the main
    /// hand is [`WeaponSource::Item`], a natural weapon
    /// [`WeaponSource::CreatureWeapon`]. `None` (unarmed) without an item,
    /// without the rules handle, or for a base item with no damage dice.
    fn equipped_weapon_profile(&self, creature: EntityId) -> Option<WeaponProfile> {
        let id = crate::items::equipped_weapon(self, creature)?;
        let in_hand = self
            .items
            .store
            .equipped(creature, crate::items::slots::RIGHT_WEAPON)
            == Some(id);
        self.item_profile(id, in_hand)
    }

    /// (Combat hints) The profile `item` would have in the main hand, read
    /// as [`Self::weapon_profile`] reads a wielded item, without equipping
    /// it. `None` as for an unarmed creature.
    #[must_use]
    pub fn item_weapon_profile(&self, item: cotoroid_protocol::ItemId) -> Option<WeaponProfile> {
        self.item_profile(item, true)
    }

    /// The profile of item `id`: [`WeaponSource::Item`] in the hand,
    /// [`WeaponSource::CreatureWeapon`] otherwise.
    fn item_profile(&self, id: cotoroid_protocol::ItemId, in_hand: bool) -> Option<WeaponProfile> {
        let base_item = u32::try_from(self.item(id)?.base_item).ok()?;
        let row = self
            .rules
            .as_ref()?
            .base_items
            .get(cotoroid_rules::BaseItemId(base_item))?;
        let source = if in_hand {
            WeaponSource::Item { base_item }
        } else {
            WeaponSource::CreatureWeapon
        };
        if let Some(profile) = WeaponProfile::from_base_item(row, source) {
            return Some(profile);
        }
        // A base item with no damage dice (the creature weapon
        // rows) takes them from its monster-damage property.
        let (count, sides) = self.monster_damage_dice(id)?;
        let mut with_dice = row.clone();
        with_dice.damage = Some(cotoroid_rules::DiceSpec {
            count,
            sides,
            bonus: 0,
        });
        WeaponProfile::from_base_item(&with_dice, source)
    }

    /// Installs a weapon profile for `creature` (tests of synthetic weapons
    /// until items exist; content never reaches it).
    #[doc(hidden)]
    pub fn set_test_weapon(&mut self, creature: EntityId, profile: WeaponProfile) {
        self.combat.test_weapons.insert(creature, profile);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_rules::testing::synthetic_source;
    use cotoroid_rules::{BaseItemId, RulesTables};

    #[test]
    fn the_unarmed_default_is_one_d4_bludgeoning_with_a_natural_twenty_threat() {
        let u = WeaponProfile::unarmed(1);
        assert_eq!((u.dice, u.sides, u.damage_type), (1, 4, 1));
        assert_eq!((u.threat, u.multiplier, u.ranged), (1, 2, false));
        assert!(u.threatens(20));
        assert!(!u.threatens(19));
        assert!(!u.threatens(21));
    }

    #[test]
    fn the_melee_reach_is_pinned() {
        assert_eq!(MELEE_RANGE_MM, 2_000);
        assert_eq!(RANGED_RANGE_MM, 15_000);
    }

    #[test]
    fn the_melee_gap_is_pinned() {
        assert_eq!(MELEE_GAP_MM, 620);
        // Two 0.4 m bodies: 1.42 m apart, inside the old 2 m.
        assert_eq!(MELEE_GAP_MM + 2 * 400, 1_420);
        const { assert!(MELEE_GAP_MM + 2 * 400 < MELEE_RANGE_MM) };
        let u = WeaponProfile::unarmed(1);
        assert_eq!(u.gap_mm, Some(MELEE_GAP_MM));
        assert_eq!(u.range_mm, MELEE_RANGE_MM);
    }

    #[test]
    fn a_melee_row_has_a_gap_never_below_the_least_and_a_ranged_one_has_none() {
        let t = RulesTables::load(&synthetic_source()).expect("synthetic tables");
        let mut melee = 0;
        for row in t.base_items.iter() {
            let Some(p) = WeaponProfile::from_base_item(row, WeaponSource::Item { base_item: 0 })
            else {
                continue;
            };
            if p.ranged {
                assert_eq!(p.gap_mm, None, "{row:?}");
            } else {
                melee += 1;
                let want = row
                    .preferred_attack_distance_x1000
                    .filter(|g| *g >= 0)
                    .map_or(MELEE_GAP_MM, |g| i64::from(g).max(MELEE_GAP_MM));
                assert_eq!(p.gap_mm, Some(want), "{row:?}");
                assert!(want >= MELEE_GAP_MM);
            }
        }
        assert!(melee > 0, "the synthetic table has a melee weapon row");
    }

    #[test]
    fn a_base_item_row_gives_its_dice_threat_and_multiplier() {
        let t = RulesTables::load(&synthetic_source()).expect("synthetic tables");
        let mut weapons = 0;
        for row in t.base_items.iter() {
            let Some(p) = WeaponProfile::from_base_item(row, WeaponSource::Item { base_item: 0 })
            else {
                assert!(row.damage.is_none());
                continue;
            };
            weapons += 1;
            let d = row.damage.unwrap();
            assert_eq!((p.dice, p.sides), (d.count, d.sides.max(1)));
            let (low, high) = row.critical_threat_range().unwrap_or((20, 20));
            for natural in 1..=20 {
                assert_eq!(
                    p.threatens(natural),
                    (low..=high).contains(&(natural as i32)),
                    "{row:?} {natural}"
                );
            }
            assert!(p.multiplier >= 1);
            assert!(p.range_mm > 0);
        }
        assert!(weapons > 0, "the synthetic table has a weapon row");
        assert!(t.base_items.get(BaseItemId(0)).is_some());
    }
}
