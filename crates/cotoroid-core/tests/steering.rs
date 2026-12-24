// SPDX-License-Identifier: GPL-3.0-or-later

//! One movement owner, action ids and the steering intent (ADR-0015;
//! protocol v5; `specs/movement.md`). On the synthetic module and on
//! hand-built synthetic walkmeshes; no game content.
//!
//! Rules pinned here that rest on reported evidence or open questions:
//! the wall slide and its corner behaviour
//! (answered: the character slides; open: single or iterative
//! slide, corners), the non-instant turn and its provisional rate,
//! and what a steer cancels
//! (queued attacks and powers are cancelled; the started
//! attack or cast is open and decided by the combat ADR).

use crate::control_common;
use crate::scripts_common;

use std::collections::BTreeSet;

use control_common::{
    ACCEPTED, EAST, NORTH, SOUTH, WEST, cmd, ent, facing, idle, load, module, move_intent,
    only_result, player, pos, queue_len, rejected, results, steer,
};
use cotoroid_core::locomotion::heading_step;
use cotoroid_core::script::{Action, steer_cancels};
use cotoroid_core::walkmesh::RoomWalkmesh;
use cotoroid_core::{
    AreaWalkmesh, Command, Locomotion, PLAYER_SPEED_MM_PER_TICK, PLAYER_WALK_MM_PER_TICK,
    STEER_TURN_UNITS_PER_TICK, World, determinism_hash, ramped_speed,
};
use cotoroid_formats::surfacemat::SurfaceTable;
use cotoroid_formats::walkmesh::{Walkmesh, WalkmeshKind};
use cotoroid_protocol::{
    CommandId, CommandOutcome, CoreEvent, EntityId, Facing, Gait, Position, RejectReason,
    SteerStopReason,
};
use proptest::prelude::*;
use scripts_common::{E, St, act, call, d, h, s, tag};

const WALK: u32 = 1;
const WALL: u32 = 7;

/// A `w` x `h` grid of 1 m squares (two faces each, metres from the
/// origin), squares where `blocked(col, row)` are walls, every vertex moved
/// by `jitter(vertex index)` millimetres.
fn grid_mesh(
    w: u32,
    h: u32,
    blocked: &dyn Fn(u32, u32) -> bool,
    jitter: &dyn Fn(u32) -> (i32, i32),
) -> AreaWalkmesh {
    let mut m = Walkmesh::new(WalkmeshKind::Area);
    for y in 0..=h {
        for x in 0..=w {
            let (jx, jy) = jitter(y * (w + 1) + x);
            m.vertices.push([
                x as f32 + jx as f32 / 1000.0,
                y as f32 + jy as f32 / 1000.0,
                0.0,
            ]);
        }
    }
    let at = |x: u32, y: u32| y * (w + 1) + x;
    for y in 0..h {
        for x in 0..w {
            let mat = if blocked(x, y) { WALL } else { WALK };
            m.push_face([at(x, y), at(x + 1, y), at(x + 1, y + 1)], mat);
            m.push_face([at(x, y), at(x + 1, y + 1), at(x, y + 1)], mat);
        }
    }
    let mut flags = vec![Some(false); 31];
    flags[WALK as usize] = Some(true);
    AreaWalkmesh::build(
        &[RoomWalkmesh {
            room: 0,
            walkmesh: &m,
        }],
        &SurfaceTable::from_flags(flags),
    )
}

fn no_jitter(_: u32) -> (i32, i32) {
    (0, 0)
}

fn steers_of(events: &[CoreEvent]) -> Vec<(u64, EntityId, SteerStopReason)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::SteerStopped {
                tick,
                actor,
                reason,
            } => Some((tick.0, *actor, *reason)),
            _ => None,
        })
        .collect()
}

