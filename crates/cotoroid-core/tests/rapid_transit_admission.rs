// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! The return admission gate, the module-load
//! defaults and a missing script, on the synthetic combat
//! module. Nothing here comes from game content.

use crate::combat_common;
use crate::perception_common;
use crate::scripts_common;

use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_core::synthetic::SYNTHETIC_MODULE;
use cotoroid_core::transit::{
    DEFAULT_LABEL_STRREF, DEFAULT_QUERY_STRREF, TRANSIT_SCRIPT, transit_refusal_strref,
};
use cotoroid_core::{LoadOptions, PlayerSpec, World, load_module_with_player};
use cotoroid_formats::gff::Value;
use cotoroid_protocol::{
    CommandOutcome, CoreCommand, CoreEvent, RejectReason, ScriptSource, TransitRefusal,
};

use combat_common::{cmd, module, outcome};
use perception_common::{add_creature, by_tag};
use scripts_common::{E, St, TestModule, call, d};

const COMPANION: &str = "SU_B";

fn transit_script() -> Vec<St> {
    vec![d(
        "SetGlobalNumber",
        vec![scripts_common::s("pa_1"), E::I(1)],
    )]
}

/// The combat module with a companion in the party at `x` metres, a hostile
/// creature that sees the party only when `watched`, and the transit script.
fn world(companion_x: f32, watched: bool, unescapable: bool) -> World {
    let mut m: TestModule = module();
    add_creature(&mut m, "syn_b", COMPANION, (companion_x, 1.5, 0.0), 2, None);
    m.file("ranges.2da", perception_common::ranges());
    // Range 1 lets the creature see the player; unwatched, it is a friend.
    m.set("syn_c.utc", "PerceptionRange", Value::Byte(1));
    if !watched {
        m.set("syn_c.utc", "FactionID", Value::Word(2));
    }
    m.script(TRANSIT_SCRIPT, transit_script());
    if unescapable {
        m.script("ta_load", vec![d("SetAreaUnescapable", vec![E::I(1)])]);
        m.on_module_load("ta_load");
    }
    let spec = PlayerSpec {
        appearance: Some(0),
        ..PlayerSpec::default()
    };
    let mut w = load_module_with_player(
        &m.manager(),
        SYNTHETIC_MODULE,
        0,
        &LoadOptions {
            scripts: ScriptConfig {
                mode: ScriptMode::Strict,
                ..ScriptConfig::default()
            },
        },
        &spec,
    )
    .expect("loads")
    .world;
    let b = by_tag(&w, COMPANION);
    w.party_add_member(2, b).expect("joins");
    for _ in 0..130 {
        w.step(&[]);
    }
    w
}

fn press(w: &mut World) -> (Option<TransitRefusal>, bool) {
    let (events, _) = w.step(&[cmd(900, CoreCommand::RapidTransit)]);
    let refusal = match outcome(&events, 900) {
        Some(CommandOutcome::Rejected(RejectReason::CannotTransit(r))) => Some(r),
        _ => None,
    };
    let ran = events.iter().any(|e| {
        matches!(
            e,
            CoreEvent::ScriptRan {
                source: ScriptSource::RapidTransit,
                ..
            }
        )
    });
    (refusal, ran)
}

#[test]
fn a_near_party_and_nobody_watching_passes_the_gate() {
    let mut w = world(1.0, false, false);
    assert!(w.transit_admission().is_ok());
    assert!(w.return_button_enabled());
    assert_eq!(press(&mut w), (None, true));
}

#[test]
fn a_member_over_30_m_from_the_leader_is_refused() {
    let mut w = world(45.0, false, false);
    assert_eq!(w.transit_admission(), Err(TransitRefusal::PartySpread));
    assert!(!w.return_button_enabled());
    assert_eq!(w.return_button_refusal(), Some(TransitRefusal::PartySpread));
    assert_eq!(press(&mut w), (Some(TransitRefusal::PartySpread), false));
}

#[test]
fn a_hostile_that_sees_a_party_member_is_refused() {
    let mut w = world(1.0, true, false);
    assert!(w.party_sees_hostile());
    assert_eq!(w.transit_admission(), Err(TransitRefusal::HostileSpotter));
    assert_eq!(press(&mut w), (Some(TransitRefusal::HostileSpotter), false));
}

#[test]
fn the_gate_is_checked_in_priority_order() {
    // Unescapable beats spread, spread beats a spotter.
    let mut w = world(45.0, true, true);
    assert_eq!(w.transit_admission(), Err(TransitRefusal::Unescapable));
    assert_eq!(press(&mut w), (Some(TransitRefusal::Unescapable), false));
    let w = world(45.0, true, false);
    assert_eq!(w.transit_admission(), Err(TransitRefusal::PartySpread));
}

