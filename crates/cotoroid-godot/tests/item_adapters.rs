// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! The item panels and the module-change handling of the stepper (protocol
//! v9, ADR-0025 amendment 1; ADR-0023), without a Godot process: opening a
//! container shows its contents, take and take all move them, equip and
//! unequip go through the leader and the core's queries, a refusal comes back
//! as a result, the recorded command log replays to the live hash, and a
//! door that leads to another module makes the stepper follow it (a new
//! module serial, new entity indices, no interpolation from the old module,
//! the player's items still there).

use std::collections::BTreeMap;
use std::sync::Arc;

use cotoroid_core::synthetic::{self, SYNTHETIC_MODULE};
use cotoroid_core::{FilesModuleSource, LoadOptions, World, load_module};
use cotoroid_formats::gff::{Gff, ResRef, Struct, Value};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_godot::stepper::{Stepper, StepperConfig, reject_name, replay_command_log};
use cotoroid_protocol::{
    CommandOutcome, CoreEvent, EntityId, EntityKind, Facing, Gait, ItemId, RejectReason, Tick,
};
use cotoroid_resources::{
    MemoryProvider, ProviderKind, ResourceKey, ResourceManager, SharedProvider,
};

const NSS: &[u8] = include_bytes!("../../cotoroid-core/tests/fixtures/synthetic_world.nss");
const DT: f64 = 1.0 / 60.0;
const DOOR: EntityId = EntityId::new(2, 0);
const PLC: EntityId = EntityId::new(3, 0);
const SWORD: i32 = 0;
const MEDPAC: i32 = 1;

fn baseitems() -> Vec<u8> {
    let cols = ["label", "equipableslots", "stacking", "itemclass"];
    let mut t = TwoDa::new(cols.iter().map(|c| (*c).to_owned()).collect());
    t.push_row(vec![
        Some("syn_sword".into()),
        Some("0x10".into()),
        Some("1".into()),
        Some("SynSword".into()),
    ]);
    t.push_row(vec![
        Some("syn_medpac".into()),
        Some("0".into()),
        Some("20".into()),
        None,
    ]);
    t.to_binary().unwrap()
}

fn uti(resref: &str, base: i32, stack: u16) -> Vec<u8> {
    let mut g = Gff::new(cotoroid_formats::gff::FileType(*b"UTI "));
    g.root
        .push("TemplateResRef", Value::ResRef(ResRef::new(resref)));
    g.root.push("BaseItem", Value::Int(base));
    g.root.push("StackSize", Value::Word(stack));
    g.root
        .push("Tag", Value::ExoString(resref.to_ascii_uppercase()));
    g.to_bytes().unwrap()
}

fn entry(resref: &str) -> Struct {
    let mut s = Struct::new(0);
    s.push("InventoryRes", Value::ResRef(ResRef::new(resref)));
    s
}

fn edit(files: &mut [(String, Vec<u8>)], name: &str, f: impl FnOnce(&mut Gff)) {
    let slot = files
        .iter_mut()
        .find(|(n, _)| n == name)
        .unwrap_or_else(|| panic!("no {name}"));
    let mut g = Gff::parse(&slot.1).unwrap();
    f(&mut g);
    slot.1 = g.to_bytes().unwrap();
}

fn set(g: &mut Gff, label: &str, value: Value) {
    if let Some(f) = g.root.fields.iter_mut().find(|f| f.label == label) {
        f.value = value;
    } else {
        g.root.push(label, value);
    }
}

/// The synthetic module files with items in the first placeable, which is
/// useable, and its door linked to module `syn_b`.
fn files() -> Vec<(String, Vec<u8>)> {
    let mut files = synthetic::module_files();
    files.push(("nwscript.nss".into(), NSS.to_vec()));
    files.push(("baseitems.2da".into(), baseitems()));
    files.push(("syn_sword.uti".into(), uti("syn_sword", SWORD, 1)));
    files.push(("syn_medpac.uti".into(), uti("syn_medpac", MEDPAC, 5)));
    edit(&mut files, "syn_p.utp", |g| {
        set(g, "Useable", Value::Byte(1));
        set(g, "HasInventory", Value::Byte(1));
        set(
            g,
            "ItemList",
            Value::List(vec![
                entry("syn_sword"),
                entry("syn_medpac"),
                entry("syn_medpac"),
            ]),
        );
    });
    let area = format!("{}.git", synthetic::SYNTHETIC_AREA);
    edit(&mut files, &area, |g| {
        let list = g
            .root
            .fields
            .iter_mut()
            .find(|f| f.label == "Door List")
            .unwrap();
        let Value::List(doors) = &mut list.value else {
            panic!("a list")
        };
        doors[0].push("LinkedToModule", Value::ResRef(ResRef::new("syn_b")));
        doors[0].push("LinkedTo", Value::ExoString(String::new()));
        doors[0].push("LinkedToFlags", Value::Byte(2));
    });
    files
}

