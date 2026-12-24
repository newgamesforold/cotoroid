// SPDX-License-Identifier: GPL-3.0-or-later

//! Conversation cameras as content (ADR-0029
//! amendment 1; `specs/presentation.md` section 8; protocol v11): an entry
//! that waits for its camera animation lasts that animation's length, read
//! from the camera model's MDL; the shot carries the entry's field of view;
//! the module view lists the static cameras. Synthetic module, hand-built
//! DLG and model only.

use crate::dialogue_common;
use crate::scripts_common;

use cotoroid_formats::dlg::Dlg;
use cotoroid_formats::gff::ResRef;
use cotoroid_formats::mdl::synthetic::{SynAnimation, SyntheticModel};
use cotoroid_protocol::{CameraShot, CoreEvent, NodeTiming};

use dialogue_common::*;
use scripts_common::TestModule;

const CAM: &str = "syn_cam";

/// A camera model with `cut001w` (2 s) and `cut002w` (1.5 s).
fn camera_model() -> Vec<u8> {
    let mut model = SyntheticModel::new(CAM);
    for (name, length) in [("cut001w", 2.0), ("cut002w", 1.5)] {
        model.animations.push(SynAnimation {
            name: name.to_owned(),
            length,
            transition: 0.0,
            root: CAM.to_owned(),
            events: Vec::new(),
            nodes: vec![(CAM.to_owned(), None, Vec::new())],
        });
    }
    model.build().0
}

/// The `two_step` conversation with a camera model, and entry 0 waiting for
/// `cut001w` (ids start at 1200). Marked `AnimatedCut`, so the camera
/// animation plays.
fn camera_dlg() -> Dlg {
    let mut dlg = two_step();
    dlg.header.animated_cut = Some(1);
    dlg.header.camera_model = Some(ResRef::new(CAM));
    dlg.entries[0].wait_flags = Some(1);
    dlg.entries[0].camera_animation = Some(1200);
    dlg.entries[0].camera_angle = Some(4);
    dlg.entries[0].cam_field_of_view = Some(34.5);
    dlg
}

fn module(dlg: &Dlg, with_model: bool) -> TestModule {
    let mut m = module_with(dlg);
    if with_model {
        m.file(&format!("{CAM}.mdl"), camera_model());
    }
    m
}

fn timing_of_first(m: &TestModule) -> (u64, NodeTiming) {
    let mut world = load(m).world;
    let (events, _) = run(&mut world, 2);
    events
        .iter()
        .find_map(|e| match e {
            CoreEvent::DialogueNodeEntered { ticks, timing, .. } => Some((*ticks, *timing)),
            _ => None,
        })
        .expect("a node was entered")
}

fn shots(events: &[CoreEvent]) -> Vec<CameraShot> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::DialogueCamera { shot, .. } => Some(shot.clone()),
            _ => None,
        })
        .collect()
}

/// An entry with the wait-for-animation flag lasts its camera
/// animation: `cut001w` is 2 s, 120 ticks.
#[test]
fn an_entry_waiting_for_its_camera_animation_lasts_its_length() {
    assert_eq!(
        timing_of_first(&module(&camera_dlg(), true)),
        (120, NodeTiming::CameraAnimation)
    );
}

/// The second animation of the model times another entry (`1201` is
/// `cut002w`, 1.5 s, 90 ticks).
#[test]
fn the_animation_id_picks_the_clip() {
    let mut dlg = camera_dlg();
    dlg.entries[0].camera_animation = Some(1201);
    assert_eq!(
        timing_of_first(&module(&dlg, true)),
        (90, NodeTiming::CameraAnimation)
    );
}

/// The camera animation wins over a voice-over, a `Delay` and the text rule
/// (reone checks it first).
#[test]
fn the_camera_animation_wins_over_voice_over_and_delay() {
    let mut dlg = camera_dlg();
    dlg.entries[0].vo_resref = Some(ResRef::new("syn_vo"));
    dlg.entries[0].delay = Some(5);
    let mut m = module(&dlg, true);
    m.file("syn_vo.wav", wav(1500));
    assert_eq!(timing_of_first(&m), (120, NodeTiming::CameraAnimation));
}

