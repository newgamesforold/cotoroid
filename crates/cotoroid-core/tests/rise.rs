// SPDX-License-Identifier: GPL-3.0-or-later

//! Getting up (`crate::rise` of the core, `specs/presentation.md` section 9c) on the synthetic combat module, with a
//! synthetic model that has the lying, fall and rise clips. Every test pins
//! a provisional choice. No game content.

use crate::combat_common;
use crate::dialogue_common;
use crate::scripts_common;

use cotoroid_core::effects::StateKind;
use cotoroid_core::effects::pose::pose_candidates;
use cotoroid_core::rise::{RISES, RiseState, composed_length, rise_of};
use cotoroid_core::script::animation::ModelAnimations;
use cotoroid_core::{EffectKind, World};
use cotoroid_formats::dlg::DlgAnim;
use cotoroid_formats::mdl::getup::{GETUP_BACK_CLIP, getup_back_length};
use cotoroid_formats::mdl::synthetic::{SynAnimation, SyntheticModel};
use cotoroid_protocol::{CoreEvent, EffectDuration, EntityId, ScriptObject};

use combat_common::*;
use scripts_common::{E, St, TestModule, d};

/// A cue as the tests read it: tick, clip, looping, ticks.
type Cue = (u64, String, bool, Option<u64>);

const DIE_S: f32 = 1.0;
const GETUPDEAD_S: f32 = 2.0;
const GETFROMGND_S: f32 = 2.0;

/// The combat model with the clips a rise needs: `die`/`dead`/`getupdead`
/// when `face_down`, `prone`/`getfromgnd` when `back`.
fn rise_model(face_down: bool, back: bool) -> Vec<u8> {
    let mut m = SyntheticModel::new("syn_mc");
    let mut clips: Vec<(&str, f32)> = vec![("g8d1", 1.0), ("g8g1", 1.0), ("pause1", 2.0)];
    if face_down {
        clips.extend([("die", DIE_S), ("dead", 0.1), ("getupdead", GETUPDEAD_S)]);
    }
    if back {
        clips.extend([("prone", 1.0), ("getfromgnd", GETFROMGND_S)]);
    }
    for (name, length) in clips {
        m.animations.push(SynAnimation {
            name: name.to_owned(),
            length,
            transition: 0.0,
            root: "syn_mc".to_owned(),
            events: Vec::new(),
            nodes: vec![("syn_mc".to_owned(), None, Vec::new())],
        });
    }
    m.build().0
}

fn rise_module(face_down: bool, back: bool, scripts: Vec<(&str, &str, Vec<St>)>) -> TestModule {
    let mut m = module();
    m.file("syn_mc.mdl", rise_model(face_down, back));
    for (label, name, body) in scripts {
        m.script(name, body);
        m.hook("syn_d.utd", label, name);
    }
    m
}

fn world_with(face_down: bool, back: bool, scripts: Vec<(&str, &str, Vec<St>)>) -> World {
    let mut w = load(&rise_module(face_down, back, scripts), 0);
    w.step(&[]);
    w
}

