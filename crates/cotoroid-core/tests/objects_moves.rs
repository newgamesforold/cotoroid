// SPDX-License-Identifier: GPL-3.0-or-later

//! `ActionForceMoveToObject`, `ActionForceMoveToLocation` and
//! `ActionMoveAwayFromObject` (ADR-0012 amendment 5, `specs/scheduler.md`
//! section 17) on the synthetic module with hand-assembled scripts. Nothing
//! here comes from game content.

use crate::perception_common;
use crate::scripts_common;

use cotoroid_core::{LoadedModule, World, determinism_hash};
use cotoroid_protocol::{CoreEvent, EntityId, Position};
use perception_common::{by_tag, load, module, run};
use scripts_common::{E, St, TestModule, act, call, d, h, s};

fn loc(x: f32, y: f32, z: f32) -> E {
    call("Location", vec![E::V(x, y, z), E::F(0.0)])
}

fn creature() -> E {
    call("GetObjectByTag", vec![s("SYN_CREATURE")])
}

fn player() -> E {
    call("GetFirstPC", vec![])
}

/// Queues `action` on the synthetic creature from the module-load script.
fn assign(action: St) -> Vec<St> {
    vec![d("AssignCommand", vec![creature(), act(vec![action])])]
}

fn started(body: Vec<St>) -> LoadedModule {
    let mut m: TestModule = module();
    m.script("t_move", body);
    m.on_module_load("t_move");
    load(&m)
}

fn pos(world: &World, id: EntityId) -> Position {
    world.placement(id).expect("placed").0
}

fn ground_distance_mm(a: Position, b: Position) -> i64 {
    let (dx, dy) = (a.x_mm - b.x_mm, a.y_mm - b.y_mm);
    ((dx * dx + dy * dy) as f64).sqrt() as i64
}

fn step_to(world: &mut World, tick: u64) -> Vec<CoreEvent> {
    let mut events = Vec::new();
    while world.tick().0 < tick {
        events.extend(world.step(&[]).0);
    }
    events
}

#[test]
fn a_forced_move_walks_a_path_and_ends_in_range_without_a_jump() {
    let mut loaded = started(assign(d(
        "ActionForceMoveToObject",
        vec![player(), E::I(0), E::F(1.0), E::F(30.0)],
    )));
    let w = &mut loaded.world;
    let me = by_tag(w, "SYN_CREATURE");
    let target = EntityId::new(h::PLAYER, 0);
    run(w, 600);
    assert!(
        ground_distance_mm(pos(w, me), pos(w, target)) <= 1000,
        "within the range"
    );
    let stats = w.objects_stats();
    assert_eq!(stats.forced_queued, 1);
    assert_eq!(stats.forced_started, 1);
    assert_eq!(stats.forced_timeouts, 0);
    assert!(w.scripts().unwrap().objects[&me].actions.is_empty());
    assert_eq!(w.script_stats().unwrap().moves_arrived, 1);
}

#[test]
fn a_forced_move_that_runs_out_of_time_places_the_subject_at_the_goal() {
    // One second: far too short for the walk of about eight metres.
    let mut loaded = started(assign(d(
        "ActionForceMoveToObject",
        vec![player(), E::I(0), E::F(0.5), E::F(1.0)],
    )));
    let w = &mut loaded.world;
    let me = by_tag(w, "SYN_CREATURE");
    let target = EntityId::new(h::PLAYER, 0);
    // Queued in tick 1 (the load script); stepped from tick 2: the 60th
    // step is tick 61.
    step_to(w, 60);
    assert!(
        ground_distance_mm(pos(w, me), pos(w, target)) > 1000,
        "still walking at tick 60"
    );
    assert_eq!(w.objects_stats().forced_timeouts, 0);
    step_to(w, 61);
    assert_eq!(w.objects_stats().forced_timeouts, 1);
    assert_eq!(pos(w, me), pos(w, target), "placed at the goal object");
    assert!(w.scripts().unwrap().objects[&me].actions.is_empty());
    // It does not walk on from the new place.
    run(w, 5);
    assert_eq!(pos(w, me), pos(w, target));
}

