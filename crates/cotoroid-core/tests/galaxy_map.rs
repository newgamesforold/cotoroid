// SPDX-License-Identifier: GPL-3.0-or-later

//! The galaxy map (ADR-0040, `specs/travel.md`) on the synthetic module: the
//! seven routines, the screen that `ShowGalaxyMap` opens, the view, the
//! commands and their refusals, the selection script running with the leader
//! as owner, the chain into a second module and the clock-holding `apply`. Tests that pin a
//! provisional choice say so in their doc comment. Nothing here comes from game content.

use crate::dialogue_common;
use crate::party_common;
use crate::scripts_common;
use crate::transition_common;

use cotoroid_core::{World, determinism_hash};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::{
    CommandOutcome, CoreCommand, CoreEvent, GalaxyMapEnd, PlanetRefusal, PlayContext, Query,
    QueryResult, RejectReason, ScriptSource,
};

use party_common::{cmd, load, load_and_run, nullary, outcome, pa, record, run};
use scripts_common::{E, St, TestModule, act, call, d, s};

/// The rows of the synthetic planet table: label, name, description, guitag.
const ROWS: [(&str, &str, &str, &str); 4] = [
    ("Home", "100", "200", "LBL_Home"),
    ("Alpha", "101", "201", "LBL_Alpha"),
    ("Hidden", "****", "****", "****"),
    ("Beta", "103", "203", "LBL_Beta"),
];

fn planetary() -> Vec<u8> {
    let mut t = TwoDa::new(
        ["label", "name", "description", "icon", "model", "guitag"]
            .map(String::from)
            .to_vec(),
    );
    for (label, name, description, tag) in ROWS {
        let cell = |v: &str| (v != "****").then(|| v.to_owned());
        t.push_row(vec![
            Some(label.to_owned()),
            cell(name),
            cell(description),
            None,
            None,
            cell(tag),
        ]);
    }
    t.to_binary().expect("2da")
}

/// What the selection script records: the selected planet (slot 10), whether
/// `OBJECT_SELF` is the player (11).
fn selection_script() -> Vec<St> {
    vec![
        record(10, nullary("GetSelectedPlanet")),
        record(11, call("GetIsPC", vec![E::SelfObj])),
    ]
}

/// The synthetic module with the planet table and the selection script.
fn base() -> TestModule {
    let mut m = party_common::module();
    m.file("planetary.2da", planetary());
    m.script(cotoroid_core::galaxy::SELECTION_SCRIPT, selection_script());
    m
}

fn int(v: i32) -> E {
    E::I(v)
}

/// Rows 0, 1 and 3 available; 0 and 1 selectable; then the map, opened on
/// `here`. Slots 1 to 6 record what the getters answered on the way.
fn setup(here: i32) -> Vec<St> {
    vec![
        record(6, nullary("GetSelectedPlanet")),
        d("SetPlanetAvailable", vec![int(0), int(1)]),
        d("SetPlanetAvailable", vec![int(1), int(1)]),
        d("SetPlanetAvailable", vec![int(2), int(1)]),
        d("SetPlanetAvailable", vec![int(2), int(0)]),
        d("SetPlanetAvailable", vec![int(3), int(1)]),
        d("SetPlanetAvailable", vec![int(77), int(1)]),
        d("SetPlanetSelectable", vec![int(0), int(1)]),
        d("SetPlanetSelectable", vec![int(1), int(1)]),
        d("SetPlanetSelectable", vec![int(3), int(1)]),
        d("SetPlanetSelectable", vec![int(3), int(0)]),
        record(1, call("GetPlanetAvailable", vec![int(2)])),
        record(2, call("GetPlanetAvailable", vec![int(1)])),
        record(3, call("GetPlanetSelectable", vec![int(3)])),
        record(4, call("GetPlanetAvailable", vec![int(99)])),
        record(5, call("GetIsLiveContentAvailable", vec![int(1)])),
        d("ShowGalaxyMap", vec![int(here)]),
    ]
}

/// A world whose map is open on `here`.
fn with_map(here: i32) -> World {
    let mut m = base();
    load_and_run(&mut m, setup(here))
}

fn choose(planet: i32) -> CoreCommand {
    CoreCommand::ChoosePlanet { planet }
}

