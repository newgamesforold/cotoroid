// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used, clippy::duplicate_mod)]

//! Saved inventories (ADR-0025 amendment 1, ADR-0021) on synthetic saves of
//! the synthetic module: `INVENTORY.res` becomes the player's pack, the
//! player's `Equip_ItemList` its equipment (slot from the struct id, the
//! first allowed slot when the id is no slot, the pack when the slot is
//! taken), counts for everything that cannot be placed, and determinism.
//! No game content.

use crate::items_common;
use crate::save_common;

use std::path::Path;

use cotoroid_core::items::slots;
use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_core::{LoadOptions, SaveLoaded, load_from_save, run_scheduled_keep};
use cotoroid_formats::gff::{Struct, Value};
use cotoroid_save::{OriginalSave, SaveImage};
use items_common::{ARMOUR, BLASTER, MEDPAC, SWORD, baseitems, entry};
use save_common::{TestModule, content, module_state, save};

fn content_with_items() -> TestModule {
    let mut m = content();
    m.file("baseitems.2da", baseitems());
    m
}

fn image(dir: &Path) -> SaveImage {
    SaveImage::read(&OriginalSave::open(dir).expect("opens")).expect("image")
}

fn start(m: &TestModule, dir: &Path) -> SaveLoaded {
    let options = LoadOptions {
        scripts: ScriptConfig {
            mode: ScriptMode::Fallback,
            ..ScriptConfig::default()
        },
    };
    load_from_save(&m.manager(), &image(dir), 0, &options).expect("starts")
}

/// An inline item struct: `Equip_ItemList` entries use the slot flag as
/// their struct id.
fn inline(id: u32, base: i32, tag: &str, stack: u16) -> Struct {
    entry(
        id,
        vec![
            ("BaseItem", Value::Int(base)),
            ("Tag", Value::ExoString(tag.into())),
            ("StackSize", Value::Word(stack)),
        ],
    )
}

/// Writes a save whose `INVENTORY.res` holds `inventory` base items and
/// whose player wears `worn`.
fn write_save(m: &TestModule, parent: &Path, inventory: Vec<i32>, worn: Vec<Struct>) {
    let mut ms = module_state(m, false);
    let ifo = ms.ifo.as_mut().expect("ifo");
    let players = ifo
        .root
        .fields
        .iter_mut()
        .find(|f| f.label == "Mod_PlayerList")
        .expect("player list");
    let Value::List(list) = &mut players.value else {
        panic!("a list")
    };
    list[0].push("Equip_ItemList", Value::List(worn));
    let mut sv = save();
    sv.inventory = inventory;
    ms.write_save(&sv, parent).expect("writes");
}

fn dir_of(parent: &Path) -> std::path::PathBuf {
    std::fs::read_dir(parent)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path()
}

#[test]
fn inventory_res_is_the_players_pack_and_equip_item_list_its_equipment() {
    let m = content_with_items();
    let tmp = tempfile::tempdir().unwrap();
    write_save(
        &m,
        tmp.path(),
        vec![BLASTER, MEDPAC],
        vec![
            // The slot flag names the body.
            inline(slots::flag(slots::BODY), ARMOUR, "SAVED_ARMOUR", 1),
            // No slot flag: the first slot the sword allows (the main hand).
            inline(0, SWORD, "SAVED_SWORD", 1),
            // The body slot is taken: this one goes to the pack.
            inline(slots::flag(slots::BODY), ARMOUR, "SAVED_ARMOUR2", 1),
        ],
    );
    let started = start(&m, &dir_of(tmp.path()));
    let w = &started.loaded.world;
    let player = w.player().unwrap();
    let r = &started.report.items;
    assert!(r.inventory_res);
    assert_eq!(r.inventory_res_entries, 2);
    assert_eq!(r.player_equip_entries, 3);
    assert_eq!(
        (r.equipped, r.slot_inferred, r.equip_unplaceable),
        (2, 1, 1)
    );
    assert_eq!((r.unusable, r.truncated, r.unknown_base_item), (0, 0, 0));
    // The pack: the unplaceable armour first (equipment is read first),
    // then INVENTORY.res in file order.
    let pack: Vec<(i32, u32)> = w
        .inventory_view(player)
        .iter()
        .map(|i| (i.base_item, i.stack))
        .collect();
    assert_eq!(pack, vec![(ARMOUR, 1), (BLASTER, 1), (MEDPAC, 1)]);
    let worn: Vec<(u8, i32, String)> = w
        .equipment_view(player)
        .iter()
        .map(|e| (e.slot, e.item.base_item, e.item.tag.clone()))
        .collect();
    assert_eq!(
        worn,
        vec![
            (slots::BODY, ARMOUR, "SAVED_ARMOUR".to_owned()),
            (slots::RIGHT_WEAPON, SWORD, "SAVED_SWORD".to_owned()),
        ]
    );
    // The saved items no longer count as not applied.
    let na = &started.report.not_applied;
    assert!(!na.contains_key("player.item_list"));
    assert!(!na.contains_key("player.equip_item_list"));
    assert!(!na.contains_key("savegame.inventory_items"));
    // The combat part sees the sword.
    assert!(cotoroid_core::items::equipped_weapon(w, player).is_some());
}

