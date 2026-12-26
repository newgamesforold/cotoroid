// SPDX-License-Identifier: GPL-3.0-or-later

//! Conversation presentation (animation review Package A: A7 and
//! A8).
//!
//! Presentation only. The core decides who speaks, who listens and where
//! everybody faces (it turns instantly); this module
//! only says how the adapter should dress that up:
//!
//! * **Poses.** The speaker talks while a line is spoken and keeps
//!   its talking layer while the player chooses a reply (the
//!   reply menu does not refresh the poses). The owner, the node's listener
//!   and the player listen.
//! * **Weapons.** The held items of the participants are
//!   hidden for the conversation, and only when the conversation file asks
//!   (its `UnequipItems` byte, `DialogueView::hides_held_items`); they are
//!   restored when it ends. Whether the original shows weapons outside combat
//!   at all is not yet checked.
//! * **Head gear.** The head gear of the participants is
//!   hidden only when the file asks (`UnequipHItem`,
//!   `DialogueView::hides_head_gear`).
//!
//! A bark does not enter the conversation context (protocol v6), so none of
//! this applies to barks.

use cotoroid_protocol::{DialogueView, EntityKind, EntityView, PlayContext, ScriptObject};

use super::Stepper;

/// What an entity does in the conversation in progress.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConversationRole {
    /// Its line is being spoken.
    Speaking,
    /// It takes part and is not speaking now.
    Listening,
}

impl Stepper {
    /// The part `view` plays in the conversation in progress, `None` when
    /// there is none or the entity does not take part. Only creatures and the
    /// player take part.
    #[must_use]
    pub fn conversation_role(&self, view: &EntityView) -> Option<ConversationRole> {
        if !matches!(view.kind, EntityKind::Creature | EntityKind::Player) {
            return None;
        }
        let PlayContext::Conversation { owner, speaker } = &self.current.control.context else {
            return None;
        };
        let dialogue = self.current.dialogue.as_ref();
        if Some(view.id) == *speaker {
            // Entering the reply wait does not
            // refresh the participants' poses, so the just-finished speaker keeps
            // its talking layer while the choices are shown.
            return Some(ConversationRole::Speaking);
        }
        let listener = dialogue.and_then(|d| d.listener);
        let takes_part = ScriptObject::Entity(view.id) == *owner
            || Some(view.id) == self.player_id()
            // A7b: the node's listener listens too.
            || Some(view.id) == listener;
        takes_part.then_some(ConversationRole::Listening)
    }

    /// Whether the held weapons of entity `index` are hidden: it takes part in a conversation in progress (not a bark) whose
    /// file sets the held-item option (`UnequipItems`).
    #[must_use]
    pub fn entity_weapons_hidden(&self, index: usize) -> bool {
        self.hides_in_conversation(index, |d| d.hides_held_items)
    }

    /// Whether the head gear of entity `index` is hidden: it
    /// takes part in a conversation in progress (not a bark) whose file sets
    /// the head-gear option (`UnequipHItem`). The option is separate from the
    /// held-item one; neither stands in for the other.
    #[must_use]
    pub fn entity_head_gear_hidden(&self, index: usize) -> bool {
        self.hides_in_conversation(index, |d| d.hides_head_gear)
    }

    /// The entity whose head entity `index` follows in the conversation in
    /// progress (effects-gaps head turning, provisional until confirmed
    /// against the original game): the speaker, for everybody who takes part; the speaker
    /// itself looks at the node's listener, else at the player, else at the
    /// conversation's owner. `None` when there is no conversation (a bark is
    /// none), the entity does not take part, or nobody else is there to look
    /// at. Only a creature or the player takes part, so only they get a
    /// target. Says nothing about `SetLockHeadFollowInDialog` or `headtrack`:
    /// see [`Self::entity_head_follow_locked`].
    #[must_use]
    pub fn head_look_target(&self, index: usize) -> Option<usize> {
        let view = self.entity_view(index)?;
        self.conversation_role(view)?;
        let PlayContext::Conversation { owner, speaker } = &self.current.control.context else {
            return None;
        };
        let listener = self.current.dialogue.as_ref().and_then(|d| d.listener);
        let owner = match owner {
            ScriptObject::Entity(id) => Some(*id),
            _ => None,
        };
        let wanted = if *speaker == Some(view.id) {
            listener.or(self.player_id()).or(owner)
        } else {
            speaker.or(owner)
        };
        let wanted = wanted.filter(|id| *id != view.id)?;
        self.slots.iter().position(|id| *id == wanted)
    }

