// SPDX-License-Identifier: GPL-3.0-or-later

//! The party selection screen (ADR-0027 amendment 1, `specs/party.md`
//! section 8).
//!
//! `ShowPartySelectionGUI(sExitScript, nForceNPC1, nForceNPC2)` asks for a
//! modal screen. The request waits while a conversation is in progress (the
//! node script that calls it runs inside one) and **opens** in the first
//! party phase in which the play context is the world: the context becomes
//! [`PlayContext::PartySelection`] (movement, interaction, dialogue and the
//! leader switch are refused), the leader's steer ends and
//! [`CoreEvent::PartySelectionOpened`] is emitted.
//!
//! The world is not frozen by the core: a frontend holds the clock with
//! `World::apply` while a person fiddles with the screen (ADR-0013 decision
//! 6), and a driver that has a pick ready answers in a step.
//!
//! [`CoreCommand::ChooseParty`] confirms. The forced NPCs must be in the
//! list, every NPC must be in the party table (and selectable unless
//! forced) and at most [`MAX_PICKS`] may be named. On acceptance:
//!
//! 1. the active members that are not in the list leave the party and are
//!    **destroyed** (the original sends them back to the ship);
//! 2. the NPCs of the list join in the list's order: a member stays where
//!    it stands; an NPC whose creature stands in the module joins as it is;
//!    an NPC with no creature is **made from its template's spawn kit**
//!    ([`spawn`](super::spawn)) at the formation point behind the leader,
//!    facing the leader's way, and its [`CoreEvent::PartyMemberSpawned`]
//!    precedes its join;
//! 3. the screen closes ([`CoreEvent::PartySelectionClosed`]);
//! 4. in the same tick's party phase the **exit script** runs with the
//!    module as `OBJECT_SELF` (both reference engines run it with no
//!    object).
//!
//! [`CoreCommand::CancelPartySelection`] closes the screen unchanged and
//! does **not** run the exit script (KotOR.js; the owner): an exit
//! script that leaves the area must not run when the player backs out. It is
//! refused while an NPC is forced.
//!
//! The automatic policy ([`World::auto_party_choice`]) is the forced NPCs
//! and nothing else, in the order the call gave them.
//!
//! Nothing here names a template, script, tag or module of the game.

use cotoroid_protocol::{
    CoreCommand, CoreEvent, EntityId, PartyChoiceRefusal, PartySelectionEnd, PartySelectionView,
    PartySlotView, PlayContext, Position, RejectReason, ScriptObject, ScriptSource,
    SteerStopReason,
};
use serde::{Deserialize, Serialize};

use super::{MAX_PARTY, bump};
use crate::script::EventData;
use crate::world::World;

/// The most NPCs the screen can pick: the party size less the player.
pub const MAX_PICKS: usize = MAX_PARTY - 1;

/// A party selection screen a script asked for (the saved state of an open
/// screen and its arguments).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartyScreen {
    pub(crate) exit_script: String,
    pub(crate) forced: Vec<i32>,
    pub(crate) open: bool,
}

impl PartyScreen {
    /// The exit script (lowercase; empty when the call named none).
    #[must_use]
    pub fn exit_script(&self) -> &str {
        &self.exit_script
    }

    /// The forced NPC ids.
    #[must_use]
    pub fn forced(&self) -> &[i32] {
        &self.forced
    }

    /// Whether the screen is open (otherwise it waits for the world
    /// context).
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.open
    }
}

/// A stable snake-case name of a refusal (counters, CLI).
#[must_use]
pub const fn choice_refusal_name(r: PartyChoiceRefusal) -> &'static str {
    match r {
        PartyChoiceRefusal::UnknownNpc => "unknown_npc",
        PartyChoiceRefusal::NotSelectable => "not_selectable",
        PartyChoiceRefusal::Duplicate => "duplicate",
        PartyChoiceRefusal::TooMany => "too_many",
        PartyChoiceRefusal::ForcedMissing => "forced_missing",
        PartyChoiceRefusal::ForcedCannotCancel => "forced_cannot_cancel",
        // Non-exhaustive: a refusal this code does not know.
        #[allow(unreachable_patterns)]
        _ => "other",
    }
}

/// Whether `body` is a command of the screen.
pub(crate) fn is_screen_command(body: &CoreCommand) -> bool {
    matches!(
        body,
        CoreCommand::ChooseParty { .. } | CoreCommand::CancelPartySelection
    )
}

impl World {
    /// The screen a script asked for, open or waiting.
    #[must_use]
    pub fn party_screen(&self) -> Option<&PartyScreen> {
        self.party.screen.as_ref()
    }

