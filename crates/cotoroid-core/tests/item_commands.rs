// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! The item commands, events and queries of protocol v9 (ADR-0025
//! amendment 1) on the synthetic module: `TakeItem`, `TakeAll`, `PutItem`
//! (v33), `Equip` and `Unequip` with every refusal, `ContainerOpened`, `ItemMoved`,
//! `ItemEquipped`, `ItemUnequipped`, `Query::Inventory` and
//! `Query::Equipment`, the paused table, the content hooks, the player's
//! items across a module transition and determinism. Tests that pin a
//! provisional choice say so in their doc comment.

use crate::interact_common;
use crate::items_common;
use crate::scripts_common;

use cotoroid_core::items::{ItemLocation, slots};
use cotoroid_core::{World, determinism_hash};
use cotoroid_formats::gff::Value;
use cotoroid_protocol::{
    CommandOutcome, CoreCommand, CoreEvent, EntityId, EquipRefusal, ItemId, ItemPlace, Position,
    Query, QueryResult, QueueMode, RejectReason, TakeRefusal, Unavailable,
};

use interact_common::*;
use items_common::*;
use scripts_common::{E, call, d, s};

fn content_world() -> World {
    load(&items_module())
}

/// Opens the container by an `Interact` of the player; returns the events.
fn open_container(w: &mut World) -> Vec<CoreEvent> {
    let (first, _) = w.step(&[cmd(1, interact(plc(), QueueMode::Replace))]);
    let action = queued_action(&first, 1).expect("accepted");
    let mut events = first;
    events.extend(until_outcome(w, action, 3_000));
    events
}

fn take(item: ItemId) -> CoreCommand {
    CoreCommand::TakeItem {
        actor: player(),
        container: plc(),
        item,
    }
}

fn take_all() -> CoreCommand {
    CoreCommand::TakeAll {
        actor: player(),
        container: plc(),
    }
}

fn equip(actor: EntityId, item: ItemId, slot: u8) -> CoreCommand {
    CoreCommand::Equip { actor, item, slot }
}

/// Runs one command on its own step and returns the outcome and events.
fn run(w: &mut World, body: CoreCommand) -> (CommandOutcome, Vec<CoreEvent>) {
    let (events, _) = w.step(&[cmd(90, body)]);
    (outcome(&events, 90).expect("result"), events)
}

fn rejected(w: &mut World, body: CoreCommand) -> RejectReason {
    match run(w, body).0 {
        CommandOutcome::Rejected(r) => r,
        other => panic!("expected a rejection, got {other:?}"),
    }
}

fn accepted(w: &mut World, body: CoreCommand) -> Vec<CoreEvent> {
    let (outcome, events) = run(w, body);
    assert_eq!(outcome, CommandOutcome::Accepted { action: None });
    events
}

fn contents(w: &World, owner: EntityId) -> Vec<(i32, u32)> {
    w.inventory_view(owner)
        .iter()
        .map(|i| (i.base_item, i.stack))
        .collect()
}

fn find_in(w: &World, owner: EntityId, base: i32) -> ItemId {
    w.inventory_view(owner)
        .iter()
        .find(|i| i.base_item == base)
        .unwrap_or_else(|| panic!("no item of base {base}"))
        .item
}

// ---- the container event -----------------------------------------------------------

#[test]
fn opening_a_container_emits_its_contents_and_showing_it_again_says_so() {
    let mut w = content_world();
    let events = open_container(&mut w);
    let opened: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::ContainerOpened {
                container,
                actor,
                reopened,
                items,
                ..
            } => Some((*container, *actor, *reopened, items.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(opened.len(), 1, "{events:?}");
    let (container, actor, reopened, items) = &opened[0];
    assert_eq!((*container, *actor, *reopened), (plc(), player(), false));
    let listed: Vec<(i32, u32)> = items.iter().map(|i| (i.base_item, i.stack)).collect();
    assert_eq!(listed, vec![(BLASTER, 1), (MEDPAC, 5), (MEDPAC, 5)]);
    // The blaster can go in the main hand and the off hand? Only the main
    // hand in the synthetic table; the medpac cannot be equipped.
    assert_eq!(items[0].equip_slots, 0x10);
    assert_eq!(items[1].equip_slots, 0);
    assert_eq!(items[0].tag, "SYN_BLASTER");
    // A second Interact reaches an open container: the panel shows again.
    let (first, _) = w.step(&[cmd(2, interact(plc(), QueueMode::Replace))]);
    let action = queued_action(&first, 2).expect("accepted");
    let mut events = first;
    events.extend(until_outcome(&mut w, action, 3_000));
    let again = events.iter().any(|e| {
        matches!(
            e,
            CoreEvent::ContainerOpened {
                reopened: true,
                items,
                ..
            } if items.len() == 3
        )
    });
    assert!(again, "{events:?}");
}

// ---- take ----------------------------------------------------------------------------

#[test]
fn take_item_moves_one_item_into_the_players_pack_and_reports_it() {
    let mut w = content_world();
    open_container(&mut w);
    let blaster = find_in(&w, plc(), BLASTER);
    let events = accepted(&mut w, take(blaster));
    let moved: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::ItemMoved {
                item,
                held_as,
                from,
                to,
                units,
                ..
            } => Some((*item, *held_as, *from, *to, *units)),
            _ => None,
        })
        .collect();
    assert_eq!(
        moved,
        vec![(
            blaster,
            blaster,
            ItemPlace::Inventory(plc()),
            ItemPlace::Inventory(player()),
            1
        )]
    );
    assert_eq!(contents(&w, player()), vec![(BLASTER, 1)]);
    assert_eq!(contents(&w, plc()), vec![(MEDPAC, 5), (MEDPAC, 5)]);
    assert_eq!(w.item_stats().commands["take_item:accepted"], 1);
    // The result comes before the event of the move.
    let result_at = events
        .iter()
        .position(|e| matches!(e, CoreEvent::CommandResult { .. }))
        .unwrap();
    let moved_at = events
        .iter()
        .position(|e| matches!(e, CoreEvent::ItemMoved { .. }))
        .unwrap();
    assert!(result_at < moved_at);
}