    /// Whether a script locked the head of entity `index`
    /// (`SetLockHeadFollowInDialog`).
    #[must_use]
    pub fn entity_head_follow_locked(&self, index: usize) -> bool {
        self.slots
            .get(index)
            .is_some_and(|id| self.world.head_follow_locked(*id))
    }

    /// The `appearance.2da` row of entity `index`'s sheet, `None` for an
    /// entity without a sheet.
    #[must_use]
    pub fn entity_appearance_row(&self, index: usize) -> Option<i32> {
        let id = *self.slots.get(index)?;
        self.world.sheet(id).map(|sheet| sheet.appearance)
    }

    /// Whether entity `index` takes part in the conversation in progress and
    /// `option` is set on its view. A bark never sets the play context, so it
    /// has no participants.
    fn hides_in_conversation(&self, index: usize, option: fn(&DialogueView) -> bool) -> bool {
        self.entity_view(index).is_some_and(|v| {
            self.conversation_role(v).is_some()
                && self.current.dialogue.as_ref().is_some_and(option)
        })
    }
}

#[cfg(test)]
mod tests {
    use cotoroid_protocol::{
        ConversationId, DialogueKind, DialogueNodeId, DialoguePhase, DialogueText, DialogueView,
        EntityId,
    };

    use super::super::StepperConfig;
    use super::*;

    fn module_stepper() -> Stepper {
        let manager = cotoroid_core::synthetic::manager().unwrap();
        let loaded =
            cotoroid_core::load_module(&manager, cotoroid_core::synthetic::SYNTHETIC_MODULE, 0)
                .unwrap();
        Stepper::with_world(loaded.world, StepperConfig::new(0))
    }

    struct Cast {
        player: usize,
        npc: usize,
        npc_id: EntityId,
        other: usize,
        other_id: EntityId,
    }

    /// The player, the module's one creature, and a bystander made by copying it.
    fn cast(s: &mut Stepper) -> Cast {
        let player_id = s.player_id().unwrap();
        let (npc, npc_id) = (0..s.entity_count())
            .find_map(|i| {
                let v = s.entity_view(i)?;
                (v.id != player_id && v.kind == EntityKind::Creature).then_some((i, v.id))
            })
            .expect("a creature");
        let other_id = EntityId::new(900, 0);
        let mut copy = s.entity_view(npc).unwrap().clone();
        copy.id = other_id;
        s.current.entities.push(copy);
        s.slots.push(other_id);
        Cast {
            player: s.player_index().unwrap(),
            npc,
            npc_id,
            other: s.slots.len() - 1,
            other_id,
        }
    }

    /// A conversation of `owner` in which `speaker` has the line, `listener`
    /// is the node's listener, and the line is spoken or awaits a reply. Its
    /// file sets neither hiding option.
    fn converse(
        s: &mut Stepper,
        owner: EntityId,
        speaker: Option<EntityId>,
        listener: Option<EntityId>,
        awaiting: bool,
    ) {
        converse_hiding(s, owner, speaker, listener, awaiting, (false, false));
    }

    /// As [`converse`], with the file's held-item and head-gear options.
    fn converse_hiding(
        s: &mut Stepper,
        owner: EntityId,
        speaker: Option<EntityId>,
        listener: Option<EntityId>,
        awaiting: bool,
        (hides_held_items, hides_head_gear): (bool, bool),
    ) {
        s.current.control.context = PlayContext::Conversation {
            owner: ScriptObject::Entity(owner),
            speaker,
        };
        s.current.dialogue = Some(DialogueView {
            conversation: ConversationId(1),
            kind: DialogueKind::Cinematic,
            owner: ScriptObject::Entity(owner),
            speaker,
            listener,
            node: DialogueNodeId(0),
            entry: 0,
            text: DialogueText::default(),
            voice_resref: None,
            lip_resrefs: Vec::new(),
            replies: Vec::new(),
            phase: if awaiting {
                DialoguePhase::AwaitingReply
            } else {
                DialoguePhase::Speaking { ticks_left: 60 }
            },
            paused: false,
            skippable: false,
            staging: None,
            active_camera: None,
            hides_held_items,
            hides_head_gear,
        });
    }

    #[test]
    fn the_speaker_talks_while_the_line_is_spoken() {
        let mut s = module_stepper();
        let c = cast(&mut s);
        let player = s.player_id();
        converse(&mut s, c.npc_id, Some(c.npc_id), player, false);
        let state = s.entity_animation_state(c.npc).unwrap();
        assert_eq!(
            state.body_candidates,
            vec!["tlknorm", "pause1", "cpause1", "default"]
        );
        assert_eq!(state.head_candidates, vec!["tlknorm", "pause1", "default"]);
        let state = s.entity_animation_state(c.player).unwrap();
        assert_eq!(
            state.body_candidates,
            vec!["listen", "pause1", "cpause1", "default"]
        );
    }

