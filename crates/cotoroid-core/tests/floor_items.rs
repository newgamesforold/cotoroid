// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! `CreateItemOnFloor` (ADR-0025 amendment 5, `specs/items.md` section 11)
//! on the synthetic module: the container the item lies in, the existing
//! interaction and take paths, the container going away when emptied, a
//! refused template, and the model of the descriptor. Nothing here comes from
//! game content.

use crate::interact_common;
use crate::items_common;
use crate::scripts_common;

use cotoroid_core::items::ItemLocation;
use cotoroid_core::{World, determinism_hash};
use cotoroid_formats::gff::Value;
use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::{
    CommandOutcome, CoreCommand, CoreEvent, EntityId, EntityKind, ItemId, QueueMode,
};

use interact_common::*;
use items_common::*;
use scripts_common::{E, St, TestModule, call, d, h, s};

/// `CreateItemOnFloor(template, GetLocation(player), 1)`.
fn floor_call(template: &str) -> E {
    call(
        "CreateItemOnFloor",
        vec![
            s(template),
            call("GetLocation", vec![call("GetFirstPC", vec![])]),
            E::I(1),
        ],
    )
}

fn module_making(body: Vec<St>) -> TestModule {
    let mut m = items_module();
    m.script("t_floor", body);
    m.on_module_load("t_floor");
    m
}

fn created(events: &[CoreEvent]) -> Vec<EntityId> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::ObjectCreated { descriptor, .. } => Some(descriptor.id),
            _ => None,
        })
        .collect()
}

/// Steps `n` ticks and returns every event.
fn run_events(w: &mut World, n: u64) -> Vec<CoreEvent> {
    let mut out = Vec::new();
    for _ in 0..n {
        out.extend(w.step(&[]).0);
    }
    out
}

fn items_in(w: &World, owner: EntityId) -> Vec<ItemId> {
    w.inventory_view(owner).iter().map(|i| i.item).collect()
}

#[test]
fn a_world_that_never_calls_it_makes_no_floor_item() {
    let m = module_making(vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(1)])]);
    let mut w = load(&m);
    let events = run_events(&mut w, 3);
    assert!(created(&events).is_empty());
    assert!(w.created_objects().is_empty());
    assert_eq!(w.item_stats().floor_created, 0);
}

#[test]
fn create_item_on_floor_makes_a_placeable_container_with_the_item() {
    let m = module_making(vec![d(
        "SetGlobalNumber",
        vec![
            s("syn_num"),
            call("GetBaseItemType", vec![floor_call("syn_great")]),
        ],
    )]);
    let mut w = load(&m);
    let events = run_events(&mut w, 3);
    let made = created(&events);
    assert_eq!(made.len(), 1, "one ObjectCreated");
    let floor = made[0];
    assert!(w.is_floor_item(floor));
    // The routine answered the item: its base item.
    assert_eq!(num(&w, "syn_num"), Some(GREAT as i8));
    // The container: a placeable, useable, with an inventory, at the place.
    assert_eq!(
        w.snapshot()
            .entities
            .iter()
            .find(|e| e.id == floor)
            .unwrap()
            .kind,
        EntityKind::Placeable
    );
    let data = w.interactable(floor).unwrap();
    assert!(data.useable && data.has_inventory && !data.open);
    assert_eq!(
        w.placement(floor).unwrap().0,
        w.placement(player()).unwrap().0
    );
    // It holds exactly the item, in its place.
    let held = w.inventory_of(floor);
    assert_eq!(held.len(), 1);
    assert_eq!(
        w.item(held[0]).map(|i| i.location),
        Some(ItemLocation::Inventory(floor))
    );
    assert_eq!(w.inventory_view(floor)[0].base_item, GREAT);
    // A frontend can describe it; the record is the world's.
    let descriptor = w.descriptor_of(floor).unwrap();
    assert_eq!(descriptor.kind, EntityKind::Placeable);
    assert_eq!(w.created_objects().len(), 1);
    assert_eq!(w.item_stats().floor_created, 1);
    assert_eq!(w.item_stats().floor_refused, 0);
}

#[test]
fn a_template_the_world_does_not_have_makes_nothing() {
    let m = module_making(vec![d(
        "SetGlobalNumber",
        vec![
            s("syn_num"),
            call("GetBaseItemType", vec![floor_call("syn_missing")]),
        ],
    )]);
    let mut w = load(&m);
    let events = run_events(&mut w, 3);
    assert!(created(&events).is_empty());
    assert!(w.created_objects().is_empty());
    assert_eq!(w.item_stats().floor_refused, 1);
    assert_eq!(w.item_stats().floor_created, 0);
}

