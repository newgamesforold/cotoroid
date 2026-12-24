// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! `ActionRandomWalk` (ADR-0012 amendment 11, `specs/scheduler.md` section
//! 18) on the synthetic module with hand-assembled scripts. Nothing here
//! comes from game content.

use crate::perception_common;
use crate::scripts_common;

use std::collections::BTreeSet;

use cotoroid_core::script::{
    Action, ScriptConfig, ScriptMode, WALK_HALF_RANGE_MM, WALK_PAUSE_TICKS,
};
use cotoroid_core::{LoadedModule, World, determinism_hash};
use cotoroid_protocol::{EntityId, Gait, Position};
use perception_common::{by_tag, load, module};
use scripts_common::{E, St, TestModule, act, call, d, s};

fn creature() -> E {
    call("GetObjectByTag", vec![s("SYN_CREATURE")])
}

/// Queues `actions` on the synthetic creature from the module-load script.
fn assign(actions: Vec<St>) -> St {
    d("AssignCommand", vec![creature(), act(actions)])
}

fn started(body: Vec<St>) -> LoadedModule {
    let mut m: TestModule = module();
    m.script("t_walk", body);
    m.on_module_load("t_walk");
    load(&m)
}

fn walker() -> LoadedModule {
    started(vec![assign(vec![d("ActionRandomWalk", vec![])])])
}

fn pos(world: &World, id: EntityId) -> Position {
    world.placement(id).expect("placed").0
}

fn front_target(world: &World, id: EntityId) -> Option<Position> {
    match world.scripts()?.objects.get(&id)?.actions.front() {
        Some(q) => match &q.action {
            Action::RandomWalk(rw) => rw.target,
            _ => None,
        },
        None => None,
    }
}

fn queue_len(world: &World, id: EntityId) -> usize {
    world.scripts().unwrap().objects[&id].actions.len()
}

#[test]
fn a_random_walk_strolls_leg_after_leg_to_points_near_the_creature() {
    let mut loaded = walker();
    let w = &mut loaded.world;
    let me = by_tag(w, "SYN_CREATURE");
    let home = pos(w, me);
    let mut places = BTreeSet::new();
    let mut last_target = None;
    let mut checked = 0;
    for _ in 0..4_000 {
        let before = pos(w, me);
        w.step(&[]);
        let p = pos(w, me);
        places.insert((p.x_mm, p.y_mm));
        let target = front_target(w, me);
        if target != last_target
            && let Some(t) = target
        {
            // Every leg lies within 7 m of home on each
            // horizontal axis, whichever way the creature has wandered.
            assert!(
                (t.x_mm - home.x_mm).abs() <= WALK_HALF_RANGE_MM
                    && (t.y_mm - home.y_mm).abs() <= WALK_HALF_RANGE_MM,
                "leg to {t:?} from {before:?}, home {home:?}"
            );
            checked += 1;
        }
        last_target = target;
    }
    assert!(checked >= 3, "only {checked} legs in 4000 ticks");
    assert!(places.len() > 50, "the creature moved");
    let stats = w.objects_stats();
    assert_eq!(stats.random_walk_queued, 1);
    assert_eq!(stats.random_walk_redundant, 0);
    assert_eq!(stats.random_walk_legs_started, checked);
    assert!(stats.random_walk_legs_arrived >= 1);
    assert_eq!(stats.random_walk_yielded, 0);
    // The stroll never completes by itself.
    assert_eq!(queue_len(w, me), 1);
}

#[test]
fn a_random_walk_stays_on_the_walkable_mesh_and_every_leg_has_a_path() {
    let mut loaded = walker();
    let w = &mut loaded.world;
    let me = by_tag(w, "SYN_CREATURE");
    for _ in 0..4_000 {
        w.step(&[]);
        let p = pos(w, me);
        let mesh = w.walkmesh().expect("the synthetic module has a walkmesh");
        assert!(
            mesh.snap([
                i32::try_from(p.x_mm).unwrap(),
                i32::try_from(p.y_mm).unwrap(),
                i32::try_from(p.z_mm).unwrap()
            ])
            .is_some(),
            "off the walkmesh at {p:?}"
        );
    }
    let stats = w.objects_stats();
    assert!(stats.random_walk_legs_started >= 3);
    // A leg is only started when a path to its point was planned, and the
    // follower walks it: legs end at their point unless a blocker held them.
    assert!(stats.random_walk_legs_arrived * 2 >= stats.random_walk_legs_ended);
}

