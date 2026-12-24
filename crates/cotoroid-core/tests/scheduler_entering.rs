// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! A continuation made by an area or module entry script carries the
//! entering object (ADR-0012 amendment 19): the
//! resumed script reads it from `GetEnteringObject`. Creature-initiated
//! continuations read invalid. Synthetic scripts only.

use crate::perception_common;
use crate::scripts_common;

use cotoroid_core::World;
use cotoroid_core::script::Job;
use cotoroid_core::world_save::without_debug;
use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
use cotoroid_protocol::ScriptObject;
use cotoroid_save::native::NativeSave;
use perception_common::{load, module, run};
use scripts_common::{E, St, TestModule, act, call, d, print, tag};

/// `if (GetIsPC(GetEnteringObject())) print("pc") else print("none")`.
fn check() -> St {
    St::If(
        call("GetIsPC", vec![call("GetEnteringObject", vec![])]),
        vec![print("pc")],
        vec![print("none")],
    )
}

fn delay(seconds: f32, body: Vec<St>) -> St {
    d("DelayCommand", vec![E::F(seconds), act(body)])
}

fn log(w: &World) -> Vec<String> {
    w.scripts()
        .expect("scripts on")
        .log
        .iter()
        .map(|(_, t)| t.clone())
        .collect()
}

/// A module whose `Mod_OnClientEntr` runs `body` (owner: the module, the
/// entering object: the player).
fn on_client_enter(body: Vec<St>) -> TestModule {
    let mut m = module();
    m.script("t_enter", body)
        .hook("module.ifo", "Mod_OnClientEntr", "t_enter");
    m
}

#[test]
fn area_entry_delay_command_reads_the_entrant() {
    let mut m = module();
    m.script("t_area", vec![delay(0.5, vec![check()])]).hook(
        &scripts_common::are_file(),
        "OnEnter",
        "t_area",
    );
    let mut w = load(&m).world;
    run(&mut w, 10);
    assert!(log(&w).is_empty(), "not yet due");
    run(&mut w, 40);
    assert_eq!(log(&w), ["pc"]);
}

#[test]
fn module_entry_delay_command_reads_the_entrant() {
    let m = on_client_enter(vec![delay(0.5, vec![check()])]);
    let mut w = load(&m).world;
    run(&mut w, 50);
    assert_eq!(log(&w), ["pc"]);
}

#[test]
fn area_entry_assign_command_reads_the_entrant() {
    let m = on_client_enter(vec![d(
        "AssignCommand",
        vec![tag("SYN_CREATURE"), act(vec![check()])],
    )]);
    let mut w = load(&m).world;
    run(&mut w, 5);
    assert_eq!(log(&w), ["pc"]);
}

#[test]
fn a_nested_delay_command_keeps_the_entrant() {
    let m = on_client_enter(vec![delay(
        0.5,
        vec![
            check(),
            delay(0.5, vec![check(), delay(0.0, vec![check()])]),
        ],
    )]);
    let mut w = load(&m).world;
    run(&mut w, 100);
    assert_eq!(log(&w), ["pc", "pc", "pc"]);
}

#[test]
fn a_creature_initiated_continuation_reads_invalid() {
    let mut m = module();
    m.script("t_spawn", vec![delay(0.5, vec![check()])]).hook(
        "syn_c.utc",
        "ScriptSpawn",
        "t_spawn",
    );
    let mut w = load(&m).world;
    run(&mut w, 50);
    assert_eq!(log(&w), ["none"]);
}

#[test]
fn a_creature_script_resumed_from_an_entry_assign_reads_the_entrant_but_makes_no_carrier() {
    // The assigned run reads the entrant; a delay it makes is made
    // by a creature, which carries nothing.
    let m = on_client_enter(vec![d(
        "AssignCommand",
        vec![
            tag("SYN_CREATURE"),
            act(vec![check(), delay(0.5, vec![check()])]),
        ],
    )]);
    let mut w = load(&m).world;
    run(&mut w, 50);
    assert_eq!(log(&w), ["pc", "pc"]);
}

fn info() -> SaveInfo {
    SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    }
}

fn restore(m: &TestModule, bytes: &[u8]) -> World {
    let save = NativeSave::parse(bytes).expect("parses");
    let mut manager = m.manager();
    restore_world(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: "synthetic",
            talk: None,
            module_source: None,
        },
    )
    .expect("restores")
    .world
}

#[test]
fn a_save_and_restore_mid_delay_keeps_the_entrant() {
    let m = on_client_enter(vec![delay(1.0, vec![check()])]);
    let mut straight = load(&m).world;
    run(&mut straight, 20);
    let carried = straight.scripts().unwrap().queue.values().any(|j| {
        matches!(
            j,
            Job::Continuation {
                entering: Some(ScriptObject::Entity(_)),
                ..
            }
        )
    });
    assert!(carried, "the pending job carries the entrant");
    let bytes = save_world(&straight, &info()).unwrap().to_bytes().unwrap();
    let mut restored = restore(&m, &bytes);
    let again = save_world(&restored, &info()).unwrap().to_bytes().unwrap();
    assert_eq!(
        without_debug(&bytes),
        without_debug(&again),
        "re-saving gives the same bytes"
    );
    run(&mut straight, 60);
    run(&mut restored, 60);
    assert_eq!(log(&straight), ["pc"]);
    assert_eq!(log(&restored), ["pc"]);
}

#[test]
fn a_continuation_without_the_field_round_trips_byte_for_byte() {
    // A creature-made continuation carries nothing: its saved form has no
    // `entering` key, as before the field existed.
    let mut m = module();
    m.script("t_spawn", vec![delay(5.0, vec![check()])]).hook(
        "syn_c.utc",
        "ScriptSpawn",
        "t_spawn",
    );
    let mut w = load(&m).world;
    run(&mut w, 5);
    let job = w
        .scripts()
        .unwrap()
        .queue
        .values()
        .find(|j| matches!(j, Job::Continuation { .. }))
        .expect("a pending continuation")
        .clone();
    let text = serde_json::to_string(&job).unwrap();
    assert!(!text.contains("entering"), "{text}");
    let back: Job = serde_json::from_str(&text).unwrap();
    assert!(matches!(back, Job::Continuation { entering: None, .. }));
    assert_eq!(serde_json::to_string(&back).unwrap(), text);
    // And the whole save of that world re-saves identically.
    let bytes = save_world(&w, &info()).unwrap().to_bytes().unwrap();
    let restored = restore(&m, &bytes);
    assert_eq!(
        without_debug(&save_world(&restored, &info()).unwrap().to_bytes().unwrap()),
        without_debug(&bytes)
    );
}
