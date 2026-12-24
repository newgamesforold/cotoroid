// SPDX-License-Identifier: GPL-3.0-or-later

//! Combat orders, free items, swing release and enemy sighting (ADR-0047) on
//! the synthetic module. The behaviour is a design decision, not yet checked
//! against the original. Nothing
//! here comes from game content.

use crate::combat_common;
use crate::interact_common;
use crate::perception_common;
use crate::scripts_common;
use crate::use_common;

use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
use cotoroid_core::{MAX_ORDERS, ROUND_TICKS, World, determinism_hash};
use cotoroid_formats::gff::Value;
use cotoroid_protocol::{
    ActionId, AttackEndReason, AttackMode, CancelCause, CastFailure, CombatActionKind,
    CommandOutcome, CoreCommand, CoreEvent, EntityId, Facing, Gait, ItemId, MemberCombatView,
    OrderDropReason, Position, Query, QueryResult, QueueMode, RejectReason, Tick, UseRefusal,
};
use cotoroid_save::native::NativeSave;

use combat_common::{attack, cmd, creature, ended, idle, outcome, player, queued};
use scripts_common::{E, St, TestModule, act, call, d, tag};
use use_common::{
    GRENADE, MEDPAC, ZAP, effect_on_target, give, hp, hurt_player_on_load, item_used, load, module,
    module_slot, rejected, target,
};

/// The use module with a creature that survives any test.
fn tough() -> TestModule {
    with_hit_points(module(), 2_000)
}

fn with_hit_points(mut m: TestModule, hp: i16) -> TestModule {
    m.set("syn_c.utc", "MaxHitPoints", Value::Short(hp));
    m.set("syn_c.utc", "CurrentHitPoints", Value::Short(hp));
    m.set("syn_c.utc", "HitPoints", Value::Short(hp));
    m
}

/// Another hostile, a copy of the creature as it stands, at `at` metres.
fn add_hostile(m: &mut TestModule, name: &str, label: &str, at: (f32, f32)) {
    perception_common::add_creature(m, name, label, (at.0, at.1, 0.0), 1, None);
}

fn entity(world: &World, label: &str) -> EntityId {
    world
        .scripts()
        .and_then(|s| s.tags.get(&label.to_ascii_lowercase()))
        .and_then(|l| l.first().copied())
        .unwrap_or_else(|| panic!("no entity tagged {label}"))
}

fn zap_order() -> CoreCommand {
    CoreCommand::CastPower {
        actor: player(),
        power: ZAP,
        target: creature(),
        queue: QueueMode::Order,
    }
}

fn free(item: ItemId, on: EntityId) -> CoreCommand {
    CoreCommand::UseItem {
        actor: player(),
        item,
        target: on,
        queue: QueueMode::Free,
    }
}

fn steer(gait: Gait) -> CoreCommand {
    CoreCommand::Steer {
        actor: player(),
        heading: Facing(0),
        gait,
    }
}

fn clear_orders(action: Option<ActionId>) -> CoreCommand {
    CoreCommand::ClearOrders {
        actor: player(),
        action,
    }
}

/// Attacks the creature at tick 1 with a forced hit.
fn start_attack(world: &mut World) -> ActionId {
    world.force_combat_rolls(&[15, 4]);
    let (events, _) = world.step(&[cmd(1, attack(creature(), QueueMode::Replace))]);
    queued(&events, 1).unwrap_or_else(|| panic!("accepted: {events:?}"))
}

fn send(world: &mut World, id: u64, body: CoreCommand) -> (CommandOutcome, Vec<CoreEvent>) {
    let (events, _) = world.step(&[cmd(id, body)]);
    (outcome(&events, id).expect("a result"), events)
}

fn order(world: &mut World, id: u64, body: CoreCommand) -> ActionId {
    let (events, _) = world.step(&[cmd(id, body)]);
    queued(&events, id).unwrap_or_else(|| panic!("accepted: {events:?}"))
}

fn status(world: &World) -> MemberCombatView {
    let answers = world.query(&[Query::CombatStatus]);
    let [QueryResult::CombatStatus(members)] = answers.as_slice() else {
        panic!("{answers:?}");
    };
    members
        .iter()
        .find(|m| m.member == player())
        .expect("the player")
        .clone()
}

fn order_ids(world: &World) -> Vec<ActionId> {
    status(world).orders.iter().map(|o| o.action).collect()
}

fn dropped(events: &[CoreEvent]) -> Vec<(ActionId, OrderDropReason)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::OrderDropped { action, reason, .. } => Some((*action, *reason)),
            _ => None,
        })
        .collect()
}

fn casts_started(events: &[CoreEvent]) -> Vec<(u64, ActionId)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::CastStarted { tick, action, .. } => Some((tick.0, *action)),
            _ => None,
        })
        .collect()
}

/// The first attack of each round: `(start tick, action)`.
fn rounds(events: &[CoreEvent]) -> Vec<(u64, ActionId)> {
    let mut out: Vec<(u64, ActionId)> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::AttackResolved { tick, action, .. } => Some((tick.0, *action)),
            _ => None,
        })
        .collect();
    out.dedup();
    out
}

fn round_ends(events: &[CoreEvent]) -> Vec<u64> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::CombatRoundEnded { tick, .. } => Some(tick.0),
            _ => None,
        })
        .collect()
}

/// Events with the tick of command results blanked: only those differ
/// between `apply` then `step` and one `step`.
fn strip(events: &[CoreEvent]) -> Vec<CoreEvent> {
    events
        .iter()
        .filter(|e| !matches!(e, CoreEvent::ItemsChanged { .. }))
        .map(|e| match e {
            CoreEvent::CommandResult { id, outcome, .. } => CoreEvent::CommandResult {
                tick: Tick(0),
                id: *id,
                outcome: *outcome,
            },
            other => other.clone(),
        })
        .collect()
}

/// The holders `ItemsChanged` named in `events`, in entity order (ADR-0025
/// amendment 17). A paused `apply` reports its own item changes at once, so
/// the event's place differs from one step's; the holders do not.
fn changed_holders(
    events: &[CoreEvent],
) -> std::collections::BTreeSet<cotoroid_protocol::EntityId> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::ItemsChanged { holders, .. } => Some(holders.clone()),
            _ => None,
        })
        .flatten()
        .collect()
}

// ---- orders ---------------------------------------------------------------------------

#[test]
fn an_order_runs_at_the_next_round_start_and_the_attack_resumes() {
    let mut world = load(&tough());
    let first = start_attack(&mut world);
    idle(&mut world, 8);
    let zap = order(&mut world, 2, zap_order());
    assert_eq!(order_ids(&world), vec![zap], "waits on the list");
    let events = idle(&mut world, 2 * ROUND_TICKS + 100);
    assert_eq!(
        casts_started(&events),
        vec![(ROUND_TICKS + 1, zap)],
        "at the first tick after the round in progress"
    );
    assert!(order_ids(&world).is_empty());
    assert_eq!(ended(&events, first), None, "the attack was never ended");
    // The cast holds its caster 1,500 ms (90 ticks), so the
    // attack's next round starts right after it.
    assert_eq!(
        rounds(&events),
        vec![(ROUND_TICKS + 91, first), (2 * ROUND_TICKS + 91, first)],
        "the same attack fights the round after the cast"
    );
}