#[test]
fn a_leg_starts_three_seconds_after_the_last() {
    let mut loaded = walker();
    let w = &mut loaded.world;
    let me = by_tag(w, "SYN_CREATURE");
    // The first leg starts in the first stepped tick.
    let mut started_at = Vec::new();
    let mut ended_at = Vec::new();
    let mut last = None;
    for _ in 0..4_000 {
        w.step(&[]);
        let t = front_target(w, me);
        let tick = w.tick().0;
        match (last, t) {
            (None, Some(_)) => started_at.push(tick),
            (Some(_), None) => ended_at.push(tick),
            (Some(a), Some(b)) if a != b => {
                started_at.push(tick);
                ended_at.push(tick);
            }
            _ => {}
        }
        last = t;
    }
    assert!(started_at.len() >= 3, "{started_at:?}");
    // A leg that found no reachable point waits for a second pause, so a
    // longer gap needs an unplannable leg.
    let mut long = 0;
    for (end, next) in ended_at.iter().zip(started_at.iter().skip(1)) {
        let gap = next - end;
        assert!(gap >= u64::from(WALK_PAUSE_TICKS), "pause of {gap} ticks");
        long += u64::from(gap > u64::from(WALK_PAUSE_TICKS) + 1);
    }
    assert!(long <= w.objects_stats().random_walk_legs_unplannable);
}

#[test]
fn the_walk_is_a_function_of_the_seed() {
    let hashes = |mut loaded: LoadedModule| -> Vec<String> {
        (0..2_500)
            .map(|_| {
                let (events, snapshot) = loaded.world.step(&[]);
                determinism_hash(&events, &snapshot).expect("hash")
            })
            .collect()
    };
    let a = hashes(walker());
    let b = hashes(walker());
    assert_eq!(a, b, "the same module and seed give the same run");
    // Another seed walks elsewhere.
    let mut m = module();
    m.script("t_walk", vec![assign(vec![d("ActionRandomWalk", vec![])])]);
    m.on_module_load("t_walk");
    let other = m.load_seeded(
        ScriptConfig {
            mode: ScriptMode::Strict,
            ..ScriptConfig::default()
        },
        99,
    );
    let c = hashes(other);
    assert_ne!(a, c, "another seed takes other legs");
}

#[test]
fn the_walk_has_a_stream_of_its_own() {
    // A creature that strolls moves neither the scripts' random stream nor
    // the movement stream, and a world in which nothing walks never makes
    // the walk stream.
    let still = started(vec![]);
    let walking = walker();
    let (mut still, mut walking) = (still.world, walking.world);
    assert_eq!(still.random_walk_stream_position(), 0);
    for _ in 0..1_500 {
        still.step(&[]);
        walking.step(&[]);
    }
    assert_eq!(still.random_walk_stream_position(), 0);
    assert!(walking.random_walk_stream_position() > 0);
    assert_eq!(still.script_rng_probe(), walking.script_rng_probe());
    assert_eq!(still.rng_probe(), walking.rng_probe());
}

#[test]
fn clear_all_actions_ends_the_walk_where_the_creature_stands() {
    let mut loaded = started(vec![
        assign(vec![d("ActionRandomWalk", vec![])]),
        d(
            "DelayCommand",
            vec![
                E::F(12.0),
                act(vec![d(
                    "AssignCommand",
                    vec![creature(), act(vec![d("ClearAllActions", vec![])])],
                )]),
            ],
        ),
    ]);
    let w = &mut loaded.world;
    let me = by_tag(w, "SYN_CREATURE");
    let mut moved = false;
    for _ in 0..800 {
        let before = pos(w, me);
        w.step(&[]);
        moved |= pos(w, me) != before;
    }
    assert!(moved, "it walked before the clear");
    assert_eq!(queue_len(w, me), 0, "ClearAllActions removed the walk");
    let at = pos(w, me);
    for _ in 0..600 {
        w.step(&[]);
    }
    assert_eq!(pos(w, me), at, "it stands still afterwards");
    assert_eq!(w.objects_stats().random_walk_yielded, 0);
}

/// An action queued after a random walk is discarded the next
/// time the walk runs and never runs, whether the creature is on a leg or in
/// a pause.
#[test]
fn an_action_queued_behind_a_walk_is_discarded_and_never_runs() {
    let mut loaded = started(vec![
        assign(vec![d("ActionRandomWalk", vec![])]),
        d(
            "DelayCommand",
            vec![
                E::F(7.0),
                act(vec![d(
                    "AssignCommand",
                    vec![
                        creature(),
                        act(vec![d(
                            "ActionDoCommand",
                            vec![act(vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(7)])])],
                        )]),
                    ],
                )]),
            ],
        ),
    ]);
    let w = &mut loaded.world;
    let me = by_tag(w, "SYN_CREATURE");
    for _ in 0..2_500 {
        w.step(&[]);
        assert!(queue_len(w, me) <= 2, "the queue never keeps a backlog");
    }
    assert_eq!(queue_len(w, me), 1, "only the walk is left");
    assert!(matches!(
        w.scripts().unwrap().objects[&me]
            .actions
            .front()
            .unwrap()
            .action,
        Action::RandomWalk(_)
    ));
    assert_ne!(
        w.scripts().unwrap().globals.numbers.get("syn_num").copied(),
        Some(7),
        "the command behind the walk never ran"
    );
    let stats = w.objects_stats();
    assert_eq!(stats.random_walk_behind["do_command"], 1);
    assert_eq!(stats.random_walk_yielded, 0, "the walk itself goes on");
    assert!(stats.random_walk_legs_started >= 2, "and keeps strolling");
}

