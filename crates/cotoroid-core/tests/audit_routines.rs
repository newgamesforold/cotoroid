// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Routines added by the audit batch C6:
//! `GetChallengeRating`, `GetIdentified`, `SetIdentified`, `GetWeaponRanged`
//! and the lock readers, on the synthetic module. Each reads state the core
//! already holds. Nothing here comes from game content.

use crate::interact_common;
use crate::items_common;
use crate::scripts_common;

use cotoroid_core::World;
use cotoroid_formats::gff::Value;
use cotoroid_protocol::{CoreEvent, EntityId};

use interact_common::*;
use items_common::*;
use scripts_common::{E, St, call, d, h, s, tag};

fn player() -> EntityId {
    EntityId::new(h::PLAYER, 0)
}

fn local(w: &World, i: u8) -> i8 {
    w.scripts().unwrap().objects[&player()]
        .locals
        .numbers
        .get(&i)
        .copied()
        .unwrap_or(0)
}

fn set_local(i: i32, value: E) -> St {
    d(
        "SetLocalNumber",
        vec![call("GetFirstPC", vec![]), E::I(i), value],
    )
}

fn item(t: &str) -> E {
    call("GetItemPossessedBy", vec![tag("SYN_CREATURE"), s(t)])
}

/// Runs `body` at module load and returns the world and every event.
fn run(mut m: scripts_common::TestModule, body: Vec<St>) -> (World, Vec<CoreEvent>) {
    m.script("syn_probe", body).on_module_load("syn_probe");
    let mut w = load(&m);
    let events = idle(&mut w, 2);
    (w, events)
}

fn no_fallback(events: &[CoreEvent]) -> bool {
    !events
        .iter()
        .any(|e| matches!(e, CoreEvent::ScriptActionUnimplemented { .. }))
}

fn to_int(f: E) -> E {
    call("FloatToInt", vec![f])
}

#[test]
fn get_challenge_rating_reads_the_creature_sheet() {
    let mut m = items_module();
    m.set("syn_c.utc", "ChallengeRating", Value::Float(2.5));
    let (w, events) = run(
        m,
        vec![
            // 2.5 truncates to 2 (a whole rating would give 3).
            set_local(
                0,
                to_int(call("GetChallengeRating", vec![tag("SYN_CREATURE")])),
            ),
            // The player has none; an invalid object and a door give 0.0.
            set_local(1, to_int(call("GetChallengeRating", vec![E::Invalid]))),
            set_local(2, to_int(call("GetChallengeRating", vec![tag("SYN_DOOR")]))),
        ],
    );
    assert!(no_fallback(&events), "{events:?}");
    assert_eq!(local(&w, 0), 2);
    assert_eq!((local(&w, 1), local(&w, 2)), (0, 0));
}

#[test]
fn identified_reads_and_sets_the_item_flag() {
    let (w, events) = run(
        items_module(),
        vec![
            // The sword's template says identified.
            set_local(0, call("GetIdentified", vec![item("syn_sword")])),
            d("SetIdentified", vec![item("syn_sword"), E::I(0)]),
            set_local(1, call("GetIdentified", vec![item("syn_sword")])),
            d("SetIdentified", vec![item("syn_sword"), E::I(7)]),
            set_local(2, call("GetIdentified", vec![item("syn_sword")])),
            // Invalid and non-item objects: FALSE, and the set is a no-op.
            set_local(3, call("GetIdentified", vec![E::Invalid])),
            set_local(4, call("GetIdentified", vec![tag("SYN_CREATURE")])),
            d("SetIdentified", vec![E::Invalid, E::I(1)]),
            d("SetIdentified", vec![tag("SYN_CREATURE"), E::I(1)]),
        ],
    );
    assert!(no_fallback(&events), "{events:?}");
    assert_eq!((local(&w, 0), local(&w, 1), local(&w, 2)), (1, 0, 1));
    assert_eq!((local(&w, 3), local(&w, 4)), (0, 0));
}