#[test]
fn the_status_names_the_attack_an_order_hands_back_to() {
    let mut world = load(&tough());
    let first = start_attack(&mut world);
    idle(&mut world, 8);
    let zap = order(&mut world, 2, zap_order());
    assert_eq!(status(&world).resumes, None, "the attack itself is running");
    idle(&mut world, ROUND_TICKS);
    let view = status(&world);
    assert_eq!(view.current.map(|a| a.action), Some(zap));
    assert_eq!(view.resumes.map(|a| a.action), Some(first));
}

#[test]
fn orders_run_one_at_a_time_in_the_order_given() {
    let mut world = load(&tough());
    start_attack(&mut world);
    let a = order(&mut world, 2, zap_order());
    let b = order(&mut world, 3, zap_order());
    let events = idle(&mut world, 2 * ROUND_TICKS + 10);
    // Each cast holds its caster 90 ticks.
    assert_eq!(
        casts_started(&events),
        vec![(ROUND_TICKS + 1, a), (ROUND_TICKS + 91, b)]
    );
}

#[test]
fn an_order_on_an_idle_character_runs_at_once() {
    let mut world = load(&tough());
    let (events, _) = world.step(&[cmd(1, zap_order())]);
    let zap = queued(&events, 1).expect("accepted");
    assert_eq!(casts_started(&events), vec![(1, zap)]);
}

#[test]
fn a_fifth_order_is_refused() {
    let mut world = load(&tough());
    start_attack(&mut world);
    for i in 0..MAX_ORDERS {
        order(&mut world, 10 + i as u64, zap_order());
    }
    assert_eq!(MAX_ORDERS, 4);
    assert_eq!(order_ids(&world).len(), 4);
    let (result, _) = send(&mut world, 20, zap_order());
    assert_eq!(rejected(result), RejectReason::OrdersFull);
    assert_eq!(order_ids(&world).len(), 4, "a refusal changes nothing");
}

#[test]
fn a_batch_of_five_orders_refuses_the_fifth() {
    let mut world = load(&tough());
    start_attack(&mut world);
    let batch: Vec<_> = (10..15).map(|id| cmd(id, zap_order())).collect();
    let (events, _) = world.step(&batch);
    assert!(queued(&events, 13).is_some());
    assert_eq!(
        outcome(&events, 14),
        Some(CommandOutcome::Rejected(RejectReason::OrdersFull))
    );
}

#[test]
fn a_clear_earlier_in_the_batch_makes_room_for_an_order() {
    let mut world = load(&tough());
    start_attack(&mut world);
    for i in 0..MAX_ORDERS {
        order(&mut world, 10 + i as u64, zap_order());
    }
    let (events, _) = world.step(&[cmd(20, clear_orders(None)), cmd(21, zap_order())]);
    assert!(queued(&events, 21).is_some(), "{events:?}");
    assert_eq!(order_ids(&world).len(), 1);
}

#[test]
fn a_feat_order_lasts_one_round_and_hands_back() {
    let mut world = load(&tough());
    world.grant_test_feats(player(), &[11]);
    let first = start_attack(&mut world);
    let feat = order(
        &mut world,
        2,
        CoreCommand::ModeAttack {
            actor: player(),
            target: creature(),
            mode: AttackMode::Flurry,
            queue: QueueMode::Order,
        },
    );
    let view = &status(&world).orders[0];
    assert_eq!(view.kind, CombatActionKind::Attack);
    assert_eq!(view.mode, Some(AttackMode::Flurry));
    let events = idle(&mut world, 2 * ROUND_TICKS);
    assert_eq!(
        ended(&events, feat),
        Some((2 * ROUND_TICKS, AttackEndReason::OrderDone, 1))
    );
    assert_eq!(ended(&events, first), None);
    assert_eq!(
        rounds(&events),
        vec![(ROUND_TICKS + 1, feat), (2 * ROUND_TICKS + 1, first)]
    );
}

#[test]
fn a_failed_order_reports_its_event_and_the_next_runs() {
    let mut world = load(&tough());
    let first = start_attack(&mut world);
    // Ten Force points: the third zap of three no longer has the five. It
    // was admitted with them, starts, and fails when its conjuration
    // completes; each cast holds 90 ticks.
    let a = order(&mut world, 2, zap_order());
    let b = order(&mut world, 3, zap_order());
    let c = order(&mut world, 4, zap_order());
    let events = idle(&mut world, 3 * ROUND_TICKS + 10);
    assert_eq!(
        casts_started(&events),
        vec![
            (ROUND_TICKS + 1, a),
            (ROUND_TICKS + 91, b),
            (ROUND_TICKS + 181, c)
        ]
    );
    assert!(
        events.iter().any(|e| matches!(e,
            CoreEvent::CastFailed {
                action,
                reason: CastFailure::NotEnoughForcePoints { .. },
                ..
            } if *action == c)),
        "{events:?}"
    );
    assert_eq!(ended(&events, first), None);
    assert!(
        rounds(&events).iter().any(|(_, action)| *action == first),
        "the attack resumes after the failure"
    );
}

#[test]
fn a_click_replaces_the_attack_and_keeps_the_orders() {
    let mut world = load(&tough());
    let first = start_attack(&mut world);
    let zap = order(&mut world, 2, zap_order());
    let (result, events) = send(&mut world, 3, attack(creature(), QueueMode::Replace));
    assert!(matches!(result, CommandOutcome::Accepted { .. }));
    assert!(dropped(&events).is_empty());
    assert_eq!(order_ids(&world), vec![zap]);
    let events = idle(&mut world, ROUND_TICKS);
    assert_eq!(
        ended(&events, first).map(|e| e.1),
        Some(AttackEndReason::Cancelled(CancelCause::Replaced))
    );
    assert_eq!(casts_started(&events).first().map(|c| c.1), Some(zap));
}

#[test]
fn a_click_keeps_an_order_already_fed_that_is_still_walking() {
    let mut m = tough();
    // Out of melee reach of the player's entry: the order walks.
    add_hostile(&mut m, "syn_far", "SYN_FAR", (1.5, 3.5));
    let mut world = load(&m);
    world.grant_test_feats(player(), &[11]);
    let far = entity(&world, "SYN_FAR");
    let walk = CoreCommand::ModeAttack {
        actor: player(),
        target: far,
        mode: AttackMode::Flurry,
        queue: QueueMode::Order,
    };
    let (events, _) = world.step(&[cmd(1, walk)]);
    let fed = queued(&events, 1).expect("accepted");
    assert_eq!(
        status(&world).current.map(|c| c.action),
        Some(fed),
        "fed at once on an idle character"
    );
    let (result, events) = send(&mut world, 2, attack(creature(), QueueMode::Replace));
    assert!(matches!(result, CommandOutcome::Accepted { .. }));
    assert!(dropped(&events).is_empty());
    assert_eq!(ended(&events, fed), None, "not cancelled");
    assert_eq!(
        status(&world).current.map(|c| c.action),
        Some(fed),
        "fed again ahead of the new attack"
    );
}

