// SPDX-License-Identifier: GPL-3.0-or-later

//! Held poses on the adapter side (ADR-0026 amendment 1).
//!
//! The core emits the pose of a creature held by a state effect as a looping
//! `AnimationStarted` cue without a length, and ends it with a cue of zero
//! ticks. Three things in the adapter would lose such a cue, and this module
//! answers each:
//!
//! * **A world taken from a save, or a module entered with effects that
//!   travelled.** Nothing was emitted for the effects already on the
//!   creatures, so [`Stepper::restore_poses`] derives the cues from the
//!   world's effect list (`World::held_pose_cues`) when the stepper is made
//!   and after a module change.
//! * **The drops of open loops** (a conversation node, `ClearAllActions`, a
//!   creature that starts to move) keep a pose cue while the creature is
//!   still held ([`Stepper::keeps_pose`]).
//! * **Anything else that replaces the cue** (a staged conversation that
//!   ends, a one-shot cue that runs out): [`Stepper::restore_poses`] runs
//!   after every tick and puts the pose back where the entity has no live
//!   cue.
//!
//! Presentation only: the pose is a function of the world's effect list.

use cotoroid_protocol::{CoreEvent, EntityId};

use super::{AnimationCue, CueCondition, Stepper};

impl Stepper {
    /// Plays the loops scripts left running (`World::open_loop_cues`) on the
    /// entities that have no cue: this adapter did not see them start, because
    /// the world comes from a save or the area is shown again.
    pub(super) fn restore_open_loops(&mut self) {
        for cue in self.world.open_loop_cues() {
            if let CoreEvent::AnimationStarted {
                tick,
                entity,
                animation,
                looping,
                speed_milli,
                ticks,
            } = cue
                && !self.animations.contains_key(&entity)
            {
                self.note_animation_started(tick, entity, &animation, looping, speed_milli, ticks);
            }
        }
    }

    /// Whether `cue` is the open pose loop of `entity`, which the creature
    /// still shows.
    pub(super) fn keeps_pose(&self, entity: EntityId, cue: &AnimationCue) -> bool {
        cue.looping
            && cue.ticks.is_none()
            && self
                .world
                .held_pose(entity)
                .is_some_and(|clip| clip == cue.animation)
    }

    /// Plays the pose of every held creature that has no live cue: none at
    /// all, a one-shot cue that has run out, or a cue of a condition that no
    /// longer holds. A staged actor is left to its staging record.
    pub(super) fn restore_poses(&mut self) {
        let now = self.current.tick;
        for cue in self.world.held_pose_cues() {
            let CoreEvent::AnimationStarted {
                entity,
                animation,
                looping,
                speed_milli,
                ticks,
                ..
            } = cue
            else {
                continue;
            };
            let live = self.animations.get(&entity).is_some_and(|c| {
                c.condition == CueCondition::Any
                    && c.ticks.is_none_or(|d| now.0 < c.tick.0.saturating_add(d))
            });
            if !live {
                self.note_animation_started(now, entity, &animation, looping, speed_milli, ticks);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use cotoroid_core::EffectKind;
    use cotoroid_core::effects::StateKind;
    use cotoroid_protocol::{EffectDuration, Tick};

    use super::super::StepperConfig;
    use super::*;

    const DT: f64 = 1.0 / 60.0;

    fn module_world() -> cotoroid_core::World {
        let manager = cotoroid_core::synthetic::manager().unwrap();
        cotoroid_core::load_module(&manager, cotoroid_core::synthetic::SYNTHETIC_MODULE, 0)
            .unwrap()
            .world
    }

    fn hold(
        world: &mut cotoroid_core::World,
        state: StateKind,
        duration: EffectDuration,
        ticks: u64,
    ) -> EntityId {
        let player = world.player().unwrap();
        world
            .test_apply_effect(player, EffectKind::State(state), duration, ticks, None)
            .unwrap();
        player
    }

    #[test]
    fn a_world_restored_while_held_shows_the_pose_at_once() {
        let mut world = module_world();
        let player = hold(&mut world, StateKind::Sleep, EffectDuration::Permanent, 0);
        let s = Stepper::with_world(world, StepperConfig::new(0));
        let index = s.player_index().unwrap();
        assert_eq!(s.entity_id(index), Some(player));
        let cue = s.animation_cue(index).expect("pose cue");
        assert_eq!(
            (cue.animation.as_str(), cue.looping, cue.ticks),
            ("sleep", true, None)
        );
        let state = s.entity_animation_state(index).unwrap();
        assert_ne!(state.serial, 0);
        assert!(state.looping);
        assert_eq!(
            state.body_candidates.first().map(String::as_str),
            Some("sleep")
        );
    }

    #[test]
    fn a_world_without_held_creatures_gets_no_cue() {
        let s = Stepper::with_world(module_world(), StepperConfig::new(0));
        assert!(s.animation_cue(s.player_index().unwrap()).is_none());
    }

    #[test]
    fn the_pose_ends_with_the_effect_and_the_creature_returns_to_normal() {
        let mut world = module_world();
        hold(&mut world, StateKind::Stunned, EffectDuration::Temporary, 5);
        let mut s = Stepper::with_world(world, StepperConfig::new(0));
        let index = s.player_index().unwrap();
        for _ in 0..4 {
            s.advance(DT);
        }
        assert_eq!(
            s.animation_cue(index).map(|c| c.animation.as_str()),
            Some("paralyzed")
        );
        assert_ne!(s.entity_animation_state(index).unwrap().serial, 0);
        // Expiry: the core's end cue (zero ticks) replaces the pose.
        for _ in 0..4 {
            s.advance(DT);
        }
        assert!(!s.world.is_debilitated(s.entity_id(index).unwrap()));
        assert_eq!(s.entity_animation_state(index).unwrap().serial, 0);
        // And it stays ended.
        for _ in 0..30 {
            s.advance(DT);
        }
        assert_eq!(s.entity_animation_state(index).unwrap().serial, 0);
    }

    #[test]
    fn the_drops_of_open_loops_keep_a_pose_but_not_other_loops() {
        let mut world = module_world();
        let player = hold(
            &mut world,
            StateKind::Horrified,
            EffectDuration::Permanent,
            0,
        );
        let mut s = Stepper::with_world(world, StepperConfig::new(0));
        s.drop_open_loop(player);
        assert_eq!(
            s.animations.get(&player).map(|c| c.animation.as_str()),
            Some("horror")
        );
        // A stale loop of another clip is dropped as before.
        s.note_animation_started(Tick(0), player, "sit", true, 1000, None);
        s.drop_open_loop(player);
        assert!(!s.animations.contains_key(&player));
        // The next tick puts the pose back where no cue is left.
        s.advance(DT);
        assert_eq!(
            s.animations.get(&player).map(|c| c.animation.as_str()),
            Some("horror")
        );
    }

    #[test]
    fn a_one_shot_cue_that_runs_out_returns_to_the_pose() {
        let mut world = module_world();
        let player = hold(
            &mut world,
            StateKind::Paralyze,
            EffectDuration::Permanent,
            0,
        );
        let mut s = Stepper::with_world(world, StepperConfig::new(0));
        let now = s.tick();
        s.note_animation_started(now, player, "sit", false, 1000, Some(3));
        s.advance(DT);
        assert_eq!(
            s.animations.get(&player).map(|c| c.animation.as_str()),
            Some("sit"),
            "a live one-shot cue is left alone"
        );
        for _ in 0..5 {
            s.advance(DT);
        }
        assert_eq!(
            s.animations.get(&player).map(|c| c.animation.as_str()),
            Some("paralyzed")
        );
    }
}
