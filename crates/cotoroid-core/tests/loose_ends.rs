// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! `GetStringByStrRef`, `AwardStealthXP` (with `SetCurrentStealthXP` /
//! `GetCurrentStealthXP`), `GetLoadFromSaveGame` and `PlayRoomAnimation`
//! (`specs/engine-actions.md`), on the synthetic module with
//! hand-assembled scripts and hand-built talk tables and saves. Nothing here
//! comes from game content.

use crate::save_common;

use std::collections::BTreeMap;
use std::sync::Arc;

use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
use cotoroid_core::{
    LoadOptions, SaveLoaded, TalkTable, World, determinism_hash, load_from_save, run_scheduled_keep,
};
use cotoroid_formats::tlk::{Tlk, TlkRecord};
use cotoroid_protocol::{CoreEvent, EntityId};
use cotoroid_save::native::NativeSave;
use cotoroid_save::{OriginalSave, SaveImage};
use save_common::scripts_common::{act, d, h};
use save_common::{E, St, TestModule, call, print, s};

fn talk(texts: &[&str]) -> Arc<TalkTable> {
    let mut tlk = Tlk::new(0);
    for t in texts {
        tlk.push(TlkRecord::with_text(t).unwrap());
    }
    Arc::new(TalkTable::parse(tlk.to_bytes().unwrap()).unwrap())
}

fn player() -> EntityId {
    EntityId::new(h::PLAYER, 0)
}

fn global_text(world: &World) -> Vec<u8> {
    world
        .scripts()
        .unwrap()
        .globals
        .strings
        .get("syn_text")
        .map(|v| v.as_bytes().to_vec())
        .unwrap_or_default()
}

fn log(world: &World) -> Vec<String> {
    world
        .scripts()
        .unwrap()
        .log
        .iter()
        .map(|(_, t)| t.clone())
        .collect()
}

fn started(m: &TestModule) -> cotoroid_core::LoadedModule {
    m.load(ScriptMode::Strict)
}

fn no_fallback(events: &[CoreEvent]) -> bool {
    !events
        .iter()
        .any(|e| matches!(e, CoreEvent::ScriptActionUnimplemented { .. }))
}

// ---- GetStringByStrRef -----------------------------------------------------

fn text_module(strref: i32) -> TestModule {
    let mut m = TestModule::new();
    m.script(
        "t_text",
        vec![d(
            "SetGlobalString",
            vec![s("SYN_Text"), call("GetStringByStrRef", vec![E::I(strref)])],
        )],
    );
    m.on_module_load("t_text");
    m
}

#[test]
fn get_string_by_str_ref_reads_the_attached_talk_table() {
    let mut loaded = started(&text_module(1));
    loaded.world.attach_talk_table(talk(&["alpha", "beta"]));
    let (events, _) = loaded.world.step(&[]);
    assert!(no_fallback(&events));
    assert_eq!(global_text(&loaded.world), b"beta");
    let stats = loaded.world.objects_stats();
    assert_eq!((stats.strref_calls, stats.strref_missing), (1, 0));
}

#[test]
fn a_string_reference_the_table_lacks_answers_the_empty_string_and_is_counted() {
    for strref in [2, 99, -1, i32::MIN] {
        let mut loaded = started(&text_module(strref));
        loaded.world.attach_talk_table(talk(&["alpha", "beta"]));
        loaded.world.step(&[]);
        assert_eq!(global_text(&loaded.world), b"", "strref {strref}");
        assert_eq!(loaded.world.objects_stats().strref_missing, 1);
    }
}

#[test]
fn without_a_talk_table_the_string_is_empty_and_counted() {
    let mut loaded = started(&text_module(0));
    loaded.world.step(&[]);
    assert_eq!(global_text(&loaded.world), b"");
    assert_eq!(loaded.world.objects_stats().strref_missing, 1);
}

#[test]
fn the_talk_table_text_is_raw_tokens_are_not_substituted() {
    let mut loaded = started(&text_module(0));
    loaded.world.attach_talk_table(talk(&["hello <CUSTOM1>"]));
    loaded.world.step(&[]);
    assert_eq!(global_text(&loaded.world), b"hello <CUSTOM1>");
}

