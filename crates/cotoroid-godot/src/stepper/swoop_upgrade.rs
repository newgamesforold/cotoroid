// SPDX-License-Identifier: GPL-3.0-or-later

//! The swoop upgrade screen in the stepper (protocol v46, ADR-0066). Engine-free, like the rest of the stepper;
//! `world/swoop_upgrade_api.rs` forwards these calls to GDScript.
//!
//! * The screen is the core's: [`PlayContext::SwoopUpgradeScreen`] while it
//!   is open (a script's `ShowSwoopUpgradeScreen`), its slots and listed parts
//!   from [`Query::SwoopUpgradeScreen`], two commands
//!   ([`CoreCommand::EquipSwoopPart`], [`CoreCommand::CloseSwoopUpgradeScreen`]).
//!   The core validates every command and decides every fit.
//! * **Holding the clock** is the party screen's rule (`holds_clock` in
//!   `party_screen.rs`): an open screen runs no tick when the hold flag is on.
//! * The panel's one-line message names the last refusal (from the command's
//!   result). [`Stepper::swoop_change_serial`] counts everything that can
//!   change what the panel shows.

use cotoroid_protocol::{
    CommandId, CommandOutcome, CoreCommand, CoreEvent, PlayContext, Query, QueryResult,
    SwoopUpgradeScreenView,
};

use super::{Stepper, reject_name};

/// The swoop upgrade screen state of a stepper.
#[derive(Debug, Default)]
pub(super) struct SwoopUi {
    /// Screens opened so far.
    openings: u64,
    /// Counts everything that can change what the panel shows.
    changes: u64,
    /// Commands the panel sent that have no result yet, with their kind.
    waiting: Vec<(CommandId, &'static str)>,
    /// The panel's one-line message.
    message: String,
}

impl SwoopUi {
    fn say(&mut self, text: String) {
        self.message = text;
        self.changes += 1;
    }
}

impl Stepper {
    /// Whether the latest snapshot says the swoop upgrade screen is open.
    #[must_use]
    pub fn swoop_screen_open(&self) -> bool {
        matches!(
            self.current.control.context,
            PlayContext::SwoopUpgradeScreen
        )
    }

    /// Counts screens opened so far (0 before the first).
    #[must_use]
    pub fn swoop_screen_serial(&self) -> u64 {
        self.swoop.openings
    }

    /// Counts everything that can change what the panel shows.
    #[must_use]
    pub fn swoop_change_serial(&self) -> u64 {
        self.swoop.changes
    }

    /// The panel's message (a refusal in words; empty otherwise).
    #[must_use]
    pub fn swoop_message(&self) -> &str {
        &self.swoop.message
    }

    /// The open screen, from the core's pure [`Query::SwoopUpgradeScreen`].
    #[must_use]
    pub fn swoop_screen_view(&self) -> Option<SwoopUpgradeScreenView> {
        self.world
            .query(&[Query::SwoopUpgradeScreen])
            .into_iter()
            .find_map(|r| match r {
                QueryResult::SwoopUpgradeScreen(view) => view,
                _ => None,
            })
    }

    /// Queues `EquipSwoopPart`. The core validates it.
    pub fn equip_swoop_part(&mut self, slot: i32, row: i32) -> CommandId {
        let id = self.queue(CoreCommand::EquipSwoopPart { slot, row });
        self.swoop.waiting.push((id, "equip"));
        id
    }

    /// Queues `CloseSwoopUpgradeScreen`.
    pub fn close_swoop_upgrade_screen(&mut self) -> CommandId {
        let id = self.queue(CoreCommand::CloseSwoopUpgradeScreen);
        self.swoop.waiting.push((id, "close"));
        id
    }

    /// Schedules `EquipSwoopPart` at core tick `tick` (verification scripts).
    pub fn schedule_equip_swoop_part(&mut self, tick: u64, slot: i32, row: i32) -> CommandId {
        self.schedule_command(tick, CoreCommand::EquipSwoopPart { slot, row })
    }

    /// Schedules `CloseSwoopUpgradeScreen` at core tick `tick`.
    pub fn schedule_close_swoop_upgrade_screen(&mut self, tick: u64) -> CommandId {
        self.schedule_command(tick, CoreCommand::CloseSwoopUpgradeScreen)
    }

