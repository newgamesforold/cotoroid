// SPDX-License-Identifier: GPL-3.0-or-later

//! The galaxy map in the stepper (protocol v25, ADR-0040). Engine-free, like
//! the rest of the stepper; `world/galaxy_map_api.rs` forwards these calls to
//! GDScript. It mirrors the party selection screen (`stepper/party_screen.rs`).
//!
//! * The screen is the core's: [`PlayContext::GalaxyMap`] in the control view
//!   while it is open, its planets from [`Query::GalaxyMap`], and two commands
//!   that end it ([`CoreCommand::ChoosePlanet`],
//!   [`CoreCommand::CancelGalaxyMap`]). The core validates both; nothing here
//!   decides an outcome. A pick runs the content's selection script in the
//!   same tick, which may start a new module (an ordinary module change that
//!   the frontend already follows).
//! * **Holding the clock** is the party screen's rule (`holds_clock` in
//!   `party_screen.rs`): with [`Stepper::set_hold_clock_for_screens`] on, an
//!   open map runs no tick and the queued answer is applied at the current
//!   tick. The flag is off by default, so a headless run never pauses.
//! * [`CoreEvent::GalaxyMapOpened`] counts in [`Stepper::galaxy_map_serial`]
//!   so a panel rebuilds its rows.

use cotoroid_protocol::{
    CommandId, CommandOutcome, CoreCommand, CoreEvent, GalaxyMapView, PlanetView, PlayContext,
    Query, QueryResult, RejectReason,
};

use super::Stepper;

/// What became of a `ChoosePlanet` or `CancelGalaxyMap` command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GalaxyMapOutcome {
    /// No tick has decided it yet.
    Pending,
    /// The core accepted it; the map closed.
    Accepted,
    /// The core refused it.
    Refused(RejectReason),
    /// A later command replaced it.
    Superseded,
}

impl GalaxyMapOutcome {
    /// `pending`, `accepted`, `refused` or `superseded`.
    #[must_use]
    pub fn state(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Accepted => "accepted",
            Self::Refused(_) => "refused",
            Self::Superseded => "superseded",
        }
    }

    /// The core's name of the refusal (`cannot_choose_planet:not_selectable`),
    /// empty unless refused.
    #[must_use]
    pub fn reason(self) -> String {
        match self {
            Self::Refused(r) => super::reject_name(r),
            _ => String::new(),
        }
    }

    /// A sentence for a refusal (empty otherwise). Presentation text only; the
    /// refusal is the core's.
    #[must_use]
    pub fn sentence(self) -> String {
        use cotoroid_protocol::PlanetRefusal as P;
        match self {
            Self::Refused(RejectReason::CannotChoosePlanet(r)) => match r {
                P::UnknownPlanet => "That planet is not on the map.".to_owned(),
                P::NotAvailable => "That planet is not available yet.".to_owned(),
                P::NotSelectable => "You cannot travel to that planet.".to_owned(),
                P::AlreadyThere => "You are already there.".to_owned(),
                _ => format!("Travel refused ({}).", self.reason()),
            },
            Self::Refused(RejectReason::NoGalaxyMap) => "The galaxy map is not open.".to_owned(),
            Self::Refused(_) => format!("Refused ({}).", self.reason()),
            _ => String::new(),
        }
    }
}

/// The name to list a planet by: the talk-table text, else the table's label,
/// else `Planet <row>`.
#[must_use]
pub fn planet_display_name(planet: &PlanetView) -> String {
    match planet.planet.name.as_deref() {
        Some(name) if !name.is_empty() => name.to_owned(),
        _ if !planet.planet.label.is_empty() => planet.planet.label.clone(),
        _ => format!("Planet {}", planet.planet.row),
    }
}

impl Stepper {
    /// Whether the latest snapshot says the galaxy map is open.
    #[must_use]
    pub fn galaxy_map_open(&self) -> bool {
        matches!(self.current.control.context, PlayContext::GalaxyMap)
    }

    /// Counts maps opened so far; a panel that sees it change rebuilds its rows.
    #[must_use]
    pub fn galaxy_map_serial(&self) -> u64 {
        self.screen.galaxy_serial
    }

    /// The open map, from the core's pure [`Query::GalaxyMap`].
    #[must_use]
    pub fn galaxy_map_view(&self) -> Option<GalaxyMapView> {
        self.world
            .query(&[Query::GalaxyMap])
            .into_iter()
            .find_map(|r| match r {
                QueryResult::GalaxyMap(view) => view,
                _ => None,
            })
    }

    /// Queues `ChoosePlanet`. The core validates it (an open map, a row that
    /// is available and selectable, not the planet the map opened on).
    pub fn choose_planet(&mut self, planet: i32) -> CommandId {
        self.queue(CoreCommand::ChoosePlanet { planet })
    }

