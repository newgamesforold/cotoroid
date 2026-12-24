// SPDX-License-Identifier: GPL-3.0-or-later

//! Objects the core makes at run time (`CreateObject`, ADR-0012 amendment 5,
//! protocol v11). Engine-free, like the rest of the stepper.
//!
//! * The core announces the object with [`CoreEvent::ObjectCreated`], whose
//!   descriptor lives in the world (`World::descriptor_of`), not in the
//!   [`ModuleView`](cotoroid_protocol::ModuleView). The stepper gives the
//!   entity the next frontend index when it reads the event, so
//!   `entity_count` grows and `module.gd` builds a node for it
//!   (`_sync_new_entities`); the old indices stay.
//! * [`Stepper::entity_descriptor`] is the one lookup of the static
//!   description (tag, template, model, head, kind) by frontend index. It
//!   works for the module's entities and for the ones made at run time, and
//!   does not assume that index `i` is entry `i` of the module view (a party
//!   NPC and a created object may be interleaved).

use cotoroid_protocol::{CoreEvent, EntityDescriptor};

use super::Stepper;

impl Stepper {
    /// The static description of entity `index`: the module's descriptor, or
    /// the one the core announced for an object made at run time.
    #[must_use]
    pub fn entity_descriptor(&self, index: usize) -> Option<&EntityDescriptor> {
        let id = *self.slots.get(index)?;
        // Most indices are entry `index` of the module view.
        if let Some(d) = self.world.module_view().and_then(|v| v.entities.get(index))
            && d.id == id
        {
            return Some(d);
        }
        self.world.descriptor_of(id)
    }

    /// **Test-only.** Runs the loaded content script `name` at core tick
    /// `tick` on entity `index` (the player when `None`), as `cotoroid-cli
    /// module run --run-script` does: a way to reach a script (for example
    /// one that calls `CreateObject`) that the chain of events would reach
    /// later. Returns whether the script is loaded and the entity exists.
    pub fn force_script(&mut self, tick: u64, name: &str, index: Option<usize>) -> bool {
        let target = match index {
            Some(i) => self.slots.get(i).copied(),
            None => self.world.player(),
        };
        target.is_some_and(|id| {
            self.world
                .force_script(tick, name, cotoroid_protocol::ScriptObject::Entity(id))
        })
    }

    /// Gives every object the events announce (`ObjectCreated`) the next
    /// entity index, in event order. An entity that already has an index
    /// keeps it.
    pub(super) fn note_created_events(&mut self, events: &[CoreEvent]) {
        for event in events {
            if let CoreEvent::ObjectCreated { descriptor, .. } = event
                && !self.slots.contains(&descriptor.id)
            {
                self.slots.push(descriptor.id);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use cotoroid_protocol::{EntityId, EntityKind, Tick};

    use super::super::StepperConfig;
    use super::*;

    fn module_stepper() -> Stepper {
        let manager = cotoroid_core::synthetic::manager().unwrap();
        let loaded =
            cotoroid_core::load_module(&manager, cotoroid_core::synthetic::SYNTHETIC_MODULE, 0)
                .unwrap();
        Stepper::with_world(loaded.world, StepperConfig::new(0))
    }

    fn created(id: EntityId, view: &Stepper) -> CoreEvent {
        let mut descriptor = view.module_view().unwrap().entities[0].clone();
        descriptor.id = id;
        descriptor.kind = EntityKind::Creature;
        descriptor.tag = Some("made".into());
        descriptor.git_index = None;
        CoreEvent::ObjectCreated {
            tick: Tick(1),
            descriptor,
            creator: None,
        }
    }

    #[test]
    fn a_module_entity_is_described_by_its_own_entry() {
        let s = module_stepper();
        for i in 0..s.entity_count() {
            let d = s.entity_descriptor(i).expect("descriptor");
            assert_eq!(Some(d.id), s.entity_id(i));
        }
        assert!(s.entity_descriptor(s.entity_count()).is_none());
    }

    #[test]
    fn an_announced_object_gets_the_next_index_once() {
        let mut s = module_stepper();
        let count = s.entity_count();
        let event = created(EntityId::new(9_000, 0), &s);
        s.note_created_events(std::slice::from_ref(&event));
        assert_eq!(s.entity_count(), count + 1);
        assert_eq!(s.entity_id(count), Some(EntityId::new(9_000, 0)));
        // The same event again changes nothing, and the old indices stay.
        s.note_created_events(&[event]);
        assert_eq!(s.entity_count(), count + 1);
        assert_eq!(
            s.entity_id(0),
            Some(s.module_view().unwrap().entities[0].id)
        );
    }

    #[test]
    fn events_that_announce_nothing_leave_the_table_alone() {
        let mut s = module_stepper();
        let count = s.entity_count();
        s.note_created_events(&[CoreEvent::PartySelectionOpened {
            tick: Tick(1),
            exit_script: String::new(),
            forced: vec![],
        }]);
        assert_eq!(s.entity_count(), count);
    }
}