/// The module with a second hostile in reach, and that hostile.
fn two_hostiles(hit_points: i16) -> (World, EntityId) {
    let mut m = with_hit_points(module(), hit_points);
    add_hostile(&mut m, "syn_b", "SYN_B", (0.5, 2.0));
    let world = load(&m);
    let b = entity(&world, "SYN_B");
    (world, b)
}

#[test]
fn a_queued_attack_fights_until_its_target_is_dead() {
    let (mut world, b) = two_hostiles(2_000);
    let id = order(&mut world, 1, attack(b, QueueMode::Order));
    assert!(
        status(&world)
            .current
            .is_some_and(|c| c.action == id && c.order),
        "fed at once on an idle character, and shown as an order"
    );
    let events = idle(&mut world, 3 * ROUND_TICKS);
    assert_eq!(ended(&events, id), None, "no hand back after one round");
    assert_eq!(rounds(&events).len(), 3, "one round after another");
}

#[test]
fn a_queued_attack_waits_for_the_attack_in_progress() {
    let (mut world, b) = two_hostiles(2_000);
    let first = start_attack(&mut world);
    let second = order(&mut world, 2, attack(b, QueueMode::Order));
    let view = status(&world);
    assert!(view.orders[0].order, "listed as an order");
    assert!(view.current.is_some_and(|c| c.action == first && !c.order));
    let events = idle(&mut world, 3 * ROUND_TICKS);
    assert!(rounds(&events).iter().all(|(_, action)| *action == first));
    assert_eq!(order_ids(&world), vec![second], "still waiting its turn");
}

#[test]
fn a_queued_attack_starts_when_the_target_before_it_dies() {
    let (mut world, b) = two_hostiles(1);
    let first = start_attack(&mut world);
    let second = order(&mut world, 2, attack(b, QueueMode::Order));
    let events = idle(&mut world, ROUND_TICKS + 10);
    assert_eq!(
        ended(&events, first).map(|(_, reason, _)| reason),
        Some(AttackEndReason::TargetDead)
    );
    assert_eq!(
        rounds(&events).first(),
        Some(&(ROUND_TICKS + 1, second)),
        "at the next round the rate of attacks allows"
    );
    assert!(status(&world).orders.is_empty());
}

#[test]
fn an_order_behind_a_queued_attack_waits_for_it() {
    let (mut world, b) = two_hostiles(2_000);
    let first = start_attack(&mut world);
    let plain = order(&mut world, 2, attack(b, QueueMode::Order));
    let zap = order(&mut world, 3, zap_order());
    let events = idle(&mut world, 3 * ROUND_TICKS);
    assert_eq!(casts_started(&events), vec![], "the list keeps its order");
    assert_eq!(order_ids(&world), vec![plain, zap]);
    assert_eq!(status(&world).current.map(|c| c.action), Some(first));
}

#[test]
fn an_order_ahead_of_a_queued_attack_still_goes_at_the_next_round() {
    let (mut world, b) = two_hostiles(2_000);
    let first = start_attack(&mut world);
    let zap = order(&mut world, 2, zap_order());
    let plain = order(&mut world, 3, attack(b, QueueMode::Order));
    let events = idle(&mut world, 3 * ROUND_TICKS);
    assert_eq!(casts_started(&events), vec![(ROUND_TICKS + 1, zap)]);
    assert_eq!(
        order_ids(&world),
        vec![plain],
        "after the attack it goes back to"
    );
    assert_eq!(status(&world).current.map(|c| c.action), Some(first));
}

#[test]
fn a_click_comes_before_a_queued_attack_still_walking() {
    let mut m = tough();
    add_hostile(&mut m, "syn_far", "SYN_FAR", (1.5, 3.5));
    let mut world = load(&m);
    let far = entity(&world, "SYN_FAR");
    let queued_attack = order(&mut world, 1, attack(far, QueueMode::Order));
    let clicked = order(&mut world, 2, attack(creature(), QueueMode::Replace));
    assert_eq!(status(&world).current.map(|c| c.action), Some(clicked));
    assert_eq!(
        order_ids(&world),
        vec![queued_attack],
        "it waits its turn again"
    );
}

#[test]
fn a_steer_clears_the_orders_and_reports_each() {
    let mut world = load(&tough());
    start_attack(&mut world);
    let a = order(&mut world, 2, zap_order());
    let b = order(&mut world, 3, zap_order());
    let (_, events) = send(&mut world, 4, steer(Gait::Run));
    assert_eq!(
        dropped(&events),
        vec![(a, OrderDropReason::Steer), (b, OrderDropReason::Steer)]
    );
    assert!(order_ids(&world).is_empty());
}

#[test]
fn a_stop_steer_keeps_the_orders() {
    let mut world = load(&tough());
    start_attack(&mut world);
    let a = order(&mut world, 2, zap_order());
    let (_, events) = send(&mut world, 3, steer(Gait::Stop));
    assert!(dropped(&events).is_empty());
    assert_eq!(order_ids(&world), vec![a]);
}

#[test]
fn another_replace_clears_the_orders() {
    let mut world = load(&tough());
    start_attack(&mut world);
    let a = order(&mut world, 2, zap_order());
    let (_, events) = send(
        &mut world,
        3,
        CoreCommand::CastPower {
            actor: player(),
            power: ZAP,
            target: creature(),
            queue: QueueMode::Replace,
        },
    );
    assert_eq!(dropped(&events), vec![(a, OrderDropReason::Replaced)]);
}

#[test]
fn clear_orders_removes_one_or_all() {
    let mut world = load(&tough());
    start_attack(&mut world);
    let a = order(&mut world, 2, zap_order());
    let b = order(&mut world, 3, zap_order());
    let c = order(&mut world, 4, zap_order());
    let (_, events) = send(&mut world, 5, clear_orders(Some(b)));
    assert_eq!(dropped(&events), vec![(b, OrderDropReason::ClearOrders)]);
    assert_eq!(order_ids(&world), vec![a, c]);
    // An order no longer on the list is no error.
    let (result, events) = send(&mut world, 6, clear_orders(Some(b)));
    assert!(matches!(result, CommandOutcome::Accepted { .. }));
    assert!(dropped(&events).is_empty());
    let (_, events) = send(&mut world, 7, clear_orders(None));
    assert_eq!(
        dropped(&events),
        vec![
            (a, OrderDropReason::ClearOrders),
            (c, OrderDropReason::ClearOrders)
        ]
    );
    assert!(order_ids(&world).is_empty());
}