    #[test]
    fn the_speaker_keeps_the_talking_layer_while_a_reply_is_awaited() {
        // The reply menu appearing does not swap the layers; the
        // just-finished speaker keeps talking, the listener keeps listening.
        let mut s = module_stepper();
        let c = cast(&mut s);
        let player = s.player_id();
        converse(&mut s, c.npc_id, Some(c.npc_id), player, true);
        let state = s.entity_animation_state(c.npc).unwrap();
        assert_eq!(
            state.body_candidates,
            vec!["tlknorm", "pause1", "cpause1", "default"]
        );
        assert_eq!(state.head_candidates, vec!["tlknorm", "pause1", "default"]);
        assert!(state.looping);
        let state = s.entity_animation_state(c.player).unwrap();
        assert_eq!(
            state.body_candidates,
            vec!["listen", "pause1", "cpause1", "default"]
        );
    }

    #[test]
    fn the_nodes_listener_listens_and_a_bystander_does_not() {
        let mut s = module_stepper();
        let c = cast(&mut s);
        // The owner speaks to a third party (a companion), not to the player.
        converse(&mut s, c.npc_id, Some(c.npc_id), Some(c.other_id), false);
        let state = s.entity_animation_state(c.other).unwrap();
        assert_eq!(
            state.body_candidates,
            vec!["listen", "pause1", "cpause1", "default"]
        );
        assert_eq!(state.head_candidates, vec!["listen", "pause1", "default"]);
        // Without that listener the same creature just idles.
        converse(&mut s, c.npc_id, Some(c.npc_id), None, false);
        let state = s.entity_animation_state(c.other).unwrap();
        assert_eq!(state.body_candidates[0], "pause1");
        assert_eq!(state.head_candidates, vec!["pause1", "default"]);
    }

    #[test]
    fn a_door_never_takes_part_in_a_conversation() {
        let mut s = module_stepper();
        let c = cast(&mut s);
        let player = s.player_id();
        converse_hiding(
            &mut s,
            c.npc_id,
            Some(c.npc_id),
            player,
            false,
            (true, true),
        );
        let door = (0..s.entity_count())
            .find(|i| s.entity_kind(*i) == Some(EntityKind::Door))
            .expect("a door");
        assert!(!s.entity_weapons_hidden(door));
        assert!(!s.entity_head_gear_hidden(door));
    }

    #[test]
    fn participants_hide_their_weapons_only_when_the_file_sets_the_held_item_option() {
        let mut s = module_stepper();
        let c = cast(&mut s);
        let player = s.player_id();
        for i in [c.player, c.npc, c.other] {
            assert!(!s.entity_weapons_hidden(i));
        }
        // A conversation whose file does not ask: nothing is hidden.
        converse(&mut s, c.npc_id, Some(c.npc_id), player, false);
        for i in [c.player, c.npc, c.other] {
            assert!(!s.entity_weapons_hidden(i), "no option, entity {i}");
        }
        // The held-item option hides the participants' weapons, not a bystander's.
        converse_hiding(
            &mut s,
            c.npc_id,
            Some(c.npc_id),
            player,
            false,
            (true, false),
        );
        for i in [c.player, c.npc] {
            assert!(s.entity_weapons_hidden(i), "participant {i}");
        }
        assert!(!s.entity_weapons_hidden(c.other));
        // They stay hidden while a reply is awaited.
        converse_hiding(
            &mut s,
            c.npc_id,
            Some(c.npc_id),
            player,
            true,
            (true, false),
        );
        assert!(s.entity_weapons_hidden(c.npc) && s.entity_weapons_hidden(c.player));
        // The conversation ends: everything is restored.
        s.current.control.context = PlayContext::World;
        s.current.dialogue = None;
        for i in [c.player, c.npc, c.other] {
            assert!(!s.entity_weapons_hidden(i));
        }
    }

