// SPDX-License-Identifier: GPL-3.0-or-later

//! Held poses of creatures under state effects (ADR-0026
//! amendment 1) on the synthetic combat module
//! with a synthetic model that has the pose clips. Every test that pins a
//! provisional choice says so in its doc comment. No game content.

use crate::combat_common;
use crate::scripts_common;

use cotoroid_core::combat::animation::CombatAnimationCatalog;
use cotoroid_core::effects::StateKind;
use cotoroid_core::effects::pose::{
    DROID_STUN_CLIP, HORROR_CLIP, PARALYZED_CLIP, SLEEP_CLIP, pose_candidates, pose_rank,
};
use cotoroid_core::{EffectKind, SavedEffects, World};
use cotoroid_formats::mdl::synthetic::{SynAnimation, SyntheticModel};
use cotoroid_protocol::{
    CoreEvent, EffectDuration, EffectEnd, EntityId, QueueMode, ReactionSkippedReason,
};

use combat_common::*;
use scripts_common::{E, TestModule, call, d, tag};

const PERMANENT: i32 = 2;

/// A cue as the tests read it: tick, clip, looping, ticks.
type Cue = (u64, String, bool, Option<u64>);

/// The combat model, with the four pose clips (one second each) when asked.
fn pose_model(with_poses: bool) -> Vec<u8> {
    let mut m = SyntheticModel::new("syn_mc");
    let mut clips = vec![
        ("g8a1", SWING_S, vec![(HIT_S, "Hit".to_owned())]),
        ("g8d1", 1.0, Vec::new()),
        ("g8g1", 1.0, Vec::new()),
        ("die", 2.0, Vec::new()),
    ];
    if with_poses {
        for name in [PARALYZED_CLIP, SLEEP_CLIP, HORROR_CLIP, DROID_STUN_CLIP] {
            clips.push((name, 1.0, Vec::new()));
        }
    }
    for (name, length, events) in clips {
        m.animations.push(SynAnimation {
            name: name.to_owned(),
            length,
            transition: 0.0,
            root: "syn_mc".to_owned(),
            events,
            nodes: vec![("syn_mc".to_owned(), None, Vec::new())],
        });
    }
    m.build().0
}

fn module_with(with_poses: bool) -> TestModule {
    let mut m = module();
    m.file("syn_mc.mdl", pose_model(with_poses));
    m
}

fn pose_world() -> World {
    load(&module_with(true), 0)
}

fn cues(events: &[CoreEvent], who: EntityId) -> Vec<Cue> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::AnimationStarted {
                tick,
                entity,
                animation,
                looping,
                ticks,
                ..
            } if *entity == who => Some((tick.0, animation.clone(), *looping, *ticks)),
            _ => None,
        })
        .collect()
}

fn pose_cue(tick: u64, clip: &str) -> Cue {
    (tick, clip.to_owned(), true, None)
}

fn end_cue(tick: u64, clip: &str) -> Cue {
    (tick, clip.to_owned(), false, Some(0))
}

/// Applies `state` to `who` outside a step; the id and the events that made.
fn apply(
    world: &mut World,
    who: EntityId,
    state: StateKind,
    duration: EffectDuration,
    ticks: u64,
) -> (u64, Vec<CoreEvent>) {
    let id = world
        .test_apply_effect(who, EffectKind::State(state), duration, ticks, None)
        .expect("kept");
    (id, world.test_take_events())
}

fn remove(world: &mut World, who: EntityId, id: u64) -> Vec<CoreEvent> {
    assert_eq!(world.test_remove_effect(who, id), 1);
    world.test_take_events()
}

