// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared content for the item tests (ADR-0025): a synthetic
//! `baseitems.2da`, item templates made with the GFF writer, and the
//! synthetic module with item lists on its creature and container. Nothing
//! here comes from game content.

#![allow(dead_code, unreachable_pub, clippy::unwrap_used)]

use cotoroid_core::items::slots;
use cotoroid_formats::gff::{FileType, Gff, ResRef, Struct, Value};
use cotoroid_formats::twoda::TwoDa;

use crate::interact_common::module;
use crate::scripts_common::TestModule;

pub const SWORD: i32 = 0;
pub const BLASTER: i32 = 1;
pub const ARMOUR: i32 = 2;
pub const MEDPAC: i32 = 3;
pub const GREAT: i32 = 4;
pub const CLAW: i32 = 5;

/// The synthetic `baseitems.2da`: the columns the core reads, six rows.
pub fn baseitems() -> Vec<u8> {
    baseitems_table().to_binary().unwrap()
}

/// [`baseitems`] as a table, for a test that adds rows.
pub fn baseitems_table() -> TwoDa {
    let cols = [
        "label",
        "equipableslots",
        "stacking",
        "rangedweapon",
        "numdice",
        "dietoroll",
        "critthreat",
        "crithitmult",
        "weapontype",
    ];
    let mut t = TwoDa::new(cols.iter().map(|c| (*c).to_owned()).collect());
    let row = |cells: &[&str]| {
        cells
            .iter()
            .map(|c| (*c != "****").then(|| (*c).to_owned()))
            .collect::<Vec<_>>()
    };
    t.push_row(row(&[
        "syn_sword",
        "0x10",
        "1",
        "0",
        "1",
        "8",
        "2",
        "2",
        "3",
    ]));
    t.push_row(row(&[
        "syn_blaster",
        "0x10",
        "1",
        "1",
        "2",
        "6",
        "1",
        "3",
        "1",
    ]));
    t.push_row(row(&[
        "syn_armour",
        "0x2",
        "1",
        "0",
        "****",
        "****",
        "****",
        "****",
        "****",
    ]));
    t.push_row(row(&[
        "syn_medpac",
        "0",
        "20",
        "0",
        "****",
        "****",
        "****",
        "****",
        "****",
    ]));
    t.push_row(row(&[
        "syn_great",
        "0x10",
        "1",
        "0",
        "2",
        "8",
        "2",
        "2",
        "3",
    ]));
    t.push_row(row(&[
        "syn_claw", "0x8000", "1", "0", "1", "4", "1", "2", "3",
    ]));
    t
}

pub fn rr(name: &str) -> Value {
    Value::ResRef(ResRef::new(name))
}

/// A UTI file with the given fields.
pub fn uti(resref: &str, fields: Vec<(&str, Value)>) -> Vec<u8> {
    let mut g = Gff::new(FileType(*b"UTI "));
    g.root.push("TemplateResRef", rr(resref));
    for (l, v) in fields {
        g.root.push(l, v);
    }
    g.to_bytes().unwrap()
}

pub fn tag_of(resref: &str) -> Value {
    Value::ExoString(resref.to_ascii_uppercase())
}

pub fn entry(id: u32, fields: Vec<(&str, Value)>) -> Struct {
    let mut s = Struct::new(id);
    for (l, v) in fields {
        s.push(l, v);
    }
    s
}

pub fn inventory_entry(resref: &str) -> Struct {
    entry(0, vec![("InventoryRes", rr(resref))])
}

/// A pack entry a body gives up (ADR-0025 amendment 10).
pub fn flagged_entry(resref: &str) -> Struct {
    entry(
        0,
        vec![("InventoryRes", rr(resref)), ("Dropable", Value::Byte(1))],
    )
}

pub fn equip_entry(slot_flag: u32, resref: &str) -> Struct {
    entry(slot_flag, vec![("EquippedRes", rr(resref))])
}

/// The module: a creature with a sword and a medpac in its pack and armour
/// on, a container with a blaster and medpacs, six item templates.
pub fn items_module() -> TestModule {
    let mut m = module();
    m.file("baseitems.2da", baseitems());
    m.file(
        "syn_sword.uti",
        uti(
            "syn_sword",
            vec![
                ("BaseItem", Value::Int(SWORD)),
                ("Tag", tag_of("syn_sword")),
                ("Plot", Value::Byte(1)),
                ("Identified", Value::Byte(1)),
                (
                    "PropertiesList",
                    Value::List(vec![Struct::new(0), Struct::new(0)]),
                ),
            ],
        ),
    );
    m.file(
        "syn_blaster.uti",
        uti(
            "syn_blaster",
            vec![
                ("BaseItem", Value::Int(BLASTER)),
                ("Tag", tag_of("syn_blaster")),
            ],
        ),
    );
    m.file(
        "syn_armour.uti",
        uti(
            "syn_armour",
            vec![
                ("BaseItem", Value::Int(ARMOUR)),
                ("Tag", tag_of("syn_armour")),
            ],
        ),
    );
    m.file(
        "syn_medpac.uti",
        uti(
            "syn_medpac",
            vec![
                ("BaseItem", Value::Int(MEDPAC)),
                ("Tag", tag_of("syn_medpac")),
                ("StackSize", Value::Word(5)),
                ("Charges", Value::Byte(2)),
            ],
        ),
    );
    m.file(
        "syn_great.uti",
        uti(
            "syn_great",
            vec![
                ("BaseItem", Value::Int(GREAT)),
                ("Tag", tag_of("syn_great")),
            ],
        ),
    );
    m.file(
        "syn_claw.uti",
        uti(
            "syn_claw",
            vec![("BaseItem", Value::Int(CLAW)), ("Tag", tag_of("syn_claw"))],
        ),
    );
    m.set(
        "syn_c.utc",
        "ItemList",
        Value::List(vec![
            flagged_entry("syn_sword"),
            flagged_entry("syn_medpac"),
        ]),
    );
    m.set(
        "syn_c.utc",
        "Equip_ItemList",
        Value::List(vec![equip_entry(slots::flag(slots::BODY), "syn_armour")]),
    );
    m.set("syn_p.utp", "HasInventory", Value::Byte(1));
    m.set(
        "syn_p.utp",
        "ItemList",
        Value::List(vec![
            inventory_entry("syn_blaster"),
            inventory_entry("syn_medpac"),
            inventory_entry("syn_medpac"),
        ]),
    );
    m
}

/// Gives `table` an `itemtype` column and sets it for
/// the listed rows `(row, itemtype)`; every other row has none. A lightsaber
/// is type 41, 39 or 40; an armour class 31 to 36.
pub fn set_itemtypes(table: &mut TwoDa, types: &[(usize, i32)]) {
    let column = table.column_index("itemtype").unwrap_or_else(|| {
        table.columns.push("itemtype".to_owned());
        table.columns.len() - 1
    });
    let width = table.columns.len();
    for (i, row) in table.rows.iter_mut().enumerate() {
        row.cells.resize(width, None);
        row.cells[column] = types
            .iter()
            .find(|(r, _)| *r == i)
            .map(|(_, t)| t.to_string());
    }
}
