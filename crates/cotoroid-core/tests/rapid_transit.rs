// SPDX-License-Identifier: GPL-3.0-or-later

//! Rapid transit (ADR-0048 amendment 1) on the synthetic module:
//! `SetReturnStrref` shows the map's return button, `CoreCommand::RapidTransit`
//! runs the content script `k_sup_gohawk`, and the refusals. Nothing here
//! comes from game content; the provisional choices are named in
//! the tests.

use crate::party_common;
use crate::scripts_common;
use crate::transition_common;

use cotoroid_core::{World, transit::TRANSIT_SCRIPT};
use cotoroid_protocol::{
    CommandOutcome, CoreCommand, CoreEvent, PlayContext, RejectReason, ScriptSource, TransitRefusal,
};

use party_common::{cmd, load_and_run, outcome, pa, record, run};
use scripts_common::{E, St, call, d, s};

fn int(v: i32) -> E {
    E::I(v)
}

/// What the transit script records: that it ran (slot 1) and whether
/// `OBJECT_SELF` is the player (slot 2).
fn transit_script() -> Vec<St> {
    vec![
        record(1, int(1)),
        record(2, call("GetIsPC", vec![E::SelfObj])),
    ]
}

/// A module whose load script runs `setup`, with the transit script.
fn world_with(setup: Vec<St>) -> World {
    let mut m = party_common::module();
    m.script(TRANSIT_SCRIPT, transit_script());
    load_and_run(&mut m, setup)
}

fn shown() -> Vec<St> {
    vec![d("SetReturnStrref", vec![int(1), int(5), int(6)])]
}

fn refusal(events: &[CoreEvent], id: u64) -> Option<TransitRefusal> {
    match outcome(events, id) {
        Some(CommandOutcome::Rejected(RejectReason::CannotTransit(r))) => Some(r),
        _ => None,
    }
}

fn accepted(events: &[CoreEvent], id: u64) -> bool {
    matches!(outcome(events, id), Some(CommandOutcome::Accepted { .. }))
}

fn transit_ran(events: &[CoreEvent]) -> bool {
    events.iter().any(|e| {
        matches!(
            e,
            CoreEvent::ScriptRan {
                source: ScriptSource::RapidTransit,
                ..
            }
        )
    })
}

#[test]
fn a_shown_button_runs_the_script_with_the_leader_as_owner() {
    let mut w = world_with(shown());
    assert!(w.return_button_shown());
    assert!(w.return_button_enabled());
    let (events, _) = w.step(&[cmd(1, CoreCommand::RapidTransit)]);
    assert!(accepted(&events, 1), "{events:?}");
    assert!(transit_ran(&events), "{events:?}");
    assert_eq!(pa(&w, 1), Some(1));
    assert_eq!(pa(&w, 2), Some(1), "OBJECT_SELF is the leader, the player");
}

#[test]
fn a_hidden_button_is_refused_and_the_script_does_not_run() {
    for setup in [
        vec![d("SetReturnStrref", vec![int(0), int(5), int(6)])],
        // Shown, then hidden again by a later call.
        vec![
            d("SetReturnStrref", vec![int(1), int(5), int(6)]),
            d("SetReturnStrref", vec![int(0), int(5), int(6)]),
        ],
    ] {
        let mut w = world_with(setup);
        assert!(!w.return_button_shown());
        let (events, _) = w.step(&[cmd(1, CoreCommand::RapidTransit)]);
        assert_eq!(refusal(&events, 1), Some(TransitRefusal::NoReturnButton));
        assert!(!transit_ran(&events));
        assert_eq!(pa(&w, 1), Some(0));
    }
}

#[test]
fn an_unescapable_area_disables_the_button() {
    let mut setup = shown();
    setup.push(d("SetAreaUnescapable", vec![int(1)]));
    let mut w = world_with(setup);
    assert!(w.return_button_shown());
    assert!(!w.return_button_enabled());
    let (events, _) = w.step(&[cmd(1, CoreCommand::RapidTransit)]);
    assert_eq!(refusal(&events, 1), Some(TransitRefusal::Unescapable));
    assert_eq!(pa(&w, 1), Some(0));
    // The script lifts it again: the button works.
    let mut m = party_common::module();
    m.script(TRANSIT_SCRIPT, transit_script());
    let mut w = load_and_run(
        &mut m,
        vec![
            d("SetReturnStrref", vec![int(1), int(5), int(6)]),
            d("SetAreaUnescapable", vec![int(1)]),
            d("SetAreaUnescapable", vec![int(0)]),
        ],
    );
    let (events, _) = w.step(&[cmd(1, CoreCommand::RapidTransit)]);
    assert!(accepted(&events, 1), "{events:?}");
}

#[test]
fn a_missing_script_is_ignored_and_nothing_panics() {
    let mut m = party_common::module();
    let mut w = load_and_run(&mut m, shown());
    let (events, _) = w.step(&[cmd(1, CoreCommand::RapidTransit)]);
    assert!(accepted(&events, 1), "{events:?}");
    assert!(!transit_ran(&events));
}

#[test]
fn a_modal_screen_or_a_lock_refuses_it() {
    // The galaxy map is a modal screen.
    let mut setup = shown();
    setup.push(d("ShowGalaxyMap", vec![int(0)]));
    let mut w = world_with(setup);
    assert_eq!(w.control().context(), PlayContext::GalaxyMap);
    let (events, _) = w.step(&[cmd(1, CoreCommand::RapidTransit)]);
    assert_eq!(refusal(&events, 1), Some(TransitRefusal::NotInWorld));
    assert_eq!(pa(&w, 1), Some(0));

    // A script blocked the player's clicks (a cutscene's lock).
    let mut setup = shown();
    setup.push(d("NoClicksFor", vec![E::F(5.0)]));
    let mut w = world_with(setup);
    let (events, _) = w.step(&[cmd(1, CoreCommand::RapidTransit)]);
    assert_eq!(refusal(&events, 1), Some(TransitRefusal::InputLocked));
    assert_eq!(pa(&w, 1), Some(0));
}

