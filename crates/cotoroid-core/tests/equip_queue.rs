// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! `ActionEquipItem` on the action queue and body armour in combat:
//! a pending equip for the same slot or item is
//! updated in place; the equip completes in the pass it reaches the front;
//! body armour cannot be changed while the creature is in combat. Synthetic
//! module only.

use crate::interact_common;
use crate::items_common;
use crate::scripts_common;

use cotoroid_core::World;
use cotoroid_core::items::{ItemId, slots};
use cotoroid_protocol::{CommandId, CoreCommand, EntityId};

use interact_common::{creature, idle, load, outcome, player};
use items_common::*;
use scripts_common::{E, act, call, d, s, tag};

fn find(w: &World, owner: EntityId, base: i32) -> ItemId {
    w.inventory_of(owner)
        .iter()
        .copied()
        .find(|id| w.item(*id).unwrap().base_item == base)
        .unwrap_or_else(|| panic!("no item of base {base}"))
}

fn creature_tag() -> E {
    tag("SYN_CREATURE")
}

fn on_creature(body: Vec<scripts_common::St>) -> scripts_common::St {
    d("AssignCommand", vec![creature_tag(), act(body)])
}

/// Two requests for the same slot queue one: the later item replaces the
/// pending one, and the equip runs when it reaches the front.
#[test]
fn a_pending_equip_for_the_same_slot_is_updated_in_place() {
    let mut m = items_module();
    let sword = call("GetItemPossessedBy", vec![creature_tag(), s("syn_sword")]);
    let blaster = call(
        "GetItemPossessedBy",
        vec![
            call("GetObjectByTag", vec![s("SYN_PLC"), E::I(0)]),
            s("syn_blaster"),
        ],
    );
    m.script(
        "syn_probe",
        vec![on_creature(vec![
            d(
                "ActionTakeItem",
                vec![
                    blaster.clone(),
                    call("GetObjectByTag", vec![s("SYN_PLC"), E::I(0)]),
                ],
            ),
            d("ActionWait", vec![E::F(2.0)]),
            d("ActionEquipItem", vec![sword.clone(), E::I(4), E::I(0)]),
            // Same slot: replaces the pending request instead of adding.
            d("ActionEquipItem", vec![blaster.clone(), E::I(4), E::I(1)]),
        ])],
    )
    .on_module_load("syn_probe");
    let mut w = load(&m);
    idle(&mut w, 2);
    let len = w.scripts().unwrap().objects[&creature()].actions.len();
    assert_eq!(len, 2, "the wait and one equip (the take has run)");
    idle(&mut w, 400);
    let held = w.item_in_slot(creature(), slots::RIGHT_WEAPON).unwrap();
    assert_eq!(w.item(held).unwrap().base_item, BLASTER);
    assert_eq!(w.item_stats().equips, 1, "the sword was never equipped");
    assert_eq!(w.scripts().unwrap().objects[&creature()].actions.len(), 0);
}

/// The same item asked for another slot also updates the pending request.
#[test]
fn a_pending_equip_of_the_same_item_is_updated_in_place() {
    let mut m = items_module();
    let sword = call("GetItemPossessedBy", vec![creature_tag(), s("syn_sword")]);
    m.script(
        "syn_probe",
        vec![on_creature(vec![
            d("ActionWait", vec![E::F(2.0)]),
            d("ActionEquipItem", vec![sword.clone(), E::I(0), E::I(0)]),
            d("ActionEquipItem", vec![sword.clone(), E::I(4), E::I(0)]),
        ])],
    )
    .on_module_load("syn_probe");
    let mut w = load(&m);
    idle(&mut w, 2);
    assert_eq!(w.scripts().unwrap().objects[&creature()].actions.len(), 2);
    idle(&mut w, 400);
    assert!(w.item_in_slot(creature(), slots::RIGHT_WEAPON).is_some());
    // The first request (slot 0, not allowed) never ran.
    assert!(
        !w.item_stats()
            .refused
            .contains_key("equip:slot_not_allowed")
    );
}

/// An equip that reaches the front completes in that pass, whatever
/// `bInstant` says.
#[test]
fn an_equip_completes_in_the_pass_it_reaches_the_front_whatever_binstant() {
    for instant in [0, 1] {
        let mut m = items_module();
        let sword = call("GetItemPossessedBy", vec![creature_tag(), s("syn_sword")]);
        m.script(
            "syn_probe",
            vec![on_creature(vec![d(
                "ActionEquipItem",
                vec![sword, E::I(4), E::I(instant)],
            )])],
        )
        .on_module_load("syn_probe");
        let mut w = load(&m);
        idle(&mut w, 2);
        assert!(
            w.item_in_slot(creature(), slots::RIGHT_WEAPON).is_some(),
            "instant={instant}"
        );
        assert_eq!(w.scripts().unwrap().objects[&creature()].actions.len(), 0);
    }
}

/// A script changes body armour in combat too (observed in the original game);
/// only the player's command is refused.
#[test]
fn a_script_changes_body_armour_in_combat() {
    let mut w = load(&items_module());
    w.create_item_on("syn_armour", creature(), 1).unwrap();
    let spare = find(&w, creature(), ARMOUR);
    assert_ne!(w.item_in_slot(creature(), slots::BODY), Some(spare));
    w.force_in_combat(creature());
    assert_eq!(w.equip_item(creature(), spare, slots::BODY), Ok(()));
    assert_eq!(w.item_in_slot(creature(), slots::BODY), Some(spare));
}

/// The command path names the reason for a party member: `CannotEquip(InCombat)`
/// (ADR-0025 amendment 12, additive within protocol v39).
#[test]
fn the_equip_command_reports_in_combat_for_body_armour() {
    let mut w = load(&items_module());
    w.create_item_on("syn_armour", player(), 1).unwrap();
    let armour = find(&w, player(), ARMOUR);
    w.force_in_combat(player());
    let (events, _) = w.step(&[cotoroid_protocol::Command {
        id: CommandId(78),
        body: CoreCommand::Equip {
            actor: player(),
            item: armour,
            slot: slots::BODY,
        },
    }]);
    assert_eq!(
        outcome(&events, 78),
        Some(cotoroid_protocol::CommandOutcome::Rejected(
            cotoroid_protocol::RejectReason::CannotEquip(cotoroid_protocol::EquipRefusal::InCombat)
        ))
    );
    assert_ne!(w.item_in_slot(player(), slots::BODY), Some(armour));
}
