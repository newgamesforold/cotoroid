// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Per-creature gait speeds from `creaturespeed.2da` through the
//! `appearance.2damoverate` column (ADR-0015 amendment 6): the
//! synthetic module's only creature (`Appearance_Type` 0) gets different
//! synthetic tables. No game content.

use std::collections::BTreeMap;
use std::sync::Arc;

use cotoroid_core::synthetic::{self, SYNTHETIC_MODULE};
use cotoroid_core::{LoadedModule, PLAYER_SPEED_MM_PER_TICK, PLAYER_WALK_MM_PER_TICK, load_module};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::EntityKind;
use cotoroid_resources::{
    MemoryProvider, ProviderKind, ResourceKey, ResourceManager, SharedProvider,
};

fn twoda(columns: &[&str], rows: &[&[&str]]) -> Vec<u8> {
    let mut t = TwoDa::new(columns.iter().map(|c| (*c).to_owned()).collect());
    for row in rows {
        t.push_row(
            row.iter()
                .map(|c| (*c != "****").then(|| (*c).to_owned()))
                .collect(),
        );
    }
    t.to_binary().unwrap()
}

/// The `creaturespeed.2da` the module is given.
const SPEEDS: &[&[&str]] = &[
    &["Normal", "normal", "1.70", "5.40"],
    &["Fast", "fast", "2.00", "6.00"],
    &["Immobile", "immobile", "0", "0"],
    &["Odd", "odd", "x", "5.40"],
];

fn load_with(moverate: &str, speeds: Option<&[&[&str]]>) -> LoadedModule {
    let mut files: BTreeMap<String, Vec<u8>> = synthetic::module_files().into_iter().collect();
    files.insert(
        "appearance.2da".into(),
        twoda(&["label", "moverate"], &[&["row0", moverate]]),
    );
    if let Some(rows) = speeds {
        files.insert(
            "creaturespeed.2da".into(),
            twoda(&["label", "2daname", "walkrate", "runrate"], rows),
        );
    }
    let mut provider = MemoryProvider::new("synthetic-gait", ProviderKind::Override);
    for (name, bytes) in files {
        provider.push(ResourceKey::parse(&name).unwrap(), bytes);
    }
    let mut layers: BTreeMap<ProviderKind, Vec<SharedProvider>> = BTreeMap::new();
    layers.insert(ProviderKind::Override, vec![Arc::new(provider)]);
    let manager = ResourceManager::from_layers(layers).unwrap();
    load_module(&manager, SYNTHETIC_MODULE, 1).unwrap()
}

/// `(walk, run)` in mm per tick of the module's creature.
fn creature_speeds(m: &LoadedModule) -> (i64, i64) {
    let view = m.world.module_view().unwrap();
    let id = view
        .entities
        .iter()
        .find(|e| e.kind == EntityKind::Creature)
        .unwrap()
        .id;
    let s = m.world.gait_speeds(id).unwrap();
    (s.walk_mm_per_tick, s.run_mm_per_tick)
}

#[test]
fn a_creature_takes_its_speeds_from_the_row_its_moverate_names() {
    // By `2daname` (case-insensitive; the load lowercases), by row number and
    // by label.
    assert_eq!(
        creature_speeds(&load_with("normal", Some(SPEEDS))),
        (28, 90)
    );
    assert_eq!(creature_speeds(&load_with("FAST", Some(SPEEDS))), (33, 100));
    assert_eq!(creature_speeds(&load_with("1", Some(SPEEDS))), (33, 100));
    let by_label: &[&[&str]] = &[&["Slow", "x", "1.25", "2.50"]];
    assert_eq!(
        creature_speeds(&load_with("slow", Some(by_label))),
        (21, 42)
    );
}

#[test]
fn missing_content_or_a_row_without_a_positive_rate_keeps_the_constants() {
    let fallback = (PLAYER_WALK_MM_PER_TICK, PLAYER_SPEED_MM_PER_TICK);
    // No creaturespeed.2da at all (a synthetic world).
    assert_eq!(creature_speeds(&load_with("normal", None)), fallback);
    // A moverate that names no row, a row number beyond the table and an
    // empty cell.
    assert_eq!(
        creature_speeds(&load_with("nothing", Some(SPEEDS))),
        fallback
    );
    assert_eq!(creature_speeds(&load_with("99", Some(SPEEDS))), fallback);
    assert_eq!(creature_speeds(&load_with("****", Some(SPEEDS))), fallback);
    // The immobile row (0 and 0) and a row with a rate that is not a number.
    assert_eq!(
        creature_speeds(&load_with("immobile", Some(SPEEDS))),
        fallback
    );
    assert_eq!(creature_speeds(&load_with("odd", Some(SPEEDS))), fallback);
}

#[test]
fn the_same_tables_give_the_same_speeds_every_load() {
    let a = creature_speeds(&load_with("normal", Some(SPEEDS)));
    let b = creature_speeds(&load_with("normal", Some(SPEEDS)));
    assert_eq!(a, b);
}

fn creature_id(m: &LoadedModule) -> cotoroid_protocol::EntityId {
    let view = m.world.module_view().unwrap();
    view.entities
        .iter()
        .find(|e| e.kind == EntityKind::Creature)
        .unwrap()
        .id
}

/// Whether the creature moved after being steered for `ticks`.
fn moved_after(mut m: LoadedModule, ticks: u32) -> bool {
    let id = creature_id(&m);
    let start = m.world.entity_position(id).unwrap();
    m.world.set_locomotion_for_test(
        id,
        cotoroid_core::Locomotion::Steer {
            heading: cotoroid_protocol::Facing(0),
            gait: cotoroid_protocol::Gait::Run,
        },
    );
    for _ in 0..ticks {
        m.world.step(&[]);
    }
    m.world.entity_position(id).unwrap() != start
}

#[test]
fn a_creature_of_an_immobile_row_never_moves_adr_0015_am_15() {
    let still = load_with("immobile", Some(SPEEDS));
    assert!(still.world.is_immobile(creature_id(&still)));
    let normal = load_with("normal", Some(SPEEDS));
    assert!(!normal.world.is_immobile(creature_id(&normal)));
    // Rows with a rate that is not zero, or no table, are not immobile.
    for rate in ["odd", "nothing", "****"] {
        let m = load_with(rate, Some(SPEEDS));
        assert!(!m.world.is_immobile(creature_id(&m)), "{rate}");
    }
    let none = load_with("immobile", None);
    assert!(!none.world.is_immobile(creature_id(&none)));
    // Steered, a creature of the normal row moves and one of the immobile row stays put.
    assert!(moved_after(load_with("normal", Some(SPEEDS)), 30));
    assert!(!moved_after(load_with("immobile", Some(SPEEDS)), 30));
}