    /// Reads the swoop screen events of a tick: an opening or closing resets
    /// the message, a refused command becomes the message.
    pub(super) fn note_swoop_events(&mut self, events: &[CoreEvent]) {
        for event in events {
            match event {
                CoreEvent::SwoopUpgradeScreenOpened { .. } => {
                    self.swoop.openings += 1;
                    self.swoop.message.clear();
                    self.swoop.changes += 1;
                }
                CoreEvent::SwoopUpgradeScreenClosed { .. } => {
                    self.swoop.message.clear();
                    self.swoop.changes += 1;
                }
                // An accepted equip changes what the screen lists.
                CoreEvent::CommandResult {
                    id,
                    outcome: CommandOutcome::Accepted { .. },
                    ..
                } if self.swoop.waiting.iter().any(|(w, _)| w == id) => {
                    self.swoop.message.clear();
                    self.swoop.changes += 1;
                }
                CoreEvent::ItemsChanged { .. } => self.swoop.changes += 1,
                _ => {}
            }
        }
        let waiting = std::mem::take(&mut self.swoop.waiting);
        for (id, kind) in waiting {
            match self.results.get(&id).map(|(_, o)| *o) {
                Some(CommandOutcome::Rejected(reason)) => {
                    self.swoop
                        .say(format!("{kind} refused: {}", reject_name(reason)));
                }
                Some(_) => {}
                None => self.swoop.waiting.push((id, kind)),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use cotoroid_protocol::{RejectReason, Tick};

    use super::super::{StepperConfig, party_screen::holds_clock};
    use super::*;

    const DT: f64 = 1.0 / 60.0;

    fn module_stepper() -> Stepper {
        let manager = cotoroid_core::synthetic::manager().unwrap();
        let loaded =
            cotoroid_core::load_module(&manager, cotoroid_core::synthetic::SYNTHETIC_MODULE, 0)
                .unwrap();
        Stepper::with_world(
            loaded.world,
            StepperConfig {
                record: true,
                ..StepperConfig::new(0)
            },
        )
    }

    #[test]
    fn the_hold_needs_the_flag_and_the_screen() {
        assert!(!holds_clock(false, &PlayContext::SwoopUpgradeScreen, false));
        assert!(holds_clock(true, &PlayContext::SwoopUpgradeScreen, false));
    }

    #[test]
    fn the_screen_is_closed_by_default() {
        let s = module_stepper();
        assert!(!s.swoop_screen_open());
        assert_eq!(s.swoop_screen_serial(), 0);
        assert_eq!(s.swoop_screen_view(), None);
    }

    #[test]
    fn events_count_openings_and_the_core_decides_the_commands() {
        let mut s = module_stepper();
        s.note_swoop_events(&[CoreEvent::SwoopUpgradeScreenOpened { tick: Tick(1) }]);
        assert_eq!(s.swoop_screen_serial(), 1);
        let before = s.swoop_change_serial();
        s.note_swoop_events(&[CoreEvent::SwoopUpgradeScreenClosed { tick: Tick(2) }]);
        assert!(s.swoop_change_serial() > before);
        // No screen is open in the synthetic world: the core refuses both.
        s.current.control.context = PlayContext::SwoopUpgradeScreen;
        s.set_hold_clock_for_screens(true);
        let equip = s.equip_swoop_part(1, 3);
        let close = s.close_swoop_upgrade_screen();
        let batch = s.advance(DT);
        assert_eq!(batch.ticks, 0, "a held screen applies, not steps");
        for id in [equip, close] {
            assert!(matches!(
                s.result(id),
                Some((
                    _,
                    CommandOutcome::Rejected(RejectReason::NoSwoopUpgradeScreen)
                ))
            ));
        }
        assert_eq!(s.swoop_message(), "close refused: no_swoop_upgrade_screen");
    }

    #[test]
    fn the_commands_are_queued_in_call_order() {
        let mut s = module_stepper();
        let a = s.equip_swoop_part(2, 5);
        let b = s.close_swoop_upgrade_screen();
        assert_eq!((a.0, b.0), (1, 2));
        assert_eq!(
            s.queued_commands()
                .iter()
                .map(|c| c.body.clone())
                .collect::<Vec<_>>(),
            vec![
                CoreCommand::EquipSwoopPart { slot: 2, row: 5 },
                CoreCommand::CloseSwoopUpgradeScreen,
            ]
        );
    }
}