#[test]
fn take_all_takes_everything_in_order_and_merges_stacks() {
    let mut w = content_world();
    open_container(&mut w);
    let events = accepted(&mut w, take_all());
    let moves: Vec<(u32, u32)> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::ItemMoved { item, held_as, .. } => Some((item.0, held_as.0)),
            _ => None,
        })
        .collect();
    assert_eq!(moves.len(), 3);
    // The second medpac stack merges into the first (stack limit 20).
    assert_eq!(moves[2].1, moves[1].1, "{moves:?}");
    assert_ne!(moves[2].0, moves[2].1);
    assert_eq!(contents(&w, player()), vec![(BLASTER, 1), (MEDPAC, 10)]);
    assert!(w.inventory_view(plc()).is_empty());
    // Nothing left to take.
    assert_eq!(
        rejected(&mut w, take_all()),
        RejectReason::CannotTake(TakeRefusal::Empty)
    );
}

#[test]
fn take_refusals_in_check_order() {
    let mut w = content_world();
    let blaster = find_in(&w, plc(), BLASTER);
    // Not open yet.
    assert_eq!(
        rejected(&mut w, take(blaster)),
        RejectReason::CannotTake(TakeRefusal::NotOpen)
    );
    // Not a container: a door, a creature, a placeable without inventory.
    for target in [door(), creature(), plc2()] {
        let body = CoreCommand::TakeAll {
            actor: player(),
            container: target,
        };
        assert_eq!(
            rejected(&mut w, body),
            RejectReason::CannotTake(TakeRefusal::NotAContainer),
            "{target:?}"
        );
    }
    // An entity that does not exist.
    let body = CoreCommand::TakeAll {
        actor: player(),
        container: ent(99),
    };
    assert_eq!(rejected(&mut w, body), RejectReason::UnknownTarget);
    open_container(&mut w);
    // No such item, and an item that is not in this container.
    assert_eq!(
        rejected(&mut w, take(ItemId(999))),
        RejectReason::CannotTake(TakeRefusal::NoSuchItem)
    );
    let sword = find_in(&w, creature(), SWORD);
    assert_eq!(
        rejected(&mut w, take(sword)),
        RejectReason::CannotTake(TakeRefusal::NotInContainer)
    );
    // The actor checks come first: the creature is not the leader.
    let body = CoreCommand::TakeAll {
        actor: creature(),
        container: plc(),
    };
    assert_eq!(rejected(&mut w, body), RejectReason::NotInParty);
    // Nothing moved by any refusal.
    assert!(w.inventory_view(player()).is_empty());
    assert_eq!(w.inventory_view(plc()).len(), 3);
    assert_eq!(w.item_stats().commands["take_item:rejected"], 3);
}

#[test]
fn a_container_out_of_range_refuses_and_walking_back_allows() {
    let mut w = content_world();
    open_container(&mut w);
    let blaster = find_in(&w, plc(), BLASTER);
    // Walk to the far room.
    let far = Position::new(11_500, 3_500, 0);
    let (events, _) = w.step(&[cmd(
        5,
        CoreCommand::MoveIntent {
            entity: player(),
            target: far,
        },
    )]);
    assert_eq!(
        outcome(&events, 5),
        Some(CommandOutcome::Accepted { action: None })
    );
    idle(&mut w, 400);
    let (p, _) = w.placement(player()).unwrap();
    let (c, _) = w.placement(plc()).unwrap();
    let ground = ((p.x_mm - c.x_mm).pow(2) + (p.y_mm - c.y_mm).pow(2)).isqrt();
    assert!(ground > 1_500, "ground distance {ground}");
    assert_eq!(
        rejected(&mut w, take(blaster)),
        RejectReason::CannotTake(TakeRefusal::OutOfRange)
    );
    assert_eq!(
        rejected(&mut w, take_all()),
        RejectReason::CannotTake(TakeRefusal::OutOfRange)
    );
    assert_eq!(w.inventory_view(plc()).len(), 3, "nothing moved");
}

#[test]
fn a_container_locked_after_opening_refuses() {
    let mut m = items_module();
    // The container locks itself when it opens.
    m.script(
        "syn_lockme",
        vec![d("SetLocked", vec![E::SelfObj, E::I(1)])],
    );
    m.hook("syn_p.utp", "OnOpen", "syn_lockme");
    let mut w = load(&m);
    open_container(&mut w);
    idle(&mut w, 3);
    assert!(w.is_locked(plc()));
    assert_eq!(
        rejected(&mut w, take_all()),
        RejectReason::CannotTake(TakeRefusal::Locked)
    );
    assert_eq!(w.inventory_view(plc()).len(), 3);
}

#[test]
fn an_input_lock_refuses_item_commands_as_it_refuses_interactions() {
    let mut w = content_world();
    open_container(&mut w);
    w.take_test_lock(
        cotoroid_protocol::LockKind::NoClicks,
        &[cotoroid_protocol::CommandClass::Interaction],
        None,
    );
    assert_eq!(
        rejected(&mut w, take_all()),
        RejectReason::InputLocked(cotoroid_protocol::LockKind::NoClicks)
    );
    let blaster = find_in(&w, plc(), BLASTER);
    assert_eq!(
        rejected(&mut w, equip(player(), blaster, slots::RIGHT_WEAPON)),
        RejectReason::InputLocked(cotoroid_protocol::LockKind::NoClicks)
    );
}

// ---- equip and unequip ---------------------------------------------------------------

#[test]
fn equip_and_unequip_report_and_displace() {
    let mut w = content_world();
    open_container(&mut w);
    accepted(&mut w, take_all());
    let blaster = find_in(&w, player(), BLASTER);
    let events = accepted(&mut w, equip(player(), blaster, slots::RIGHT_WEAPON));
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::ItemEquipped { owner, item, slot, displaced: None, .. }
            if *owner == player() && *item == blaster && *slot == slots::RIGHT_WEAPON
    )));
    let worn = w.equipment_view(player());
    assert_eq!(worn.len(), 1);
    assert_eq!(
        (worn[0].slot, worn[0].item.item),
        (slots::RIGHT_WEAPON, blaster)
    );
    assert_eq!(
        cotoroid_core::items::equipped_weapon(&w, player()),
        Some(blaster)
    );
    // A sword into the same hand sends the blaster back to the pack.
    let mine = w.create_item_on("syn_sword", player(), 1).unwrap();
    let events = accepted(&mut w, equip(player(), mine, slots::RIGHT_WEAPON));
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::ItemEquipped { displaced: Some(d), .. } if *d == blaster
    )));
    assert!(contents(&w, player()).contains(&(BLASTER, 1)));
    // Unequip the sword: back in the pack.
    let events = accepted(
        &mut w,
        CoreCommand::Unequip {
            actor: player(),
            item: mine,
        },
    );
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::ItemUnequipped { owner, item, slot, held_as, .. }
            if *owner == player() && *item == mine && *slot == slots::RIGHT_WEAPON && *held_as == mine
    )));
    assert!(w.equipment_view(player()).is_empty());
    assert_eq!(w.item_stats().commands["equip:accepted"], 2);
    assert_eq!(w.item_stats().commands["unequip:accepted"], 1);
}