    #[test]
    fn head_gear_is_hidden_only_when_the_file_sets_the_head_gear_option() {
        let mut s = module_stepper();
        let c = cast(&mut s);
        let player = s.player_id();
        for i in [c.player, c.npc, c.other] {
            assert!(!s.entity_head_gear_hidden(i));
        }
        converse(&mut s, c.npc_id, Some(c.npc_id), player, false);
        for i in [c.player, c.npc, c.other] {
            assert!(!s.entity_head_gear_hidden(i), "no option, entity {i}");
        }
        converse_hiding(
            &mut s,
            c.npc_id,
            Some(c.npc_id),
            player,
            false,
            (false, true),
        );
        for i in [c.player, c.npc] {
            assert!(s.entity_head_gear_hidden(i), "participant {i}");
        }
        assert!(!s.entity_head_gear_hidden(c.other));
        s.current.control.context = PlayContext::World;
        s.current.dialogue = None;
        for i in [c.player, c.npc, c.other] {
            assert!(!s.entity_head_gear_hidden(i));
        }
    }

    #[test]
    fn the_two_options_are_independent() {
        let mut s = module_stepper();
        let c = cast(&mut s);
        let player = s.player_id();
        converse_hiding(
            &mut s,
            c.npc_id,
            Some(c.npc_id),
            player,
            false,
            (true, false),
        );
        assert!(s.entity_weapons_hidden(c.npc));
        assert!(!s.entity_head_gear_hidden(c.npc));
        converse_hiding(
            &mut s,
            c.npc_id,
            Some(c.npc_id),
            player,
            false,
            (false, true),
        );
        assert!(!s.entity_weapons_hidden(c.npc));
        assert!(s.entity_head_gear_hidden(c.npc));
        converse_hiding(
            &mut s,
            c.npc_id,
            Some(c.npc_id),
            player,
            false,
            (true, true),
        );
        assert!(s.entity_weapons_hidden(c.player) && s.entity_head_gear_hidden(c.player));
    }

    #[test]
    fn a_bark_is_not_a_conversation_and_changes_nothing() {
        let mut s = module_stepper();
        let c = cast(&mut s);
        // A bark leaves the play context alone (protocol v6): only a dialogue
        // view exists, so nobody takes a conversation pose, whatever the
        // file's options say.
        let player = s.player_id();
        converse_hiding(
            &mut s,
            c.npc_id,
            Some(c.npc_id),
            player,
            false,
            (true, true),
        );
        s.current.control.context = PlayContext::World;
        if let Some(d) = s.current.dialogue.as_mut() {
            d.kind = DialogueKind::Bark;
        }
        for i in [c.player, c.npc] {
            assert!(!s.entity_weapons_hidden(i));
            assert!(!s.entity_head_gear_hidden(i));
            assert_eq!(
                s.entity_animation_state(i).unwrap().body_candidates[0],
                "pause1"
            );
        }
    }
    #[test]
    fn heads_follow_the_speaker_and_the_speaker_looks_at_the_listener() {
        let mut s = module_stepper();
        let c = cast(&mut s);
        let player_id = s.player_id().unwrap();
        // The creature speaks to the player: the player follows the creature;
        // the creature looks at the player; a bystander takes no part.
        converse(&mut s, c.npc_id, Some(c.npc_id), Some(player_id), false);
        assert_eq!(s.head_look_target(c.player), Some(c.npc));
        assert_eq!(s.head_look_target(c.npc), Some(c.player));
        assert_eq!(s.head_look_target(c.other), None);
        // The node's listener (the bystander) takes part and follows the
        // speaker, and the speaker looks at it.
        converse(&mut s, c.npc_id, Some(c.npc_id), Some(c.other_id), false);
        assert_eq!(s.head_look_target(c.other), Some(c.npc));
        assert_eq!(s.head_look_target(c.npc), Some(c.other));
        // No listener named: the speaker looks at the player.
        converse(&mut s, c.npc_id, Some(c.npc_id), None, false);
        assert_eq!(s.head_look_target(c.npc), Some(c.player));
        // The player's reply is chosen: nobody speaks, everybody follows the
        // owner, who looks at the player.
        converse(&mut s, c.npc_id, None, None, true);
        assert_eq!(s.head_look_target(c.player), Some(c.npc));
        assert_eq!(s.head_look_target(c.npc), None);
    }

    #[test]
    fn no_head_follows_anything_outside_a_conversation() {
        let mut s = module_stepper();
        let c = cast(&mut s);
        for i in [c.player, c.npc, c.other] {
            assert_eq!(s.head_look_target(i), None);
        }
        let player = s.player_id();
        converse(&mut s, c.npc_id, Some(c.npc_id), player, false);
        s.current.control.context = PlayContext::World;
        if let Some(d) = s.current.dialogue.as_mut() {
            d.kind = DialogueKind::Bark;
        }
        for i in [c.player, c.npc] {
            assert_eq!(s.head_look_target(i), None, "a bark has no participants");
        }
        assert!(!s.entity_head_follow_locked(c.npc));
    }
}