#[test]
fn steer_moves_at_gait_speed_along_heading() {
    let mut world = load(&module(None));
    let start = pos(&world.snapshot(), player());
    assert_eq!(start, Position::new(500, 500, 0));
    let (e, snap) = world.step(&[cmd(1, steer(player(), NORTH, Gait::Run))]);
    assert_eq!(only_result(&e), ACCEPTED);
    // The first tick of a move is on the start-up ramp (45b): 1/12 of
    // the run speed, rounded up.
    let first = ramped_speed(PLAYER_SPEED_MM_PER_TICK, 0);
    assert_eq!(first, 7);
    assert_eq!(pos(&snap, player()), Position::new(500, 500 + first, 0));
    assert_eq!(snap.entities[0].gait, Some(Gait::Run));
    assert_eq!(snap.entities[0].target, None);
    let (_, snap) = world.step(&[cmd(2, steer(player(), NORTH, Gait::Walk))]);
    assert_eq!(
        pos(&snap, player()),
        Position::new(
            500,
            500 + first + ramped_speed(PLAYER_WALK_MM_PER_TICK, 1),
            0
        )
    );
    assert_eq!(snap.entities[0].gait, Some(Gait::Walk));
    // A diagonal heading: exactly the integer heading step.
    let ne = cotoroid_core::angle::facing_from_direction(1, 1).unwrap();
    let before = pos(&snap, player());
    let (_, snap) = world.step(&[cmd(3, steer(player(), ne.0, Gait::Run))]);
    assert_eq!(heading_step(ne, PLAYER_SPEED_MM_PER_TICK), (53, 53));
    let (dx, dy) = heading_step(ne, ramped_speed(PLAYER_SPEED_MM_PER_TICK, 2));
    assert_eq!(
        pos(&snap, player()),
        Position::new(before.x_mm + dx, before.y_mm + dy, 0)
    );
    // Stop: idle, no gait.
    let (e, snap) = world.step(&[cmd(4, steer(player(), 0, Gait::Stop))]);
    assert_eq!(only_result(&e), ACCEPTED);
    assert_eq!(snap.entities[0].gait, None);
    let still = pos(&snap, player());
    let (_, snap) = world.step(&[]);
    assert_eq!(pos(&snap, player()), still);
}

#[test]
fn steer_requires_the_leader() {
    let mut world = load(&module(None));
    let creature = ent(h::CREATURE);
    let (e, _) = world.step(&[cmd(1, steer(creature, NORTH, Gait::Run))]);
    assert_eq!(only_result(&e), rejected(RejectReason::NotInParty));
    // A party member who does not lead may be given a path (ADR-0014
    // decision 3), but not steered.
    world.set_test_party(player(), vec![player(), creature]);
    let (e, _) = world.step(&[cmd(2, steer(creature, NORTH, Gait::Run))]);
    assert_eq!(only_result(&e), rejected(RejectReason::NotLeader));
    let (e, _) = world.step(&[cmd(3, steer(creature, NORTH, Gait::Stop))]);
    assert_eq!(only_result(&e), rejected(RejectReason::NotLeader));
    let (e, _) = world.step(&[cmd(4, move_intent(creature, 9_000, 2_000))]);
    assert_eq!(only_result(&e), ACCEPTED);
    // A leader change ends the old leader's steer.
    let (e, _) = world.step(&[cmd(5, steer(player(), NORTH, Gait::Run))]);
    assert_eq!(only_result(&e), ACCEPTED);
    // (The test hook runs between steps, so its `SteerStopped` event is not
    // delivered; the counter records it.)
    world.set_test_party(creature, vec![player(), creature]);
    assert_eq!(world.locomotion(player()), Some(&Locomotion::Idle));
    assert_eq!(
        world.control_stats().steer_stops.get("leader_changed"),
        Some(&1)
    );
}