/// Without the flag, without the model, without the animation or without a
/// camera animation id, the ordinary rules time the line.
#[test]
fn without_the_flag_the_model_or_the_clip_the_usual_rules_apply() {
    let usual = (180, NodeTiming::Default);
    // No wait flag.
    let mut dlg = camera_dlg();
    dlg.entries[0].wait_flags = Some(0);
    assert_eq!(timing_of_first(&module(&dlg, true)), usual);
    // The flag is one bit among others: bit 1 still counts.
    let mut dlg = camera_dlg();
    dlg.entries[0].wait_flags = Some(3);
    assert_eq!(
        timing_of_first(&module(&dlg, true)),
        (120, NodeTiming::CameraAnimation)
    );
    // The stack has no such model.
    assert_eq!(timing_of_first(&module(&camera_dlg(), false)), usual);
    // The model has no such animation.
    let mut dlg = camera_dlg();
    dlg.entries[0].camera_animation = Some(1300);
    assert_eq!(timing_of_first(&module(&dlg, true)), usual);
    // An id below the camera range, and no id.
    for animation in [Some(5), None] {
        let mut dlg = camera_dlg();
        dlg.entries[0].camera_animation = animation;
        assert_eq!(timing_of_first(&module(&dlg, true)), usual, "{animation:?}");
    }
    // No camera model in the conversation.
    let mut dlg = camera_dlg();
    dlg.header.camera_model = None;
    assert_eq!(timing_of_first(&module(&dlg, true)), usual);
}

/// The line really ends after the animation's length: the reply is awaited
/// 120 ticks after the node was entered, and the timer is the core's.
#[test]
fn the_line_ends_when_the_animation_does() {
    let m = module(&camera_dlg(), true);
    let mut world = load(&m).world;
    let (events, snap) = until_awaiting(&mut world, 400);
    let entered = tick_of(&events, |e| {
        matches!(e, CoreEvent::DialogueNodeEntered { .. })
    })
    .unwrap();
    let awaiting = tick_of(&events, |e| {
        matches!(e, CoreEvent::DialogueAwaitingReply { .. })
    })
    .unwrap();
    assert_eq!(awaiting - entered, 120);
    assert!(snap.dialogue.is_some());
}

/// A script's pause holds the line and not the flight under it (ADR-0018
/// amendment 53): a pause shorter than the clip leaves the line its length,
/// and with a longer one the line ends at the resume.
#[test]
fn a_flight_goes_on_while_a_script_pauses_the_conversation() {
    for (seconds, longer) in [(1.0, false), (3.0, true)] {
        let mut dlg = camera_dlg();
        dlg.entries[0].script = Some(ResRef::new("syn_pause"));
        let mut m = module(&dlg, true);
        m.script(
            "syn_pause",
            vec![
                scripts_common::d("ActionPauseConversation", vec![]),
                scripts_common::d("ActionWait", vec![scripts_common::E::F(seconds)]),
                scripts_common::d("ActionResumeConversation", vec![]),
            ],
        );
        let mut world = load(&m).world;
        let (events, _) = until_awaiting(&mut world, 600);
        let entered = tick_of(&events, |e| {
            matches!(e, CoreEvent::DialogueNodeEntered { .. })
        })
        .unwrap();
        let awaiting = tick_of(&events, |e| {
            matches!(e, CoreEvent::DialogueAwaitingReply { .. })
        })
        .unwrap();
        let pauses: Vec<(u64, bool)> = events
            .iter()
            .filter_map(|e| match e {
                CoreEvent::DialoguePauseChanged { tick, paused, .. } => Some((tick.0, *paused)),
                _ => None,
            })
            .collect();
        let [(p, true), (r, false)] = pauses[..] else {
            panic!("{pauses:?}");
        };
        assert!(r - p >= 59, "{pauses:?}");
        // The clip is 120 ticks long.
        let end = if longer { r - entered } else { 120 };
        assert_eq!(awaiting - entered, end, "a pause of {seconds} s");
    }
}

/// `CamFieldOfView` has no effect: the engine overwrites it
/// at load, so no shot carries one whatever the entry holds.
#[test]
fn the_shot_ignores_the_field_of_view() {
    let m = module(&camera_dlg(), true);
    let mut world = load(&m).world;
    let (events, _) = run(&mut world, 2);
    let shot = shots(&events).remove(0);
    assert_eq!(shot.angle, 4);
    assert_eq!(shot.animation, Some(1200));
    assert_eq!(shot.model.as_deref(), Some(CAM));
    assert_eq!(shot.field_of_view_millideg, None);
    for fov in [None, Some(0.0), Some(f32::NAN), Some(400.0), Some(70.0)] {
        let mut dlg = camera_dlg();
        dlg.entries[0].cam_field_of_view = fov;
        let mut world = load(&module(&dlg, true)).world;
        let (events, _) = run(&mut world, 2);
        assert_eq!(shots(&events)[0].field_of_view_millideg, None, "{fov:?}");
    }
}