/// (ADR-0025 amendment 27) A slot the appearance locks is neither filled nor
/// emptied by the player; a script is not bound, nor is another appearance.
#[test]
fn a_locked_slot_keeps_what_it_holds() {
    let mut w = content_world();
    let row = i64::from(w.sheet(player()).map_or(0, |s| s.appearance));
    let sword = w.create_item_on("syn_sword", player(), 1).unwrap();
    let other = w.create_item_on("syn_sword", player(), 1).unwrap();
    accepted(&mut w, equip(player(), sword, slots::RIGHT_WEAPON));
    w.set_locked_slots([(row, 1 << slots::RIGHT_WEAPON)].into());
    let off = CoreCommand::Unequip {
        actor: player(),
        item: sword,
    };
    let locked = RejectReason::CannotEquip(EquipRefusal::SlotNotAllowed);
    assert_eq!(rejected(&mut w, off), locked);
    assert_eq!(
        rejected(&mut w, equip(player(), other, slots::RIGHT_WEAPON)),
        locked
    );
    w.unequip_item(player(), sword).expect("a script may");
    // Locked while empty too; free again for another appearance.
    let put = || equip(player(), other, slots::RIGHT_WEAPON);
    assert_eq!(rejected(&mut w, put()), locked);
    w.set_locked_slots([(row + 1, 1 << slots::RIGHT_WEAPON)].into());
    accepted(&mut w, put());
}

#[test]
fn equip_and_unequip_refusals_in_check_order() {
    let mut w = content_world();
    open_container(&mut w);
    accepted(&mut w, take_all());
    let blaster = find_in(&w, player(), BLASTER);
    let medpac = find_in(&w, player(), MEDPAC);
    let cmd_equip = |item, slot| equip(player(), item, slot);
    assert_eq!(
        rejected(&mut w, cmd_equip(ItemId(999), 4)),
        RejectReason::CannotEquip(EquipRefusal::NoSuchItem)
    );
    // Held by the creature, not the player.
    let sword = find_in(&w, creature(), SWORD);
    assert_eq!(
        rejected(&mut w, cmd_equip(sword, 4)),
        RejectReason::CannotEquip(EquipRefusal::NotPossessed)
    );
    assert_eq!(
        rejected(&mut w, cmd_equip(blaster, 40)),
        RejectReason::CannotEquip(EquipRefusal::BadSlot)
    );
    // The base item does not allow the slot (a blaster on the body, a
    // medpac anywhere).
    assert_eq!(
        rejected(&mut w, cmd_equip(blaster, slots::BODY)),
        RejectReason::CannotEquip(EquipRefusal::SlotNotAllowed)
    );
    assert_eq!(
        rejected(&mut w, cmd_equip(medpac, slots::RIGHT_WEAPON)),
        RejectReason::CannotEquip(EquipRefusal::SlotNotAllowed)
    );
    w.update_item(blaster, |i| i.non_equippable = true);
    assert_eq!(
        rejected(&mut w, cmd_equip(blaster, slots::RIGHT_WEAPON)),
        RejectReason::CannotEquip(EquipRefusal::NonEquippable)
    );
    w.update_item(blaster, |i| i.non_equippable = false);
    // Unequip: not equipped; someone else's item; no such item.
    let unequip = |item| CoreCommand::Unequip {
        actor: player(),
        item,
    };
    assert_eq!(
        rejected(&mut w, unequip(blaster)),
        RejectReason::CannotEquip(EquipRefusal::NotEquipped)
    );
    assert_eq!(
        rejected(&mut w, unequip(sword)),
        RejectReason::CannotEquip(EquipRefusal::NotPossessed)
    );
    assert_eq!(
        rejected(&mut w, unequip(ItemId(999))),
        RejectReason::CannotEquip(EquipRefusal::NoSuchItem)
    );
    // A stranger is refused before the item is looked at.
    assert_eq!(
        rejected(&mut w, equip(ent(99), blaster, 4)),
        RejectReason::UnknownEntity
    );
    assert_eq!(
        rejected(&mut w, equip(creature(), sword, 4)),
        RejectReason::NotInParty
    );
    assert!(w.equipment_view(player()).is_empty());
}

#[test]
fn any_party_member_equips_but_only_the_leader_takes() {
    // The inventory screen manages every member; the container is
    // the leader's.
    let mut w = content_world();
    w.set_test_party(player(), vec![player(), creature()]);
    open_container(&mut w);
    let sword = find_in(&w, creature(), SWORD);
    let events = accepted(&mut w, equip(creature(), sword, slots::RIGHT_WEAPON));
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::ItemEquipped { owner, .. } if *owner == creature()
    )));
    let body = CoreCommand::TakeAll {
        actor: creature(),
        container: plc(),
    };
    assert_eq!(rejected(&mut w, body), RejectReason::NotLeader);
}

#[test]
fn a_member_equips_from_the_shared_party_pack_but_not_what_another_wears() {
    // K1's party inventory is one pack: the companion wears what the
    // leader picked up; an item another member wears stays theirs.
    let mut w = content_world();
    w.set_test_party(player(), vec![player(), creature()]);
    open_container(&mut w);
    accepted(&mut w, take_all());
    let blaster = find_in(&w, player(), BLASTER);
    let events = accepted(&mut w, equip(creature(), blaster, slots::RIGHT_WEAPON));
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::ItemEquipped { owner, item, .. } if *owner == creature() && *item == blaster
    )));
    assert!(w.equipment_view(player()).is_empty());
    assert_eq!(
        rejected(&mut w, equip(player(), blaster, slots::RIGHT_WEAPON)),
        RejectReason::CannotEquip(EquipRefusal::NotPossessed)
    );
}