/// The queued half of two open questions (Medium and Low confidence): moving
/// clears queued attacks and powers. A steer cancels every queued action
/// that has not started, and a started one unless its kind is committed;
/// no present kind is committed. Nothing here says what happens to a
/// started attack or cast: that is the open part, decided by
/// the combat ADR.
#[test]
fn steer_cancels_queued_actions_that_have_not_started() {
    let body = vec![d(
        "AssignCommand",
        vec![
            call("GetFirstPC", vec![]),
            act(vec![
                d("ActionWait", vec![E::F(10.0)]),
                d("ActionWait", vec![E::F(5.0)]),
                d(
                    "ActionDoCommand",
                    vec![act(vec![d("PrintString", vec![s("ran")])])],
                ),
            ]),
        ],
    )];
    let mut world = load(&module(Some(body)));
    world.step(&[]);
    world.step(&[]);
    let queue = &world.scripts().unwrap().objects[&player()].actions;
    assert_eq!(queue.len(), 3);
    assert!(queue[0].started, "the front wait has begun");
    assert!(!queue[1].started && !queue[2].started);
    let (e, _) = world.step(&[cmd(1, steer(player(), NORTH, Gait::Run))]);
    assert_eq!(only_result(&e), ACCEPTED);
    assert_eq!(queue_len(&world, player()), 0);
    assert_eq!(world.script_stats().unwrap().actions_cancelled_by_steer, 3);
    idle(&mut world, 1_000);
    assert!(world.scripts().unwrap().log.is_empty());
    // A Stop cancels nothing and queues survive a Stop.
    let (e, _) = world.step(&[cmd(2, steer(player(), NORTH, Gait::Stop))]);
    assert_eq!(only_result(&e), ACCEPTED);
    assert_eq!(world.script_stats().unwrap().actions_cancelled_by_steer, 3);
}

/// `Action::is_committed()` is false for every kind other than an attack
/// (ADR-0015 decision 3). The combat ADR (ADR-0022) makes an attack
/// committed while one of its rounds is in progress (see `tests/combat.rs`); the exhaustive match below stops compiling when a
/// kind is added, so the new kind must declare its commitment here.
#[test]
fn no_present_action_kind_is_committed() {
    let body = vec![d(
        "AssignCommand",
        vec![
            tag("SYN_CREATURE"),
            act(vec![
                d("ActionDoCommand", vec![act(vec![])]),
                d("ActionWait", vec![E::F(1.0)]),
                d(
                    "ActionMoveToObject",
                    vec![
                        call("GetWaypointByTag", vec![s("SYN_WP")]),
                        E::I(0),
                        E::F(1.0),
                    ],
                ),
                d(
                    "ActionJumpToObject",
                    vec![call("GetWaypointByTag", vec![s("SYN_WP")])],
                ),
                d("ActionPlayAnimation", vec![E::I(0), E::F(1.0), E::F(1.0)]),
                d("ActionStartConversation", vec![call("GetFirstPC", vec![])]),
                d("ActionPauseConversation", vec![]),
                d("ActionOpenDoor", vec![tag("SYN_DOOR")]),
                d("ActionRandomWalk", vec![]),
            ]),
        ],
    )];
    let mut world = load(&module(Some(body)));
    world.step(&[]);
    let queue = &world.scripts().unwrap().objects[&ent(h::CREATURE)].actions;
    let mut kinds = BTreeSet::new();
    for q in queue {
        let kind = match &q.action {
            Action::DoCommand(_) => "do_command",
            Action::Wait { .. } => "wait",
            Action::MoveTo { .. } => "move_to",
            Action::MoveAway { .. } => "move_away",
            Action::JumpTo { .. } => "jump_to",
            Action::Animate { .. } => "animate",
            Action::StartConversation { .. } => "start_conversation",
            Action::PauseConversation(_) => "pause_conversation",
            Action::Interact(_) => "interact",
            Action::Item(_) => "item",
            // Committed while a combat round is in progress
            // (ADR-0022): pinned by `tests/combat.rs`; not queued here.
            Action::Attack(_) => "attack",
            // Committed once started (ADR-0028): pinned by
            // `tests/powers.rs`; not queued here.
            Action::Cast(_) => "cast",
            // Never committed; stops when anything is queued behind it
            // (ADR-0012 amendment 11).
            Action::RandomWalk(_) => "random_walk",
            // Never committed: queued by puppets only.
            Action::FollowOwner(_) => "follow_owner",
            // Never committed: not queued by this script.
            Action::FollowObject(_) => "follow_object",
            Action::Quick(_) => "quick",
            // Never committed (ADR-0042): not queued by this script.
            Action::Skill(_) => "skill",
        };
        kinds.insert(kind);
        assert!(!q.action.is_committed(), "{kind}");
        assert!(steer_cancels(q), "{kind} not started");
        let mut started = q.clone();
        started.started = true;
        assert!(steer_cancels(&started), "{kind} started");
    }
    assert_eq!(kinds.len(), 9, "{kinds:?}");
}

