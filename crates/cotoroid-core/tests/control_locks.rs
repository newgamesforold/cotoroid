// SPDX-License-Identifier: GPL-3.0-or-later

//! Control authority and input locks (ADR-0014; protocol v5): the party and
//! leader checks, `NoClicksFor`, `SetPlayerRestrictMode` /
//! `GetPlayerRestrictMode`, lock scopes and the control view. On the
//! synthetic module with hand-assembled scripts; no game content.
//!
//! The scope of `NoClicks` is provisional: it is not yet confirmed against the
//! original game, and a result changes the one
//! table row `NO_CLICKS_SCOPE` and the test that pins it here.

use crate::control_common;
use crate::scripts_common;

use control_common::{
    ACCEPTED, EAST, NORTH, cmd, idle, load, module, move_intent, only_result, player, rejected,
    steer,
};
use cotoroid_core::control::scope_of;
use cotoroid_core::{Locomotion, NO_CLICKS_SCOPE, RESTRICT_MODE_SCOPE};
use cotoroid_protocol::{
    CommandClass, CoreEvent, Gait, LockKind, LockView, RejectReason, SteerStopReason,
};
use scripts_common::{E, act, call, d, tag};

/// `NoClicksFor(seconds)` at module load (tick 1).
fn no_clicks_at_load(seconds: f32) -> Vec<scripts_common::St> {
    vec![d("NoClicksFor", vec![E::F(seconds)])]
}

fn no_clicks_view(world: &cotoroid_core::World) -> Option<LockView> {
    world
        .snapshot()
        .control
        .locks
        .into_iter()
        .find(|l| l.kind == LockKind::NoClicks)
}

#[test]
fn no_clicks_for_blocks_player_commands_for_its_duration() {
    // NoClicksFor(1.0) in tick 1: until = 1 + 60 = 61. The lock is in the
    // snapshots of ticks 1..=60 and blocks the command batches of ticks
    // 2..=60 (tick 1's batch was validated before the script ran); it is
    // released in phase 1 of tick 61, whose batch is accepted.
    let mut world = load(&module(Some(no_clicks_at_load(1.0))));
    let (_, snap) = world.step(&[]);
    assert_eq!(
        snap.control.locks,
        [LockView {
            kind: LockKind::NoClicks,
            blocks: vec![CommandClass::Movement, CommandClass::Interaction],
        }]
    );
    for tick in 2..=60_u64 {
        let (events, snap) = world.step(&[
            cmd(tick * 2, steer(player(), NORTH, Gait::Run)),
            cmd(tick * 2 + 1, move_intent(player(), 1_500, 1_500)),
        ]);
        let outcomes: Vec<_> = control_common::results(&events)
            .into_iter()
            .map(|r| r.1)
            .collect();
        let locked = rejected(RejectReason::InputLocked(LockKind::NoClicks));
        assert_eq!(outcomes, [locked, locked], "tick {tick}");
        assert!(no_clicks_view(&world).is_some(), "tick {tick}");
        assert_eq!(snap.tick.0, tick);
    }
    let (events, snap) = world.step(&[cmd(200, steer(player(), NORTH, Gait::Run))]);
    assert_eq!(snap.tick.0, 61);
    assert_eq!(only_result(&events), ACCEPTED);
    assert!(snap.control.locks.is_empty());
    let stats = world.control_stats();
    assert_eq!(stats.locks_taken.get("no_clicks"), Some(&1));
    assert_eq!(stats.locks_released.get("no_clicks"), Some(&1));
    assert_eq!(
        stats.results.get("rejected:input_locked:no_clicks"),
        Some(&(59 * 2))
    );
}

