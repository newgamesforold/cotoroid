// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! The influence notice and `SuppressStatusSummaryEntry` (ADR-0066, protocol v46): `CoreEvent::InfluenceChanged`, the counter a
//! script raises to hold notices back, and its saved state. Synthetic
//! content only.

use crate::combat_common::{self, idle};
use crate::k2_common::K2Module;
use crate::party_common;
use crate::scripts_common::{E, TestModule, act, d};

use cotoroid_core::World;
use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
use cotoroid_protocol::{CoreEvent, EntityId};
use cotoroid_resources::GameId;
use cotoroid_save::native::NativeSave;

fn base() -> TestModule {
    let mut m = combat_common::module();
    m.with_k2_nss();
    m
}

fn changes(events: &[CoreEvent]) -> Vec<(i32, Option<EntityId>, i32, i32)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::InfluenceChanged {
                npc,
                creature,
                influence,
                change,
                ..
            } => Some((*npc, *creature, *influence, *change)),
            _ => None,
        })
        .collect()
}

fn step(w: &mut World) -> Vec<CoreEvent> {
    w.step(&[]).0
}

fn round_trip(w: &World, m: &TestModule) -> World {
    let info = SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    };
    let bytes = save_world(w, &info).unwrap().to_bytes().unwrap();
    let save = NativeSave::parse(&bytes).unwrap();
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

/// Runs `ticks` steps and keeps the influence changes sent.
fn changes_over(w: &mut World, ticks: u32) -> Vec<(i32, Option<EntityId>, i32, i32)> {
    let mut all = Vec::new();
    for _ in 0..ticks {
        all.extend(changes(&step(w)));
    }
    all
}

#[test]
fn a_change_sends_the_new_value_and_the_difference_inf_4_adr0066() {
    let mut m = base();
    m.k2_script(
        "k2_load",
        vec![
            d("SetInfluence", vec![E::I(3), E::I(70)]), // -1 -> 70
            d("SetInfluence", vec![E::I(3), E::I(70)]), // no change: no event
            d("SetInfluence", vec![E::I(3), E::I(60)]),
            d("ModifyInfluence", vec![E::I(3), E::I(15)]),
            d("ModifyInfluence", vec![E::I(5), E::I(0)]), // stored 50, no notice
        ],
    );
    m.on_module_load("k2_load");
    let mut w = combat_common::load(&m, 1);
    let got = changes_over(&mut w, 4);
    assert_eq!(
        got,
        vec![(3, None, 70, 71), (3, None, 60, -10), (3, None, 75, 15)]
    );
    assert!(w.scripts().unwrap().stats.aborted.is_empty());
    // The counters still count what was due.
    let s = w.party().stats();
    assert_eq!((s.influence_gained, s.influence_lost), (2, 1));
    assert_eq!(s.influence_suppressed, 0);
}

#[test]
fn the_event_names_the_companions_creature_when_it_is_in_the_world() {
    let mut m = party_common::module();
    party_common::add_creature(&mut m, "KREIA", [3.0, 2.0, 0.0]);
    m.with_k2_nss();
    m.k2_script(
        "k2_later",
        vec![d(
            "DelayCommand",
            vec![
                E::F(0.5),
                act(vec![
                    d("SetInfluence", vec![E::I(3), E::I(80)]),
                    d("SetInfluence", vec![E::I(7), E::I(40)]), // no creature for it
                ]),
            ],
        )],
    );
    m.on_module_load("k2_later");
    let mut w = party_common::load(&m);
    w.set_game_for_test(GameId::K2);
    let kreia = party_common::by_tag(&w, "KREIA");
    w.party_add_member(3, kreia).expect("joins");
    let got = changes_over(&mut w, 40);
    assert_eq!(got, vec![(3, Some(kreia), 80, 81), (7, None, 40, 41)]);
}

#[test]
fn suppressed_notices_are_used_up_one_at_a_time_inf_4_adr0066() {
    let mut m = base();
    m.k2_script(
        "k2_load",
        vec![
            d("SuppressStatusSummaryEntry", vec![E::I(2)]),
            d("SetInfluence", vec![E::I(1), E::I(10)]), // suppressed
            d("SetInfluence", vec![E::I(1), E::I(10)]), // no change: uses none up
            d("ModifyInfluence", vec![E::I(1), E::I(5)]), // suppressed
            d("ModifyInfluence", vec![E::I(1), E::I(5)]), // sent
        ],
    );
    m.on_module_load("k2_load");
    let mut w = combat_common::load(&m, 1);
    assert_eq!(changes_over(&mut w, 4), vec![(1, None, 20, 5)]);
    assert_eq!(w.status_summary_suppressed(), 0);
    let s = w.party().stats();
    assert_eq!(s.influence_suppressed, 2);
    // Gained is still counted for every change due.
    assert_eq!(s.influence_gained, 3);
    // A count of 0 or less changes nothing; counts add up.
    w.suppress_status_summary(0);
    w.suppress_status_summary(-4);
    assert_eq!(w.status_summary_suppressed(), 0);
    w.suppress_status_summary(1);
    w.suppress_status_summary(2);
    assert_eq!(w.status_summary_suppressed(), 3);
}

#[test]
fn the_routine_raises_the_counter_and_ignores_a_count_below_one_inf_4_adr0066() {
    let mut m = base();
    m.k2_script(
        "k2_load",
        vec![
            d("SuppressStatusSummaryEntry", vec![]),
            d("SuppressStatusSummaryEntry", vec![E::I(2)]),
            d("SuppressStatusSummaryEntry", vec![E::I(0)]),
            d("SuppressStatusSummaryEntry", vec![E::I(-5)]),
            d("SetInfluence", vec![E::I(2), E::I(30)]),
        ],
    );
    m.on_module_load("k2_load");
    let mut w = combat_common::load(&m, 1);
    let events = w.step(&[]).0;
    idle(&mut w, 2);
    assert!(w.scripts().unwrap().stats.aborted.is_empty());
    // 1 + 2 held back, one used by the SetInfluence of the load script.
    assert_eq!(w.status_summary_suppressed(), 2);
    assert!(changes(&events).is_empty());
    assert_eq!(w.influence(2), Some(30));
    assert_eq!(
        w.party()
            .stats()
            .routine_defaults
            .get("SuppressStatusSummaryEntry"),
        Some(&2)
    );
}

#[test]
fn the_counter_is_saved_while_above_zero_and_kept_across_a_restore_inf_4_adr0066() {
    let m = base();
    let mut w = combat_common::load(&m, 1);
    let json = serde_json::to_value(w.party()).unwrap();
    assert!(json.get("status_summary_suppressed").is_none(), "{json}");
    w.suppress_status_summary(3);
    let json = serde_json::to_value(w.party()).unwrap();
    assert_eq!(json["status_summary_suppressed"], 3);
    let mut back = round_trip(&w, &m);
    assert_eq!(back.status_summary_suppressed(), 3);
    // It still holds notices back after the restore: a notice due uses one.
    back.set_influence(0, 10);
    assert_eq!(back.status_summary_suppressed(), 2);
    assert!(changes(&step(&mut back)).is_empty());
}