/// The shot carries `CamHeightOffset` and `TarHeightOffset` in millimetres,
/// and nothing for a zero, absent or unusable one.
#[test]
fn the_shot_carries_the_height_offsets() {
    let mut dlg = two_step();
    dlg.entries[0].camera_angle = Some(2);
    dlg.entries[0].cam_height_offset = Some(0.8);
    dlg.entries[0].tar_height_offset = Some(-0.15);
    let mut world = load(&module(&dlg, false)).world;
    let (events, _) = run(&mut world, 2);
    let shot = shots(&events).remove(0);
    assert_eq!(shot.camera_height_offset_mm, Some(800));
    assert_eq!(shot.target_height_offset_mm, Some(-150));
    for offset in [None, Some(0.0), Some(f32::NAN)] {
        let mut dlg = two_step();
        dlg.entries[0].cam_height_offset = offset;
        dlg.entries[0].tar_height_offset = offset;
        let mut world = load(&module(&dlg, false)).world;
        let (events, _) = run(&mut world, 2);
        let shot = shots(&events).remove(0);
        assert_eq!(shot.camera_height_offset_mm, None, "{offset:?}");
        assert_eq!(shot.target_height_offset_mm, None, "{offset:?}");
    }
}

/// The offsets belong to dynamic framing: a placed camera
/// (angle 6) and a running camera animation (ids 1000 to 1727, in a
/// conversation marked `AnimatedCut`) drop them, and every other angle keeps
/// them.
#[test]
fn offsets_apply_whenever_the_angle_is_not_the_placed_camera() {
    let shot_for = |angle: u32, animation: Option<u16>, animated_cut: bool| {
        let mut dlg = two_step();
        dlg.header.animated_cut = animated_cut.then_some(1);
        dlg.entries[0].camera_angle = Some(angle);
        dlg.entries[0].camera_animation = animation;
        dlg.entries[0].cam_height_offset = Some(0.8);
        dlg.entries[0].tar_height_offset = Some(-0.15);
        let mut world = load(&module(&dlg, false)).world;
        let (events, _) = run(&mut world, 2);
        shots(&events).remove(0)
    };
    for angle in [0, 1, 2, 3, 4, 5, 7] {
        let shot = shot_for(angle, None, false);
        assert_eq!(shot.camera_height_offset_mm, Some(800), "angle {angle}");
        assert_eq!(shot.target_height_offset_mm, Some(-150), "angle {angle}");
    }
    let placed = shot_for(6, None, false);
    assert_eq!(placed.camera_height_offset_mm, None);
    assert_eq!(placed.target_height_offset_mm, None);
    let animated = shot_for(4, Some(1200), true);
    assert_eq!(animated.animation, Some(1200));
    assert_eq!(animated.camera_height_offset_mm, None);
    assert_eq!(animated.target_height_offset_mm, None);
    // Without `AnimatedCut` the animation plays at angle 4 only; the node's
    // own angle frames the shot at any other.
    let unmarked = shot_for(3, Some(1200), false);
    assert_eq!(unmarked.animation, None);
    assert_eq!(unmarked.camera_height_offset_mm, Some(800));
}

/// The `WaitFlags` values 1, 2, 8 and 16 are known; any
/// other bit is counted, not ignored silently.
#[test]
fn other_wait_flag_bits_are_counted() {
    for (flags, unread) in [
        (0, 0),
        (1, 0),
        (9, 0),
        (8, 0),
        (3, 0),
        (16, 0),
        (4, 1),
        (32, 1),
        (17, 0),
    ] {
        let mut dlg = two_step();
        dlg.entries[0].wait_flags = Some(flags);
        let mut world = load(&module(&dlg, false)).world;
        run(&mut world, 2);
        let stats = &world.scripts().unwrap().dialogue_stats;
        assert_eq!(stats.wait_flags_unread, unread, "flags {flags}");
    }
}

/// The module view lists the synthetic GIT camera in fixed point, and the
/// conversation's `CameraID` names it.
#[test]
fn the_module_view_lists_the_static_cameras() {
    let mut dlg = two_step();
    dlg.entries[0].camera_angle = Some(6);
    dlg.entries[0].camera_id = Some(1);
    let m = module(&dlg, false);
    let mut world = load(&m).world;
    let view = world.module_view().expect("a module view").clone();
    assert_eq!(view.cameras.len(), 1);
    let camera = view.cameras[0];
    assert_eq!(camera.camera_id, 1);
    assert_eq!(camera.field_of_view_millideg, 55_000);
    assert_eq!(camera.orientation_micro, [1_000_000, 0, 0, 0]);
    assert_eq!(
        (
            camera.position.x_mm,
            camera.position.y_mm,
            camera.position.z_mm
        ),
        (3_000, 3_000, 2_000)
    );
    let (events, _) = run(&mut world, 2);
    let shot = shots(&events).remove(0);
    assert_eq!(shot.camera_id, Some(1));
    assert_eq!(shot.static_camera, Some(camera.entity));
}

