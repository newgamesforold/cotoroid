// SPDX-License-Identifier: GPL-3.0-or-later

//! The lasting power effects every creature holds now, for the redesigned power
//! looks (`scripts/fx_redesign/power_fx.gd`). A designed look is built from a cast's
//! events, so after an area change or a restore it has no events to start from:
//! the runner asks this list and draws the look again on every creature still under
//! the power (Master Speed carried through a door kept its speed but lost its look).
//! Presentation only: derived from the world's effect list, no protocol change.

use std::collections::BTreeSet;

use cotoroid_protocol::EffectDuration;

use super::Stepper;

/// One lasting effect a power gave a creature.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PowerHold {
    /// The holder's slot.
    pub index: usize,
    /// The effect id (as in `EffectApplied.effect`, `EffectRemoved` and a kept
    /// visual's `kept`).
    pub effect: u64,
    /// The `spells.2da` row of the power whose impact script applied it.
    pub spell: i32,
    /// The creator's slot, when it has one in this area.
    pub creator: Option<usize>,
    /// Whether it is permanent.
    pub permanent: bool,
    /// Ticks until it ends (0 when permanent).
    pub ticks_left: u64,
}

impl Stepper {
    /// Every kept (temporary or permanent) effect a power applied, by holder slot
    /// then effect id. Effects of no power (`spell_id` -1) are left out.
    #[must_use]
    pub fn power_holds(&self) -> Vec<PowerHold> {
        let now = self.current.tick.0;
        let mut out = Vec::new();
        for index in 0..self.slots.len() {
            let Some(id) = self.entity_id(index) else {
                continue;
            };
            for e in self.world.effects_of(id) {
                if e.spell_id < 0 || e.duration == EffectDuration::Instant {
                    continue;
                }
                let permanent = e.duration == EffectDuration::Permanent;
                out.push(PowerHold {
                    index,
                    effect: e.id,
                    spell: e.spell_id,
                    creator: e.creator.and_then(|c| self.index_of(c)),
                    permanent,
                    ticks_left: if permanent {
                        0
                    } else {
                        e.expires.map_or(0, |t| t.saturating_sub(now))
                    },
                });
            }
        }
        out.sort_by_key(|h| (h.index, h.effect));
        out
    }

    /// The powers (`spells.2da` rows, ascending) the living creatures of the
    /// area and the party know: what may be cast here, so that the frontend can
    /// get their looks ready under the loading screen.
    #[must_use]
    pub fn powers_present(&self) -> Vec<i32> {
        let rows: BTreeSet<i32> = (0..self.slots.len())
            .filter(|&i| self.entity_alive(i))
            .filter_map(|i| self.entity_id(i))
            .flat_map(|id| self.world.known_powers(id))
            .collect();
        rows.into_iter().collect()
    }

    /// The model of a lightsaber in the area or the party's pack, if any
    /// ([`World::lightsaber_model_present`]).
    ///
    /// [`World::lightsaber_model_present`]: cotoroid_core::World::lightsaber_model_present
    #[must_use]
    pub fn lightsaber_model_present(&self) -> Option<String> {
        self.world.lightsaber_model_present()
    }
}

#[cfg(test)]
mod tests {
    use cotoroid_core::effects::EffectKind;
    use cotoroid_protocol::EffectDuration;

    use super::super::StepperConfig;
    use super::*;

    const DT: f64 = 1.0 / 60.0;

    fn module_world() -> cotoroid_core::World {
        let manager = cotoroid_core::synthetic::manager().unwrap();
        cotoroid_core::load_module(&manager, cotoroid_core::synthetic::SYNTHETIC_MODULE, 0)
            .unwrap()
            .world
    }

    #[test]
    fn a_world_without_power_effects_lists_none() {
        let mut world = module_world();
        let player = world.player().unwrap();
        // An effect of no power is not a power hold.
        world
            .test_apply_effect(
                player,
                EffectKind::Haste,
                EffectDuration::Temporary,
                600,
                None,
            )
            .unwrap();
        let s = Stepper::with_world(world, StepperConfig::new(0));
        assert!(s.power_holds().is_empty());
    }

    #[test]
    fn a_restored_world_lists_the_power_effects_with_their_time_left() {
        let mut world = module_world();
        let player = world.player().unwrap();
        let haste = world
            .test_apply_power_effect(player, EffectKind::Haste, 600, 9)
            .unwrap();
        let visual = world
            .test_apply_power_effect(player, EffectKind::Visual { vfx: 7 }, 600, 9)
            .unwrap();
        let s = Stepper::with_world(world, StepperConfig::new(0));
        let holds = s.power_holds();
        assert_eq!(holds.len(), 2, "{holds:?}");
        let ids: Vec<u64> = holds.iter().map(|h| h.effect).collect();
        assert!(ids.contains(&haste) && ids.contains(&visual), "{holds:?}");
        for h in &holds {
            assert_eq!(h.index, s.player_index().unwrap());
            assert_eq!(h.spell, 9);
            assert!(!h.permanent);
            assert!(h.ticks_left > 0 && h.ticks_left <= 600, "{h:?}");
            assert_eq!(h.creator, None);
        }
    }

    #[test]
    fn the_powers_present_are_those_the_creatures_know() {
        let mut world = module_world();
        let player = world.player().unwrap();
        let before = Stepper::with_world(module_world(), StepperConfig::new(0)).powers_present();
        assert!(!before.contains(&9999) && !before.contains(&9998));
        assert!(world.learn_power(player, 9999));
        assert!(world.learn_power(player, 9998));
        let present = Stepper::with_world(world, StepperConfig::new(0)).powers_present();
        assert!(present.contains(&9999) && present.contains(&9998));
        assert!(present.is_sorted());
        assert_eq!(present.len(), before.len() + 2);
    }

    #[test]
    fn a_hold_leaves_the_list_when_its_effect_ends() {
        let mut world = module_world();
        let player = world.player().unwrap();
        world
            .test_apply_power_effect(player, EffectKind::Haste, 5, 9)
            .unwrap();
        let mut s = Stepper::with_world(world, StepperConfig::new(0));
        assert_eq!(s.power_holds().len(), 1);
        for _ in 0..10 {
            s.advance(DT);
        }
        assert!(s.power_holds().is_empty());
    }
}