#[test]
fn clear_orders_works_while_paused() {
    let mut world = load(&tough());
    start_attack(&mut world);
    let a = order(&mut world, 2, zap_order());
    let b = order(&mut world, 3, zap_order());
    let tick = world.snapshot().tick;
    let (events, snap) = world.apply(&[cmd(4, clear_orders(Some(a)))]);
    assert_eq!(snap.tick, tick, "no time passes");
    assert_eq!(dropped(&events), vec![(a, OrderDropReason::ClearOrders)]);
    assert_eq!(order_ids(&world), vec![b]);
    let (events, _) = world.apply(&[cmd(5, clear_orders(None))]);
    assert_eq!(dropped(&events), vec![(b, OrderDropReason::ClearOrders)]);
}

#[test]
fn a_script_clear_all_actions_leaves_the_orders_alone() {
    let mut m = tough();
    m.script(
        "syn_load",
        vec![d(
            "DelayCommand",
            vec![
                E::F(0.5),
                act(vec![d(
                    "AssignCommand",
                    vec![
                        call("GetFirstPC", vec![]),
                        act(vec![d("ClearAllActions", vec![])]),
                    ],
                )]),
            ],
        )],
    );
    m.on_module_load("syn_load");
    let mut world = load(&m);
    let first = start_attack(&mut world);
    let zap = order(&mut world, 2, zap_order());
    let events = idle(&mut world, ROUND_TICKS + 10);
    assert_eq!(
        ended(&events, first).map(|e| e.1),
        Some(AttackEndReason::Cancelled(CancelCause::ClearAllActions))
    );
    assert!(dropped(&events).is_empty());
    assert_eq!(
        casts_started(&events).first().map(|c| (c.0, c.1)),
        Some((1 + ROUND_TICKS, zap)),
        "the order runs when the cut round would have ended (ADR-0022 am. 33)"
    );
}

/// ADR-0022 amendment 35: a cast that has begun
/// paces what follows its clearing, as an attack round does.
#[test]
fn a_cleared_cast_still_paces_the_next_action() {
    let mut m = tough();
    m.script(
        "syn_load",
        vec![d(
            "DelayCommand",
            vec![
                E::F(0.5),
                act(vec![d(
                    "AssignCommand",
                    vec![
                        call("GetFirstPC", vec![]),
                        act(vec![d("ClearAllActions", vec![])]),
                    ],
                )]),
            ],
        )],
    );
    m.on_module_load("syn_load");
    let mut world = load(&m);
    world.force_combat_rolls(&[15, 4]);
    let (mut events, _) = world.step(&[cmd(1, zap_order())]);
    let first = casts_started(&events);
    events.extend(idle(&mut world, 35));
    let start = first
        .first()
        .or(casts_started(&events).first())
        .map(|c| c.0);
    let start = start.expect("the cast began");
    assert_eq!(world.combat_stats().rounds_cut, 1, "the script cleared it");
    let (more, _) = world.step(&[cmd(2, attack(creature(), QueueMode::Replace))]);
    events = more;
    events.extend(idle(&mut world, 2 * ROUND_TICKS));
    let next = rounds(&events).first().expect("the attack").0;
    assert!(
        next >= start + 90,
        "round at {next}, the cast of 90 ticks began at {start}"
    );
}

#[test]
fn a_dead_character_loses_its_orders() {
    let mut m = tough();
    m.script(
        "syn_load",
        vec![d(
            "DelayCommand",
            vec![
                E::F(0.5),
                act(vec![d(
                    "ApplyEffectToObject",
                    vec![
                        E::I(0),
                        call("EffectDamage", vec![E::I(1_000)]),
                        call("GetFirstPC", vec![]),
                        E::F(0.0),
                    ],
                )]),
            ],
        )],
    );
    m.on_module_load("syn_load");
    let mut world = load(&m);
    start_attack(&mut world);
    let zap = order(&mut world, 2, zap_order());
    let events = idle(&mut world, 60);
    assert_eq!(dropped(&events), vec![(zap, OrderDropReason::ActorDead)]);
}

#[test]
fn a_leader_switch_keeps_the_orders_on_the_character() {
    let mut m = tough();
    add_hostile(&mut m, "syn_mate", "SYN_MATE", (0.5, 2.0));
    let mut world = load(&m);
    let mate = entity(&world, "SYN_MATE");
    world.party_add_member(2, mate).expect("joins");
    start_attack(&mut world);
    let zap = order(&mut world, 2, zap_order());
    let (result, events) = send(&mut world, 3, CoreCommand::SetLeader { actor: mate });
    assert!(
        matches!(result, CommandOutcome::Accepted { .. }),
        "{result:?}"
    );
    assert!(dropped(&events).is_empty());
    assert_eq!(order_ids(&world), vec![zap]);
    let (result, _) = send(&mut world, 4, CoreCommand::SetLeader { actor: player() });
    assert!(
        matches!(result, CommandOutcome::Accepted { .. }),
        "{result:?}"
    );
    assert_eq!(order_ids(&world), vec![zap]);
}

/// (ADR-0022 amendment 31) The player's orders stay the player's after the lead
/// moves to another member: the generic AI's guard `if (!GetUserActionsPending())
/// ClearAllActions();`, run as the old leader, leaves them queued.
#[test]
fn a_former_leaders_orders_survive_the_ai_guard_after_a_leader_switch() {
    let mut m = tough();
    add_hostile(&mut m, "syn_mate", "SYN_MATE", (0.5, 2.0));
    let pending = E::EqI(
        Box::new(call("GetUserActionsPending", vec![])),
        Box::new(E::I(1)),
    );
    m.script(
        "syn_load",
        vec![d(
            "DelayCommand",
            vec![
                E::F(1.0),
                act(vec![d(
                    "AssignCommand",
                    vec![
                        call("GetFirstPC", vec![]),
                        act(vec![St::If(
                            pending,
                            vec![d(
                                "SetLocalNumber",
                                vec![call("GetModule", vec![]), E::I(0), E::I(1)],
                            )],
                            vec![d("ClearAllActions", vec![])],
                        )]),
                    ],
                )]),
            ],
        )],
    );
    m.on_module_load("syn_load");
    let mut world = load(&m);
    let mate = entity(&world, "SYN_MATE");
    world.party_add_member(2, mate).expect("joins");
    start_attack(&mut world);
    let zap = order(&mut world, 2, zap_order());
    let (result, _) = send(&mut world, 3, CoreCommand::SetLeader { actor: mate });
    assert!(
        matches!(result, CommandOutcome::Accepted { .. }),
        "{result:?}"
    );
    let events = idle(&mut world, 70);
    let seen = world
        .scripts()
        .map(|s| s.module.locals.numbers.get(&0).copied());
    assert_eq!(
        seen,
        Some(Some(1)),
        "the guard ran and found the orders pending"
    );
    assert!(dropped(&events).is_empty(), "{:?}", dropped(&events));
    assert_eq!(order_ids(&world), vec![zap]);
    let queue = &world.scripts().expect("scripts").objects[&player()].actions;
    assert!(
        !queue.is_empty() && queue.iter().all(|q| q.user),
        "{queue:?}"
    );
}

