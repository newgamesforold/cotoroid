// SPDX-License-Identifier: GPL-3.0-or-later

//! Status looks (ADR-0026 amendment 29): which lasting conditions a creature
//! shows on its body, derived from the world's effect list.
//!
//! The original shows most lasting effects only through a script's own visual
//! (`EffectVisualEffect`) or an icon (`SetEffectIcon`); an item's poison has
//! neither, so a poisoned creature looked as it always did. A status look is
//! this build's own cue for such a condition: the frontend
//! (`scripts/status_looks.gd`) draws it for as long as the condition holds.
//!
//! Presentation only, like the held poses (`pose.rs`): a function of the
//! world's effect list, read on demand. Nothing here reaches the core, the
//! protocol, the snapshot or a save, and a world restored from a save shows the
//! same looks at once. Generic: the look follows the effect's kind, never a
//! module, tag or resref.

use std::collections::BTreeMap;

use cotoroid_core::EffectKind;
use cotoroid_core::effects::StateKind;
use cotoroid_protocol::EffectDuration;

use super::Stepper;

/// A condition a creature shows on its body, in order of precedence: the
/// frontend draws the first few of a creature's looks (`MAX_PER_CREATURE` in
/// `status_looks.gd`), so a creature that cannot act shows that before a
/// lesser condition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum StatusLook {
    /// `EffectParalyze` and its cutscene form: held in stasis.
    Stasis,
    /// `EffectStunned`, `EffectDroidStun` and the cutscene stun: stunned.
    Stun,
    /// `EffectSleep`: asleep.
    Sleep,
    /// `EffectChoke`, `EffectWhirlWind`: held by the Force.
    ForceHeld,
    /// `EffectHorrified` (and its cutscene form), `EffectFrightened`: afraid.
    Fear,
    /// `EffectConfused`.
    Confused,
    /// `EffectPoison`: poisoned.
    Poison,
    /// `EffectEntangle`: rooted to the spot.
    Rooted,
    /// `EffectSlow`, `EffectMovementSpeedDecrease`.
    Slow,
    /// `EffectHaste`, `EffectMovementSpeedIncrease`.
    Haste,
    /// `EffectPsychicStatic`: cannot use the Force.
    Static,
    /// A temporary decrease of an ability, attack, defence, damage, save,
    /// skill, Force resistance or damage immunity.
    Weakened,
    /// A temporary increase of the same.
    Strengthened,
}

impl StatusLook {
    /// The name the frontend keys its look by.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Stasis => "stasis",
            Self::Stun => "stun",
            Self::Sleep => "sleep",
            Self::ForceHeld => "force_held",
            Self::Fear => "fear",
            Self::Confused => "confused",
            Self::Poison => "poison",
            Self::Rooted => "rooted",
            Self::Slow => "slow",
            Self::Haste => "haste",
            Self::Static => "static",
            Self::Weakened => "weakened",
            Self::Strengthened => "strengthened",
        }
    }

    /// The look an effect of `kind` shows, `None` for a kind with no look
    /// (a push is too brief; invisibility, shields and disguises have looks of
    /// their own).
    #[must_use]
    pub const fn of(kind: &EffectKind) -> Option<Self> {
        match kind {
            EffectKind::State(state) => match state {
                StateKind::Paralyze | StateKind::CutSceneParalyze => Some(Self::Stasis),
                StateKind::Stunned | StateKind::DroidStun | StateKind::CutSceneStunned => {
                    Some(Self::Stun)
                }
                StateKind::Sleep => Some(Self::Sleep),
                StateKind::Choked | StateKind::Whirlwind => Some(Self::ForceHeld),
                StateKind::Horrified | StateKind::CutSceneHorrified => Some(Self::Fear),
                StateKind::Pushed => None,
            },
            EffectKind::Frightened => Some(Self::Fear),
            EffectKind::Confused => Some(Self::Confused),
            EffectKind::Poison { .. } => Some(Self::Poison),
            EffectKind::Entangle => Some(Self::Rooted),
            EffectKind::Slow | EffectKind::SpeedDecrease { .. } => Some(Self::Slow),
            EffectKind::Haste | EffectKind::SpeedIncrease { .. } => Some(Self::Haste),
            EffectKind::PsychicStatic => Some(Self::Static),
            EffectKind::AbilityDecrease { .. }
            | EffectKind::AttackDecrease { .. }
            | EffectKind::DefenceDecrease { .. }
            | EffectKind::DamageDecrease { .. }
            | EffectKind::SaveDecrease { .. }
            | EffectKind::SkillDecrease { .. }
            | EffectKind::ForceResistanceDecrease { .. }
            | EffectKind::DamageImmunityDecrease { .. } => Some(Self::Weakened),
            EffectKind::AbilityIncrease { .. }
            | EffectKind::AttackIncrease { .. }
            | EffectKind::DefenceIncrease { .. }
            | EffectKind::DamageIncrease { .. }
            | EffectKind::SaveIncrease { .. }
            | EffectKind::SkillIncrease { .. }
            | EffectKind::ForceResistanceIncrease { .. }
            | EffectKind::DamageImmunityIncrease { .. } => Some(Self::Strengthened),
            _ => None,
        }
    }

    /// Whether the look is a quiet cue that gives way to a script's own: it is
    /// not drawn for a permanent effect (a lasting trait, not a moment in a
    /// fight), nor when the creature already shows a kept visual effect of the
    /// same power (the power's own aura says it).
    #[must_use]
    pub const fn yields(self) -> bool {
        matches!(
            self,
            Self::Slow | Self::Haste | Self::Weakened | Self::Strengthened
        )
    }
}

