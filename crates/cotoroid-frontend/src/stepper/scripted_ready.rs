// SPDX-License-Identifier: GPL-3.0-or-later

//! The ready stance of scripted fighters (item 5).
//!
//! A cutscene's `CutsceneAttack` never puts its fighters in combat: the core
//! sets no combat window for it (and must not: `GetIsInCombat` and the round
//! machinery are untouched). The picture suffered for it. Between two scripted
//! swings the fighters fell back to `pause1`, and their saber blades went dark
//! because the blade gate reads the combat flag.
//!
//! The adapter therefore keeps a small presentation-only mark per scripted
//! fighter, the attacker and the target alike. While the mark stands:
//!
//! * the resting-pose picker chooses the combat ready loop (`g{w}r1`,
//!   `creadyr`) instead of `pause1`;
//! * [`Stepper::entity_in_combat`](super::Stepper::entity_in_combat), which the
//!   scene lights saber blades from, reports the entity in combat.
//!
//! The mark runs from the attack to its hit tick plus the in-combat window
//! ([`IN_COMBAT_TICKS`], the window an ordinary round leaves behind).
//! Refinements (combat participants in
//! cutscenes returned to rest too quickly; on the Endar Spire opening the
//! window ran out up to a second before the cutscene's conversation ended):
//!
//! * a scripted attack made inside a conversation holds the mark until that
//!   conversation ends, and the window then runs from the end
//!   ([`IN_COMBAT_TICKS`] after `DialogueEnded`): a cutscene frames its
//!   fighters for as long as it lasts;
//! * the mark ends early when the script takes the actor over with a looping
//!   pose that has no end (a kneel, say). A looping pose with a finite length
//!   (a script's `g8r1` for 180 ticks) leaves the mark alone: when the pose is
//!   over the ready stance resumes. The attack clips and the defender's
//!   reactions are one-shot cues and leave it alone too;
//! * the conversation poses do not outrank the stance: a marked fighter that
//!   is the owner, the speaker or a listener keeps the ready body loop (the
//!   speaker's head layer still talks).
//!
//! A new scripted attack renews the mark.
//!
//! Nothing here reaches the core, the snapshot or a save.

use cotoroid_core::combat::IN_COMBAT_TICKS;
use cotoroid_protocol::{CoreEvent, EntityId, PlayContext, Tick};

use super::Stepper;

/// The presentation-only mark of one scripted fighter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ScriptedReady {
    /// The tick the window ends (exclusive).
    until: u64,
    /// The attack was made inside a conversation that has not ended: the
    /// stance holds until it does, then `until` moves to its end plus the
    /// window.
    in_conversation: bool,
}

impl Stepper {
    /// Whether a conversation is in progress in the snapshot the events being
    /// noted were raised after.
    fn conversation_in_progress(&self) -> bool {
        matches!(
            self.current.control.context,
            PlayContext::Conversation { .. }
        ) || self.current.dialogue.is_some()
    }

    /// Records the marks of the scripted attacks (and the poses that end them)
    /// among one tick's events. Must run before the animation cues of the same
    /// events are noted or after them alike: a one-shot cue never ends a mark.
    pub(super) fn note_scripted_ready_events(&mut self, events: &[CoreEvent]) {
        for event in events {
            match event {
                CoreEvent::CutsceneAttack {
                    attacker,
                    target,
                    hit_tick,
                    ..
                } => {
                    let until = hit_tick.0.saturating_add(IN_COMBAT_TICKS);
                    let in_conversation = self.conversation_in_progress();
                    for entity in [*attacker, *target] {
                        let slot = self.scripted_ready.entry(entity).or_insert(ScriptedReady {
                            until,
                            in_conversation,
                        });
                        slot.until = slot.until.max(until);
                        slot.in_conversation |= in_conversation;
                    }
                }
                CoreEvent::AnimationStarted {
                    entity,
                    looping: true,
                    ticks: None,
                    ..
                } => {
                    // A pose without an end: the script owns the actor now.
                    self.scripted_ready.remove(entity);
                }
                CoreEvent::DialogueEnded { tick, .. } => {
                    // The cutscene is over: the window runs from here.
                    let until = tick.0.saturating_add(IN_COMBAT_TICKS);
                    for mark in self.scripted_ready.values_mut() {
                        if mark.in_conversation {
                            mark.in_conversation = false;
                            mark.until = mark.until.max(until);
                        }
                    }
                }
                CoreEvent::EntityDestroyed { entity, .. } => {
                    self.scripted_ready.remove(entity);
                }
                _ => {}
            }
        }
    }