fn run_as(world: &mut World, name: &str, who: EntityId) -> Vec<CoreEvent> {
    let at = world.tick().0 + 1;
    assert!(
        world.force_script(at, name, ScriptObject::Entity(who)),
        "{name} is loaded"
    );
    idle(world, 1)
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

fn secs(s: f32) -> u64 {
    (f64::from(s) * 60.0).round() as u64
}

/// `ActionPlayAnimation(ANIMATION_LOOPING_PRONE, 1.0, seconds)`.
fn prone_for(seconds: f32) -> Vec<St> {
    vec![d(
        "ActionPlayAnimation",
        vec![E::I(23), E::F(1.0), E::F(seconds)],
    )]
}

/// `PlayAnimation(ANIMATION_LOOPING_PAUSE, 1.0, -1.0)`: a standing loop at once.
fn stand() -> Vec<St> {
    vec![d("PlayAnimation", vec![E::I(0), E::F(1.0), E::F(-1.0)])]
}

#[test]
fn each_lying_clip_has_its_rise() {
    assert_eq!(rise_of("prone"), Some(GETUP_BACK_CLIP));
    assert_eq!(rise_of("die"), Some("getupdead"));
    assert_eq!(rise_of("dead"), Some("getupdead"));
    assert_eq!(rise_of("die1"), Some("getupdead1"));
    assert_eq!(rise_of("dead1"), Some("getupdead1"));
    assert_eq!(rise_of("pause1"), None);
    assert_eq!(RISES.len(), 5);
}

#[test]
fn the_core_knows_the_composed_clip_with_the_converters_length() {
    let with = ModelAnimations::from_lengths([
        ("prone".to_owned(), 1.0),
        ("getfromgnd".to_owned(), GETFROMGND_S),
    ]);
    assert_eq!(
        composed_length(&with, GETUP_BACK_CLIP),
        getup_back_length(GETFROMGND_S)
    );
    // Not in the model's clip list: a save's content digest reads that.
    assert!(!with.contains(GETUP_BACK_CLIP));
    assert_eq!(composed_length(&with, "getupdead"), None);
    let without = ModelAnimations::from_lengths([("prone".to_owned(), 1.0)]);
    assert_eq!(composed_length(&without, GETUP_BACK_CLIP), None);
    let only_crouch = ModelAnimations::from_lengths([("getfromgnd".to_owned(), GETFROMGND_S)]);
    assert_eq!(composed_length(&only_crouch, GETUP_BACK_CLIP), None);
}

#[test]
fn a_push_lies_face_down_where_the_model_has_no_knockdown_clip() {
    assert_eq!(
        pose_candidates(StateKind::Pushed),
        ["knockdown", "dead", "paralyzed"]
    );
}

#[test]
fn a_push_falls_and_rises_when_it_ends() {
    let mut world = world_with(true, false, vec![]);
    let t = world.tick().0;
    world
        .test_apply_effect(
            creature(),
            EffectKind::State(StateKind::Pushed),
            EffectDuration::Temporary,
            60,
            None,
        )
        .expect("kept");
    let events = world.test_take_events();
    assert_eq!(
        cues(&events, creature()),
        vec![(t, "die".to_owned(), false, None)],
        "the fall, held on its last frame"
    );
    assert!(world.rise_state().is_lying(creature()));
    assert_eq!(world.rise_state().stats().falls, 1);

    let all = idle(&mut world, 60);
    let rise = secs(GETUPDEAD_S);
    assert_eq!(
        cues(&all, creature()),
        vec![(t + 60, "getupdead".to_owned(), false, Some(rise))],
        "the end of the pose rises instead of cutting to standing"
    );
    assert!(world.rise_state().is_rising(creature()));
    assert!(!world.rise_state().is_lying(creature()));

    // Held while it rises; free when the rise has played.
    idle(&mut world, rise - 1);
    assert!(world.rise_state().is_rising(creature()));
    let after = idle(&mut world, 1);
    assert!(!world.rise_state().is_rising(creature()));
    assert!(cues(&after, creature()).is_empty(), "nothing waited");
    assert!(world.rise_state().is_empty());
}

#[test]
fn a_model_without_a_rise_clip_keeps_the_plain_cues() {
    // `dead` and `die` but no `getupdead`: built by hand, so the model has
    // the lying loop and the fall only.
    let mut m = module();
    let mut model = SyntheticModel::new("syn_mc");
    for (name, length) in [("die", DIE_S), ("dead", 0.1)] {
        model.animations.push(SynAnimation {
            name: name.to_owned(),
            length,
            transition: 0.0,
            root: "syn_mc".to_owned(),
            events: Vec::new(),
            nodes: vec![("syn_mc".to_owned(), None, Vec::new())],
        });
    }
    m.file("syn_mc.mdl", model.build().0);
    let mut world = load(&m, 0);
    world.step(&[]);
    let t = world.tick().0;
    world
        .test_apply_effect(
            creature(),
            EffectKind::State(StateKind::Pushed),
            EffectDuration::Temporary,
            30,
            None,
        )
        .expect("kept");
    let events = world.test_take_events();
    assert_eq!(
        cues(&events, creature()),
        vec![(t, "die".to_owned(), false, None)]
    );
    let all = idle(&mut world, 30);
    assert_eq!(
        cues(&all, creature()),
        vec![(t + 30, "dead".to_owned(), false, Some(0))],
        "no rise clip: the pose simply ends"
    );
    assert!(world.rise_state().is_empty());
}

#[test]
fn a_timed_prone_rises_through_the_composed_clip_when_it_runs_out() {
    let mut world = world_with(false, true, vec![("OnClick", "syn_prone", prone_for(1.0))]);
    let events = run_as(&mut world, "syn_prone", creature());
    let start = cues(&events, creature());
    assert_eq!(start.len(), 1, "{start:?}");
    let (t, clip, looping, ticks) = start[0].clone();
    assert_eq!((clip.as_str(), looping, ticks), ("prone", true, Some(60)));
    assert!(world.rise_state().is_lying(creature()));

    let all = idle(&mut world, 60);
    let rise = secs(getup_back_length(GETFROMGND_S).unwrap());
    assert_eq!(
        cues(&all, creature()),
        vec![(t + 60, GETUP_BACK_CLIP.to_owned(), false, Some(rise))]
    );
    assert_eq!(world.rise_state().stats().timed_out, 1);
}

#[test]
fn a_standing_cue_waits_for_the_rise_then_plays() {
    let mut world = world_with(
        false,
        true,
        vec![
            ("OnClick", "syn_prone", prone_for(5.0)),
            ("OnOpen", "syn_stand", stand()),
        ],
    );
    run_as(&mut world, "syn_prone", creature());
    idle(&mut world, 30);
    let events = run_as(&mut world, "syn_stand", creature());
    let now = world.tick().0;
    let rise = secs(getup_back_length(GETFROMGND_S).unwrap());
    assert_eq!(
        cues(&events, creature()),
        vec![(now, GETUP_BACK_CLIP.to_owned(), false, Some(rise))],
        "the standing loop is replaced by the rise"
    );
    let all = idle(&mut world, rise);
    assert_eq!(
        cues(&all, creature()),
        vec![(now + rise, "pause1".to_owned(), true, None)],
        "and plays when the rise has ended"
    );
    assert_eq!(world.rise_state().stats().waited, 1);
}

#[test]
fn a_new_lying_cue_keeps_the_creature_down() {
    // Two timed prones back to back: no rise between them.
    let mut world = world_with(
        false,
        true,
        vec![(
            "OnClick",
            "syn_prone",
            [prone_for(1.0), prone_for(1.0)].concat(),
        )],
    );
    run_as(&mut world, "syn_prone", creature());
    let between = idle(&mut world, 61);
    assert!(
        cues(&between, creature())
            .iter()
            .all(|c| c.1 != GETUP_BACK_CLIP),
        "{between:?}"
    );
    let after = idle(&mut world, 61);
    assert!(
        cues(&after, creature())
            .iter()
            .any(|c| c.1 == GETUP_BACK_CLIP),
        "rises after the last"
    );
}

#[test]
fn an_empty_rise_state_is_left_out_of_a_save() {
    assert_eq!(serde_json::to_string(&RiseState::default()).unwrap(), "{}");
}

#[test]
fn the_same_seed_gives_the_same_rise_events() {
    fn run() -> Vec<CoreEvent> {
        let mut world = world_with(true, true, vec![("OnClick", "syn_prone", prone_for(1.0))]);
        world
            .test_apply_effect(
                player(),
                EffectKind::State(StateKind::Pushed),
                EffectDuration::Temporary,
                40,
                None,
            )
            .expect("kept");
        let mut out = world.test_take_events();
        out.extend(run_as(&mut world, "syn_prone", creature()));
        out.extend(idle(&mut world, 300));
        out
    }
    assert_eq!(run(), run());
}

#[test]
fn a_node_gesture_does_not_stand_up_a_lying_participant() {
    use dialogue_common::{conversation, embedded, entry, link, module_with};
    let mut node = entry(embedded("Line"), vec![]);
    node.anims = vec![DlgAnim {
        struct_id: 0,
        participant: Some("PLAYER".into()),
        animation: Some(10_149), // dialoganimations row 149: Pause
        extra: Default::default(),
    }];
    let dlg = conversation(vec![node], vec![], vec![link(0)]);
    let m = module_with(&dlg);
    let mut world = dialogue_common::load(&m).world;
    let player = dialogue_common::player();
    assert!(world.test_set_model_clips(player, &["die", "dead", "getupdead", "pause1"]));
    world
        .test_apply_effect(
            player,
            EffectKind::State(StateKind::Pushed),
            EffectDuration::Permanent,
            0,
            None,
        )
        .expect("kept");
    world.test_take_events();
    let events = idle(&mut world, 5);
    assert!(
        events
            .iter()
            .any(|e| matches!(e, CoreEvent::DialogueNodeEntered { .. })),
        "the line was entered"
    );
    assert!(
        cues(&events, player).is_empty(),
        "no gesture, no rise: {events:?}"
    );
    assert_eq!(world.rise_state().stats().dialogue_skipped, 1);
    assert!(world.rise_state().is_lying(player));
}