/// Pins the provisional scope of `NoClicks` (ADR-0014 decisions 2 and 4).
/// Observation (Medium confidence, not yet confirmed) reports that movement and interaction
/// lock independently during scripted sequences, but not which scope each
/// lock source has; until it is answered `NoClicksFor` blocks both
/// (the conservative side). An answer changes `NO_CLICKS_SCOPE` and
/// this test.
#[test]
fn no_clicks_scope_is_pinned_to_movement_and_interaction() {
    assert_eq!(
        NO_CLICKS_SCOPE,
        [CommandClass::Movement, CommandClass::Interaction]
    );
    assert_eq!(scope_of(LockKind::NoClicks), NO_CLICKS_SCOPE);
    assert_eq!(scope_of(LockKind::RestrictMode), RESTRICT_MODE_SCOPE);
    assert!(RESTRICT_MODE_SCOPE.is_empty());
    let mut world = load(&module(Some(no_clicks_at_load(5.0))));
    world.step(&[]);
    assert_eq!(
        no_clicks_view(&world).map(|l| l.blocks),
        Some(NO_CLICKS_SCOPE.to_vec())
    );
    assert_eq!(
        world.control().blocking(CommandClass::Interaction),
        Some(LockKind::NoClicks)
    );
}

#[test]
fn a_movement_only_lock_blocks_steer_and_move_intent_and_not_interaction() {
    // A lock with a synthetic scope (ADR-0014: locks never share a scope
    // implicitly).
    let mut world = load(&module(None));
    world.take_test_lock(LockKind::NoClicks, &[CommandClass::Movement], None);
    let locked = rejected(RejectReason::InputLocked(LockKind::NoClicks));
    let (e, _) = world.step(&[cmd(1, steer(player(), NORTH, Gait::Run))]);
    assert_eq!(only_result(&e), locked);
    let (e, _) = world.step(&[cmd(2, move_intent(player(), 1_500, 1_500))]);
    assert_eq!(only_result(&e), locked);
    // No interaction command exists yet: its class is checked directly.
    assert_eq!(
        world.control().check_class(Some(CommandClass::Interaction)),
        Ok(())
    );
    // A command without a class is never blocked.
    let (e, _) = world.step(&[cmd(3, cotoroid_protocol::CoreCommand::Wait)]);
    assert_eq!(only_result(&e), ACCEPTED);
}

#[test]
fn an_interaction_only_lock_does_the_reverse() {
    let mut world = load(&module(None));
    world.take_test_lock(LockKind::RestrictMode, &[CommandClass::Interaction], None);
    let (e, _) = world.step(&[cmd(1, steer(player(), NORTH, Gait::Run))]);
    assert_eq!(only_result(&e), ACCEPTED);
    let (e, _) = world.step(&[cmd(2, move_intent(player(), 1_500, 1_500))]);
    assert_eq!(only_result(&e), ACCEPTED);
    assert_eq!(
        world.control().check_class(Some(CommandClass::Interaction)),
        Err(RejectReason::InputLocked(LockKind::RestrictMode))
    );
    // Both at once, released separately.
    world.take_test_lock(LockKind::NoClicks, &[CommandClass::Movement], Some(10));
    let view = world.snapshot().control.locks;
    assert_eq!(view.len(), 2);
    assert_eq!(view[0].kind, LockKind::NoClicks);
    assert_eq!(view[1].kind, LockKind::RestrictMode);
    idle(&mut world, 10);
    let view = world.snapshot().control.locks;
    assert_eq!(view.len(), 1, "NoClicks expired, RestrictMode stays");
    assert_eq!(view[0].kind, LockKind::RestrictMode);
}

#[test]
fn a_lock_without_movement_scope_leaves_an_active_steer_running() {
    let mut world = load(&module(None));
    let (e, _) = world.step(&[cmd(1, steer(player(), NORTH, Gait::Run))]);
    assert_eq!(only_result(&e), ACCEPTED);
    world.take_test_lock(LockKind::RestrictMode, &[CommandClass::Interaction], None);
    let events = idle(&mut world, 5);
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, CoreEvent::SteerStopped { .. }))
    );
    assert!(matches!(
        world.locomotion(player()),
        Some(Locomotion::Steer { .. })
    ));
    assert!(
        events
            .iter()
            .any(|e| matches!(e, CoreEvent::EntityMoved { .. }))
    );
}