/// The shape of the Taris idle runs, `ActionRandomWalk`
/// followed by `ActionDoCommand`, no longer ends after one leg.
#[test]
fn a_walk_with_a_command_behind_it_keeps_strolling() {
    let mut loaded = started(vec![assign(vec![
        d("ActionRandomWalk", vec![]),
        d(
            "ActionDoCommand",
            vec![act(vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(7)])])],
        ),
    ])]);
    let w = &mut loaded.world;
    let me = by_tag(w, "SYN_CREATURE");
    for _ in 0..2_500 {
        w.step(&[]);
    }
    assert_eq!(queue_len(w, me), 1);
    assert_ne!(
        w.scripts().unwrap().globals.numbers.get("syn_num").copied(),
        Some(7)
    );
    let stats = w.objects_stats();
    assert!(stats.random_walk_legs_started >= 2);
    assert_eq!(stats.random_walk_yielded, 0);
    assert_eq!(stats.random_walk_behind["do_command"], 1);
}

/// A leg is a walk, not a run.
#[test]
fn a_leg_is_walked_not_run() {
    let mut loaded = walker();
    let w = &mut loaded.world;
    let me = by_tag(w, "SYN_CREATURE");
    let mut walked = false;
    for _ in 0..600 {
        let (_, snap) = w.step(&[]);
        if let Some(g) = snap
            .entities
            .iter()
            .find(|e| e.id == me)
            .and_then(|e| e.gait)
        {
            assert_ne!(g, Gait::Run, "never runs");
            walked |= g == Gait::Walk;
        }
    }
    assert!(walked, "a leg was walked");
}

/// The home is the position at the call, not where the
/// creature drifted to: after many legs every target is still around it.
#[test]
fn the_home_is_where_the_walk_was_issued() {
    let mut loaded = walker();
    let w = &mut loaded.world;
    let me = by_tag(w, "SYN_CREATURE");
    let home = pos(w, me);
    w.step(&[]);
    match &w.scripts().unwrap().objects[&me]
        .actions
        .front()
        .unwrap()
        .action
    {
        Action::RandomWalk(rw) => assert_eq!(rw.home, Some(home)),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_second_random_walk_behind_a_random_walk_adds_nothing() {
    let mut loaded = started(vec![assign(vec![
        d("ActionRandomWalk", vec![]),
        d("ActionRandomWalk", vec![]),
        d("ActionRandomWalk", vec![]),
    ])]);
    let w = &mut loaded.world;
    let me = by_tag(w, "SYN_CREATURE");
    w.step(&[]);
    assert_eq!(queue_len(w, me), 1);
    let stats = w.objects_stats();
    assert_eq!(stats.random_walk_queued, 3);
    assert_eq!(stats.random_walk_redundant, 2);
}

#[test]
fn a_walk_queued_after_another_action_runs_when_it_reaches_the_front() {
    let mut loaded = started(vec![assign(vec![
        d("ActionWait", vec![E::F(2.0)]),
        d("ActionRandomWalk", vec![]),
    ])]);
    let w = &mut loaded.world;
    let me = by_tag(w, "SYN_CREATURE");
    let start = pos(w, me);
    for _ in 0..100 {
        w.step(&[]);
    }
    assert_eq!(pos(w, me), start, "waiting for 2 s first");
    assert_eq!(queue_len(w, me), 2);
    for _ in 0..200 {
        w.step(&[]);
    }
    assert_ne!(pos(w, me), start, "then walking");
    assert_eq!(queue_len(w, me), 1);
}

#[test]
fn the_walk_shows_as_a_move_to_the_current_action_query() {
    let mut loaded = walker();
    let w = &mut loaded.world;
    let me = by_tag(w, "SYN_CREATURE");
    w.step(&[]);
    w.step(&[]);
    let view = w
        .character_status_view(me)
        .and_then(|v| v.current_action)
        .expect("an action");
    assert_eq!(view.kind, cotoroid_protocol::ActionKind::MoveTo);
}

/// A walk saved before the home was kept has no home: it still loads, and the home is
/// not written while unset.
#[test]
fn a_saved_walk_without_a_home_still_loads() {
    use cotoroid_core::script::RandomWalk;
    let old = r#"{"target":null,"pause_left":12,"legs":3}"#;
    let rw: RandomWalk = serde_json::from_str(old).expect("old shape loads");
    assert_eq!(rw.home, None);
    assert_eq!(rw.pause_left, 12);
    let text = serde_json::to_string(&rw).unwrap();
    assert!(!text.contains("home"), "{text}");
}
