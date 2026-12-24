// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used, dead_code)]

//! A fitted upgrade keeps its own name across a module change and a restore
//! (without it, a fitted upgrade showed under its base item's name
//! after a module change). The upgrade lives inside its host item and is
//! named by its own template, which only the module that read it holds
//! (`items/carry.rs`, `world_save/content.rs`). Synthetic content only.

use crate::combat_common;
use crate::items_common;
use crate::scripts_common;
use crate::transition_common;
use crate::upgrades_common;

use cotoroid_core::World;
use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
use cotoroid_formats::gff::{LocString, LocSubstring, Value};
use cotoroid_save::native::NativeSave;

use combat_common::player;
use items_common::{inventory_entry, uti};
use scripts_common::TestModule;
use transition_common::{MOD_B, module_b, run, world};
use upgrades_common::{
    CELL, P_ATTACK, T_MELEE, UPGRADE, accepted, content, gated, give_host, give_upgrade, install,
    item_view, open_screen,
};

const NAME: &str = "embedded cell";

/// The upgrade template of the `Cell` row, with an embedded name.
fn cell_uti() -> Vec<u8> {
    uti(
        "syn_cell",
        vec![
            ("BaseItem", Value::Int(UPGRADE)),
            ("Tag", items_common::tag_of("syn_cell")),
            (
                "LocalizedName",
                Value::LocString(LocString {
                    strref: None,
                    substrings: vec![LocSubstring {
                        id: 0,
                        text: NAME.to_owned(),
                    }],
                }),
            ),
        ],
    )
}

/// A host whose one slot takes the cell.
fn cell_props() -> Vec<cotoroid_core::ItemProp> {
    vec![gated(P_ATTACK, 0, T_MELEE, 2, CELL)]
}

fn installed_name(w: &World, host: cotoroid_protocol::ItemId) -> Option<String> {
    let v = item_view(w, host);
    let slot = v.slots.iter().find(|s| s.upgrade_type == 5).expect("slot");
    slot.installed.as_ref().expect("fitted").text.name.clone()
}

/// Module A names the cell template in a container's list (so its load reads
/// it); module B has the same tables and never reads it.
fn modules() -> (TestModule, TestModule) {
    let mut a = content();
    a.file("syn_cell.uti", cell_uti());
    a.set(
        "syn_p.utp",
        "ItemList",
        Value::List(vec![inventory_entry("syn_cell")]),
    );
    a.set("syn_p.utp", "HasInventory", Value::Byte(1));
    let mut b = module_b();
    for (name, bytes) in a.files() {
        if name.ends_with(".2da") || name.ends_with(".mdl") {
            b.file(&name, bytes);
        }
    }
    (a, b)
}

/// An upgrade fitted in module A is still named by its own template in module
/// B, whose load never read that template.
#[test]
fn a_fitted_upgrade_keeps_its_name_in_a_module_without_its_template() {
    let (a, b) = modules();
    let mut w = world(&a, &b);
    let host = give_host(&mut w, player(), cell_props());
    let cell = give_upgrade(&mut w, player(), CELL);
    open_screen(&mut w);
    accepted(&mut w, install(host, 0, cell));
    assert_eq!(installed_name(&w, host).as_deref(), Some(NAME));
    w.force_transition(MOD_B, "");
    run(&mut w, 1);
    assert_eq!(w.module_name(), Some(MOD_B));
    // The host has a new handle in B: find it again.
    let host_b = w
        .inventory_view(player())
        .iter()
        .find(|i| i.base_item == upgrades_common::PISTOL)
        .expect("the host")
        .item;
    assert_eq!(installed_name(&w, host_b).as_deref(), Some(NAME));
}

fn save_and_restore(w: &World, m: &TestModule) -> cotoroid_core::world_save::Restored {
    let bytes = save_world(
        w,
        &SaveInfo {
            profile: "synthetic".into(),
            origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
            driver: None,
            mod_set: None,
        },
    )
    .unwrap()
    .to_bytes()
    .unwrap();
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
}