fn world() -> World {
    world_from(&files())
}

fn world_from(files: &[(String, Vec<u8>)]) -> World {
    let mut p = MemoryProvider::new("synthetic", ProviderKind::Override);
    for (name, bytes) in files {
        p.push(ResourceKey::parse(name).expect("key"), bytes.clone());
    }
    let mut layers: BTreeMap<ProviderKind, Vec<SharedProvider>> = BTreeMap::new();
    layers.insert(ProviderKind::Override, vec![Arc::new(p)]);
    let manager = ResourceManager::from_layers(layers).expect("stack");
    let mut w = load_module(&manager, SYNTHETIC_MODULE, 0)
        .expect("module")
        .world;
    // Module B: the same content with the door not linked anywhere.
    let mut b = synthetic::module_files();
    b.push(("nwscript.nss".into(), NSS.to_vec()));
    let mut source = FilesModuleSource::new(Vec::new(), LoadOptions::default());
    source.add("syn_b", b);
    w.attach_module_source(Arc::new(source));
    w
}

fn stepper() -> Stepper {
    Stepper::with_world(
        world(),
        StepperConfig {
            record: true,
            ..StepperConfig::new(0)
        },
    )
}

fn advance(s: &mut Stepper, ticks: u32) {
    for _ in 0..ticks {
        s.advance(DT);
    }
}

fn open_container(s: &mut Stepper) {
    let index = s.index_of(PLC).expect("container index");
    let id = s.interact(index).expect("queued");
    for _ in 0..600 {
        s.advance(DT);
        if s.container_shown().is_some() {
            break;
        }
    }
    assert!(
        matches!(s.result(id), Some((_, CommandOutcome::Accepted { .. }))),
        "{:?}",
        s.result(id)
    );
}

fn bases(items: &[cotoroid_protocol::ItemView]) -> Vec<(i32, u32)> {
    items.iter().map(|i| (i.base_item, i.stack)).collect()
}

#[test]
fn opening_a_container_shows_its_contents_and_take_and_put_move_them() {
    let mut s = stepper();
    assert!(s.container_shown().is_none());
    open_container(&mut s);
    let shown = s.container_shown().expect("shown").clone();
    assert_eq!((shown.serial, shown.container), (1, PLC));
    assert_eq!(
        bases(&shown.items),
        vec![(SWORD, 1), (MEDPAC, 5), (MEDPAC, 5)]
    );
    let leader = s.leader().expect("leader");
    assert!(s.inventory(leader).is_empty());
    // Take the sword; the panel refreshes from the core.
    let serial = s.item_serial();
    let sword = shown.items[0].item;
    let id = s.take_item(sword).expect("queued");
    advance(&mut s, 2);
    assert_eq!(
        s.result(id).map(|r| r.1),
        Some(CommandOutcome::Accepted { action: None })
    );
    assert!(s.item_serial() > serial);
    assert_eq!(bases(&s.inventory(leader)), vec![(SWORD, 1)]);
    assert_eq!(
        bases(&s.container_shown().unwrap().items),
        vec![(MEDPAC, 5), (MEDPAC, 5)]
    );
    // Put the sword back (v33): it goes to the front of the container.
    let id = s.put_item(sword).expect("queued");
    advance(&mut s, 2);
    assert_eq!(
        s.result(id).map(|r| r.1),
        Some(CommandOutcome::Accepted { action: None })
    );
    assert!(s.inventory(leader).is_empty());
    assert_eq!(
        bases(&s.container_shown().unwrap().items),
        vec![(SWORD, 1), (MEDPAC, 5), (MEDPAC, 5)]
    );
    // Take all.
    let id = s.take_all().expect("queued");
    advance(&mut s, 2);
    assert_eq!(
        s.result(id).map(|r| r.1),
        Some(CommandOutcome::Accepted { action: None })
    );
    assert_eq!(bases(&s.inventory(leader)), vec![(SWORD, 1), (MEDPAC, 10)]);
    assert!(s.container_shown().unwrap().items.is_empty());
    // A second take all is refused by the core and the reason is readable.
    let id = s.take_all().expect("queued");
    advance(&mut s, 2);
    let Some((_, CommandOutcome::Rejected(reason))) = s.result(id) else {
        panic!("{:?}", s.result(id))
    };
    assert_eq!(reject_name(reason), "cannot_take:empty");
    // Closing the panel forgets the container and closes it in the core
    // (v47, ADR-0045 amendment 1).
    let id = s.close_container().expect("queued");
    assert!(s.take_all().is_err());
    let batch = s.advance(DT * 2.0);
    assert_eq!(
        s.result(id).map(|r| r.1),
        Some(CommandOutcome::Accepted { action: None })
    );
    let closed = batch.events.iter().any(
        |e| matches!(e, CoreEvent::OpenStateChanged { entity, open: false, .. } if *entity == PLC),
    );
    assert!(closed, "{:?}", batch.events);
    assert!(s.close_container().is_none(), "nothing shown, nothing sent");
    // The recorded commands replay to the live hash.
    let hash = s.determinism_hash().unwrap().expect("recorded");
    let log = s.command_log().to_vec();
    assert_eq!(replay_command_log(world(), &log, s.tick().0).unwrap(), hash);
}

