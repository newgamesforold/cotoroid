// SPDX-License-Identifier: GPL-3.0-or-later

//! Command identity and results (ADR-0013 decisions 1 to 3 and 5; protocol
//! v5): every command gets exactly one `CommandResult`, in submission order,
//! before any consequence event, and a rejected command changes nothing. On
//! the synthetic module with hand-assembled scripts; no game content.

use crate::control_common;
use crate::scripts_common;

use control_common::{
    ACCEPTED, EAST, NORTH, cmd, consequences, ent, load, module, move_intent, only_result, player,
    probe, queue_len, rejected, results, steer,
};
use cotoroid_core::world::MAX_ABS_COORD_MM;
use cotoroid_core::{Command, NO_CLICKS_SCOPE, World};
use cotoroid_formats::gff::Value;
use cotoroid_formats::walkmesh::{Walkmesh, WalkmeshKind};
use cotoroid_protocol::{
    CommandClass, CommandId, CommandOutcome, CoreCommand, CoreEvent, Gait, LockKind, Position,
    RejectReason,
};
use scripts_common::{E, St, TestModule, act, call, d, h};

/// `AssignCommand(GetFirstPC(), { ActionWait(10.0); ActionWait(10.0) })`
/// at module load: the player has two queued actions from tick 1.
fn player_waits() -> Vec<St> {
    vec![d(
        "AssignCommand",
        vec![
            call("GetFirstPC", vec![]),
            act(vec![
                d("ActionWait", vec![E::F(10.0)]),
                d("ActionWait", vec![E::F(10.0)]),
            ]),
        ],
    )]
}

#[test]
fn every_command_gets_exactly_one_result_in_order() {
    let mut world = load(&module(None));
    let batch = [
        cmd(10, move_intent(player(), 1_500, 1_500)),
        cmd(3, CoreCommand::Wait),
        cmd(7, move_intent(ent(99), 0, 0)),
        cmd(4, steer(ent(h::CREATURE), NORTH, Gait::Run)),
        cmd(5, move_intent(player(), 2_500, 3_500)),
    ];
    let (events, _) = world.step(&batch);
    let got = results(&events);
    assert_eq!(
        got.iter().map(|r| r.0).collect::<Vec<_>>(),
        batch.iter().map(|c| c.id).collect::<Vec<_>>(),
        "one result per command, in submission order"
    );
    assert_eq!(
        got.iter().map(|r| r.1).collect::<Vec<_>>(),
        [
            ACCEPTED,
            ACCEPTED,
            rejected(RejectReason::UnknownEntity),
            rejected(RejectReason::NotInParty),
            ACCEPTED,
        ]
    );
    // Every result comes before every consequence event.
    let first_other = events
        .iter()
        .position(|e| !matches!(e, CoreEvent::CommandResult { .. }))
        .expect("the moves plan paths");
    assert_eq!(first_other, batch.len());
    let planned = events
        .iter()
        .filter(|e| matches!(e, CoreEvent::PathPlanned { .. }))
        .count();
    assert_eq!(planned, 2, "both accepted moves plan a path");
    // The later move applies (applied in order).
    let goal = world.snapshot().entities[0].target;
    assert_eq!(goal.map(|g| (g.x_mm, g.y_mm)), Some((2_500, 3_500)));
}

#[test]
fn equal_commands_in_one_batch_get_their_own_results() {
    let mut world = load(&module(None));
    let body = move_intent(player(), 1_500, 1_500);
    let (events, _) = world.step(&[cmd(1, body.clone()), cmd(2, body.clone())]);
    assert_eq!(
        results(&events),
        [(CommandId(1), ACCEPTED), (CommandId(2), ACCEPTED)]
    );
    // Equal steers: the last applies, the earlier is superseded (ADR-0013
    // decision 5).
    let s = steer(player(), EAST, Gait::Run);
    let (events, _) = world.step(&[cmd(3, s.clone()), cmd(4, s.clone())]);
    assert_eq!(
        results(&events),
        [
            (CommandId(3), CommandOutcome::Superseded),
            (CommandId(4), ACCEPTED)
        ]
    );
    // The core does not enforce unique ids: equal ids get one result each.
    let (events, _) = world.step(&[cmd(9, CoreCommand::Wait), cmd(9, CoreCommand::Wait)]);
    assert_eq!(
        results(&events),
        [(CommandId(9), ACCEPTED), (CommandId(9), ACCEPTED)]
    );
}

