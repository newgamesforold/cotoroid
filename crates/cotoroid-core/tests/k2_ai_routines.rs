// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! The creature AI and heartbeat routines of KotOR II (`k2_ai_routines.rs`):
//! `ForceHeartbeat`, the
//! provisional heal targets and the counted no-ops. Synthetic
//! module only; no game content.

use crate::combat_common;
use crate::k2_common::K2Module;
use crate::scripts_common::{E, St, TestModule, act, call, d, s, tag};

use cotoroid_core::World;
use cotoroid_core::script::Job;
use cotoroid_protocol::ScriptObject;

use combat_common::{idle, num};

/// The combat module with the global numbers `n0`..`n9`, the string
/// `syn_text` and the K2 declarations; the creature's heartbeat script
/// counts into `n0` and writes its own tag to `syn_text`.
fn base(creature_beat: bool) -> TestModule {
    let mut m = combat_common::module();
    let mut cat = cotoroid_formats::twoda::TwoDa::new(vec!["name".into(), "type".into()]);
    for i in 0..10 {
        cat.push_row(vec![Some(format!("n{i}")), Some("Number".into())]);
    }
    cat.push_row(vec![Some("syn_text".into()), Some("String".into())]);
    m.file("globalcat.2da", cat.to_binary().expect("2da"));
    m.with_k2_nss();
    m.k2_script(
        "k2_beat",
        vec![
            d("IncrementGlobalNumber", vec![s("n0"), E::I(1)]),
            d(
                "SetGlobalString",
                vec![s("syn_text"), call("GetTag", vec![E::SelfObj])],
            ),
        ],
    );
    m.k2_script(
        "k2_beat_p",
        vec![d("IncrementGlobalNumber", vec![s("n1"), E::I(1)])],
    );
    if creature_beat {
        m.hook("syn_c.utc", "ScriptHeartbeat", "k2_beat");
    }
    m.hook("syn_p.utp", "OnHeartbeat", "k2_beat_p");
    m
}

fn on_load(m: &mut TestModule, body: Vec<St>) {
    m.k2_script("k2_load", body);
    m.on_module_load("k2_load");
}

fn cr() -> E {
    tag("SYN_CREATURE")
}

fn world(m: &TestModule) -> World {
    combat_common::load(m, 1)
}

fn clean(w: &World, routines: &[&str]) {
    let stats = &w.scripts().unwrap().stats;
    assert!(stats.aborted.is_empty(), "{:?}", stats.aborted);
    for r in routines {
        assert!(
            stats.implemented_by_routine.get(*r).copied().unwrap_or(0) >= 1,
            "{r} not implemented: {:?}",
            stats.fallback_by_routine
        );
    }
}

fn text(w: &World, name: &str) -> String {
    let bytes = w
        .scripts()
        .unwrap()
        .globals
        .strings
        .get(name)
        .map(|v| v.as_bytes().to_vec())
        .unwrap_or_default();
    String::from_utf8(bytes).unwrap()
}

/// The due ticks of the heartbeat jobs of the entity with `tag`.
fn beat_dues(w: &World, tag_name: &str) -> Vec<u64> {
    let st = w.scripts().unwrap();
    let ids = st
        .tags
        .get(&tag_name.to_ascii_lowercase())
        .cloned()
        .unwrap();
    st.queue
        .iter()
        .filter(|(_, j)| {
            matches!(j, Job::Heartbeat { owner: ScriptObject::Entity(e) } if ids.contains(e))
        })
        .map(|((due, _), _)| *due)
        .collect()
}

#[test]
fn a_forced_heartbeat_runs_the_script_at_once_as_the_creature() {
    let mut m = base(true);
    on_load(
        &mut m,
        vec![
            d("ForceHeartbeat", vec![cr()]),
            // The caller continues after the beat has run.
            d(
                "SetGlobalNumber",
                vec![s("n2"), call("GetIsObjectValid", vec![cr()])],
            ),
        ],
    );
    let mut w = world(&m);
    idle(&mut w, 2);
    assert_eq!(
        num(&w, "n0"),
        Some(1),
        "one beat, long before the 180-tick minimum"
    );
    assert_eq!(text(&w, "syn_text"), "SYN_CREATURE");
    clean(&w, &["ForceHeartbeat"]);
}

#[test]
fn a_forced_heartbeat_restarts_the_timer_for_a_full_interval() {
    // Forced every 2 s (120 ticks), under the 180-tick minimum interval: no
    // ordinary beat ever falls due, so the count is exactly the forced beats.
    let mut m = base(true);
    let mut body = vec![];
    for i in 1..=5 {
        body.push(d(
            "DelayCommand",
            vec![
                E::F(2.0 * i as f32),
                act(vec![d("ForceHeartbeat", vec![cr()])]),
            ],
        ));
    }
    on_load(&mut m, body);
    let mut w = world(&m);
    idle(&mut w, 650);
    assert_eq!(num(&w, "n0"), Some(5));
    // The next ordinary beat is a full interval after the last force.
    let due = beat_dues(&w, "SYN_CREATURE");
    assert_eq!(due.len(), 1);
    assert!(due[0] >= 600 + 178, "due {}", due[0]);
}