/// The non-instant turn (Medium-High) at the
/// provisional `STEER_TURN_UNITS_PER_TICK` (ADR-0015 decision 3; open): along the shorter arc, never overshooting. ADR-0015 says
/// a half turn takes 20 ticks: 1,638.4 units per tick is rounded down to
/// 1,638, so 20 ticks turn 32,760 units and the 21st completes the half
/// turn (ADR-0015 amendment 1).
#[test]
fn steer_turns_facing_toward_the_heading_at_the_turn_rate() {
    assert_eq!(STEER_TURN_UNITS_PER_TICK, 1_638);
    let mut world = load(&module(None));
    assert_eq!(facing(&world.snapshot(), player()), Facing(0));
    let mut snap = world.step(&[cmd(1, steer(player(), SOUTH, Gait::Run))]).1;
    // An exact half turn goes clockwise.
    assert_eq!(facing(&snap, player()), Facing(63_898));
    for _ in 1..20 {
        snap = world.step(&[]).1;
    }
    assert_eq!(facing(&snap, player()), Facing(32_776), "after 20 ticks");
    snap = world.step(&[]).1;
    assert_eq!(
        facing(&snap, player()),
        Facing(SOUTH),
        "the 21st completes it"
    );
    snap = world.step(&[]).1;
    assert_eq!(facing(&snap, player()), Facing(SOUTH), "no overshoot");
    // From south to 5,000 the shorter arc is clockwise: 27,768 units, 17
    // ticks, the last one partial.
    snap = world.step(&[cmd(2, steer(player(), 5_000, Gait::Run))]).1;
    assert_eq!(facing(&snap, player()), Facing(SOUTH - 1_638));
    for _ in 1..16 {
        snap = world.step(&[]).1;
    }
    assert_eq!(facing(&snap, player()), Facing(SOUTH - 16 * 1_638));
    snap = world.step(&[]).1;
    assert_eq!(facing(&snap, player()), Facing(5_000));
}

/// The step follows the heading from the first tick, so no position
/// depends on the provisional turn rate (ADR-0015 decision 3; open).
#[test]
fn steer_position_does_not_depend_on_turn_rate() {
    let script = route_to_trigger();
    let run = |rate: u32| {
        let mut world = load(&module(None));
        world.set_steer_turn_rate(rate);
        let mut positions = Vec::new();
        let mut facings = Vec::new();
        let mut crossings = Vec::new();
        for tick in 1..=200_u64 {
            let batch: Vec<Command> = script
                .iter()
                .filter(|c| c.0 == tick)
                .map(|c| c.1.clone())
                .collect();
            let (e, snap) = world.step(&batch);
            positions.push(pos(&snap, player()));
            facings.push(facing(&snap, player()));
            crossings.extend(e.into_iter().filter(|e| {
                matches!(
                    e,
                    CoreEvent::TriggerEntered { .. } | CoreEvent::TriggerExited { .. }
                )
            }));
        }
        (positions, facings, crossings)
    };
    let (pa, fa, ca) = run(STEER_TURN_UNITS_PER_TICK);
    let (pb, fb, cb) = run(65_536);
    assert_eq!(pa, pb);
    assert_eq!(ca, cb);
    assert!(!ca.is_empty());
    assert_ne!(
        fa, fb,
        "the facings do differ, so the comparison means something"
    );
}

/// North to y = 3.5 m (round the wall), east to x = 5 m, then south into the
/// trigger polygon (x 4.5..5.5 m, y 1..2 m).
fn route_to_trigger() -> Vec<(u64, Command)> {
    vec![
        (1, cmd(1, steer(player(), NORTH, Gait::Run))),
        (41, cmd(2, steer(player(), EAST, Gait::Run))),
        (101, cmd(3, steer(player(), SOUTH, Gait::Run))),
        (126, cmd(4, steer(player(), SOUTH, Gait::Stop))),
    ]
}