#[test]
fn a_forced_move_to_a_place_off_the_walkmesh_waits_for_its_timeout_and_then_jumps() {
    let mut loaded = started(assign(d(
        "ActionForceMoveToLocation",
        vec![loc(50.0, 50.0, 0.0), E::I(0), E::F(2.0)],
    )));
    let w = &mut loaded.world;
    let me = by_tag(w, "SYN_CREATURE");
    let before = pos(w, me);
    step_to(w, 100);
    // No path: the creature stays, the action waits.
    assert_eq!(pos(w, me), before);
    assert_eq!(w.scripts().unwrap().objects[&me].actions.len(), 1);
    assert!(w.objects_stats().forced_unplannable >= 1);
    assert_eq!(w.objects_stats().forced_timeouts, 0);
    // 2 s = 120 steps from tick 2: the jump is in tick 121.
    step_to(w, 121);
    assert_eq!(w.objects_stats().forced_timeouts, 1);
    assert!(w.scripts().unwrap().objects[&me].actions.is_empty());
    assert_eq!(pos(w, me).x_mm, 50_000);
}

#[test]
fn a_timeout_of_zero_or_less_is_the_default_thirty_seconds() {
    use cotoroid_core::script::{DEFAULT_FORCE_TIMEOUT_TICKS, force_ticks};
    assert_eq!(DEFAULT_FORCE_TIMEOUT_TICKS, 1800);
    assert_eq!(force_ticks(0.0), 1800);
    assert_eq!(force_ticks(-3.0), 1800);
    assert_eq!(force_ticks(f32::NAN), 1800);
    assert_eq!(force_ticks(f32::INFINITY), 1800);
    assert_eq!(force_ticks(30.0), 1800);
    assert_eq!(force_ticks(1.0), 60);
    assert_eq!(force_ticks(0.001), 1, "never less than one step");
}

#[test]
fn clear_all_actions_cancels_a_forced_move_without_a_jump() {
    let mut loaded = started(vec![
        d(
            "AssignCommand",
            vec![
                creature(),
                act(vec![d(
                    "ActionForceMoveToObject",
                    vec![player(), E::I(0), E::F(0.5), E::F(1.0)],
                )]),
            ],
        ),
        d(
            "DelayCommand",
            vec![
                E::F(0.5),
                act(vec![d(
                    "AssignCommand",
                    vec![creature(), act(vec![d("ClearAllActions", vec![])])],
                )]),
            ],
        ),
    ]);
    let w = &mut loaded.world;
    let me = by_tag(w, "SYN_CREATURE");
    run(w, 200);
    assert_eq!(w.objects_stats().forced_timeouts, 0);
    assert!(w.scripts().unwrap().objects[&me].actions.is_empty());
    let target = EntityId::new(h::PLAYER, 0);
    assert!(ground_distance_mm(pos(w, me), pos(w, target)) > 1000);
}

#[test]
fn moving_away_walks_to_the_point_at_the_range_on_the_line_from_the_object() {
    // The creature stands at (8.5, 2.5), 2.55 m from the waypoint at
    // (11, 2); five metres away along that line is (6.1, 2.98).
    let mut loaded = started(assign(d(
        "ActionMoveAwayFromObject",
        vec![
            call("GetObjectByTag", vec![s("SYN_WP")]),
            E::I(0),
            E::F(5.0),
        ],
    )));
    let w = &mut loaded.world;
    let me = by_tag(w, "SYN_CREATURE");
    let wp = by_tag(w, "SYN_WP");
    run(w, 400);
    let d_mm = ground_distance_mm(pos(w, me), pos(w, wp));
    assert!((4950..=5050).contains(&d_mm), "{d_mm} mm from the waypoint");
    assert!(pos(w, me).x_mm < 8500, "it moved away to the west");
    assert!(w.scripts().unwrap().objects[&me].actions.is_empty());
    assert_eq!(w.objects_stats().move_away_queued, 1);
    assert_eq!(w.objects_stats().move_away_nothing, 0);
}

#[test]
fn moving_away_does_nothing_when_the_subject_is_far_enough() {
    let mut loaded = started(assign(d(
        "ActionMoveAwayFromObject",
        vec![
            call("GetObjectByTag", vec![s("SYN_WP")]),
            E::I(0),
            E::F(1.0),
        ],
    )));
    let w = &mut loaded.world;
    let me = by_tag(w, "SYN_CREATURE");
    let before = pos(w, me);
    run(w, 5);
    assert_eq!(pos(w, me), before);
    assert!(w.scripts().unwrap().objects[&me].actions.is_empty());
    assert_eq!(w.objects_stats().move_away_nothing, 1);
}

#[test]
fn moving_away_where_no_point_of_the_line_is_walkable_does_nothing() {
    // 100 m away from the player along the line through the creature leaves
    // the area at every quarter of the way.
    let mut loaded = started(assign(d(
        "ActionMoveAwayFromObject",
        vec![player(), E::I(0), E::F(100.0)],
    )));
    let w = &mut loaded.world;
    let me = by_tag(w, "SYN_CREATURE");
    let before = pos(w, me);
    run(w, 5);
    assert_eq!(pos(w, me), before);
    assert_eq!(w.objects_stats().move_away_nothing, 1);
}