fn refused(events: &[CoreEvent], id: u64) -> Option<RejectReason> {
    match outcome(events, id) {
        Some(CommandOutcome::Rejected(r)) => Some(r),
        _ => None,
    }
}

fn accepted(events: &[CoreEvent], id: u64) -> bool {
    matches!(outcome(events, id), Some(CommandOutcome::Accepted { .. }))
}

fn view(w: &World) -> Option<cotoroid_protocol::GalaxyMapView> {
    match w.query(&[Query::GalaxyMap]).remove(0) {
        QueryResult::GalaxyMap(v) => v,
        other => panic!("not a galaxy map answer: {other:?}"),
    }
}

// ---- the routines ----------------------------------------------------------------

#[test]
fn the_getters_and_setters_keep_the_flags_and_ignore_numbers_that_are_not_rows() {
    let w = with_map(0);
    // Before the first call the selected planet is -1.
    assert_eq!(pa(&w, 6), Some(-1));
    // Row 2 was set and cleared; row 1 stays; row 3 was made selectable and
    // locked again; 99 is not a row of the four-row table.
    assert_eq!(pa(&w, 1), Some(0));
    assert_eq!(pa(&w, 2), Some(1));
    assert_eq!(pa(&w, 3), Some(0));
    assert_eq!(pa(&w, 4), Some(0));
    // No live content is offered.
    assert_eq!(pa(&w, 5), Some(0));
    let g = w.galaxy();
    assert_eq!(g.available_mask(), 0b1011);
    assert_eq!(g.selectable_mask(), 0b0011);
    assert_eq!(g.selected(), 0, "ShowGalaxyMap selects the planet it names");
    let stats = g.stats();
    assert_eq!(stats.bad_planet.get("SetPlanetAvailable"), Some(&1));
    assert_eq!(stats.bad_planet.get("GetPlanetAvailable"), Some(&1));
    assert_eq!(stats.live_content_asked, 1);
}

// ---- the screen opens --------------------------------------------------------------

#[test]
fn the_call_opens_a_modal_screen_and_the_world_keeps_running() {
    let mut m = base();
    m.on_module_load("pa_load");
    m.script("pa_load", setup(1));
    let mut w = load(&m);
    let events = run(&mut w, 2);
    // The request is made in tick 1's scripts and the screen opens in the
    // galaxy phase of tick 2.
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::GalaxyMapOpened { tick, selected } if tick.0 == 2 && *selected == 1
    )));
    assert!(w.galaxy_map_open());
    assert_eq!(w.control().context(), PlayContext::GalaxyMap);
    assert!(w.control().screen_open());
    // The core does not freeze the world; a frontend holds the clock.
    let before = w.tick();
    run(&mut w, 3);
    assert_eq!(w.tick().0, before.0 + 3);

    let v = view(&w).expect("an open map has a view");
    assert_eq!((v.here, v.selected), (1, 1));
    assert_eq!(v.planets.len(), ROWS.len());
    let flags: Vec<(bool, bool)> = v
        .planets
        .iter()
        .map(|p| (p.available, p.selectable))
        .collect();
    assert_eq!(
        flags,
        vec![(true, true), (true, true), (false, false), (true, false)]
    );
    assert_eq!(v.planets[1].planet.row, 1);
    assert_eq!(v.planets[1].planet.label, "Alpha");
    assert_eq!(v.planets[1].planet.name_ref, Some(101));
    assert_eq!(v.planets[1].planet.name, None, "no talk table attached");
    assert_eq!(v.planets[1].description_ref, Some(201));
    assert_eq!(v.planets[1].gui_tag, "lbl_alpha");
    assert_eq!(
        v.planets[2].planet.name_ref, None,
        "a blank cell is no reference"
    );
    assert_eq!(v.planets[2].gui_tag, "");
}

#[test]
fn the_view_is_pure_and_empty_when_no_map_is_open() {
    let mut w = with_map(0);
    let before = determinism_hash(&[], &w.snapshot()).expect("hash");
    let galaxy = w.galaxy().clone();
    for _ in 0..3 {
        assert!(view(&w).is_some());
    }
    assert_eq!(determinism_hash(&[], &w.snapshot()).expect("hash"), before);
    assert_eq!(w.galaxy().selected(), galaxy.selected());
    assert_eq!(w.galaxy().available_mask(), galaxy.available_mask());
    // Closed, the view is `None`.
    w.step(&[cmd(1, CoreCommand::CancelGalaxyMap)]);
    assert_eq!(view(&w), None);
}