    /// Queues `CancelGalaxyMap`.
    pub fn cancel_galaxy_map(&mut self) -> CommandId {
        self.queue(CoreCommand::CancelGalaxyMap)
    }

    /// Schedules `ChoosePlanet` at core tick `tick` (verification scripts;
    /// same meaning as `--galaxy-pick TICK:PLANET` of the CLI). Ids continue
    /// in call order.
    pub fn schedule_choose_planet(&mut self, tick: u64, planet: i32) -> CommandId {
        self.schedule_command(tick, CoreCommand::ChoosePlanet { planet })
    }

    /// Schedules `CancelGalaxyMap` at core tick `tick` (verification scripts).
    pub fn schedule_cancel_galaxy_map(&mut self, tick: u64) -> CommandId {
        self.schedule_command(tick, CoreCommand::CancelGalaxyMap)
    }

    /// The result of the galaxy-map command `id`.
    #[must_use]
    pub fn galaxy_map_outcome(&self, id: CommandId) -> GalaxyMapOutcome {
        match self.result(id) {
            None => GalaxyMapOutcome::Pending,
            Some((_, CommandOutcome::Accepted { .. })) => GalaxyMapOutcome::Accepted,
            Some((_, CommandOutcome::Rejected(r))) => GalaxyMapOutcome::Refused(r),
            Some((_, _)) => GalaxyMapOutcome::Superseded,
        }
    }

