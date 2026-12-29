// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Items, inventories and equipment (ADR-0025, `specs/items.md`) on the
//! synthetic module: item templates and a `baseitems.2da` made with the GFF
//! and 2DA writers, creature and placeable item lists, every routine
//! through `Ncs::assemble`, equip and unequip, containers through
//! `Interact`, the saved state and determinism. Tests that pin a
//! provisional choice say so in their doc comment.

use crate::interact_common;
use crate::scripts_common;

use cotoroid_core::items::{
    BaseItemRow, BaseItemTable, Item, ItemId, ItemLocation, ItemRefusal, ItemStore,
    equipped_weapon, equipped_weapon_row, slots,
};
use cotoroid_core::script::{ScriptMode, decode_item_object, encode_item_object};
use cotoroid_core::{World, determinism_hash};
use cotoroid_formats::gff::{Gff, Value};
use cotoroid_protocol::{CoreCommand, CoreEvent, EntityId, InteractEffect, QueueMode};

use interact_common::*;
use items_common::*;
use scripts_common::{E, St, act, call, d, s, tag};

use crate::items_common;

fn content_world() -> World {
    load(&items_module())
}

fn base_of(w: &World, id: ItemId) -> i32 {
    w.item(id).unwrap().base_item
}

/// `(base item, stack size)` of an inventory, in order.
fn pack(w: &World, owner: EntityId) -> Vec<(i32, u32)> {
    w.inventory_of(owner)
        .iter()
        .map(|id| {
            let i = w.item(*id).unwrap();
            (i.base_item, i.stack_size)
        })
        .collect()
}

fn find(w: &World, owner: EntityId, base: i32) -> ItemId {
    w.inventory_of(owner)
        .iter()
        .copied()
        .find(|id| base_of(w, *id) == base)
        .unwrap_or_else(|| panic!("no item of base {base}"))
}

fn local(w: &World, i: u8) -> i8 {
    w.scripts().unwrap().objects[&player()]
        .locals
        .numbers
        .get(&i)
        .copied()
        .unwrap_or(0)
}

fn flag_local(w: &World, i: u8) -> bool {
    w.scripts().unwrap().objects[&player()].locals.booleans & (1u128 << i) != 0
}

fn set_local(i: i32, value: E) -> St {
    d(
        "SetLocalNumber",
        vec![call("GetFirstPC", vec![]), E::I(i), value],
    )
}

fn set_flag_local(i: i32, value: E) -> St {
    d(
        "SetLocalBoolean",
        vec![call("GetFirstPC", vec![]), E::I(i), value],
    )
}

fn creature_tag() -> E {
    tag("SYN_CREATURE")
}

fn plc_tag() -> E {
    // The first placeable of the synthetic module.
    call("GetObjectByTag", vec![s("SYN_PLC"), E::I(0)])
}

/// Statements run on the creature's queue.
fn on_creature(body: Vec<St>) -> St {
    d("AssignCommand", vec![creature_tag(), act(body)])
}

// ---- loading ---------------------------------------------------------------------

#[test]
fn item_lists_load_into_inventories_equipment_and_containers() {
    let loaded = items_module().load(ScriptMode::Strict);
    let w = &loaded.world;
    let r = &loaded.report.items;
    assert_eq!(r.base_item_rows, 6);
    assert!(!r.base_items_unavailable);
    assert_eq!(r.objects_with_lists, 2, "the creature and the container");
    assert_eq!(r.inventory_entries, 5);
    assert_eq!(r.equipment_entries, 1);
    assert_eq!(r.items_loaded, 6);
    assert_eq!(r.equipped_at_load, 1);
    assert_eq!(r.templates_named, 4);
    assert!(r.templates_missing.is_empty() && r.templates_unreadable.is_empty());
    assert_eq!(w.items().len(), 6);
    // The creature: sword and medpac in the pack, armour on.
    assert_eq!(pack(w, creature()), vec![(SWORD, 1), (MEDPAC, 5)]);
    let body = w.item_in_slot(creature(), slots::BODY).unwrap();
    assert_eq!(base_of(w, body), ARMOUR);
    assert_eq!(
        w.item(body).unwrap().location,
        ItemLocation::Equipped {
            owner: creature(),
            slot: slots::BODY
        }
    );
    // The container: entries stay separate items at load.
    assert_eq!(pack(w, plc()), vec![(BLASTER, 1), (MEDPAC, 5), (MEDPAC, 5)]);
    // The player and the door hold nothing.
    assert!(w.inventory_of(player()).is_empty() && w.inventory_of(door()).is_empty());
    // The fields of a template.
    let sword = find(w, creature(), SWORD);
    let s = w.item(sword).unwrap();
    assert_eq!(s.tag, "SYN_SWORD");
    assert!(s.plot && s.identified && !s.stolen && s.droppable);
    assert_eq!(s.properties, 2);
    assert_eq!(s.template.as_deref(), Some("syn_sword"));
    let med = w.item(find(w, creature(), MEDPAC)).unwrap();
    assert_eq!((med.stack_size, med.charges), (5, 2));
}

#[test]
fn missing_template_fields_are_counted_per_label_and_per_template() {
    let loaded = items_module().load(ScriptMode::Strict);
    let missing = &loaded.report.items.missing_fields;
    // Four templates were read: sword (no StackSize, no Charges), medpac (no
    // Plot, Identified or PropertiesList), armour and blaster (only a tag).
    let expect = [
        ("StackSize", 3),
        ("Charges", 3),
        ("Plot", 3),
        ("Identified", 3),
        ("PropertiesList", 3),
    ];
    for (label, n) in expect {
        assert_eq!(missing.get(label), Some(&n), "{label}: {missing:?}");
    }
    assert!(!missing.contains_key("Tag"));
}

#[test]
fn bad_entries_are_counted_never_errors() {
    let mut m = items_module();
    m.file("syn_junk.uti", b"not a gff at all".to_vec());
    m.file(
        "syn_nobase.uti",
        uti("syn_nobase", vec![("Tag", tag_of("x"))]),
    );
    m.set(
        "syn_c.utc",
        "ItemList",
        Value::List(vec![
            inventory_entry("syn_sword"),
            inventory_entry("syn_gone"),
            inventory_entry("syn_junk"),
            inventory_entry("syn_nobase"),
            // Neither a template nor a base item.
            entry(0, vec![("Dropable", Value::Byte(1))]),
            // Inline fields, as in a save.
            entry(
                0,
                vec![
                    ("BaseItem", Value::Int(MEDPAC)),
                    ("StackSize", Value::Word(3)),
                    ("Dropable", Value::Byte(0)),
                ],
            ),
            // A base item with no row.
            entry(0, vec![("BaseItem", Value::Int(99))]),
        ]),
    );
    let loaded = m.load(ScriptMode::Strict);
    let r = &loaded.report.items;
    assert_eq!(r.templates_missing, vec!["syn_gone".to_owned()]);
    assert_eq!(
        r.templates_unreadable,
        vec!["syn_junk".to_owned(), "syn_nobase".to_owned()]
    );
    assert_eq!(r.entries_unusable, 1);
    assert_eq!(r.inline_entries, 2);
    assert_eq!(r.unknown_base_item, 1);
    let w = &loaded.world;
    assert_eq!(pack(w, creature()), vec![(SWORD, 1), (MEDPAC, 3), (99, 1)]);
    let inline = w.item(w.inventory_of(creature())[1]).unwrap();
    assert!(!inline.droppable);
    assert_eq!(inline.template, None, "an inline item has no template");
}

#[test]
fn the_instance_list_replaces_the_template_list() {
    let mut m = items_module();
    // Put an empty ItemList on the GIT creature: it replaces the template's.
    let name = format!("{}.git", cotoroid_core::synthetic::SYNTHETIC_AREA);
    let mut g = Gff::parse(&m.current(&name).unwrap()).unwrap();
    for f in &mut g.root.fields {
        if f.label == "Creature List"
            && let Value::List(items) = &mut f.value
        {
            items[0].push("ItemList", Value::List(vec![]));
        }
    }
    m.file(&name, g.to_bytes().unwrap());
    let w = load(&m);
    assert!(w.inventory_of(creature()).is_empty());
    assert!(
        w.item_in_slot(creature(), slots::BODY).is_some(),
        "the equipment list is the template's"
    );
}

