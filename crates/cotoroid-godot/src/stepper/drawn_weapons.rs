// SPDX-License-Identifier: GPL-3.0-or-later

//! The party's weapons drawn out of combat (ADR-0029 amendment for the action bar's key).
//!
//! While the player keeps the action bar up out of combat (X), the party
//! stands in the combat ready loop with its lightsabers lit. Presentation
//! only: the combat flag, the core, the snapshot and the saves are untouched,
//! so nothing that asks whether there is a fight (resting, autosaves, the
//! frozen bar, scripts) sees a difference.

use cotoroid_protocol::{EntityId, PlayContext};

use super::Stepper;

impl Stepper {
    /// Whether the player has the party's weapons out (see the module docs).
    pub fn set_weapons_drawn(&mut self, drawn: bool) {
        self.weapons_drawn = drawn;
    }

    /// Whether `entity` is a party member standing with its weapon out on the
    /// player's word now. Not in a conversation: the weapons are put away for
    /// it and come out again after it.
    #[must_use]
    pub(super) fn weapon_drawn_now(&self, entity: EntityId) -> bool {
        self.weapons_drawn
            && !matches!(
                self.current.control.context,
                PlayContext::Conversation { .. }
            )
            && self.current.dialogue.is_none()
            && self.current.control.party.contains(&entity)
    }

    /// Whether entity `index` has its weapon ready as the scene should show
    /// it: in combat ([`Stepper::entity_in_combat`]) or drawn by the player.
    /// The scene lights lightsaber blades from it. False for an unknown entity.
    #[must_use]
    pub fn entity_weapon_ready(&self, index: usize) -> bool {
        self.entity_in_combat(index)
            || self
                .entity_view(index)
                .is_some_and(|v| !v.dead && self.weapon_drawn_now(v.id))
    }
}

#[cfg(test)]
mod tests {
    use cotoroid_protocol::{EntityKind, ScriptObject};

    use super::super::StepperConfig;
    use super::*;

    /// A stepper whose party is the player alone, the player's index and the
    /// index and id of a creature outside the party.
    fn world() -> (Stepper, usize, usize, EntityId) {
        let manager = cotoroid_core::synthetic::manager().unwrap();
        let loaded =
            cotoroid_core::load_module(&manager, cotoroid_core::synthetic::SYNTHETIC_MODULE, 0)
                .unwrap();
        let mut s = Stepper::with_world(loaded.world, StepperConfig::new(0));
        let player = s.player_index().unwrap();
        let player_id = s.entity_id(player).unwrap();
        let (npc, npc_id) = (0..s.entity_count())
            .find_map(|i| {
                let v = s.entity_view(i)?;
                (v.id != player_id && v.kind == EntityKind::Creature).then_some((i, v.id))
            })
            .expect("a creature");
        s.current.control.party = vec![player_id];
        (s, player, npc, npc_id)
    }

    fn pose(s: &Stepper, index: usize) -> String {
        s.entity_animation_state(index).unwrap().body_candidates[0].clone()
    }

    #[test]
    fn drawn_weapons_show_on_the_party_only_and_are_not_combat() {
        let (mut s, player, npc, npc_id) = world();
        assert_eq!(pose(&s, player), "pause1");
        assert!(!s.entity_weapon_ready(player));

        s.set_weapons_drawn(true);
        let drawn = pose(&s, player);
        assert!(drawn.ends_with("r1") || drawn == "creadyr", "{drawn}");
        assert!(s.entity_weapon_ready(player));
        assert_eq!(pose(&s, npc), "pause1", "a bystander stays at rest");
        assert!(!s.entity_weapon_ready(npc));
        assert!(!s.entity_weapon_ready(999));
        // No fight for anything that asks.
        assert!(!s.entity_in_combat(player));
        assert!(!s.entity_view(player).unwrap().in_combat);

        // A companion draws with the leader.
        s.current.control.party.push(npc_id);
        assert_ne!(pose(&s, npc), "pause1");
        assert!(s.entity_weapon_ready(npc));

        s.set_weapons_drawn(false);
        assert_eq!(pose(&s, player), "pause1");
        assert!(!s.entity_weapon_ready(player));
    }

    #[test]
    fn a_conversation_puts_drawn_weapons_away_until_it_ends() {
        let (mut s, player, _, npc_id) = world();
        s.set_weapons_drawn(true);
        let before = s.current.control.context;
        s.current.control.context = PlayContext::Conversation {
            owner: ScriptObject::Entity(npc_id),
            speaker: Some(npc_id),
        };
        assert!(!s.entity_weapon_ready(player));
        assert_eq!(pose(&s, player), "listen");
        s.current.control.context = before;
        assert!(s.entity_weapon_ready(player));
    }

    #[test]
    fn a_dead_member_holds_no_drawn_weapon_and_a_module_change_keeps_them_out() {
        let (mut s, player, _, _) = world();
        s.set_weapons_drawn(true);
        s.follow_module_change();
        assert!(s.entity_weapon_ready(player));
        s.current.entities[player].dead = true;
        assert!(!s.entity_weapon_ready(player));
    }
}
