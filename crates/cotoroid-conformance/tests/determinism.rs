// SPDX-License-Identifier: GPL-3.0-or-later

//! Replay determinism, divergence, rejection and snapshot round-trip tests.

use cotoroid_core::{World, determinism_hash, run_synthetic, synthetic_script};
use cotoroid_protocol::{
    Command, CommandId, CommandOutcome, CoreCommand, CoreEvent, EntityId, Facing, Gait,
    PROTOCOL_VERSION, Position, RejectReason, Tick, WorldSnapshot,
};
use proptest::prelude::*;

const TICKS: u64 = 1_000;

#[test]
fn replay_is_deterministic_over_1000_ticks() {
    let a = run_synthetic(42, TICKS).expect("run a");
    let b = run_synthetic(42, TICKS).expect("run b");
    assert_eq!(a.events, b.events, "event streams differ");
    assert_eq!(a.snapshot, b.snapshot, "final snapshots differ");
    assert_eq!(a.hash, b.hash, "hashes differ");
    assert_eq!(a.snapshot.tick, Tick(TICKS));
    // The scenario must actually exercise the simulation.
    assert!(
        a.events
            .iter()
            .any(|e| matches!(e, CoreEvent::EntityMoved { .. }))
    );
    assert!(
        a.events
            .iter()
            .any(|e| matches!(e, CoreEvent::TargetReached { .. }))
    );
    assert!(a.events.iter().any(|e| matches!(
        e,
        CoreEvent::CommandResult {
            outcome: CommandOutcome::Rejected(_),
            ..
        }
    )));
    assert!(a.events.iter().any(|e| matches!(
        e,
        CoreEvent::CommandResult {
            outcome: CommandOutcome::Superseded,
            ..
        }
    )));
    assert!(
        a.events
            .iter()
            .any(|e| matches!(e, CoreEvent::SteerStopped { .. }))
    );
}

#[test]
fn replay_hash_is_independent_of_how_the_run_is_driven() {
    // Drive the world by hand and compare with the packaged harness.
    let mut world = World::synthetic(7);
    let mut events = Vec::new();
    let mut snapshot = world.snapshot();
    for tick in 1..=TICKS {
        let (e, s) = world.step(&synthetic_script(tick));
        events.extend(e);
        snapshot = s;
    }
    let manual = determinism_hash(&events, &snapshot).expect("hash");
    assert_eq!(manual, run_synthetic(7, TICKS).expect("run").hash);
}

#[test]
fn different_seed_diverges() {
    let a = run_synthetic(42, TICKS).expect("run a");
    let b = run_synthetic(43, TICKS).expect("run b");
    assert_ne!(a.hash, b.hash);
    assert_ne!(a.snapshot.entities, b.snapshot.entities);
    // And the RNG streams themselves differ, independent of how it is used.
    assert_ne!(World::new(42).rng_probe(), World::new(43).rng_probe());
}

#[test]
fn invalid_command_is_rejected_and_state_unchanged() {
    let mut world = World::synthetic(1);
    let mut control = world.clone();

    let bad = Command::new(
        CommandId(5),
        CoreCommand::MoveIntent {
            entity: EntityId::new(7, 0),
            target: Position::new(10, 10, 0),
        },
    );
    let (events, snapshot) = world.step(std::slice::from_ref(&bad));
    let (_, control_snapshot) = control.step(&[]);

    let results: Vec<_> = events
        .iter()
        .filter(|e| matches!(e, CoreEvent::CommandResult { .. }))
        .collect();
    assert_eq!(
        results,
        [&CoreEvent::CommandResult {
            tick: Tick(1),
            id: CommandId(5),
            outcome: CommandOutcome::Rejected(RejectReason::UnknownEntity),
        }]
    );
    assert_eq!(snapshot, control_snapshot, "rejected command changed state");
}

#[test]
fn snapshot_round_trips_through_json() {
    let report = run_synthetic(5, 300).expect("run");
    let json = serde_json::to_string(&report.snapshot).expect("serialise");
    let back: WorldSnapshot = serde_json::from_str(&json).expect("deserialise");
    assert_eq!(report.snapshot, back);
    assert_eq!(back.protocol_version, PROTOCOL_VERSION);
}