#[test]
fn item_commands_run_in_order_within_a_batch() {
    // Validated and applied one by one, so Equip sees the Take
    // before it. The events come after both results.
    let mut w = content_world();
    open_container(&mut w);
    let blaster = find_in(&w, plc(), BLASTER);
    let (events, _) = w.step(&[
        cmd(1, take(blaster)),
        cmd(2, equip(player(), blaster, slots::RIGHT_WEAPON)),
        cmd(3, take(blaster)),
    ]);
    assert_eq!(
        outcome(&events, 1),
        Some(CommandOutcome::Accepted { action: None })
    );
    assert_eq!(
        outcome(&events, 2),
        Some(CommandOutcome::Accepted { action: None })
    );
    assert_eq!(
        outcome(&events, 3),
        Some(CommandOutcome::Rejected(RejectReason::CannotTake(
            TakeRefusal::NotInContainer
        )))
    );
    let kinds: Vec<&str> = events
        .iter()
        .map(|e| match e {
            CoreEvent::CommandResult { .. } => "result",
            CoreEvent::ItemMoved { .. } => "moved",
            CoreEvent::ItemEquipped { .. } => "equipped",
            _ => "other",
        })
        .filter(|k| *k != "other")
        .collect();
    assert_eq!(
        kinds,
        vec!["result", "result", "result", "moved", "equipped"]
    );
}

// ---- queries ---------------------------------------------------------------------------

#[test]
fn queries_list_the_pack_and_the_equipment_and_change_nothing() {
    let mut w = content_world();
    let before = (w.saved_items(), w.snapshot());
    let q = w.query(&[
        Query::Inventory { owner: creature() },
        Query::Equipment { owner: creature() },
        Query::Inventory { owner: plc() },
        Query::Inventory { owner: ent(99) },
        Query::Equipment { owner: player() },
    ]);
    let QueryResult::Inventory(pack) = &q[0] else {
        panic!("{q:?}")
    };
    assert_eq!(
        pack.iter()
            .map(|i| (i.base_item, i.stack))
            .collect::<Vec<_>>(),
        vec![(SWORD, 1), (MEDPAC, 5)]
    );
    let QueryResult::Equipment(worn) = &q[1] else {
        panic!("{q:?}")
    };
    assert_eq!(worn.len(), 1);
    assert_eq!(
        (worn[0].slot, worn[0].item.base_item),
        (slots::BODY, ARMOUR)
    );
    assert_eq!(worn[0].item.equip_slots, 0x2);
    assert!(matches!(&q[2], QueryResult::Inventory(v) if v.len() == 3));
    assert!(matches!(&q[3], QueryResult::Inventory(v) if v.is_empty()));
    assert!(matches!(&q[4], QueryResult::Equipment(v) if v.is_empty()));
    assert_eq!((w.saved_items(), w.snapshot()), before);
    w.step(&[]);
}

// ---- the paused table ----------------------------------------------------------------------

#[test]
fn item_commands_are_admissible_while_paused_and_apply_then_step_equals_one_step() {
    // The original lets the player manage items while paused.
    let m = items_module();
    let mut paused = load(&m);
    open_container(&mut paused);
    let mut stepped = paused.clone();
    let blaster = find_in(&paused, plc(), BLASTER);
    let a = [
        cmd(1, take(blaster)),
        cmd(2, equip(player(), blaster, slots::RIGHT_WEAPON)),
    ];
    let (ea, _) = paused.apply(&a);
    for id in [1, 2] {
        assert_eq!(
            outcome(&ea, id),
            Some(CommandOutcome::Accepted { action: None })
        );
    }
    let (eb, sb) = paused.step(&[]);
    let (es, ss) = stepped.step(&a);
    assert_eq!(sb, ss);
    assert_eq!(paused.saved_items(), stepped.saved_items());
    let strip = |events: &[CoreEvent]| -> Vec<CoreEvent> {
        events
            .iter()
            .filter(|e| !matches!(e, CoreEvent::ItemsChanged { .. }))
            .map(|e| match e {
                CoreEvent::CommandResult { id, outcome, .. } => CoreEvent::CommandResult {
                    tick: cotoroid_protocol::Tick(0),
                    id: *id,
                    outcome: *outcome,
                },
                CoreEvent::ItemMoved {
                    item,
                    held_as,
                    from,
                    to,
                    units,
                    ..
                } => CoreEvent::ItemMoved {
                    tick: cotoroid_protocol::Tick(0),
                    item: *item,
                    held_as: *held_as,
                    from: *from,
                    to: *to,
                    units: *units,
                },
                CoreEvent::ItemEquipped {
                    owner,
                    item,
                    slot,
                    displaced,
                    ..
                } => CoreEvent::ItemEquipped {
                    tick: cotoroid_protocol::Tick(0),
                    owner: *owner,
                    item: *item,
                    slot: *slot,
                    displaced: *displaced,
                },
                other => other.clone(),
            })
            .collect()
    };
    let mut joined = ea;
    joined.extend(eb);
    assert_eq!(strip(&joined), strip(&es));
    // A paused `apply` reports its item changes at once: the same holders, an earlier place
    // (ADR-0025 amendment 17).
    let holders = |events: &[CoreEvent]| -> std::collections::BTreeSet<EntityId> {
        events
            .iter()
            .filter_map(|e| match e {
                CoreEvent::ItemsChanged { holders, .. } => Some(holders.clone()),
                _ => None,
            })
            .flatten()
            .collect()
    };
    assert_eq!(holders(&joined), holders(&es));
    assert!(!holders(&es).is_empty());
    for _ in 0..60 {
        assert_eq!(paused.step(&[]), stepped.step(&[]));
    }
}

// ---- content hooks -----------------------------------------------------------------------------

