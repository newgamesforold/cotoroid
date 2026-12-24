// SPDX-License-Identifier: GPL-3.0-or-later

//! ADR-0030 amendment 16: the bench shows what an
//! install or a removal changes before it is made, and it lists the gear a
//! benched companion wears so the whole party is upgraded at one bench; the
//! upgrade is still there when they join again. Synthetic content only.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::combat_common;
use crate::party_common;
use crate::scripts_common;
use crate::upgrades_common;

use cotoroid_core::World;
use cotoroid_core::items::slots;
use cotoroid_formats::gff::{LocString, LocSubstring, Value};
use cotoroid_protocol::{CommandOutcome, CoreCommand};

use combat_common::player;
use party_common::{by_tag, cmd, outcome};
use scripts_common::{E, St, TestModule, act, call, d, s};
use upgrades_common::{
    CRYSTAL_A, SCOPE, accepted, content, give_host, give_upgrade, install, item_view, open_screen,
    pistol_props, remove, screen_view,
};

const TMPL: &str = "ub_t";
const TAG: &str = "UB_T";

fn screen() -> E {
    act(vec![d(
        "ShowPartySelectionGUI",
        vec![s("ub_exit"), E::I(-1), E::I(-1)],
    )])
}

/// The bench tables, a companion template, a screen at load and two later.
fn module() -> TestModule {
    let mut m = content();
    let utc = m.current("syn_c.utc").expect("template");
    m.file(&format!("{TMPL}.utc"), utc);
    m.set(
        &format!("{TMPL}.utc"),
        "Tag",
        Value::ExoString(TAG.to_owned()),
    );
    for (field, text) in [("FirstName", "Ubi"), ("LastName", "Tester")] {
        m.set(
            &format!("{TMPL}.utc"),
            field,
            Value::LocString(LocString {
                strref: None,
                substrings: vec![LocSubstring {
                    id: 0,
                    text: text.to_owned(),
                }],
            }),
        );
    }
    m.script("ub_exit", vec![]);
    let body: Vec<St> = vec![
        d("AddAvailableNPCByTemplate", vec![E::I(0), s(TMPL)]),
        d(
            "ShowPartySelectionGUI",
            vec![s("ub_exit"), E::I(0), E::I(-1)],
        ),
        d("DelayCommand", vec![E::F(2.0), screen()]),
        d("DelayCommand", vec![E::F(4.0), screen()]),
    ];
    m.script("ub_load", body).on_module_load("ub_load");
    m
}

fn choose(w: &mut World, id: u64, members: &[i32]) {
    let events = w
        .step(&[cmd(
            id,
            CoreCommand::ChooseParty {
                members: members.to_vec(),
            },
        )])
        .0;
    assert!(
        matches!(outcome(&events, id), Some(CommandOutcome::Accepted { .. })),
        "{events:?}"
    );
}

fn until_screen(w: &mut World) {
    for _ in 0..400 {
        if w.party_screen_open() {
            return;
        }
        w.step(&[]);
    }
    panic!("no screen");
}

#[test]
fn the_preview_card_is_the_item_with_the_upgrade_in_or_out() {
    let mut w = upgrades_common::world();
    let host = give_host(&mut w, player(), pistol_props());
    let crystal = give_upgrade(&mut w, player(), CRYSTAL_A);
    let now = w.item_card(host).expect("card");
    let with = w
        .upgrade_preview_card(host, 0, Some(crystal))
        .expect("a preview");
    assert_eq!(with.attack_bonus, now.attack_bonus + 2, "crystal A's bonus");
    // A preview changes nothing.
    assert!(w.item(host).unwrap().upgrades.is_empty());
    assert!(w.item(crystal).is_some());
    // The scope does not fit the crystal slot: no preview.
    let scope = give_upgrade(&mut w, player(), SCOPE);
    assert!(w.upgrade_preview_card(host, 0, Some(scope)).is_none());
    // Installed, the removal preview is the card it had before.
    open_screen(&mut w);
    accepted(&mut w, install(host, 0, crystal));
    let installed = w.item_card(host).unwrap();
    assert_eq!(installed.attack_bonus, with.attack_bonus);
    let without = w.upgrade_preview_card(host, 0, None).expect("a preview");
    assert_eq!(without.attack_bonus, now.attack_bonus);
    assert_eq!(without.properties, now.properties);
    // An emptied slot has nothing to remove; a filled one takes nothing.
    assert!(w.upgrade_preview_card(host, 1, None).is_none());
    assert!(w.upgrade_preview_card(host, 0, Some(scope)).is_none());
}