#[test]
fn equipment_slots_come_from_the_struct_id_else_the_base_item() {
    let mut m = items_module();
    m.set(
        "syn_c.utc",
        "Equip_ItemList",
        Value::List(vec![
            // A flag.
            equip_entry(slots::flag(slots::RIGHT_WEAPON), "syn_sword"),
            // Not a slot flag: the first slot the base item allows (body).
            equip_entry(0xFFFF_FFFF, "syn_armour"),
            // Taken: it goes to the pack.
            equip_entry(slots::flag(slots::RIGHT_WEAPON), "syn_blaster"),
            // A slot the base item does not list: kept where the entry says.
            equip_entry(slots::flag(slots::HEAD), "syn_great"),
            // No slot allowed at all: the pack.
            equip_entry(0xFFFF_FFFF, "syn_medpac"),
        ]),
    );
    let loaded = m.load(ScriptMode::Strict);
    let r = &loaded.report.items;
    assert_eq!(r.equipped_at_load, 3);
    assert_eq!(
        r.equip_slot_inferred, 1,
        "the armour found a slot; the medpac has none to infer"
    );
    assert_eq!(
        r.equip_slot_unplaceable, 2,
        "the second sword-slot entry and the medpac"
    );
    assert_eq!(r.equip_slot_outside_mask, 1);
    let w = &loaded.world;
    let at = |slot| base_of(w, w.item_in_slot(creature(), slot).unwrap());
    assert_eq!(at(slots::RIGHT_WEAPON), SWORD);
    assert_eq!(at(slots::BODY), ARMOUR);
    assert_eq!(at(slots::HEAD), GREAT);
    assert_eq!(
        pack(w, creature()),
        vec![(BLASTER, 1), (MEDPAC, 5), (SWORD, 1), (MEDPAC, 5)]
    );
}

#[test]
fn a_world_without_baseitems_still_loads_its_lists() {
    let mut m = items_module();
    m.remove("baseitems.2da");
    let loaded = m.load(ScriptMode::Strict);
    assert!(loaded.report.items.base_items_unavailable);
    let w = &loaded.world;
    assert_eq!(w.items().len(), 6);
    assert!(w.base_item_table().is_empty());
    // Nothing can be equipped without the table.
    let mut w = loaded.world;
    let sword = find(&w, creature(), SWORD);
    assert_eq!(
        w.equip_item(creature(), sword, slots::RIGHT_WEAPON),
        Err(ItemRefusal::SlotNotAllowed)
    );
}

// ---- the weapon function ---------------------------------------------------------

#[test]
fn equipped_weapon_is_the_main_hand_then_the_natural_weapons() {
    let mut w = content_world();
    assert_eq!(equipped_weapon(&w, creature()), None, "unarmed");
    let sword = find(&w, creature(), SWORD);
    w.equip_item(creature(), sword, slots::RIGHT_WEAPON)
        .unwrap();
    assert_eq!(equipped_weapon(&w, creature()), Some(sword));
    let (id, row) = equipped_weapon_row(&w, creature()).unwrap();
    assert_eq!(
        (id, row.dice, row.critical_threat),
        (sword, Some((1, 8)), Some(2))
    );
    assert_eq!(row.critical_multiplier, Some(2));
    // Armour is not a weapon: another creature wearing only armour is unarmed.
    assert_eq!(equipped_weapon(&w, door()), None);
    assert_eq!(equipped_weapon(&w, EntityId::new(999, 0)), None);
    // Natural weapons answer when the main hand is empty.
    w.unequip_item(creature(), sword).unwrap();
    let claw = w
        .add_item(Item {
            template: Some("syn_claw".into()),
            tag: String::new(),
            base_item: CLAW,
            stack_size: 1,
            charges: 0,
            plot: false,
            identified: true,
            stolen: false,
            droppable: false,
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
                owner: creature(),
                slot: slots::CREATURE_RIGHT,
            },
        })
        .unwrap();
    assert_eq!(equipped_weapon(&w, creature()), Some(claw));
    w.equip_item(creature(), sword, slots::RIGHT_WEAPON)
        .unwrap();
    assert_eq!(
        equipped_weapon(&w, creature()),
        Some(sword),
        "the main hand wins"
    );
}

#[test]
fn equipped_weapon_has_the_signature_the_combat_part_calls() {
    let f: fn(&World, EntityId) -> Option<ItemId> = equipped_weapon;
    let w = World::new(1);
    assert_eq!(f(&w, EntityId::new(0, 0)), None);
}

// ---- operations ------------------------------------------------------------------

#[test]
fn equip_swaps_the_old_item_back_and_unequip_returns_to_the_pack() {
    let mut w = content_world();
    let sword = find(&w, creature(), SWORD);
    // Put the blaster in the pack first.
    let blaster = find(&w, plc(), BLASTER);
    w.transfer_item(blaster, creature()).unwrap();
    assert_eq!(
        w.item(blaster).unwrap().location,
        ItemLocation::Inventory(creature())
    );
    w.equip_item(creature(), sword, slots::RIGHT_WEAPON)
        .unwrap();
    assert_eq!(pack(&w, creature()), vec![(BLASTER, 1), (MEDPAC, 5)]);
    // Equipping the same item again changes nothing.
    w.equip_item(creature(), sword, slots::RIGHT_WEAPON)
        .unwrap();
    assert_eq!(w.item_stats().equips, 1);
    // The blaster takes the hand; the sword goes to the front of its pack.
    w.equip_item(creature(), blaster, slots::RIGHT_WEAPON)
        .unwrap();
    assert_eq!(
        w.item_in_slot(creature(), slots::RIGHT_WEAPON),
        Some(blaster)
    );
    assert_eq!(pack(&w, creature()), vec![(SWORD, 1), (MEDPAC, 5)]);
    // Unequip.
    w.unequip_item(creature(), blaster).unwrap();
    assert_eq!(w.item_in_slot(creature(), slots::RIGHT_WEAPON), None);
    assert_eq!(
        pack(&w, creature()),
        vec![(BLASTER, 1), (SWORD, 1), (MEDPAC, 5)]
    );
    assert_eq!((w.item_stats().equips, w.item_stats().unequips), (2, 1));
}

#[test]
fn equip_refusals_change_nothing_and_are_counted() {
    let mut w = content_world();
    let sword = find(&w, creature(), SWORD);
    let med = find(&w, creature(), MEDPAC);
    let blaster = find(&w, plc(), BLASTER);
    let before = w.saved_items();
    let refuse = |w: &mut World, who, item, slot, why| {
        assert_eq!(w.equip_item(who, item, slot), Err(why));
    };
    refuse(
        &mut w,
        creature(),
        sword,
        slots::HEAD,
        ItemRefusal::SlotNotAllowed,
    );
    refuse(
        &mut w,
        creature(),
        med,
        slots::RIGHT_WEAPON,
        ItemRefusal::SlotNotAllowed,
    );
    refuse(&mut w, creature(), sword, 40, ItemRefusal::BadSlot);
    refuse(
        &mut w,
        creature(),
        blaster,
        slots::RIGHT_WEAPON,
        ItemRefusal::NotPossessed,
    );
    refuse(
        &mut w,
        creature(),
        ItemId(999),
        slots::RIGHT_WEAPON,
        ItemRefusal::NoSuchItem,
    );
    refuse(
        &mut w,
        door(),
        sword,
        slots::RIGHT_WEAPON,
        ItemRefusal::NotACreature,
    );
    refuse(
        &mut w,
        plc(),
        blaster,
        slots::RIGHT_WEAPON,
        ItemRefusal::NotACreature,
    );
    w.update_item(sword, |i| i.non_equippable = true);
    refuse(
        &mut w,
        creature(),
        sword,
        slots::RIGHT_WEAPON,
        ItemRefusal::NonEquippable,
    );
    assert_eq!(
        w.unequip_item(creature(), sword),
        Err(ItemRefusal::NotEquipped)
    );
    let body = w.item_in_slot(creature(), slots::BODY).unwrap();
    assert_eq!(
        w.unequip_item(player(), body),
        Err(ItemRefusal::NotPossessed)
    );
    assert_eq!(
        w.unequip_item(creature(), ItemId(999)),
        Err(ItemRefusal::NoSuchItem)
    );
    // Nothing moved (the non-equippable mark is the one change).
    w.update_item(sword, |i| i.non_equippable = false);
    assert_eq!(w.saved_items(), before);
    let refused = &w.item_stats().refused;
    assert_eq!(refused["equip:slot_not_allowed"], 2);
    assert_eq!(refused["equip:bad_slot"], 1);
    assert_eq!(refused["equip:not_possessed"], 1);
    assert_eq!(refused["equip:not_a_creature"], 2);
    assert_eq!(refused["equip:non_equippable"], 1);
    assert_eq!(refused["unequip:not_equipped"], 1);
}