/// A synthetic room-2 walkmesh far from the other rooms: walkable, but not
/// connected to them.
fn island_wok() -> Vec<u8> {
    let mut m = Walkmesh::new(WalkmeshKind::Area);
    for [x, y] in [[20.0_f32, 0.0], [22.0, 0.0], [22.0, 2.0], [20.0, 2.0]] {
        m.vertices.push([x, y, 0.0]);
    }
    m.push_face([0, 1, 2], scripts_walkable());
    m.push_face([0, 2, 3], scripts_walkable());
    m.to_bytes().expect("wok")
}

fn scripts_walkable() -> u32 {
    cotoroid_core::synthetic::WALKABLE_MATERIAL
}

/// One world per reject reason, and the command that provokes it. Each
/// world is loaded and stepped once (module-load scripts have run).
fn reject_cases() -> Vec<(RejectReason, World, Command)> {
    let mut cases = Vec::new();
    let base = || {
        let mut w = load(&module(Some(player_waits())));
        w.step(&[]);
        w
    };
    cases.push((
        RejectReason::UnknownEntity,
        base(),
        cmd(1, move_intent(ent(99), 1_000, 1_000)),
    ));
    cases.push((
        RejectReason::TargetOutOfBounds,
        base(),
        cmd(
            1,
            CoreCommand::MoveIntent {
                entity: player(),
                target: Position::new(MAX_ABS_COORD_MM + 1, 0, 0),
            },
        ),
    ));
    cases.push((
        RejectReason::TargetOffMesh,
        base(),
        cmd(1, move_intent(player(), 3_500, 500)),
    ));
    // The player spawns off the walkmesh.
    let mut off = module(Some(player_waits()));
    off.set("module.ifo", "Mod_Entry_X", Value::Float(-5.0));
    let mut w = load(&off);
    w.step(&[]);
    cases.push((
        RejectReason::EntityOffMesh,
        w,
        cmd(1, move_intent(player(), 1_000, 1_000)),
    ));
    // Room 2 replaced by an island.
    let mut island = module(Some(player_waits()));
    island.file("syn_r2.wok", island_wok());
    let mut w = load(&island);
    w.step(&[]);
    cases.push((
        RejectReason::Unreachable,
        w,
        cmd(1, move_intent(player(), 21_000, 1_000)),
    ));
    // A door in the party (test hook: the party system does not exist).
    let mut w = base();
    w.set_test_party(player(), vec![player(), ent(h::DOOR)]);
    cases.push((
        RejectReason::NotMovable,
        w,
        cmd(1, move_intent(ent(h::DOOR), 1_000, 1_000)),
    ));
    let mut uncommandable = player_waits();
    uncommandable.push(d(
        "SetCommandable",
        vec![E::I(0), call("GetFirstPC", vec![])],
    ));
    let mut w = load(&module(Some(uncommandable)));
    w.step(&[]);
    cases.push((
        RejectReason::NotCommandable,
        w,
        cmd(1, move_intent(player(), 1_000, 1_000)),
    ));
    cases.push((
        RejectReason::NotInParty,
        base(),
        cmd(1, move_intent(ent(h::CREATURE), 9_000, 2_500)),
    ));
    let mut w = base();
    w.set_test_party(player(), vec![player(), ent(h::CREATURE)]);
    cases.push((
        RejectReason::NotLeader,
        w,
        cmd(1, steer(ent(h::CREATURE), NORTH, Gait::Run)),
    ));
    let mut locked = player_waits();
    locked.push(d("NoClicksFor", vec![E::F(100.0)]));
    let mut w = load(&module(Some(locked)));
    w.step(&[]);
    cases.push((
        RejectReason::InputLocked(LockKind::NoClicks),
        w,
        cmd(1, steer(player(), NORTH, Gait::Run)),
    ));
    // A `RestrictMode` lock blocks nothing by its table row; a synthetic
    // scope proves that a blocking lock of that kind is atomic too.
    let mut w = base();
    w.take_test_lock(LockKind::RestrictMode, &[CommandClass::Movement], None);
    cases.push((
        RejectReason::InputLocked(LockKind::RestrictMode),
        w,
        cmd(1, move_intent(player(), 1_000, 1_000)),
    ));
    // `WrongContext` and `UnsupportedCommand` cannot be provoked yet: the
    // only play context (`World`) permits every class, and every command
    // kind is supported. They are covered when conversations and new
    // commands arrive (ADR-0014 decision 3; ADR-0013 decision 8).
    let _ = NO_CLICKS_SCOPE;
    cases
}