// ---- free items -----------------------------------------------------------------------

#[test]
fn a_free_medpac_mid_round_heals_at_once_with_queue_round_and_hit_unchanged() {
    let mut m = tough();
    hurt_player_on_load(&mut m, 10);
    let mut world = load(&m);
    let item = give(&mut world, MEDPAC, 3, 0);
    let first = start_attack(&mut world);
    let zap = order(&mut world, 2, zap_order());
    idle(&mut world, 8);
    let before_hp = hp(&world, player());
    let actions = world.scripts().expect("scripts").objects[&player()]
        .actions
        .clone();
    let view = status(&world);
    assert!(view.round.is_some());

    let (result, events) = send(&mut world, 3, free(item, player()));
    let tick = world.snapshot().tick.0;
    assert!(matches!(
        result,
        CommandOutcome::Accepted { action: Some(_) }
    ));
    assert_eq!(
        hp(&world, player()),
        before_hp + 7,
        "healed in the same tick"
    );
    assert_eq!(item_used(&events), vec![(tick, MEDPAC, 0, 2, false)]);
    assert!(
        events
            .iter()
            .any(|e| matches!(e, CoreEvent::CastCompleted { spell, .. } if *spell == MEDPAC))
    );
    assert!(casts_started(&events).is_empty(), "no CastStarted");
    assert_eq!(module_slot(&world, 0), 1, "the activation hook ran");

    assert_eq!(
        world.scripts().expect("scripts").objects[&player()].actions,
        actions,
        "the queue and the round, its pending hit too, are as they were"
    );
    let after = status(&world);
    assert_eq!(after.current, view.current);
    assert_eq!(after.round, view.round);
    assert_eq!(order_ids(&world), vec![zap]);
    let events = idle(&mut world, ROUND_TICKS);
    assert_eq!(ended(&events, first), None);
    assert!(
        events
            .iter()
            .any(|e| matches!(e, CoreEvent::Damaged { target, .. } if *target == creature())),
        "the hit still lands"
    );
    assert_eq!(round_ends(&events).first(), Some(&ROUND_TICKS));
    assert_eq!(
        casts_started(&events).first().map(|c| c.0),
        Some(ROUND_TICKS + 1)
    );
}

#[test]
fn a_free_medpac_works_while_paused() {
    let mut m = tough();
    hurt_player_on_load(&mut m, 10);
    let mut world = load(&m);
    let item = give(&mut world, MEDPAC, 3, 0);
    start_attack(&mut world);
    idle(&mut world, 8);
    let before = hp(&world, player());
    let tick = world.snapshot().tick;
    let (events, snap) = world.apply(&[cmd(3, free(item, player()))]);
    assert_eq!(snap.tick, tick, "no time passes");
    assert_eq!(hp(&world, player()), before + 7);
    assert_eq!(item_used(&events).len(), 1);
    // The hook is due in the tick about to run.
    idle(&mut world, 1);
    assert_eq!(module_slot(&world, 0), 1);
}

#[test]
fn a_second_free_item_in_a_round_is_refused_and_allowed_in_the_next() {
    let mut world = load(&tough());
    let item = give(&mut world, MEDPAC, 5, 0);
    let other = give(&mut world, MEDPAC, 5, 0);
    start_attack(&mut world);
    idle(&mut world, 8);
    let (result, _) = send(&mut world, 2, free(item, player()));
    assert!(matches!(result, CommandOutcome::Accepted { .. }));
    let used_at = world.snapshot().tick.0;
    assert_eq!(
        status(&world).next_free_item,
        Some(Tick(used_at + ROUND_TICKS))
    );
    let (result, events) = send(&mut world, 3, free(other, player()));
    assert_eq!(
        rejected(result),
        RejectReason::CannotUse(UseRefusal::ItemThisRound)
    );
    assert!(item_used(&events).is_empty());
    // The last tick of the wait: tick `used_at + 180 - 1` is the next step.
    let now = world.snapshot().tick.0;
    idle(&mut world, used_at + ROUND_TICKS - 2 - now);
    let (result, _) = send(&mut world, 4, free(other, player()));
    assert_eq!(
        rejected(result),
        RejectReason::CannotUse(UseRefusal::ItemThisRound)
    );
    let (result, events) = send(&mut world, 5, free(other, player()));
    assert!(matches!(result, CommandOutcome::Accepted { .. }));
    assert_eq!(item_used(&events).len(), 1);
}

#[test]
fn a_second_free_item_in_one_batch_is_refused_in_combat() {
    let mut world = load(&tough());
    let item = give(&mut world, MEDPAC, 5, 0);
    start_attack(&mut world);
    let (events, _) = world.step(&[cmd(2, free(item, player())), cmd(3, free(item, player()))]);
    assert!(queued(&events, 2).is_some());
    assert_eq!(
        outcome(&events, 3),
        Some(CommandOutcome::Rejected(RejectReason::CannotUse(
            UseRefusal::ItemThisRound
        )))
    );
    assert_eq!(item_used(&events).len(), 1);
}

#[test]
fn out_of_combat_free_items_have_no_limit_also_while_paused() {
    let mut world = load(&tough());
    let item = give(&mut world, MEDPAC, 5, 0);
    for id in 1..=3 {
        let (events, _) = world.apply(&[cmd(id, free(item, player()))]);
        assert_eq!(item_used(&events).len(), 1, "{events:?}");
    }
    let (result, _) = send(&mut world, 4, free(item, player()));
    assert!(matches!(result, CommandOutcome::Accepted { .. }));
    assert_eq!(world.item(item).expect("item").stack_size, 1);
    assert_eq!(status(&world).next_free_item, None);
    // What was used before the fight does not count in it.
    let second = give(&mut world, MEDPAC, 2, 0);
    world.force_combat_rolls(&[15, 4]);
    world.step(&[cmd(5, attack(creature(), QueueMode::Replace))]);
    let (result, _) = send(&mut world, 6, free(second, player()));
    assert!(matches!(result, CommandOutcome::Accepted { .. }));
}

#[test]
fn a_hostile_item_or_a_target_outside_the_party_is_not_free() {
    let mut world = load(&tough());
    let grenade = give(&mut world, GRENADE, 2, 0);
    let medpac = give(&mut world, MEDPAC, 2, 0);
    let refused = RejectReason::CannotUse(UseRefusal::NotFree);
    let (result, _) = send(&mut world, 1, free(grenade, creature()));
    assert_eq!(rejected(result), refused);
    let (result, _) = send(&mut world, 2, free(grenade, player()));
    assert_eq!(rejected(result), refused);
    let (result, _) = send(&mut world, 3, free(medpac, creature()));
    assert_eq!(rejected(result), refused);
    assert_eq!(world.item(grenade).expect("item").stack_size, 2);
    assert_eq!(world.item(medpac).expect("item").stack_size, 2);
}

