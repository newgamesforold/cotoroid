// SPDX-License-Identifier: GPL-3.0-or-later

//! Entities moved or destroyed by the module's own scripts reach the
//! frontend correctly through the stepper (ADR-0012): entity
//! indices are the module's descriptors and stay fixed when an entity is
//! destroyed, a destroyed entity reads as not alive, and the stepper's
//! hash equals a direct core run with scripts on.

// The core's synthetic script module and statement compiler (test-only,
// hand-built; no game content).
use crate::scripts_common;

use cotoroid_core::determinism_hash;
use cotoroid_core::script::ScriptMode;
use cotoroid_godot::stepper::{Stepper, StepperConfig};
use cotoroid_protocol::{EntityId, EntityKind};
use scripts_common::{E, St, TestModule, act, d, h, tag};

const DT: f64 = 1.0 / 60.0;

/// On module load: destroy the first `SYN_PLC` after 1 s, and make the
/// creature jump to the waypoint.
fn module() -> TestModule {
    let mut m = TestModule::new();
    m.script(
        "t_load",
        vec![
            St::Local(tag("SYN_PLC")),
            d("DestroyObject", vec![E::Var(0), E::F(1.0)]),
            d(
                "AssignCommand",
                vec![
                    tag("SYN_CREATURE"),
                    act(vec![d("JumpToObject", vec![tag("SYN_WP")])]),
                ],
            ),
        ],
    )
    .on_module_load("t_load");
    m
}

fn index_of(s: &Stepper, id: EntityId) -> usize {
    (0..s.entity_count())
        .find(|i| s.entity_id(*i) == Some(id))
        .expect("indexed")
}

#[test]
fn destroyed_entities_keep_their_index_and_read_as_dead() {
    let loaded = module().load(ScriptMode::Strict);
    let descriptors: Vec<EntityId> = loaded
        .world
        .module_view()
        .expect("module")
        .entities
        .iter()
        .map(|d| d.id)
        .collect();
    let mut s = Stepper::with_world(
        loaded.world,
        StepperConfig {
            record: true,
            ..StepperConfig::new(0)
        },
    );
    assert_eq!(s.entity_count(), descriptors.len());
    let plc = index_of(&s, EntityId::new(h::PLC, 0));
    let plc2 = index_of(&s, EntityId::new(h::PLC2, 0));
    let creature = index_of(&s, EntityId::new(h::CREATURE, 0));
    let waypoint = index_of(&s, EntityId::new(h::WAYPOINT, 0));
    let player = s.player_index().expect("player");
    assert!((0..s.entity_count()).all(|i| s.entity_alive(i)));
    let model = s
        .entity_descriptor(plc)
        .and_then(|d| d.model.clone())
        .expect("a placeable has a model")
        .to_ascii_lowercase();
    let shown = s.models_shown()[&model];
    let wp_mm = s.entity_view(waypoint).expect("waypoint").position;

    for _ in 0..30 {
        s.advance(DT);
    }
    // The jump ran at tick 1; the destruction is due at tick 61.
    assert_eq!(s.entity_view(creature).expect("creature").position, wp_mm);
    assert!(s.entity_alive(plc));

    for _ in 0..60 {
        s.advance(DT);
    }
    assert_eq!(s.tick().0, 90);
    assert_eq!(s.entity_count(), descriptors.len(), "indices never shift");
    assert!(!s.entity_alive(plc));
    assert!(s.entity_view(plc).is_none());
    assert_eq!(
        s.models_shown().get(&model).copied().unwrap_or(0),
        shown - 1,
        "no model is read for an entity that is gone"
    );
    assert!(s.interpolated_position_m(plc, 0.5).is_none());
    assert_eq!(s.entity_id(plc), Some(EntityId::new(h::PLC, 0)));
    assert_eq!(s.entity_kind(plc), Some(EntityKind::Placeable));
    assert!(s.move_to(plc, [0.0, 0.0, 0.0]).is_err());
    // Every later index still names the same entity.
    for (i, id) in descriptors.iter().enumerate() {
        assert_eq!(s.entity_id(i), Some(*id));
        assert_eq!(s.entity_alive(i), i != plc, "index {i}");
    }
    assert_eq!(s.player_index(), Some(player));
    assert_eq!(
        s.entity_view(plc2).map(|e| e.id),
        Some(EntityId::new(h::PLC2, 0))
    );
    assert_eq!(s.entity_view(creature).expect("creature").position, wp_mm);
}