fn hooks_module() -> scripts_common::TestModule {
    let mut m = items_module();
    // OnAcquireItem: the base item acquired, and who it came from (a tag).
    m.script(
        "syn_acq",
        vec![
            d(
                "SetGlobalNumber",
                vec![
                    s("syn_num"),
                    call(
                        "GetBaseItemType",
                        vec![call("GetModuleItemAcquired", vec![])],
                    ),
                ],
            ),
            d(
                "SetGlobalString",
                vec![
                    s("syn_text"),
                    call("GetTag", vec![call("GetModuleItemAcquiredFrom", vec![])]),
                ],
            ),
            d(
                "SetGlobalBoolean",
                vec![
                    s("syn_flag"),
                    call(
                        "GetIsObjectValid",
                        vec![call("GetModuleItemAcquiredFrom", vec![])],
                    ),
                ],
            ),
        ],
    );
    m.hook("module.ifo", "Mod_OnAcquirItem", "syn_acq");
    // OnUnAcquireItem: counts the losses.
    m.script(
        "syn_lost",
        vec![d(
            "SetLocalNumber",
            vec![
                call("GetFirstPC", vec![]),
                E::I(3),
                call("GetBaseItemType", vec![call("GetModuleItemLost", vec![])]),
            ],
        )],
    );
    m.hook("module.ifo", "Mod_OnUnAqreItem", "syn_lost");
    // OnInvDisturbed of the container: the type, the item and the creature.
    m.script(
        "syn_dist",
        vec![
            d(
                "SetLocalNumber",
                vec![
                    call("GetFirstPC", vec![]),
                    E::I(4),
                    call("GetInventoryDisturbType", vec![]),
                ],
            ),
            d(
                "SetLocalNumber",
                vec![
                    call("GetFirstPC", vec![]),
                    E::I(5),
                    call(
                        "GetBaseItemType",
                        vec![call("GetInventoryDisturbItem", vec![])],
                    ),
                ],
            ),
            d(
                "SetLocalBoolean",
                vec![
                    call("GetFirstPC", vec![]),
                    E::I(6),
                    call("GetIsPC", vec![call("GetLastDisturbed", vec![])]),
                ],
            ),
        ],
    );
    m.hook("syn_p.utp", "OnInvDisturbed", "syn_dist");
    m
}

fn local(w: &World, i: u8) -> i8 {
    w.scripts().unwrap().objects[&player()]
        .locals
        .numbers
        .get(&i)
        .copied()
        .unwrap_or(0)
}

#[test]
fn taking_an_item_fires_acquire_and_the_containers_disturbed_hook() {
    let mut w = load(&hooks_module());
    open_container(&mut w);
    let blaster = find_in(&w, plc(), BLASTER);
    accepted(&mut w, take(blaster));
    idle(&mut w, 3);
    // OnAcquireItem saw the blaster, coming from the container.
    assert_eq!(num(&w, "syn_num"), Some(i8::try_from(BLASTER).unwrap()));
    assert_eq!(flag(&w, "syn_flag"), Some(true));
    assert_eq!(
        w.scripts().unwrap().globals.strings["syn_text"].as_bytes(),
        b"SYN_PLC"
    );
    // The container's hook: removed (1), the blaster, by the player.
    assert_eq!(local(&w, 4), 1);
    assert_eq!(local(&w, 5), i8::try_from(BLASTER).unwrap());
    let booleans = w.scripts().unwrap().objects[&player()].locals.booleans;
    assert_ne!(booleans & (1u128 << 6), 0, "GetLastDisturbed is the player");
    let st = w.item_stats();
    assert_eq!(st.hooks["acquire_item:queued"], 1);
    assert_eq!(st.hooks["inventory_disturbed:queued"], 1);
    // No unacquire: the container is not a party member.
    assert!(!st.hooks.contains_key("unacquire_item:queued"));
}

#[test]
fn giving_an_item_away_fires_unacquire_and_a_created_item_has_no_source() {
    let mut w = load(&hooks_module());
    open_container(&mut w);
    accepted(&mut w, take_all());
    idle(&mut w, 3);
    let medpac = find_in(&w, player(), MEDPAC);
    // The player's medpacs go to the creature: a loss for a party member.
    w.transfer_item(medpac, creature()).unwrap();
    idle(&mut w, 3);
    assert_eq!(
        local(&w, 3),
        i8::try_from(MEDPAC).unwrap(),
        "OnUnAcquireItem"
    );
    // A created item on the player is an acquisition with no source.
    let mut w2 = load(&hooks_module());
    w2.create_item_on("syn_medpac", player(), 1).unwrap();
    idle(&mut w2, 3);
    assert_eq!(num(&w2, "syn_num"), Some(i8::try_from(MEDPAC).unwrap()));
    assert_eq!(flag(&w2, "syn_flag"), Some(false));
}

#[test]
fn equipping_fires_no_acquire_or_unacquire() {
    let mut w = load(&hooks_module());
    open_container(&mut w);
    accepted(&mut w, take_all());
    idle(&mut w, 3);
    let queued = w.item_stats().hooks.clone();
    let blaster = find_in(&w, player(), BLASTER);
    accepted(&mut w, equip(player(), blaster, slots::RIGHT_WEAPON));
    accepted(
        &mut w,
        CoreCommand::Unequip {
            actor: player(),
            item: blaster,
        },
    );
    idle(&mut w, 3);
    assert_eq!(w.item_stats().hooks, queued);
}

// ---- the player across a transition ------------------------------------------------------------

#[test]
fn the_players_items_are_a_worlds_saved_state_and_survive_serde() {
    let mut w = content_world();
    open_container(&mut w);
    accepted(&mut w, take_all());
    let blaster = find_in(&w, player(), BLASTER);
    accepted(&mut w, equip(player(), blaster, slots::RIGHT_WEAPON));
    let saved = w.saved_items();
    let json = serde_json::to_string(&saved).unwrap();
    assert_eq!(
        serde_json::from_str::<cotoroid_core::items::ItemStore>(&json).unwrap(),
        saved
    );
    let loc = w.item(blaster).unwrap().location;
    assert_eq!(
        loc,
        ItemLocation::Equipped {
            owner: player(),
            slot: slots::RIGHT_WEAPON
        }
    );
}

// ---- determinism ----------------------------------------------------------------------------------

fn scripted_run() -> String {
    let mut w = content_world();
    let mut events = open_container(&mut w);
    let blaster = find_in(&w, plc(), BLASTER);
    let steps: Vec<Vec<cotoroid_protocol::Command>> = vec![
        vec![cmd(10, take(blaster))],
        vec![cmd(11, equip(player(), blaster, slots::RIGHT_WEAPON))],
        vec![cmd(12, take_all()), cmd(13, take_all())],
        vec![],
        vec![cmd(
            14,
            CoreCommand::Unequip {
                actor: player(),
                item: blaster,
            },
        )],
    ];
    let mut snapshot = w.snapshot();
    for commands in steps {
        let (e, s) = w.step(&commands);
        events.extend(e);
        snapshot = s;
    }
    determinism_hash(&events, &snapshot).unwrap()
}

#[test]
fn item_commands_are_deterministic() {
    let first = scripted_run();
    assert_eq!(first, scripted_run());
    assert_eq!(first.len(), 64);
}