/// The same content loads to the same view and the same library twice.
#[test]
fn camera_content_loads_deterministically() {
    let m = module(&camera_dlg(), true);
    let a = load(&m).world;
    let b = load(&m).world;
    assert_eq!(a.module_view(), b.module_view());
    assert_eq!(
        a.dialogue_library().unwrap(),
        b.dialogue_library().unwrap(),
        "the library, camera animations included, is the same"
    );
}

/// `CamVidEffect`: row 0 is a real effect, -1 and an absent field are none
/// (ADR-0029 amendment 6).
#[test]
fn the_shot_carries_the_video_effect_and_zero_is_an_effect() {
    for (field, wanted) in [
        (None, None),
        (Some(-1), None),
        (Some(-7), None),
        (Some(0), Some(0)),
        (Some(2), Some(2)),
    ] {
        let mut dlg = camera_dlg();
        dlg.entries[0].cam_vid_effect = field;
        let mut world = load(&module(&dlg, true)).world;
        let (events, _) = run(&mut world, 2);
        assert_eq!(shots(&events)[0].video_effect, wanted, "{field:?}");
    }
}

/// Bit 16: an explicit `Delay` times the line instead of
/// its voice-over; a line with no `Delay` keeps the voice-over; a `Delay`
/// of none or 0 selects nothing.
#[test]
fn an_explicit_delay_beats_the_voice_over() {
    for (delay, expect) in [
        (Some(5), (300, NodeTiming::Delay)),
        (None, (90, NodeTiming::VoiceOver)),
        (Some(0xFFFF_FFFF), (90, NodeTiming::VoiceOver)),
        (Some(0), (90, NodeTiming::VoiceOver)),
    ] {
        let mut dlg = two_step();
        dlg.entries[0].vo_resref = Some(ResRef::new("syn_vo"));
        dlg.entries[0].delay = delay;
        let mut m = module_with(&dlg);
        m.file("syn_vo.wav", wav(1500));
        assert_eq!(timing_of_first(&m), expect, "{delay:?}");
    }
}

// ---- the shot cycle, the reply-wait cut, pullbacks, video effects ----

use cotoroid_core::dialogue::cameras::ShotCycle;
use cotoroid_formats::dlg::DlgAnim;
use cotoroid_formats::twoda::TwoDa;

fn anim(participant: &str, animation: u16) -> DlgAnim {
    DlgAnim {
        struct_id: 0,
        participant: Some(participant.into()),
        animation: Some(animation),
        extra: Default::default(),
    }
}

/// `dialoganimations.2da` with `cu_pb_range`: row 0 0.5 m, row 2 0.7 m (an
/// animation the core does not play), row 30 0.3 m, row 38 zero.
fn dialog_animations() -> Vec<u8> {
    let mut t = TwoDa::new(vec!["label".into(), "cu_pb_range".into()]);
    for row in 0..40usize {
        let range = match row {
            0 => Some("0.5"),
            2 => Some("0.7"),
            30 => Some("0.3"),
            38 => Some("0.0"),
            _ => None,
        };
        t.push_row(vec![
            Some(format!("row{row}")),
            range.map(ToOwned::to_owned),
        ]);
    }
    t.to_binary().expect("2da")
}

/// Runs the conversation until the reply is awaited and returns every shot.
fn shots_until_awaiting(m: &TestModule) -> Vec<CameraShot> {
    let mut world = load(m).world;
    let (events, _) = until_awaiting(&mut world, 600);
    shots(&events)
}

/// The cycle seeds from the DLG resref and advances at every cut, entry or
/// reply wait: the first entry and the first reply-wait cut are
/// 2, the next cut reads the table.
#[test]
fn angle_zero_follows_the_conversations_cycle() {
    // Entry 0 (angle 0) offers two replies, so the reply wait cuts to reply 0
    // (angle 0); reply 0 leads to entry 1 (angle 0), the third cut.
    let mut dlg = two_step();
    dlg.entries[0].camera_angle = Some(0);
    let m = module_with(&dlg);
    let mut world = load(&m).world;
    let (events, _) = until_awaiting(&mut world, 600);
    let node = world.snapshot().dialogue.expect("awaiting").node;
    let (more, _) = world.step(&[cmd(1, select(node, 0))]);
    let (rest, _) = run(&mut world, 5);
    let all: Vec<CameraShot> = shots(&[events, more, rest].concat());
    let mut cycle = ShotCycle::seeded(DLG);
    let expect = [cycle.cut(0, false), cycle.cut(0, true), cycle.cut(0, false)];
    assert_eq!(expect[0], 2);
    assert_eq!(expect[1], 2);
    let got: Vec<Option<u32>> = all.iter().map(|s| s.cycled_angle).collect();
    assert_eq!(got, expect.map(Some));
    assert_eq!(
        all.iter().map(|s| s.reply_wait).collect::<Vec<_>>(),
        [false, true, false]
    );
}

