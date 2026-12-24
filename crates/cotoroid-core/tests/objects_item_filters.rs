// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! `OBJECT_TYPE_ITEM` in the object-type filters of `GetFirstObjectInShape`
//! / `GetNextObjectInShape`, `GetFirstObjectInArea` / `GetNextObjectInArea`
//! and `GetNearestObject`: items lying on the floor match, items in a pack or
//! an ordinary container never do. Synthetic module and hand-assembled
//! scripts; nothing here comes from game content.

use crate::interact_common;
use crate::items_common;
use crate::perception_common;
use crate::scripts_common;

use items_common::{CLAW, GREAT, items_module};
use perception_common::{pc, probe};
use scripts_common::{E, St, call, d, s};

const CREATURES: i32 = 1;
const ITEMS: i32 = 2;
const ALL: i32 = 32767;
const SPHERE: i32 = 4;

fn loc(x: f32, y: f32, z: f32) -> E {
    call("Location", vec![E::V(x, y, z), E::F(0.0)])
}

/// Creates `template` on the floor at `(x, y, 0)`; evaluates to its base item.
fn floor(template: &str, x: f32, y: f32) -> E {
    base(call(
        "CreateItemOnFloor",
        vec![s(template), loc(x, y, 0.0), E::I(1)],
    ))
}

fn base(o: E) -> E {
    call("GetBaseItemType", vec![o])
}

fn valid(o: E) -> E {
    call("GetIsObjectValid", vec![o])
}

fn sphere_first(at: (f32, f32), size: f32, filter: i32) -> E {
    call(
        "GetFirstObjectInShape",
        vec![
            E::I(SPHERE),
            E::F(size),
            loc(at.0, at.1, 0.0),
            E::I(0),
            E::I(filter),
            E::V(0.0, 0.0, 0.0),
        ],
    )
}

fn sphere_next(at: (f32, f32), size: f32, filter: i32) -> E {
    call(
        "GetNextObjectInShape",
        vec![
            E::I(SPHERE),
            E::F(size),
            loc(at.0, at.1, 0.0),
            E::I(0),
            E::I(filter),
            E::V(0.0, 0.0, 0.0),
        ],
    )
}

fn area_first(filter: i32) -> E {
    call("GetFirstObjectInArea", vec![E::Invalid, E::I(filter)])
}

fn area_next(filter: i32) -> E {
    call("GetNextObjectInArea", vec![E::Invalid, E::I(filter)])
}

fn nearest(filter: i32, nth: i32) -> E {
    call("GetNearestObject", vec![E::I(filter), pc(), E::I(nth)])
}

#[test]
fn the_item_bit_alone_finds_a_floor_item_in_a_sphere_and_not_one_outside() {
    let mut m = items_module();
    let (_, n) = probe(
        &mut m,
        vec![
            floor("syn_great", 3.0, 6.0),
            floor("syn_claw", 3.0, 9.0),
            // Around the first item: it, then nothing (the claw is 3 m away).
            valid(sphere_first((3.0, 6.0), 1.0, ITEMS)),
            base(sphere_first((3.0, 6.0), 1.0, ITEMS)),
            valid(sphere_next((3.0, 6.0), 1.0, ITEMS)),
            // Around nothing.
            valid(sphere_first((20.0, 20.0), 1.0, ITEMS)),
            // Wide enough for both: nearest first, then the other.
            base(sphere_first((3.0, 6.5), 5.0, ITEMS)),
            base(sphere_next((3.0, 6.5), 5.0, ITEMS)),
        ],
    );
    assert_eq!(n[0], GREAT as i8);
    assert_eq!(n[1], CLAW as i8);
    assert_eq!(n[2], 1);
    assert_eq!(n[3], GREAT as i8);
    assert_eq!(n[4], 0, "the claw lies outside the sphere");
    assert_eq!(n[5], 0);
    assert_eq!((n[6], n[7]), (GREAT as i8, CLAW as i8));
}

#[test]
fn the_creature_only_filter_skips_items() {
    let mut m = items_module();
    let (_, n) = probe(
        &mut m,
        vec![
            floor("syn_great", 3.0, 6.0),
            valid(sphere_first((3.0, 6.0), 1.0, CREATURES)),
            valid(sphere_first((3.0, 6.0), 1.0, CREATURES | 8)),
            // The same place with the item bit does find it.
            valid(sphere_first((3.0, 6.0), 1.0, ITEMS)),
        ],
    );
    assert_eq!(&n[1..], &[0, 0, 1]);
}

/// `SetLocalNumber(<holder>, slot % 8, value)`: the module for slots 0-7, the
/// first PC for 8-15, and so on (a holder keeps eight numbers).
fn record(slot: i32, value: E) -> St {
    let holder = match slot / 8 {
        0 => call("GetModule", vec![]),
        1 => pc(),
        2 => call("GetObjectByTag", vec![s("SYN_CREATURE")]),
        _ => call("GetObjectByTag", vec![s("SYN_DOOR")]),
    };
    d("SetLocalNumber", vec![holder, E::I(slot % 8), value])
}