#[test]
fn equip_and_unequip_go_through_the_leader_and_the_core_validates() {
    let mut s = stepper();
    open_container(&mut s);
    let leader = s.leader().unwrap();
    s.take_all().unwrap();
    advance(&mut s, 2);
    let sword = s.inventory(leader)[0].item;
    let medpac = s.inventory(leader)[1].item;
    // The panel offers the slots the core's mask lists.
    assert_eq!(s.inventory(leader)[0].equip_slots, 0x10);
    let id = s.equip(sword, 4).unwrap();
    advance(&mut s, 2);
    assert_eq!(
        s.result(id).map(|r| r.1),
        Some(CommandOutcome::Accepted { action: None })
    );
    let worn = s.equipment(leader);
    assert_eq!((worn.len(), worn[0].slot, worn[0].item.item), (1, 4, sword));
    // The core refuses a medpac in the hand; the frontend decided nothing.
    let id = s.equip(medpac, 4).unwrap();
    advance(&mut s, 2);
    let Some((_, CommandOutcome::Rejected(r))) = s.result(id) else {
        panic!()
    };
    assert_eq!(reject_name(r), "cannot_equip:slot_not_allowed");
    let id = s.unequip(sword).unwrap();
    advance(&mut s, 2);
    assert_eq!(
        s.result(id).map(|r| r.1),
        Some(CommandOutcome::Accepted { action: None })
    );
    assert!(s.equipment(leader).is_empty());
    assert_eq!(s.inventory(leader).len(), 2);
}

#[test]
fn scheduled_takes_and_equips_are_numbered_in_call_order() {
    let mut s = stepper();
    let plc = s.index_of(PLC).unwrap();
    let a = s.schedule_take(200, plc, None).unwrap();
    let b = s.schedule_equip(210, ItemId(0), 4).unwrap();
    assert_eq!((a.0, b.0), (1, 2));
    assert!(s.schedule_take(1, 9_999, None).is_err());
}

#[test]
fn the_stepper_follows_a_module_change() {
    let mut s = stepper();
    open_container(&mut s);
    let leader = s.leader().unwrap();
    s.take_all().unwrap();
    advance(&mut s, 2);
    let before = bases(&s.inventory(leader));
    assert_eq!(s.module_serial(), 0);
    let first_module = s.module_view().unwrap().module.clone();
    // Through the linked door.
    let index = s.index_of(DOOR).unwrap();
    s.interact(index).unwrap();
    let mut changed: Option<CoreEvent> = None;
    for _ in 0..3_000 {
        let batch = s.advance(DT);
        changed = batch
            .events
            .into_iter()
            .find(|e| matches!(e, CoreEvent::ModuleChanged { .. }));
        if changed.is_some() {
            break;
        }
    }
    assert!(changed.is_some(), "the door led to syn_b");
    assert_eq!(s.module_serial(), 1);
    assert_ne!(s.module_view().unwrap().module, first_module);
    assert_eq!(s.module_view().unwrap().module, "syn_b");
    // Entity indices are the new module's; the player is entity 0 again.
    assert_eq!(s.entity_count(), s.module_view().unwrap().entities.len());
    assert_eq!(s.player_index(), Some(0));
    assert_eq!(s.entity_kind(0), Some(EntityKind::Player));
    // Nothing to interpolate from the old module.
    assert_eq!(s.snapshot(), s.previous_snapshot());
    // The container panel belongs to the old module.
    assert!(s.container_shown().is_none());
    // The player's items came along.
    let leader = s.leader().unwrap();
    assert_eq!(bases(&s.inventory(leader)), before);
    // Picking works on the new walkmesh (the pick triangles were rebuilt).
    assert!(s.pick([6.0, 10.0, -1.0], [0.0, -1.0, 0.0]).is_some());
    // And the whole run replays to the live hash through the transition.
    let hash = s.determinism_hash().unwrap().expect("recorded");
    let log = s.command_log().to_vec();
    assert_eq!(replay_command_log(world(), &log, s.tick().0).unwrap(), hash);
}