#[test]
fn stacks_merge_up_to_the_stacking_limit() {
    let mut w = content_world();
    // The creature has a medpac stack of 5 (limit 20).
    let m1 = w.create_item_on("syn_medpac", creature(), 12).unwrap();
    assert_eq!(pack(&w, creature()), vec![(SWORD, 1), (MEDPAC, 17)]);
    assert_eq!(w.item(m1).unwrap().stack_size, 17);
    // 17 + 8 = 25: the stack fills to 20, a new stack of 5 starts.
    let again = w.create_item_on("SYN_MEDPAC ", creature(), 8).unwrap();
    assert_eq!(again, m1, "the first item touched");
    assert_eq!(
        pack(&w, creature()),
        vec![(MEDPAC, 5), (SWORD, 1), (MEDPAC, 20)]
    );
    // A big request makes several stacks.
    w.create_item_on("syn_medpac", player(), 45).unwrap();
    assert_eq!(
        pack(&w, player()),
        vec![(MEDPAC, 20), (MEDPAC, 20), (MEDPAC, 5)]
    );
    assert_eq!(w.item_stats().created, 4);
    // A non-stackable item is made once whatever the request says.
    w.create_item_on("syn_blaster", player(), 3).unwrap();
    assert_eq!(pack(&w, player())[0], (BLASTER, 1));
    assert_eq!(w.item_stats().stack_clamped, 1);
    // A request below one makes one.
    w.create_item_on("syn_armour", player(), -4).unwrap();
    assert_eq!(pack(&w, player())[1], (ARMOUR, 1));
}

#[test]
fn creating_refuses_unknown_templates_and_targets() {
    let mut w = content_world();
    let before = w.saved_items();
    assert_eq!(
        w.create_item_on("syn_unknown", creature(), 1),
        Err(ItemRefusal::TemplateUnavailable)
    );
    assert_eq!(
        w.create_item_on("syn_medpac", door(), 1),
        Err(ItemRefusal::BadTarget)
    );
    assert_eq!(
        w.create_item_on("syn_medpac", EntityId::new(500, 0), 1),
        Err(ItemRefusal::BadTarget)
    );
    assert_eq!(w.saved_items(), before);
    assert_eq!(w.item_stats().template_unavailable["syn_unknown"], 1);
    assert_eq!(w.item_stats().refused["create:bad_target"], 2);
}

#[test]
fn transfers_merge_into_partial_stacks_and_take_equipped_items_out_of_the_slot() {
    let mut w = content_world();
    // Two medpac stacks in the container; the creature has one of 5.
    let meds: Vec<ItemId> = w
        .inventory_of(plc())
        .iter()
        .copied()
        .filter(|i| base_of(&w, *i) == MEDPAC)
        .collect();
    let held = w.transfer_item(meds[0], creature()).unwrap();
    assert_eq!(base_of(&w, held), MEDPAC);
    assert_eq!(pack(&w, creature()), vec![(SWORD, 1), (MEDPAC, 10)]);
    assert!(w.item(meds[0]).is_none(), "the merged item is gone");
    assert_eq!(held, find(&w, creature(), MEDPAC));
    assert_eq!(pack(&w, plc()), vec![(BLASTER, 1), (MEDPAC, 5)]);
    // An equipped item leaves its slot.
    let body = w.item_in_slot(creature(), slots::BODY).unwrap();
    w.transfer_item(body, plc()).unwrap();
    assert_eq!(w.item_in_slot(creature(), slots::BODY), None);
    assert_eq!(
        w.item(body).unwrap().location,
        ItemLocation::Inventory(plc())
    );
    // Refusals.
    assert_eq!(
        w.transfer_item(ItemId(999), plc()),
        Err(ItemRefusal::NoSuchItem)
    );
    assert_eq!(w.transfer_item(body, door()), Err(ItemRefusal::BadTarget));
}

/// Only equal charges and properties share a stack, and
/// a merge writes no charges.
#[test]
fn a_partly_used_item_stays_apart_from_a_full_stack() {
    let mut w = content_world();
    let mine = find(&w, creature(), MEDPAC);
    let full = w.item(mine).unwrap().charges;
    w.update_item(mine, |i| i.charges = full - 1);
    let med = find(&w, plc(), MEDPAC);
    let held = w.transfer_item(med, creature()).unwrap();
    assert_eq!(held, med, "its own entry");
    let each = |w: &World, id| w.item(id).map(|i| (i.stack_size, i.charges));
    assert_eq!(each(&w, mine), Some((5, full - 1)));
    assert_eq!(each(&w, med), Some((5, full)));
    // One that a script creates joins the full one.
    let template = w.item(med).unwrap().template.clone().unwrap();
    assert_eq!(w.create_item_on(&template, creature(), 2), Ok(med));
    assert_eq!(each(&w, med), Some((7, full)));
    // With a property switched off it is not the same item either.
    w.update_item(med, |i| {
        i.props.push(cotoroid_core::ItemProp {
            spent: true,
            ..cotoroid_core::ItemProp::default()
        });
    });
    let made = w.create_item_on(&template, creature(), 1).unwrap();
    assert!(made != med && made != mine);
}

/// The container's first medpac stack, given `upgrades` installed upgrades
/// (copies of itself stand in for the upgrade items).
fn upgraded_medpac(w: &mut World, upgrades: u16) -> ItemId {
    let med = w
        .inventory_of(plc())
        .iter()
        .copied()
        .find(|i| base_of(w, *i) == MEDPAC)
        .unwrap();
    let copy = w.item(med).unwrap().clone();
    w.update_item(med, |i| {
        for row in 0..upgrades {
            i.upgrades
                .push(cotoroid_core::items::upgrades::InstalledUpgrade {
                    row,
                    item: Box::new(copy.clone()),
                });
        }
    });
    med
}

#[test]
fn an_upgraded_item_never_merges_into_a_stack() {
    let mut w = content_world();
    let mine = find(&w, creature(), MEDPAC);
    let upgraded = upgraded_medpac(&mut w, 2);
    let held = w.transfer_item(upgraded, creature()).unwrap();
    assert_eq!(held, upgraded, "kept as its own item");
    assert_eq!(w.item(upgraded).unwrap().upgrades.len(), 2, "upgrades kept");
    assert_eq!(
        w.item(mine).unwrap().stack_size,
        5,
        "the plain stack untouched"
    );
    assert_eq!(
        pack(&w, creature()),
        vec![(MEDPAC, 5), (SWORD, 1), (MEDPAC, 5)]
    );
    assert_eq!(w.item_stats().merged_units, 0);
    assert_eq!(w.item_stats().upgraded_not_merged, 1);
}

#[test]
fn nothing_merges_into_an_upgraded_item() {
    let mut w = content_world();
    let upgraded = upgraded_medpac(&mut w, 1);
    // The upgraded stack goes to the player first; then a plain stack follows.
    w.transfer_item(upgraded, player()).unwrap();
    let plain = find(&w, plc(), MEDPAC);
    let held = w.transfer_item(plain, player()).unwrap();
    assert_eq!(held, plain, "kept apart from the upgraded item");
    assert_eq!(w.item(upgraded).unwrap().stack_size, 5);
    assert_eq!(w.item(upgraded).unwrap().upgrades.len(), 1);
    assert_eq!(w.item_stats().merged_units, 0);
}

#[test]
fn a_new_item_does_not_join_an_upgraded_stack() {
    let mut w = content_world();
    let upgraded = upgraded_medpac(&mut w, 1);
    w.transfer_item(upgraded, player()).unwrap();
    let made = w.create_item_on("syn_medpac", player(), 2).unwrap();
    assert_ne!(made, upgraded);
    assert_eq!(w.item(upgraded).unwrap().stack_size, 5);
    let made = w.item(made).unwrap();
    assert_eq!((made.stack_size, made.upgrades.len()), (2, 0));
}

#[test]
fn units_merge_only_between_items_of_one_identified_state() {
    let mut w = content_world();
    let mine = find(&w, creature(), MEDPAC);
    let identified = w.item(mine).unwrap().identified;
    let other = find(&w, plc(), MEDPAC);
    w.update_item(other, |i| i.identified = !identified);
    let held = w.transfer_item(other, creature()).unwrap();
    assert_eq!(held, other, "not merged: the names would differ");
    assert_eq!(w.item(mine).unwrap().stack_size, 5);
    // Of the same state, the units merge as before.
    w.update_item(other, |i| i.identified = identified);
    let again = w.transfer_item(other, player()).unwrap();
    assert_eq!(again, other, "the player holds no medpacs");
    let back = w.transfer_item(again, creature()).unwrap();
    assert_eq!(back, mine);
    assert_eq!(w.item(mine).unwrap().stack_size, 10);
}

