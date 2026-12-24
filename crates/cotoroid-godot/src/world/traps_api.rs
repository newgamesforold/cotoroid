// SPDX-License-Identifier: GPL-3.0-or-later

//! The mine and trap calls of `CotoroidWorld` (protocol v29, ADR-0030
//! amendment 3): the traps the party can see, as rows with their ground
//! area, and the Disarm and Recover commands of the leader. Glue only: the
//! stepper builds the rows and commands (`stepper/traps.rs`) and the core
//! decides every outcome.
//!
//! What happened to a trap (found, disarmed, set off) reaches the frontend
//! in the `step_events` payload (`TrapDetected`, `SkillUsed`,
//! `TrapTriggered`), which GDScript reads like the other event listeners.

use godot::prelude::*;

use super::{CotoroidWorld, saturating_i64, to_vector3};
use crate::stepper::TrapAction;

#[godot_api(secondary)]
impl CotoroidWorld {
    /// The traps the party can see now (found, or laid by the party), as
    /// rows: `id` (the entity index `trap_action` takes, -1 when the trap has
    /// none), `entity_index` and `entity_generation` (the handle the event
    /// feed names it by), `center` (Vector3, Godot metres), `polygon`
    /// (PackedVector3Array of the area's corners, at the object's height),
    /// `base_type`, `disarmable`, `laid`, `recoverable` (a kit comes back) and
    /// `name`.
    #[func]
    fn detected_traps(&self) -> Array<VarDictionary> {
        let mut out = Array::new();
        let Some(s) = self.stepper.as_ref() else {
            return out;
        };
        for t in s.detected_traps() {
            let mut d = VarDictionary::new();
            d.set("id", t.slot.map_or(-1, |i| i64::try_from(i).unwrap_or(-1)));
            d.set("entity_index", i64::from(t.entity.index));
            d.set("entity_generation", i64::from(t.entity.generation));
            d.set("center", to_vector3(t.center));
            let mut polygon = PackedVector3Array::new();
            for p in &t.polygon {
                polygon.push(to_vector3(*p));
            }
            d.set("polygon", &polygon.to_variant());
            d.set("base_type", i64::from(t.base_type));
            d.set("disarmable", t.disarmable);
            d.set("laid", t.laid);
            d.set("recoverable", t.recoverable);
            d.set("name", &GString::from(t.name.as_str()).to_variant());
            out.push(&d);
        }
        out
    }

    /// Queues `DisarmTrap` (`word` is `"disarm"`) or `RecoverTrap`
    /// (`"recover"`) of the leader on the trap at entity index `id`
    /// (replacing the leader's queue). Returns the command's id, or -1. The
    /// core decides: `command_outcome` and `command_reject_reason` say how it
    /// went.
    #[func]
    fn trap_action(&mut self, word: GString, id: i64) -> i64 {
        let (Some(s), Some(action), Ok(index)) = (
            self.stepper.as_mut(),
            TrapAction::from_word(&word.to_string()),
            usize::try_from(id),
        ) else {
            return -1;
        };
        s.trap_action(action, index)
            .map_or(-1, |id| saturating_i64(id.0))
    }
}
