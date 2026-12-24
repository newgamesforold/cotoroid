// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! The adapters behind the galaxy map panel (protocol v25, ADR-0040), without
//! a Godot process, on the synthetic module whose load script opens the map
//! (`galaxy_fixture`): the opening counted, the view the panel lists, the
//! clock held while the map is open, every refusal reported with the core's
//! name and applying nothing, a pick and a cancel that close the map, and the
//! recorded commands replaying to the live hash. The core decides every
//! outcome. No game content.

// The core's synthetic script module and statement compiler (test-only,
// hand-built; no game content).
// The synthetic module shared with the headless Godot smoke (`godot_smoke.rs`).
use crate::galaxy_fixture;

use cotoroid_core::World;
use cotoroid_core::script::ScriptMode;
use cotoroid_godot::stepper::{
    GalaxyMapOutcome, Stepper, StepperConfig, planet_display_name, replay_command_log,
};
use cotoroid_protocol::{CoreEvent, GalaxyMapEnd, PlanetRefusal, RejectReason, Tick};

const DT: f64 = 1.0 / 60.0;

fn world() -> World {
    galaxy_fixture::module().load(ScriptMode::Strict).world
}

fn config() -> StepperConfig {
    StepperConfig {
        record: true,
        ..StepperConfig::new(0)
    }
}

/// A stepper on the world with the map open (a few ticks in, the load events
/// fired); `hold` turns the clock hold on.
fn open_stepper(hold: bool) -> Stepper {
    let mut s = Stepper::with_world(world(), config());
    s.set_hold_clock_for_screens(hold);
    for _ in 0..4 {
        s.advance(DT);
    }
    s
}

fn refusal(r: PlanetRefusal) -> GalaxyMapOutcome {
    GalaxyMapOutcome::Refused(RejectReason::CannotChoosePlanet(r))
}

#[test]
fn the_load_script_opens_the_map_and_the_opening_is_counted() {
    let s = open_stepper(false);
    assert!(s.galaxy_map_open());
    assert_eq!(s.galaxy_map_serial(), 1);
    assert!(!s.party_screen_open());
}

#[test]
fn the_view_lists_every_row_with_its_flags() {
    let s = open_stepper(false);
    let view = s.galaxy_map_view().expect("an open map");
    assert_eq!(view.here, galaxy_fixture::HERE);
    assert_eq!(view.planets.len(), galaxy_fixture::ROWS.len());
    for (i, p) in view.planets.iter().enumerate() {
        let row = i32::try_from(i).unwrap();
        assert_eq!(p.planet.row, row);
        assert_eq!(p.planet.label, galaxy_fixture::ROWS[i].0);
        assert_eq!(
            p.available,
            galaxy_fixture::AVAILABLE.contains(&row),
            "row {row}"
        );
        assert_eq!(
            p.selectable,
            galaxy_fixture::SELECTABLE.contains(&row),
            "row {row}"
        );
        // No talk table text here: the panel lists the label.
        assert_eq!(planet_display_name(p), galaxy_fixture::ROWS[i].0);
    }
}

#[test]
fn an_open_map_holds_the_clock_and_a_pick_is_applied_at_the_current_tick() {
    let mut s = open_stepper(true);
    assert!(s.clock_is_held());
    let before = s.tick();
    let batch = s.advance(DT * 10.0);
    assert_eq!(batch.ticks, 0);
    assert_eq!(s.tick(), before);

    let id = s.choose_planet(1);
    let batch = s.advance(DT);
    assert_eq!((batch.ticks, s.tick()), (0, before), "applied, not stepped");
    assert_eq!(s.galaxy_map_outcome(id), GalaxyMapOutcome::Accepted);
    assert!(!s.galaxy_map_open());
    assert!(batch.events.iter().any(|e| matches!(
        e,
        CoreEvent::GalaxyMapClosed {
            reason: GalaxyMapEnd::Chosen { planet: 1 },
            ..
        }
    )));
    assert_eq!(s.galaxy_map_view(), None);
    // The clock runs again.
    assert!(!s.clock_is_held());
    assert!(s.advance(DT * 3.0).ticks > 0);
}

#[test]
fn every_refusal_has_the_cores_name_and_leaves_the_map_open() {
    let mut s = open_stepper(true);
    let cases = [
        (2, PlanetRefusal::NotAvailable),
        (3, PlanetRefusal::NotSelectable),
        (galaxy_fixture::HERE, PlanetRefusal::AlreadyThere),
        (77, PlanetRefusal::UnknownPlanet),
        (-1, PlanetRefusal::UnknownPlanet),
    ];
    for (planet, why) in cases {
        let id = s.choose_planet(planet);
        s.advance(DT);
        let outcome = s.galaxy_map_outcome(id);
        assert_eq!(outcome, refusal(why), "planet {planet}");
        assert_eq!(outcome.state(), "refused");
        assert!(outcome.reason().starts_with("cannot_choose_planet:"));
        assert!(!outcome.sentence().is_empty());
        assert!(s.galaxy_map_open(), "a refusal leaves the map open");
    }
    assert_eq!(s.galaxy_map_serial(), 1);
}

#[test]
fn a_cancel_closes_the_map_and_a_second_one_is_refused() {
    let mut s = open_stepper(true);
    let id = s.cancel_galaxy_map();
    let batch = s.advance(DT);
    assert_eq!(s.galaxy_map_outcome(id), GalaxyMapOutcome::Accepted);
    assert!(!s.galaxy_map_open());
    assert!(batch.events.iter().any(|e| matches!(
        e,
        CoreEvent::GalaxyMapClosed {
            reason: GalaxyMapEnd::Cancelled,
            ..
        }
    )));
    let again = s.cancel_galaxy_map();
    let pick = s.choose_planet(1);
    s.advance(DT);
    assert_eq!(
        s.galaxy_map_outcome(again),
        GalaxyMapOutcome::Refused(RejectReason::NoGalaxyMap)
    );
    assert_eq!(
        s.galaxy_map_outcome(pick),
        GalaxyMapOutcome::Refused(RejectReason::NoGalaxyMap)
    );
}

#[test]
fn scheduled_commands_run_at_their_tick_and_the_log_replays_to_the_live_hash() {
    // Not held (a headless run): a refused pick, then a valid one.
    let mut s = Stepper::with_world(world(), config());
    let bad = s.schedule_choose_planet(10, 3);
    let good = s.schedule_choose_planet(20, 1);
    for _ in 0..40 {
        s.advance(DT);
    }
    assert_eq!(
        s.galaxy_map_outcome(bad),
        refusal(PlanetRefusal::NotSelectable)
    );
    assert_eq!(s.galaxy_map_outcome(good), GalaxyMapOutcome::Accepted);
    assert!(!s.galaxy_map_open());
    let hash = s.determinism_hash().unwrap().expect("recorded");
    let log = s.command_log().to_vec();
    assert_eq!(replay_command_log(world(), &log, s.tick().0).unwrap(), hash);
    assert!(s.tick() >= Tick(30));
}
