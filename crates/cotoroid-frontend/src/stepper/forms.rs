// SPDX-License-Identifier: GPL-3.0-or-later

//! Force forms in the stepper (protocol v46, ADR-0066). The
//! core owns the forms a creature knows, which one is current and whether it
//! is active ([`FormsView`] in the character sheet); the adapter only reads
//! them and sends [`CoreCommand::SetForm`], which the core validates.
//! [`Stepper::forms_serial`] counts what can change the answer, so a HUD
//! indicator re-reads only when it moved.

use cotoroid_protocol::{CommandId, CoreCommand, CoreEvent, EntityId, FormsView};

use super::Stepper;

impl Stepper {
    /// The Force forms of `creature` (`None` in KotOR I, or when it knows
    /// none), from the character sheet query.
    #[must_use]
    pub fn forms_of(&self, creature: EntityId) -> Option<FormsView> {
        self.character_sheet(creature).and_then(|s| s.forms)
    }

    /// Counts the events that can change a creature's forms or whether the
    /// current one is active: a form change, an item change (a lightsaber in
    /// hand), a leader or party change, a module change.
    #[must_use]
    pub fn forms_serial(&self) -> u64 {
        self.forms_changes
    }

    /// Queues `SetForm` for `creature`. The core validates it (it acts at
    /// once, also while paused).
    pub fn set_form(&mut self, creature: EntityId, form: i32) -> CommandId {
        self.queue(CoreCommand::SetForm { creature, form })
    }

    /// Reads the events of a tick that move the forms serial.
    pub(super) fn note_forms_events(&mut self, events: &[CoreEvent]) {
        for event in events {
            if matches!(
                event,
                CoreEvent::FormChanged { .. }
                    | CoreEvent::ItemsChanged { .. }
                    | CoreEvent::ModuleChanged { .. }
                    | CoreEvent::LeaderChanged { .. }
                    | CoreEvent::PartyMemberJoined { .. }
                    | CoreEvent::PartyMemberLeft { .. }
            ) {
                self.forms_changes += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use cotoroid_protocol::Tick;

    use super::super::StepperConfig;
    use super::*;

    #[test]
    fn the_serial_moves_with_form_and_item_events_and_the_command_is_queued() {
        let manager = cotoroid_core::synthetic::manager().unwrap();
        let loaded =
            cotoroid_core::load_module(&manager, cotoroid_core::synthetic::SYNTHETIC_MODULE, 0)
                .unwrap();
        let mut s = Stepper::with_world(loaded.world, StepperConfig::new(0));
        let leader = s.leader().unwrap();
        // KotOR I (and the synthetic profile) have no forms.
        assert_eq!(s.forms_of(leader), None);
        assert_eq!(s.forms_serial(), 0);
        s.note_forms_events(&[CoreEvent::FormChanged {
            tick: Tick(1),
            creature: leader,
            form: Some(258),
        }]);
        assert_eq!(s.forms_serial(), 1);
        s.note_forms_events(&[CoreEvent::ItemsChanged {
            tick: Tick(2),
            holders: vec![],
        }]);
        assert_eq!(s.forms_serial(), 2);
        let id = s.set_form(leader, 258);
        assert_eq!(
            s.queued_commands()
                .iter()
                .map(|c| (c.id, c.body.clone()))
                .collect::<Vec<_>>(),
            vec![(
                id,
                CoreCommand::SetForm {
                    creature: leader,
                    form: 258
                }
            )]
        );
    }
}