    /// Whether `entity` is held in the ready stance by a scripted attack now.
    #[must_use]
    pub(super) fn scripted_ready_now(&self, entity: EntityId) -> bool {
        self.scripted_ready
            .get(&entity)
            .is_some_and(|mark| mark.in_conversation || self.current.tick.0 < mark.until)
    }

    /// The tick a scripted fighter's ready stance ends, for tests.
    #[must_use]
    pub fn scripted_ready_until(&self, entity: EntityId) -> Option<Tick> {
        self.scripted_ready.get(&entity).map(|m| Tick(m.until))
    }
}

#[cfg(test)]
mod tests {
    use cotoroid_protocol::{EntityKind, Tick};

    use super::super::StepperConfig;
    use super::*;

    fn module_stepper() -> Stepper {
        let manager = cotoroid_core::synthetic::manager().unwrap();
        let loaded =
            cotoroid_core::load_module(&manager, cotoroid_core::synthetic::SYNTHETIC_MODULE, 0)
                .unwrap();
        Stepper::with_world(loaded.world, StepperConfig::new(0))
    }

    fn attack(attacker: EntityId, target: EntityId, tick: u64, hit_tick: u64) -> CoreEvent {
        CoreEvent::CutsceneAttack {
            tick: Tick(tick),
            attacker,
            target,
            animation: 0,
            result: 1,
            damage: 0,
            hit_tick: Tick(hit_tick),
            shots: Vec::new(),
            roll_shot: None,
            shot_hands: Vec::new(),
        }
    }

    /// The player, a creature other than the player, and the index of each.
    fn pair(s: &Stepper) -> (usize, EntityId, usize, EntityId) {
        let player = s.player_index().unwrap();
        let player_id = s.entity_id(player).unwrap();
        let (npc, npc_id) = (0..s.entity_count())
            .find_map(|i| {
                let v = s.entity_view(i)?;
                (v.id != player_id && v.kind == EntityKind::Creature).then_some((i, v.id))
            })
            .expect("a creature");
        (player, player_id, npc, npc_id)
    }

    #[test]
    fn scripted_fighters_hold_the_ready_stance_until_the_combat_window_ends() {
        let mut s = module_stepper();
        let (player, player_id, npc, npc_id) = pair(&s);
        s.current.tick = Tick(100);
        // Not in combat for the core: that stays untouched.
        assert!(!s.entity_view(player).unwrap().in_combat);
        let before = s.entity_animation_state(npc).unwrap();
        assert_eq!(before.body_candidates[0], "pause1");
        assert!(!s.entity_in_combat(npc));

        s.note_scripted_ready_events(&[attack(player_id, npc_id, 100, 130)]);
        for index in [player, npc] {
            let state = s.entity_animation_state(index).unwrap();
            assert_ne!(state.body_candidates[0], "pause1", "entity {index}");
            assert!(
                state.body_candidates[0].ends_with("r1") || state.body_candidates[0] == "creadyr",
                "a ready loop first, got {:?}",
                state.body_candidates
            );
            assert!(state.looping);
            assert!(s.entity_in_combat(index), "the blade gate, entity {index}");
            // The core's own flag is not touched.
            assert!(!s.entity_view(index).unwrap().in_combat);
        }
        assert_eq!(
            s.scripted_ready_until(npc_id),
            Some(Tick(130 + IN_COMBAT_TICKS))
        );

        // The last tick of the window still holds; the next one does not.
        s.current.tick = Tick(130 + IN_COMBAT_TICKS - 1);
        assert!(s.entity_in_combat(npc));
        s.current.tick = Tick(130 + IN_COMBAT_TICKS);
        assert!(!s.entity_in_combat(npc));
        assert_eq!(
            s.entity_animation_state(npc).unwrap().body_candidates[0],
            "pause1"
        );
    }

