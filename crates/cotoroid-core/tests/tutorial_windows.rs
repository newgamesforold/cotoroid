// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! `ShowTutorialWindow` pops a window up once (ADR-0029 amendment 6): the
//! record of windows shown is saved, so a window does not come back after a
//! load. Synthetic module, hand-assembled scripts.

use crate::save_common;

use cotoroid_core::World;
use cotoroid_core::script::ScriptMode;
use cotoroid_core::world_save::without_debug;
use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
use cotoroid_protocol::{CoreEvent, PresentationChange};
use cotoroid_save::native::NativeSave;
use save_common::scripts_common::d;
use save_common::{E, TestModule};

fn module(windows: &[i32]) -> TestModule {
    let mut m = TestModule::new();
    m.script(
        "t_tut",
        windows
            .iter()
            .map(|n| d("ShowTutorialWindow", vec![E::I(*n)]))
            .collect(),
    );
    m.on_module_load("t_tut");
    m
}

fn shown(events: &[CoreEvent]) -> Vec<i32> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::Presentation {
                change: PresentationChange::TutorialWindow { window },
                ..
            } => Some(*window),
            _ => None,
        })
        .collect()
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

#[test]
fn a_window_does_not_come_back_after_a_load() {
    let mut m = module(&[1]);
    let mut w = m.load(ScriptMode::Strict).world;
    let (events, _) = w.step(&[]);
    assert_eq!(shown(&events), [1]);
    let bytes = save_bytes(&w);
    let restored = restore(&mut m, &bytes);
    assert_eq!(
        restored
            .presentation()
            .tutorial_shown
            .iter()
            .copied()
            .collect::<Vec<_>>(),
        [1]
    );
    assert_eq!(without_debug(&save_bytes(&restored)), without_debug(&bytes));
}

#[test]
fn a_save_without_a_window_does_not_carry_the_field() {
    let mut m = module(&[]);
    let mut w = m.load(ScriptMode::Strict).world;
    w.step(&[]);
    let bytes = save_bytes(&w);
    let needle = b"tutorial_shown";
    assert!(!bytes.windows(needle.len()).any(|win| win == needle));
    assert!(
        restore(&mut m, &bytes)
            .presentation()
            .tutorial_shown
            .is_empty()
    );
}