#[test]
fn unknown_base_items_are_counted_and_an_empty_save_holds_nothing() {
    let m = content_with_items();
    let tmp = tempfile::tempdir().unwrap();
    // Base item 99 has no row in the synthetic table.
    write_save(&m, tmp.path(), vec![99], vec![inline(0, 98, "X", 1)]);
    let started = start(&m, &dir_of(tmp.path()));
    let r = &started.report.items;
    assert_eq!(r.unknown_base_item, 2);
    // No row means no slot: the unplaceable equipment goes to the pack.
    assert_eq!((r.equipped, r.equip_unplaceable, r.pack_items), (0, 1, 2));
    let tmp = tempfile::tempdir().unwrap();
    write_save(&m, tmp.path(), vec![], vec![]);
    let started = start(&m, &dir_of(tmp.path()));
    let w = &started.loaded.world;
    assert!(w.inventory_view(w.player().unwrap()).is_empty());
    assert_eq!(started.report.items.pack_items, 0);
}

#[test]
fn a_save_start_with_items_is_deterministic() {
    let m = content_with_items();
    let tmp = tempfile::tempdir().unwrap();
    write_save(
        &m,
        tmp.path(),
        vec![BLASTER],
        vec![inline(slots::flag(slots::BODY), ARMOUR, "A", 1)],
    );
    let run = || {
        let started = start(&m, &dir_of(tmp.path()));
        let (report, world) = run_scheduled_keep(started.loaded.world, &[], 120).unwrap();
        (report.hash, world.saved_items())
    };
    assert_eq!(run(), run());
}

#[test]
fn a_saved_item_keeps_its_own_name_and_description() {
    // ADR-0025 amendment 2: an item struct of a save has no template, so its
    // strings travel with the item. The strref resolves through the talk
    // table; an embedded string is the fallback.
    use cotoroid_formats::gff::{LocString, LocSubstring};
    use cotoroid_formats::tlk::{Tlk, TlkRecord};
    let m = content_with_items();
    let tmp = tempfile::tempdir().unwrap();
    let mut worn = inline(slots::flag(slots::BODY), ARMOUR, "SAVED_ARMOUR", 1);
    worn.push(
        "LocalizedName",
        Value::LocString(LocString {
            strref: Some(1),
            substrings: Vec::new(),
        }),
    );
    worn.push(
        "DescIdentified",
        Value::LocString(LocString {
            strref: None,
            substrings: vec![LocSubstring {
                id: 0,
                text: "embedded saved description".into(),
            }],
        }),
    );
    worn.push("Identified", Value::Byte(1));
    write_save(&m, tmp.path(), vec![], vec![worn]);
    let mut started = start(&m, &dir_of(tmp.path()));
    let w = &mut started.loaded.world;
    let player = w.player().unwrap();
    let text = |w: &cotoroid_core::World| w.equipment_view(player)[0].item.text.clone();
    // Without a talk table: the reference is reported, the name unresolved.
    let bare = text(w);
    assert!(bare.identified);
    assert_eq!((bare.name_ref, bare.description_ref), (Some(1), None));
    assert_eq!(bare.name, None);
    assert_eq!(
        bare.description.as_deref(),
        Some("embedded saved description")
    );
    let mut tlk = Tlk::new(0);
    tlk.push(TlkRecord::with_text("unused").unwrap());
    tlk.push(TlkRecord::with_text("syn saved armour").unwrap());
    w.attach_talk_table(std::sync::Arc::new(
        cotoroid_core::dialogue::TalkTable::parse(tlk.to_bytes().unwrap()).unwrap(),
    ));
    assert_eq!(text(w).name.as_deref(), Some("syn saved armour"));
}

/// The player of an original save wears its items: their properties count from
/// the start of the world, as every other saved creature's do. The
/// saved copies of the effects are not applied, so each counts once.
#[test]
fn what_the_saved_player_wears_gives_its_properties() {
    let mut m = content_with_items();
    let table = |column: &str, rows: &[&str]| {
        let mut t = cotoroid_formats::twoda::TwoDa::new(vec![column.into()]);
        for r in rows {
            t.push_row(vec![Some((*r).to_owned())]);
        }
        t.to_binary().expect("2da")
    };
    m.file(
        "iprp_costtable.2da",
        table("name", &["iprp_base1", "iprp_bonuscost"]),
    );
    m.file(
        "iprp_bonuscost.2da",
        table("value", &["0", "1", "2", "3", "4"]),
    );
    // Property 0 is the ability bonus; subtype 1 is Dexterity, cost value 4.
    let mut armour = inline(slots::flag(slots::BODY), ARMOUR, "SAVED_ARMOUR", 1);
    armour.push(
        "PropertiesList",
        Value::List(vec![entry(
            0,
            vec![
                ("PropertyName", Value::Word(0)),
                ("Subtype", Value::Word(1)),
                ("CostTable", Value::Byte(1)),
                ("CostValue", Value::Word(4)),
                ("Param1", Value::Byte(255)),
                ("Param1Value", Value::Byte(255)),
                ("UpgradeType", Value::Byte(255)),
            ],
        )]),
    );
    let tmp = tempfile::tempdir().unwrap();
    write_save(&m, tmp.path(), vec![], vec![armour]);
    let started = start(&m, &dir_of(tmp.path()));
    let w = &started.loaded.world;
    let player = w.player().unwrap();
    let base = w.sheet(player).unwrap().abilities.dexterity;
    assert_eq!(w.derived(player).unwrap().values.abilities.dex, base + 4);
}