#[test]
fn rejected_commands_change_nothing() {
    let cases = reject_cases();
    assert_eq!(cases.len(), 11, "one case per provokable reason");
    for (reason, world, command) in cases {
        let mut with = world.clone();
        let mut without = world;
        let before = probe(&without, without.snapshot());
        let (ev_with, snap_with) = with.step(std::slice::from_ref(&command));
        let (ev_without, snap_without) = without.step(&[]);
        assert_eq!(
            only_result(&ev_with),
            rejected(reason),
            "{reason:?}: {ev_with:?}"
        );
        assert_eq!(
            consequences(&ev_with),
            ev_without,
            "{reason:?}: a rejected command caused events"
        );
        assert_eq!(
            probe(&with, snap_with),
            probe(&without, snap_without),
            "{reason:?}: a rejected command changed state"
        );
        // And the world did move on as usual (the comparison is not empty).
        assert_ne!(before.snapshot.tick, with.snapshot().tick);
    }
}

#[test]
fn rejected_move_keeps_the_action_queue() {
    // Regression (ADR-0013 decision 3): the first `apply_move` cleared
    // the queue before the move could be rejected.
    let mut world = load(&module(Some(player_waits())));
    world.step(&[]);
    assert_eq!(queue_len(&world, player()), 2);
    let ids_before: Vec<u64> = world.scripts().unwrap().objects[&player()]
        .actions
        .iter()
        .map(|q| q.id.0)
        .collect();
    for (target, reason) in [
        ((3_500, 500), RejectReason::TargetOffMesh),
        ((MAX_ABS_COORD_MM + 1, 0), RejectReason::TargetOutOfBounds),
    ] {
        let (events, _) = world.step(&[cmd(1, move_intent(player(), target.0, target.1))]);
        assert_eq!(only_result(&events), rejected(reason));
        assert_eq!(queue_len(&world, player()), 2, "{reason:?}");
    }
    let ids_after: Vec<u64> = world.scripts().unwrap().objects[&player()]
        .actions
        .iter()
        .map(|q| q.id.0)
        .collect();
    assert_eq!(ids_before, ids_after);
    // An accepted move clears it, after validation.
    let (events, _) = world.step(&[cmd(2, move_intent(player(), 1_500, 1_500))]);
    assert_eq!(only_result(&events), ACCEPTED);
    assert_eq!(queue_len(&world, player()), 0);
}

#[test]
fn move_intent_for_a_non_party_creature_is_not_in_party() {
    let mut world = load(&module(None));
    let before = world.snapshot();
    let (events, snap) = world.step(&[cmd(1, move_intent(ent(h::CREATURE), 9_000, 2_000))]);
    assert_eq!(only_result(&events), rejected(RejectReason::NotInParty));
    let creature = |s: &cotoroid_protocol::WorldSnapshot| {
        s.entities
            .iter()
            .find(|e| e.id == ent(h::CREATURE))
            .cloned()
    };
    assert_eq!(creature(&snap), creature(&before));
    // The synthetic world (no module) has the same rule.
    let mut synthetic = World::synthetic(3);
    let (events, _) = synthetic.step(&[cmd(1, move_intent(ent(1), 0, 0))]);
    assert_eq!(only_result(&events), rejected(RejectReason::UnknownEntity));
    let _ = TestModule::new;
}