/// A non-zero authored angle carries no cycled angle, still advances the
/// cycle, and a placed or animated shot carries none either.
#[test]
fn an_authored_angle_has_no_cycled_angle_but_moves_the_cycle() {
    let mut dlg = two_step();
    dlg.entries[0].camera_angle = Some(3);
    dlg.replies[0].camera_angle = Some(6);
    let shots = shots_until_awaiting(&module_with(&dlg));
    assert_eq!(shots.len(), 2);
    assert_eq!(shots[0].angle, 3);
    assert_eq!(shots[0].cycled_angle, None);
    assert_eq!(shots[1].angle, 6);
    assert_eq!(shots[1].cycled_angle, None);
}

/// The reply wait cuts to the first offered reply's camera with the
/// player speaking, and the pullbacks swap with the roles.
#[test]
fn the_reply_wait_cuts_to_the_first_reply_with_swapped_pullbacks() {
    let mut dlg = two_step();
    dlg.entries[0].camera_angle = Some(2);
    dlg.entries[0].anims = vec![anim("owner", 10_000)];
    dlg.replies[0].camera_angle = Some(3);
    dlg.replies[0].cam_height_offset = Some(0.4);
    dlg.replies[0].anims = vec![anim("PLAYER", 10_030), anim("owner", 10_000)];
    let mut m = module_with(&dlg);
    m.file("dialoganimations.2da", dialog_animations());
    let shots = shots_until_awaiting(&m);
    assert_eq!(shots.len(), 2, "{shots:?}");
    // The entry: the creature speaks to the player.
    assert!(!shots[0].reply_wait);
    assert_eq!(shots[0].speaker_pullback_mm, Some(500));
    assert_eq!(shots[0].listener_pullback_mm, None);
    // The reply wait: reply 0's fields, the player as speaker.
    assert!(shots[1].reply_wait);
    assert_eq!(shots[1].angle, 3);
    assert_eq!(shots[1].camera_height_offset_mm, Some(400));
    assert_eq!(shots[1].speaker_pullback_mm, Some(300));
    assert_eq!(shots[1].listener_pullback_mm, Some(500));
}

/// The cut is the active camera too, so the view and the next snapshot carry it.
#[test]
fn the_reply_wait_cut_becomes_the_active_camera() {
    let mut dlg = two_step();
    dlg.replies[0].camera_angle = Some(1);
    let mut world = load(&module_with(&dlg)).world;
    let (events, snap) = until_awaiting(&mut world, 600);
    let cam = snap
        .dialogue
        .and_then(|d| d.active_camera)
        .expect("a camera");
    assert!(cam.shot.reply_wait);
    assert_eq!(cam.shot.angle, 1);
    assert_eq!(cam.elapsed_playback_ticks, 0);
    assert_eq!(shots(&events).last().map(|s| s.reply_wait), Some(true));
}

/// A single blank reply is taken by the core without waiting: no reply-wait cut.
#[test]
fn a_reply_taken_automatically_makes_no_reply_wait_cut() {
    let dlg = conversation(
        vec![entry(strref(10), vec![link(0)]), entry(strref(11), vec![])],
        vec![reply(None, vec![link(1)])],
        vec![link(0)],
    );
    let mut world = load(&module_with(&dlg)).world;
    let (events, _) = run(&mut world, 800);
    let shots = shots(&events);
    assert_eq!(shots.len(), 2, "{shots:?}");
    assert!(shots.iter().all(|s| !s.reply_wait));
    // The prepared reply list still takes its slot of the cycle and the
    // first-reply 2, so the second entry reads the slot after.
    let mut cycle = ShotCycle::seeded(DLG);
    let first = cycle.cut(0, false);
    cycle.cut(0, true);
    let second = cycle.cut(0, false);
    let got: Vec<Option<u32>> = shots.iter().map(|s| s.cycled_angle).collect();
    assert_eq!(got, [Some(first), Some(second)]);
}