#[test]
fn the_screen_context_refuses_world_commands() {
    let mut w = with_map(0);
    let events = w
        .step(&[
            cmd(
                1,
                CoreCommand::MoveIntent {
                    entity: party_common::player(),
                    target: cotoroid_protocol::Position::new(2_000, 2_000, 0),
                },
            ),
            cmd(2, CoreCommand::CancelPartySelection),
            cmd(3, CoreCommand::Wait),
        ])
        .0;
    assert_eq!(refused(&events, 1), Some(RejectReason::WrongContext));
    assert_eq!(refused(&events, 2), Some(RejectReason::NoPartySelection));
    assert!(accepted(&events, 3));
}

#[test]
fn a_second_call_while_the_map_is_open_is_refused_and_a_pending_one_is_replaced() {
    let mut m = base();
    let mut body = setup(0);
    // A second call before the map opens replaces the first (it names 1);
    // one that comes while the map is open changes nothing.
    body.push(d("ShowGalaxyMap", vec![int(1)]));
    body.push(d(
        "DelayCommand",
        vec![E::F(1.0), act(vec![d("ShowGalaxyMap", vec![int(3)])])],
    ));
    let mut w = load_and_run(&mut m, body);
    assert!(w.galaxy_map_open());
    run(&mut w, 80);
    let v = view(&w).expect("open");
    assert_eq!((v.here, v.selected), (1, 1));
    assert_eq!(w.galaxy().stats().requested, 2);
    assert_eq!(w.galaxy().stats().busy, 1);
}

#[test]
fn a_request_waits_for_a_conversation_and_opens_when_it_ends() {
    use dialogue_common::{DLG, bytes, start_from_creature, two_step};
    let mut m = base();
    m.file(&format!("{DLG}.dlg"), bytes(&two_step()));
    let mut body = start_from_creature(DLG);
    body.push(d(
        "DelayCommand",
        vec![E::F(0.5), act(vec![d("ShowGalaxyMap", vec![int(0)])])],
    ));
    let mut w = load_and_run(&mut m, body);
    run(&mut w, 30);
    assert!(
        matches!(w.control().context(), PlayContext::Conversation { .. }),
        "the conversation holds the context"
    );
    assert!(!w.galaxy_map_open(), "the request waits");
    assert!(w.galaxy().screen().is_some());
    // End the conversation; the map opens in the next galaxy phase.
    let (events, _) = w.step(&[cmd(
        1,
        CoreCommand::AbortConversation {
            actor: party_common::player(),
        },
    )]);
    assert!(accepted(&events, 1), "{events:?}");
    run(&mut w, 3);
    assert!(w.galaxy_map_open());
    assert_eq!(w.control().context(), PlayContext::GalaxyMap);
}

// ---- choosing --------------------------------------------------------------------

#[test]
fn choosing_with_no_map_is_refused() {
    let mut m = base();
    let mut w = load_and_run(&mut m, vec![]);
    let events = w
        .step(&[cmd(1, choose(1)), cmd(2, CoreCommand::CancelGalaxyMap)])
        .0;
    assert_eq!(refused(&events, 1), Some(RejectReason::NoGalaxyMap));
    assert_eq!(refused(&events, 2), Some(RejectReason::NoGalaxyMap));
}

#[test]
fn every_refusal_leaves_the_map_open_and_the_state_alone() {
    let mut w = with_map(0);
    let cases = [
        (-1, PlanetRefusal::UnknownPlanet),
        (4, PlanetRefusal::UnknownPlanet),
        (99, PlanetRefusal::UnknownPlanet),
        (2, PlanetRefusal::NotAvailable),
        (3, PlanetRefusal::NotSelectable),
        (0, PlanetRefusal::AlreadyThere),
    ];
    for (i, (planet, why)) in cases.into_iter().enumerate() {
        let id = 10 + i as u64;
        let events = w.step(&[cmd(id, choose(planet))]).0;
        assert_eq!(
            refused(&events, id),
            Some(RejectReason::CannotChoosePlanet(why)),
            "planet {planet}"
        );
        assert!(w.galaxy_map_open());
        assert_eq!(w.galaxy().selected(), 0);
        assert_eq!(w.galaxy().stats().scripts_run, 0, "no script ran");
    }
    let counts = &w.galaxy().stats().commands;
    assert_eq!(
        counts.get("rejected:cannot_choose_planet:not_selectable"),
        Some(&1)
    );
}