#[test]
fn moving_away_from_an_invalid_object_queues_nothing() {
    let mut loaded = started(assign(d(
        "ActionMoveAwayFromObject",
        vec![E::Invalid, E::I(0), E::F(5.0)],
    )));
    let w = &mut loaded.world;
    let me = by_tag(w, "SYN_CREATURE");
    run(w, 3);
    assert!(w.scripts().unwrap().objects[&me].actions.is_empty());
    assert_eq!(w.objects_stats().move_away_queued, 0);
}

#[test]
fn forced_and_away_moves_are_deterministic() {
    let hash = || {
        let mut loaded = started(vec![d(
            "AssignCommand",
            vec![
                creature(),
                act(vec![
                    d(
                        "ActionMoveAwayFromObject",
                        vec![
                            call("GetObjectByTag", vec![s("SYN_WP")]),
                            E::I(0),
                            E::F(5.0),
                        ],
                    ),
                    d(
                        "ActionForceMoveToObject",
                        vec![player(), E::I(1), E::F(1.0), E::F(1.5)],
                    ),
                ]),
            ],
        )]);
        let mut events = Vec::new();
        for _ in 0..500 {
            events.extend(loaded.world.step(&[]).0);
        }
        determinism_hash(&events, &loaded.world.snapshot()).expect("hash")
    };
    assert_eq!(hash(), hash());
}

#[test]
fn the_attempted_movement_target_is_the_object_of_the_front_move_and_then_the_last_one() {
    let valid = || {
        call(
            "GetIsObjectValid",
            vec![call("GetAttemptedMovementTarget", vec![])],
        )
    };
    let mut loaded = started(vec![
        // Before any move: nothing.
        d(
            "AssignCommand",
            vec![
                creature(),
                act(vec![d("SetGlobalNumber", vec![s("syn_num"), valid()])]),
            ],
        ),
        d(
            "AssignCommand",
            vec![
                creature(),
                act(vec![d(
                    "ActionMoveToObject",
                    vec![player(), E::I(0), E::F(1.0)],
                )]),
            ],
        ),
        // While walking (tick 31): the player.
        d(
            "DelayCommand",
            vec![
                E::F(0.5),
                act(vec![d(
                    "AssignCommand",
                    vec![
                        creature(),
                        act(vec![d("SetGlobalBoolean", vec![s("syn_flag"), valid()])]),
                    ],
                )]),
            ],
        ),
    ]);
    let w = &mut loaded.world;
    step_to(w, 2);
    assert_eq!(w.scripts().unwrap().globals.numbers["syn_num"], 0);
    step_to(w, 40);
    assert!(w.scripts().unwrap().globals.booleans["syn_flag"]);
    let me = by_tag(w, "SYN_CREATURE");
    assert_eq!(
        w.scripts().unwrap().objects[&me].last_move_target,
        Some(cotoroid_protocol::ScriptObject::Entity(EntityId::new(
            h::PLAYER,
            0
        )))
    );
}

#[test]
fn set_is_destroyable_is_kept_on_the_calling_creature_only() {
    let mut loaded = started(vec![
        d(
            "AssignCommand",
            vec![
                creature(),
                act(vec![d("SetIsDestroyable", vec![E::I(0), E::I(0), E::I(1)])]),
            ],
        ),
        // The door is not a creature: ignored, counted.
        d(
            "AssignCommand",
            vec![
                call("GetObjectByTag", vec![s("SYN_DOOR")]),
                act(vec![d("SetIsDestroyable", vec![E::I(0)])]),
            ],
        ),
    ]);
    let w = &mut loaded.world;
    run(w, 3);
    let me = by_tag(w, "SYN_CREATURE");
    let flags = w.scripts().unwrap().objects[&me].corpse.expect("set");
    assert!(!flags.destroyable && !flags.raiseable && flags.selectable_when_dead);
    assert_eq!(w.objects_stats().destroyable_set, 1);
    assert_eq!(w.objects_stats().destroyable_ignored, 1);
}