#[test]
fn the_mapping_and_the_rank_are_named_constants() {
    use StateKind::*;
    assert_eq!(pose_candidates(Paralyze), &["paralyzed"]);
    assert_eq!(pose_candidates(Stunned), &["paralyzed"]);
    assert_eq!(pose_candidates(CutSceneParalyze), &["paralyzed"]);
    assert_eq!(pose_candidates(CutSceneStunned), &["paralyzed"]);
    assert_eq!(pose_candidates(DroidStun), &["spasm", "paralyzed"]);
    assert_eq!(pose_candidates(Sleep), &["sleep", "paralyzed"]);
    assert_eq!(pose_candidates(Horrified), &["horror", "paralyzed"]);
    assert_eq!(pose_candidates(CutSceneHorrified), &["horror", "paralyzed"]);
    // Paralysis, stun, droid stun, sleep, horror; a cutscene variant ranks
    // as its plain state.
    let order = [Paralyze, Stunned, DroidStun, Sleep, Horrified];
    assert!(order.windows(2).all(|w| pose_rank(w[0]) > pose_rank(w[1])));
    assert_eq!(pose_rank(CutSceneParalyze), pose_rank(Paralyze));
    assert_eq!(pose_rank(CutSceneStunned), pose_rank(Stunned));
    assert_eq!(pose_rank(CutSceneHorrified), pose_rank(Horrified));
}

#[test]
fn a_temporary_state_effect_shows_its_pose_and_the_pose_ends_at_expiry() {
    let mut world = pose_world();
    world.step(&[]);
    let t = world.tick().0;
    let (_, events) = apply(
        &mut world,
        creature(),
        StateKind::Sleep,
        EffectDuration::Temporary,
        60,
    );
    // The cue follows the EffectApplied event, at the tick of the effect.
    let applied = events
        .iter()
        .position(|e| matches!(e, CoreEvent::EffectApplied { .. }))
        .expect("applied");
    let cue_at = events
        .iter()
        .position(|e| matches!(e, CoreEvent::AnimationStarted { .. }))
        .expect("cue");
    assert!(applied < cue_at);
    assert_eq!(cues(&events, creature()), vec![pose_cue(t, "sleep")]);
    assert_eq!(world.held_pose(creature()), Some("sleep"));
    assert_eq!(world.effect_stats().held_poses.get("sleep"), Some(&1));

    // In force through tick t + 59, removed first thing in tick t + 60: the
    // pose ends with a cue of no length in that tick, after the removal.
    let mut all = Vec::new();
    for _ in 0..60 {
        all.extend(world.step(&[]).0);
    }
    assert_eq!(world.tick().0, t + 60);
    assert_eq!(cues(&all, creature()), vec![end_cue(t + 60, "sleep")]);
    let removed = all
        .iter()
        .position(|e| {
            matches!(
                e,
                CoreEvent::EffectRemoved {
                    reason: EffectEnd::Expired,
                    ..
                }
            )
        })
        .expect("expired");
    let ended = all
        .iter()
        .position(|e| matches!(e, CoreEvent::AnimationStarted { .. }))
        .expect("end cue");
    assert!(removed < ended);
    assert_eq!(world.held_pose(creature()), None);
    // Nothing more is said.
    assert!(cues(&idle(&mut world, 120), creature()).is_empty());
}

#[test]
fn a_permanent_effect_keeps_its_pose_until_it_is_removed() {
    let mut world = pose_world();
    world.step(&[]);
    let t = world.tick().0;
    let (id, events) = apply(
        &mut world,
        creature(),
        StateKind::Paralyze,
        EffectDuration::Permanent,
        0,
    );
    assert_eq!(cues(&events, creature()), vec![pose_cue(t, "paralyzed")]);
    // No cue repeats while it holds, however long.
    assert!(cues(&idle(&mut world, 1_000), creature()).is_empty());
    assert_eq!(world.held_pose(creature()), Some("paralyzed"));
    // An early removal ends the pose with the same kind of cue.
    let events = remove(&mut world, creature(), id);
    assert_eq!(
        cues(&events, creature()),
        vec![end_cue(world.tick().0, "paralyzed")]
    );
    assert_eq!(world.held_pose(creature()), None);
    assert!(cues(&idle(&mut world, 5), creature()).is_empty());
}