/// Pullbacks come from `cu_pb_range` for animations of 10000 and up that the
/// core plays; a zero, an unplayed animation, a low id and a missing table
/// give none.
#[test]
fn pullbacks_need_a_table_a_known_animation_and_a_range() {
    let shot_with = |animation: u16, table: bool| {
        let mut dlg = two_step();
        dlg.entries[0].anims = vec![anim("owner", animation)];
        let mut m = module_with(&dlg);
        if table {
            m.file("dialoganimations.2da", dialog_animations());
        }
        shots_until_awaiting(&m).remove(0)
    };
    assert_eq!(shot_with(10_000, true).speaker_pullback_mm, Some(500));
    assert_eq!(shot_with(10_000, false).speaker_pullback_mm, None);
    // Row 2 sets a range but is not an animation the core plays.
    assert_eq!(shot_with(10_002, true).speaker_pullback_mm, None);
    // Row 38 is a played animation whose range is zero.
    assert_eq!(shot_with(10_038, true).speaker_pullback_mm, None);
    // Below 10000 the animation is not a dialoganimations row.
    assert_eq!(shot_with(30, true).speaker_pullback_mm, None);
    // A row past the table.
    assert_eq!(shot_with(10_100, true).speaker_pullback_mm, None);
}

/// The header's `OldHitCheck` rides on the shot.
#[test]
fn the_shot_carries_old_hit_check() {
    for (field, wanted) in [(None, false), (Some(0), false), (Some(1), true)] {
        let mut dlg = two_step();
        dlg.header.old_hit_check = field;
        let shots = shots_until_awaiting(&module_with(&dlg));
        assert!(
            shots.iter().all(|s| s.old_hit_check == wanted),
            "{field:?} {shots:?}"
        );
        assert_eq!(shots.len(), 2);
    }
}

/// A dynamic shot clears the effect; a placed shot takes its row, -1 and
/// -2 keep the effect in force, and an absent field is none.
#[test]
fn the_video_effect_follows_the_shot_kind() {
    let shots_for = |angle: u32, entry: Option<i32>, reply: Option<i32>, reply_angle: u32| {
        let mut dlg = two_step();
        dlg.entries[0].camera_angle = Some(angle);
        dlg.entries[0].cam_vid_effect = entry;
        dlg.replies[0].camera_angle = Some(reply_angle);
        dlg.replies[0].cam_vid_effect = reply;
        shots_until_awaiting(&module_with(&dlg))
    };
    let effects = |s: Vec<CameraShot>| s.iter().map(|s| s.video_effect).collect::<Vec<_>>();
    // Dynamic shots clear the effect.
    assert_eq!(effects(shots_for(2, Some(4), Some(0), 1)), [None, None]);
    // Placed shots.
    assert_eq!(
        effects(shots_for(6, Some(0), Some(3), 6)),
        [Some(0), Some(3)]
    );
    assert_eq!(effects(shots_for(6, Some(-1), None, 6)), [None, None]);
    // -1 keeps the effect in force too (v0.2.0, standard presentation).
    assert_eq!(
        effects(shots_for(6, Some(5), Some(-1), 6)),
        [Some(5), Some(5)]
    );
    // -2 keeps the previous shot's effect; a dynamic shot between clears it.
    assert_eq!(
        effects(shots_for(6, Some(5), Some(-2), 6)),
        [Some(5), Some(5)]
    );
    assert_eq!(effects(shots_for(6, Some(-2), Some(-2), 6)), [None, None]);
    assert_eq!(effects(shots_for(2, Some(5), Some(-2), 6)), [None, None]);
}

/// The reply-wait shot never plays a camera animation, even in a
/// conversation marked `AnimatedCut`.
#[test]
fn the_reply_wait_shot_plays_no_camera_animation() {
    let mut dlg = two_step();
    dlg.header.animated_cut = Some(1);
    dlg.replies[0].camera_animation = Some(1200);
    dlg.replies[0].camera_angle = Some(3);
    let shots = shots_until_awaiting(&module_with(&dlg));
    let wait = shots.last().expect("a reply-wait shot");
    assert!(wait.reply_wait);
    assert_eq!(wait.animation, None);
    assert_eq!(wait.angle, 3);
}

/// A computer conversation's placed
/// shot (angle 6) with `CamVidEffect` -1 clears the effect and asks for row 0;
/// -2 keeps it; a row takes that row. A standard conversation keeps for -1.
#[test]
fn a_computer_conversations_placed_shot_maps_minus_one_to_row_zero() {
    let effects = |computer: bool, entry: Option<i32>, reply: Option<i32>| {
        let mut dlg = two_step();
        dlg.header.conversation_type = Some(i32::from(computer));
        dlg.entries[0].camera_angle = Some(6);
        dlg.entries[0].cam_vid_effect = entry;
        dlg.replies[0].camera_angle = Some(6);
        dlg.replies[0].cam_vid_effect = reply;
        shots_until_awaiting(&module_with(&dlg))
            .iter()
            .map(|s| s.video_effect)
            .collect::<Vec<_>>()
    };
    // -1 asks for row 0 whatever was in force.
    assert_eq!(effects(true, Some(-1), None), [Some(0), None]);
    assert_eq!(effects(true, Some(5), Some(-1)), [Some(5), Some(0)]);
    // -2 keeps; a row takes that row.
    assert_eq!(effects(true, Some(5), Some(-2)), [Some(5), Some(5)]);
    assert_eq!(effects(true, Some(5), Some(3)), [Some(5), Some(3)]);
    // The standard presentation keeps the effect for -1.
    assert_eq!(effects(false, Some(5), Some(-1)), [Some(5), Some(5)]);
}