#[test]
fn events_round_trip_through_json() {
    let report = run_synthetic(5, 700).expect("run");
    let json = serde_json::to_string(&report.events).expect("serialise");
    let back: Vec<CoreEvent> = serde_json::from_str(&json).expect("deserialise");
    assert_eq!(report.events, back);
}

#[test]
fn snapshot_entities_are_sorted_by_id() {
    let snapshot = run_synthetic(5, 10).expect("run").snapshot;
    let ids: Vec<_> = snapshot.entities.iter().map(|e| e.id).collect();
    let mut sorted = ids.clone();
    sorted.sort();
    assert_eq!(ids, sorted);
}

fn arb_position() -> impl Strategy<Value = Position> {
    (any::<i64>(), any::<i64>(), any::<i64>()).prop_map(|(x, y, z)| Position::new(x, y, z))
}

fn arb_command() -> impl Strategy<Value = Command> {
    (any::<u64>(), arb_body()).prop_map(|(id, body)| Command::new(CommandId(id), body))
}

fn arb_body() -> impl Strategy<Value = CoreCommand> {
    prop_oneof![
        (any::<u32>(), any::<u16>(), 0u8..3).prop_map(|(i, h, g)| CoreCommand::Steer {
            actor: EntityId::new(i % 3, 0),
            heading: Facing(h),
            gait: [Gait::Stop, Gait::Walk, Gait::Run][usize::from(g)],
        }),
        Just(CoreCommand::Wait),
        (any::<u32>(), any::<u32>(), arb_position()).prop_map(|(i, g, target)| {
            CoreCommand::MoveIntent {
                entity: EntityId::new(i, g),
                target,
            }
        }),
        // Valid entity, arbitrary target (mostly out of bounds, sometimes not).
        arb_position().prop_map(|target| CoreCommand::MoveIntent {
            entity: EntityId::new(0, 0),
            target,
        }),
        (
            -1_000_000_000i64..=1_000_000_000,
            -1_000_000_000i64..=1_000_000_000
        )
            .prop_map(|(x, y)| CoreCommand::MoveIntent {
                entity: EntityId::new(0, 0),
                target: Position::new(x, y, 0),
            }),
    ]
}

proptest! {
    #[test]
    fn step_never_panics_on_arbitrary_commands(
        seed in any::<u64>(),
        batches in proptest::collection::vec(proptest::collection::vec(arb_command(), 0..6), 0..40),
    ) {
        let mut world = World::synthetic(seed);
        let mut last_tick = 0;
        for batch in &batches {
            let (events, snapshot) = world.step(batch);
            prop_assert_eq!(snapshot.tick.0, last_tick + 1);
            // Exactly one result per command, in submission order, first.
            let ids: Vec<CommandId> = events
                .iter()
                .filter_map(|e| match e {
                    CoreEvent::CommandResult { id, .. } => Some(*id),
                    _ => None,
                })
                .collect();
            let expected: Vec<CommandId> = batch.iter().map(|c| c.id).collect();
            prop_assert_eq!(&ids, &expected);
            let results_first = events
                .iter()
                .take(batch.len())
                .all(|e| matches!(e, CoreEvent::CommandResult { .. }));
            prop_assert!(results_first);
            last_tick = snapshot.tick.0;
            prop_assert_eq!(snapshot.entities.len(), 1);
        }
    }

    #[test]
    fn same_seed_and_commands_always_replay_identically(
        seed in any::<u64>(),
        batches in proptest::collection::vec(proptest::collection::vec(arb_command(), 0..4), 0..30),
    ) {
        let run = |seed: u64| {
            let mut world = World::synthetic(seed);
            let mut events = Vec::new();
            let mut snapshot = world.snapshot();
            for batch in &batches {
                let (e, s) = world.step(batch);
                events.extend(e);
                snapshot = s;
            }
            determinism_hash(&events, &snapshot).expect("hash")
        };
        prop_assert_eq!(run(seed), run(seed));
    }
}
