// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! `PlayRoomAnimation` as presentation state (ADR-0029 amendment 4): a
//! `RoomAnimation` change, the snapshot's `presentation.room_animations`, and
//! the Cotoroid save. Synthetic module, hand-assembled scripts.

use crate::save_common;

use cotoroid_core::World;
use cotoroid_core::script::ScriptMode;
use cotoroid_core::world_save::without_debug;
use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
use cotoroid_protocol::{CoreEvent, PresentationChange, RoomAnimationView};
use cotoroid_save::native::NativeSave;
use save_common::scripts_common::d;
use save_common::{E, TestModule, s};

fn calls(list: &[(&str, i32)]) -> World {
    let mut m = TestModule::new();
    m.script(
        "t_room",
        list.iter()
            .map(|(room, n)| d("PlayRoomAnimation", vec![s(room), E::I(*n)]))
            .collect(),
    );
    m.on_module_load("t_room");
    m.load(ScriptMode::Strict).world
}

fn changes(events: &[CoreEvent]) -> Vec<(String, i32)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::Presentation {
                change: PresentationChange::RoomAnimation { room, animation },
                ..
            } => Some((room.clone(), *animation)),
            _ => None,
        })
        .collect()
}

fn view(w: &World) -> Vec<(String, i32)> {
    w.snapshot()
        .presentation
        .room_animations
        .iter()
        .map(|RoomAnimationView { room, animation }| (room.clone(), *animation))
        .collect()
}

#[test]
fn the_call_emits_a_change_and_the_snapshot_lists_the_room() {
    let mut w = calls(&[("Room_A", 3)]);
    let (events, _) = w.step(&[]);
    assert_eq!(changes(&events), [("room_a".to_owned(), 3)]);
    assert_eq!(view(&w), [("room_a".to_owned(), 3)]);
}

#[test]
fn a_second_call_on_the_same_room_replaces_the_loop() {
    let mut w = calls(&[("room_a", 3), ("ROOM_A", 5)]);
    let (events, _) = w.step(&[]);
    assert_eq!(
        changes(&events),
        [("room_a".to_owned(), 3), ("room_a".to_owned(), 5)]
    );
    assert_eq!(view(&w), [("room_a".to_owned(), 5)]);
}

#[test]
fn rooms_are_listed_in_name_order() {
    let mut w = calls(&[("room_b", 2), ("room_a", 7)]);
    w.step(&[]);
    assert_eq!(
        view(&w),
        [("room_a".to_owned(), 7), ("room_b".to_owned(), 2)]
    );
}

#[test]
fn an_animation_outside_1_to_20_or_an_empty_room_is_counted_not_stored() {
    let mut w = calls(&[("room_a", 0), ("room_a", 21), ("room_a", -4), ("", 3)]);
    let (events, _) = w.step(&[]);
    assert!(changes(&events).is_empty());
    assert!(view(&w).is_empty());
    let stats = w.presentation_stats();
    assert_eq!(stats.count("room_animation"), 4);
    assert_eq!(stats.count("ignored_room_animation"), 4);
}

fn save_bytes(w: &World) -> Vec<u8> {
    let info = SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    };
    save_world(w, &info).unwrap().to_bytes().unwrap()
}

fn restore(m: &mut TestModule, bytes: &[u8]) -> World {
    let save = NativeSave::parse(bytes).unwrap();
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
    .unwrap()
    .world
}

fn room_module(list: &[(&str, i32)]) -> TestModule {
    let mut m = TestModule::new();
    m.script(
        "t_room",
        list.iter()
            .map(|(room, n)| d("PlayRoomAnimation", vec![s(room), E::I(*n)]))
            .collect(),
    );
    m.on_module_load("t_room");
    m
}

#[test]
fn the_state_survives_a_save_byte_for_byte() {
    let mut m = room_module(&[("room_a", 3), ("room_b", 10)]);
    let mut w = m.load(ScriptMode::Strict).world;
    w.step(&[]);
    w.step(&[]);
    let bytes = save_bytes(&w);
    let mut restored = restore(&mut m, &bytes);
    assert_eq!(view(&restored), view(&w));
    assert_eq!(view(&restored).len(), 2);
    assert_eq!(without_debug(&save_bytes(&restored)), without_debug(&bytes));
    // And they go on identically.
    let (a, _) = w.step(&[]);
    let (b, _) = restored.step(&[]);
    assert_eq!(a, b);
}

#[test]
fn a_save_without_room_loops_does_not_carry_the_field_and_loads() {
    let mut m = TestModule::new();
    let mut w = m.load(ScriptMode::Strict).world;
    w.step(&[]);
    let bytes = save_bytes(&w);
    let needle = b"room_animations";
    assert!(!bytes.windows(needle.len()).any(|win| win == needle));
    let restored = restore(&mut m, &bytes);
    assert!(view(&restored).is_empty());
    assert_eq!(without_debug(&save_bytes(&restored)), without_debug(&bytes));
}