#[test]
fn stepper_hash_equals_the_core_with_scripts_on() {
    let mut core = module().load(ScriptMode::Fallback).world;
    let mut events = Vec::new();
    let mut last = core.snapshot();
    for _ in 0..200 {
        let (e, snap) = core.step(&[]);
        events.extend(e);
        last = snap;
    }
    let expected = determinism_hash(&events, &last).expect("hash");

    let mut s = Stepper::with_world(
        module().load(ScriptMode::Fallback).world,
        StepperConfig {
            record: true,
            tick_limit: Some(200),
            ..StepperConfig::new(0)
        },
    );
    // Irregular frames: the tick schedule, not the frame timing, decides.
    let mut i = 0_u32;
    while s.tick().0 < 200 {
        s.advance(DT * f64::from(1 + i % 3));
        i += 1;
    }
    assert_eq!(s.determinism_hash().expect("hash"), Some(expected));
}

#[test]
fn animation_events_become_cues_the_frontend_can_play() {
    // The creature plays `ANIMATION_FIREFORGET_BOW` (105) at tick 2; the
    // synthetic creature model has no such clip, so the core uses its
    // documented one-second fallback length, which divides by the speed like
    // a clip length does: 30 ticks at speed 2.
    let mut m = TestModule::new();
    m.script(
        "t_load",
        vec![d(
            "AssignCommand",
            vec![
                tag("SYN_CREATURE"),
                act(vec![d("ActionPlayAnimation", vec![E::I(105), E::F(2.0)])]),
            ],
        )],
    )
    .on_module_load("t_load");
    let loaded = m.load(ScriptMode::Strict);
    let mut s = Stepper::with_world(loaded.world, StepperConfig::new(0));
    let creature = index_of(&s, EntityId::new(h::CREATURE, 0));
    assert!(s.animation_cue(creature).is_none());
    for _ in 0..3 {
        s.advance(DT);
    }
    let cue = s.animation_cue(creature).expect("cue");
    assert_eq!(cue.serial, 1);
    assert_eq!(cue.animation, "bow");
    assert!(!cue.looping);
    assert_eq!(cue.speed_milli, 2000);
    assert_eq!(cue.tick.0, 2);
    assert_eq!(cue.ticks, Some(30));
    let other = index_of(&s, EntityId::new(h::DOOR, 0));
    assert!(s.animation_cue(other).is_none());
}

#[test]
fn a_cue_carries_the_resting_state_under_it_for_a_model_without_its_clip() {
    // A model with none of a cue's clips (`pausebrd` on most humanoids)
    // stood on its bind pose; the frontend now plays the resting state under
    // the cue, which the state carries while the cue lasts and not after.
    let mut m = TestModule::new();
    m.script(
        "t_load",
        vec![d(
            "AssignCommand",
            vec![
                tag("SYN_CREATURE"),
                act(vec![d("ActionPlayAnimation", vec![E::I(105), E::F(1.0)])]),
            ],
        )],
    )
    .on_module_load("t_load");
    let loaded = m.load(ScriptMode::Strict);
    let mut s = Stepper::with_world(loaded.world, StepperConfig::new(0));
    let creature = index_of(&s, EntityId::new(h::CREATURE, 0));
    let at_rest = s.entity_animation_state_at(creature, 0.0).expect("state");
    assert_eq!(at_rest.serial, 0);
    assert!(at_rest.rest_body_candidates.is_empty());
    assert!(at_rest.rest_head_candidates.is_empty());
    for _ in 0..3 {
        s.advance(DT);
    }
    let cued = s.entity_animation_state_at(creature, 0.0).expect("state");
    assert_ne!(cued.serial, 0);
    assert_eq!(
        cued.body_candidates.first().map(String::as_str),
        Some("bow")
    );
    assert_eq!(
        cued.rest_body_candidates, at_rest.body_candidates,
        "the resting state under the cue is the idle"
    );
    assert_eq!(cued.rest_head_candidates, at_rest.head_candidates);
    // The fallback length is 60 ticks; after it the creature is at rest again.
    for _ in 0..80 {
        s.advance(DT);
    }
    let after = s.entity_animation_state_at(creature, 0.0).expect("state");
    assert_eq!(after.serial, 0);
    assert!(after.rest_body_candidates.is_empty());
}

#[test]
fn a_placeable_with_a_creature_body_rests_seated_not_in_the_bind_pose() {
    // The lodges' seated patrons are placeables with creature bodies. A
    // script loops their seated `animloop01` for a while at load; after a
    // conversation line, a load or the time running out there is no cue, and
    // the body has no `close`, `off` or `default`: it rests in the seated loop.
    let m = TestModule::new();
    let loaded = m.load(ScriptMode::Strict);
    let mut world = loaded.world;
    let plc = EntityId::new(h::PLC, 0);
    assert!(world.test_set_model_clips(plc, &["pause1", "animloop01", "sitdown"]));
    let s = Stepper::with_world(world, StepperConfig::new(0));
    let idx = index_of(&s, plc);
    let state = s.entity_animation_state_at(idx, 0.0).expect("state");
    assert_eq!(state.serial, 0);
    assert!(state.looping);
    assert_eq!(
        state.body_candidates.first().map(String::as_str),
        Some("animloop01")
    );
}