// ---- AwardStealthXP --------------------------------------------------------

fn xp_changes(events: &[CoreEvent]) -> Vec<(EntityId, i32)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::ExperienceChanged {
                creature, change, ..
            } => Some((*creature, *change)),
            _ => None,
        })
        .collect()
}

#[test]
fn award_stealth_xp_gives_the_areas_current_amount_to_the_creature() {
    let mut m = TestModule::new();
    m.script(
        "t_xp",
        vec![
            d("SetStealthXPEnabled", vec![E::I(1)]),
            d("SetMaxStealthXP", vec![E::I(1000)]),
            d("SetCurrentStealthXP", vec![E::I(100)]),
            d("AwardStealthXP", vec![call("GetFirstPC", vec![])]),
            // The award empties the pool (67c).
            d(
                "SetGlobalNumber",
                vec![s("syn_num"), call("GetCurrentStealthXP", vec![])],
            ),
        ],
    );
    m.on_module_load("t_xp");
    let mut loaded = started(&m);
    let before = loaded.world.sheet(player()).unwrap().progression.experience;
    let (events, _) = loaded.world.step(&[]);
    let w = &loaded.world;
    assert!(no_fallback(&events));
    assert_eq!(
        w.sheet(player()).unwrap().progression.experience,
        before + 100
    );
    assert_eq!(xp_changes(&events), vec![(player(), 100)]);
    assert_eq!(w.scripts().unwrap().globals.numbers["syn_num"], 0);
    let stats = w.objects_stats();
    assert_eq!(stats.stealth_calls, 1);
    assert_eq!(stats.stealth_xp_given, 100);
    assert_eq!(stats.stealth_zero, 0);
}

#[test]
fn a_paid_stealth_award_clears_the_gate_and_a_second_award_pays_nothing() {
    let mut m = TestModule::new();
    m.script(
        "t_xp",
        vec![
            d("SetStealthXPEnabled", vec![E::I(1)]),
            d("SetMaxStealthXP", vec![E::I(1000)]),
            d("SetCurrentStealthXP", vec![E::I(100)]),
            d("AwardStealthXP", vec![call("GetFirstPC", vec![])]),
            // The pool refills, but the gate stays shut.
            d("SetMaxStealthXP", vec![E::I(1000)]),
            d("SetCurrentStealthXP", vec![E::I(50)]),
            d("AwardStealthXP", vec![call("GetFirstPC", vec![])]),
            d(
                "SetGlobalNumber",
                vec![s("syn_num"), call("GetStealthXPEnabled", vec![])],
            ),
        ],
    );
    m.on_module_load("t_xp");
    let mut loaded = started(&m);
    let before = loaded.world.sheet(player()).unwrap().progression.experience;
    let (events, _) = loaded.world.step(&[]);
    let w = &loaded.world;
    assert!(no_fallback(&events));
    assert_eq!(
        w.scripts().unwrap().globals.numbers["syn_num"],
        0,
        "gate cleared"
    );
    assert_eq!(
        w.sheet(player()).unwrap().progression.experience,
        before + 100,
        "only the first award paid"
    );
    assert_eq!(xp_changes(&events), vec![(player(), 100)]);
    let stats = w.objects_stats();
    assert_eq!(stats.stealth_calls, 2);
    assert_eq!(stats.stealth_xp_given, 100);
    assert_eq!(stats.stealth_zero, 1);
}

#[test]
fn award_stealth_xp_with_nothing_available_gives_nothing_and_no_event() {
    let mut m = TestModule::new();
    m.script(
        "t_xp",
        vec![
            d("AwardStealthXP", vec![call("GetFirstPC", vec![])]),
            d("SetCurrentStealthXP", vec![E::I(-5)]),
            d("AwardStealthXP", vec![call("GetFirstPC", vec![])]),
        ],
    );
    m.on_module_load("t_xp");
    let mut loaded = started(&m);
    let before = loaded.world.sheet(player()).unwrap().progression.experience;
    let (events, _) = loaded.world.step(&[]);
    assert!(xp_changes(&events).is_empty());
    assert_eq!(
        loaded.world.sheet(player()).unwrap().progression.experience,
        before
    );
    let stats = loaded.world.objects_stats();
    assert_eq!((stats.stealth_calls, stats.stealth_zero), (2, 2));
}