#[test]
fn removing_a_weaker_effect_changes_nothing_and_the_last_ends_the_pose_once() {
    let mut world = pose_world();
    world.step(&[]);
    apply(
        &mut world,
        creature(),
        StateKind::Horrified,
        EffectDuration::Permanent,
        0,
    );
    apply(
        &mut world,
        creature(),
        StateKind::Sleep,
        EffectDuration::Permanent,
        0,
    );
    let ids: Vec<u64> = world.effects_of(creature()).iter().map(|e| e.id).collect();
    assert_eq!(ids.len(), 2);
    let before = world.tick().0;
    let mut events = Vec::new();
    for id in ids {
        events.extend(remove(&mut world, creature(), id));
    }
    // Sleep outranks horror: removing horror (the first) changes nothing,
    // removing sleep ends the pose.
    assert_eq!(
        cues(&events, creature()),
        vec![end_cue(before, "sleep")],
        "{events:?}"
    );
}

#[test]
fn two_overlapping_effects_show_the_higher_rank_and_the_rest_returns() {
    let mut world = pose_world();
    world.step(&[]);
    let t = world.tick().0;
    let (_, e) = apply(
        &mut world,
        creature(),
        StateKind::Horrified,
        EffectDuration::Permanent,
        0,
    );
    assert_eq!(cues(&e, creature()), vec![pose_cue(t, "horror")]);
    // A stronger effect takes over, whichever arrived first.
    let (paralysis, e) = apply(
        &mut world,
        creature(),
        StateKind::Paralyze,
        EffectDuration::Temporary,
        30,
    );
    assert_eq!(cues(&e, creature()), vec![pose_cue(t, "paralyzed")]);
    // A weaker one arriving later changes nothing.
    let (sleep, e) = apply(
        &mut world,
        creature(),
        StateKind::Sleep,
        EffectDuration::Permanent,
        0,
    );
    assert!(cues(&e, creature()).is_empty());
    assert_eq!(world.held_pose(creature()), Some("paralyzed"));
    // The paralysis expires: the pose of what remains returns.
    let mut events = Vec::new();
    for _ in 0..30 {
        events.extend(world.step(&[]).0);
    }
    assert_eq!(cues(&events, creature()), vec![pose_cue(t + 30, "sleep")]);
    // Sleep goes, horror shows; horror goes, the pose ends.
    let e = remove(&mut world, creature(), sleep);
    assert_eq!(
        cues(&e, creature()),
        vec![pose_cue(world.tick().0, "horror")]
    );
    let horror = world.effects_of(creature())[0].id;
    let e = remove(&mut world, creature(), horror);
    assert_eq!(
        cues(&e, creature()),
        vec![end_cue(world.tick().0, "horror")]
    );
    // The expired paralysis is gone.
    assert_eq!(world.test_remove_effect(creature(), paralysis), 0);
}

#[test]
fn two_effects_that_expire_in_one_tick_end_the_pose_once() {
    let mut world = pose_world();
    world.step(&[]);
    let t = world.tick().0;
    apply(
        &mut world,
        creature(),
        StateKind::Stunned,
        EffectDuration::Temporary,
        20,
    );
    apply(
        &mut world,
        creature(),
        StateKind::Sleep,
        EffectDuration::Temporary,
        20,
    );
    let mut events = Vec::new();
    for _ in 0..20 {
        events.extend(world.step(&[]).0);
    }
    assert_eq!(
        cues(&events, creature()),
        vec![end_cue(t + 20, "paralyzed")]
    );
}