#[test]
fn a_forced_heartbeat_without_a_script_still_restarts_the_timer() {
    let mut m = base(false);
    on_load(&mut m, vec![d("ForceHeartbeat", vec![cr()])]);
    let mut w = world(&m);
    idle(&mut w, 2);
    assert_eq!(num(&w, "n0").unwrap_or(0), 0, "no script, no beat");
    let due = beat_dues(&w, "SYN_CREATURE");
    assert_eq!(due.len(), 1);
    assert!((170..=260).contains(&due[0]), "due {}", due[0]);
}

#[test]
fn an_invalid_target_or_a_non_creature_does_nothing() {
    let mut m = base(true);
    on_load(
        &mut m,
        vec![
            d("ForceHeartbeat", vec![E::Invalid]),
            d("ForceHeartbeat", vec![tag("SYN_PLC")]),
        ],
    );
    let mut w = world(&m);
    let before = beat_dues(&w, "SYN_PLC");
    idle(&mut w, 5);
    assert_eq!(
        num(&w, "n1").unwrap_or(0),
        0,
        "the placeable's script did not run"
    );
    assert_eq!(beat_dues(&w, "SYN_PLC"), before, "its timer is unchanged");
    assert_eq!(num(&w, "n0").unwrap_or(0), 0);
}

#[test]
fn a_dead_creature_still_takes_a_forced_heartbeat() {
    let mut m = base(true);
    on_load(
        &mut m,
        vec![
            d(
                "ApplyEffectToObject",
                vec![E::I(0), call("EffectDeath", vec![]), cr()],
            ),
            d(
                "DelayCommand",
                vec![E::F(1.0), act(vec![d("ForceHeartbeat", vec![cr()])])],
            ),
        ],
    );
    let mut w = world(&m);
    idle(&mut w, 90);
    assert_eq!(num(&w, "n0"), Some(1));
}

#[test]
fn heal_targets_are_stored_read_back_and_forgotten_with_the_target() {
    let mut m = base(false);
    on_load(
        &mut m,
        vec![
            d(
                "SetGlobalNumber",
                vec![
                    s("n0"),
                    call(
                        "GetIsObjectValid",
                        vec![call("GetHealTarget", vec![call("GetFirstPC", vec![])])],
                    ),
                ],
            ),
            d("SetHealTarget", vec![call("GetFirstPC", vec![]), cr()]),
            d(
                "SetGlobalString",
                vec![
                    s("syn_text"),
                    call(
                        "GetTag",
                        vec![call("GetHealTarget", vec![call("GetFirstPC", vec![])])],
                    ),
                ],
            ),
            d("DestroyObject", vec![cr(), E::F(1.0), E::I(1)]),
            d(
                "DelayCommand",
                vec![
                    E::F(3.0),
                    act(vec![d(
                        "SetGlobalNumber",
                        vec![
                            s("n1"),
                            call(
                                "GetIsObjectValid",
                                vec![call("GetHealTarget", vec![call("GetFirstPC", vec![])])],
                            ),
                        ],
                    )]),
                ],
            ),
            d(
                "DelayCommand",
                vec![
                    E::F(0.5),
                    act(vec![d("SetGlobalNumber", vec![s("n2"), E::I(1)])]),
                ],
            ),
        ],
    );
    let mut w = world(&m);
    idle(&mut w, 20);
    assert_eq!(num(&w, "n0"), Some(0), "unset reads invalid");
    assert_eq!(text(&w, "syn_text"), "SYN_CREATURE");
    idle(&mut w, 250);
    assert_eq!(num(&w, "n1"), Some(0), "a destroyed target reads invalid");
    clean(&w, &["SetHealTarget", "GetHealTarget"]);
}

#[test]
fn the_flag_and_level_routines_are_bound_and_the_weapon_switch_completes_at_once() {
    let mut m = base(false);
    on_load(
        &mut m,
        vec![
            d("SetCreatureAILevel", vec![cr(), E::I(1)]),
            d("ResetCreatureAILevel", vec![cr()]),
            d("SetForceAlwaysUpdate", vec![cr(), E::I(1)]),
            d("CreatureFlourishWeapon", vec![cr()]),
            d("SetOrientOnClick", vec![cr(), E::I(0)]),
            d("SetKeepStealthInDialog", vec![E::I(1)]),
            d("SetFakeCombatState", vec![cr(), E::I(1)]),
            d(
                "AssignCommand",
                vec![cr(), act(vec![d("ActionSwitchWeapons", vec![])])],
            ),
        ],
    );
    let mut w = world(&m);
    idle(&mut w, 10);
    clean(
        &w,
        &[
            "SetCreatureAILevel",
            "ResetCreatureAILevel",
            "SetForceAlwaysUpdate",
            "CreatureFlourishWeapon",
            "SetOrientOnClick",
            "SetKeepStealthInDialog",
            "SetFakeCombatState",
            "ActionSwitchWeapons",
        ],
    );
    let st = w.scripts().unwrap();
    let id = st.tags.get("syn_creature").unwrap()[0];
    assert!(
        st.objects[&id].actions.is_empty(),
        "the switch left the queue"
    );
}