#[test]
fn a_benched_companions_gear_is_upgraded_at_the_bench() {
    let mut w = combat_common::load(&module(), 1);
    until_screen(&mut w);
    choose(&mut w, 1, &[0]);
    let t = by_tag(&w, TAG);
    let host = give_host(&mut w, t, pistol_props());
    w.equip_item(t, host, slots::RIGHT_WEAPON).expect("wields");
    let before = w.item_card(host).unwrap();
    let icon = w.item_icon_resref(host);
    assert!(icon.is_some());
    let name = w.creature_display_name(t).expect("a name");
    assert_eq!(name, "Ubi Tester");
    // Left out of the party: the pistol goes to the bench with them.
    until_screen(&mut w);
    choose(&mut w, 2, &[]);
    assert!(!w.contains(t));
    assert!(w.item(host).is_none(), "not in the world's store");
    // Named as the player reads the companion, not by their script tag.
    assert_eq!(w.benched_wearer_name(host), Some(name));
    assert_eq!(w.item_icon_resref(host), icon, "the bench shows its icon");

    let crystal = give_upgrade(&mut w, player(), CRYSTAL_A);
    let crystal_icon = w.item_icon_resref(crystal);
    open_screen(&mut w);
    let hosts = screen_view(&w).expect("open").hosts;
    let row = hosts.iter().find(|h| h.item.item == host).expect("listed");
    assert_eq!(row.equipped_by, None);
    assert_eq!(row.slot_count, 2);
    assert_eq!(item_view(&w, host).slots.len(), 2);
    let preview = w.upgrade_preview_card(host, 0, Some(crystal)).unwrap();
    assert_eq!(preview.attack_bonus, before.attack_bonus + 2);
    assert_eq!(w.item_card(host).unwrap().attack_bonus, before.attack_bonus);

    accepted(&mut w, install(host, 0, crystal));
    assert!(w.item(crystal).is_none(), "the unit left the pack");
    assert!(crystal_icon.is_some());
    assert_eq!(
        w.installed_upgrade_icon_resref(host, CRYSTAL_A),
        crystal_icon
    );
    assert_eq!(
        w.item_card(host).unwrap().attack_bonus,
        preview.attack_bonus
    );
    // Out and in again, on the bench.
    accepted(&mut w, remove(host, 0));
    assert_eq!(w.item_card(host).unwrap().attack_bonus, before.attack_bonus);
    let back = *upgrades_common::pack(&w).last().expect("the crystal");
    accepted(&mut w, install(host, 0, back));
    accepted(&mut w, CoreCommand::CloseUpgradeScreen { actor: player() });

    // Joined again: the pistol in hand still holds the crystal.
    until_screen(&mut w);
    choose(&mut w, 3, &[0]);
    let t = by_tag(&w, TAG);
    assert_eq!(w.item_in_slot(t, slots::RIGHT_WEAPON), Some(host));
    assert_eq!(w.item(host).unwrap().upgrades.len(), 1);
    assert_eq!(
        w.item_card(host).unwrap().attack_bonus,
        preview.attack_bonus
    );
    assert_eq!(w.benched_wearer_name(host), None);
}

/// The bench tables and a companion of slot 0 who stands in the module out
/// of the party (`SpawnAvailableNPC`, as the crew aboard the ship does).
fn crew_module() -> TestModule {
    let mut m = module();
    m.script(
        "ub_load",
        vec![
            d("AddAvailableNPCByTemplate", vec![E::I(0), s(TMPL)]),
            d(
                "SpawnAvailableNPC",
                vec![
                    E::I(0),
                    call("GetLocation", vec![call("GetFirstPC", vec![])]),
                ],
            ),
        ],
    );
    m
}

#[test]
fn a_companion_aboard_out_of_the_party_is_upgraded_at_the_bench() {
    let mut w = combat_common::load(&crew_module(), 1);
    w.step(&[]);
    let t = by_tag(&w, TAG);
    assert!(!w.control().in_party(t), "aboard, not in the party");
    let host = give_host(&mut w, t, pistol_props());
    w.equip_item(t, host, slots::RIGHT_WEAPON).expect("wields");
    // Something in their own pack is not the party's.
    let loose = give_host(&mut w, t, pistol_props());
    let before = w.item_card(host).unwrap();
    let crystal = give_upgrade(&mut w, player(), CRYSTAL_A);
    open_screen(&mut w);
    let hosts = screen_view(&w).expect("open").hosts;
    let row = hosts.iter().find(|h| h.item.item == host).expect("listed");
    assert_eq!(row.equipped_by, Some(t), "named as the wearer");
    assert!(hosts.iter().all(|h| h.item.item != loose));
    assert_eq!(item_view(&w, host).equipped_by, Some(t));
    assert_eq!(item_view(&w, host).slots[0].fits.len(), 1);

    accepted(&mut w, install(host, 0, crystal));
    assert!(w.item(crystal).is_none(), "the unit left the pack");
    assert_eq!(w.item_in_slot(t, slots::RIGHT_WEAPON), Some(host));
    assert_eq!(
        w.item_card(host).unwrap().attack_bonus,
        before.attack_bonus + 2
    );
    accepted(&mut w, remove(host, 0));
    assert!(w.item(host).unwrap().upgrades.is_empty());
    assert_eq!(w.item_card(host).unwrap().attack_bonus, before.attack_bonus);
}
