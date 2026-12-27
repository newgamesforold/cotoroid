// SPDX-License-Identifier: GPL-3.0-or-later

//! The combat effects of an attack: the tables of
//! [`crate::combat_fx`] joined with what the world knows of the two
//! creatures, for `CotoroidWorld::combat_fx`. Read only; presentation only.

use cotoroid_core::items::{equipped_weapon, slots};
use cotoroid_protocol::EntityId;

use super::Stepper;
use crate::combat_fx::{CombatFx, FxInfo, FxQuery};

impl Stepper {
    /// Gives the stepper the combat content tables, read once when a session
    /// opens (see [`crate::combat_fx`]).
    pub fn set_combat_fx(&mut self, fx: CombatFx) {
        self.combat_fx = fx;
    }

    /// The model of a `VFX_*` number (see [`CombatFx::visual_effect_model`]).
    #[must_use]
    pub fn visual_effect_model(&self, effect: i64) -> String {
        self.combat_fx.visual_effect_model(effect)
    }

    /// (ADR-0062 V6) Whether `visualeffects.2da` names model `resref` that no
    /// install layer ships (see [`CombatFx::visual_model_unshipped`]).
    #[must_use]
    pub fn visual_model_unshipped(&self, resref: &str) -> bool {
        self.combat_fx.visual_model_unshipped(resref)
    }

    /// The beam model of a `VFX_*` number (see [`CombatFx::visual_effect_beam_model`]).
    #[must_use]
    pub fn visual_effect_beam_model(&self, effect: i64) -> String {
        self.combat_fx.visual_effect_beam_model(effect)
    }

    /// The models of a `VFX_*` number by phase for a target of `size` (see
    /// [`CombatFx::visual_effect_phases`]).
    #[must_use]
    pub fn visual_effect_phases(&self, effect: i64, size: i64) -> crate::combat_fx::VisualPhases {
        self.combat_fx.visual_effect_phases(effect, size)
    }

    /// The `appearance.2da` `sizecategory` of entity `index` (`CREATURE_SIZE_*`:
    /// 1 tiny to 5 huge); 0 for an entity without a creature sheet, an
    /// appearance row or a size, as for a door or a placeable.
    #[must_use]
    pub fn entity_size_category(&self, index: usize) -> i64 {
        self.entity_id(index)
            .and_then(|id| self.world.sheet(id))
            .and_then(|s| cotoroid_rules::AppearanceId::from_cell(s.appearance))
            .and_then(|id| self.world.rules()?.appearances.get(id))
            .and_then(|row| row.size_category)
            .and_then(|s| i64::try_from(s.index()).ok())
            .unwrap_or(0)
    }
    /// The `effecticon.2da` row of an icon number (see [`CombatFx::effect_icon`]).
    #[must_use]
    pub fn effect_icon(&self, icon: i64) -> Option<crate::combat_fx::EffectIconRow> {
        self.combat_fx.effect_icon(icon).cloned()
    }

    /// The sounds of a `VFX_*` number (see [`CombatFx::visual_effect_sounds`]).
    #[must_use]
    pub fn visual_effect_sounds(&self, effect: i64) -> crate::combat_fx::VisualSounds {
        self.combat_fx.visual_effect_sounds(effect)
    }

    /// The entity whose handle has slot number `index` (`EntityId::index`, as
    /// in event JSON) in the latest snapshot, else in the previous one. The
    /// generation is not asked for: an effect is looked up in the tick of the
    /// event, and a stale slot at worst gives another material.
    fn entity_by_slot(&self, index: i64) -> Option<EntityId> {
        let index = u32::try_from(index).ok()?;
        [self.snapshot(), self.previous_snapshot()]
            .into_iter()
            .flat_map(|s| s.entities.iter())
            .map(|e| e.id)
            .find(|id| id.index == index)
    }

    /// The effects of an attack. `base_item` is the `baseitems.2da` row of
    /// the event's `WeaponSource::Item`, or a negative number for none;
    /// `attacker` and `target` are `EntityId::index` numbers, negative for
    /// unknown. With a negative `base_item` and a known attacker, the
    /// attacker's natural weapon (a creature weapon item) is used if it has
    /// one, else it is unarmed.
    #[must_use]
    pub fn combat_fx(&self, base_item: i64, attacker: i64, target: i64) -> FxInfo {
        let attacker = self.entity_by_slot(attacker);
        let target = self.entity_by_slot(target);
        let weapon_of = |id: Option<EntityId>| {
            id.and_then(|id| equipped_weapon(&self.world, id))
                .and_then(|item| self.world.item(item))
                .and_then(|item| u32::try_from(item.base_item).ok())
        };
        let base_item = u32::try_from(base_item)
            .ok()
            .or_else(|| weapon_of(attacker));
        let appearance = |id: Option<EntityId>| {
            id.and_then(|id| self.world.sheet(id))
                .map(|sheet| sheet.appearance)
        };
        let target_armour = target.and_then(|id| {
            self.world
                .equipment_view(id)
                .into_iter()
                .find(|e| e.slot == slots::BODY)
                .and_then(|e| u32::try_from(e.item.base_item).ok())
        });
        self.combat_fx.resolve(&FxQuery {
            base_item,
            attacker_appearance: appearance(attacker),
            target_armour,
            target_appearance: appearance(target),
            defender_weapon: weapon_of(target),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stepper::StepperConfig;
    use cotoroid_formats::twoda::TwoDa;

    fn stepper() -> Stepper {
        let manager = cotoroid_core::synthetic::manager().unwrap();
        let loaded =
            cotoroid_core::load_module(&manager, cotoroid_core::synthetic::SYNTHETIC_MODULE, 0)
                .unwrap();
        Stepper::with_world(loaded.world, StepperConfig::new(0))
    }

    fn table(columns: &[&str], rows: &[&[&str]]) -> TwoDa {
        let mut t = TwoDa::new(columns.iter().map(|c| (*c).to_owned()).collect());
        for row in rows {
            t.push_row(row.iter().map(|c| Some((*c).to_owned())).collect());
        }
        t
    }

    #[test]
    fn without_tables_every_attack_has_no_effects() {
        let s = stepper();
        let player = i64::from(s.player_id().unwrap().index);
        assert_eq!(s.combat_fx(0, player, player), FxInfo::default());
        assert_eq!(s.combat_fx(-1, -1, -1), FxInfo::default());
        assert_eq!(s.combat_fx(i64::MAX, 999, -5), FxInfo::default());
    }

    #[test]
    fn a_known_weapon_resolves_whether_or_not_the_entities_are_known() {
        let mut s = stepper();
        let baseitems = table(&["rangedweapon", "ammunitiontype"], &[&["1", "0"]]);
        let ammo = table(&["model", "shotsound0"], &[&["bolt", "shot"]]);
        s.set_combat_fx(CombatFx::from_tables(
            Some(&baseitems),
            Some(&ammo),
            None,
            None,
            None,
        ));
        for (attacker, target) in [(-1, -1), (4_000_000, 4_000_000)] {
            let info = s.combat_fx(0, attacker, target);
            assert!(info.ranged);
            assert_eq!(info.projectile_model, "bolt");
            assert_eq!(info.shot_sounds, vec!["shot".to_owned()]);
        }
        // An entity that is there changes nothing for a ranged shot.
        let player = i64::from(s.player_id().unwrap().index);
        assert!(s.combat_fx(0, player, player).ranged);
    }
}