#[test]
fn set_stack_size_clamps_to_the_limit() {
    let mut w = content_world();
    let med = find(&w, creature(), MEDPAC);
    assert!(w.set_stack_size(med, 7));
    assert_eq!(w.item(med).unwrap().stack_size, 7);
    assert!(w.set_stack_size(med, 500));
    assert_eq!(w.item(med).unwrap().stack_size, 20);
    assert!(w.set_stack_size(med, 0));
    assert_eq!(w.item(med).unwrap().stack_size, 1);
    assert!(w.set_stack_size(med, -3));
    assert_eq!(w.item(med).unwrap().stack_size, 1);
    assert_eq!(w.item_stats().stack_size_clamped, 3);
    let sword = find(&w, creature(), SWORD);
    w.set_stack_size(sword, 9);
    assert_eq!(w.item(sword).unwrap().stack_size, 1, "not stackable");
    assert!(!w.set_stack_size(ItemId(999), 2));
}

#[test]
fn destroying_an_entity_destroys_what_it_holds() {
    let mut m = items_module();
    m.script(
        "syn_kill",
        vec![d(
            "DestroyObject",
            vec![creature_tag(), E::F(0.0), E::I(0), E::F(0.0)],
        )],
    )
    .on_module_load("syn_kill");
    let mut w = load(&m);
    assert_eq!(w.items().len(), 6);
    idle(&mut w, 2);
    assert!(!w.contains(creature()));
    assert_eq!(w.items().len(), 3, "the container's items stay");
    assert_eq!(w.item_stats().destroyed_with_owner, 3);
    assert!(w.inventory_of(creature()).is_empty());
}

#[test]
fn most_damaging_weapon_orders_by_dice_then_pack_order() {
    let mut w = content_world();
    let sword = find(&w, creature(), SWORD);
    let blaster = find(&w, plc(), BLASTER);
    w.transfer_item(blaster, creature()).unwrap();
    // 1d8 against 2d6: the blaster is the ranged one.
    assert_eq!(w.most_damaging_weapon(creature(), false), Some(sword));
    assert_eq!(w.most_damaging_weapon(creature(), true), Some(blaster));
    let great = w.create_item_on("syn_great", creature(), 1);
    // The great sword is not a load-time template: nothing.
    assert_eq!(great, Err(ItemRefusal::TemplateUnavailable));
    assert_eq!(w.most_damaging_weapon(door(), false), None);
}

// ---- the routines -----------------------------------------------------------------

#[test]
fn reads_possessor_slot_inventory_walk_and_base_item() {
    let mut m = items_module();
    let sword = call("GetItemPossessedBy", vec![creature_tag(), s("syn_SWORD")]);
    m.script(
        "syn_probe",
        vec![
            // The armour is in the body slot (1); slot 4 is empty.
            set_local(
                0,
                call(
                    "GetBaseItemType",
                    vec![call("GetItemInSlot", vec![E::I(1), creature_tag()])],
                ),
            ),
            set_flag_local(
                0,
                call(
                    "GetIsObjectValid",
                    vec![call("GetItemInSlot", vec![E::I(4), creature_tag()])],
                ),
            ),
            // A tag search is case-insensitive and finds the pack item.
            set_local(1, call("GetBaseItemType", vec![sword.clone()])),
            set_flag_local(1, call("GetIsObjectValid", vec![sword.clone()])),
            // An empty tag and an unknown tag find nothing.
            set_flag_local(
                2,
                call(
                    "GetIsObjectValid",
                    vec![call("GetItemPossessedBy", vec![creature_tag(), s("")])],
                ),
            ),
            set_flag_local(
                3,
                call(
                    "GetIsObjectValid",
                    vec![call(
                        "GetItemPossessedBy",
                        vec![creature_tag(), s("nothing")],
                    )],
                ),
            ),
            // The armour is equipped, and still possessed.
            set_flag_local(
                4,
                call(
                    "GetIsObjectValid",
                    vec![call(
                        "GetItemPossessedBy",
                        vec![creature_tag(), s("syn_armour")],
                    )],
                ),
            ),
            // The inventory walk skips the equipped armour.
            set_local(
                2,
                call(
                    "GetBaseItemType",
                    vec![call("GetFirstItemInInventory", vec![creature_tag()])],
                ),
            ),
            set_local(
                3,
                call(
                    "GetBaseItemType",
                    vec![call("GetNextItemInInventory", vec![creature_tag()])],
                ),
            ),
            set_flag_local(
                5,
                call(
                    "GetIsObjectValid",
                    vec![call("GetNextItemInInventory", vec![creature_tag()])],
                ),
            ),
            // Restarting the walk.
            set_local(
                4,
                call(
                    "GetBaseItemType",
                    vec![call("GetFirstItemInInventory", vec![creature_tag()])],
                ),
            ),
            // The container's walk is its own.
            set_local(
                5,
                call(
                    "GetBaseItemType",
                    vec![call("GetFirstItemInInventory", vec![plc_tag()])],
                ),
            ),
            set_local(6, call("GetItemStackSize", vec![sword.clone()])),
            set_local(
                7,
                call(
                    "GetNumStackedItems",
                    vec![call(
                        "GetItemPossessedBy",
                        vec![creature_tag(), s("syn_medpac")],
                    )],
                ),
            ),
            // The possessor of the sword is the creature.
            d(
                "SetGlobalString",
                vec![
                    s("syn_text"),
                    call(
                        "GetTag",
                        vec![call("GetItemPossessor", vec![sword.clone()])],
                    ),
                ],
            ),
            // GetTag of the item itself.
            d("PrintString", vec![call("GetTag", vec![sword.clone()])]),
        ],
    )
    .on_module_load("syn_probe");
    let mut w = load(&m);
    idle(&mut w, 2);
    assert_eq!(local(&w, 0), 2, "armour in the body slot");
    assert!(!flag_local(&w, 0), "the main hand is empty");
    assert_eq!(local(&w, 1), 0, "the sword is base item 0");
    assert!(flag_local(&w, 1));
    assert!(!flag_local(&w, 2) && !flag_local(&w, 3));
    assert!(flag_local(&w, 4), "an equipped item is possessed");
    assert_eq!((local(&w, 2), local(&w, 3)), (0, 3), "sword then medpac");
    assert!(!flag_local(&w, 5), "the walk ended");
    assert_eq!(local(&w, 4), 0, "First restarts the walk");
    assert_eq!(local(&w, 5), 1, "the container's blaster");
    assert_eq!(local(&w, 6), 1);
    assert_eq!(local(&w, 7), 5);
    let st = w.scripts().unwrap();
    assert_eq!(st.globals.strings["syn_text"].as_bytes(), b"SYN_CREATURE");
    assert!(
        st.log.iter().any(|(_, t)| t == "SYN_SWORD"),
        "GetTag of an item: {:?}",
        st.log
    );
}