#[test]
fn award_stealth_xp_only_works_on_creatures() {
    let mut m = TestModule::new();
    m.script(
        "t_xp",
        vec![
            d("SetMaxStealthXP", vec![E::I(1000)]),
            d("SetCurrentStealthXP", vec![E::I(50)]),
            d("AwardStealthXP", vec![call("GetModule", vec![])]),
            d("AwardStealthXP", vec![E::Invalid]),
        ],
    );
    m.on_module_load("t_xp");
    let mut loaded = started(&m);
    let (events, _) = loaded.world.step(&[]);
    assert!(xp_changes(&events).is_empty());
    let stats = loaded.world.objects_stats();
    assert_eq!(stats.stealth_calls, 2);
    assert_eq!(stats.stealth_not_creature, 2);
    assert_eq!(stats.stealth_xp_given, 0);
}

// ---- PlayRoomAnimation -----------------------------------------------------

#[test]
fn play_room_animation_is_counted_and_the_last_animation_per_room_is_kept() {
    let mut m = TestModule::new();
    m.script(
        "t_room",
        vec![
            d("PlayRoomAnimation", vec![s("Room_A"), E::I(9)]),
            d("PlayRoomAnimation", vec![s("room_b"), E::I(2)]),
            d("PlayRoomAnimation", vec![s("ROOM_A"), E::I(4)]),
        ],
    );
    m.on_module_load("t_room");
    let mut loaded = started(&m);
    let (events, _) = loaded.world.step(&[]);
    assert!(no_fallback(&events));
    let stats = loaded.world.presentation_stats();
    assert_eq!(stats.count("room_animation"), 3);
    assert_eq!(
        stats.room_animations,
        BTreeMap::from([("room_a".to_owned(), 4), ("room_b".to_owned(), 2)])
    );
}

// ---- GetLoadFromSaveGame ---------------------------------------------------

/// The module-load script prints which way the routine answered, and asks
/// again from a delayed command.
fn load_script(m: &mut TestModule) {
    m.script(
        "syn_load",
        vec![
            St::If(
                call("GetLoadFromSaveGame", vec![]),
                vec![print("load: from a save")],
                vec![print("load: new game")],
            ),
            d(
                "DelayCommand",
                vec![
                    E::F(1.0),
                    act(vec![St::If(
                        call("GetLoadFromSaveGame", vec![]),
                        vec![print("later: from a save")],
                        vec![print("later: not from a save")],
                    )]),
                ],
            ),
        ],
    );
    m.on_module_load("syn_load");
}

#[test]
fn a_content_start_is_not_a_load_from_a_save() {
    let mut m = TestModule::new();
    load_script(&mut m);
    let mut loaded = started(&m);
    for _ in 0..80 {
        loaded.world.step(&[]);
    }
    assert_eq!(
        log(&loaded.world),
        ["load: new game", "later: not from a save"]
    );
    let stats = loaded.world.objects_stats();
    assert_eq!(
        (stats.load_from_save_reads, stats.load_from_save_true),
        (2, 0)
    );
}

fn start_from_original_save(m: &TestModule) -> SaveLoaded {
    let dir = tempfile::tempdir().unwrap();
    let path = save_common::write(dir.path(), m, true);
    let image = SaveImage::read(&OriginalSave::open(&path).unwrap()).unwrap();
    load_from_save(
        &m.manager(),
        &image,
        0,
        &LoadOptions {
            scripts: ScriptConfig {
                mode: ScriptMode::Fallback,
                ..ScriptConfig::default()
            },
        },
    )
    .unwrap()
}

