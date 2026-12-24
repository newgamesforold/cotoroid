// SPDX-License-Identifier: GPL-3.0-or-later

//! One party pack (ADR-0058): what reaches any party member goes into the
//! player's pack, stacks merge across the party, and a joining creature's
//! pack joins it.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::interact_common;
use crate::items_common;

use cotoroid_core::World;
use cotoroid_core::items::slots;

use interact_common::{creature, load, player};
use items_common::{MEDPAC, SWORD, items_module};

/// The items module with the creature joined as NPC 1.
fn joined() -> World {
    let mut w = load(&items_module());
    w.party_add_member(1, creature()).expect("joins");
    w
}

fn medpac_stacks(w: &World, owner: cotoroid_protocol::EntityId) -> Vec<u32> {
    w.inventory_of(owner)
        .iter()
        .filter_map(|id| w.item(*id))
        .filter(|i| i.base_item == MEDPAC)
        .map(|i| i.stack_size)
        .collect()
}

#[test]
fn a_joining_creatures_pack_joins_the_party_pack_adr58() {
    let mut w = load(&items_module());
    assert!(
        !w.inventory_of(creature()).is_empty(),
        "the creature has a pack"
    );
    let before = w.inventory_of(player()).len();
    w.party_add_member(1, creature()).expect("joins");
    assert!(w.inventory_of(creature()).is_empty());
    assert!(w.inventory_of(player()).len() > before);
    assert_eq!(w.pack_holder(creature()), player());
    assert_eq!(w.pack_of(creature()), w.inventory_of(player()));
    assert!(w.item_stats().pooled > 0);
}

#[test]
fn units_given_to_any_member_make_one_stack_adr58() {
    // The stack undercount: a member's medpacs and the player's were two
    // stacks, and `GetNumStackedItems` of the first saw only one of them.
    let mut w = joined();
    let start: u32 = medpac_stacks(&w, player()).iter().sum();
    w.create_item_on("syn_medpac", player(), 2).expect("made");
    w.create_item_on("syn_medpac", creature(), 3).expect("made");
    assert!(medpac_stacks(&w, creature()).is_empty());
    assert_eq!(medpac_stacks(&w, player()), vec![start + 5], "one stack");
}

#[test]
fn a_member_equips_from_the_party_pack_and_unequips_into_it_adr58() {
    let mut w = joined();
    let sword = w
        .inventory_of(player())
        .iter()
        .copied()
        .find(|id| w.item(*id).is_some_and(|i| i.base_item == SWORD))
        .expect("the creature's sword is in the party pack");
    w.equip_item(creature(), sword, slots::RIGHT_WEAPON)
        .expect("wields");
    assert_eq!(w.item_in_slot(creature(), slots::RIGHT_WEAPON), Some(sword));
    w.unequip_item(creature(), sword).expect("takes it off");
    assert!(w.inventory_of(creature()).is_empty());
    assert!(w.inventory_of(player()).contains(&sword));
}

#[test]
fn a_creature_outside_the_party_keeps_its_own_pack_adr58() {
    let mut w = load(&items_module());
    assert_eq!(w.pack_holder(creature()), creature());
    let before = w.inventory_of(creature()).len();
    w.create_item_on("syn_medpac", creature(), 1).expect("made");
    assert!(w.inventory_of(creature()).len() >= before);
    assert!(!medpac_stacks(&w, creature()).is_empty());
}
