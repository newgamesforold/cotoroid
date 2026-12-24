// SPDX-License-Identifier: GPL-3.0-or-later

//! `GetFoundEnemyCreature` on the perception module.
//! Synthetic module and tables; no game content.

use crate::perception_common;
use crate::scripts_common;

use perception_common::*;
use scripts_common::{E, call, d};

fn run_probe(exprs: Vec<E>) -> (cotoroid_core::LoadedModule, Vec<i8>) {
    let mut m = module();
    add_creature(&mut m, "syn_c2", "SYN_C2", (1.5, 3.5, 0.0), 1, None);
    let body: Vec<_> = exprs
        .iter()
        .enumerate()
        .map(|(i, e)| {
            d(
                "SetLocalNumber",
                vec![
                    call("GetModule", vec![]),
                    E::I(i32::try_from(i).expect("small")),
                    e.clone(),
                ],
            )
        })
        .collect();
    m.script(
        "t_probe",
        vec![d(
            "DelayCommand",
            vec![E::F(1.5), scripts_common::act(body)],
        )],
    );
    m.on_module_load("t_probe");
    let mut loaded = load(&m);
    // The probe runs 1.5 s (90 ticks) in; run two seconds (60 ticks a second).
    run(&mut loaded.world, 2 * 60);
    let st = loaded.world.scripts().expect("scripts");
    let n = (0..exprs.len())
        .map(|i| {
            st.module
                .locals
                .numbers
                .get(&u8::try_from(i).expect("small"))
                .copied()
                .unwrap_or(0)
        })
        .collect();
    (loaded, n)
}

#[test]
fn the_found_enemy_is_a_hostile_creature_the_target_perceives() {
    let (loaded, n) = run_probe(vec![
        // Who sees whom, and who is hostile to whom: the premise.
        call("GetObjectSeen", vec![pc(), obj("SYN_C2")]),
        call("GetIsEnemy", vec![pc(), obj("SYN_C2")]),
        call("GetIsEnemy", vec![obj("SYN_C2"), pc()]),
        // The answers: the player and the creature, each as the target.
        call(
            "GetIsObjectValid",
            vec![call("GetFoundEnemyCreature", vec![pc()])],
        ),
        call(
            "GetIsObjectValid",
            vec![call("GetFoundEnemyCreature", vec![obj("SYN_C2")])],
        ),
        // The default target is OBJECT_SELF: the module is not an object.
        call(
            "GetIsObjectValid",
            vec![call("GetFoundEnemyCreature", vec![])],
        ),
        // A target that is not a creature finds nothing.
        call(
            "GetIsObjectValid",
            vec![call("GetFoundEnemyCreature", vec![obj("SYN_DOOR")])],
        ),
    ]);
    // C2 sees the player (the perception tests); a creature that perceives a
    // hostile one finds it. The reputation rows decide the rest.
    let player_sees = n[0] == 1;
    let hostile_to_c2 = n[1] == 1;
    let c2_hostile_to_player = n[2] == 1;
    assert_eq!(n[3] == 1, player_sees && hostile_to_c2, "{n:?}");
    assert_eq!(n[4] == 1, c2_hostile_to_player, "{n:?}");
    assert_eq!(n[5], 0, "{n:?}");
    assert_eq!(n[6], 0, "{n:?}");
    let stats = &loaded.world.objects_stats().remaining;
    assert_eq!(
        stats
            .get("GetFoundEnemyCreature:found")
            .copied()
            .unwrap_or(0)
            + stats
                .get("GetFoundEnemyCreature:none")
                .copied()
                .unwrap_or(0),
        4
    );
    // At least one of the two sides must be a real finding, or the test says nothing.
    assert!(n[3] == 1 || n[4] == 1, "{n:?}");
}
