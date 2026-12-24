// SPDX-License-Identifier: GPL-3.0-or-later

//! The combat interface of the stepper (protocol v35, ADR-0047): queued
//! commands, the party's combat status, the attack preview, the quickbar,
//! the reject reason and the notice queue, on the synthetic module with a
//! hostile creature next to the player. The `CotoroidWorld` calls are glue
//! over these (a Godot object cannot be built without Godot), so the tests
//! drive the stepper. No Godot process.

use std::collections::BTreeMap;
use std::sync::Arc;

use cotoroid_core::synthetic::{self, SYNTHETIC_AREA, SYNTHETIC_MODULE};
use cotoroid_core::{World, load_module};
use cotoroid_formats::gff::{Gff, Value};
use cotoroid_godot::stepper::{Stepper, StepperConfig, queue_of};
use cotoroid_protocol::{
    AttackMode, CommandId, CommandOutcome, CoreCommand, EntityId, ItemId, QueueMode, RejectReason,
};
use cotoroid_resources::{
    MemoryProvider, ProviderKind, ResourceKey, ResourceManager, SharedProvider,
};

const NSS: &[u8] = include_bytes!("../../cotoroid-core/tests/fixtures/synthetic_world.nss");
const DT: f64 = 1.0 / 60.0;
const CREATURE: EntityId = EntityId::new(1, 0);
const PLAYER: EntityId = EntityId::new(0, 0);

fn set(g: &mut Gff, label: &str, value: Value) {
    match g.root.fields.iter_mut().find(|f| f.label == label) {
        Some(f) => f.value = value,
        None => g.root.push(label, value),
    }
}

/// `repute.2da` (ADR-0024): faction 1 is hostile to the player and the player
/// to it. The data columns start at faction 1; the player's column is
/// mirrored from its row.
fn repute() -> Vec<u8> {
    let mut t = cotoroid_formats::twoda::TwoDa::new(vec!["label".into(), "hostile".into()]);
    t.push_row(vec![Some("Player".into()), Some("0".into())]);
    t.push_row(vec![Some("Hostile".into()), Some("100".into())]);
    t.to_binary().expect("2da")
}

fn world() -> World {
    let mut files: BTreeMap<String, Vec<u8>> = synthetic::module_files().into_iter().collect();
    let mut utc = Gff::parse(&files["syn_c.utc"]).expect("utc");
    set(&mut utc, "FactionID", Value::Word(1));
    set(&mut utc, "MaxHitPoints", Value::Short(30));
    set(&mut utc, "CurrentHitPoints", Value::Short(30));
    files.insert("syn_c.utc".into(), utc.to_bytes().expect("utc bytes"));
    let git_name = format!("{SYNTHETIC_AREA}.git");
    let mut git = Gff::parse(&files[&git_name]).expect("git");
    if let Some(f) = git
        .root
        .fields
        .iter_mut()
        .find(|f| f.label == "Creature List")
        && let Value::List(items) = &mut f.value
        && let Some(item) = items.get_mut(0)
    {
        for field in &mut item.fields {
            match field.label.as_str() {
                "XPosition" => field.value = Value::Float(1.5),
                "YPosition" => field.value = Value::Float(0.5),
                _ => {}
            }
        }
    }
    files.insert(git_name, git.to_bytes().expect("git bytes"));
    files.insert("nwscript.nss".into(), NSS.to_vec());
    files.insert("repute.2da".into(), repute());
    let mut p = MemoryProvider::new("synthetic", ProviderKind::Override);
    for (name, bytes) in files {
        p.push(ResourceKey::parse(&name).expect("key"), bytes);
    }
    let mut layers: BTreeMap<ProviderKind, Vec<SharedProvider>> = BTreeMap::new();
    layers.insert(ProviderKind::Override, vec![Arc::new(p)]);
    let manager = ResourceManager::from_layers(layers).expect("stack");
    load_module(&manager, SYNTHETIC_MODULE, 0)
        .expect("synthetic module")
        .world
}

fn stepper() -> Stepper {
    Stepper::with_world(world(), StepperConfig::new(0))
}

fn creature_index(s: &Stepper) -> usize {
    s.index_of(CREATURE).expect("creature index")
}

fn run(s: &mut Stepper, ticks: u32) {
    for _ in 0..ticks {
        s.advance(DT);
    }
}

fn body(s: &Stepper, id: CommandId) -> Option<&CoreCommand> {
    s.pending_commands()
        .iter()
        .find(|c| c.id == id)
        .map(|c| &c.body)
}

fn queued(s: &Stepper, id: CommandId) -> Option<QueueMode> {
    match body(s, id)? {
        CoreCommand::Attack { queue, .. }
        | CoreCommand::ModeAttack { queue, .. }
        | CoreCommand::CastPower { queue, .. }
        | CoreCommand::UseItem { queue, .. } => Some(*queue),
        _ => None,
    }
}

#[test]
fn queue_words_are_exact() {
    assert_eq!(queue_of("replace"), Some(QueueMode::Replace));
    assert_eq!(queue_of("append"), Some(QueueMode::Append));
    assert_eq!(queue_of("order"), Some(QueueMode::Order));
    assert_eq!(queue_of("free"), Some(QueueMode::Free));
    assert_eq!(queue_of("now"), None);
    assert_eq!(queue_of(""), None);
}