#[test]
fn get_weapon_ranged_reads_the_base_item_row() {
    let (w, events) = run(
        items_module(),
        vec![
            set_local(0, call("GetWeaponRanged", vec![item("syn_blaster")])),
            set_local(1, call("GetWeaponRanged", vec![item("syn_sword")])),
            set_local(2, call("GetWeaponRanged", vec![item("syn_armour")])),
            set_local(3, call("GetWeaponRanged", vec![E::Invalid])),
            set_local(4, call("GetWeaponRanged", vec![tag("SYN_CREATURE")])),
        ],
    );
    assert!(no_fallback(&events), "{events:?}");
    // The blaster is in the container, not the creature's pack, so it is
    // found through the container's tag below; here the creature has none.
    assert_eq!(local(&w, 0), 0);
    assert_eq!((local(&w, 1), local(&w, 2)), (0, 0));
    assert_eq!((local(&w, 3), local(&w, 4)), (0, 0));
}

#[test]
fn get_weapon_ranged_is_true_for_a_ranged_base_item() {
    let blaster = call(
        "GetFirstItemInInventory",
        vec![call("GetObjectByTag", vec![s("SYN_PLC"), E::I(0)])],
    );
    let (w, events) = run(
        items_module(),
        vec![set_local(0, call("GetWeaponRanged", vec![blaster]))],
    );
    assert!(no_fallback(&events), "{events:?}");
    assert_eq!(local(&w, 0), 1);
}

fn lock_module() -> scripts_common::TestModule {
    let mut m = items_module();
    m.set("syn_d.utd", "Lockable", Value::Byte(1));
    m.set("syn_d.utd", "KeyRequired", Value::Byte(1));
    m.set("syn_d.utd", "OpenLockDC", Value::Byte(23));
    m.set("syn_d.utd", "CloseLockDC", Value::Byte(17));
    m.set("syn_p.utp", "Lockable", Value::Byte(0));
    m.set("syn_p.utp", "OpenLockDC", Value::Byte(9));
    m
}

#[test]
fn lock_readers_report_the_lock_content() {
    let door = || tag("SYN_DOOR");
    let plc = || call("GetObjectByTag", vec![s("SYN_PLC"), E::I(0)]);
    let (w, events) = run(
        lock_module(),
        vec![
            set_local(0, call("GetLockKeyRequired", vec![door()])),
            set_local(1, call("GetLockLockable", vec![door()])),
            set_local(2, call("GetLockUnlockDC", vec![door()])),
            set_local(3, call("GetLockLockDC", vec![door()])),
            set_local(4, call("GetLockLockable", vec![plc()])),
            set_local(5, call("GetLockUnlockDC", vec![plc()])),
            set_local(6, call("GetLockKeyRequired", vec![plc()])),
        ],
    );
    assert!(no_fallback(&events), "{events:?}");
    assert_eq!(
        (local(&w, 0), local(&w, 1), local(&w, 2), local(&w, 3)),
        (1, 1, 23, 17)
    );
    assert_eq!((local(&w, 4), local(&w, 5), local(&w, 6)), (0, 9, 0));
}

#[test]
fn lock_readers_answer_zero_for_objects_without_a_lock() {
    let (w, events) = run(
        lock_module(),
        vec![
            set_local(0, call("GetLockLockable", vec![E::Invalid])),
            set_local(1, call("GetLockUnlockDC", vec![E::Invalid])),
            set_local(2, call("GetLockKeyRequired", vec![tag("SYN_CREATURE")])),
            set_local(3, call("GetLockLockDC", vec![tag("SYN_CREATURE")])),
            set_local(4, call("GetLockUnlockDC", vec![item("syn_sword")])),
        ],
    );
    assert!(no_fallback(&events), "{events:?}");
    for i in 0..5 {
        assert_eq!(local(&w, i), 0, "local {i}");
    }
}