#[test]
fn every_refusal_names_its_message_reference() {
    assert_eq!(
        transit_refusal_strref(TransitRefusal::Unescapable),
        Some(38451)
    );
    assert_eq!(
        transit_refusal_strref(TransitRefusal::PartySpread),
        Some(38452)
    );
    assert_eq!(
        transit_refusal_strref(TransitRefusal::HostileSpotter),
        Some(38462)
    );
    // A hidden but admitted button falls back to 38451.
    assert_eq!(
        transit_refusal_strref(TransitRefusal::NoReturnButton),
        Some(38451)
    );
}

#[test]
fn a_module_starts_with_the_default_control_and_a_hidden_one_is_refused() {
    let mut w = world(1.0, false, false);
    let v = w.return_button_view();
    assert!(v.shown);
    assert_eq!(
        (v.strref, v.message_strref),
        (DEFAULT_LABEL_STRREF, DEFAULT_QUERY_STRREF)
    );
    assert_eq!((DEFAULT_LABEL_STRREF, DEFAULT_QUERY_STRREF), (32179, 42120));
    // `SetReturnStrref(0, ...)` hides it: refused even though admitted, the
    // label follows the call.
    let mut m = module();
    m.set("syn_c.utc", "FactionID", Value::Word(2));
    m.script(TRANSIT_SCRIPT, transit_script());
    m.script(
        "ta_load",
        vec![d("SetReturnStrref", vec![E::I(0), E::I(77), E::I(0)])],
    );
    m.on_module_load("ta_load");
    let mut hidden = load_module_with_player(
        &m.manager(),
        SYNTHETIC_MODULE,
        0,
        &LoadOptions {
            scripts: ScriptConfig {
                mode: ScriptMode::Strict,
                ..ScriptConfig::default()
            },
        },
        &PlayerSpec {
            appearance: Some(0),
            ..PlayerSpec::default()
        },
    )
    .expect("loads")
    .world;
    hidden.step(&[]);
    hidden.step(&[]);
    let v = hidden.return_button_view();
    assert!(!v.shown);
    assert_eq!(v.strref, 77);
    assert_eq!(
        hidden.return_button_refusal(),
        Some(TransitRefusal::NoReturnButton)
    );
    let _ = call("GetFirstPC", vec![]);
    // The default world still runs the script.
    assert_eq!(press(&mut w), (None, true));
}

#[test]
fn a_missing_transit_script_is_ignored() {
    let mut m = module();
    let mut w = load_module_with_player(
        &m.manager(),
        SYNTHETIC_MODULE,
        0,
        &LoadOptions {
            scripts: ScriptConfig {
                mode: ScriptMode::Strict,
                ..ScriptConfig::default()
            },
        },
        &PlayerSpec {
            appearance: Some(0),
            ..PlayerSpec::default()
        },
    )
    .expect("loads")
    .world;
    let _ = &mut m;
    w.step(&[]);
    assert_eq!(press(&mut w), (None, false));
}

// ---- post-cast floating feedback text ---------------------------------

fn feedback_events(row: i32) -> Vec<CoreEvent> {
    let mut m = module();
    m.script(
        "ta_load",
        vec![d(
            "DisplayFeedBackText",
            vec![call("GetFirstPC", vec![]), E::I(row)],
        )],
    );
    m.on_module_load("ta_load");
    let mut w = load_module_with_player(
        &m.manager(),
        SYNTHETIC_MODULE,
        0,
        &LoadOptions {
            scripts: ScriptConfig {
                mode: ScriptMode::Strict,
                ..ScriptConfig::default()
            },
        },
        &PlayerSpec {
            appearance: Some(0),
            ..PlayerSpec::default()
        },
    )
    .expect("loads")
    .world;
    let mut out = Vec::new();
    for _ in 0..3 {
        out.extend(w.step(&[]).0);
    }
    out
}

#[test]
fn display_feedback_text_announces_the_row_with_its_reference_for_five_seconds() {
    for (row, strref) in [(0, 36847), (1, 36848), (2, 36849), (7, 0)] {
        let events = feedback_events(row);
        let found: Vec<_> = events
            .iter()
            .filter_map(|e| match e {
                CoreEvent::FeedbackText {
                    row,
                    strref,
                    duration_ticks,
                    ..
                } => Some((*row, *strref, *duration_ticks)),
                _ => None,
            })
            .collect();
        assert_eq!(found, vec![(row, strref, 300)], "row {row}");
    }
    let json = serde_json::to_string(&feedback_events(0)[..]).expect("json");
    assert!(json.contains("FeedbackText"));
}
