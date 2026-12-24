// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! The order of a pack (ADR-0025 amendment 26): the party's by
//! base item and then by name, any other holder's with the newest first, and
//! in KotOR II an item taken off by its name alone.

use crate::interact_common::{creature, idle, player};
use crate::items_common::{MEDPAC, SWORD, items_module, tag_of, uti};
use crate::scripts_common::{E, call, d, s};

use cotoroid_core::World;
use cotoroid_core::items::{ItemId, slots};
use cotoroid_core::script::ScriptMode;
use cotoroid_formats::gff::{LocString, LocSubstring, Value};
use cotoroid_protocol::EntityId;
use cotoroid_resources::GameId;

/// A template per entry: file, base item, name.
const ITEMS: [(&str, i32, &str); 5] = [
    ("syn_po_m1", MEDPAC, "Beta"),
    ("syn_po_s1", SWORD, "Zeta"),
    ("syn_po_m2", MEDPAC, "Alpha"),
    ("syn_po_s2", SWORD, "Delta"),
    ("syn_po_s3", SWORD, "Delta"),
];

fn name(text: &str) -> Value {
    Value::LocString(LocString {
        strref: None,
        substrings: vec![LocSubstring {
            id: 0,
            text: text.to_owned(),
        }],
    })
}

/// A world whose load script makes every item of [`ITEMS`] on `target`.
fn world(target: E, game: GameId) -> World {
    let mut m = items_module();
    for (file, base, text) in ITEMS {
        m.file(
            &format!("{file}.uti"),
            uti(
                file,
                vec![
                    ("BaseItem", Value::Int(base)),
                    ("Tag", tag_of(file)),
                    ("LocalizedName", name(text)),
                ],
            ),
        );
    }
    m.script(
        "syn_probe",
        ITEMS
            .iter()
            .map(|(file, ..)| d("CreateItemOnObject", vec![s(file), target.clone(), E::I(1)]))
            .collect(),
    )
    .on_module_load("syn_probe");
    let mut w = m.load(ScriptMode::Strict).world;
    w.set_game_for_test(game);
    idle(&mut w, 2);
    w
}

fn files(w: &World, owner: EntityId) -> Vec<String> {
    w.inventory_of(owner)
        .iter()
        .filter_map(|i| w.item(*i)?.template.clone())
        .filter(|t| t.starts_with("syn_po_"))
        .collect()
}

fn held(w: &World, owner: EntityId, file: &str) -> ItemId {
    *w.inventory_of(owner)
        .iter()
        .find(|i| w.item(**i).unwrap().template.as_deref() == Some(file))
        .unwrap()
}

fn first_pc() -> E {
    call("GetFirstPC", vec![])
}

#[test]
fn the_partys_pack_is_kept_by_base_item_and_name() {
    let w = world(first_pc(), GameId::K1);
    assert_eq!(
        files(&w, player()),
        // Equal names: the later one behind.
        [
            "syn_po_s2",
            "syn_po_s3",
            "syn_po_s1",
            "syn_po_m2",
            "syn_po_m1"
        ]
    );
}

#[test]
fn elsewhere_the_newest_item_comes_first() {
    let w = world(crate::scripts_common::tag("SYN_CREATURE"), GameId::K1);
    let newest_first: Vec<&str> = ITEMS.iter().rev().map(|(f, ..)| *f).collect();
    assert_eq!(files(&w, creature()), newest_first);
}

#[test]
fn an_item_taken_off_goes_by_name_alone_in_kotor_two() {
    for (game, place) in [(GameId::K1, 2), (GameId::K2, 4)] {
        let mut w = world(first_pc(), game);
        let zeta = held(&w, player(), "syn_po_s1");
        w.equip_item(player(), zeta, slots::RIGHT_WEAPON).unwrap();
        assert_eq!(files(&w, player()).len(), 4);
        w.unequip_item(player(), zeta).unwrap();
        let at = files(&w, player()).iter().position(|f| f == "syn_po_s1");
        assert_eq!(at, Some(place), "{game:?}");
        // The item another one pushes out of the slot goes the same way.
        w.equip_item(player(), zeta, slots::RIGHT_WEAPON).unwrap();
        let delta = held(&w, player(), "syn_po_s2");
        w.equip_item(player(), delta, slots::RIGHT_WEAPON).unwrap();
        let at = files(&w, player()).iter().position(|f| f == "syn_po_s1");
        assert_eq!(at, Some(place - 1), "{game:?}");
    }
}

/// The "recent" sort of the inventory screen: the pack's order no longer says
/// what came last, so each item does.
#[test]
fn the_pack_remembers_what_arrived_last() {
    let mut w = world(first_pc(), GameId::K1);
    let by_arrival = |w: &World| {
        let mut ids: Vec<ItemId> = w.inventory_of(player()).to_vec();
        ids.sort_by_key(|i| w.item(*i).unwrap().arrived);
        ids.iter()
            .filter_map(|i| w.item(*i)?.template.clone())
            .collect::<Vec<_>>()
    };
    let made: Vec<&str> = ITEMS.iter().map(|(f, ..)| *f).collect();
    assert_eq!(by_arrival(&w), made);
    let zeta = held(&w, player(), "syn_po_s1");
    w.equip_item(player(), zeta, slots::RIGHT_WEAPON).unwrap();
    w.unequip_item(player(), zeta).unwrap();
    assert_eq!(by_arrival(&w).last().unwrap(), "syn_po_s1");
    w.transfer_item(zeta, creature()).unwrap();
    assert_eq!(w.item(zeta).unwrap().arrived, 0, "not in the party's pack");
}