#[test]
fn a_module_change_tells_no_item_notices() {
    // A companion that carries a sword joins: across a module change the
    // party gets the new module's handles, and the old ones answer nothing,
    // so a tally read through them would call everything lost.
    let mut files = files();
    edit(&mut files, "syn_c.utc", |g| {
        // Worn in the right hand (slot bit 0x10): a pack would pool into
        // the player's on joining, worn gear stays the companion's.
        let mut worn = Struct::new(0x10);
        worn.push("EquippedRes", Value::ResRef(ResRef::new("syn_sword")));
        set(g, "Equip_ItemList", Value::List(vec![worn]));
    });
    let mut w = world_from(&files);
    let companion = w
        .scripts()
        .and_then(|s| s.tags.get("syn_creature"))
        .and_then(|l| l.first().copied())
        .expect("the synthetic creature");
    w.party_add_member(2, companion).expect("joins");
    let mut s = Stepper::with_world(
        w,
        StepperConfig {
            record: true,
            ..StepperConfig::new(0)
        },
    );
    advance(&mut s, 2);
    assert_eq!(s.snapshot().control.party.len(), 2);
    // The player takes the container's items (the panel shows the move).
    open_container(&mut s);
    s.take_all().unwrap();
    advance(&mut s, 2);
    s.close_container();
    advance(&mut s, 2);
    assert!(s.take_item_notices().is_empty());
    let carried = |s: &Stepper| -> Vec<(i32, u32)> {
        let mut all: Vec<(i32, u32)> = s
            .party_pack()
            .into_iter()
            .map(|(_, i)| (i.base_item, i.stack))
            .collect();
        for m in s.snapshot().control.party.clone() {
            all.extend(
                s.equipment(m)
                    .into_iter()
                    .map(|e| (e.item.base_item, e.item.stack)),
            );
        }
        all.sort_unstable();
        all
    };
    let before = carried(&s);
    assert_eq!(before.iter().filter(|(b, _)| *b == SWORD).count(), 2);
    // Through the linked door: nothing lost, nothing received.
    let index = s.index_of(DOOR).unwrap();
    s.interact(index).unwrap();
    let mut crossed = false;
    for _ in 0..3_000 {
        let batch = s.advance(DT);
        if batch
            .events
            .iter()
            .any(|e| matches!(e, CoreEvent::ModuleChanged { .. }))
        {
            crossed = true;
            break;
        }
    }
    assert!(crossed, "the door led to syn_b");
    advance(&mut s, 4);
    assert_eq!(s.snapshot().control.party.len(), 2);
    assert_eq!(carried(&s), before, "the party carried everything across");
    let lines: Vec<String> = s.take_item_notices().iter().map(|n| n.line()).collect();
    assert!(lines.is_empty(), "{lines:?}");
}

#[test]
fn opening_inventory_holds_the_clock_and_closing_it_resumes() {
    let mut s = stepper();
    s.set_hold_clock_for_screens(true);
    open_container(&mut s);
    let leader = s.leader().unwrap();
    s.take_all().unwrap();
    advance(&mut s, 2);
    let sword = s.inventory(leader)[0].item;

    assert!(!s.inventory_open());
    assert!(!s.clock_is_held());

    // Opening inventory holds the clock.
    s.set_inventory_open(true);
    assert!(s.inventory_open());
    assert!(s.clock_is_held());

    let before = s.tick();
    let batch = s.advance(DT * 5.0);
    assert_eq!((batch.ticks, batch.events.len()), (0, 0));
    assert_eq!(s.tick(), before, "no time passes while inventory is open");

    // Equipping an item is admissible while paused; applied at the current tick.
    let id = s.equip(sword, 4).unwrap();
    let batch = s.advance(DT);
    assert_eq!(batch.ticks, 0);
    assert_eq!(s.tick(), before, "equip is applied without advancing time");
    assert_eq!(
        s.result(id).map(|r| r.1),
        Some(CommandOutcome::Accepted { action: None })
    );
    let worn = s.equipment(leader);
    assert_eq!((worn.len(), worn[0].slot, worn[0].item.item), (1, 4, sword));

    // A command that is not admissible while paused is refused.
    let player = s.player_index().unwrap();
    let steer_id = s.steer(player, Facing(0), Gait::Run).unwrap();
    s.advance(DT);
    assert_eq!(s.tick(), before);
    assert_eq!(
        s.result(steer_id).map(|r| r.1),
        Some(CommandOutcome::Rejected(RejectReason::NotWhilePaused))
    );

    // Closing inventory unholds the clock.
    s.set_inventory_open(false);
    assert!(!s.inventory_open());
    assert!(!s.clock_is_held());

    let batch = s.advance(DT);
    assert_eq!(batch.ticks, 1);
    assert_eq!(
        s.tick(),
        Tick(before.0 + 1),
        "time resumes after closing inventory"
    );
}