#[test]
fn invalid_and_non_item_objects_get_the_documented_answers() {
    let mut m = items_module();
    let sword = call("GetItemPossessedBy", vec![creature_tag(), s("syn_sword")]);
    m.script(
        "syn_probe",
        vec![
            // BASE_ITEM_INVALID is 256, stored wrapped in a signed byte: 0.
            // Use the stack size and validity instead.
            set_local(0, call("GetItemStackSize", vec![E::Invalid])),
            set_local(1, call("GetItemStackSize", vec![creature_tag()])),
            set_flag_local(0, call("GetIsObjectValid", vec![E::Invalid])),
            set_flag_local(1, call("GetIsObjectValid", vec![sword.clone()])),
            set_flag_local(
                2,
                call(
                    "GetIsObjectValid",
                    vec![call("GetItemPossessor", vec![creature_tag()])],
                ),
            ),
            set_flag_local(
                3,
                call(
                    "GetIsObjectValid",
                    vec![call("GetItemInSlot", vec![E::I(-1), creature_tag()])],
                ),
            ),
            set_flag_local(
                4,
                call(
                    "GetIsObjectValid",
                    vec![call("GetItemInSlot", vec![E::I(99), creature_tag()])],
                ),
            ),
            set_flag_local(
                5,
                call(
                    "GetIsObjectValid",
                    vec![call("GetFirstItemInInventory", vec![tag("SYN_DOOR")])],
                ),
            ),
            // Not creatures or containers: a door has no inventory, a
            // creature does, a container (HasInventory) does.
            set_flag_local(6, call("GetHasInventory", vec![tag("SYN_DOOR")])),
            set_flag_local(7, call("GetHasInventory", vec![creature_tag()])),
            set_flag_local(8, call("GetHasInventory", vec![plc_tag()])),
            // CreateItemOnObject on a door or an unknown template: invalid.
            set_flag_local(
                9,
                call(
                    "GetIsObjectValid",
                    vec![call(
                        "CreateItemOnObject",
                        vec![s("syn_medpac"), tag("SYN_DOOR"), E::I(1)],
                    )],
                ),
            ),
            set_flag_local(
                10,
                call(
                    "GetIsObjectValid",
                    vec![call(
                        "CreateItemOnObject",
                        vec![s("syn_not_there"), creature_tag(), E::I(1)],
                    )],
                ),
            ),
        ],
    )
    .on_module_load("syn_probe");
    let mut w = load(&m);
    idle(&mut w, 2);
    assert_eq!((local(&w, 0), local(&w, 1)), (0, 0));
    assert!(!flag_local(&w, 0) && flag_local(&w, 1));
    assert!(!flag_local(&w, 2) && !flag_local(&w, 3) && !flag_local(&w, 4) && !flag_local(&w, 5));
    assert!(!flag_local(&w, 6) && flag_local(&w, 7) && flag_local(&w, 8));
    assert!(!flag_local(&w, 9) && !flag_local(&w, 10));
    let st = w.item_stats();
    assert_eq!(st.bad_slot_reads, 2);
    assert!(st.not_an_item >= 1, "the creature was not an item");
    assert_eq!(st.template_unavailable["syn_not_there"], 1);
}

#[test]
fn base_item_type_of_a_non_item_is_the_registry_constant() {
    let mut m = items_module();
    // Compare against the constant: 256 does not fit a local number.
    m.script(
        "syn_probe",
        vec![set_flag_local(
            0,
            E::EqI(
                Box::new(call("GetBaseItemType", vec![creature_tag()])),
                Box::new(E::I(256)),
            ),
        )],
    )
    .on_module_load("syn_probe");
    let mut w = load(&m);
    idle(&mut w, 2);
    assert!(flag_local(&w, 0));
}

#[test]
fn create_item_on_object_through_a_script_merges_and_returns_the_item() {
    let mut m = items_module();
    m.script(
        "syn_probe",
        vec![
            // The returned item is the stack it merged into.
            set_local(
                0,
                call(
                    "GetItemStackSize",
                    vec![call(
                        "CreateItemOnObject",
                        vec![s("syn_medpac"), creature_tag(), E::I(3)],
                    )],
                ),
            ),
            // The default target is OBJECT_SELF (the module: refused).
            set_flag_local(
                0,
                call(
                    "GetIsObjectValid",
                    vec![call(
                        "CreateItemOnObject",
                        vec![s("syn_medpac"), E::SelfObj, E::I(1)],
                    )],
                ),
            ),
            // A new template named only by this script.
            d(
                "CreateItemOnObject",
                vec![s("syn_great"), call("GetFirstPC", vec![]), E::I(1)],
            ),
        ],
    )
    .on_module_load("syn_probe");
    let loaded = m.load(ScriptMode::Strict);
    let r = &loaded.report.items;
    assert_eq!(r.create_sites, 3);
    assert_eq!(r.create_sites_constant, 3);
    assert_eq!(r.create_named, 2);
    assert_eq!(r.create_loaded, 1, "syn_great was named only by the script");
    let mut w = loaded.world;
    idle(&mut w, 2);
    assert_eq!(local(&w, 0), 8);
    assert!(!flag_local(&w, 0));
    assert_eq!(pack(&w, creature()), vec![(SWORD, 1), (MEDPAC, 8)]);
    assert_eq!(pack(&w, player()), vec![(GREAT, 1)]);
    assert_eq!(w.item_stats().created, 1);
    assert_eq!(w.item_stats().merged_units, 3);
}

#[test]
fn stack_size_and_destroy_routines() {
    let mut m = items_module();
    let med = call("GetItemPossessedBy", vec![creature_tag(), s("syn_medpac")]);
    let sword = call("GetItemPossessedBy", vec![creature_tag(), s("syn_sword")]);
    m.script(
        "syn_probe",
        vec![
            d("SetItemStackSize", vec![med.clone(), E::I(12)]),
            set_local(0, call("GetItemStackSize", vec![med.clone()])),
            d("SetItemStackSize", vec![med.clone(), E::I(99)]),
            set_local(1, call("GetItemStackSize", vec![med.clone()])),
            d("SetItemNonEquippable", vec![sword.clone(), E::I(1)]),
            d(
                "DestroyObject",
                vec![med.clone(), E::F(0.0), E::I(0), E::F(0.0)],
            ),
            set_flag_local(0, call("GetIsObjectValid", vec![med.clone()])),
            // A delayed destroy of an item is done at once (counted).
            d(
                "DestroyObject",
                vec![sword.clone(), E::F(5.0), E::I(0), E::F(0.0)],
            ),
            set_flag_local(1, call("GetIsObjectValid", vec![sword.clone()])),
        ],
    )
    .on_module_load("syn_probe");
    let mut w = load(&m);
    idle(&mut w, 2);
    assert_eq!((local(&w, 0), local(&w, 1)), (12, 20));
    assert!(!flag_local(&w, 0) && !flag_local(&w, 1));
    assert!(w.inventory_of(creature()).is_empty());
    assert_eq!(w.item_stats().destroyed, 2);
    assert_eq!(w.item_stats().destroy_delay_ignored, 1);
}

#[test]
fn plot_flags_read_and_write_the_item() {
    let mut m = items_module();
    let sword = call("GetItemPossessedBy", vec![creature_tag(), s("syn_sword")]);
    let med = call("GetItemPossessedBy", vec![creature_tag(), s("syn_medpac")]);
    m.script(
        "syn_probe",
        vec![
            set_flag_local(0, call("GetPlotFlag", vec![sword.clone()])),
            set_flag_local(1, call("GetPlotFlag", vec![med.clone()])),
            d("SetPlotFlag", vec![sword.clone(), E::I(0)]),
            d("SetPlotFlag", vec![med.clone(), E::I(1)]),
            set_flag_local(2, call("GetPlotFlag", vec![sword.clone()])),
            set_flag_local(3, call("GetPlotFlag", vec![med.clone()])),
        ],
    )
    .on_module_load("syn_probe");
    let mut w = load(&m);
    idle(&mut w, 2);
    assert!(flag_local(&w, 0) && !flag_local(&w, 1));
    assert!(!flag_local(&w, 2) && flag_local(&w, 3));
    assert!(w.item(find(&w, creature(), MEDPAC)).unwrap().plot);
}

#[test]
fn equip_unequip_give_and_take_run_on_the_action_queue() {
    let mut m = items_module();
    let sword = call("GetItemPossessedBy", vec![creature_tag(), s("syn_sword")]);
    let blaster = call("GetItemPossessedBy", vec![plc_tag(), s("syn_blaster")]);
    m.script(
        "syn_probe",
        vec![
            // The creature takes the blaster from the container, equips the
            // sword, then hands the blaster to the player.
            on_creature(vec![
                d("ActionTakeItem", vec![blaster.clone(), plc_tag()]),
                d("ActionEquipItem", vec![sword.clone(), E::I(4), E::I(0)]),
                d(
                    "ActionGiveItem",
                    vec![blaster.clone(), call("GetFirstPC", vec![])],
                ),
            ]),
        ],
    )
    .on_module_load("syn_probe");
    let mut w = load(&m);
    // Nothing happens before the actions run; they take one tick each.
    assert_eq!(w.item_in_slot(creature(), slots::RIGHT_WEAPON), None);
    idle(&mut w, 2);
    assert_eq!(pack(&w, plc()), vec![(MEDPAC, 5), (MEDPAC, 5)]);
    assert_eq!(
        w.item_in_slot(creature(), slots::RIGHT_WEAPON)
            .map(|i| base_of(&w, i)),
        None,
        "the queue is one action per tick"
    );
    idle(&mut w, 6);
    assert_eq!(
        w.item_in_slot(creature(), slots::RIGHT_WEAPON)
            .map(|i| base_of(&w, i)),
        Some(SWORD)
    );
    assert_eq!(pack(&w, player()), vec![(BLASTER, 1)]);
    assert_eq!(pack(&w, creature()), vec![(MEDPAC, 5)]);
    assert_eq!(
        (w.item_stats().equips, w.item_stats().transfers),
        (1, 2),
        "{:?}",
        w.item_stats()
    );
}