#[test]
fn later_steer_in_a_batch_supersedes() {
    let mut world = load(&module(None));
    let (e, _) = world.step(&[
        cmd(1, steer(player(), NORTH, Gait::Run)),
        cmd(2, move_intent(ent(99), 0, 0)),
        cmd(3, steer(player(), EAST, Gait::Walk)),
        // A rejected later steer does not supersede.
        cmd(4, steer(ent(h::CREATURE), WEST, Gait::Run)),
    ]);
    assert_eq!(
        results(&e),
        [
            (CommandId(1), CommandOutcome::Superseded),
            (CommandId(2), rejected(RejectReason::UnknownEntity)),
            (CommandId(3), ACCEPTED),
            (CommandId(4), rejected(RejectReason::NotInParty)),
        ]
    );
    assert_eq!(
        world.locomotion(player()),
        Some(&Locomotion::Steer {
            heading: Facing(EAST),
            gait: Gait::Walk
        })
    );
}

/// The slide (Medium-High: the character slides along
/// walls rather than stopping); single-pass (ADR-0015 section 4, following
/// reone; open).
#[test]
fn steer_slides_once_along_a_wall() {
    let mesh = grid_mesh(4, 4, &|x, _| x == 2, &no_jitter);
    let r = mesh.resolve_step([1_950, 1_100, 0], 75, 40).unwrap();
    // Clipped at x = 2 m at (2000, 1126), the rest (25, 14) projected on
    // the wall: (0, 14).
    assert_eq!(r.end, [2_000, 1_140, 0]);
    assert_eq!(r.blocks, 1);
    // In the world: north-west from the entry slides north along x = 0.
    let mut world = load(&module(None));
    let nw = cotoroid_core::angle::facing_from_direction(-1, 1).unwrap();
    world.step(&[cmd(1, steer(player(), nw.0, Gait::Run))]);
    let mut last = pos(&world.snapshot(), player());
    for _ in 0..20 {
        let (_, s) = world.step(&[]);
        let p = pos(&s, player());
        assert!(p.y_mm > last.y_mm, "keeps sliding north");
        last = p;
    }
    assert_eq!(last.x_mm, 0);
    assert!(world.control_stats().steer_slides > 0);
    assert!(matches!(
        world.locomotion(player()),
        Some(Locomotion::Steer { .. })
    ));
}

/// An inside corner: the slide along the first wall meets the second, which
/// stops the step there (single slide; open).
#[test]
fn steer_stops_on_a_second_block_in_a_corner() {
    let mesh = grid_mesh(4, 4, &|x, y| x == 2 || y == 3, &no_jitter);
    let r = mesh.resolve_step([1_950, 2_960, 0], 60, 70).unwrap();
    // First block: the top wall at (1984, 3000); the rest (26, 30) slides
    // as (26, 0) and meets the side wall at x = 2 m.
    assert_eq!(r.end, [2_000, 3_000, 0]);
    assert_eq!(r.blocks, 2);
    // In the world: south-west from the entry ends in the room's corner and
    // stays there with the intent kept.
    let mut world = load(&module(None));
    let sw = cotoroid_core::angle::facing_from_direction(-1, -1).unwrap();
    world.step(&[cmd(1, steer(player(), sw.0, Gait::Run))]);
    idle(&mut world, 30);
    let p = pos(&world.snapshot(), player());
    assert_eq!((p.x_mm, p.y_mm), (0, 0));
    assert!(matches!(
        world.locomotion(player()),
        Some(Locomotion::Steer { .. })
    ));
}

#[test]
fn steer_against_a_wall_keeps_the_intent() {
    let mut world = load(&module(None));
    let (e, _) = world.step(&[cmd(1, steer(player(), WEST, Gait::Run))]);
    assert_eq!(only_result(&e), ACCEPTED);
    let events = idle(&mut world, 30);
    assert_eq!(pos(&world.snapshot(), player()).x_mm, 0);
    assert!(steers_of(&events).is_empty(), "holding still is not a stop");
    assert!(matches!(
        world.locomotion(player()),
        Some(Locomotion::Steer { .. })
    ));
    let moved_late = events
        .iter()
        .any(|e| matches!(e, CoreEvent::EntityMoved { tick, .. } if tick.0 > 20));
    assert!(!moved_late, "pressed against the wall it does not move");
    // Turning away moves again.
    let (_, snap) = world.step(&[cmd(2, steer(player(), NORTH, Gait::Run))]);
    assert_eq!(pos(&snap, player()).y_mm, 575);
}