#[test]
fn without_hold_clock_opening_inventory_does_not_hold_clock() {
    let mut s = stepper();
    s.set_hold_clock_for_screens(false);
    assert!(s.toggle_inventory());
    assert!(s.inventory_open());
    assert!(!s.clock_is_held());

    let before = s.tick();
    let batch = s.advance(DT);
    assert_eq!(batch.ticks, 1);
    assert_eq!(s.tick(), Tick(before.0 + 1));

    assert!(!s.toggle_inventory());
    assert!(!s.inventory_open());
}

#[test]
fn the_party_pack_options_and_actor_commands_answer_for_a_member() {
    let mut s = stepper();
    open_container(&mut s);
    let leader = s.leader().unwrap();
    s.take_all().unwrap();
    advance(&mut s, 2);
    let sword = s.inventory(leader)[0].item;
    let medpac = s.inventory(leader)[1].item;
    // With one member the shared pack is that member's pack, each row tagged with its holder.
    let pack = s.party_pack();
    assert_eq!(pack.len(), s.inventory(leader).len());
    assert!(pack.iter().all(|(holder, _)| *holder == leader));
    // The options name the slots the core allows for this member; a medpac has none.
    let options = s.item_options(leader, sword).unwrap();
    assert!(options.equipment.iter().any(|e| e.slot == 4 && e.legal));
    assert!(s.item_options(leader, medpac).unwrap().equipment.is_empty());
    // The actor commands are the leader's own commands with the actor named.
    let id = s.equip_for(leader, sword, 4);
    advance(&mut s, 2);
    assert_eq!(
        s.result(id).map(|r| r.1),
        Some(CommandOutcome::Accepted { action: None })
    );
    assert_eq!(s.equipment(leader).len(), 1);
    assert_eq!(s.party_pack().len(), 1);
    let id = s.unequip_for(leader, sword);
    advance(&mut s, 2);
    assert_eq!(
        s.result(id).map(|r| r.1),
        Some(CommandOutcome::Accepted { action: None })
    );
    assert!(s.equipment(leader).is_empty());
}

#[test]
fn icon_resrefs_and_body_previews_are_read_only_answers() {
    let mut s = stepper();
    open_container(&mut s);
    let leader = s.leader().unwrap();
    s.take_all().unwrap();
    advance(&mut s, 2);
    let sword = s.inventory(leader)[0].item;
    let medpac = s.inventory(leader)[1].item;
    // `i` + itemclass (lowercased) + `_` + three digits; no class, no icon.
    assert_eq!(s.item_icon_resref(sword).as_deref(), Some("isynsword_001"));
    assert_eq!(s.item_icon_resref(medpac), None);
    assert_eq!(s.item_icon_resref(cotoroid_protocol::ItemId(9999)), None);
    // The synthetic module has no `appearance.2da`: the rule does not apply,
    // and asking changes nothing.
    let before = s.inventory(leader).len();
    assert!(s.member_body_preview(leader, Some(sword)).is_none());
    assert!(s.member_body_preview(leader, None).is_none());
    // The held and head answers share the core rule for a worn item's model.
    let held = s.member_held_preview(leader, sword);
    assert_eq!(held, s.member_head_gear_preview(leader, Some(sword)));
    assert!(s.member_head_gear_preview(leader, None).is_none());
    assert!(
        s.member_held_preview(leader, cotoroid_protocol::ItemId(9999))
            .is_none()
    );
    assert_eq!(s.inventory(leader).len(), before);
    assert!(s.equipment(leader).is_empty());
}

/// ADR-0047, the auto-pause on an enemy sighted: the pause is the tactical pause (not an open
/// screen), and with it on the inventory still opens and an equip is accepted and applied
/// without time passing, which is what the pause is for (shields, stims and weapons are set
/// before the first blow).
#[test]
fn the_tactical_pause_lets_the_inventory_open_and_equip_work() {
    let mut s = stepper();
    s.set_hold_clock_for_screens(true);
    open_container(&mut s);
    let leader = s.leader().unwrap();
    s.take_all().unwrap();
    advance(&mut s, 2);
    let sword = s.inventory(leader)[0].item;

    s.set_tactical_pause(true);
    assert!(s.tactical_pause() && s.clock_is_held());
    let before = s.tick();
    s.set_inventory_open(true);
    assert!(s.inventory_open() && s.clock_is_held());

    let id = s.equip(sword, 4).unwrap();
    let batch = s.advance(DT);
    assert_eq!(batch.ticks, 0);
    assert_eq!(s.tick(), before, "equip is applied without advancing time");
    assert_eq!(
        s.result(id).map(|r| r.1),
        Some(CommandOutcome::Accepted { action: None })
    );
    assert_eq!(s.equipment(leader).len(), 1);

    // Closing the inventory leaves the tactical pause holding the clock.
    s.set_inventory_open(false);
    assert!(s.clock_is_held());
    assert_eq!(s.advance(DT).ticks, 0);
    s.set_tactical_pause(false);
    assert_eq!(s.advance(DT).ticks, 1);
}