#[test]
fn an_original_save_start_sees_true_during_the_module_load_tick_only() {
    let mut m = save_common::content();
    load_script(&mut m);
    let started = start_from_original_save(&m);
    let (_, world) = run_scheduled_keep(started.loaded.world, &[], 80).unwrap();
    let lines = log(&world);
    assert!(lines.contains(&"load: from a save".to_owned()), "{lines:?}");
    assert!(
        lines.contains(&"later: not from a save".to_owned()),
        "{lines:?}"
    );
    assert!(!lines.contains(&"load: new game".to_owned()));
    let stats = world.objects_stats();
    assert_eq!(
        (stats.load_from_save_reads, stats.load_from_save_true),
        (2, 1)
    );
}

fn restored_after(m: &TestModule, saved_at: u64) -> World {
    let mut world = started(m).world;
    for _ in 0..saved_at {
        world.step(&[]);
    }
    let info = SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    };
    let bytes = save_world(&world, &info).unwrap().to_bytes().unwrap();
    let save = NativeSave::parse(&bytes).unwrap();
    let mut manager = m.manager();
    let mut restored = restore_world(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: "synthetic",
            talk: None,
            module_source: None,
        },
    )
    .unwrap()
    .world;
    for _ in 0..80 {
        restored.step(&[]);
    }
    restored
}

#[test]
fn a_cotoroid_save_restored_before_its_first_tick_sees_true_in_the_load_tick() {
    let mut m = TestModule::new();
    load_script(&mut m);
    let world = restored_after(&m, 0);
    assert_eq!(log(&world), ["load: from a save", "later: not from a save"]);
}

#[test]
fn a_cotoroid_save_restored_mid_run_never_sees_true() {
    let mut m = TestModule::new();
    load_script(&mut m);
    // Saved at tick 3: the load tick is over; the delayed command runs after
    // the restore and sees FALSE.
    let world = restored_after(&m, 3);
    assert_eq!(world.objects_stats().load_from_save_true, 0);
    assert!(
        log(&world).contains(&"later: not from a save".to_owned()),
        "{:?}",
        log(&world)
    );
}

// ---- the saved stealth amount ----------------------------------------------

#[test]
fn the_stealth_amount_survives_a_save() {
    let mut m = TestModule::new();
    m.script(
        "t_set",
        vec![
            d("SetStealthXPEnabled", vec![E::I(1)]),
            d("SetMaxStealthXP", vec![E::I(1000)]),
            d("SetCurrentStealthXP", vec![E::I(70)]),
            d(
                "DelayCommand",
                vec![
                    E::F(1.0),
                    act(vec![d("AwardStealthXP", vec![call("GetFirstPC", vec![])])]),
                ],
            ),
        ],
    );
    m.on_module_load("t_set");
    let before = started(&m)
        .world
        .sheet(player())
        .unwrap()
        .progression
        .experience;
    // Saved at tick 3, before the delayed award runs; restored and run on.
    let world = restored_after(&m, 3);
    assert_eq!(
        world.sheet(player()).unwrap().progression.experience,
        before + 70
    );
}

// ---- determinism -----------------------------------------------------------

#[test]
fn the_routines_are_deterministic() {
    let build = || {
        let mut m = TestModule::new();
        m.script(
            "t_all",
            vec![
                d("SetMaxStealthXP", vec![E::I(1000)]),
                d("SetCurrentStealthXP", vec![E::I(30)]),
                d("AwardStealthXP", vec![call("GetFirstPC", vec![])]),
                d("PlayRoomAnimation", vec![s("room_a"), E::I(1)]),
                d(
                    "SetGlobalString",
                    vec![s("SYN_Text"), call("GetStringByStrRef", vec![E::I(0)])],
                ),
            ],
        );
        m.on_module_load("t_all");
        let mut loaded = started(&m);
        loaded.world.attach_talk_table(talk(&["alpha"]));
        let mut events = Vec::new();
        for _ in 0..5 {
            events.extend(loaded.world.step(&[]).0);
        }
        determinism_hash(&events, &loaded.world.snapshot()).unwrap()
    };
    assert_eq!(build(), build());
}