/// A script's video effect after each of these lines began, then while a reply
/// is awaited (if one is), then after the conversation's end. A line is its
/// angle, its `CamVidEffect` and whether its script enables effect 1; lines
/// follow one another through blank replies.
fn script_effects(lines: &[(u32, Option<i32>, bool)]) -> Vec<Option<i32>> {
    let count = u32::try_from(lines.len()).expect("few lines");
    let mut entries = Vec::new();
    let mut replies = Vec::new();
    for (n, (angle, row, enables)) in (0u32..).zip(lines) {
        let next = n + 1 < count;
        let mut e = entry(strref(10 + n), if next { vec![link(n)] } else { vec![] });
        e.camera_angle = Some(*angle);
        e.cam_vid_effect = *row;
        e.script = enables.then(|| ResRef::new("syn_filter"));
        entries.push(e);
        if next {
            replies.push(reply(embedded(""), vec![link(n + 1)]));
        }
    }
    let mut m = module_with(&conversation(entries, replies, vec![link(0)]));
    m.script(
        "syn_filter",
        vec![scripts_common::d(
            "EnableVideoEffect",
            vec![scripts_common::E::I(1)],
        )],
    );
    let mut world = load(&m).world;
    let mut seen = Vec::new();
    for _ in 0..2_000 {
        let (events, snap) = world.step(&[]);
        for e in &events {
            match e {
                CoreEvent::DialogueNodeEntered { .. } => seen.push(snap.presentation.video_effect),
                CoreEvent::DialogueEnded { .. } => {
                    seen.push(snap.presentation.video_effect);
                    return seen;
                }
                _ => {}
            }
        }
    }
    panic!("the conversation did not end: {seen:?}");
}

/// For an effect a line's script enabled (ADR-0029 amendment 20): the
/// line shows it whatever its angle, the next dynamic shot clears it, a placed
/// shot and a held one (angle 5) keep it, and a placed shot's own row replaces
/// it.
#[test]
fn a_scripts_video_effect_lasts_until_a_dynamic_shot() {
    assert_eq!(
        script_effects(&[(6, None, true), (6, None, false), (1, None, false)]),
        [Some(1), Some(1), None, None]
    );
    assert_eq!(
        script_effects(&[(1, None, true), (1, None, true), (2, None, false)]),
        [Some(1), Some(1), None, None]
    );
    assert_eq!(
        script_effects(&[(6, None, true), (5, None, false), (6, Some(-1), false)]),
        [Some(1), Some(1), Some(1), None]
    );
    assert_eq!(
        script_effects(&[(6, None, true), (6, Some(0), false)]),
        [Some(1), None, None]
    );
}

/// A recorded log whose every placed line
/// enables the effect, with nothing that disables it, leaves none behind.
#[test]
fn a_scripts_video_effect_ends_with_the_conversation() {
    assert_eq!(
        script_effects(&[(6, None, true), (6, None, true), (6, None, false)]),
        [Some(1), Some(1), Some(1), None]
    );
}

/// The shots and the first line lengths of `dlg` in `game`.
fn played_in(
    game: cotoroid_resources::GameId,
    dlg: &Dlg,
) -> (Vec<CameraShot>, Vec<(u64, NodeTiming)>, Vec<u64>) {
    let mut world = load(&module(dlg, true)).world;
    world.set_game_for_test(game);
    assert!(world.set_test_hit_points(player(), 10));
    let mut events = Vec::new();
    let mut elapsed = Vec::new();
    for _ in 0..400 {
        let (e, snap) = world.step(&[]);
        if e.iter()
            .any(|e| matches!(e, CoreEvent::DialogueCamera { .. }))
            && let Some(cam) = snap
                .dialogue
                .as_ref()
                .and_then(|d| d.active_camera.as_ref())
        {
            elapsed.push(cam.elapsed_playback_ticks);
        }
        events.extend(e);
        if snap
            .dialogue
            .as_ref()
            .is_some_and(|d| d.phase == cotoroid_protocol::DialoguePhase::AwaitingReply)
        {
            break;
        }
    }
    let lengths = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::DialogueNodeEntered { ticks, timing, .. } => Some((*ticks, *timing)),
            _ => None,
        })
        .collect();
    (shots(&events), lengths, elapsed)
}