#[test]
fn triggers_fire_while_steering() {
    let mut world = load(&module(None));
    let script = route_to_trigger();
    let mut events = Vec::new();
    for tick in 1..=140_u64 {
        let batch: Vec<Command> = script
            .iter()
            .filter(|c| c.0 == tick)
            .map(|c| c.1.clone())
            .collect();
        events.extend(world.step(&batch).0);
    }
    let entered: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::TriggerEntered {
                trigger, entity, ..
            } => Some((*trigger, *entity)),
            _ => None,
        })
        .collect();
    assert!(
        entered.contains(&(ent(h::TRIGGER), player())),
        "{entered:?}"
    );
    let p = pos(&world.snapshot(), player());
    assert!((4_500..=5_500).contains(&p.x_mm) && (1_000..=2_000).contains(&p.y_mm));
}

/// `ActionMoveToObject` on the player toward the far waypoint.
fn player_walks_to_waypoint() -> Vec<St> {
    vec![d(
        "AssignCommand",
        vec![
            call("GetFirstPC", vec![]),
            act(vec![d(
                "ActionMoveToObject",
                vec![
                    call("GetWaypointByTag", vec![s("SYN_WP")]),
                    E::I(0),
                    E::F(0.5),
                ],
            )]),
        ],
    )]
}

#[test]
fn move_to_interrupted_by_a_player_command_reports_interruption() {
    let m = module(Some(player_walks_to_waypoint()));
    // Undisturbed: it arrives.
    let mut world = load(&m);
    idle(&mut world, 600);
    let stats = world.script_stats().unwrap();
    assert_eq!((stats.moves_arrived, stats.moves_interrupted), (1, 0));
    // A MoveIntent, or a steer, interrupts it.
    for body in [
        move_intent(player(), 1_500, 1_500),
        steer(player(), NORTH, Gait::Run),
    ] {
        let mut world = load(&m);
        idle(&mut world, 10);
        assert!(matches!(
            world.locomotion(player()),
            Some(Locomotion::Path { .. })
        ));
        let (e, _) = world.step(&[cmd(1, body.clone())]);
        assert_eq!(only_result(&e), ACCEPTED);
        idle(&mut world, 600);
        let stats = world.script_stats().unwrap();
        assert_eq!(
            (stats.moves_arrived, stats.moves_interrupted),
            (0, 1),
            "{body:?}"
        );
        assert_eq!(queue_len(&world, player()), 0);
    }
    // A teleport interrupts it too (a script's JumpToObject).
    let mut body = player_walks_to_waypoint();
    body.push(d(
        "DelayCommand",
        vec![
            E::F(0.2),
            act(vec![d(
                "AssignCommand",
                vec![
                    call("GetFirstPC", vec![]),
                    act(vec![d("JumpToObject", vec![tag("SYN_PLC")])]),
                ],
            )]),
        ],
    ));
    let mut world = load(&module(Some(body)));
    idle(&mut world, 30);
    assert_eq!(world.script_stats().unwrap().moves_interrupted, 1);
}

#[test]
fn action_ids_are_unique_and_increasing() {
    let queue_two = |target: scripts_common::E| {
        d(
            "AssignCommand",
            vec![
                target,
                act(vec![
                    d("ActionWait", vec![E::F(100.0)]),
                    d("ActionWait", vec![E::F(100.0)]),
                ]),
            ],
        )
    };
    let body = vec![
        queue_two(call("GetFirstPC", vec![])),
        queue_two(tag("SYN_CREATURE")),
        d(
            "DelayCommand",
            vec![E::F(0.5), act(vec![queue_two(call("GetFirstPC", vec![]))])],
        ),
    ];
    let mut world = load(&module(Some(body)));
    assert_eq!(world.last_action_id().0, 0);
    world.step(&[]);
    let ids = |w: &World| -> Vec<(EntityId, u64)> {
        w.scripts()
            .unwrap()
            .objects
            .iter()
            .flat_map(|(id, o)| o.actions.iter().map(move |q| (*id, q.id.0)))
            .collect()
    };
    assert_eq!(
        ids(&world),
        [
            (player(), 1),
            (player(), 2),
            (ent(h::CREATURE), 3),
            (ent(h::CREATURE), 4)
        ]
    );
    idle(&mut world, 40);
    let all: Vec<u64> = ids(&world).into_iter().map(|x| x.1).collect();
    assert_eq!(all, [1, 2, 5, 6, 3, 4]);
    assert_eq!(world.last_action_id().0, 6);
    let unique: BTreeSet<u64> = all.iter().copied().collect();
    assert_eq!(unique.len(), all.len());
}