    #[test]
    fn a_fight_cue_does_not_end_the_stance_but_a_looping_pose_does() {
        let mut s = module_stepper();
        let (_, player_id, npc, npc_id) = pair(&s);
        s.current.tick = Tick(100);
        s.note_scripted_ready_events(&[attack(player_id, npc_id, 100, 130)]);
        // The defender's one-shot reaction.
        s.note_scripted_ready_events(&[CoreEvent::AnimationStarted {
            tick: Tick(130),
            entity: npc_id,
            animation: "cdamages".to_owned(),
            looping: false,
            speed_milli: 1000,
            ticks: Some(30),
        }]);
        assert!(s.entity_in_combat(npc));
        // The script takes the actor over with a pose of its own.
        s.note_scripted_ready_events(&[CoreEvent::AnimationStarted {
            tick: Tick(200),
            entity: npc_id,
            animation: "kneel".to_owned(),
            looping: true,
            speed_milli: 1000,
            ticks: None,
        }]);
        assert!(!s.entity_in_combat(npc));
        assert_eq!(s.scripted_ready_until(npc_id), None);
        // The other fighter is not affected.
        assert!(s.scripted_ready_until(player_id).is_some());
    }

    #[test]
    fn a_new_scripted_attack_renews_the_stance_and_a_module_change_clears_it() {
        let mut s = module_stepper();
        let (_, player_id, _, npc_id) = pair(&s);
        s.current.tick = Tick(100);
        s.note_scripted_ready_events(&[attack(player_id, npc_id, 100, 130)]);
        s.note_scripted_ready_events(&[attack(npc_id, player_id, 300, 320)]);
        assert_eq!(
            s.scripted_ready_until(npc_id),
            Some(Tick(320 + IN_COMBAT_TICKS))
        );
        // An earlier attack arriving late does not shorten it.
        s.note_scripted_ready_events(&[attack(player_id, npc_id, 100, 130)]);
        assert_eq!(
            s.scripted_ready_until(npc_id),
            Some(Tick(320 + IN_COMBAT_TICKS))
        );
        s.follow_module_change();
        assert_eq!(s.scripted_ready_until(npc_id), None);
    }

    fn looping(entity: EntityId, animation: &str, ticks: Option<u64>) -> CoreEvent {
        CoreEvent::AnimationStarted {
            tick: Tick(0),
            entity,
            animation: animation.to_owned(),
            looping: true,
            speed_milli: 1000,
            ticks,
        }
    }

    fn ended(tick: u64) -> CoreEvent {
        CoreEvent::DialogueEnded {
            tick: Tick(tick),
            conversation: cotoroid_protocol::ConversationId(1),
            reason: cotoroid_protocol::DialogueEndReason::Finished,
        }
    }

    /// A conversation of `owner` in which `speaker` has the line.
    fn converse(s: &mut Stepper, owner: EntityId, speaker: Option<EntityId>) {
        s.current.control.context = PlayContext::Conversation {
            owner: cotoroid_protocol::ScriptObject::Entity(owner),
            speaker,
        };
    }

