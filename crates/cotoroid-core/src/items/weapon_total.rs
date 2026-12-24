// SPDX-License-Identifier: GPL-3.0-or-later

//! The whole damage of a weapon in a creature's hand, for the item screens: the weapon's dice and properties
//! ([`super::card`]) plus what the wielder adds (Strength in melee, weapon
//! specialisation, effects, a lightsaber form, the dark side mastery).
//!
//! Nothing is worked out twice: the wielder's part is the modifier list a
//! combat round rolls from (`attack_modifiers`) and the range comes from
//! [`resolve::odds_full`], as `Query::AttackPreview`'s does. A weapon that
//! is not worn is judged as if it were: the effects of the items it would
//! push out of the hands are left out and its own are put in.
//!
//! No target is named, so a bonus against one race or alignment is left out
//! (the item's property lines name it), and so are the target's resistances.
//! An attack mode (Power Attack and the like) is a choice of the round and is
//! left out too; the target panel's preview counts it. A feat the weapon
//! itself would grant counts only once it is worn.

use cotoroid_protocol::{EntityId, Modifier, ModifierSource};

use super::{ItemId, slots};
use crate::combat::resolve;
use crate::combat::rounds::Grip;
use crate::world::World;

/// The damage of one hit with a weapon, everything on the attacker's side
/// included.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WeaponTotal {
    /// The least and most an ordinary hit does.
    pub damage: (i32, i32),
    /// The least and most a confirmed critical does.
    pub critical: (i32, i32),
    /// What the wielder adds to the weapon's own figures, flat amounts by
    /// source (zero ones left out).
    pub wielder: Vec<Modifier>,
    /// Dice the wielder adds (the dark side mastery).
    pub wielder_dice: Vec<(u32, u32)>,
}

impl World {
    /// The total of `item` in `slot` of `actor` (the slot it is worn in wins
    /// when `actor` wears it). `None` for an item that is not a weapon or an
    /// actor without a sheet. Changes nothing.
    #[must_use]
    pub fn weapon_total(&self, actor: EntityId, item: ItemId, slot: u8) -> Option<WeaponTotal> {
        self.sheet(actor)?;
        let profile = self.item_weapon_profile(item)?;
        let worn = self
            .items
            .store
            .equipment(actor)
            .into_iter()
            .find(|(_, i)| *i == item)
            .map(|(s, _)| s);
        let slot = worn.unwrap_or(slot);
        let derived = if worn.is_some() {
            self.derived(actor)
        } else {
            let (without, with) = self.effects_of_a_swap(actor, item, slot);
            self.derived_with(actor, &without, &with)
        };
        let (_, mut damage, _) = self.attack_modifiers_of(actor, &profile, derived);
        self.grip_strength(
            &mut damage,
            if matches!(slot, slots::LEFT_WEAPON | slots::LEFT_WEAPON_2) {
                Grip::Off
            } else if self.held_in_both_hands(&profile) {
                Grip::Both
            } else {
                Grip::Main
            },
        );
        let (mut weapon, saber) = (
            profile,
            if slot == slots::RIGHT_WEAPON {
                self.item(item)
                    .is_some_and(|it| self.is_lightsaber_base(it.base_item))
            } else {
                self.holds_right_hand_lightsaber(actor)
            },
        );
        let form = self.form_terms_with(actor, saber);
        if form.damage != 0 && !weapon.ranged {
            damage.push(Modifier {
                source: ModifierSource::AttackMode,
                value: form.damage,
            });
        }
        weapon.multiplier = weapon.multiplier.saturating_add(form.multiplier);
        if self.has_no_damage(item) {
            weapon.dice = 0;
        }
        let wielder: Vec<Modifier> = damage.iter().filter(|m| m.value != 0).copied().collect();
        let props = self.weapon_hit_props_on(item, None, None);
        props.add_to(&mut Vec::new(), &mut damage);
        let mut extra = props.dice;
        let mut wielder_dice = Vec::new();
        for dice in self.mastery_dice(actor) {
            wielder_dice.push((dice.count, dice.sides));
            extra.push(dice);
        }
        let odds = resolve::odds_full(
            &weapon,
            &[],
            &[],
            &damage,
            &crate::effects::rules::AttackEffects::default(),
            &extra,
            &props.bonus,
        );
        Some(WeaponTotal {
            damage: odds.damage,
            critical: odds.critical_damage,
            wielder,
            wielder_dice,
        })
    }
}