#[test]
fn steering_is_deterministic_across_clones() {
    let script: Vec<(u64, Command)> = vec![
        (1, cmd(1, steer(player(), 60_000, Gait::Run))),
        (30, cmd(2, steer(player(), 20_000, Gait::Walk))),
        (31, cmd(3, steer(player(), 21_000, Gait::Run))),
        (80, cmd(4, move_intent(player(), 2_500, 3_500))),
        (90, cmd(5, steer(player(), 40_000, Gait::Run))),
        (150, cmd(6, steer(player(), 0, Gait::Stop))),
    ];
    let batch = |tick: u64| -> Vec<Command> {
        script
            .iter()
            .filter(|c| c.0 == tick)
            .map(|c| c.1.clone())
            .collect()
    };
    let m = module(None);
    let mut a = load(&m);
    let mut ev_a = Vec::new();
    for tick in 1..=60 {
        ev_a.extend(a.step(&batch(tick)).0);
    }
    let mut b = a.clone();
    let mut ev_b = ev_a.clone();
    for tick in 61..=200 {
        ev_a.extend(a.step(&batch(tick)).0);
        ev_b.extend(b.step(&batch(tick)).0);
    }
    assert_eq!(ev_a, ev_b);
    assert_eq!(a.snapshot(), b.snapshot());
    let mut c = load(&m);
    let mut ev_c = Vec::new();
    for tick in 1..=200 {
        ev_c.extend(c.step(&batch(tick)).0);
    }
    assert_eq!(
        determinism_hash(&ev_a, &a.snapshot()).unwrap(),
        determinism_hash(&ev_c, &c.snapshot()).unwrap()
    );
    assert!(
        steers_of(&ev_a)
            .iter()
            .any(|s| s.2 == SteerStopReason::MoveIntent)
    );
}

fn arb_jittered_mesh() -> impl Strategy<Value = (u32, u32, Vec<bool>, Vec<(i32, i32)>)> {
    (2_u32..7, 2_u32..7).prop_flat_map(|(w, h)| {
        (
            Just(w),
            Just(h),
            proptest::collection::vec(proptest::bool::weighted(0.25), (w * h) as usize),
            proptest::collection::vec(
                (-150_i32..=150, -150_i32..=150),
                ((w + 1) * (h + 1)) as usize,
            ),
        )
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(192))]

    /// Every steering step ends on a walkable face, is not longer than the
    /// step plus the slide's inward nudge, and never panics, on random
    /// meshes with oblique edges and random headings.
    #[test]
    fn steer_never_leaves_the_walkable_mesh(
        (w, h, blocked, jitter) in arb_jittered_mesh(),
        start_face in 0_usize..64,
        headings in proptest::collection::vec((any::<u16>(), any::<bool>(), 1_u8..20), 1..12),
    ) {
        let mesh = grid_mesh(
            w,
            h,
            &|x, y| blocked[(y * w + x) as usize],
            &|i| jitter[i as usize],
        );
        let walkable: Vec<u32> = (0..mesh.face_count() as u32)
            .filter(|f| mesh.face_class(*f) == Some(cotoroid_protocol::FaceClass::Walkable))
            .collect();
        prop_assume!(!walkable.is_empty());
        let f = walkable[start_face % walkable.len()];
        let c = mesh.face_corners(f).unwrap();
        let mut p = [
            (c[0][0] + c[1][0] + c[2][0]) / 3,
            (c[0][1] + c[1][1] + c[2][1]) / 3,
            0,
        ];
        prop_assume!(mesh.locate_walkable(p).is_some());
        for (heading, walk, ticks) in headings {
            let speed = if walk { PLAYER_WALK_MM_PER_TICK } else { PLAYER_SPEED_MM_PER_TICK };
            let (dx, dy) = heading_step(Facing(heading), speed);
            for _ in 0..ticks {
                let r = mesh.resolve_step(p, dx, dy);
                prop_assert!(r.is_some(), "start {p:?} lost the mesh");
                let r = r.unwrap();
                prop_assert!(mesh.locate_walkable(r.end).is_some(), "{p:?} -> {:?} off mesh", r.end);
                let (mx, my) = (i64::from(r.end[0] - p[0]), i64::from(r.end[1] - p[1]));
                prop_assert!(mx * mx + my * my <= (speed + 3) * (speed + 3), "step {mx},{my}");
                p = r.end;
            }
        }
    }

    /// The same on the synthetic module through the world: random steers
    /// keep the player on the walkmesh.
    #[test]
    fn steered_player_stays_on_the_module_walkmesh(
        steers in proptest::collection::vec((any::<u16>(), 0_u8..3, 1_u64..40), 1..10),
    ) {
        let mut world = load(&module(None));
        let mut id = 0;
        for (heading, gait, ticks) in steers {
            id += 1;
            let gait = [Gait::Stop, Gait::Walk, Gait::Run][usize::from(gait)];
            world.step(&[cmd(id, steer(player(), heading, gait))]);
            for _ in 0..ticks {
                let (_, snap) = world.step(&[]);
                let p = pos(&snap, player());
                let on = world
                    .walkmesh()
                    .unwrap()
                    .locate_walkable([p.x_mm as i32, p.y_mm as i32, p.z_mm as i32]);
                prop_assert!(on.is_some(), "{p:?}");
            }
        }
    }
}

