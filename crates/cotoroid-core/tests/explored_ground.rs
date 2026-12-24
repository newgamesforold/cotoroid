// SPDX-License-Identifier: GPL-3.0-or-later

//! Explored ground (ADR-0048): the party's standing places are recorded, kept
//! by a save, and invisible to the determinism hash.

use crate::combat_common;
use crate::scripts_common;

use combat_common::module;
use cotoroid_core::synthetic::SYNTHETIC_MODULE;
use cotoroid_core::world_save::without_debug;
use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
use cotoroid_core::{EXPLORED_CELL_MM, LoadOptions, PlayerSpec, World, load_module_with_player};
use scripts_common::TestModule;

fn world(m: &TestModule) -> World {
    load_module_with_player(
        &m.manager(),
        SYNTHETIC_MODULE,
        0,
        &LoadOptions::default(),
        &PlayerSpec {
            appearance: Some(0),
            ..PlayerSpec::default()
        },
    )
    .expect("synthetic world loads")
    .world
}

fn info() -> SaveInfo {
    SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("explored ground"),
        driver: None,
        mod_set: None,
    }
}

#[test]
fn the_party_explores_where_it_stands_and_a_save_keeps_it() {
    let m = module();
    let mut original = world(&m);
    assert!(
        original.explored_ground().is_empty(),
        "nothing before a tick"
    );
    let (_, snapshot) = original.step(&[]);
    let leader = snapshot
        .entities
        .iter()
        .find(|e| Some(e.id) == snapshot.control.leader)
        .expect("a leader");
    let cell = (
        i32::try_from(leader.position.x_mm.div_euclid(EXPLORED_CELL_MM)).unwrap(),
        i32::try_from(leader.position.y_mm.div_euclid(EXPLORED_CELL_MM)).unwrap(),
    );
    assert!(original.explored_ground().contains(&cell));

    let mut saved = save_world(&original, &info()).expect("save");
    let mut manager = m.manager();
    let mut restored = restore_world(
        &saved,
        RestoreContext {
            manager: &mut manager,
            profile: "synthetic",
            talk: None,
            module_source: None,
        },
    )
    .expect("restore")
    .world;
    assert_eq!(original.explored_ground(), restored.explored_ground());
    assert_eq!(
        without_debug(
            &save_world(&restored, &info())
                .expect("resave")
                .to_bytes()
                .unwrap()
        ),
        without_debug(&saved.to_bytes().unwrap())
    );
    assert_eq!(original.step(&[]), restored.step(&[]));
}

#[test]
fn explored_ground_is_not_in_the_snapshot() {
    let m = module();
    let mut w = world(&m);
    let (_, snapshot) = w.step(&[]);
    let text = serde_json::to_string(&snapshot).expect("json");
    assert!(!text.contains("explored"), "the snapshot names it");
}