#[test]
fn it_runs_while_the_clock_is_held() {
    let mut w = world_with(shown());
    let tick = w.tick();
    let (events, _) = w.apply(&[cmd(1, CoreCommand::RapidTransit)]);
    assert!(accepted(&events, 1), "{events:?}");
    assert_eq!(w.tick(), tick, "apply does not advance the clock");
    assert_eq!(pa(&w, 1), Some(1));
}

#[test]
fn the_script_starts_the_next_module() {
    use transition_common::{MOD_B, WP_B_IN, module_a, module_b, world};
    let mut a = module_a();
    let mut b = module_b();
    party_common::catalogue(&mut a);
    party_common::catalogue(&mut b);
    a.script(
        TRANSIT_SCRIPT,
        vec![d("StartNewModule", vec![s(MOD_B), s(WP_B_IN)])],
    );
    a.script("pa_load", shown()).on_module_load("pa_load");
    let mut w = world(&a, &b);
    run(&mut w, 2);
    let (events, _) = w.step(&[cmd(1, CoreCommand::RapidTransit)]);
    assert!(accepted(&events, 1), "{events:?}");
    assert_eq!(w.module_name(), Some(MOD_B));
    // The control is the module's own: it starts again at the defaults,
    // not what the last module set.
    assert!(w.return_button_shown());
    assert_eq!(w.return_button_view().strref, 32179);
}

// ---- the map-open script ---------------------------------------------------------

use cotoroid_core::transit::OPEN_SCRIPT;

fn map_opened_ran(events: &[CoreEvent]) -> bool {
    events.iter().any(|e| {
        matches!(
            e,
            CoreEvent::ScriptRan {
                source: ScriptSource::MapOpened,
                ..
            }
        )
    })
}

/// A module whose only caller of `SetReturnStrref` is the global open script,
/// as in the content: nothing in the module's own scripts shows the button.
fn world_with_open_script(open: Vec<St>) -> World {
    let mut m = party_common::module();
    m.script(TRANSIT_SCRIPT, transit_script());
    m.script(OPEN_SCRIPT, open);
    load_and_run(&mut m, vec![])
}

#[test]
fn the_open_script_shows_the_button_and_the_press_then_works() {
    let mut w = world_with_open_script(vec![
        record(3, int(1)),
        d("SetReturnStrref", vec![int(1), int(5), int(6)]),
    ]);
    // Nothing has called SetReturnStrref: the defaults stand.
    assert!(w.return_button_shown());
    assert_eq!(w.return_button_view().strref, 32179);
    let (events, snap) = w.step(&[cmd(1, CoreCommand::RapidTransit)]);
    assert!(accepted(&events, 1), "{events:?}");
    assert!(snap.presentation.return_button.is_none());

    let (events, snap) = w.step(&[cmd(2, CoreCommand::MapOpened)]);
    assert!(accepted(&events, 2), "{events:?}");
    assert!(map_opened_ran(&events), "{events:?}");
    assert_eq!(pa(&w, 3), Some(1));
    let b = snap.presentation.return_button.expect("set by the script");
    assert_eq!((b.shown, b.strref, b.message_strref), (true, 5, 6));

    let (events, _) = w.step(&[cmd(3, CoreCommand::RapidTransit)]);
    assert!(accepted(&events, 3), "{events:?}");
    assert!(transit_ran(&events));
    assert_eq!(pa(&w, 1), Some(1));
}

#[test]
fn each_opening_runs_the_script_again_and_it_can_hide_the_button() {
    // The script reads a global slot: shows the button while it is 0, hides it
    // after, and counts itself.
    let mut w = world_with_open_script(vec![
        St::If(
            E::EqI(
                Box::new(call("GetGlobalNumber", vec![s("pa_3")])),
                Box::new(int(0)),
            ),
            vec![d("SetReturnStrref", vec![int(1), int(5), int(6)])],
            vec![d("SetReturnStrref", vec![int(0), int(5), int(6)])],
        ),
        record(3, int(1)),
    ]);
    w.step(&[cmd(1, CoreCommand::MapOpened)]);
    assert!(w.return_button_shown());
    w.step(&[cmd(2, CoreCommand::MapOpened)]);
    assert!(!w.return_button_shown(), "the second opening hid it");
}

#[test]
fn a_missing_open_script_does_nothing_and_a_modal_screen_refuses() {
    let mut m = party_common::module();
    let mut w = load_and_run(&mut m, vec![]);
    let (events, _) = w.step(&[cmd(1, CoreCommand::MapOpened)]);
    assert!(accepted(&events, 1), "{events:?}");
    assert!(!map_opened_ran(&events));
    assert!(w.return_button_shown(), "the defaults stand");

    let mut w = world_with_open_script(vec![record(3, int(1))]);
    let mut m = party_common::module();
    m.script(OPEN_SCRIPT, vec![record(3, int(1))]);
    let mut w2 = load_and_run(&mut m, vec![d("ShowGalaxyMap", vec![int(0)])]);
    let (events, _) = w2.step(&[cmd(2, CoreCommand::MapOpened)]);
    assert_eq!(refusal(&events, 2), Some(TransitRefusal::NotInWorld));
    assert_eq!(pa(&w2, 3), Some(0));
    let (events, _) = w.apply(&[cmd(3, CoreCommand::MapOpened)]);
    assert!(accepted(&events, 3), "it runs while the clock is held");
    assert_eq!(pa(&w, 3), Some(1));
}