/// The release tick of the `NoClicks` lock (the first tick whose snapshot
/// no longer has it).
fn release_tick(world: &mut cotoroid_core::World, limit: u64) -> u64 {
    for _ in 0..limit {
        let (_, snap) = world.step(&[]);
        if !snap
            .control
            .locks
            .iter()
            .any(|l| l.kind == LockKind::NoClicks)
        {
            return snap.tick.0;
        }
    }
    panic!("the lock was not released within {limit} ticks");
}

#[test]
fn no_clicks_for_extends_and_never_shortens() {
    // Tick 1: NoClicksFor(2.0) -> until 121. Tick 31: NoClicksFor(0.5) ->
    // 61, earlier: unchanged. Tick 61: NoClicksFor(3.0) -> 241: extended.
    let body = vec![
        d("NoClicksFor", vec![E::F(2.0)]),
        d(
            "DelayCommand",
            vec![E::F(0.5), act(vec![d("NoClicksFor", vec![E::F(0.5)])])],
        ),
        d(
            "DelayCommand",
            vec![E::F(1.0), act(vec![d("NoClicksFor", vec![E::F(3.0)])])],
        ),
    ];
    let mut world = load(&module(Some(body)));
    assert_eq!(release_tick(&mut world, 400), 241);
    let stats = world.control_stats();
    assert_eq!(stats.locks_taken.get("no_clicks"), Some(&1));
    assert_eq!(stats.locks_unchanged.get("no_clicks"), Some(&1));
    assert_eq!(stats.locks_extended.get("no_clicks"), Some(&1));
    assert_eq!(stats.locks_released.get("no_clicks"), Some(&1));
    // A shorter call alone never shortens: 2.0 then 0.1 releases at 121.
    let body = vec![
        d("NoClicksFor", vec![E::F(2.0)]),
        d("NoClicksFor", vec![E::F(0.1)]),
    ];
    let mut world = load(&module(Some(body)));
    assert_eq!(release_tick(&mut world, 400), 121);
}

#[test]
fn no_clicks_lock_stops_an_active_steer_with_a_reason() {
    let body = vec![d(
        "DelayCommand",
        vec![E::F(0.5), act(vec![d("NoClicksFor", vec![E::F(1.0)])])],
    )];
    let mut world = load(&module(Some(body)));
    let (e, _) = world.step(&[cmd(1, steer(player(), NORTH, Gait::Run))]);
    assert_eq!(only_result(&e), ACCEPTED);
    let events = idle(&mut world, 40);
    let stops: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::SteerStopped {
                tick,
                actor,
                reason,
            } => Some((tick.0, *actor, *reason)),
            _ => None,
        })
        .collect();
    assert_eq!(
        stops,
        [(
            31,
            player(),
            SteerStopReason::InputLocked(LockKind::NoClicks)
        )]
    );
    assert_eq!(world.locomotion(player()), Some(&Locomotion::Idle));
    assert_eq!(
        world
            .control_stats()
            .steer_stops
            .get("input_locked:no_clicks"),
        Some(&1)
    );
}

#[test]
fn scripts_still_act_during_no_clicks() {
    // The lock blocks player commands only: a script moves the player
    // (ADR-0014 decision 3: scripts are not subject to locks).
    let body = vec![
        d("NoClicksFor", vec![E::F(10.0)]),
        d(
            "AssignCommand",
            vec![
                call("GetFirstPC", vec![]),
                act(vec![d(
                    "ActionMoveToObject",
                    vec![tag("SYN_PLC"), E::I(0), E::F(0.5)],
                )]),
            ],
        ),
    ];
    let mut world = load(&module(Some(body)));
    world.step(&[]);
    let (e, _) = world.step(&[cmd(1, steer(player(), EAST, Gait::Run))]);
    assert_eq!(
        only_result(&e),
        rejected(RejectReason::InputLocked(LockKind::NoClicks))
    );
    let events = idle(&mut world, 120);
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::EntityMoved { entity, .. } if *entity == player()
    )));
    assert!(no_clicks_view(&world).is_some());
    assert_eq!(world.script_stats().unwrap().moves_arrived, 1);
}