#[test]
fn the_player_opens_the_floor_container_takes_the_item_and_it_goes_away() {
    let m = module_making(vec![d(
        "CreateItemOnFloor",
        vec![
            s("syn_great"),
            call("GetLocation", vec![call("GetFirstPC", vec![])]),
            E::I(1),
        ],
    )]);
    let mut w = load(&m);
    let events = run_events(&mut w, 3);
    let floor = created(&events)[0];
    // The existing path: an Interact opens it (and records the contents).
    let (first, _) = w.step(&[cmd(1, interact(floor, QueueMode::Replace))]);
    let action = queued_action(&first, 1).expect("accepted");
    let mut opened = first;
    opened.extend(until_outcome(&mut w, action, 3_000));
    assert!(opened.iter().any(|e| matches!(
        e,
        CoreEvent::ContainerOpened { container, items, .. } if *container == floor && items.len() == 1
    )));
    let item = items_in(&w, floor)[0];
    // The existing take command moves it into the leader's pack.
    let (events, _) = w.step(&[cmd(
        2,
        CoreCommand::TakeItem {
            actor: player(),
            container: floor,
            item,
        },
    )]);
    assert_eq!(
        outcome(&events, 2),
        Some(CommandOutcome::Accepted { action: None })
    );
    assert_eq!(
        w.inventory_view(player())
            .iter()
            .filter(|i| i.base_item == GREAT)
            .count(),
        1
    );
    // The next tick's floor-item phase destroys the empty container (the
    // phase also runs after the commands of the very tick).
    let later = run_events(&mut w, 2);
    let gone = events
        .iter()
        .chain(later.iter())
        .any(|e| matches!(e, CoreEvent::EntityDestroyed { entity, .. } if *entity == floor));
    assert!(gone, "the empty container was destroyed");
    assert!(!w.contains(floor));
    assert_eq!(w.item_stats().floor_emptied, 1);
}

#[test]
fn destroying_the_item_removes_its_container() {
    let m = module_making(vec![d(
        "DelayCommand",
        vec![
            E::F(1.0),
            scripts_common::act(vec![d("DestroyObject", vec![floor_call("syn_great")])]),
        ],
    )]);
    let mut w = load(&m);
    let events = run_events(&mut w, 70);
    let floor = created(&events)[0];
    assert!(!w.contains(floor), "item destroyed, container swept");
    assert_eq!(w.item_stats().floor_emptied, 1);
}

#[test]
fn a_floor_item_world_is_deterministic() {
    let m = module_making(vec![d(
        "CreateItemOnFloor",
        vec![
            s("syn_great"),
            call("GetLocation", vec![call("GetFirstPC", vec![])]),
            E::I(1),
        ],
    )]);
    let hashes = || -> Vec<String> {
        let mut w = load(&m);
        (0..120)
            .map(|_| {
                let (events, snapshot) = w.step(&[]);
                determinism_hash(&events, &snapshot).unwrap()
            })
            .collect()
    };
    assert_eq!(hashes(), hashes());
}

/// `baseitems.2da` with an `itemclass` column on the great sword's row.
fn baseitems_with_class() -> Vec<u8> {
    let plain = TwoDa::parse(&baseitems()).unwrap();
    let mut cols = plain.columns.clone();
    cols.push("itemclass".to_owned());
    let mut t = TwoDa::new(cols);
    for (i, row) in plain.rows.iter().enumerate() {
        let mut cells = row.cells.clone();
        cells.push((i == GREAT as usize).then(|| "syn_cls".to_owned()));
        t.push_row(cells);
    }
    t.to_binary().unwrap()
}

#[test]
fn the_descriptor_names_the_model_of_the_item_class() {
    let mut m = module_making(vec![d(
        "CreateItemOnFloor",
        vec![
            s("syn_great"),
            call("GetLocation", vec![call("GetFirstPC", vec![])]),
            E::I(1),
        ],
    )]);
    m.file("baseitems.2da", baseitems_with_class());
    m.file(
        "syn_great.uti",
        uti(
            "syn_great",
            vec![
                ("BaseItem", Value::Int(GREAT)),
                ("Tag", tag_of("syn_great")),
                ("ModelVariation", Value::Byte(2)),
            ],
        ),
    );
    let mut w = load(&m);
    let events = run_events(&mut w, 3);
    let floor = created(&events)[0];
    assert_eq!(
        w.descriptor_of(floor).unwrap().model.as_deref(),
        Some("syn_cls_002")
    );
    let _ = h::PLAYER;
}

/// `CreateObject(OBJECT_TYPE_ITEM, template, GetLocation(player), 0)`.
fn create_object_item(template: &str) -> E {
    call(
        "CreateObject",
        vec![
            E::I(2),
            s(template),
            call("GetLocation", vec![call("GetFirstPC", vec![])]),
            E::I(0),
        ],
    )
}

#[test]
fn create_object_of_the_item_type_makes_a_floor_item_and_answers_it() {
    let m = module_making(vec![d(
        "SetGlobalNumber",
        vec![
            s("syn_num"),
            call("GetBaseItemType", vec![create_object_item("syn_great")]),
        ],
    )]);
    let mut w = load(&m);
    let events = run_events(&mut w, 3);
    let made = created(&events);
    assert_eq!(made.len(), 1, "one ObjectCreated");
    assert!(w.is_floor_item(made[0]));
    // The template was read at load from the constant site, and the
    // routine answered the item.
    assert_eq!(num(&w, "syn_num"), Some(GREAT as i8));
    assert_eq!(w.inventory_view(made[0])[0].base_item, GREAT);
    assert_eq!(w.item_stats().floor_created, 1);
    let stats = w.objects_stats();
    assert_eq!(stats.created["item"], 1);
    assert_eq!(stats.created_by_template["syn_great"], 1);
    assert!(stats.refused.is_empty());
}

#[test]
fn create_object_of_an_item_the_world_does_not_have_is_counted_by_name() {
    let m = module_making(vec![d(
        "SetGlobalNumber",
        vec![
            s("syn_num"),
            call("GetIsObjectValid", vec![create_object_item("syn_missing")]),
        ],
    )]);
    let mut w = load(&m);
    let events = run_events(&mut w, 3);
    assert!(created(&events).is_empty());
    assert_eq!(num(&w, "syn_num"), Some(0));
    assert_eq!(w.objects_stats().refused["not_in_catalog:syn_missing"], 1);
}