#[test]
fn free_and_order_are_refused_where_they_are_not_admissible() {
    let mut world = load(&tough());
    let medpac = give(&mut world, MEDPAC, 2, 0);
    let unsupported = RejectReason::UnsupportedCommand;
    let bodies = [
        attack(creature(), QueueMode::Free),
        CoreCommand::CastPower {
            actor: player(),
            power: ZAP,
            target: creature(),
            queue: QueueMode::Free,
        },
        CoreCommand::UseItemAt {
            actor: player(),
            item: medpac,
            point: Position::new(500, 500, 0),
            queue: QueueMode::Free,
        },
        CoreCommand::Interact {
            actor: player(),
            target: interact_common::door(),
            queue: QueueMode::Order,
        },
        CoreCommand::Bash {
            actor: player(),
            target: interact_common::plc(),
            queue: QueueMode::Order,
        },
    ];
    for (i, body) in bodies.into_iter().enumerate() {
        let (events, _) = world.step(&[cmd(i as u64 + 1, body.clone())]);
        let result = outcome(&events, i as u64 + 1).expect("a result");
        // A check of the command itself may come first; none is accepted.
        assert!(
            matches!(result, CommandOutcome::Rejected(_)),
            "{body:?}: {result:?}"
        );
        if !matches!(body, CoreCommand::Bash { .. }) {
            assert_eq!(rejected(result), unsupported, "{body:?}");
        }
    }
}

/// ADR-0013's property for free items, with an effect whose expiry is
/// stamped: `apply(a); step([])` leaves what `step(a)` leaves, and every
/// tick after it agrees.
#[test]
fn apply_then_step_equals_one_step_for_free_items() {
    let mut m = tough();
    hurt_player_on_load(&mut m, 10);
    m.script(
        "syn_heal",
        vec![
            effect_on_target(call("EffectHeal", vec![E::I(7)])),
            d(
                "ApplyEffectToObject",
                vec![
                    E::I(1),
                    call("EffectAttackIncrease", vec![E::I(1)]),
                    target(),
                    E::F(2.0),
                ],
            ),
        ],
    );
    for seed in [0, 1, 7] {
        let mut paused = use_common::load_with(&m, &use_common::spec(10, 10), seed);
        let item = give(&mut paused, MEDPAC, 3, 0);
        start_attack(&mut paused);
        idle(&mut paused, 8);
        let mut stepped = paused.clone();
        let a = [
            cmd(5, free(item, player())),
            cmd(6, zap_order()),
            cmd(7, zap_order()),
        ];
        let (ea, _) = paused.apply(&a);
        let (eb, sb) = paused.step(&[]);
        let (es, ss) = stepped.step(&a);
        assert_eq!(sb, ss, "seed {seed}");
        let mut joined = ea;
        joined.extend(eb);
        assert_eq!(strip(&joined), strip(&es), "seed {seed}");
        assert_eq!(
            changed_holders(&joined),
            changed_holders(&es),
            "seed {seed}"
        );
        assert!(
            !changed_holders(&es).is_empty(),
            "the medpac's stack changed"
        );
        assert_eq!(status(&paused), status(&stepped));
        assert!(status(&paused).next_free_item.is_some());
        assert_eq!(
            paused
                .effects_of(player())
                .iter()
                .map(|e| e.expires)
                .collect::<Vec<_>>(),
            stepped
                .effects_of(player())
                .iter()
                .map(|e| e.expires)
                .collect::<Vec<_>>(),
            "seed {seed}: the same expiry"
        );
        assert!(
            paused
                .effects_of(player())
                .iter()
                .any(|e| e.expires.is_some())
        );
        for _ in 0..500 {
            assert_eq!(paused.step(&[]), stepped.step(&[]), "seed {seed}");
        }
    }
}

// ---- swing release --------------------------------------------------------------------

#[test]
fn a_replace_mid_round_moves_at_the_clip_end_not_the_round_end() {
    let mut m = tough();
    add_hostile(&mut m, "syn_far", "SYN_FAR", (1.5, 3.5));
    let mut world = load(&m);
    let far = entity(&world, "SYN_FAR");
    let first = start_attack(&mut world);
    idle(&mut world, 9);
    let before = world.placement(player()).expect("player").0;
    let (events, _) = world.step(&[cmd(2, attack(far, QueueMode::Replace))]);
    let second = queued(&events, 2).expect("accepted");
    // The clip is 90 ticks from tick 1.
    let mut all = Vec::new();
    while world.snapshot().tick.0 < 91 {
        all.extend(world.step(&[]).0);
        assert_eq!(world.placement(player()).expect("player").0, before);
    }
    assert_eq!(
        ended(&all, first),
        Some((91, AttackEndReason::Cancelled(CancelCause::Replaced), 1))
    );
    assert_eq!(round_ends(&all), vec![91], "the round ends at the release");
    all.extend(idle(&mut world, 5));
    assert_ne!(
        world.placement(player()).expect("player").0,
        before,
        "walking is not gated"
    );
    all.extend(idle(&mut world, ROUND_TICKS));
    assert_eq!(
        rounds(&all),
        vec![(ROUND_TICKS + 1, second)],
        "the next round waits for the old end"
    );
    assert!(world.combat_stats().round_gate_waits > 0);
    assert_eq!(world.combat_stats().swing_releases, 1);
}

#[test]
fn a_steer_mid_round_says_when_the_clip_ends() {
    let mut world = load(&tough());
    start_attack(&mut world);
    idle(&mut world, 9);
    let (events, _) = world.step(&[cmd(2, steer(Gait::Run))]);
    assert!(events.iter().any(|e| matches!(e,
        CoreEvent::SteerSuppressed { until, .. } if *until == Tick(91))));
}

#[test]
fn a_kill_frees_the_actor_at_the_last_hit() {
    let mut world = load(&with_hit_points(module(), 1));
    let first = start_attack(&mut world);
    let events = idle(&mut world, 100);
    let hit_tick = 1 + combat_common::HIT_TICKS;
    assert_eq!(
        ended(&events, first),
        Some((hit_tick, AttackEndReason::TargetDead, 1))
    );
    assert_eq!(round_ends(&events), vec![hit_tick]);
    assert_eq!(status(&world).current, None, "free to take the next order");
}