    #[test]
    fn a_looping_pose_with_a_length_leaves_the_stance_in_place() {
        // A script's finite ready loop (`g8r1` for 180 ticks) is not the
        // script taking the actor over for good: the stance resumes after it.
        let mut s = module_stepper();
        let (_, player_id, npc, npc_id) = pair(&s);
        s.current.tick = Tick(100);
        s.note_scripted_ready_events(&[attack(player_id, npc_id, 100, 130)]);
        s.note_scripted_ready_events(&[looping(npc_id, "g8r1", Some(180))]);
        assert_eq!(
            s.scripted_ready_until(npc_id),
            Some(Tick(130 + IN_COMBAT_TICKS))
        );
        s.current.tick = Tick(400);
        assert!(s.entity_in_combat(npc));
        // A pose without an end still does.
        s.note_scripted_ready_events(&[looping(npc_id, "kneel", None)]);
        assert_eq!(s.scripted_ready_until(npc_id), None);
    }

    #[test]
    fn an_attack_inside_a_conversation_holds_the_stance_until_it_ends() {
        let mut s = module_stepper();
        let (player, player_id, npc, npc_id) = pair(&s);
        converse(&mut s, npc_id, Some(npc_id));
        s.current.tick = Tick(100);
        s.note_scripted_ready_events(&[attack(player_id, npc_id, 100, 130)]);
        // Well past the window, the cutscene still goes on.
        s.current.tick = Tick(130 + IN_COMBAT_TICKS + 1000);
        for index in [player, npc] {
            assert!(s.entity_in_combat(index), "entity {index}");
        }
        // It ends: the window runs from the end.
        s.note_scripted_ready_events(&[ended(130 + IN_COMBAT_TICKS + 1000)]);
        let end_of_window = 130 + IN_COMBAT_TICKS + 1000 + IN_COMBAT_TICKS;
        assert_eq!(s.scripted_ready_until(npc_id), Some(Tick(end_of_window)));
        assert!(s.entity_in_combat(npc));
        s.current.tick = Tick(end_of_window);
        assert!(!s.entity_in_combat(npc));
        // A later conversation's end does not move it.
        s.note_scripted_ready_events(&[ended(end_of_window + 5000)]);
        assert_eq!(s.scripted_ready_until(npc_id), Some(Tick(end_of_window)));
    }

    #[test]
    fn an_attack_outside_a_conversation_is_not_held_by_a_later_one() {
        let mut s = module_stepper();
        let (_, player_id, npc, npc_id) = pair(&s);
        s.current.tick = Tick(100);
        s.note_scripted_ready_events(&[attack(player_id, npc_id, 100, 130)]);
        converse(&mut s, npc_id, Some(npc_id));
        s.current.tick = Tick(130 + IN_COMBAT_TICKS);
        assert!(!s.entity_in_combat(npc));
    }

    #[test]
    fn conversation_poses_do_not_outrank_the_stance() {
        let mut s = module_stepper();
        let (player, player_id, npc, npc_id) = pair(&s);
        s.current.tick = Tick(100);
        // No stance: the conversation poses as before.
        converse(&mut s, npc_id, Some(npc_id));
        assert_eq!(
            s.entity_animation_state(npc).unwrap().body_candidates[0],
            "tlknorm"
        );
        assert_eq!(
            s.entity_animation_state(player).unwrap().body_candidates[0],
            "listen"
        );

        s.note_scripted_ready_events(&[attack(player_id, npc_id, 100, 130)]);
        // The speaker keeps the ready body and talks with its head.
        let speaker = s.entity_animation_state(npc).unwrap();
        assert_ne!(speaker.body_candidates[0], "tlknorm");
        assert!(
            speaker.body_candidates[0].ends_with("r1") || speaker.body_candidates[0] == "creadyr",
            "{:?}",
            speaker.body_candidates
        );
        assert_eq!(speaker.head_candidates[0], "tlknorm");
        // The listener keeps it too.
        let listener = s.entity_animation_state(player).unwrap();
        assert_ne!(listener.body_candidates[0], "listen");
        assert!(
            listener.body_candidates[0].ends_with("r1") || listener.body_candidates[0] == "creadyr",
            "{:?}",
            listener.body_candidates
        );
        assert!(listener.looping);
    }
}