#[test]
fn creation_and_destruction_are_not_events() {
    // A frontend reads Query::Inventory again for those. A script
    // creates an item on the player and destroys it again.
    let mut m = items_module();
    m.script(
        "syn_mk",
        vec![d(
            "DestroyObject",
            vec![call(
                "CreateItemOnObject",
                vec![s("syn_medpac"), call("GetFirstPC", vec![]), E::I(3)],
            )],
        )],
    );
    m.on_module_load("syn_mk");
    let mut w = load(&m);
    let events = idle(&mut w, 5);
    assert!(w.item_stats().created >= 1 && w.item_stats().destroyed >= 1);
    assert!(!events.iter().any(|e| matches!(
        e,
        CoreEvent::ItemMoved { .. }
            | CoreEvent::ItemEquipped { .. }
            | CoreEvent::ItemUnequipped { .. }
    )));
}

// ---- remains (ADR-0025 amendment 4) ---------------------------------------------

/// The items module with the creature dead at the load: no hit points left.
fn remains_world() -> World {
    let mut m = items_module();
    m.set("syn_c.utc", "CurrentHitPoints", Value::Short(0));
    m.set("syn_c.utc", "MaxHitPoints", Value::Short(10));
    m.set("syn_c.utc", "HitPoints", Value::Short(10));
    load(&m)
}

fn interact_with(w: &mut World, target: EntityId) -> Vec<CoreEvent> {
    let (first, _) = w.step(&[cmd(1, interact(target, QueueMode::Replace))]);
    let action = queued_action(&first, 1).expect("accepted");
    let mut events = first;
    events.extend(until_outcome(w, action, 3_000));
    events
}

#[test]
fn the_body_of_a_dead_creature_opens_as_a_container_and_gives_up_its_pack() {
    let mut w = remains_world();
    assert!(w.is_dead(creature()));
    assert!(w.has_remains(creature()));
    let events = interact_with(&mut w, creature());
    let listed = events.iter().find_map(|e| match e {
        CoreEvent::ContainerOpened {
            container, items, ..
        } if *container == creature() => Some(items.len()),
        _ => None,
    });
    assert_eq!(listed, Some(2), "the pack is listed: a sword and a medpac");
    // TakeAll moves the pack, and only the pack: the armour stays on the body.
    accepted(
        &mut w,
        CoreCommand::TakeAll {
            actor: player(),
            container: creature(),
        },
    );
    assert_eq!(contents(&w, player()), vec![(SWORD, 1), (MEDPAC, 5)]);
    assert!(w.inventory_view(creature()).is_empty());
    assert_eq!(w.equipment_view(creature()).len(), 1);
    // An empty body is no longer interactable.
    assert!(!w.has_remains(creature()));
    let (outcome, _) = run(&mut w, interact(creature(), QueueMode::Replace));
    assert_eq!(
        outcome,
        CommandOutcome::Rejected(RejectReason::CannotInteract(Unavailable::Dead))
    );
    assert_eq!(
        rejected(
            &mut w,
            CoreCommand::TakeAll {
                actor: player(),
                container: creature()
            }
        ),
        RejectReason::CannotTake(TakeRefusal::Empty)
    );
}

#[test]
fn a_dead_creature_without_a_pack_and_a_living_one_are_not_remains() {
    let mut m = items_module();
    m.set("syn_c.utc", "CurrentHitPoints", Value::Short(0));
    m.set("syn_c.utc", "MaxHitPoints", Value::Short(10));
    m.set("syn_c.utc", "HitPoints", Value::Short(10));
    m.set("syn_c.utc", "ItemList", Value::List(vec![]));
    let mut w = load(&m);
    assert!(w.is_dead(creature()));
    assert!(!w.has_remains(creature()));
    let (outcome, _) = run(&mut w, interact(creature(), QueueMode::Replace));
    assert_eq!(
        outcome,
        CommandOutcome::Rejected(RejectReason::CannotInteract(Unavailable::Dead))
    );
    // A living creature with the same pack is not a container.
    let w = content_world();
    assert!(!w.has_remains(creature()));
    // Nor is the player.
    assert!(!w.has_remains(player()));
}

// ---- putting an item into a container (v33, ADR-0045) -------------------------------

fn put(item: ItemId) -> CoreCommand {
    CoreCommand::PutItem {
        actor: player(),
        container: plc(),
        item,
    }
}

#[test]
fn putting_an_item_moves_it_into_the_container_and_fires_disturbed_added() {
    let mut w = load(&hooks_module());
    open_container(&mut w);
    let blaster = find_in(&w, plc(), BLASTER);
    accepted(&mut w, take(blaster));
    idle(&mut w, 3);
    assert_eq!(local(&w, 4), 1, "the take is a removal");
    let events = accepted(&mut w, put(blaster));
    let moved = events.iter().any(|e| {
        matches!(e, CoreEvent::ItemMoved { item, from, to, .. }
            if *item == blaster
                && *from == ItemPlace::Inventory(player())
                && *to == ItemPlace::Inventory(plc()))
    });
    assert!(moved, "{events:?}");
    idle(&mut w, 3);
    // The container's hook: added (0), the blaster, by the player.
    assert_eq!(local(&w, 4), 0);
    assert_eq!(local(&w, 5), i8::try_from(BLASTER).unwrap());
    let booleans = w.scripts().unwrap().objects[&player()].locals.booleans;
    assert_ne!(booleans & (1u128 << 6), 0, "GetLastDisturbed is the player");
    let st = w.item_stats();
    assert_eq!(st.hooks["inventory_disturbed:queued"], 2);
    assert_eq!(st.hooks["unacquire_item:queued"], 1, "the party lost it");
    assert_eq!(st.commands["put_item:accepted"], 1);
    assert_eq!(contents(&w, plc()).first(), Some(&(BLASTER, 1)));
}