#[test]
fn items_the_player_takes_are_not_told_even_when_the_panel_closed_with_the_take() {
    let mut s = stepper();
    // A new stepper tells nothing about what the party already held.
    assert!(s.take_item_notices().is_empty());
    open_container(&mut s);
    let shown = s.container_shown().unwrap().clone();
    // Taken out of a container whose panel shows the move: nothing told
    // and nothing for putting it back either.
    s.take_item(shown.items[0].item).unwrap();
    advance(&mut s, 2);
    assert!(s.take_item_notices().is_empty());
    s.put_item(shown.items[0].item).unwrap();
    advance(&mut s, 2);
    assert!(s.take_item_notices().is_empty());
    // The take-all key takes everything and closes the panel in the same
    // frame, so the items arrive with no panel shown: still a take, still
    // nothing told. A gift stays told (`tally_diff`).
    s.take_all().unwrap();
    s.close_container();
    advance(&mut s, 4);
    assert!(s.container_shown().is_none());
    let leader = s.leader().unwrap();
    let medpacs: u32 = s
        .inventory(leader)
        .iter()
        .filter(|i| i.base_item == MEDPAC)
        .map(|i| i.stack)
        .sum();
    assert_eq!(medpacs, 10);
    assert!(s.take_item_notices().is_empty());
    // Equipping and unequipping move items inside the party: nothing told.
    let leader = s.leader().unwrap();
    let sword = s
        .inventory(leader)
        .iter()
        .find(|i| i.base_item == SWORD)
        .unwrap()
        .item;
    s.equip(sword, 4).unwrap();
    advance(&mut s, 2);
    s.unequip(sword).unwrap();
    advance(&mut s, 2);
    assert!(s.take_item_notices().is_empty());
}

#[test]
fn item_notice_lines_name_the_item_and_count_units_and_credits() {
    use cotoroid_godot::stepper::{ItemNotice, ItemNoticeKind};
    let n = |kind, name: &str, count| ItemNotice {
        kind,
        name: name.into(),
        count,
        template: None,
    };
    assert_eq!(
        n(ItemNoticeKind::Received, "Medpac", 1).line(),
        "Received: Medpac"
    );
    assert_eq!(
        n(ItemNoticeKind::Lost, "Datapad", 2).line(),
        "Lost: Datapad \u{d7}2"
    );
    assert_eq!(
        n(ItemNoticeKind::CreditsReceived, "", 50).line(),
        "Received 50 credits"
    );
    assert_eq!(
        n(ItemNoticeKind::CreditsLost, "", 7).line(),
        "Lost 7 credits"
    );
    assert_eq!(ItemNoticeKind::CreditsLost.word(), "credits_lost");
}

#[test]
fn credits_the_player_takes_out_of_a_container_are_not_told() {
    // A stack of 7 credits (base item 57, the default `BASE_ITEM_CREDITS`)
    // beside the container's items: taken, it becomes the party's credits.
    let mut files = files();
    files.push(("syn_credits.uti".into(), uti("syn_credits", 57, 7)));
    edit(&mut files, "syn_p.utp", |g| {
        set(
            g,
            "ItemList",
            Value::List(vec![entry("syn_sword"), entry("syn_credits")]),
        );
    });
    let mut s = Stepper::with_world(
        world_from(&files),
        StepperConfig {
            record: true,
            ..StepperConfig::new(0)
        },
    );
    let before = s.credits();
    open_container(&mut s);
    // The take-all key: take everything and close in the same frame.
    s.take_all().unwrap();
    s.close_container();
    advance(&mut s, 4);
    assert_eq!(s.credits(), before + 7);
    assert!(s.take_item_notices().is_empty());
}