#[test]
fn the_next_round_waits_for_the_old_end_so_a_chain_of_kills_gives_no_extra_attacks() {
    let mut m = with_hit_points(module(), 1);
    add_hostile(&mut m, "syn_b", "SYN_B", (0.5, 2.0));
    add_hostile(&mut m, "syn_d", "SYN_D", (1.5, 2.0));
    let mut world = load(&m);
    let (b, third) = (entity(&world, "SYN_B"), entity(&world, "SYN_D"));
    let mut events = Vec::new();
    let first = start_attack(&mut world);
    events.extend(idle(&mut world, 60));
    assert!(ended(&events, first).is_some(), "the first is dead");
    world.force_combat_rolls(&[15, 4]);
    let (e, _) = world.step(&[cmd(2, attack(b, QueueMode::Replace))]);
    let second = queued(&e, 2).expect("accepted");
    events.extend(e);
    let start_two = ROUND_TICKS + 1;
    while world.snapshot().tick.0 < start_two + 60 {
        events.extend(world.step(&[]).0);
    }
    assert!(ended(&events, second).is_some(), "the second is dead");
    world.force_combat_rolls(&[15, 4]);
    let (e, _) = world.step(&[cmd(3, attack(third, QueueMode::Replace))]);
    let last = queued(&e, 3).expect("accepted");
    events.extend(e);
    events.extend(idle(&mut world, 200));
    assert_eq!(
        rounds(&events),
        vec![(start_two, second), (2 * ROUND_TICKS + 1, last)],
        "one round per 180 ticks, as without the release"
    );
}

#[test]
fn a_cast_after_a_release_waits_for_the_old_end_of_the_round() {
    let mut m = with_hit_points(module(), 1);
    add_hostile(&mut m, "syn_b", "SYN_B", (0.5, 2.0));
    let mut world = load(&m);
    let b = entity(&world, "SYN_B");
    let first = start_attack(&mut world);
    let mut events = idle(&mut world, 60);
    assert!(ended(&events, first).is_some(), "the first is dead");
    let zap = order(
        &mut world,
        2,
        CoreCommand::CastPower {
            actor: player(),
            power: ZAP,
            target: b,
            queue: QueueMode::Order,
        },
    );
    events.extend(idle(&mut world, ROUND_TICKS));
    assert_eq!(
        casts_started(&events),
        vec![(ROUND_TICKS + 1, zap)],
        "at the first tick the old round would have allowed"
    );
}

#[test]
fn a_script_attack_keeps_its_whole_round() {
    let mut m = with_hit_points(module(), 1);
    m.script(
        "syn_load",
        vec![d(
            "AssignCommand",
            vec![
                call("GetFirstPC", vec![]),
                act(vec![d("ActionAttack", vec![tag("SYN_CREATURE"), E::I(0)])]),
            ],
        )],
    );
    m.on_module_load("syn_load");
    let mut world = load(&m);
    world.force_combat_rolls(&[15, 4]);
    let events = idle(&mut world, ROUND_TICKS + 20);
    let start = rounds(&events)[0].0;
    let end = start + ROUND_TICKS - 1;
    assert_eq!(round_ends(&events), vec![end]);
    assert!(events.iter().any(|e| matches!(e,
        CoreEvent::AttackEnded { tick, reason: AttackEndReason::TargetDead, .. }
            if tick.0 == end)));
    assert_eq!(world.combat_stats().swing_releases, 0);
}

// ---- enemy sighted --------------------------------------------------------------------

fn sightings(events: &[CoreEvent]) -> Vec<(EntityId, EntityId, bool)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::EnemySighted {
                hostile,
                observer,
                encounter_start,
                ..
            } => Some((*hostile, *observer, *encounter_start)),
            _ => None,
        })
        .collect()
}

#[test]
fn enemy_sighted_fires_once_per_hostile_and_marks_the_start_of_an_encounter() {
    use perception_common as pc;
    let mut m = pc::module();
    pc::add_creature(&mut m, "syn_c2", "SYN_C2", (1.5, 3.5, 0.0), 2, None);
    pc::add_creature(&mut m, "syn_c3", "SYN_C3", (1.0, 3.5, 0.0), 2, None);
    let flip = |label: &str, faction: i32| {
        d(
            "ChangeToStandardFaction",
            vec![pc::obj(label), E::I(faction)],
        )
    };
    let at = |seconds: f32, change: Vec<scripts_common::St>| {
        d("DelayCommand", vec![E::F(seconds), act(change)])
    };
    m.script(
        "t_flips",
        vec![
            at(2.0, vec![flip("SYN_C2", 1)]),
            at(4.0, vec![flip("SYN_C3", 1)]),
            at(6.0, vec![flip("SYN_C2", 2), flip("SYN_C3", 2)]),
            at(8.0, vec![flip("SYN_C2", 1)]),
        ],
    );
    m.on_module_load("t_flips");
    let mut loaded = pc::load(&m);
    let (c2, c3) = (
        pc::by_tag(&loaded.world, "SYN_C2"),
        pc::by_tag(&loaded.world, "SYN_C3"),
    );
    let pl = combat_common::player();
    let events = pc::run(&mut loaded.world, 7 * 60);
    assert_eq!(
        sightings(&events),
        vec![(c2, pl, true), (c3, pl, false)],
        "once each; only the first starts an encounter"
    );
    let events = pc::run(&mut loaded.world, 3 * 60);
    assert_eq!(
        sightings(&events),
        vec![(c2, pl, true)],
        "a new encounter after the party has seen none"
    );
}

// ---- saved state ----------------------------------------------------------------------

#[test]
fn orders_the_round_gate_and_the_free_item_wait_survive_a_save() {
    let mut m = tough();
    add_hostile(&mut m, "syn_far", "SYN_FAR", (1.5, 3.5));
    let mut world = load(&m);
    let far = entity(&world, "SYN_FAR");
    let item = give(&mut world, MEDPAC, 3, 0);
    start_attack(&mut world);
    world.step(&[cmd(2, free(item, player()))]);
    let a = order(&mut world, 3, zap_order());
    let b = order(&mut world, 4, zap_order());
    world.step(&[cmd(5, attack(far, QueueMode::Replace))]);
    while world.snapshot().tick.0 < 95 {
        world.step(&[]);
    }
    // At the save: `a` running, `b` waiting, the old round's end still ahead.
    let view = status(&world);
    assert_eq!(view.current.map(|c| c.action), Some(a));
    assert_eq!(order_ids(&world), vec![b]);
    assert!(view.next_free_item.is_some());
    assert_eq!(world.combat_stats().swing_releases, 1);

    let info = SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    };
    let bytes = save_world(&world, &info)
        .expect("saves")
        .to_bytes()
        .expect("bytes");
    let save = NativeSave::parse(&bytes).expect("parses");
    let mut manager = m.manager();
    let mut restored = restore_world(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: "synthetic",
            talk: None,
            module_source: None,
        },
    )
    .expect("restores")
    .world;
    assert_eq!(status(&restored), view);
    for _ in 0..600 {
        let (ea, sa) = world.step(&[]);
        let (eb, sb) = restored.step(&[]);
        assert_eq!(
            determinism_hash(&ea, &sa).expect("hash"),
            determinism_hash(&eb, &sb).expect("hash")
        );
    }
}