#[test]
fn every_command_queues_with_its_mode_and_bad_indices_are_refused() {
    let mut s = stepper();
    let c = creature_index(&s);
    for queue in [QueueMode::Replace, QueueMode::Append, QueueMode::Order] {
        let id = s.attack_queued(c, queue).expect("attack");
        assert_eq!(queued(&s, id), Some(queue));
        let id = s
            .mode_attack_queued(AttackMode::Flurry, c, queue)
            .expect("mode attack");
        assert_eq!(queued(&s, id), Some(queue));
        let id = s.cast_power_queued(1, Some(c), queue).expect("cast");
        assert_eq!(queued(&s, id), Some(queue));
        let id = s.cast_power_queued(1, None, queue).expect("cast self");
        assert_eq!(queued(&s, id), Some(queue));
    }
    for queue in [QueueMode::Order, QueueMode::Free] {
        let id = s.use_item_queued(ItemId(1), None, queue).expect("item");
        assert_eq!(queued(&s, id), Some(queue));
    }
    let bad = s.entity_count() + 5;
    assert!(s.attack_queued(bad, QueueMode::Order).is_err());
    assert!(
        s.mode_attack_queued(AttackMode::Flurry, bad, QueueMode::Order)
            .is_err()
    );
    assert!(s.cast_power_queued(1, Some(bad), QueueMode::Order).is_err());
    assert!(
        s.use_item_queued(ItemId(1), Some(bad), QueueMode::Order)
            .is_err()
    );
    assert!(s.clear_orders(Some(bad), None).is_err());
}

#[test]
fn clear_orders_names_the_actor_and_the_action() {
    let mut s = stepper();
    let id = s.clear_orders(None, None).expect("all of the leader");
    assert!(matches!(
        body(&s, id),
        Some(CoreCommand::ClearOrders { actor, action: None }) if *actor == PLAYER
    ));
    let player = s.player_index().expect("player");
    let id = s.clear_orders(Some(player), Some(9)).expect("one order");
    assert!(matches!(
        body(&s, id),
        Some(CoreCommand::ClearOrders { actor, action: Some(a) }) if *actor == PLAYER && a.0 == 9
    ));
    s.advance(DT);
    assert!(matches!(
        s.result(id),
        Some((_, CommandOutcome::Accepted { .. }))
    ));
}

#[test]
fn combat_status_has_a_row_per_party_member() {
    let mut s = stepper();
    run(&mut s, 2);
    let rows = s.combat_status();
    assert_eq!(rows.len(), s.control().party.len());
    assert!(!rows.is_empty());
    let first = &rows[0];
    assert_eq!(first.entity, s.player_index());
    assert!(first.leader && first.player && first.alive);
    assert_eq!(first.tick, s.tick().0);
    assert!(first.current.is_none() && first.round.is_none() && first.orders.is_empty());
    assert_eq!(first.next_free_item, None);
}

#[test]
fn an_attack_shows_as_the_current_action_and_an_order_in_the_list() {
    let mut s = stepper();
    let c = creature_index(&s);
    s.attack_queued(c, QueueMode::Replace).expect("attack");
    run(&mut s, 2);
    let rows = s.combat_status();
    let cur = rows[0].current.expect("current action");
    assert_eq!((cur.kind, cur.target), ("attack", Some(c)));
    let id = s.attack_queued(c, QueueMode::Order).expect("order");
    run(&mut s, 2);
    let Some((_, CommandOutcome::Accepted { action: Some(a) })) = s.result(id) else {
        panic!("order not accepted: {:?}", s.result(id));
    };
    let rows = s.combat_status();
    assert!(rows[0].orders.iter().any(|o| o.action == a.0));
}

#[test]
fn the_preview_is_ok_on_a_hostile_and_refused_on_the_leader() {
    let s = stepper();
    let p = s.attack_preview(creature_index(&s), None).expect("preview");
    assert!(p.view.hit_percent <= 100);
    assert!(p.view.damage.min <= p.view.damage.max);
    assert!(
        p.terms
            .iter()
            .all(|t| matches!(t.kind, "attack" | "defence" | "miss"))
    );
    let own = s.player_index().expect("player");
    assert_eq!(s.attack_preview(own, None).unwrap_err(), "self_target");
    assert_eq!(
        s.attack_preview(s.entity_count() + 3, None).unwrap_err(),
        "unknown_target"
    );
}

#[test]
fn the_quickbar_answers_for_the_leader() {
    let s = stepper();
    // The synthetic party carries no item with a power, so the list is
    // empty; every line that exists has a count.
    for r in &s.quickbar() {
        assert!(r.entry.count > 0);
    }
}

#[test]
fn a_rejected_command_has_a_reason_and_an_accepted_one_has_none() {
    let mut s = stepper();
    let c = creature_index(&s);
    let good = s.attack_queued(c, QueueMode::Replace).expect("attack");
    let bad = s
        .use_item_queued(ItemId(777), None, QueueMode::Order)
        .expect("queued");
    assert_eq!(s.command_reject_reason(bad), "", "not stepped yet");
    s.advance(DT);
    assert_eq!(s.command_reject_reason(good), "");
    assert!(matches!(
        s.result(bad),
        Some((_, CommandOutcome::Rejected(RejectReason::CannotUse(_))))
    ));
    assert!(s.command_reject_reason(bad).contains("CannotUse"));
    assert_eq!(s.command_reject_reason(CommandId(99_999)), "");
}

#[test]
fn the_notices_drain_on_read() {
    let mut s = stepper();
    let c = creature_index(&s);
    s.attack_queued(c, QueueMode::Order).expect("order");
    run(&mut s, 400);
    // Whatever was noted is returned once; the queue is then empty.
    for n in &s.take_combat_notices() {
        assert!(matches!(
            n.kind,
            "enemy_sighted" | "order_dropped" | "order_failed"
        ));
    }
    assert!(s.take_combat_notices().is_empty());
}