#[test]
fn a_pick_selects_the_planet_closes_the_map_and_runs_the_script_with_the_leader() {
    let mut w = with_map(0);
    let (events, _) = w.step(&[cmd(1, choose(1))]);
    assert!(accepted(&events, 1), "{events:?}");
    let result = events
        .iter()
        .position(|e| matches!(e, CoreEvent::CommandResult { .. }))
        .expect("result");
    let closed = events
        .iter()
        .position(|e| {
            matches!(
                e,
                CoreEvent::GalaxyMapClosed {
                    reason: GalaxyMapEnd::Chosen { planet: 1 },
                    ..
                }
            )
        })
        .expect("closed");
    let ran = events
        .iter()
        .position(|e| {
            matches!(
                e,
                CoreEvent::ScriptRan {
                    source: ScriptSource::GalaxyMap,
                    ..
                }
            )
        })
        .expect("the selection script ran in the same tick");
    assert!(result < closed && closed < ran, "{events:?}");
    assert!(!w.galaxy_map_open());
    assert_eq!(w.control().context(), PlayContext::World);
    assert_eq!(w.galaxy().selected(), 1);
    // The script saw the new selection, and the leader as OBJECT_SELF.
    assert_eq!(pa(&w, 10), Some(1));
    assert_eq!(pa(&w, 11), Some(1));
    assert_eq!(w.galaxy().stats().scripts_run, 1);
    // A second pick has no map.
    let events = w.step(&[cmd(2, choose(0))]).0;
    assert_eq!(refused(&events, 2), Some(RejectReason::NoGalaxyMap));
}

#[test]
fn cancel_closes_the_map_and_runs_nothing() {
    let mut w = with_map(1);
    let (events, _) = w.step(&[cmd(1, CoreCommand::CancelGalaxyMap)]);
    assert!(accepted(&events, 1));
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::GalaxyMapClosed {
            reason: GalaxyMapEnd::Cancelled,
            ..
        }
    )));
    assert!(!w.galaxy_map_open());
    assert_eq!(w.control().context(), PlayContext::World);
    run(&mut w, 3);
    assert_eq!(w.galaxy().selected(), 1);
    assert_eq!(pa(&w, 10), Some(0), "the slot was never written");
    assert_eq!(w.galaxy().stats().scripts_run, 0);
}

#[test]
fn a_pick_made_while_paused_runs_its_script_on_the_next_step() {
    let mut w = with_map(0);
    let tick = w.tick();
    let (events, _) = w.apply(&[cmd(1, choose(1))]);
    assert!(accepted(&events, 1), "{events:?}");
    assert_eq!(w.tick(), tick, "apply does not advance the clock");
    assert!(!w.galaxy_map_open());
    assert_eq!(pa(&w, 10), Some(0), "the script waits for the clock");
    let events = w.step(&[]).0;
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::ScriptRan {
            source: ScriptSource::GalaxyMap,
            ..
        }
    )));
    assert_eq!(pa(&w, 10), Some(1));
}

#[test]
fn a_pick_without_the_selection_script_is_counted_and_changes_nothing_else() {
    let mut m = party_common::module();
    m.file("planetary.2da", planetary());
    let mut w = load_and_run(&mut m, setup(0));
    let (events, _) = w.step(&[cmd(1, choose(1))]);
    assert!(accepted(&events, 1));
    assert_eq!(w.galaxy().selected(), 1);
    assert_eq!(w.galaxy().stats().scripts_missing, 1);
}

// ---- the chain -------------------------------------------------------------------