/// One look on one creature.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntityStatusLook {
    /// The entity's slot.
    pub index: usize,
    /// The condition.
    pub look: StatusLook,
    /// Whether an effect that gives it is permanent.
    pub permanent: bool,
    /// Ticks until the longest-lasting such effect ends (0 when permanent).
    pub ticks_left: u64,
}

impl Stepper {
    /// Every status look on every creature now, by slot then look. Two effects
    /// that give the same look on one creature give it once, with the longer
    /// time left (a permanent one wins).
    #[must_use]
    pub fn status_looks(&self) -> Vec<EntityStatusLook> {
        let now = self.current.tick.0;
        let mut out = Vec::new();
        for index in 0..self.slots.len() {
            let Some(id) = self.entity_id(index) else {
                continue;
            };
            let effects = self.world.effects_of(id);
            let mut looks: BTreeMap<StatusLook, (bool, u64)> = BTreeMap::new();
            for e in effects {
                let Some(look) = StatusLook::of(&e.kind) else {
                    continue;
                };
                let permanent = e.duration == EffectDuration::Permanent;
                if look.yields()
                    && (permanent
                        || (e.spell_id >= 0
                            && effects.iter().any(|v| {
                                matches!(v.kind, EffectKind::Visual { .. })
                                    && v.spell_id == e.spell_id
                            })))
                {
                    continue;
                }
                let left = e.expires.map_or(0, |t| t.saturating_sub(now));
                let entry = looks.entry(look).or_insert((permanent, left));
                entry.0 |= permanent;
                entry.1 = entry.1.max(left);
            }
            for (look, (permanent, left)) in looks {
                out.push(EntityStatusLook {
                    index,
                    look,
                    permanent,
                    ticks_left: if permanent { 0 } else { left },
                });
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use cotoroid_core::effects::StateKind;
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

    fn poison(world: &mut cotoroid_core::World, duration: EffectDuration, ticks: u64) {
        let player = world.player().unwrap();
        world
            .test_apply_effect(
                player,
                EffectKind::Poison { poison_type: 0 },
                duration,
                ticks,
                None,
            )
            .unwrap();
    }

    #[test]
    fn a_world_without_poison_shows_no_look() {
        let s = Stepper::with_world(module_world(), StepperConfig::new(0));
        assert!(s.status_looks().is_empty());
    }

    #[test]
    fn a_poisoned_creature_shows_the_poison_look_from_a_restored_world() {
        let mut world = module_world();
        poison(&mut world, EffectDuration::Permanent, 0);
        let s = Stepper::with_world(world, StepperConfig::new(0));
        let looks = s.status_looks();
        assert_eq!(looks.len(), 1);
        assert_eq!(looks[0].index, s.player_index().unwrap());
        assert_eq!(looks[0].look.name(), "poison");
        assert!(looks[0].permanent);
        assert_eq!(looks[0].ticks_left, 0);
    }

    #[test]
    fn a_second_poison_is_dropped_and_the_look_keeps_the_first_ones_time() {
        let mut world = module_world();
        poison(&mut world, EffectDuration::Temporary, 120);
        let player = world.player().unwrap();
        let second = world.test_apply_effect(
            player,
            EffectKind::Poison { poison_type: 0 },
            EffectDuration::Temporary,
            600,
            None,
        );
        assert!(second.is_none());
        let s = Stepper::with_world(world, StepperConfig::new(0));
        let looks = s.status_looks();
        assert_eq!(looks.len(), 1, "{looks:?}");
        assert!(looks[0].ticks_left <= 120, "{looks:?}");
    }

    #[test]
    fn two_stuns_give_one_look_with_the_longer_time() {
        let mut world = module_world();
        let player = world.player().unwrap();
        for (state, ticks) in [(StateKind::Stunned, 600), (StateKind::DroidStun, 120)] {
            world
                .test_apply_effect(
                    player,
                    EffectKind::State(state),
                    EffectDuration::Temporary,
                    ticks,
                    None,
                )
                .unwrap();
        }
        let s = Stepper::with_world(world, StepperConfig::new(0));
        let looks = s.status_looks();
        assert_eq!(looks.len(), 1, "one look per condition: {looks:?}");
        assert!(looks[0].ticks_left > 120, "{looks:?}");
    }

    #[test]
    fn the_look_ends_with_the_poison() {
        let mut world = module_world();
        poison(&mut world, EffectDuration::Temporary, 5);
        let mut s = Stepper::with_world(world, StepperConfig::new(0));
        assert_eq!(s.status_looks().len(), 1);
        for _ in 0..10 {
            s.advance(DT);
        }
        let player = s.entity_id(s.player_index().unwrap()).unwrap();
        assert!(!s.world.is_poisoned(player), "the poison expired");
        assert!(s.status_looks().is_empty());
    }

    fn apply(world: &mut cotoroid_core::World, kind: EffectKind, duration: EffectDuration) {
        let player = world.player().unwrap();
        world
            .test_apply_effect(player, kind, duration, 600, None)
            .unwrap();
    }

    fn names(s: &Stepper) -> Vec<&'static str> {
        s.status_looks().iter().map(|l| l.look.name()).collect()
    }

    #[test]
    fn each_held_state_has_its_own_look() {
        for (state, name) in [
            (StateKind::Paralyze, "stasis"),
            (StateKind::CutSceneParalyze, "stasis"),
            (StateKind::Stunned, "stun"),
            (StateKind::DroidStun, "stun"),
            (StateKind::Sleep, "sleep"),
            (StateKind::Choked, "force_held"),
            (StateKind::Whirlwind, "force_held"),
            (StateKind::Horrified, "fear"),
        ] {
            let mut world = module_world();
            apply(
                &mut world,
                EffectKind::State(state),
                EffectDuration::Temporary,
            );
            let s = Stepper::with_world(world, StepperConfig::new(0));
            assert_eq!(names(&s), vec![name], "{state:?}");
        }
        let mut world = module_world();
        apply(
            &mut world,
            EffectKind::State(StateKind::Pushed),
            EffectDuration::Temporary,
        );
        let s = Stepper::with_world(world, StepperConfig::new(0));
        assert!(names(&s).is_empty(), "a push is too brief for a look");
    }

    #[test]
    fn looks_are_listed_by_precedence() {
        let mut world = module_world();
        apply(&mut world, EffectKind::Slow, EffectDuration::Temporary);
        apply(
            &mut world,
            EffectKind::Poison { poison_type: 0 },
            EffectDuration::Temporary,
        );
        apply(
            &mut world,
            EffectKind::State(StateKind::Stunned),
            EffectDuration::Temporary,
        );
        apply(&mut world, EffectKind::Confused, EffectDuration::Temporary);
        let s = Stepper::with_world(world, StepperConfig::new(0));
        assert_eq!(names(&s), vec!["stun", "confused", "poison", "slow"]);
    }

    #[test]
    fn a_temporary_buff_shows_but_a_permanent_one_does_not() {
        let mut world = module_world();
        apply(
            &mut world,
            EffectKind::AttackIncrease {
                amount: 2,
                modifier_type: 0,
            },
            EffectDuration::Permanent,
        );
        let s = Stepper::with_world(world, StepperConfig::new(0));
        assert!(names(&s).is_empty(), "a lasting trait is not a look");

        let mut world = module_world();
        apply(
            &mut world,
            EffectKind::AttackIncrease {
                amount: 2,
                modifier_type: 0,
            },
            EffectDuration::Temporary,
        );
        apply(
            &mut world,
            EffectKind::AbilityDecrease {
                ability: 0,
                amount: 2,
            },
            EffectDuration::Temporary,
        );
        let s = Stepper::with_world(world, StepperConfig::new(0));
        assert_eq!(names(&s), vec!["weakened", "strengthened"]);
    }

    #[test]
    fn the_other_conditions_map_to_their_looks() {
        for (kind, name) in [
            (EffectKind::Frightened, "fear"),
            (EffectKind::Entangle, "rooted"),
            (EffectKind::Haste, "haste"),
            (EffectKind::SpeedDecrease { percent: 50 }, "slow"),
            (EffectKind::PsychicStatic, "static"),
        ] {
            let mut world = module_world();
            apply(&mut world, kind, EffectDuration::Temporary);
            let s = Stepper::with_world(world, StepperConfig::new(0));
            assert_eq!(names(&s), vec![name], "{kind:?}");
        }
    }
}