/// `SetPlayerRestrictMode` / `GetPlayerRestrictMode` round-trip, and the
/// `RestrictMode` lock blocks nothing (ADR-0014 decision 2: no reference
/// enforces it and its effect is unknown; it is stored, reported and
/// counted).
#[test]
fn restrict_mode_round_trips_and_blocks_nothing() {
    // PrintString(IntToString(GetPlayerRestrictMode(OBJECT_INVALID)))
    let report = || {
        d(
            "PrintString",
            vec![call(
                "IntToString",
                vec![call("GetPlayerRestrictMode", vec![E::Invalid])],
            )],
        )
    };
    let body = vec![
        report(),
        d("SetPlayerRestrictMode", vec![E::I(1)]),
        report(),
        d(
            "DelayCommand",
            vec![
                E::F(1.0),
                act(vec![d("SetPlayerRestrictMode", vec![E::I(0)]), report()]),
            ],
        ),
    ];
    let mut world = load(&module(Some(body)));
    let (_, snap) = world.step(&[]);
    assert_eq!(
        snap.control.locks,
        [LockView {
            kind: LockKind::RestrictMode,
            blocks: vec![],
        }]
    );
    assert_eq!(world.control().restrict_mode(), 1);
    let (e, _) = world.step(&[cmd(1, steer(player(), NORTH, Gait::Run))]);
    assert_eq!(only_result(&e), ACCEPTED, "RestrictMode blocks nothing");
    let (e, _) = world.step(&[cmd(2, move_intent(player(), 1_500, 1_500))]);
    assert_eq!(only_result(&e), ACCEPTED);
    idle(&mut world, 60);
    assert!(world.snapshot().control.locks.is_empty());
    let log: Vec<String> = world
        .scripts()
        .unwrap()
        .log
        .iter()
        .map(|(_, t)| t.clone())
        .collect();
    assert_eq!(log, ["0", "1", "0"]);
    let stats = world.control_stats();
    assert_eq!(stats.locks_taken.get("restrict_mode"), Some(&1));
    assert_eq!(stats.locks_released.get("restrict_mode"), Some(&1));
}

#[test]
fn not_commandable_refuses_steer() {
    let body = vec![d(
        "SetCommandable",
        vec![E::I(0), call("GetFirstPC", vec![])],
    )];
    let mut world = load(&module(Some(body)));
    world.step(&[]);
    let (e, _) = world.step(&[cmd(1, steer(player(), NORTH, Gait::Run))]);
    assert_eq!(only_result(&e), rejected(RejectReason::NotCommandable));
    assert_eq!(world.locomotion(player()), Some(&Locomotion::Idle));
    // Ending one's own steer is checked only up to the leader step (ADR-0015
    // amendment 1): a `Stop` is accepted and changes nothing here.
    let (e, _) = world.step(&[cmd(2, steer(player(), NORTH, Gait::Stop))]);
    assert_eq!(only_result(&e), ACCEPTED);
    assert_eq!(world.locomotion(player()), Some(&Locomotion::Idle));
}

#[test]
fn control_view_is_in_every_snapshot() {
    let mut world = load(&module(Some(no_clicks_at_load(0.5))));
    let initial = world.snapshot().control;
    assert_eq!(initial.leader, Some(player()));
    assert_eq!(initial.party, [player()]);
    assert!(!initial.solo);
    assert_eq!(initial.context, cotoroid_protocol::PlayContext::World);
    let mut saw_lock = false;
    for _ in 0..100 {
        let (_, snap) = world.step(&[]);
        assert_eq!(snap.control.leader, Some(player()));
        assert_eq!(snap.control.party, [player()]);
        saw_lock |= !snap.control.locks.is_empty();
    }
    assert!(saw_lock);
    // The synthetic world: its entity leads.
    let s = cotoroid_core::World::synthetic(1).snapshot();
    assert_eq!(s.control.leader, Some(cotoroid_core::SYNTHETIC_ENTITY));
}