#[test]
fn a_placeable_with_only_loops_rests_in_its_first_loop_compat_413() {
    // A placeable model with loops and none of the resting
    // clips (a sea floor's sharks) is not left in its bind pose: with
    // no script loop seen (a loaded save) it rests in `animloop01`.
    let m = TestModule::new();
    let loaded = m.load(ScriptMode::Strict);
    let mut world = loaded.world;
    let plc = EntityId::new(h::PLC, 0);
    assert!(world.test_set_model_clips(plc, &["animloop01", "animloop02"]));
    let s = Stepper::with_world(world, StepperConfig::new(0));
    let idx = index_of(&s, plc);
    let state = s.entity_animation_state_at(idx, 0.0).expect("state");
    assert_eq!(state.serial, 0);
    assert!(state.looping);
    assert_eq!(
        state.body_candidates.first().map(String::as_str),
        Some("animloop01")
    );
}

#[test]
fn a_placeable_rests_in_the_loop_a_script_last_looped_compat_413() {
    // A script loops `animloop02` for 1 s; when the cue's
    // time runs out the placeable keeps that loop, not `animloop01`.
    let mut m = TestModule::new();
    m.script(
        "t_load",
        vec![d(
            "AssignCommand",
            vec![
                tag("SYN_PLC"),
                act(vec![d(
                    "ActionPlayAnimation",
                    vec![E::I(205), E::F(1.0), E::F(1.0)],
                )]),
            ],
        )],
    )
    .on_module_load("t_load");
    let loaded = m.load(ScriptMode::Strict);
    let mut world = loaded.world;
    let plc = EntityId::new(h::PLC, 0);
    assert!(world.test_set_model_clips(plc, &["animloop01", "animloop02"]));
    let mut s = Stepper::with_world(world, StepperConfig::new(0));
    let idx = index_of(&s, plc);
    for _ in 0..3 {
        s.advance(DT);
    }
    let cue = s.animation_cue(idx).expect("cue");
    assert_eq!(cue.animation, "animloop02");
    assert!(cue.looping);
    for _ in 0..90 {
        s.advance(DT);
    }
    let after = s.entity_animation_state_at(idx, 0.0).expect("state");
    assert_eq!(after.serial, 0, "the cue's time has run out");
    assert_eq!(
        after.body_candidates.first().map(String::as_str),
        Some("animloop02")
    );
}

#[test]
fn an_ordinary_placeable_keeps_its_resting_clips() {
    // A resting-loop fallback leaves alone a placeable model with a resting
    // clip of its own, and one with no loop at all.
    for clips in [&["pause1", "animloop01", "close"][..], &["open"][..]] {
        let m = TestModule::new();
        let loaded = m.load(ScriptMode::Strict);
        let mut world = loaded.world;
        let plc = EntityId::new(h::PLC, 0);
        assert!(world.test_set_model_clips(plc, clips));
        let s = Stepper::with_world(world, StepperConfig::new(0));
        let idx = index_of(&s, plc);
        let state = s.entity_animation_state_at(idx, 0.0).expect("state");
        assert_ne!(
            state.body_candidates.first().map(String::as_str),
            Some("animloop01"),
            "{clips:?}"
        );
    }
}

/// A loop a script started is one event: a frontend that starts from the world
/// as saved has not seen it, and shows it all the same.
#[test]
fn a_loop_a_script_started_is_shown_again_after_a_load() {
    let mut m = TestModule::new();
    m.script(
        "t_load",
        vec![d(
            "AssignCommand",
            vec![
                tag("SYN_CREATURE"),
                act(vec![d(
                    "PlayAnimation",
                    vec![E::I(0), E::F(1.0), E::F(-1.0)],
                )]),
            ],
        )],
    )
    .on_module_load("t_load");
    let mut s = Stepper::with_world(m.load(ScriptMode::Strict).world, StepperConfig::new(0));
    let creature = index_of(&s, EntityId::new(h::CREATURE, 0));
    assert!(s.animation_cue(creature).is_none());
    for _ in 0..90 {
        s.advance(DT);
    }
    let shown = s.animation_cue(creature).expect("in its loop").clone();
    assert!(shown.looping && shown.ticks.is_none());
    let loaded = Stepper::with_world(s.bench_mark(), StepperConfig::new(0));
    let again = loaded.animation_cue(creature).expect("still in its loop");
    assert_eq!(
        (
            &again.animation,
            again.looping,
            again.speed_milli,
            again.ticks
        ),
        (&shown.animation, true, shown.speed_milli, None)
    );
}