#[test]
fn queued_item_actions_refuse_what_the_actor_does_not_hold() {
    let mut m = items_module();
    let sword = call("GetItemPossessedBy", vec![creature_tag(), s("syn_sword")]);
    let blaster = call("GetItemPossessedBy", vec![plc_tag(), s("syn_blaster")]);
    m.script(
        "syn_probe",
        vec![on_creature(vec![
            // The blaster is the container's: a give and an equip refuse.
            d(
                "ActionGiveItem",
                vec![blaster.clone(), call("GetFirstPC", vec![])],
            ),
            d("ActionEquipItem", vec![blaster.clone(), E::I(4), E::I(0)]),
            // The sword is the creature's: a take from the container refuses.
            d("ActionTakeItem", vec![sword.clone(), plc_tag()]),
            // The slot is not allowed (replaced by the next request: a
            // pending equip of the same item is updated in place
            d("ActionEquipItem", vec![sword.clone(), E::I(0), E::I(0)]),
            // An out-of-range slot number.
            d("ActionEquipItem", vec![sword.clone(), E::I(-3), E::I(0)]),
            d("ActionUnequipItem", vec![sword.clone(), E::I(0)]),
        ])],
    )
    .on_module_load("syn_probe");
    let mut w = load(&m);
    let before = w.saved_items();
    idle(&mut w, 12);
    assert_eq!(w.saved_items(), before, "nothing moved");
    let r = &w.item_stats().refused;
    assert_eq!(r["give:not_possessed"], 1);
    assert_eq!(r["equip:not_possessed"], 1);
    assert_eq!(r["take:not_possessed"], 1);
    assert!(!r.contains_key("equip:slot_not_allowed"), "merged away");
    assert_eq!(r["equip:bad_slot"], 1);
    assert_eq!(r["unequip:not_equipped"], 1);
}

#[test]
fn give_item_moves_at_once_from_whoever_holds_it() {
    let mut m = items_module();
    let body = call("GetItemInSlot", vec![E::I(1), creature_tag()]);
    m.script(
        "syn_probe",
        vec![
            d("GiveItem", vec![body.clone(), call("GetFirstPC", vec![])]),
            d("GiveItem", vec![E::Invalid, call("GetFirstPC", vec![])]),
        ],
    )
    .on_module_load("syn_probe");
    let mut w = load(&m);
    idle(&mut w, 2);
    assert_eq!(w.item_in_slot(creature(), slots::BODY), None);
    assert_eq!(pack(&w, player()), vec![(ARMOUR, 1)]);
}

#[test]
fn equip_most_damaging_picks_by_dice_and_keeps_a_better_weapon() {
    let mut m = items_module();
    let blaster = call("GetItemPossessedBy", vec![plc_tag(), s("syn_blaster")]);
    // Take the blaster, then ask for the most damaging melee weapon (the
    // sword), then the most damaging ranged one (the blaster, which sends
    // the sword back to the pack), then the same again (the weapon in hand
    // is already the best: nothing changes).
    m.script(
        "syn_probe",
        vec![on_creature(vec![
            d("ActionTakeItem", vec![blaster, plc_tag()]),
            d("ActionEquipMostDamagingMelee", vec![E::Invalid, E::I(0)]),
            d("ActionEquipMostDamagingRanged", vec![E::Invalid]),
            d("ActionEquipMostDamagingRanged", vec![E::Invalid]),
        ])],
    )
    .on_module_load("syn_probe");
    let mut w = load(&m);
    idle(&mut w, 2);
    assert_eq!(
        w.item_in_slot(creature(), slots::RIGHT_WEAPON)
            .map(|i| base_of(&w, i)),
        None,
        "the melee request has not run yet"
    );
    idle(&mut w, 1);
    assert_eq!(
        w.item_in_slot(creature(), slots::RIGHT_WEAPON)
            .map(|i| base_of(&w, i)),
        Some(SWORD)
    );
    idle(&mut w, 8);
    assert_eq!(
        w.item_in_slot(creature(), slots::RIGHT_WEAPON)
            .map(|i| base_of(&w, i)),
        Some(BLASTER)
    );
    assert!(pack(&w, creature()).contains(&(SWORD, 1)));
    assert_eq!(w.item_stats().equips, 2, "the last request changed nothing");
    assert_eq!(
        w.item_stats().unmodelled["ActionEquipMostDamagingMelee:versus"],
        1
    );
}

/// (66a) The synthetic `baseitems.2da` with the sword also taking the left
/// weapon slot.
fn baseitems_with_a_left_hand_sword() -> Vec<u8> {
    use cotoroid_formats::twoda::TwoDa;
    let t = TwoDa::parse(&baseitems()).expect("2da");
    let columns: Vec<String> = t.columns.clone();
    let slots_col = t.column_index("equipableslots").expect("column");
    let mut out = TwoDa::new(columns);
    for row in 0..t.row_count() {
        out.push_row(
            (0..t.column_count())
                .map(|c| {
                    if row == SWORD as usize && c == slots_col {
                        Some("0x30".to_owned())
                    } else {
                        t.cell(row, c).map(str::to_owned)
                    }
                })
                .collect(),
        );
    }
    out.to_binary().expect("2da")
}

#[test]
fn equip_most_damaging_melee_with_the_off_hand_flag_fills_the_left_hand() {
    let mut m = items_module();
    m.file("baseitems.2da", baseitems_with_a_left_hand_sword());
    m.script(
        "syn_probe",
        vec![on_creature(vec![d(
            "ActionEquipMostDamagingMelee",
            vec![E::Invalid, E::I(1)],
        )])],
    )
    .on_module_load("syn_probe");
    let mut w = load(&m);
    idle(&mut w, 4);
    assert_eq!(
        w.item_in_slot(creature(), slots::LEFT_WEAPON)
            .map(|i| base_of(&w, i)),
        Some(SWORD),
        "the off-hand request equips the left hand"
    );
    assert_eq!(w.item_in_slot(creature(), slots::RIGHT_WEAPON), None);
}

#[test]
fn a_queued_item_action_is_not_a_committed_kind() {
    use cotoroid_core::script::{Action, QueuedAction, steer_cancels};
    use cotoroid_protocol::ActionId;
    let action = Action::Item(cotoroid_core::items::ItemAction::Equip {
        item: ItemId(0),
        slot: slots::RIGHT_WEAPON,
    });
    assert!(!action.is_committed());
    for started in [false, true] {
        let q = QueuedAction {
            id: ActionId(1),
            action: action.clone(),
            started,
            user: false,
        };
        assert!(steer_cancels(&q), "started: {started}");
    }
}

// ---- containers --------------------------------------------------------------------

#[test]
fn opening_a_container_reports_its_contents_as_ids_and_counts() {
    let mut w = content_world();
    let (action, events) = {
        let (first, _) = w.step(&[cmd(1, interact(plc(), QueueMode::Replace))]);
        let action = queued_action(&first, 1).expect("accepted");
        let mut events = first;
        events.extend(until_outcome(&mut w, action, 2_000));
        (action, events)
    };
    let effect = events.iter().find_map(|e| match e {
        CoreEvent::InteractionCompleted {
            action: a, effect, ..
        } if *a == action => Some(*effect),
        _ => None,
    });
    assert_eq!(effect, Some(InteractEffect::ContainerOpened));
    let st = w.item_stats();
    assert_eq!(st.containers_opened, 1);
    assert_eq!(st.container_items_listed, 3);
    let open = &st.container_log[0];
    assert_eq!((open.container, open.actor), (plc(), player()));
    let listed: Vec<(i32, u32)> = open.items.iter().map(|(_, b, n)| (*b, *n)).collect();
    assert_eq!(listed, vec![(BLASTER, 1), (MEDPAC, 5), (MEDPAC, 5)]);
    // The ids are the items' own.
    for (id, base, _) in &open.items {
        assert_eq!(base_of(&w, *id), *base);
        assert_eq!(w.items().owner_of(*id), Some(plc()));
    }
    // Opening does not move anything.
    assert_eq!(pack(&w, plc()).len(), 3);
}