#[test]
fn put_refusals_closed_not_in_the_pack_plot_and_unknown() {
    let mut w = content_world();
    let medpac = w.create_item_on("syn_medpac", player(), 1).unwrap();
    assert_eq!(
        rejected(&mut w, put(medpac)),
        RejectReason::CannotTake(TakeRefusal::NotOpen)
    );
    open_container(&mut w);
    // An item still in the container, an unknown id.
    let blaster = find_in(&w, plc(), BLASTER);
    assert_eq!(
        rejected(&mut w, put(blaster)),
        RejectReason::CannotTake(TakeRefusal::NotInPack)
    );
    assert_eq!(
        rejected(&mut w, put(ItemId(9_999))),
        RejectReason::CannotTake(TakeRefusal::NoSuchItem)
    );
    // An equipped item is not in the pack.
    accepted(&mut w, take(blaster));
    accepted(&mut w, equip(player(), blaster, slots::RIGHT_WEAPON));
    assert_eq!(
        rejected(&mut w, put(blaster)),
        RejectReason::CannotTake(TakeRefusal::NotInPack)
    );
    // A plot item stays with the party.
    let sword = w.create_item_on("syn_sword", player(), 1).unwrap();
    assert_eq!(
        rejected(&mut w, put(sword)),
        RejectReason::CannotTake(TakeRefusal::PlotItem)
    );
    // Nothing moved; the medpac goes in.
    accepted(&mut w, put(medpac));
    let units: u32 = contents(&w, plc())
        .iter()
        .filter(|(b, _)| *b == MEDPAC)
        .map(|(_, n)| n)
        .sum();
    assert_eq!(units, 11, "5 + 5 in the container and the 1 put in");
    assert_eq!(w.item_stats().commands["put_item:rejected"], 5);
}

#[test]
fn putting_a_stack_moves_one_unit_and_leaves_the_rest() {
    let mut w = content_world();
    let pack = w.create_item_on("syn_medpac", player(), 3).unwrap();
    open_container(&mut w);
    let before: u32 = contents(&w, plc())
        .iter()
        .filter(|(b, _)| *b == MEDPAC)
        .map(|(_, n)| n)
        .sum();
    let events = accepted(&mut w, put(pack));
    let moved: Vec<u32> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::ItemMoved { units, to, .. } if *to == ItemPlace::Inventory(plc()) => {
                Some(*units)
            }
            _ => None,
        })
        .collect();
    assert_eq!(moved, vec![1], "{events:?}");
    assert_eq!(
        w.item(pack).map(|i| i.stack_size),
        Some(2),
        "the rest stays"
    );
    let after: u32 = contents(&w, plc())
        .iter()
        .filter(|(b, _)| *b == MEDPAC)
        .map(|(_, n)| n)
        .sum();
    assert_eq!(after, before + 1);
    // Twice more empties the pack's stack.
    accepted(&mut w, put(pack));
    accepted(&mut w, put(pack));
    assert!(
        w.inventory_view(player())
            .iter()
            .all(|i| i.base_item != MEDPAC)
    );
}

// ADR-0025 amendment 7: a body gives up the worn items its
// list entries flag `Dropable`, and only those.

fn worn(flag: Option<u8>) -> Value {
    let mut fields = vec![("EquippedRes", rr("syn_armour"))];
    if let Some(f) = flag {
        fields.push(("Dropable", Value::Byte(f)));
    }
    Value::List(vec![entry(slots::flag(slots::BODY), fields)])
}

fn body_wearing(flag: Option<u8>, pack: bool) -> World {
    let mut m = items_module();
    m.set("syn_c.utc", "CurrentHitPoints", Value::Short(0));
    m.set("syn_c.utc", "MaxHitPoints", Value::Short(10));
    m.set("syn_c.utc", "HitPoints", Value::Short(10));
    m.set("syn_c.utc", "Equip_ItemList", worn(flag));
    if !pack {
        m.set("syn_c.utc", "ItemList", Value::List(vec![]));
    }
    load(&m)
}

#[test]
fn a_body_with_only_a_worn_droppable_item_opens_and_gives_it_up() {
    let mut w = body_wearing(Some(1), false);
    assert!(w.has_remains(creature()));
    let events = interact_with(&mut w, creature());
    let listed = events.iter().find_map(|e| match e {
        CoreEvent::ContainerOpened {
            container, items, ..
        } if *container == creature() => Some(items.len()),
        _ => None,
    });
    assert_eq!(listed, Some(1));
    accepted(
        &mut w,
        CoreCommand::TakeAll {
            actor: player(),
            container: creature(),
        },
    );
    assert_eq!(contents(&w, player()), vec![(ARMOUR, 1)]);
    assert!(w.equipment_view(creature()).is_empty());
    assert!(!w.has_remains(creature()));
}

#[test]
fn a_body_with_a_worn_item_not_flagged_droppable_keeps_it() {
    for flag in [None, Some(0)] {
        let mut w = body_wearing(flag, false);
        assert!(!w.has_remains(creature()), "{flag:?}");
        let (outcome, _) = run(&mut w, interact(creature(), QueueMode::Replace));
        assert_eq!(
            outcome,
            CommandOutcome::Rejected(RejectReason::CannotInteract(Unavailable::Dead))
        );
        assert_eq!(w.equipment_view(creature()).len(), 1);
    }
}

#[test]
fn a_body_lists_its_pack_first_then_the_worn_droppable() {
    let mut w = body_wearing(Some(1), true);
    let events = interact_with(&mut w, creature());
    let bases = events.iter().find_map(|e| match e {
        CoreEvent::ContainerOpened {
            container, items, ..
        } if *container == creature() => Some(items.len()),
        _ => None,
    });
    assert_eq!(bases, Some(3));
    accepted(
        &mut w,
        CoreCommand::TakeAll {
            actor: player(),
            container: creature(),
        },
    );
    assert_eq!(
        contents(&w, player()),
        vec![(SWORD, 1), (ARMOUR, 1), (MEDPAC, 5)],
        "the party's pack is kept by base item"
    );
}

#[test]
fn a_living_creature_with_a_flagged_worn_item_is_no_container() {
    let mut m = items_module();
    m.set("syn_c.utc", "Equip_ItemList", worn(Some(1)));
    m.set("syn_c.utc", "ItemList", Value::List(vec![]));
    let w = load(&m);
    assert!(!w.has_remains(creature()));
    assert_eq!(w.equipment_view(creature()).len(), 1);
}

// ADR-0025 amendment 10: a body's pack follows its list entries' `Dropable` too.

#[test]
fn a_body_gives_up_only_the_flagged_entries_of_its_pack() {
    let mut m = items_module();
    m.set("syn_c.utc", "CurrentHitPoints", Value::Short(0));
    m.set("syn_c.utc", "MaxHitPoints", Value::Short(10));
    m.set("syn_c.utc", "HitPoints", Value::Short(10));
    m.set("syn_c.utc", "Equip_ItemList", Value::List(vec![]));
    m.set(
        "syn_c.utc",
        "ItemList",
        Value::List(vec![
            flagged_entry("syn_sword"),
            inventory_entry("syn_medpac"),
        ]),
    );
    let mut w = load(&m);
    assert!(w.has_remains(creature()));
    let events = interact_with(&mut w, creature());
    let listed = events.iter().find_map(|e| match e {
        CoreEvent::ContainerOpened {
            container, items, ..
        } if *container == creature() => Some(items.len()),
        _ => None,
    });
    assert_eq!(listed, Some(1));
    assert_eq!(w.inventory_of(creature()).len(), 1);
}

