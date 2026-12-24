// SPDX-License-Identifier: GPL-3.0-or-later

//! The main character takes the lead in a scene (ADR-0027 amendment 33):
//! **our rule**, a design decision, not evidence about the original.
//!
//! Many entry scripts start their conversation with the creature that walked
//! in. With a companion leading that is the companion, which then stands in
//! for the main character. Other scripts of the same games hand control back
//! first (`SetPartyLeader(-1)`); this does it for the ones that forget.
//!
//! It applies to a conversation that the `OnEnter` of a trigger, an area or
//! an encounter (or the module's `OnClientEnter`) starts between someone
//! outside the party and the companion that leads, when the main character
//! is with it. Not to a bark, to the player's own click, to a terminal a
//! companion uses, or to a companion's talk with the main character.

use cotoroid_protocol::{EntityId, LeaderCause, ScriptObject};

use super::runtime::starts_as_bark;
use crate::world::World;

/// Who converses once the main character has taken the companion's place.
pub(super) struct SceneRoles {
    /// The object that starts the conversation.
    pub(super) caller: ScriptObject,
    /// The object it addresses.
    pub(super) target: ScriptObject,
    /// The companion that led.
    pub(super) companion: EntityId,
    /// The main character.
    pub(super) main: EntityId,
}

impl World {
    /// The roles of a scene that a script starts with the companion that
    /// leads, or `None` when the scene stays as the script has it. `caller`
    /// is the object whose action it is.
    pub(super) fn scene_roles(
        &self,
        caller: ScriptObject,
        target: Option<ScriptObject>,
        dialogue: &str,
    ) -> Option<SceneRoles> {
        let (companion, main) = self.escorted_main()?;
        let target = target.filter(|t| self.object_exists(*t))?;
        let led = ScriptObject::Entity(companion);
        let outside = |o: ScriptObject| match o {
            ScriptObject::Entity(id) => !self.control.in_party(id),
            _ => true,
        };
        // A trigger that addresses the companion has the main character
        // speak to it: that is the trigger's own scene (`outside`).
        let (caller, target) = if target == led && outside(caller) {
            (caller, ScriptObject::Entity(main))
        } else if caller == led && outside(target) {
            (ScriptObject::Entity(main), target)
        } else {
            return None;
        };
        let owner = if caller == ScriptObject::Entity(main) {
            target
        } else {
            self.conversant_for(caller)
        };
        let name = if dialogue.is_empty() {
            self.own_conversation(owner)?
        } else {
            dialogue.to_owned()
        };
        let loaded = self.loaded(&name)?;
        (!starts_as_bark(&loaded, self.talk.as_deref())).then_some(SceneRoles {
            caller,
            target,
            companion,
            main,
        })
    }

    /// Gives the main character the lead, once the scene is accepted.
    pub(super) fn main_character_leads_scene(&mut self, roles: &SceneRoles) {
        self.stop_ordered_walk(roles.companion);
        // It is in the party and alive (`escorted_main`).
        let _ = self.party_set_leader(roles.main, LeaderCause::Script);
    }
}