#[test]
fn an_empty_container_opens_with_no_items() {
    let mut m = items_module();
    m.set("syn_p2.utp", "Useable", Value::Byte(1));
    m.set("syn_p2.utp", "HasInventory", Value::Byte(1));
    let mut w = load(&m);
    assert!(w.inventory_of(plc2()).is_empty());
    let (first, _) = w.step(&[cmd(1, interact(plc2(), QueueMode::Replace))]);
    let action = queued_action(&first, 1).expect("accepted");
    let events = until_outcome(&mut w, action, 3_000);
    assert!(
        events.iter().any(|e| matches!(
            e,
            CoreEvent::InteractionCompleted {
                effect: InteractEffect::ContainerOpened,
                ..
            }
        )),
        "{events:?}"
    );
    let st = w.item_stats();
    assert_eq!((st.containers_opened, st.container_items_listed), (1, 0));
    assert!(st.container_log[0].items.is_empty());
}

// ---- saved state, handles and determinism -------------------------------------------

#[test]
fn the_saved_items_round_trip_through_serde_and_restore() {
    let mut w = content_world();
    let sword = find(&w, creature(), SWORD);
    w.equip_item(creature(), sword, slots::RIGHT_WEAPON)
        .unwrap();
    w.create_item_on("syn_medpac", player(), 25).unwrap();
    let saved = w.saved_items();
    let json = serde_json::to_string(&saved).unwrap();
    let back: ItemStore = serde_json::from_str(&json).unwrap();
    assert_eq!(back, saved);
    assert_eq!(serde_json::to_string(&back).unwrap(), json);
    // Restore into a fresh world of the same module.
    let mut fresh = content_world();
    assert_eq!(fresh.restore_items(back), 0);
    assert_eq!(fresh.saved_items(), saved);
    assert_eq!(equipped_weapon(&fresh, creature()), Some(sword));
    // Items of an entity the world does not have are dropped and counted.
    let store = fresh.saved_items();
    let stray = Item {
        template: None,
        tag: String::new(),
        base_item: 0,
        stack_size: 1,
        charges: 0,
        plot: false,
        identified: false,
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
        location: ItemLocation::Inventory(EntityId::new(500, 0)),
    };
    let mut json = serde_json::to_value(&store).unwrap();
    json["items"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!([9999, stray]));
    let store: ItemStore = serde_json::from_value(json).unwrap();
    assert_eq!(fresh.restore_items(store), 1);
    assert_eq!(fresh.items().len(), saved.len());
}

#[test]
fn item_handles_are_script_objects_outside_the_entity_space() {
    let w = content_world();
    for (id, _) in w.items().iter() {
        let h = encode_item_object(id);
        assert_eq!(decode_item_object(h), Some(id));
        assert_eq!(cotoroid_core::script::decode_object(h), None);
    }
}

#[test]
fn the_same_module_and_seed_give_the_same_items_and_hash() {
    let run = |seed: u64| {
        let mut m = items_module();
        let blaster = call("GetItemPossessedBy", vec![plc_tag(), s("syn_blaster")]);
        m.script(
            "syn_probe",
            vec![
                on_creature(vec![
                    d("ActionTakeItem", vec![blaster, plc_tag()]),
                    d("ActionEquipMostDamagingRanged", vec![E::Invalid]),
                ]),
                d(
                    "CreateItemOnObject",
                    vec![s("syn_medpac"), creature_tag(), E::I(30)],
                ),
            ],
        )
        .on_module_load("syn_probe");
        let mut w = m
            .load_seeded(cotoroid_core::script::ScriptConfig::default(), seed)
            .world;
        let mut events = Vec::new();
        for _ in 0..30 {
            events.extend(w.step(&[]).0);
        }
        (
            w.saved_items(),
            determinism_hash(&events, &w.snapshot()).unwrap(),
        )
    };
    let a = run(5);
    let b = run(5);
    assert_eq!(a, b);
    assert_eq!(
        serde_json::to_string(&a.0).unwrap(),
        serde_json::to_string(&b.0).unwrap()
    );
    // The items do not depend on the world seed.
    assert_eq!(run(6).0, a.0);
}

#[test]
fn the_base_item_table_can_be_built_from_rows() {
    let t = BaseItemTable::from_rows(vec![BaseItemRow {
        label: "x".into(),
        equipable_slots: slots::flag(slots::HEAD),
        max_stack: 3,
        ranged: false,
        dice: None,
        critical_threat: None,
        critical_multiplier: None,
        weapon_type: None,
        item_class: None,
        weapon_wield: None,
        item_type: None,
        cost_per_mille: None,
        restrict: Default::default(),
    }]);
    assert!(t.get(0).unwrap().allows(slots::HEAD));
    assert_eq!(t.len(), 1);
}

#[test]
fn nothing_here_runs_without_scripts() {
    // A world loaded with scripts off still has its items; the routines and
    // actions need scripts, the operations do not.
    let m = items_module();
    let loaded = m.load(ScriptMode::Off);
    let mut w = loaded.world;
    assert_eq!(w.items().len(), 6);
    // The templates the item lists named are available without scripts; the
    // ones only a script names are not (nothing scans the programs).
    assert!(w.create_item_on("syn_medpac", creature(), 1).is_ok());
    assert_eq!(
        w.create_item_on("syn_great", creature(), 1),
        Err(ItemRefusal::TemplateUnavailable)
    );
    let sword = find(&w, creature(), SWORD);
    w.equip_item(creature(), sword, slots::RIGHT_WEAPON)
        .unwrap();
    assert_eq!(equipped_weapon(&w, creature()), Some(sword));
}

#[test]
fn a_computed_template_is_found_when_the_program_holds_its_name() {
    let mut m = items_module();
    // `string sItem = "syn_great"; CreateItemOnObject(sItem, creature, 1);`
    // The template is not a constant at the call, but it is a constant of the
    // program and the stack holds it. A name that is no template is not read.
    m.script(
        "syn_probe",
        vec![
            St::Local(s("syn_great")),
            d(
                "CreateItemOnObject",
                vec![E::Var(0), creature_tag(), E::I(1)],
            ),
            d("PrintString", vec![s("syn_no_such_template")]),
        ],
    )
    .on_module_load("syn_probe");
    let loaded = m.load(ScriptMode::Strict);
    let r = &loaded.report.items;
    assert_eq!(
        (
            r.create_sites,
            r.create_sites_constant,
            r.create_sites_computed
        ),
        (1, 0, 1)
    );
    assert_eq!(
        r.create_probed, 3,
        "the template name, the print text and the creature tag"
    );
    assert_eq!(r.create_probe_hits, 1);
    assert!(
        !r.templates_missing
            .contains(&"syn_no_such_template".to_owned()),
        "a probe is a lookup, not a read"
    );
    let mut w = loaded.world;
    idle(&mut w, 2);
    assert_eq!(pack(&w, creature()).first(), Some(&(GREAT, 1)));
}

/// ADR-0025 amendment 23: a name built as `"prefix" + IntToString(n)` (all
/// of KotOR II's random loot) is found by its prefix: the templates of the
/// stack that are the prefix and one to three digits.
#[test]
fn a_template_named_by_a_prefix_and_a_number_is_found() {
    let mut m = items_module();
    for name in [
        "syn_lt_07",
        "syn_lt_112",
        "syn_lt_1234",
        "syn_lt_7a",
        "syn_l",
        "syn_lt_3_12",
        "syn_lt_3_x",
    ] {
        m.file(
            &format!("{name}.uti"),
            uti(
                name,
                vec![("BaseItem", Value::Int(GREAT)), ("Tag", tag_of(name))],
            ),
        );
    }
    let prefix = |text| {
        E::AddS(
            Box::new(s(text)),
            Box::new(call("IntToString", vec![E::I(7)])),
        )
    };
    m.script(
        "syn_probe",
        vec![d(
            "CreateItemOnObject",
            vec![prefix("syn_lt_0"), creature_tag(), E::I(1)],
        )],
    )
    .on_module_load("syn_probe");
    let loaded = m.load(ScriptMode::Strict);
    // Only "syn_lt_0" is a constant here: "07" is its "7".
    assert_eq!(loaded.report.items.create_numbered, 1);
    let mut w = loaded.world;
    idle(&mut w, 2);
    assert_eq!(pack(&w, creature()).first(), Some(&(GREAT, 1)));
    // The longer prefix takes one to three digits and nothing else.
    m.script(
        "syn_probe",
        vec![d(
            "CreateItemOnObject",
            vec![prefix("syn_lt_"), creature_tag(), E::I(1)],
        )],
    );
    let mut w = m.load(ScriptMode::Strict).world;
    for (name, found) in [
        ("syn_lt_07", true),
        ("syn_lt_112", true),
        ("syn_lt_1234", false),
        ("syn_lt_7a", false),
        ("syn_l", false),
        ("syn_lt_3_12", true),
        ("syn_lt_3_x", false),
    ] {
        assert_eq!(
            w.create_item_on(name, creature(), 1).is_ok(),
            found,
            "{name}"
        );
    }
}