#[test]
fn a_body_with_only_unflagged_pack_entries_has_nothing_to_give() {
    let mut m = items_module();
    m.set("syn_c.utc", "CurrentHitPoints", Value::Short(0));
    m.set("syn_c.utc", "MaxHitPoints", Value::Short(10));
    m.set("syn_c.utc", "HitPoints", Value::Short(10));
    m.set("syn_c.utc", "Equip_ItemList", Value::List(vec![]));
    m.set(
        "syn_c.utc",
        "ItemList",
        Value::List(vec![inventory_entry("syn_sword")]),
    );
    let mut w = load(&m);
    assert!(!w.has_remains(creature()));
    let (outcome, _) = run(&mut w, interact(creature(), QueueMode::Replace));
    assert_eq!(
        outcome,
        CommandOutcome::Rejected(RejectReason::CannotInteract(Unavailable::Dead))
    );
}

#[test]
fn a_placeable_gives_up_entries_with_no_flag() {
    let m = items_module();
    let w = load(&m);
    let held = w.inventory_of(plc());
    assert!(!held.is_empty());
    assert!(held.iter().all(|i| w.item(*i).is_some_and(|i| i.droppable)));
}

// ---- closing a container (v47, ADR-0045 amendment 1) --------------------------------

fn close() -> CoreCommand {
    CoreCommand::CloseContainer {
        actor: player(),
        container: plc(),
    }
}

/// `hooks_module` with an `OnClosed` (as the obelisk of K1CP's Tomb of
/// Ajunta Pall has) that writes the disturbance's type into `syn_num` and its item's tag into
/// `syn_text`.
fn close_module() -> scripts_common::TestModule {
    let mut m = hooks_module();
    m.script(
        "syn_cls",
        vec![
            d(
                "SetGlobalNumber",
                vec![s("syn_num"), call("GetInventoryDisturbType", vec![])],
            ),
            d(
                "SetGlobalString",
                vec![
                    s("syn_text"),
                    call("GetTag", vec![call("GetInventoryDisturbItem", vec![])]),
                ],
            ),
        ],
    );
    m.hook("syn_p.utp", "OnClosed", "syn_cls");
    m.script("syn_opn", vec![]);
    m.hook("syn_p.utp", "OnOpen", "syn_opn");
    m
}

/// The `Open` hooks queued so far.
fn openings(w: &World) -> u64 {
    w.interact_stats().hooks.get("open").copied().unwrap_or(0)
}

#[test]
fn closing_a_container_runs_on_closed_with_its_last_disturbance() {
    let mut w = load(&close_module());
    open_container(&mut w);
    idle(&mut w, 3);
    assert_eq!(openings(&w), 1, "OnOpen ran once");
    let blaster = find_in(&w, plc(), BLASTER);
    accepted(&mut w, take(blaster));
    idle(&mut w, 3);
    // OnAcquireItem wrote the blaster and the container's tag.
    assert_eq!(num(&w, "syn_num"), Some(i8::try_from(BLASTER).unwrap()));
    let events = accepted(&mut w, close());
    let closed = events.iter().any(|e| {
        matches!(e, CoreEvent::OpenStateChanged { entity, open: false, by, .. }
            if *entity == plc() && *by == Some(player()))
    });
    assert!(closed, "{events:?}");
    assert!(!w.interactable(plc()).unwrap().open);
    idle(&mut w, 3);
    // OnClosed read the last disturbance: the blaster was removed (1).
    assert_eq!(w.interact_stats().hooks["closed"], 1);
    assert_eq!(num(&w, "syn_num"), Some(1));
    assert_eq!(
        w.scripts().unwrap().globals.strings["syn_text"].as_bytes(),
        b"SYN_BLASTER"
    );
    // A closed container stays closed and runs nothing more.
    accepted(&mut w, close());
    idle(&mut w, 3);
    assert_eq!(w.interact_stats().hooks["closed"], 1);
    // It opens again and its OnOpen runs again; a put is the new disturbance.
    open_container(&mut w);
    idle(&mut w, 3);
    assert_eq!(openings(&w), 2);
    assert!(w.interactable(plc()).unwrap().open);
    accepted(&mut w, put(blaster));
    accepted(&mut w, close());
    idle(&mut w, 3);
    assert_eq!(num(&w, "syn_num"), Some(0), "added");
}

#[test]
fn a_container_never_disturbed_closes_with_no_item_for_its_script() {
    let mut w = load(&close_module());
    open_container(&mut w);
    idle(&mut w, 3);
    assert!(w.interactable(plc()).unwrap().last_disturbed.is_none());
    accepted(&mut w, close());
    idle(&mut w, 3);
    assert_eq!(w.interact_stats().hooks["closed"], 1);
    // No item: its tag is empty.
    assert_eq!(
        w.scripts().unwrap().globals.strings["syn_text"].as_bytes(),
        b""
    );
}

#[test]
fn close_container_refuses_what_is_not_a_container_and_is_admissible_paused() {
    let mut w = content_world();
    assert_eq!(
        rejected(
            &mut w,
            CoreCommand::CloseContainer {
                actor: player(),
                container: door(),
            }
        ),
        RejectReason::CannotTake(TakeRefusal::NotAContainer)
    );
    assert!(close().admissible_while_paused());
}

#[test]
fn the_last_disturbance_survives_a_save() {
    let mut w = load(&close_module());
    open_container(&mut w);
    let blaster = find_in(&w, plc(), BLASTER);
    accepted(&mut w, take(blaster));
    let before = w.interactable(plc()).unwrap().last_disturbed;
    assert!(before.is_some_and(|e| !e.added && e.item == blaster));
    let json = serde_json::to_string(w.interactable(plc()).unwrap()).unwrap();
    assert!(json.contains("last_disturbed"));
    let back: cotoroid_core::interact::Interactable = serde_json::from_str(&json).unwrap();
    assert_eq!(back.last_disturbed, before);
    // A container never disturbed writes nothing (earlier saves load unchanged).
    let w = load(&close_module());
    let json = serde_json::to_string(w.interactable(plc()).unwrap()).unwrap();
    assert!(!json.contains("last_disturbed"));
}