fn slot_value(world: &cotoroid_core::World, slot: i32) -> i8 {
    let st = world.scripts().unwrap();
    let locals = match slot / 8 {
        0 => &st.module.locals,
        1 => &st.objects[&interact_common::player()].locals,
        2 => &st.objects[&perception_common::by_tag(world, "SYN_CREATURE")].locals,
        _ => &st.objects[&perception_common::by_tag(world, "SYN_DOOR")].locals,
    };
    locals
        .numbers
        .get(&u8::try_from(slot % 8).unwrap())
        .copied()
        .unwrap_or(0)
}

#[test]
fn all_types_in_an_area_iteration_yield_the_entities_then_the_floor_items() {
    const STEPS: i32 = 30;
    let mut m = items_module();
    // The base item of each answer, one slot per step (entities answer a
    // value other than 4 and 5 or none; the end answers none).
    let mut body = vec![
        St::Do(floor("syn_great", 3.0, 6.0)),
        St::Do(floor("syn_claw", 3.0, 9.0)),
        St::Local(area_first(ALL)),
    ];
    for k in 0..STEPS {
        body.push(record(k, base(E::Var(usize::try_from(k).unwrap()))));
        body.push(St::Local(area_next(ALL)));
    }
    m.script("t_walk", body);
    m.on_module_load("t_walk");
    let mut loaded = perception_common::load(&m);
    perception_common::run(&mut loaded.world, 2);
    let seen: Vec<i8> = (0..STEPS).map(|k| slot_value(&loaded.world, k)).collect();
    let great = seen.iter().position(|b| *b == GREAT as i8).unwrap();
    // The two items come together, the great one then the claw (handle order) ...
    assert_eq!(seen[great + 1], CLAW as i8);
    // ... after every entity of the area, and nothing follows them.
    assert!(great >= 5, "entities first: {great}");
    assert!(seen[..great].iter().all(|b| *b != CLAW as i8));
    assert!(
        seen[great + 2..]
            .iter()
            .all(|b| *b != GREAT as i8 && *b != CLAW as i8)
    );
    assert!(
        great + 2 < STEPS as usize,
        "the walk must run past the items"
    );
}

#[test]
fn the_item_bit_in_an_area_iteration_lists_floor_items_never_pack_items() {
    // The module's creature carries a sword and a medpac and its container a
    // blaster and medpacs; none of that is on the floor.
    let mut m = items_module();
    let (_, n) = probe(&mut m, vec![valid(area_first(ITEMS))]);
    assert_eq!(n[0], 0);
    let mut m = items_module();
    let (_, n) = probe(
        &mut m,
        vec![
            floor("syn_great", 3.0, 6.0),
            base(area_first(ITEMS)),
            valid(area_next(ITEMS)),
        ],
    );
    assert_eq!(&n[1..], &[GREAT as i8, 0]);
}

#[test]
fn get_nearest_object_ranks_floor_items_with_the_entities() {
    let mut m = items_module();
    let (_, n) = probe(
        &mut m,
        vec![
            floor("syn_claw", 3.0, 9.0),
            floor("syn_great", 3.0, 6.0),
            base(nearest(ITEMS, 1)),
            base(nearest(ITEMS, 2)),
            valid(nearest(ITEMS, 3)),
            // On top of the player: the great item's own container (an
            // entity) is at the same distance and ranks first, the item next.
            floor("syn_blaster", 0.5, 1.5),
            base(nearest(ALL, 2)),
            base(nearest(ITEMS, 1)),
        ],
    );
    assert_eq!((n[2], n[3], n[4]), (GREAT as i8, CLAW as i8, 0));
    assert_eq!(n[6], 1, "the blaster (base 1) is the second of ALL");
    assert_eq!(n[7], 1, "and the nearest item");
}

#[test]
fn a_floor_item_destroyed_mid_iteration_is_skipped_without_a_panic() {
    let mut m = items_module();
    m.script(
        "t_gone",
        vec![
            St::Local(call(
                "CreateItemOnFloor",
                vec![s("syn_great"), loc(3.0, 6.0, 0.0), E::I(1)],
            )),
            St::Local(call(
                "CreateItemOnFloor",
                vec![s("syn_claw"), loc(3.0, 9.0, 0.0), E::I(1)],
            )),
            St::Local(area_first(ITEMS)),
            record(0, base(E::Var(2))),
            d("DestroyObject", vec![E::Var(1)]),
            record(1, valid(area_next(ITEMS))),
            St::Local(sphere_first((3.0, 6.0), 1.0, ITEMS)),
            d("DestroyObject", vec![E::Var(0)]),
            record(2, valid(sphere_next((3.0, 6.0), 1.0, ITEMS))),
        ],
    );
    m.on_module_load("t_gone");
    let mut loaded = perception_common::load(&m);
    perception_common::run(&mut loaded.world, 3);
    let n: Vec<i8> = (0..3).map(|i| slot_value(&loaded.world, i)).collect();
    assert_eq!(n[0], GREAT as i8);
    assert_eq!(n[1], 0, "the claw was destroyed before it was reached");
    assert_eq!(n[2], 0);
}