#[test]
fn a_longer_effect_keeps_the_pose_when_a_shorter_one_expires() {
    let mut world = pose_world();
    world.step(&[]);
    let t = world.tick().0;
    apply(
        &mut world,
        creature(),
        StateKind::Paralyze,
        EffectDuration::Temporary,
        20,
    );
    apply(
        &mut world,
        creature(),
        StateKind::Paralyze,
        EffectDuration::Temporary,
        50,
    );
    let mut events = Vec::new();
    for _ in 0..50 {
        events.extend(world.step(&[]).0);
    }
    // Same clip: no cue at the first expiry, the end at the second.
    assert_eq!(
        cues(&events, creature()),
        vec![end_cue(t + 50, "paralyzed")]
    );
}

#[test]
fn the_cutscene_variants_show_the_poses_of_their_plain_states() {
    for (constructor, clip) in [
        ("EffectCutSceneParalyze", "paralyzed"),
        ("EffectCutSceneStunned", "paralyzed"),
        ("EffectCutSceneHorrified", "horror"),
        ("EffectDroidStun", "spasm"),
    ] {
        let mut m = module_with(true);
        m.script(
            "syn_load",
            vec![d(
                "ApplyEffectToObject",
                vec![
                    E::I(PERMANENT),
                    call(constructor, vec![]),
                    tag("SYN_CREATURE"),
                    E::F(0.0),
                ],
            )],
        );
        m.on_module_load("syn_load");
        let mut world = load(&m, 0);
        let (events, _) = world.step(&[]);
        let got = cues(&events, creature());
        assert_eq!(got.len(), 1, "{constructor}: {events:?}");
        assert_eq!((got[0].1.as_str(), got[0].2, got[0].3), (clip, true, None));
        assert_eq!(world.held_pose(creature()), Some(clip), "{constructor}");
        assert!(world.is_debilitated(creature()));
    }
}

#[test]
fn a_model_without_the_clip_falls_back_to_the_generic_pose_or_shows_none() {
    // A model that has only the generic clip: sleep uses it.
    let mut m = module();
    let mut model = SyntheticModel::new("syn_mc");
    for name in ["g8a1", "g8d1", "die", PARALYZED_CLIP] {
        model.animations.push(SynAnimation {
            name: name.to_owned(),
            length: 1.0,
            transition: 0.0,
            root: "syn_mc".to_owned(),
            events: Vec::new(),
            nodes: vec![("syn_mc".to_owned(), None, Vec::new())],
        });
    }
    m.file("syn_mc.mdl", model.build().0);
    let mut world = load(&m, 0);
    world.step(&[]);
    apply(
        &mut world,
        creature(),
        StateKind::Sleep,
        EffectDuration::Permanent,
        0,
    );
    assert_eq!(world.held_pose(creature()), Some("paralyzed"));

    // The combat model has no pose clip at all: no pose, no cue, and the
    // creature keeps its normal animation and reactions.
    let mut world = load(&module_with(false), 0);
    world.step(&[]);
    let (_, events) = apply(
        &mut world,
        creature(),
        StateKind::Paralyze,
        EffectDuration::Permanent,
        0,
    );
    assert!(cues(&events, creature()).is_empty());
    assert_eq!(world.held_pose(creature()), None);
    assert!(world.is_debilitated(creature()), "still held");
}

#[test]
fn death_takes_over_from_the_pose_and_an_effect_leaving_a_corpse_says_nothing() {
    let mut world = pose_world();
    world.step(&[]);
    let (id, _) = apply(
        &mut world,
        creature(),
        StateKind::CutSceneParalyze,
        EffectDuration::Permanent,
        0,
    );
    // The creature dies while held (EffectDeath).
    world.test_apply_effect(
        creature(),
        EffectKind::Death,
        EffectDuration::Instant,
        0,
        None,
    );
    let events = world.test_take_events();
    assert!(
        events
            .iter()
            .any(|e| matches!(e, CoreEvent::Died { entity, .. } if *entity == creature())),
        "the creature died: {events:?}"
    );
    let got = cues(&events, creature());
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!((got[0].1.as_str(), got[0].2), ("die", false));
    assert_eq!(world.held_pose(creature()), None, "a corpse shows no pose");
    // A cutscene state is kept across death (harmful effects end
    // there); removing it says nothing about a pose.
    assert_eq!(world.effects_of(creature()).len(), 1);
    assert!(
        remove(&mut world, creature(), id)
            .iter()
            .all(|e| !matches!(e, CoreEvent::AnimationStarted { .. }))
    );
    // A state effect applied to a corpse shows nothing either.
    let (_, e) = apply(
        &mut world,
        creature(),
        StateKind::Sleep,
        EffectDuration::Permanent,
        0,
    );
    assert!(cues(&e, creature()).is_empty());
}