#[test]
fn a_companion_leaving_with_their_gear_tells_no_notices() {
    use crate::screens_fixture::{MEMBER_TAG, module, spec};
    use crate::scripts_common::{E, act, call, d, s, tag};
    use cotoroid_core::script::{ScriptConfig, ScriptMode};
    // The screens module: its load script puts the synthetic creature in the
    // party. Here the companion wields a sword (base item 0); half a second
    // in the player is given one (told: the notice tally now counts both
    // members), and a second in the companion leaves and is despawned, as
    // the party screen does, taking their sword along: no notice.
    let mut m = module(0);
    m.file("syn_sword.uti", uti("syn_sword", 0, 1));
    // Worn in the right hand (slot 4: the entry's struct id is the slot flag).
    let mut worn = Struct::new(1 << 4);
    worn.push("EquippedRes", Value::ResRef(ResRef::new("syn_sword")));
    m.set("syn_c.utc", "Equip_ItemList", Value::List(vec![worn]));
    let gift = d(
        "CreateItemOnObject",
        vec![s("syn_sword"), call("GetFirstPC", vec![]), E::I(1)],
    );
    m.script(
        "syn_load",
        vec![
            d("AddPartyMember", vec![E::I(2), tag(MEMBER_TAG)]),
            d("DelayCommand", vec![E::F(0.5), act(vec![gift])]),
            d(
                "DelayCommand",
                vec![
                    E::F(1.0),
                    act(vec![
                        d("RemovePartyMember", vec![E::I(2)]),
                        d("DestroyObject", vec![tag(MEMBER_TAG)]),
                    ]),
                ],
            ),
        ],
    );
    let world = cotoroid_core::load_module_with_player(
        &m.manager(),
        SYNTHETIC_MODULE,
        0,
        &LoadOptions {
            scripts: ScriptConfig {
                mode: ScriptMode::Strict,
                ..ScriptConfig::default()
            },
        },
        &spec(),
    )
    .expect("loads")
    .world;
    let mut s = Stepper::with_world(
        world,
        StepperConfig {
            record: true,
            ..StepperConfig::new(0)
        },
    );
    advance(&mut s, 3);
    assert_eq!(s.snapshot().control.party.len(), 2, "the companion joined");
    let member = s.snapshot().control.party[1];
    assert!(
        s.equipment(member)
            .iter()
            .any(|e| e.item.tag == "SYN_SWORD"),
        "the companion wields the sword"
    );
    let joined = s.take_item_notices();
    assert!(joined.is_empty(), "{joined:?}");
    advance(&mut s, 42);
    let gift: Vec<String> = s.take_item_notices().iter().map(|n| n.line()).collect();
    assert_eq!(gift, vec!["Received: SYN_SWORD"]);
    advance(&mut s, 60);
    assert_eq!(s.snapshot().control.party.len(), 1, "the companion left");
    assert!(s.equipment(member).is_empty(), "and took the sword along");
    let left = s.take_item_notices();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn many_items_gained_or_lost_before_the_hud_takes_them_are_one_line() {
    use crate::screens_fixture::{module, spec};
    use crate::scripts_common::{E, act, call, d, s};
    use cotoroid_core::script::{ScriptConfig, ScriptMode};
    // Five different items given a tenth of a second apart, then taken away
    // the same way (a capture strips the party): the HUD takes nothing
    // meanwhile (a cutscene has the screen), so each comes as one line.
    let names = ["syn_ga", "syn_gb", "syn_gc", "syn_gd", "syn_ge"];
    let mut m = module(0);
    let mut script = Vec::new();
    for (n, name) in names.iter().enumerate() {
        m.file(&format!("{name}.uti"), uti(name, 0, 1));
        let at = 0.5 + 0.1 * n as f32;
        let give = d(
            "CreateItemOnObject",
            vec![s(name), call("GetFirstPC", vec![]), E::I(1)],
        );
        let held = call(
            "GetItemPossessedBy",
            vec![call("GetFirstPC", vec![]), s(&name.to_uppercase())],
        );
        let take = d("DestroyObject", vec![held]);
        script.push(d("DelayCommand", vec![E::F(at), act(vec![give])]));
        script.push(d("DelayCommand", vec![E::F(at + 2.0), act(vec![take])]));
    }
    m.script("syn_load", script);
    let world = cotoroid_core::load_module_with_player(
        &m.manager(),
        SYNTHETIC_MODULE,
        0,
        &LoadOptions {
            scripts: ScriptConfig {
                mode: ScriptMode::Strict,
                ..ScriptConfig::default()
            },
        },
        &spec(),
    )
    .expect("loads")
    .world;
    let mut s = Stepper::with_world(
        world,
        StepperConfig {
            record: true,
            ..StepperConfig::new(0)
        },
    );
    advance(&mut s, 60);
    let gained: Vec<String> = s.take_item_notices().iter().map(|n| n.line()).collect();
    assert_eq!(
        gained,
        vec!["Received 5 items: SYN_GA, SYN_GB and 3 more"],
        "one line for five items"
    );
    advance(&mut s, 180);
    let lost: Vec<String> = s.take_item_notices().iter().map(|n| n.line()).collect();
    assert_eq!(lost, vec!["Lost 5 items: SYN_GA, SYN_GB and 3 more"]);
}

#[test]
fn notices_fold_by_item_and_credits_and_group_from_four_items() {
    use ItemNoticeKind::{CreditsLost, CreditsReceived, Lost, Received};
    use cotoroid_godot::stepper::{GROUP_FROM, ItemNotice, ItemNoticeKind, group_item_notices};
    let n = |kind, name: &str, count| ItemNotice {
        kind,
        name: name.into(),
        count,
        template: None,
    };
    let lines = |batch: Vec<ItemNotice>| -> Vec<String> {
        group_item_notices(batch).iter().map(|n| n.line()).collect()
    };
    // Below the threshold each item keeps its line; the same item and the
    // credits add up.
    assert_eq!(GROUP_FROM, 4);
    assert_eq!(
        lines(vec![
            n(Received, "Medpac", 1),
            n(CreditsReceived, "", 20),
            n(Lost, "Datapad", 1),
            n(Received, "Medpac", 2),
            n(CreditsReceived, "", 30),
            n(CreditsLost, "", 5),
            n(Received, "Stim", 1),
            n(Received, "Grenade", 1),
        ]),
        vec![
            "Received: Medpac \u{d7}3",
            "Received 50 credits",
            "Lost: Datapad",
            "Lost 5 credits",
            "Received: Stim",
            "Received: Grenade",
        ]
    );
    // Four different items lost: one line where the first was; gains stay.
    assert_eq!(
        lines(vec![
            n(Received, "Medpac", 1),
            n(Lost, "Blaster", 1),
            n(Lost, "Armour", 1),
            n(Lost, "Blaster", 1),
            n(Lost, "Belt", 1),
            n(Lost, "Gloves", 2),
        ]),
        vec![
            "Received: Medpac",
            "Lost 4 items: Blaster, Armour and 2 more",
        ]
    );
    assert!(group_item_notices(Vec::new()).is_empty());
    assert_eq!(ItemNoticeKind::LostMany.word(), "lost_many");
    assert_eq!(ItemNoticeKind::ReceivedMany.word(), "received_many");
}

#[test]
fn item_charges_reads_the_charges_left_and_zero_for_none_or_unknown() {
    let mut files = files();
    edit(&mut files, "syn_sword.uti", |g| {
        set(g, "Charges", Value::Byte(3))
    });
    let mut s = Stepper::with_world(world_from(&files), StepperConfig::new(0));
    open_container(&mut s);
    let shown = s.container_shown().expect("shown").clone();
    let charges: Vec<i32> = shown.items.iter().map(|i| s.item_charges(i.item)).collect();
    assert_eq!(charges, vec![3, 0, 0]);
    assert_eq!(s.item_charges(ItemId(u32::MAX)), 0);
}

/// The escape from a capturing ship (ADR-0027 amendment 15, ADR-0058): a creature that is
/// no member takes control alone, and what it takes goes into the party's pack,
/// which the module's player character holds while the switch keeps it out of
/// the roster. The shared pack lists it (Mission's pickups were in no
/// panel), and the switched-in creature may equip from it.
#[test]
fn a_switched_in_creature_sees_what_it_takes_in_the_party_pack() {
    let mut w = world();
    let pc = w.module_view().unwrap().player;
    let npc = w
        .module_view()
        .unwrap()
        .entities
        .iter()
        .find(|d| d.kind == EntityKind::Creature && d.id != pc)
        .map(|d| d.id)
        .expect("a creature in the synthetic module");
    assert!(w.party_add_available(2, None, Some(npc)));
    assert!(w.party_switch_character(2));
    assert_eq!(w.player(), Some(npc));
    assert!(!w.control().in_party(pc), "the switch keeps the PC out");
    let mut s = Stepper::with_world(
        w,
        StepperConfig {
            record: true,
            ..StepperConfig::new(0)
        },
    );
    advance(&mut s, 2);
    assert_eq!(s.leader(), Some(npc));
    open_container(&mut s);
    s.take_all().unwrap();
    advance(&mut s, 2);
    // The items went to the party's pack holder, not to the creature.
    assert!(s.inventory(npc).is_empty());
    let held = s.inventory(pc);
    assert_eq!(held.len(), 2, "the sword and the medpac stack");
    let pack = s.party_pack();
    assert_eq!(pack.len(), held.len(), "the pack shows what was taken");
    assert!(pack.iter().all(|(holder, _)| *holder == pc));
    // The switched-in creature equips from it.
    let sword = held[0].item;
    let id = s.equip_for(npc, sword, 4);
    advance(&mut s, 2);
    assert_eq!(
        s.result(id).map(|r| r.1),
        Some(CommandOutcome::Accepted { action: None })
    );
    assert_eq!(s.equipment(npc).len(), 1);
    assert_eq!(s.party_pack().len(), 1);
}