// ---- changing a pick that has not started (ADR-0047 amendment 2) ---------------------------

fn flurry(target: EntityId, queue: QueueMode) -> CoreCommand {
    CoreCommand::ModeAttack {
        actor: player(),
        target,
        mode: AttackMode::Flurry,
        queue,
    }
}

#[test]
fn while_paused_each_plain_pick_replaces_the_one_before() {
    let (mut world, b) = two_hostiles(2_000);
    world.grant_test_feats(player(), &[11]);
    let tick = world.snapshot().tick;
    let (events, _) = world.apply(&[cmd(1, flurry(creature(), QueueMode::Replace))]);
    let first = queued(&events, 1).expect("accepted while paused");
    let (events, _) = world.apply(&[cmd(2, flurry(b, QueueMode::Replace))]);
    let second = queued(&events, 2).expect("accepted while paused");
    let now = status(&world);
    assert_eq!(
        ended(&events, first).map(|e| e.2),
        Some(0),
        "it never fought"
    );
    let current = now.current.expect("the new pick");
    assert_eq!(
        (current.action, current.target, current.mode),
        (second, Some(b), Some(AttackMode::Flurry))
    );
    assert!(now.orders.is_empty(), "nothing stacks");
    // A click on another target replaces the feat too.
    let (events, snap) = world.apply(&[cmd(3, attack(creature(), QueueMode::Replace))]);
    let third = queued(&events, 3).expect("accepted while paused");
    assert_eq!(snap.tick, tick, "no time passed");
    let current = status(&world).current.expect("the click");
    assert_eq!(
        (current.action, current.target, current.mode),
        (third, Some(creature()), None)
    );
    let events = idle(&mut world, 2);
    assert_eq!(rounds(&events).first().map(|r| r.1), Some(third));
}

#[test]
fn a_pick_during_a_swing_waits_for_it_and_the_plan_shows_it() {
    let mut world = load(&tough());
    world.grant_test_feats(player(), &[11]);
    let swing = start_attack(&mut world);
    idle(&mut world, 10);
    let round = status(&world).round.expect("committed");
    let (_, events) = send(&mut world, 2, flurry(creature(), QueueMode::Replace));
    assert_eq!(ended(&events, swing), None, "the swing stays");
    let now = status(&world);
    assert_eq!(now.current.as_ref().map(|c| c.action), Some(swing));
    assert_eq!(now.round.map(|r| r.start), Some(round.start));
    assert_eq!(
        now.resumes.as_ref().and_then(|r| r.mode),
        Some(AttackMode::Flurry),
        "the plan shows what comes next"
    );
    // Changed again before its swing has begun.
    let (_, events) = send(&mut world, 3, attack(creature(), QueueMode::Replace));
    let plain = queued(&events, 3).expect("accepted");
    let now = status(&world);
    assert_eq!(now.current.map(|c| c.action), Some(swing));
    let next = now.resumes.expect("the plan shows the change");
    assert_eq!((next.action, next.mode), (plain, None));
    let events = idle(&mut world, 2 * ROUND_TICKS);
    assert_eq!(
        ended(&events, swing).map(|e| e.1),
        Some(AttackEndReason::Cancelled(CancelCause::Replaced))
    );
    assert_eq!(rounds(&events).first().map(|r| r.1), Some(plain));
}

#[test]
fn a_plain_pick_keeps_a_feat_queued_with_shift() {
    let mut world = load(&tough());
    world.grant_test_feats(player(), &[11]);
    start_attack(&mut world);
    let queued_feat = order(&mut world, 2, flurry(creature(), QueueMode::Order));
    let (_, events) = send(&mut world, 3, flurry(creature(), QueueMode::Replace));
    assert!(dropped(&events).is_empty());
    assert_eq!(order_ids(&world), vec![queued_feat]);
}

// ---- after the feat (ADR-0047 amendment 2) --------------------------------------------------

#[test]
fn a_plain_feat_goes_on_as_the_default_attack_on_its_target() {
    let mut world = load(&tough());
    world.grant_test_feats(player(), &[11]);
    let (_, events) = send(&mut world, 1, flurry(creature(), QueueMode::Replace));
    let feat = queued(&events, 1).expect("accepted");
    assert_eq!(
        status(&world).current.and_then(|c| c.mode),
        Some(AttackMode::Flurry),
        "the first round is the feat"
    );
    let events = idle(&mut world, 2 * ROUND_TICKS);
    assert_eq!(ended(&events, feat), None);
    let current = status(&world).current.expect("still attacking");
    assert_eq!(
        (current.action, current.target, current.mode),
        (feat, Some(creature()), None)
    );
    assert!(rounds(&events).len() >= 2);
}

#[test]
fn a_feat_order_with_nothing_behind_it_goes_on_as_the_default_attack() {
    let mut world = load(&tough());
    world.grant_test_feats(player(), &[11]);
    let feat = order(&mut world, 1, flurry(creature(), QueueMode::Order));
    assert!(status(&world).current.is_some_and(|c| c.order));
    let events = idle(&mut world, 2 * ROUND_TICKS);
    assert_eq!(ended(&events, feat), None, "no idle gap, no end");
    assert!(
        rounds(&events).len() >= 2 && rounds(&events).iter().all(|r| r.1 == feat),
        "{:?}",
        rounds(&events)
    );
    let current = status(&world).current.expect("still attacking");
    assert_eq!(
        (current.order, current.target, current.mode),
        (false, Some(creature()), None),
        "an ordinary attack now"
    );
}

#[test]
fn a_feat_order_that_kills_ends_there() {
    let mut world = load(&with_hit_points(module(), 1));
    world.grant_test_feats(player(), &[11]);
    world.force_combat_rolls(&[15, 4]);
    let feat = order(&mut world, 1, flurry(creature(), QueueMode::Order));
    let events = idle(&mut world, 2 * ROUND_TICKS);
    assert_eq!(
        ended(&events, feat).map(|e| e.1),
        Some(AttackEndReason::TargetDead)
    );
    assert!(status(&world).current.is_none(), "nothing to go on with");
}

#[test]
fn a_queued_attack_behind_a_feat_order_takes_over_from_it() {
    let (mut world, b) = two_hostiles(2_000);
    world.grant_test_feats(player(), &[11]);
    let feat = order(&mut world, 1, flurry(creature(), QueueMode::Order));
    let next = order(&mut world, 2, attack(b, QueueMode::Order));
    let events = idle(&mut world, 2 * ROUND_TICKS);
    assert_eq!(
        ended(&events, feat).map(|e| e.1),
        Some(AttackEndReason::OrderDone),
        "it does not stand in the way"
    );
    assert_eq!(status(&world).current.map(|c| c.action), Some(next));
}