#[test]
fn a_creature_that_rises_under_a_state_effect_shows_its_pose_again() {
    let mut world = pose_world();
    world.step(&[]);
    apply(
        &mut world,
        creature(),
        StateKind::CutSceneParalyze,
        EffectDuration::Permanent,
        0,
    );
    world.test_apply_effect(
        creature(),
        EffectKind::Death,
        EffectDuration::Instant,
        0,
        None,
    );
    world.test_take_events();
    world.test_apply_effect(
        creature(),
        EffectKind::Resurrection,
        EffectDuration::Instant,
        0,
        None,
    );
    let events = world.test_take_events();
    assert_eq!(
        cues(&events, creature()),
        vec![pose_cue(world.tick().0, "paralyzed")]
    );
}

#[test]
fn the_pose_is_derived_from_the_effect_list_after_a_restore() {
    let mut world = pose_world();
    world.step(&[]);
    apply(
        &mut world,
        creature(),
        StateKind::Horrified,
        EffectDuration::Permanent,
        0,
    );
    apply(
        &mut world,
        player(),
        StateKind::DroidStun,
        EffectDuration::Temporary,
        500,
    );
    idle(&mut world, 10);
    assert_eq!(world.held_pose_cues().len(), 2);

    // Save through the JSON of the effect list and put it into a fresh
    // world of the same module: the cues are derived, with no field of
    // their own.
    let saved = world.saved_effects();
    let json = serde_json::to_string(&saved).expect("json");
    assert!(!json.contains("horror"), "no pose is saved: {json}");
    assert!(!json.contains("spasm"), "no pose is saved: {json}");
    let back: SavedEffects = serde_json::from_str(&json).expect("parses");
    let mut fresh = pose_world();
    fresh.step(&[]);
    assert!(fresh.held_pose_cues().is_empty());
    assert_eq!(fresh.restore_effects(back), 0);
    assert_eq!(fresh.held_pose(creature()), Some("horror"));
    assert_eq!(fresh.held_pose(player()), Some("spasm"));
    let after: Vec<(EntityId, String)> = fresh
        .held_pose_cues()
        .iter()
        .filter_map(|e| match e {
            CoreEvent::AnimationStarted {
                entity, animation, ..
            } => Some((*entity, animation.clone())),
            _ => None,
        })
        .collect();
    let mut expected = vec![
        (player(), "spasm".to_owned()),
        (creature(), "horror".to_owned()),
    ];
    expected.sort();
    let mut after_sorted = after.clone();
    after_sorted.sort();
    assert_eq!(after_sorted, expected);

    // The restored temporary effect still ends the pose when it expires.
    let mut events = Vec::new();
    for _ in 0..500 {
        events.extend(fresh.step(&[]).0);
    }
    assert!(
        cues(&events, player())
            .iter()
            .any(|c| c.1 == "spasm" && !c.2 && c.3 == Some(0)),
        "{events:?}"
    );
}

/// Attacks the creature at tick 1 with a hit forced.
fn attack_creature(world: &mut World) -> Vec<CoreEvent> {
    world.set_combat_animation_catalog(CombatAnimationCatalog::default());
    world.force_combat_rolls(&[20, 5]);
    world
        .step(&[cmd(1, attack(creature(), QueueMode::Replace))])
        .0
}