    /// Reads the map events of a tick: an opening counts.
    pub(super) fn note_galaxy_map_events(&mut self, events: &[CoreEvent]) {
        for event in events {
            if matches!(event, CoreEvent::GalaxyMapOpened { .. }) {
                self.screen.galaxy_serial += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use cotoroid_protocol::{GalaxyMapEnd, PlanetRefusal, RowText, Tick};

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

    /// A stepper whose latest snapshot says the map is open. The synthetic
    /// world has no map (only a script opens one), so the core refuses the
    /// map commands; that is what these tests look at. The real map is in
    /// `tests/galaxy_map_adapters.rs`.
    fn map_stepper(hold: bool) -> Stepper {
        let mut s = module_stepper();
        s.set_hold_clock_for_screens(hold);
        s.current.control.context = PlayContext::GalaxyMap;
        s
    }

    fn planet(row: i32, label: &str, name: Option<&str>) -> PlanetView {
        PlanetView {
            planet: RowText {
                row,
                label: label.to_owned(),
                name_ref: None,
                name: name.map(str::to_owned),
            },
            description_ref: None,
            description: None,
            gui_tag: String::new(),
            available: true,
            selectable: true,
        }
    }

    #[test]
    fn the_hold_needs_the_flag_and_the_map() {
        assert!(!holds_clock(false, &PlayContext::GalaxyMap, false));
        assert!(holds_clock(true, &PlayContext::GalaxyMap, false));
        assert!(!holds_clock(true, &PlayContext::World, false));
    }

    #[test]
    fn the_map_is_closed_by_default() {
        let s = module_stepper();
        assert!(!s.galaxy_map_open());
        assert_eq!(s.galaxy_map_serial(), 0);
        assert_eq!(s.galaxy_map_view(), None);
    }

    #[test]
    fn the_map_refusals_have_readable_names() {
        use super::super::reject_name;
        assert_eq!(reject_name(RejectReason::NoGalaxyMap), "no_galaxy_map");
        for (r, name) in [
            (PlanetRefusal::UnknownPlanet, "unknown_planet"),
            (PlanetRefusal::NotAvailable, "not_available"),
            (PlanetRefusal::NotSelectable, "not_selectable"),
            (PlanetRefusal::AlreadyThere, "already_there"),
        ] {
            assert_eq!(
                reject_name(RejectReason::CannotChoosePlanet(r)),
                format!("cannot_choose_planet:{name}")
            );
        }
    }

    #[test]
    fn an_opening_is_counted_and_a_closing_is_not() {
        let mut s = module_stepper();
        s.note_galaxy_map_events(&[CoreEvent::GalaxyMapClosed {
            tick: Tick(1),
            reason: GalaxyMapEnd::Cancelled,
        }]);
        assert_eq!(s.galaxy_map_serial(), 0);
        s.note_galaxy_map_events(&[CoreEvent::GalaxyMapOpened {
            tick: Tick(1),
            selected: 0,
        }]);
        assert_eq!(s.galaxy_map_serial(), 1);
        // The party screen's counter is its own.
        assert_eq!(s.party_screen_serial(), 0);
    }

    #[test]
    fn a_held_map_runs_no_tick_and_applies_the_answer_at_the_current_tick() {
        let mut s = map_stepper(true);
        assert!(s.galaxy_map_open() && s.clock_is_held());
        let before = s.tick();
        let batch = s.advance(DT * 5.0);
        assert_eq!((batch.ticks, batch.events.len()), (0, 0));
        assert_eq!(s.tick(), before, "no time passes while the map is open");

        let id = s.choose_planet(1);
        assert_eq!(s.galaxy_map_outcome(id), GalaxyMapOutcome::Pending);
        let batch = s.advance(DT);
        assert_eq!(batch.ticks, 0);
        assert_eq!(s.tick(), before, "the answer is applied, not stepped");
        assert!(s.pending_commands().is_empty());
        // The core decided (no real map is open in this world).
        assert_eq!(
            s.result(id),
            Some((before, CommandOutcome::Rejected(RejectReason::NoGalaxyMap)))
        );
        let outcome = s.galaxy_map_outcome(id);
        assert_eq!(outcome.state(), "refused");
        assert_eq!(outcome.reason(), "no_galaxy_map");
        assert!(!outcome.sentence().is_empty());
        // Logged under the tick whose step would have received it.
        assert_eq!(s.command_log().len(), 1);
        assert_eq!(s.command_log()[0].0, Tick(before.0 + 1));
    }

    #[test]
    fn a_held_map_keeps_scheduled_commands_for_their_tick() {
        let mut s = map_stepper(true);
        let pick = s.schedule_choose_planet(1, 1);
        let cancel = s.schedule_cancel_galaxy_map(2);
        s.advance(DT * 3.0);
        assert_eq!(s.galaxy_map_outcome(pick), GalaxyMapOutcome::Pending);
        assert_eq!(s.galaxy_map_outcome(cancel), GalaxyMapOutcome::Pending);
        assert_eq!(s.tick(), Tick(0));
    }

    #[test]
    fn without_the_flag_the_clock_runs_with_the_map_open() {
        let mut s = map_stepper(false);
        assert!(s.galaxy_map_open() && !s.clock_is_held());
        let id = s.cancel_galaxy_map();
        let batch = s.advance(DT);
        assert_eq!(batch.ticks, 1);
        assert_eq!(s.tick(), Tick(1));
        assert_eq!(
            s.galaxy_map_outcome(id),
            GalaxyMapOutcome::Refused(RejectReason::NoGalaxyMap)
        );
    }

    #[test]
    fn the_map_commands_are_queued_and_scheduled_in_call_order() {
        let mut s = module_stepper();
        let a = s.choose_planet(3);
        let b = s.cancel_galaxy_map();
        let c = s.schedule_choose_planet(9, 2);
        let d = s.schedule_cancel_galaxy_map(12);
        assert_eq!((a.0, b.0, c.0, d.0), (1, 2, 3, 4));
        assert_eq!(
            s.queued_commands()
                .iter()
                .map(|c| c.body.clone())
                .collect::<Vec<_>>(),
            vec![
                CoreCommand::ChoosePlanet { planet: 3 },
                CoreCommand::CancelGalaxyMap
            ]
        );
    }

    #[test]
    fn outcomes_have_states_reasons_and_sentences() {
        assert_eq!(GalaxyMapOutcome::Pending.state(), "pending");
        assert_eq!(GalaxyMapOutcome::Accepted.state(), "accepted");
        assert_eq!(GalaxyMapOutcome::Superseded.state(), "superseded");
        assert_eq!(GalaxyMapOutcome::Accepted.reason(), "");
        assert_eq!(GalaxyMapOutcome::Accepted.sentence(), "");
        for r in [
            PlanetRefusal::UnknownPlanet,
            PlanetRefusal::NotAvailable,
            PlanetRefusal::NotSelectable,
            PlanetRefusal::AlreadyThere,
        ] {
            let o = GalaxyMapOutcome::Refused(RejectReason::CannotChoosePlanet(r));
            assert_eq!(o.state(), "refused");
            assert!(o.reason().starts_with("cannot_choose_planet:"));
            assert!(!o.sentence().is_empty());
        }
        let other = GalaxyMapOutcome::Refused(RejectReason::WrongContext);
        assert_eq!(other.reason(), "wrong_context");
        assert!(other.sentence().contains("wrong_context"));
    }

    #[test]
    fn a_planet_is_listed_by_its_name_then_its_label_then_its_row() {
        assert_eq!(
            planet_display_name(&planet(2, "Alpha", Some("Name"))),
            "Name"
        );
        assert_eq!(planet_display_name(&planet(2, "Alpha", None)), "Alpha");
        assert_eq!(planet_display_name(&planet(2, "Alpha", Some(""))), "Alpha");
        assert_eq!(planet_display_name(&planet(2, "", None)), "Planet 2");
    }
}