    /// Whether the screen is open now.
    #[must_use]
    pub fn party_screen_open(&self) -> bool {
        self.party.screen.as_ref().is_some_and(|s| s.open)
    }

    /// `ShowPartySelectionGUI`: asks for the screen. A call while a screen
    /// is open is refused (`false`); one while a request waits replaces it.
    pub(crate) fn party_request_screen(
        &mut self,
        exit_script: &str,
        force1: i32,
        force2: i32,
    ) -> bool {
        if self.party_screen_open() {
            self.party.stats.screens_busy += 1;
            return false;
        }
        let mut forced: Vec<i32> = Vec::new();
        for f in [force1, force2] {
            if f >= 0 && !forced.contains(&f) {
                forced.push(f);
            }
        }
        self.party.screen = Some(PartyScreen {
            exit_script: exit_script.trim().to_ascii_lowercase(),
            forced,
            open: false,
        });
        self.party.stats.screens_requested += 1;
        true
    }

    /// The screen part of the party phase: the exit script of a screen that
    /// closed runs, then a waiting request opens when the context is the
    /// world.
    pub(crate) fn party_screen_phase(&mut self) {
        self.apply_pending_switch();
        self.run_exit_script();
        self.open_requested_screen();
    }

    fn open_requested_screen(&mut self) {
        let Some(screen) = self.party.screen.as_ref() else {
            return;
        };
        if screen.open || !matches!(self.control.context(), PlayContext::World) {
            return;
        }
        // A forced NPC the table does not have cannot be picked: it is
        // dropped (counted) rather than leave a screen nobody can confirm.
        let asked = screen.forced.len();
        let forced: Vec<i32> = screen
            .forced
            .iter()
            .copied()
            .filter(|n| self.party.slots.contains_key(n))
            .collect();
        self.party.stats.forced_dropped += (asked - forced.len()) as u64;
        let exit_script = screen.exit_script.clone();
        if let Some(s) = self.party.screen.as_mut() {
            s.open = true;
            s.forced.clone_from(&forced);
        }
        self.control.open_screen(PlayContext::PartySelection);
        if let Some(leader) = self.control.leader() {
            self.stop_steer(leader, SteerStopReason::PartyScreen);
        }
        self.party.stats.screens_opened += 1;
        let tick = self.tick;
        self.out.push(CoreEvent::PartySelectionOpened {
            tick,
            exit_script,
            forced,
        });
    }

    fn run_exit_script(&mut self) {
        let Some(name) = self.party.exit_pending.take() else {
            return;
        };
        let program = self
            .script
            .as_deref()
            .and_then(|s| s.engine.program(&name).cloned());
        let Some(program) = program else {
            bump(&mut self.party.stats.exit_scripts_missing, &name);
            return;
        };
        self.party.stats.exit_scripts_run += 1;
        let _ = self.run_program(
            &program,
            None,
            ScriptObject::Module,
            ScriptSource::PartySelection,
            EventData::default(),
        );
    }

    /// The open screen as a frontend shows it (`Query::PartySelection`).
    #[must_use]
    pub fn party_selection_view(&self) -> Option<PartySelectionView> {
        let screen = self.party.screen.as_ref().filter(|s| s.open)?;
        let slots = self
            .party
            .slots
            .iter()
            .map(|(npc, slot)| {
                let entity = slot.entity.filter(|e| self.entities.contains_key(e));
                let forced = screen.forced.contains(npc);
                PartySlotView {
                    npc: *npc,
                    template: slot.template.clone(),
                    selectable: slot.selectable,
                    forced,
                    chosen: forced || entity.is_some_and(|e| self.control.in_party(e)),
                    entity,
                    stance: self.slot_stance(*npc),
                }
            })
            .collect();
        Some(PartySelectionView {
            exit_script: screen.exit_script.clone(),
            forced: screen.forced.clone(),
            max_picks: u32::try_from(MAX_PICKS).unwrap_or(2),
            slots,
        })
    }

    /// The automatic policy for headless runs and the bot: exactly the
    /// forced NPCs, in the order the call gave them. `None` when no screen
    /// is open.
    #[must_use]
    pub fn auto_party_choice(&self) -> Option<Vec<i32>> {
        self.party
            .screen
            .as_ref()
            .filter(|s| s.open)
            .map(|s| s.forced.clone())
    }

    /// Runs `ChooseParty` or `CancelPartySelection` (validated and applied
    /// at once, like the level-up command).
    pub(crate) fn run_screen_command(&mut self, body: &CoreCommand) -> Result<(), RejectReason> {
        let result = self.screen_command(body);
        let key = match result {
            Ok(()) => "accepted".to_owned(),
            Err(r) => format!("rejected:{}", crate::control::reject_name(r)),
        };
        bump(&mut self.party.stats.screen_commands, &key);
        result
    }

