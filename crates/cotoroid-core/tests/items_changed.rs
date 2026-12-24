// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! `CoreEvent::ItemsChanged` (ADR-0025 amendment 17): the tick's last event
//! names every holder whose items changed in it, by any path, including the
//! script routines that have no event of their own (`SetItemStackSize`,
//! `DestroyObject` on an item, `CreateItemOnObject`). A tick that changes no
//! item has none, and changes made while a world loads are not reported.

use crate::interact_common;
use crate::scripts_common;

use cotoroid_core::World;
use cotoroid_protocol::{CoreEvent, EntityId};

use interact_common::*;
use items_common::*;
use scripts_common::{E, St, act, call, d, s, tag};

use crate::items_common;

fn creature_tag() -> E {
    tag("SYN_CREATURE")
}

fn creature_medpac() -> E {
    call("GetItemPossessedBy", vec![creature_tag(), s("syn_medpac")])
}

/// A module whose load script runs `body` one second later, so the change
/// lands in a step and not in the load.
fn world_with_delayed(body: Vec<St>) -> World {
    let mut m = items_module();
    m.script(
        "syn_later",
        vec![d("DelayCommand", vec![E::F(1.0), act(body)])],
    )
    .on_module_load("syn_later");
    load(&m)
}

/// The `ItemsChanged` events of `events` as `(tick, holders)`.
fn changes(events: &[CoreEvent]) -> Vec<(u64, Vec<EntityId>)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::ItemsChanged { tick, holders } => Some((tick.0, holders.clone())),
            _ => None,
        })
        .collect()
}

/// Steps until a tick reports a change (at most `limit` ticks); returns that
/// tick's events.
fn until_change(w: &mut World, limit: u64) -> Vec<CoreEvent> {
    for _ in 0..limit {
        let (events, _) = w.step(&[]);
        if !changes(&events).is_empty() {
            return events;
        }
    }
    panic!("no ItemsChanged within {limit} ticks");
}

fn medpac_stack(w: &World, owner: EntityId) -> Option<u32> {
    w.inventory_of(owner)
        .iter()
        .filter_map(|id| w.item(*id))
        .find(|i| i.base_item == MEDPAC)
        .map(|i| i.stack_size)
}

#[test]
fn a_script_stack_change_names_its_holder_as_the_ticks_last_event() {
    let mut w = world_with_delayed(vec![d(
        "SetItemStackSize",
        vec![creature_medpac(), E::I(2)],
    )]);
    let before = medpac_stack(&w, creature());
    let events = until_change(&mut w, 200);
    assert_eq!(
        changes(&events)
            .into_iter()
            .map(|(_, h)| h)
            .collect::<Vec<_>>(),
        vec![vec![creature()]]
    );
    assert!(
        matches!(events.last(), Some(CoreEvent::ItemsChanged { .. })),
        "the last event of the tick"
    );
    assert_ne!(before, Some(2));
    assert_eq!(medpac_stack(&w, creature()), Some(2));
}

#[test]
fn destroying_an_item_by_script_names_its_holder() {
    let mut w = world_with_delayed(vec![d("DestroyObject", vec![creature_medpac()])]);
    assert!(medpac_stack(&w, creature()).is_some());
    let events = until_change(&mut w, 200);
    assert_eq!(changes(&events)[0].1, vec![creature()]);
    assert_eq!(medpac_stack(&w, creature()), None);
}

#[test]
fn creating_an_item_by_script_names_the_new_holder() {
    let mut w = world_with_delayed(vec![d(
        "CreateItemOnObject",
        vec![s("syn_blaster"), call("GetFirstPC", vec![]), E::I(1)],
    )]);
    let events = until_change(&mut w, 200);
    assert_eq!(changes(&events)[0].1, vec![player()]);
}

#[test]
fn quiet_ticks_and_the_load_report_no_change() {
    let mut w = load(&items_module());
    // The load placed every item; none of it is reported.
    assert!(changes(&idle(&mut w, 30)).is_empty());
}
