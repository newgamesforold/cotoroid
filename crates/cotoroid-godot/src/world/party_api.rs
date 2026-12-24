// SPDX-License-Identifier: GPL-3.0-or-later

//! The party's part of the `CotoroidWorld` node (ADR-0027): the leader the
//! camera follows, the cycling key and the verification script's leader
//! switch. A second `#[godot_api]` block, so the party stays out of the main
//! one.

use godot::prelude::*;

use super::{CotoroidWorld, saturating_i64};

#[godot_api(secondary)]
impl CotoroidWorld {
    /// Index of the party leader in the entity list (-1 without a module, or
    /// when the leader has no index). The scene's camera follows it.
    #[func]
    fn leader_index(&self) -> i64 {
        self.stepper
            .as_ref()
            .and_then(crate::stepper::Stepper::leader_index)
            .map_or(-1, |i| saturating_i64(i as u64))
    }

    /// The leader's stealth toggle for the HUD's Stealth button: `stealthed`
    /// (in stealth mode now), `generator` (wears a stealth field generator,
    /// or has a power or feat in its place)
    /// and `refusal`, the core's word for why entering is refused now
    /// (`not_allowed`, `in_combat`, `in_conversation`, `not_a_creature`; ""
    /// when allowed or already stealthed). Empty without a leader. The toggle
    /// itself is `use_skill(2, -1)`.
    #[func]
    fn leader_stealth(&self) -> VarDictionary {
        let mut d = VarDictionary::new();
        if let Some((stealthed, generator, refusal)) = self
            .stepper
            .as_ref()
            .and_then(crate::stepper::Stepper::leader_stealth)
        {
            d.set("stealthed", stealthed);
            d.set("generator", generator);
            d.set("refusal", refusal);
        }
        d
    }

    /// The cycling key: queues `SetLeader` for the next party member in join
    /// order. Returns the command's id, or -1 (no leader, or a party of one).
    #[func]
    fn cycle_leader(&mut self) -> i64 {
        self.stepper
            .as_mut()
            .and_then(|s| s.cycle_leader().ok())
            .map_or(-1, |id| saturating_i64(id.0))
    }

    /// Queues `SetLeader` for entity `entity_index`. Returns the command's
    /// id, or -1 for an unknown index.
    #[func]
    fn set_leader(&mut self, entity_index: i64) -> i64 {
        let (Some(stepper), Ok(index)) = (self.stepper.as_mut(), usize::try_from(entity_index))
        else {
            return -1;
        };
        stepper
            .set_leader(index)
            .map_or(-1, |id| saturating_i64(id.0))
    }

    /// Schedules `SetLeader` for entity `entity_index` at core tick `tick`
    /// (verification scripts, same meaning as `cotoroid-cli module run
    /// --set-leader TICK:#INDEX`). Returns the command's id, or -1.
    #[func]
    fn schedule_set_leader(&mut self, tick: i64, entity_index: i64) -> i64 {
        let (Some(stepper), Ok(tick), Ok(index)) = (
            self.stepper.as_mut(),
            u64::try_from(tick),
            usize::try_from(entity_index),
        ) else {
            return -1;
        };
        stepper
            .schedule_set_leader(tick, index)
            .map_or(-1, |id| saturating_i64(id.0))
    }

    /// The party as one line for the HUD: the leader and the members by
    /// index, solo mode.
    #[func]
    fn party_text(&self) -> GString {
        let Some(stepper) = self.stepper.as_ref() else {
            return GString::new();
        };
        let control = stepper.control();
        let name = |id: &cotoroid_protocol::EntityId| {
            stepper.index_of(*id).map_or_else(
                || format!("{}:{}", id.index, id.generation),
                |i| i.to_string(),
            )
        };
        let members: Vec<String> = control
            .party
            .iter()
            .map(|m| {
                if control.leader == Some(*m) {
                    format!("[{}]", name(m))
                } else {
                    name(m)
                }
            })
            .collect();
        GString::from(&format!(
            "party {}{}  (Tab: next leader)",
            members.join(" "),
            if control.solo { "  solo" } else { "" }
        ))
    }
}