#[test]
fn the_selection_script_starts_the_next_module_and_the_map_state_travels() {
    use transition_common::{MOD_B, WP_B_IN, module_a, module_b, world};
    let mut a = module_a();
    let mut b = module_b();
    party_common::catalogue(&mut a);
    party_common::catalogue(&mut b);
    a.file("planetary.2da", planetary());
    b.file("planetary.2da", planetary());
    // The script reads the selection and starts module B when it is planet 1.
    a.script(
        cotoroid_core::galaxy::SELECTION_SCRIPT,
        vec![
            record(10, nullary("GetSelectedPlanet")),
            St::If(
                E::EqI(Box::new(nullary("GetSelectedPlanet")), Box::new(int(1))),
                vec![d("StartNewModule", vec![s(MOD_B), s(WP_B_IN)])],
                vec![],
            ),
        ],
    );
    a.script("pa_load", setup(0)).on_module_load("pa_load");
    let mut w = world(&a, &b);
    run(&mut w, 2);
    assert!(w.galaxy_map_open());

    let (events, _) = w.step(&[cmd(1, choose(1))]);
    assert!(accepted(&events, 1), "{events:?}");
    let moved = transition_common::changes(&events);
    assert_eq!(moved.len(), 1, "{events:?}");
    assert_eq!(w.module_name(), Some(MOD_B));
    // The map state is the run's, not the module's.
    assert_eq!(w.galaxy().selected(), 1);
    assert_eq!(w.galaxy().available_mask(), 0b1011);
    assert_eq!(w.galaxy().selectable_mask(), 0b0011);
    assert!(!w.galaxy_map_open());
    assert_eq!(w.control().context(), PlayContext::World);
    assert!(w.planet_table().is_some_and(|t| t.len() == ROWS.len()));
    assert_eq!(pa(&w, 10), Some(1), "globals travelled too");
}

#[test]
fn names_and_descriptions_resolve_from_the_attached_talk_table() {
    use cotoroid_core::TalkTable;
    use cotoroid_formats::tlk::{Tlk, TlkRecord};
    let mut tlk = Tlk::new(0);
    for i in 0..210 {
        tlk.push(TlkRecord::with_text(&format!("string {i}")).expect("record"));
    }
    let mut w = with_map(0);
    w.attach_talk_table(std::sync::Arc::new(
        TalkTable::parse(tlk.to_bytes().expect("tlk")).expect("table"),
    ));
    let v = view(&w).expect("open");
    assert_eq!(v.planets[1].planet.name.as_deref(), Some("string 101"));
    assert_eq!(v.planets[1].description.as_deref(), Some("string 201"));
    // A row with no reference has no text.
    assert_eq!(v.planets[2].planet.name, None);
    assert_eq!(v.planets[2].description, None);
}

// ---- live content (ADR-0040 amendment 1) -------------------------------------

/// Slots 1..=5 record `GetIsLiveContentAvailable` for packages 1, 2, 6, 7 and 0.
fn live_probe() -> Vec<St> {
    [(1, 1), (2, 2), (3, 6), (4, 7), (5, 0)]
        .into_iter()
        .map(|(slot, pkg)| record(slot, call("GetIsLiveContentAvailable", vec![int(pkg)])))
        .collect()
}

fn live_world(source_modules: &[&str]) -> World {
    let mut m = base();
    m.script("pa_load", live_probe()).on_module_load("pa_load");
    let mut w = load(&m);
    if !source_modules.is_empty() {
        let mut s = cotoroid_core::FilesModuleSource::new(
            Vec::new(),
            cotoroid_core::LoadOptions::default(),
        );
        for name in source_modules {
            s.add(name, m.files());
        }
        w.attach_module_source(std::sync::Arc::new(s));
    }
    run(&mut w, 2);
    w
}

#[test]
fn live_content_is_available_when_the_packages_module_is_installed() {
    let w = live_world(&["liv_m99aa", "liv_m99af", "syn_other"]);
    assert_eq!(pa(&w, 1), Some(1), "package 1 -> liv_m99aa installed");
    assert_eq!(pa(&w, 2), Some(0), "package 2 -> liv_m99ab absent");
    assert_eq!(pa(&w, 3), Some(1), "package 6 -> liv_m99af installed");
    assert_eq!(pa(&w, 4), Some(0), "package 7 is not a package");
    assert_eq!(pa(&w, 5), Some(0), "package 0 is not a package");
    assert_eq!(w.galaxy().stats().live_content_asked, 5);
}

#[test]
fn live_content_is_false_when_the_source_lacks_every_package_module() {
    let w = live_world(&["syn_other"]);
    for slot in 1..=5 {
        assert_eq!(pa(&w, slot), Some(0));
    }
}

#[test]
fn live_content_is_false_without_a_module_source() {
    let w = live_world(&[]);
    for slot in 1..=5 {
        assert_eq!(pa(&w, slot), Some(0));
    }
    assert_eq!(w.galaxy().stats().live_content_asked, 5);
}
