// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! `GetLastWeaponUsed` (KotOR II, K2ROUTINES): the weapon item of a
//! creature's last attack round, invalid for an unarmed round, before any
//! attack, and once the item is destroyed. The routine is declared by
//! `k2_common::nss()` only. No game content.

use crate::combat_common;
use crate::k2_common::K2Module;
use crate::scripts_common::{E, TestModule, act, call, d, s};

use cotoroid_core::World;
use cotoroid_core::items::slots::RIGHT_WEAPON;
use cotoroid_core::items::{Item, ItemLocation};
use cotoroid_protocol::QueueMode;

use combat_common::{attack, cmd, creature, idle, num, player};

/// Stack size of the synthetic weapon: tells it from any other item.
const MARK: i32 = 7;

fn weapon() -> Item {
    Item {
        template: None,
        tag: "k2_blade".into(),
        // The synthetic `baseitems` row 0: 1d8, melee.
        base_item: 0,
        stack_size: MARK as u32,
        charges: 0,
        plot: false,
        identified: true,
        stolen: false,
        droppable: true,
        non_equippable: false,
        properties: 0,
        props: Vec::new(),
        model_variation: 1,
        texture_variation: 0,
        value: 0,
        text: None,
        upgrades: Vec::new(),
        arrived: 0,
        location: ItemLocation::Equipped {
            owner: player(),
            slot: RIGHT_WEAPON,
        },
    }
}

fn pc() -> E {
    call("GetFirstPC", vec![])
}

/// Records `GetLastWeaponUsed(player)` at 1 s (`n0`, `n1`), 2.8 s (`n2`,
/// `n3`) and 4 s (`n4`, `n5`) as (valid, stack size); destroys the player's
/// right-hand weapon at 3 s.
fn module(destroy: bool) -> TestModule {
    let mut m = combat_common::module();
    let mut cat = cotoroid_formats::twoda::TwoDa::new(vec!["name".into(), "type".into()]);
    for i in 0..6 {
        cat.push_row(vec![Some(format!("n{i}")), Some("Number".into())]);
    }
    m.file("globalcat.2da", cat.to_binary().expect("2da"));
    m.with_k2_nss();
    let probe = |n: usize| {
        let last = || call("GetLastWeaponUsed", vec![pc()]);
        act(vec![
            d(
                "SetGlobalNumber",
                vec![
                    s(&format!("n{}", n * 2)),
                    call("GetIsObjectValid", vec![last()]),
                ],
            ),
            d(
                "SetGlobalNumber",
                vec![
                    s(&format!("n{}", n * 2 + 1)),
                    call("GetItemStackSize", vec![last()]),
                ],
            ),
        ])
    };
    let mut body = vec![
        d("DelayCommand", vec![E::F(1.0), probe(0)]),
        d("DelayCommand", vec![E::F(2.8), probe(1)]),
        d("DelayCommand", vec![E::F(4.0), probe(2)]),
    ];
    if destroy {
        body.push(d(
            "DelayCommand",
            vec![
                E::F(3.0),
                act(vec![d(
                    "DestroyObject",
                    vec![call(
                        "GetItemInSlot",
                        vec![E::I(i32::from(RIGHT_WEAPON)), pc()],
                    )],
                )]),
            ],
        ));
    }
    m.k2_script("k2_probe", body);
    m.on_module_load("k2_probe");
    m
}

fn run(m: &TestModule, armed: bool) -> World {
    let mut w = combat_common::load(m, 1);
    if armed {
        w.add_item(weapon()).expect("equips");
    }
    // Idle two seconds, then attack the creature; the first round starts then.
    idle(&mut w, 120);
    w.step(&[cmd(1, attack(creature(), QueueMode::Replace))]);
    idle(&mut w, 300);
    let stats = &w.scripts().unwrap().stats;
    assert!(stats.aborted.is_empty(), "{:?}", stats.aborted);
    assert!(
        stats
            .implemented_by_routine
            .get("GetLastWeaponUsed")
            .copied()
            .unwrap_or(0)
            >= 3,
        "{:?}",
        stats.fallback_by_routine
    );
    w
}

fn read(w: &World) -> Vec<Option<i8>> {
    (0..6).map(|i| num(w, &format!("n{i}"))).collect()
}

#[test]
fn the_last_weapon_is_the_item_the_last_attack_round_was_made_with() {
    let w = run(&module(false), true);
    let n = read(&w);
    assert_eq!(
        (n[0], n[1]),
        (Some(0), Some(0)),
        "invalid before any attack"
    );
    assert_eq!(
        (n[2], n[3]),
        (Some(1), Some(MARK as i8)),
        "the equipped weapon after the first round started"
    );
    assert_eq!((n[4], n[5]), (Some(1), Some(MARK as i8)), "and it stays");
}

#[test]
fn an_unarmed_attack_leaves_no_last_weapon() {
    let w = run(&module(false), false);
    let n = read(&w);
    assert_eq!((n[2], n[4]), (Some(0), Some(0)), "{n:?}");
}

#[test]
fn a_destroyed_weapon_is_no_longer_the_last_weapon() {
    let w = run(&module(true), true);
    let n = read(&w);
    assert_eq!((n[2], n[3]), (Some(1), Some(MARK as i8)), "before: {n:?}");
    assert_eq!(n[4], Some(0), "after the item is destroyed: {n:?}");
}