    fn screen_command(&mut self, body: &CoreCommand) -> Result<(), RejectReason> {
        let Some(screen) = self.party.screen.as_ref().filter(|s| s.open) else {
            return Err(RejectReason::NoPartySelection);
        };
        let forced = screen.forced.clone();
        match body {
            CoreCommand::ChooseParty { members } => {
                self.validate_choice(&forced, members)
                    .map_err(RejectReason::CannotChooseParty)?;
                self.apply_choice(members);
                self.close_screen(PartySelectionEnd::Confirmed);
                Ok(())
            }
            CoreCommand::CancelPartySelection => {
                if !forced.is_empty() {
                    return Err(RejectReason::CannotChooseParty(
                        PartyChoiceRefusal::ForcedCannotCancel,
                    ));
                }
                self.close_screen(PartySelectionEnd::Cancelled);
                Ok(())
            }
            _ => Err(RejectReason::UnsupportedCommand),
        }
    }

    fn validate_choice(&self, forced: &[i32], members: &[i32]) -> Result<(), PartyChoiceRefusal> {
        let mut seen: Vec<i32> = Vec::new();
        for npc in members {
            let Some(slot) = self.party.slots.get(npc) else {
                return Err(PartyChoiceRefusal::UnknownNpc);
            };
            if !slot.selectable && !forced.contains(npc) {
                return Err(PartyChoiceRefusal::NotSelectable);
            }
            if seen.contains(npc) {
                return Err(PartyChoiceRefusal::Duplicate);
            }
            seen.push(*npc);
        }
        if members.len() > MAX_PICKS {
            return Err(PartyChoiceRefusal::TooMany);
        }
        if !forced.iter().all(|f| members.contains(f)) {
            return Err(PartyChoiceRefusal::ForcedMissing);
        }
        Ok(())
    }

    /// Steps 1 and 2 of the module docs.
    fn apply_choice(&mut self, members: &[i32]) {
        let player = self.player();
        // 1. The members left out go.
        let current: Vec<(Option<i32>, EntityId)> = self
            .control
            .party()
            .iter()
            .copied()
            .filter(|e| Some(*e) != player)
            .map(|e| (self.party.npc_of(e), e))
            .collect();
        for (npc, entity) in current {
            if npc.is_none_or(|n| !members.contains(&n)) {
                self.party.stats.screen_removed += 1;
                if let Some(n) = npc {
                    self.bench_member(n, entity);
                }
                self.destroy_entity(entity);
            }
        }
        // 2. The list joins in order.
        for npc in members {
            let Some(slot) = self.party.slots.get(npc) else {
                continue;
            };
            let existing = slot.entity.filter(|e| self.entities.contains_key(e));
            let entity = match existing {
                Some(e) => e,
                None => match self.spawn_for_slot(*npc) {
                    Some(e) => e,
                    None => continue,
                },
            };
            if self.control.in_party(entity) {
                self.party.stats.screen_kept += 1;
                continue;
            }
            if self.party_add_member(*npc, entity).is_ok() {
                self.party.stats.screen_joined += 1;
            }
        }
    }

    /// Makes the creature of an NPC with none, at the formation point behind
    /// the leader, and points the slot at it (module docs, step 2).
    fn spawn_for_slot(&mut self, npc: i32) -> Option<EntityId> {
        let leader = self.control.leader()?;
        let (anchor, facing) = self.placement(leader)?;
        let used: Vec<Position> = self
            .control
            .party()
            .iter()
            .filter(|e| **e != leader)
            .filter_map(|e| self.placement(*e).map(|(p, _)| p))
            .collect();
        let at = self.formation_spot(anchor, facing, used.len(), &used, false);
        self.spawn_slot_creature(npc, at, facing)
    }

    /// Closes the screen; on a confirm the exit script runs in this tick's
    /// party phase, on a cancel it is dropped.
    fn close_screen(&mut self, reason: PartySelectionEnd) {
        let exit = self
            .party
            .screen
            .take()
            .map(|s| s.exit_script)
            .unwrap_or_default();
        self.control.close_screen();
        self.renotice_after_scene();
        match reason {
            PartySelectionEnd::Cancelled => self.party.stats.screens_cancelled += 1,
            _ => self.party.stats.screens_confirmed += 1,
        }
        let tick = self.tick;
        self.out
            .push(CoreEvent::PartySelectionClosed { tick, reason });
        if !exit.is_empty() && reason != PartySelectionEnd::Cancelled {
            self.party.exit_pending = Some(exit);
        }
    }
}