/// (ADR-0029 amendments 29 and 31) A node of angle 4 plays its camera
/// animation in a conversation without the `AnimatedCut` mark, in either game;
/// another angle does not.
#[test]
fn angle_four_plays_its_camera_animation_without_the_mark() {
    use cotoroid_resources::GameId;
    let animation = |game: GameId, angle: u32| {
        let mut dlg = camera_dlg();
        dlg.header.animated_cut = None;
        dlg.entries[0].camera_angle = Some(angle);
        played_in(game, &dlg).0[0].animation
    };
    for game in [GameId::K1, GameId::K2] {
        assert_eq!(animation(game, 4), Some(1200));
        assert_eq!(animation(game, 3), None);
        assert_eq!(animation(game, 6), None);
    }
}

/// (ADR-0029 amendment 31) A line with the id of the flight that is under way
/// goes on with it, and one that waits for it lasts what is left; once the
/// flight is over the id begins it again.
#[test]
fn a_line_that_repeats_the_running_flight_goes_on_with_it() {
    let two_lines = |first_delay: u32| {
        let mut dlg = conversation(
            vec![
                entry(strref(10), vec![link(0)]),
                entry(strref(11), vec![link(1), link(2)]),
            ],
            vec![
                reply(None, vec![link(1)]),
                reply(strref(20), vec![]),
                reply(strref(21), vec![]),
            ],
            vec![link(0)],
        );
        dlg.header.camera_model = Some(ResRef::new(CAM));
        for node in &mut dlg.entries {
            node.camera_angle = Some(4);
            node.camera_animation = Some(1200);
        }
        dlg.entries[0].delay = Some(first_delay);
        dlg.entries[1].wait_flags = Some(1);
        played_in(cotoroid_resources::GameId::K1, &dlg)
    };
    // The clip is 120 ticks long.
    let (_, lengths, elapsed) = two_lines(1);
    let (left, timing) = lengths[1];
    assert_eq!(timing, NodeTiming::CameraAnimation);
    assert!((58..=61).contains(&left), "{left}");
    assert!(elapsed[1] >= 59, "{elapsed:?}");
    let (_, lengths, elapsed) = two_lines(3);
    assert_eq!(lengths[1], (120, NodeTiming::CameraAnimation));
    assert!(elapsed[1] <= 1, "{elapsed:?}");
}

/// A line or an offered reply whose animation id names no clip of the camera
/// model (1000, 1401) goes on with the clip in force from where it is, and one
/// that waits for the animation lasts what is left of it.
#[test]
fn an_id_without_a_camera_clip_goes_on_with_the_running_one() {
    let mut dlg = conversation(
        vec![
            entry(strref(10), vec![link(0)]),
            entry(strref(11), vec![link(1), link(2)]),
        ],
        vec![
            reply(None, vec![link(1)]),
            reply(strref(20), vec![]),
            reply(strref(21), vec![]),
        ],
        vec![link(0)],
    );
    dlg.header.camera_model = Some(ResRef::new(CAM));
    for (node, id) in [(0, 1200), (1, 1000)] {
        dlg.entries[node].camera_angle = Some(4);
        dlg.entries[node].camera_animation = Some(id);
    }
    dlg.entries[0].delay = Some(1);
    dlg.entries[1].wait_flags = Some(1);
    dlg.replies[1].camera_angle = Some(4);
    dlg.replies[1].camera_animation = Some(1401);
    let (shots, lengths, elapsed) = played_in(cotoroid_resources::GameId::K2, &dlg);
    // The line, the next line, the wait for a reply: one clip.
    let clips: Vec<_> = shots.iter().map(|s| (s.animation, s.reply_wait)).collect();
    assert_eq!(
        clips,
        [(Some(1200), false), (Some(1200), false), (Some(1200), true)]
    );
    assert_eq!(lengths[0].0, 60);
    // The clip is 120 ticks long.
    let (left, timing) = lengths[1];
    assert_eq!(timing, NodeTiming::CameraAnimation);
    assert!((58..=61).contains(&left), "{left}");
    assert!(elapsed[0] <= 1 && elapsed[1] >= 59, "{elapsed:?}");
    assert!(elapsed[2] >= 118, "{elapsed:?}");
    // With no clip in force the id stays: the camera model stands at rest.
    dlg.entries[0].camera_animation = Some(1000);
    let (shots, lengths, _) = played_in(cotoroid_resources::GameId::K2, &dlg);
    assert_eq!(shots[0].animation, Some(1000));
    assert_ne!(lengths[1].1, NodeTiming::CameraAnimation);
}