/// How far the synthetic creature has gone after `ticks` steps of a move
/// queued by `routine` with `b_run`, and the gait the snapshot reported
/// while it moved.
fn moved_after(
    routine: &'static str,
    b_run: i32,
    ticks: u64,
) -> (i64, Option<cotoroid_protocol::Gait>) {
    let args = match routine {
        "ActionMoveToObject" => vec![player(), E::I(b_run), E::F(0.5)],
        "ActionMoveToLocation" => vec![loc(0.0, 0.0, 0.0), E::I(b_run)],
        "ActionForceMoveToObject" => vec![player(), E::I(b_run), E::F(0.5), E::F(30.0)],
        "ActionForceMoveToLocation" => vec![loc(0.0, 0.0, 0.0), E::I(b_run), E::F(30.0)],
        other => panic!("{other}"),
    };
    let mut loaded = started(assign(d(routine, args)));
    let w = &mut loaded.world;
    let me = by_tag(w, "SYN_CREATURE");
    let before = pos(w, me);
    let mut gait = None;
    for _ in 0..ticks {
        let (_, snap) = w.step(&[]);
        if let Some(g) = snap
            .entities
            .iter()
            .find(|e| e.id == me)
            .and_then(|e| e.gait)
        {
            gait = Some(g);
        }
    }
    (ground_distance_mm(before, pos(w, me)), gait)
}

#[test]
fn a_scripted_move_with_brun_false_walks_at_the_walk_rate_and_reports_walk() {
    use cotoroid_protocol::Gait;
    for routine in [
        "ActionMoveToObject",
        "ActionMoveToLocation",
        "ActionForceMoveToObject",
        "ActionForceMoveToLocation",
    ] {
        let (walked, walk_gait) = moved_after(routine, 0, 40);
        let (ran, run_gait) = moved_after(routine, 1, 40);
        assert_eq!(walk_gait, Some(Gait::Walk), "{routine}");
        assert_eq!(run_gait, Some(Gait::Run), "{routine}");
        assert!(walked > 0, "{routine}: the walk moves");
        assert!(
            walked * 2 < ran,
            "{routine}: walked {walked} mm, ran {ran} mm in 40 ticks"
        );
    }
}

#[test]
fn a_walked_move_steps_at_the_creatures_walk_rate() {
    let mut loaded = started(assign(d(
        "ActionMoveToObject",
        vec![player(), E::I(0), E::F(0.5)],
    )));
    let w = &mut loaded.world;
    let me = by_tag(w, "SYN_CREATURE");
    let speeds = w.gait_speeds(me).expect("speeds");
    // Past the start-up ramp, one step is the walk rate.
    step_to(w, 40);
    let a = pos(w, me);
    step_to(w, 41);
    let b = pos(w, me);
    let step = ground_distance_mm(a, b);
    assert!(
        (step - speeds.walk_mm_per_tick).abs() <= 1,
        "step {step} mm, walk rate {} mm",
        speeds.walk_mm_per_tick
    );
}

#[test]
fn moving_away_with_brun_false_walks() {
    use cotoroid_protocol::Gait;
    let mut loaded = started(assign(d(
        "ActionMoveAwayFromObject",
        vec![player(), E::I(0), E::F(20.0)],
    )));
    let w = &mut loaded.world;
    let me = by_tag(w, "SYN_CREATURE");
    let mut gait = None;
    for _ in 0..30 {
        let (_, snap) = w.step(&[]);
        if let Some(g) = snap
            .entities
            .iter()
            .find(|e| e.id == me)
            .and_then(|e| e.gait)
        {
            gait = Some(g);
        }
    }
    assert_eq!(gait, Some(Gait::Walk));
}

#[test]
fn a_walked_move_survives_a_save_and_a_running_one_saves_as_before() {
    use cotoroid_core::Locomotion;
    let mut loaded = started(assign(d(
        "ActionMoveToObject",
        vec![player(), E::I(0), E::F(0.5)],
    )));
    let w = &mut loaded.world;
    let me = by_tag(w, "SYN_CREATURE");
    step_to(w, 10);
    let json = serde_json::to_string(w.locomotion(me).expect("moving")).expect("json");
    assert!(json.contains("\"walk\":true"), "{json}");
    let back: Locomotion = serde_json::from_str(&json).expect("back");
    assert_eq!(back.gait(), Some(cotoroid_protocol::Gait::Walk));
    // A running path carries no `walk` field: saves of runs are unchanged.
    let run = Locomotion::Path {
        corners: vec![],
        goal: Position::default(),
        cause: cotoroid_core::MoveCause::Wander,
        walk: false,
    };
    let json = serde_json::to_string(&run).expect("json");
    assert!(!json.contains("walk"), "{json}");
    let old: Locomotion = serde_json::from_str(&json).expect("an old save reads");
    assert_eq!(old.gait(), Some(cotoroid_protocol::Gait::Run));
}