/// The content world with `syn_robe`, a stackable item worn on the body.
fn robe_world() -> World {
    const ROBE: i32 = 6;
    let mut m = items_module();
    let mut table = baseitems_table();
    let cells = [
        "syn_robe", "0x2", "10", "0", "****", "****", "****", "****", "****",
    ];
    table.push_row(
        cells
            .iter()
            .map(|c| (*c != "****").then(|| (*c).to_owned()))
            .collect(),
    );
    m.file("baseitems.2da", table.to_binary().unwrap());
    m.file(
        "syn_robe.uti",
        uti(
            "syn_robe",
            vec![("BaseItem", Value::Int(ROBE)), ("Tag", tag_of("syn_robe"))],
        ),
    );
    // A pack entry makes the template known to the world.
    m.set(
        "syn_c.utc",
        "ItemList",
        Value::List(vec![
            flagged_entry("syn_sword"),
            flagged_entry("syn_medpac"),
            inventory_entry("syn_robe"),
        ]),
    );
    load(&m)
}

/// ADR-0025 amendment 29: an item
/// pushed out of its slot joins a stack of the same charges, and no other.
#[test]
fn an_item_pushed_out_of_its_slot_joins_an_equal_stack() {
    let mut w = robe_world();
    let full = w.create_item_on("syn_robe", player(), 3).unwrap();
    w.update_item(full, |i| i.charges = 5);
    let each = |w: &World, id| w.item(id).map(|i| (i.stack_size, i.charges));

    // Full for full: the stack is whole again but for the one worn.
    w.equip_item(player(), full, slots::BODY).unwrap();
    let first = w.item_in_slot(player(), slots::BODY).unwrap();
    let swap = CoreCommand::Equip {
        actor: player(),
        item: full,
        slot: slots::BODY,
    };
    let (events, _) = w.step(&[cmd(90, swap)]);
    assert_eq!(each(&w, full), Some((2, 5)));
    assert_eq!(each(&w, first), None, "it is part of the stack");
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::ItemEquipped { displaced: Some(d), .. } if *d == full
    )));

    // One used once stays apart; a second one joins it.
    let mut used = Vec::new();
    for _ in 0..2 {
        let worn = w.item_in_slot(player(), slots::BODY).unwrap();
        w.update_item(worn, |i| i.charges = 4);
        used.push(worn);
        w.equip_item(player(), full, slots::BODY).unwrap();
    }
    assert_eq!(each(&w, used[0]), Some((2, 4)));
    assert_eq!(each(&w, used[1]), None);
    assert_eq!(w.item_in_slot(player(), slots::BODY), Some(full));
    assert_eq!(each(&w, full), Some((1, 5)), "the last full one is worn");
}

/// The item pushed out never merges into the one that takes its place.
#[test]
fn swapping_two_equal_items_leaves_one_worn_and_one_in_the_pack() {
    let mut w = robe_world();
    let one = w.create_item_on("syn_robe", player(), 1).unwrap();
    w.equip_item(player(), one, slots::BODY).unwrap();
    let two = w.create_item_on("syn_robe", player(), 1).unwrap();
    assert_ne!(one, two);
    w.equip_item(player(), two, slots::BODY).unwrap();
    assert_eq!(w.item_in_slot(player(), slots::BODY), Some(two));
    for id in [one, two] {
        assert_eq!(w.item(id).unwrap().stack_size, 1);
    }
    assert_eq!(
        w.item(one).unwrap().location,
        ItemLocation::Inventory(player())
    );
}

/// ADR-0025 amendment 14: equipping from a stack wears one unit and the pack
/// keeps the rest, so every member can wear one (a looted pile of disguises);
/// taking it off merges it back.
#[test]
fn equipping_from_a_stack_wears_one_unit_and_leaves_the_rest() {
    let mut w = robe_world();
    let stack = w.create_item_on("syn_robe", player(), 3).unwrap();
    assert_eq!(w.item(stack).unwrap().stack_size, 3);
    let created = w.item_stats().created;

    w.equip_item(player(), stack, slots::BODY).unwrap();
    let worn = w.item_in_slot(player(), slots::BODY).unwrap();
    assert_ne!(worn, stack, "a unit split off is worn, not the stack");
    assert_eq!(w.item(worn).unwrap().stack_size, 1);
    assert_eq!(
        w.item(stack).unwrap().stack_size,
        2,
        "the pack keeps the rest"
    );
    assert!(w.inventory_of(player()).contains(&stack));
    assert_eq!(w.item_stats().created, created + 1);

    // Equipping the same unit again changes nothing; the stack stays at 2.
    w.equip_item(player(), worn, slots::BODY).unwrap();
    assert_eq!(w.item(stack).unwrap().stack_size, 2);

    // Taking it off merges the unit back into the stack.
    w.unequip_item(player(), worn).unwrap();
    assert_eq!(w.item_in_slot(player(), slots::BODY), None);
    assert_eq!(w.item(stack).unwrap().stack_size, 3);
    assert!(w.item(worn).is_none(), "the unit merged into the stack");

    // A single unit moves as before.
    let one = w.create_item_on("syn_armour", player(), 1).unwrap();
    w.equip_item(player(), one, slots::BODY).unwrap();
    assert_eq!(w.item_in_slot(player(), slots::BODY), Some(one));
}

/// ADR-0025 amendment 15: a party member's inventory is the party's pack, so
/// `GetItemPossessedBy` on the player finds an item a companion carries.
/// Before the companion joins, the player does not have it.
#[test]
fn get_item_possessed_by_searches_the_whole_party_pack() {
    let mut m = items_module();
    let pc = || call("GetFirstPC", vec![]);
    let has_medpac = || {
        call(
            "GetIsObjectValid",
            vec![call("GetItemPossessedBy", vec![pc(), s("syn_medpac")])],
        )
    };
    m.script(
        "syn_probe",
        vec![
            set_flag_local(0, has_medpac()),
            d("AddToParty", vec![creature_tag(), pc()]),
            set_flag_local(1, has_medpac()),
            // The companion's worn armour is its own, not the pack's.
            set_flag_local(
                2,
                call(
                    "GetIsObjectValid",
                    vec![call("GetItemPossessedBy", vec![pc(), s("syn_armour")])],
                ),
            ),
        ],
    )
    .on_module_load("syn_probe");
    let mut w = load(&m);
    idle(&mut w, 2);
    assert!(
        !flag_local(&w, 0),
        "not the player's before the companion joins"
    );
    assert!(
        flag_local(&w, 1),
        "found in the companion's pack after it joins"
    );
    assert!(
        !flag_local(&w, 2),
        "a companion's equipment is not searched"
    );
}

/// `GetObjectByTag` finds an item someone carries, the party's
/// before any other, after the objects that stand in the module.
#[test]
fn get_object_by_tag_finds_carried_items_the_partys_first() {
    let mut m = items_module();
    let by_tag = |t: &str, n: i32| call("GetObjectByTag", vec![s(t), E::I(n)]);
    let valid = |o: E| call("GetIsObjectValid", vec![o]);
    m.script(
        "syn_probe",
        vec![
            set_flag_local(0, valid(by_tag("SYN_sword", 0))),
            set_flag_local(1, valid(by_tag("syn_sword", 1))),
            d(
                "CreateItemOnObject",
                vec![s("syn_sword"), call("GetFirstPC", vec![]), E::I(1)],
            ),
            set_flag_local(2, valid(by_tag("syn_sword", 1))),
            set_flag_local(3, valid(by_tag("syn_sword", 2))),
            // The first is the player's, though it was made last.
            d(
                "DestroyObject",
                vec![by_tag("syn_sword", 0), E::F(0.0), E::I(0), E::F(0.0)],
            ),
            set_flag_local(
                4,
                valid(call(
                    "GetItemPossessedBy",
                    vec![creature_tag(), s("syn_sword")],
                )),
            ),
            set_flag_local(
                5,
                valid(call(
                    "GetItemPossessedBy",
                    vec![call("GetFirstPC", vec![]), s("syn_sword")],
                )),
            ),
        ],
    )
    .on_module_load("syn_probe");
    let mut w = load(&m);
    idle(&mut w, 1);
    assert_eq!(
        (0..6).map(|i| flag_local(&w, i)).collect::<Vec<_>>(),
        [true, false, true, false, true, false]
    );
}