// ---- the start-up ramp (45b) -----------------------------------------

/// The run step of every tick of a steer, from rest.
fn run_steps(world: &mut World, ticks: usize) -> Vec<i64> {
    let mut last = pos(&world.snapshot(), player()).y_mm;
    let mut steps = Vec::new();
    for tick in 0..ticks {
        let commands = if tick == 0 {
            vec![cmd(100, steer(player(), NORTH, Gait::Run))]
        } else {
            Vec::new()
        };
        let y = pos(&world.step(&commands).1, player()).y_mm;
        steps.push(y - last);
        last = y;
    }
    steps
}

#[test]
fn a_steer_rises_linearly_to_full_speed_over_the_ramp() {
    let mut world = load(&module(None));
    let steps = run_steps(&mut world, 16);
    let n = usize::from(cotoroid_core::START_UP_RAMP_TICKS);
    let expected: Vec<i64> = (0..16)
        .map(|k| ramped_speed(PLAYER_SPEED_MM_PER_TICK, u8::try_from(k).unwrap()))
        .collect();
    assert_eq!(steps, expected);
    assert_eq!(steps[0], 7, "1/12 of 75 mm, rounded up");
    assert_eq!(steps[n - 1], PLAYER_SPEED_MM_PER_TICK);
    assert!(steps.windows(2).all(|w| w[0] <= w[1]), "never slows down");
    assert!(steps[n..].iter().all(|s| *s == PLAYER_SPEED_MM_PER_TICK));
}

#[test]
fn the_ramp_restarts_after_a_stop_and_does_not_after_a_turn() {
    let mut world = load(&module(None));
    run_steps(&mut world, 20);
    // Turning to another heading keeps the speed.
    let y0 = pos(&world.snapshot(), player()).y_mm;
    let x0 = pos(&world.snapshot(), player()).x_mm;
    let turned = pos(
        &world
            .step(&[cmd(101, steer(player(), 16_384, Gait::Run))])
            .1,
        player(),
    );
    assert!(
        (turned.x_mm - x0).abs() + (turned.y_mm - y0).abs() > 40,
        "a turn does not start over from rest: {turned:?}"
    );
    // A stop does.
    world.step(&[cmd(102, steer(player(), NORTH, Gait::Stop))]);
    world.step(&[]);
    let before = pos(&world.snapshot(), player());
    let after = pos(
        &world.step(&[cmd(103, steer(player(), NORTH, Gait::Run))]).1,
        player(),
    );
    assert_eq!(
        after.y_mm - before.y_mm,
        ramped_speed(PLAYER_SPEED_MM_PER_TICK, 0)
    );
}