#[test]
fn a_held_creature_plays_no_hit_reaction_the_pose_wins() {
    // Held before the blow: the reaction is skipped as the slot being busy.
    let mut world = pose_world();
    world.step(&[]);
    apply(
        &mut world,
        creature(),
        StateKind::Paralyze,
        EffectDuration::Permanent,
        0,
    );
    let mut events = attack_creature(&mut world);
    events.extend(idle(&mut world, 200));
    let skipped = events.iter().find_map(|e| match e {
        CoreEvent::CombatRoundVisual {
            reaction,
            skipped_reaction_reason,
            ..
        } => Some((reaction.is_none(), *skipped_reaction_reason)),
        _ => None,
    });
    assert_eq!(
        skipped,
        Some((true, Some(ReactionSkippedReason::BusyReactionActive)))
    );
    assert!(cues(&events, creature()).is_empty(), "no flinch");
    assert_eq!(world.held_pose(creature()), Some("paralyzed"));

    // Held between the swing and the hit (a reaction already pending): the
    // pending flinch does not start; the pose is the only cue.
    let mut world = pose_world();
    let mut events = attack_creature(&mut world);
    assert!(cues(&events, creature()).is_empty());
    let (_, applied) = apply(
        &mut world,
        creature(),
        StateKind::Stunned,
        EffectDuration::Permanent,
        0,
    );
    events.extend(applied);
    events.extend(idle(&mut world, 120));
    let got = cues(&events, creature());
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(
        (got[0].1.as_str(), got[0].2, got[0].3),
        ("paralyzed", true, None)
    );

    // Without the pose clips the same blow flinches (the control).
    let mut world = load(&module_with(false), 0);
    let mut events = attack_creature(&mut world);
    apply(
        &mut world,
        creature(),
        StateKind::Stunned,
        EffectDuration::Permanent,
        0,
    );
    events.extend(idle(&mut world, 120));
    let got = cues(&events, creature());
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].1, "g8d1");
}

#[test]
fn poses_change_presentation_only_gameplay_is_the_same() {
    // The same fight with and without pose clips in the model: the rolls,
    // damage and round timing are equal; only AnimationStarted events and
    // the reaction fields differ.
    fn run(with_poses: bool) -> Vec<CoreEvent> {
        let mut world = load(&module_with(with_poses), 0);
        world.step(&[]);
        world.test_apply_effect(
            creature(),
            EffectKind::State(StateKind::Stunned),
            EffectDuration::Permanent,
            0,
            None,
        );
        world.test_take_events();
        let mut events = attack_creature(&mut world);
        events.extend(idle(&mut world, 400));
        events
    }
    fn gameplay(events: &[CoreEvent]) -> Vec<String> {
        events
            .iter()
            .filter(|e| {
                matches!(
                    e,
                    CoreEvent::AttackResolved { .. }
                        | CoreEvent::Damaged { .. }
                        | CoreEvent::CombatRoundEnded { .. }
                        | CoreEvent::AttackEnded { .. }
                        | CoreEvent::Died { .. }
                )
            })
            .map(|e| format!("{e:?}"))
            .collect()
    }
    let with = run(true);
    let without = run(false);
    assert!(!gameplay(&with).is_empty());
    assert_eq!(gameplay(&with), gameplay(&without));
}

#[test]
fn the_same_seed_gives_the_same_pose_events() {
    fn run() -> Vec<CoreEvent> {
        let mut world = pose_world();
        world.step(&[]);
        world.test_apply_effect(
            creature(),
            EffectKind::State(StateKind::Sleep),
            EffectDuration::Temporary,
            40,
            None,
        );
        let mut out = world.test_take_events();
        out.extend(idle(&mut world, 60));
        out
    }
    assert_eq!(run(), run());
}
