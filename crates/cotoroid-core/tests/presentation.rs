// SPDX-License-Identifier: GPL-3.0-or-later

//! Presentation state (ADR-0029, `specs/presentation.md`; protocol v10): the
//! global fade and its timing in ticks, the area's unescapable flag, the
//! camera orders, music, ambient sound, sound objects, movies, the other
//! interface routines and `CutsceneAttack`, on the synthetic module with
//! hand-assembled scripts. Tests that pin a choice without original-engine
//! evidence say so.

use crate::combat_common;
use crate::control_common;
use crate::scripts_common;
use crate::transition_common;

use cotoroid_core::script::ScriptMode;
use cotoroid_core::{World, determinism_hash};
use cotoroid_formats::gff::{FileType, Gff, Value};
use cotoroid_formats::mdl::synthetic::{SynAnimation, SyntheticModel};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::{
    AmbientCue, CoreEvent, DamageCause, EntityId, Facing, FadeDirection, FadePhase, Gait, MusicCue,
    PresentationChange, SoundCue, SoundSwitch, Tick,
};

use control_common::{ACCEPTED, EAST, cmd, only_result, steer};
use scripts_common::{E, St, TestModule, act, call, d, s, tag};

// ---- helpers --------------------------------------------------------------------

fn module(load: Vec<St>) -> TestModule {
    let mut m = TestModule::new();
    m.script("t_load", load).on_module_load("t_load");
    m
}

fn load(m: &TestModule) -> World {
    m.load(ScriptMode::Strict).world
}

fn f(v: f32) -> E {
    E::F(v)
}

fn i(v: i32) -> E {
    E::I(v)
}

fn area() -> E {
    call("GetArea", vec![call("GetFirstPC", vec![])])
}

fn changes(events: &[CoreEvent]) -> Vec<PresentationChange> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::Presentation { change, .. } => Some(change.clone()),
            _ => None,
        })
        .collect()
}

fn run(world: &mut World, n: u64) -> Vec<CoreEvent> {
    let mut out = Vec::new();
    for _ in 0..n {
        out.extend(world.step(&[]).0);
    }
    out
}

fn alpha(world: &World) -> u16 {
    world.snapshot().presentation.fade.alpha_permille
}

fn phase(world: &World) -> FadePhase {
    world.snapshot().presentation.fade.phase
}

/// The synthetic module whose sound object has the tag `SYN_SOUND`.
fn with_sound(mut m: TestModule) -> TestModule {
    let mut g = Gff::new(FileType(*b"UTS "));
    g.root.id = u32::MAX;
    g.root.push("Tag", Value::ExoString("SYN_SOUND".into()));
    m.file("syn_s.uts", g.to_bytes().expect("uts"));
    m
}

// ---- the fade -------------------------------------------------------------------

#[test]
fn a_fade_out_waits_ramps_and_holds_in_ticks() {
    // Called in tick 1 with a wait of 0.5 s (30 ticks) and a length of 1 s
    // (60 ticks): start 31, end 91.
    let m = module(vec![d(
        "SetGlobalFadeOut",
        vec![f(0.5), f(1.0), f(0.0), f(0.5), f(1.0)],
    )]);
    let mut w = load(&m);
    assert_eq!(phase(&w), FadePhase::Clear);
    let (events, snap) = w.step(&[]);
    assert_eq!(
        changes(&events),
        [PresentationChange::Fade {
            direction: FadeDirection::Out,
            wait_ticks: 30,
            length_ticks: 60,
            colour: [0, 500, 1000],
        }]
    );
    let fade = snap.presentation.fade;
    assert_eq!(
        (fade.phase, fade.alpha_permille, fade.start, fade.end),
        (FadePhase::Waiting, 0, Tick(31), Tick(91))
    );
    assert_eq!(fade.colour, [0, 500, 1000]);
    assert_eq!(fade.direction, FadeDirection::Out);
    let mut seen = Vec::new();
    for tick in 2..=100u64 {
        let (_, snap) = w.step(&[]);
        seen.push((tick, snap.presentation.fade.alpha_permille));
    }
    let at = |t: u64| seen.iter().find(|x| x.0 == t).map(|x| x.1);
    assert_eq!(at(30), Some(0));
    assert_eq!(at(31), Some(0));
    assert_eq!(at(61), Some(500));
    assert_eq!(at(90), Some(983));
    assert_eq!(at(91), Some(1000));
    assert_eq!(at(100), Some(1000));
    assert_eq!(
        phase(&w),
        FadePhase::Held,
        "a fade out stays until a fade in"
    );
    // The opacity never decreases during a fade out.
    assert!(seen.windows(2).all(|p| p[0].1 <= p[1].1));
}

#[test]
fn a_fade_in_starts_covered_and_is_forgotten_when_it_ends() {
    // A fade in is from the colour (the documented default is "an
    // immediate cut in from black"), also when the screen was clear.
    let m = module(vec![d("SetGlobalFadeIn", vec![f(0.0), f(1.0)])]);
    let mut w = load(&m);
    let (events, snap) = w.step(&[]);
    assert_eq!(
        changes(&events),
        [PresentationChange::Fade {
            direction: FadeDirection::In,
            wait_ticks: 0,
            length_ticks: 60,
            colour: [0, 0, 0],
        }]
    );
    assert_eq!(snap.presentation.fade.alpha_permille, 1000);
    assert_eq!(snap.presentation.fade.phase, FadePhase::Ramping);
    run(&mut w, 30);
    assert_eq!(alpha(&w), 500);
    run(&mut w, 30);
    assert_eq!(alpha(&w), 0);
    assert_eq!(phase(&w), FadePhase::Clear);
    run(&mut w, 1);
    assert!(
        w.presentation().fade.is_none(),
        "a finished fade in leaves no state"
    );
    assert_eq!(w.snapshot().presentation.fade, Default::default());
}

#[test]
fn a_new_fade_out_continues_from_the_current_opacity() {
    // A second fade out starts where the screen is.
    let m = module(vec![
        d("SetGlobalFadeOut", vec![f(0.0), f(1.0)]),
        d(
            "DelayCommand",
            vec![
                f(0.5),
                act(vec![d("SetGlobalFadeOut", vec![f(0.0), f(1.0)])]),
            ],
        ),
    ]);
    let mut w = load(&m);
    run(&mut w, 31);
    // Tick 31: the second fade out is called; the first has run 30 ticks.
    assert_eq!(alpha(&w), 500);
    run(&mut w, 30);
    assert_eq!(alpha(&w), 750);
    run(&mut w, 30);
    assert_eq!(alpha(&w), 1000);
}

#[test]
fn a_fade_in_after_a_fade_out_replaces_it() {
    let m = module(vec![
        d("SetGlobalFadeOut", vec![f(0.0), f(0.0)]),
        d(
            "DelayCommand",
            vec![
                f(1.0),
                act(vec![d("SetGlobalFadeIn", vec![f(0.0), f(2.0)])]),
            ],
        ),
    ]);
    let mut w = load(&m);
    run(&mut w, 1);
    assert_eq!(alpha(&w), 1000, "a length of 0 jumps");
    run(&mut w, 59);
    assert_eq!(alpha(&w), 1000);
    run(&mut w, 1);
    // Called in tick 61: covered, 120 ticks to clear.
    assert_eq!(alpha(&w), 1000);
    run(&mut w, 60);
    assert_eq!(alpha(&w), 500);
    run(&mut w, 60);
    assert_eq!(alpha(&w), 0);
}

#[test]
fn fade_colours_are_clamped_thousandths() {
    let m = module(vec![d(
        "SetGlobalFadeOut",
        vec![f(0.0), f(0.0), f(2.0), f(-1.0), f(0.25)],
    )]);
    let mut w = load(&m);
    let (events, snap) = w.step(&[]);
    assert!(matches!(
        changes(&events)[..],
        [PresentationChange::Fade {
            colour: [1000, 0, 250],
            ..
        }]
    ));
    assert_eq!(snap.presentation.fade.colour, [1000, 0, 250]);
    assert_eq!(snap.presentation.fade.alpha_permille, 1000);
}

#[test]
fn a_covered_screen_blocks_no_command() {
    // A fade is drawn, not a lock. Input stays admissible.
    let m = module(vec![d("SetGlobalFadeOut", vec![f(0.0), f(0.0)])]);
    let mut w = load(&m);
    w.step(&[]);
    assert_eq!(alpha(&w), 1000);
    let (events, snap) = w.step(&[cmd(1, steer(control_common::player(), EAST, Gait::Run))]);
    assert_eq!(only_result(&events), ACCEPTED);
    assert!(snap.control.locks.is_empty());
}

#[test]
fn hold_world_fade_in_does_nothing_but_is_counted() {
    let m = module(vec![d("HoldWorldFadeInForDialog", vec![])]);
    let mut w = load(&m);
    let (events, _snap) = w.step(&[]);
    assert_eq!(changes(&events), []);
    assert_eq!(
        w.presentation_stats().count("ignored_hold_world_fade_in"),
        1
    );
}

// ---- the area -------------------------------------------------------------------

#[test]
fn the_unescapable_flag_is_set_read_and_reported() {
    let m = module(vec![
        d(
            "SetGlobalNumber",
            vec![s("syn_num"), call("GetAreaUnescapable", vec![])],
        ),
        d("SetAreaUnescapable", vec![i(1)]),
        d(
            "DelayCommand",
            vec![
                f(0.1),
                act(vec![d(
                    "SetGlobalBoolean",
                    vec![s("syn_flag"), call("GetAreaUnescapable", vec![])],
                )]),
            ],
        ),
    ]);
    let mut w = load(&m);
    assert!(!w.area_unescapable());
    let (events, snap) = w.step(&[]);
    assert_eq!(
        changes(&events),
        [PresentationChange::Unescapable { value: true }]
    );
    assert!(snap.presentation.unescapable);
    assert!(w.area_unescapable());
    assert_eq!(transition_common::num(&w, "syn_num"), Some(0));
    run(&mut w, 10);
    assert_eq!(transition_common::flag(&w, "syn_flag"), Some(true));
    // Any non-zero value is true; zero clears it.
    let m = module(vec![
        d("SetAreaUnescapable", vec![i(-4)]),
        d("SetAreaUnescapable", vec![i(0)]),
    ]);
    let mut w = load(&m);
    run(&mut w, 1);
    assert!(!w.area_unescapable());
}

#[test]
fn the_areas_own_unescapable_field_is_read_at_load() {
    let mut m = TestModule::new();
    let are = scripts_common::are_file();
    m.set(&are, "Unescapable", Value::Byte(1));
    let w = load(&m);
    assert!(w.area_unescapable());
    assert!(w.snapshot().presentation.unescapable);
    let w = load(&TestModule::new());
    assert!(!w.area_unescapable());
}

#[test]
fn an_unescapable_area_still_changes_module_and_the_fade_travels() {
    // The flag gates the party and map screens, not transitions
    // (neither reference engine refuses a transition for it). The fade is
    // the player's: it travels. The flag is the module's: the new module
    // has its own.
    let mut a = transition_common::module_a();
    let b = transition_common::module_b();
    a.script(
        "go_b",
        vec![
            d("SetAreaUnescapable", vec![i(1)]),
            d(
                "SetGlobalFadeOut",
                vec![f(0.0), f(0.0), f(1.0), f(0.0), f(0.0)],
            ),
            d(
                "StartNewModule",
                vec![s(transition_common::MOD_B), s("WP_B_IN")],
            ),
        ],
    );
    a.on_module_load("go_b");
    let mut w = transition_common::world(&a, &b);
    let (events, snap) = w.step(&[]);
    assert_eq!(transition_common::changes(&events).len(), 1);
    assert_eq!(w.module_name(), Some(transition_common::MOD_B));
    assert!(!w.area_unescapable());
    assert!(!snap.presentation.unescapable);
    assert_eq!(snap.presentation.fade.alpha_permille, 1000);
    assert_eq!(snap.presentation.fade.phase, FadePhase::Held);
    assert_eq!(snap.presentation.fade.colour, [1000, 0, 0]);
    // The Presentation events of the tick come with the world.
    assert_eq!(
        changes(&events)
            .iter()
            .filter(|c| matches!(c, PresentationChange::Unescapable { .. }))
            .count(),
        1
    );
}

#[test]
fn a_module_entered_covered_is_faded_in_by_the_core() {
    // The engine fades a module in by itself. The fade out of the
    // module left is carried; the next tick starts a fade in of 60 ticks from
    // the colour the screen has.
    let mut a = transition_common::module_a();
    let b = transition_common::module_b();
    a.script(
        "go_b",
        vec![
            d(
                "SetGlobalFadeOut",
                vec![f(0.0), f(0.0), f(1.0), f(0.0), f(0.0)],
            ),
            d(
                "StartNewModule",
                vec![s(transition_common::MOD_B), s("WP_B_IN")],
            ),
        ],
    );
    a.on_module_load("go_b");
    let mut w = transition_common::world(&a, &b);
    let (_, snap) = w.step(&[]);
    assert_eq!(snap.presentation.fade.phase, FadePhase::Held);
    let (events, snap) = w.step(&[]);
    assert_eq!(
        changes(&events),
        [PresentationChange::Fade {
            direction: FadeDirection::In,
            wait_ticks: 0,
            length_ticks: 60,
            colour: [1000, 0, 0],
        }]
    );
    assert_eq!(snap.presentation.fade.alpha_permille, 1000);
    run(&mut w, 30);
    assert_eq!(alpha(&w), 500);
    run(&mut w, 30);
    assert_eq!(alpha(&w), 0);
    assert_eq!(w.presentation_stats().count("entry_fade_in"), 1);
}

#[test]
fn a_fade_out_still_waiting_at_the_module_change_gets_the_entry_fade_in() {
    // A taxi mod: `SetGlobalFadeOut(1.0, 0.5)`,
    // a `DelayCommand` fade in, then `StartNewModule`, in one script. The
    // delayed fade in dies with the module left; the fade out, still waiting,
    // used to cover the new module a second later for good.
    let mut a = transition_common::module_a();
    let b = transition_common::module_b();
    a.script(
        "go_b",
        vec![
            d("SetGlobalFadeOut", vec![f(1.0), f(0.5)]),
            d(
                "DelayCommand",
                vec![
                    f(1.0),
                    act(vec![d("SetGlobalFadeIn", vec![f(0.7), f(0.0)])]),
                ],
            ),
            d(
                "StartNewModule",
                vec![s(transition_common::MOD_B), s("WP_B_IN")],
            ),
        ],
    );
    a.on_module_load("go_b");
    let mut w = transition_common::world(&a, &b);
    run(&mut w, 2);
    assert_eq!(w.presentation_stats().count("entry_fade_in"), 1);
    run(&mut w, 300);
    assert_eq!(alpha(&w), 0);
    assert_eq!(phase(&w), FadePhase::Clear);
}

/// KotOR II's Malachor: the script that ends Mira's scene fades out, holds
/// the fade and starts the module the player is in again.
#[test]
fn a_module_entered_again_in_place_fades_in() {
    let mut a = transition_common::module_a();
    let b = transition_common::module_b();
    a.script(
        "a_load",
        vec![d(
            "DelayCommand",
            vec![
                f(5.0),
                act(vec![d("SetGlobalFadeOut", vec![f(0.0), f(0.0)])]),
            ],
        )],
    );
    a.on_module_load("a_load");
    let mut w = transition_common::world(&a, &b);
    run(&mut w, 310);
    assert_eq!(alpha(&w), 1000);
    w.force_transition(transition_common::MOD_A, "");
    run(&mut w, 200);
    assert_eq!(w.transition_stats().in_place, 1);
    assert_eq!(w.presentation_stats().count("entry_fade_in"), 1);
    assert_eq!(phase(&w), FadePhase::Clear);
}

#[test]
fn a_new_modules_own_fade_or_hold_replaces_the_entry_fade_in() {
    let go = vec![
        d("SetGlobalFadeOut", vec![f(0.0), f(0.0)]),
        d(
            "StartNewModule",
            vec![s(transition_common::MOD_B), s("WP_B_IN")],
        ),
    ];
    // B fades in on its own terms: wait 2 s, then 1 s.
    let mut a = transition_common::module_a();
    let mut b = transition_common::module_b();
    a.script("go_b", go.clone());
    a.on_module_load("go_b");
    b.script("b_load", vec![d("SetGlobalFadeIn", vec![f(2.0), f(1.0)])]);
    b.on_module_load("b_load");
    let mut w = transition_common::world(&a, &b);
    run(&mut w, 2);
    assert_eq!(w.presentation_stats().count("entry_fade_in"), 0);
    run(&mut w, 100);
    assert_eq!(alpha(&w), 1000, "still covered during B's own wait");
    run(&mut w, 100);
    assert_eq!(alpha(&w), 0);
    // B calls `HoldWorldFadeInForDialog`, which does nothing in K1:
    // the entry fade-in comes all the same.
    let mut a = transition_common::module_a();
    let mut b = transition_common::module_b();
    a.script("go_b", go);
    a.on_module_load("go_b");
    b.script("b_load", vec![d("HoldWorldFadeInForDialog", vec![])]);
    b.on_module_load("b_load");
    let mut w = transition_common::world(&a, &b);
    run(&mut w, 300);
    assert_eq!(alpha(&w), 0);
    assert_eq!(w.presentation_stats().count("entry_fade_in"), 1);
}

#[test]
fn a_new_modules_fade_out_does_not_cancel_the_entry_fade_in() {
    // ADR-0029 amendment 9: a module entered covered whose load script fades
    // out again (the swoop race's return does) is still faded in by the core;
    // `HoldWorldFadeInForDialog` changes nothing.
    let go = vec![
        d("SetGlobalFadeOut", vec![f(0.0), f(0.0)]),
        d(
            "StartNewModule",
            vec![s(transition_common::MOD_B), s("WP_B_IN")],
        ),
    ];
    let mut a = transition_common::module_a();
    let mut b = transition_common::module_b();
    a.script("go_b", go.clone());
    a.on_module_load("go_b");
    b.script("b_load", vec![d("SetGlobalFadeOut", vec![f(0.0), f(0.0)])]);
    b.on_module_load("b_load");
    let mut w = transition_common::world(&a, &b);
    run(&mut w, 2);
    assert_eq!(w.presentation_stats().count("entry_fade_in"), 1);
    assert_eq!(w.presentation_stats().count("entry_fade_kept"), 1);
    run(&mut w, 60);
    assert_eq!(alpha(&w), 0);
    assert_eq!(w.snapshot().presentation.fade.phase, FadePhase::Clear);
    // The no-op hold changes nothing: the fade out is kept all the same.
    let mut a = transition_common::module_a();
    let mut b = transition_common::module_b();
    a.script("go_b", go);
    a.on_module_load("go_b");
    b.script(
        "b_load",
        vec![
            d("HoldWorldFadeInForDialog", vec![]),
            d("SetGlobalFadeOut", vec![f(0.0), f(0.0)]),
        ],
    );
    b.on_module_load("b_load");
    let mut w = transition_common::world(&a, &b);
    run(&mut w, 300);
    assert_eq!(alpha(&w), 0);
    assert_eq!(w.presentation_stats().count("entry_fade_in"), 1);
}

#[test]
fn the_return_button_is_recorded() {
    let m = module(vec![d("SetReturnStrref", vec![i(0), i(5), i(6)])]);
    let mut w = load(&m);
    let (events, snap) = w.step(&[]);
    assert_eq!(
        changes(&events),
        [PresentationChange::ReturnButton {
            shown: false,
            strref: 5,
            message_strref: 6
        }]
    );
    let b = snap.presentation.return_button.expect("set");
    assert_eq!((b.shown, b.strref, b.message_strref), (false, 5, 6));
}

// ---- the camera -----------------------------------------------------------------

#[test]
fn camera_facing_uses_script_degrees_and_counts_orders() {
    // 90 degrees (north) is facing 0; 0 degrees (east) is 49152 (a quarter
    // turn clockwise from north); the same value twice is two orders.
    let m = module(vec![
        d("SetCameraFacing", vec![f(90.0)]),
        d("SetCameraFacing", vec![f(0.0)]),
        d("SetCameraFacing", vec![f(0.0)]),
        d("SetCameraFacing", vec![f(f32::NAN)]),
    ]);
    let mut w = load(&m);
    let (events, snap) = w.step(&[]);
    assert_eq!(
        changes(&events),
        [
            PresentationChange::CameraFacing { facing: Facing(0) },
            PresentationChange::CameraFacing {
                facing: Facing(49_152)
            },
            PresentationChange::CameraFacing {
                facing: Facing(49_152)
            },
        ]
    );
    assert_eq!(snap.presentation.camera.facing, Some(Facing(49_152)));
    assert_eq!(snap.presentation.camera.facing_serial, 3);
    assert_eq!(
        w.presentation_stats()
            .count("ignored_camera_facing_not_finite"),
        1
    );
}

#[test]
fn camera_mode_is_for_party_members_and_known_modes_only() {
    let m = module(vec![
        d("SetCameraMode", vec![call("GetFirstPC", vec![]), i(1)]),
        d("SetCameraMode", vec![call("GetFirstPC", vec![]), i(9)]),
        d("SetCameraMode", vec![tag("SYN_CREATURE"), i(2)]),
        d("SetCameraMode", vec![E::Invalid, i(2)]),
    ]);
    let mut w = load(&m);
    let (events, snap) = w.step(&[]);
    assert_eq!(
        changes(&events),
        [PresentationChange::CameraModeOrder { mode: 1 }]
    );
    assert_eq!(snap.presentation.camera.mode, Some(1));
    let st = w.presentation_stats();
    assert_eq!(st.count("ignored_camera_mode_invalid"), 1);
    assert_eq!(st.count("ignored_camera_mode_not_party"), 1);
    assert_eq!(st.count("ignored_camera_mode_no_object"), 1);
}

// ---- music and ambient sound ----------------------------------------------------

#[test]
fn music_routines_set_switches_and_report_cues() {
    let m = module(vec![
        d("MusicBackgroundPlay", vec![area()]),
        d("MusicBackgroundChangeDay", vec![area(), i(7)]),
        d("MusicBackgroundChangeNight", vec![area(), i(8)]),
        d("MusicBackgroundSetDelay", vec![area(), i(1000)]),
        d("MusicBattleChange", vec![area(), i(3)]),
        d("MusicBattlePlay", vec![area()]),
        d("MusicBackgroundStop", vec![area()]),
        d("SetMusicVolume", vec![f(0.5)]),
        // Not an area: ignored.
        d("MusicBattleStop", vec![tag("SYN_PLC")]),
    ]);
    let mut w = load(&m);
    let (events, snap) = w.step(&[]);
    assert_eq!(
        changes(&events),
        [
            PresentationChange::Music {
                cue: MusicCue::BackgroundPlay
            },
            PresentationChange::Music {
                cue: MusicCue::BackgroundDay(7)
            },
            PresentationChange::Music {
                cue: MusicCue::BackgroundNight(8)
            },
            PresentationChange::Music {
                cue: MusicCue::BackgroundDelay(1000)
            },
            PresentationChange::Music {
                cue: MusicCue::BattleTrack(3)
            },
            PresentationChange::Music {
                cue: MusicCue::BattlePlay
            },
            PresentationChange::Music {
                cue: MusicCue::BackgroundStop
            },
            PresentationChange::Music {
                cue: MusicCue::Volume(500)
            },
        ]
    );
    let music = snap.presentation.music;
    assert_eq!(music.background, SoundSwitch::Stopped);
    assert_eq!(music.battle, SoundSwitch::Playing);
    assert_eq!(
        (music.day_track, music.night_track, music.battle_track),
        (Some(7), Some(8), Some(3))
    );
    assert_eq!(
        (music.delay, music.volume_permille),
        (Some(1000), Some(500))
    );
    assert_eq!(w.presentation_stats().count("ignored_music_not_area"), 1);
}

#[test]
fn ambient_sound_routines_set_switches_and_report_cues() {
    let m = module(vec![
        d("AmbientSoundPlay", vec![area()]),
        d("AmbientSoundChangeDay", vec![area(), i(4)]),
        d("AmbientSoundChangeNight", vec![area(), i(5)]),
        d("AmbientSoundSetDayVolume", vec![area(), i(60)]),
        d("AmbientSoundSetNightVolume", vec![area(), i(30)]),
        d("AmbientSoundStop", vec![E::Invalid]),
    ]);
    let mut w = load(&m);
    let (events, snap) = w.step(&[]);
    assert_eq!(
        changes(&events),
        [
            PresentationChange::Ambient {
                cue: AmbientCue::Play
            },
            PresentationChange::Ambient {
                cue: AmbientCue::DayTrack(4)
            },
            PresentationChange::Ambient {
                cue: AmbientCue::NightTrack(5)
            },
            PresentationChange::Ambient {
                cue: AmbientCue::DayVolume(60)
            },
            PresentationChange::Ambient {
                cue: AmbientCue::NightVolume(30)
            },
        ]
    );
    let a = snap.presentation.ambient;
    assert_eq!(a.switch, SoundSwitch::Playing);
    assert_eq!(
        (a.day_track, a.night_track, a.day_volume, a.night_volume),
        (Some(4), Some(5), Some(60), Some(30))
    );
    assert_eq!(w.presentation_stats().count("ignored_ambient_not_area"), 1);
}

#[test]
fn sound_objects_play_stop_fade_and_take_a_volume() {
    let m = with_sound(module(vec![
        d("SoundObjectPlay", vec![tag("SYN_SOUND")]),
        d("SoundObjectSetVolume", vec![tag("SYN_SOUND"), i(80)]),
        d("SoundObjectFadeAndStop", vec![tag("SYN_SOUND"), f(1.5)]),
        d("SoundObjectPlay", vec![tag("SYN_SOUND")]),
        d("SoundObjectStop", vec![tag("SYN_SOUND")]),
        // Not a sound object: ignored.
        d("SoundObjectPlay", vec![tag("SYN_PLC")]),
    ]));
    let mut w = load(&m);
    let (events, snap) = w.step(&[]);
    let sound = EntityId::new(7, 0);
    let on = |cue| PresentationChange::Sound { entity: sound, cue };
    assert_eq!(
        changes(&events),
        [
            on(SoundCue::Play),
            on(SoundCue::Volume(80)),
            on(SoundCue::FadeAndStop { ticks: 90 }),
            on(SoundCue::Play),
            on(SoundCue::Stop),
        ]
    );
    assert_eq!(snap.presentation.sounds.len(), 1);
    let v = snap.presentation.sounds[0];
    assert_eq!((v.entity, v.playing, v.volume), (sound, false, Some(80)));
    assert_eq!(
        w.presentation_stats()
            .count("ignored_sound_not_a_sound_object"),
        1
    );
}

#[test]
fn play_sound_emits_named_resref_at_the_calling_entity_without_tag_lookup() {
    let mut m = TestModule::new();
    m.script(
        "t_spawn",
        vec![
            d("PlaySound", vec![s(" SYN_SOUND ")]),
            d("PlaySound", vec![s(" Some_Sound ")]),
        ],
    );
    m.hook("syn_c.utc", "ScriptSpawn", "t_spawn");
    let mut w = load(&m);
    let (events, snap) = w.step(&[]);
    assert_eq!(
        changes(&events),
        [
            PresentationChange::NamedSound {
                name: "syn_sound".into(),
                caller: EntityId::new(1, 0),
            },
            PresentationChange::NamedSound {
                name: "some_sound".into(),
                caller: EntityId::new(1, 0),
            },
        ]
    );
    assert!(snap.presentation.sounds.is_empty());
}

#[test]
fn play_sound_rejects_a_nonspatial_caller_without_an_emitter() {
    let mut w = load(&module(vec![d("PlaySound", vec![s("syn_sound")])]));
    let (events, snap) = w.step(&[]);
    assert!(changes(&events).is_empty());
    assert!(snap.presentation.sounds.is_empty());
    assert_eq!(
        w.presentation_stats()
            .count("ignored_named_sound_nonspatial_caller"),
        1
    );
}

#[test]
fn rumble_movies_and_the_interface_routines_are_events_and_state() {
    let m = module(vec![
        d(
            "SetGlobalNumber",
            vec![s("syn_num"), call("PlayRumblePattern", vec![i(3)])],
        ),
        d("StopRumblePattern", vec![i(3)]),
        d("QueueMovie", vec![s("Intro_One"), i(1)]),
        d("QueueMovie", vec![s("intro_two"), i(0)]),
        d("PlayMovieQueue", vec![i(1)]),
        d("PlayMovieQueue", vec![i(1)]),
        d("PlayMovie", vec![s("Solo")]),
        d(
            "SetGlobalBoolean",
            vec![s("syn_flag"), call("IsMoviePlaying", vec![])],
        ),
        d("EnableVideoEffect", vec![i(2)]),
        d("ShowTutorialWindow", vec![i(1)]),
        d("BarkString", vec![tag("SYN_CREATURE"), i(77)]),
        d("BarkString", vec![E::Invalid, i(78)]),
        d(
            "SetLightsaberPowered",
            vec![call("GetFirstPC", vec![]), i(1), i(1), i(0)],
        ),
        // A door is not a creature.
        d(
            "SetLightsaberPowered",
            vec![tag("SYN_DOOR"), i(1), i(1), i(1)],
        ),
    ]);
    let mut w = load(&m);
    let (events, snap) = w.step(&[]);
    let c = changes(&events);
    assert_eq!(
        c,
        [
            PresentationChange::Rumble {
                pattern: 3,
                start: true
            },
            PresentationChange::Rumble {
                pattern: 3,
                start: false
            },
            PresentationChange::MovieQueued {
                name: "intro_one".into(),
                skippable: true
            },
            PresentationChange::MovieQueued {
                name: "intro_two".into(),
                skippable: false
            },
            PresentationChange::MovieQueuePlayed {
                skippable: true,
                movies: 2
            },
            PresentationChange::MovieQueuePlayed {
                skippable: true,
                movies: 0
            },
            PresentationChange::Movie {
                name: "solo".into()
            },
            PresentationChange::VideoEffect { effect: Some(2) },
            PresentationChange::TutorialWindow { window: 1 },
            PresentationChange::Bark {
                entity: EntityId::new(1, 0),
                strref: 77
            },
            PresentationChange::Lightsaber {
                entity: EntityId::new(0, 0),
                overridden: true,
                powered: true,
                transition: false
            },
        ]
    );
    // PlayRumblePattern answers TRUE and no movie is ever "playing".
    assert_eq!(transition_common::num(&w, "syn_num"), Some(1));
    assert_eq!(transition_common::flag(&w, "syn_flag"), Some(false));
    assert_eq!(snap.presentation.video_effect, Some(2));
    assert_eq!(snap.presentation.lightsabers.len(), 1);
    assert!(w.presentation().movie_queue.is_empty());
    assert_eq!(w.presentation_stats().count("bark"), 1);
    assert_eq!(
        w.presentation_stats()
            .count("ignored_lightsaber_not_a_creature"),
        1
    );
    let m = module(vec![
        d("EnableVideoEffect", vec![i(2)]),
        d("DisableVideoEffect", vec![]),
    ]);
    let mut w = load(&m);
    let (_, snap) = w.step(&[]);
    assert_eq!(snap.presentation.video_effect, None);
}

/// A tutorial window pops up once: the second call for the same window sends
/// nothing and is counted, another window still shows.
#[test]
fn a_tutorial_window_shows_once() {
    let m = module(vec![
        d("ShowTutorialWindow", vec![i(2)]),
        d("ShowTutorialWindow", vec![i(2)]),
        d("ShowTutorialWindow", vec![i(0)]),
    ]);
    let mut w = load(&m);
    let (events, _) = w.step(&[]);
    assert_eq!(
        changes(&events),
        [
            PresentationChange::TutorialWindow { window: 2 },
            PresentationChange::TutorialWindow { window: 0 },
        ]
    );
    assert_eq!(w.presentation_stats().count("tutorial_window"), 2);
    assert_eq!(w.presentation_stats().count("tutorial_window_repeat"), 1);
    assert_eq!(
        w.presentation()
            .tutorial_shown
            .iter()
            .copied()
            .collect::<Vec<_>>(),
        [0, 2]
    );
}

// ---- the scripted attack --------------------------------------------------------

/// Rows of the synthetic `animations.2da` (the `name` column). `CutsceneAttack`
/// takes a row of this table. Row 3 and rows 114 and 115 are
/// the rows the old constant table gave to other clips (`meditate`,
/// `persuade`, `activate`); row 104 was `ANIMATION_FIREFORGET_SALUTE` and is
/// empty here.
const ROW_EMPTY: i32 = 0;
const ROW_MISSING_CLIP: i32 = 1;
const ROW_SALUTE: i32 = 3;
const ROW_SALUTE_AT_PERSUADE: i32 = 114;
const ROW_DIE_AT_ACTIVATE: i32 = 115;
const ROW_FORMER_SALUTE_CONSTANT: i32 = 104;
const ROW_COUNT: i32 = 116;

fn animations_2da() -> Vec<u8> {
    let mut t = TwoDa::new(vec!["name".into()]);
    for row in 0..ROW_COUNT {
        let name = match row {
            ROW_MISSING_CLIP => Some("Missing_Clip".to_owned()),
            ROW_SALUTE | ROW_SALUTE_AT_PERSUADE => Some("salute".to_owned()),
            ROW_DIE_AT_ACTIVATE => Some("die".to_owned()),
            _ => None,
        };
        t.push_row(vec![name]);
    }
    t.to_binary().expect("2da")
}

/// A `combatanimations.2da` with no row: the defenders use the generic
/// reactions.
fn combat_animations_2da() -> Vec<u8> {
    TwoDa::new(vec!["hits".into()]).to_binary().expect("2da")
}

/// The combat module with a `salute` clip (row `ROW_SALUTE` of the synthetic `animations.2da`) of
/// 1 s with a `hit` event at 0.5 s on the shared model, so a scripted
/// attack's hit is at 30 ticks.
fn duel_module(script: Vec<St>) -> TestModule {
    let mut m = combat_common::module();
    let mut model = SyntheticModel::new("syn_mc");
    for (name, length, events) in [
        ("salute", 1.0, vec![(0.5, "Hit".to_owned())]),
        ("die", 2.0, Vec::new()),
    ] {
        model.animations.push(SynAnimation {
            name: name.to_owned(),
            length,
            transition: 0.0,
            root: "syn_mc".to_owned(),
            events,
            nodes: vec![("syn_mc".to_owned(), None, Vec::new())],
        });
    }
    m.file("syn_mc.mdl", model.build().0);
    m.file("animations.2da", animations_2da());
    m.file("combatanimations.2da", combat_animations_2da());
    m.script("t_load", script).on_module_load("t_load");
    m
}

/// `AssignCommand(attacker, CutsceneAttack(target, animation, result, damage))`.
fn scripted(animation: i32, result: i32, damage: i32) -> St {
    d(
        "AssignCommand",
        vec![
            call("GetFirstPC", vec![]),
            act(vec![d(
                "CutsceneAttack",
                vec![tag("SYN_CREATURE"), i(animation), i(result), i(damage)],
            )]),
        ],
    )
}

fn creature_hp(w: &World) -> i32 {
    w.sheet(combat_common::creature())
        .expect("sheet")
        .hit_points
}

#[test]
fn a_cutscene_attack_starts_the_animation_and_the_hit_lands_at_its_hit_event() {
    let mut w = combat_common::load(&duel_module(vec![scripted(ROW_SALUTE, 1, 5)]), 1);
    let (events, _) = w.step(&[]);
    // Tick 1: the attack starts; the hit is at tick 31 (30 ticks later).
    let started = events
        .iter()
        .find_map(|e| match e {
            CoreEvent::CutsceneAttack {
                tick,
                attacker,
                target,
                animation,
                result,
                damage,
                hit_tick,
                ..
            } => Some((
                *tick, *attacker, *target, *animation, *result, *damage, *hit_tick,
            )),
            _ => None,
        })
        .expect("CutsceneAttack event");
    assert_eq!(
        started,
        (
            Tick(1),
            combat_common::player(),
            combat_common::creature(),
            ROW_SALUTE,
            1,
            5,
            Tick(31)
        )
    );
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::AnimationStarted { entity, animation, ticks: Some(60), .. }
            if *entity == combat_common::player() && animation == "salute"
    )));
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, CoreEvent::AttackResolved { .. })),
        "no dice are rolled"
    );
    assert_eq!(creature_hp(&w), 20);
    let rest = run(&mut w, 29);
    assert!(!rest.iter().any(|e| matches!(e, CoreEvent::Damaged { .. })));
    assert_eq!(creature_hp(&w), 20);
    let at_hit = w.step(&[]).0;
    assert_eq!(creature_hp(&w), 15);
    assert!(at_hit.iter().any(|e| matches!(
        e,
        CoreEvent::Damaged {
            tick: Tick(31),
            amount: 5,
            applied: 5,
            cause: DamageCause::Cutscene,
            source: Some(s),
            ..
        } if *s == combat_common::player()
    )));
    // The attacker faces the target, and combat remembers the attack.
    let (_, facing) = w.placement(combat_common::player()).expect("player");
    assert_eq!(facing, Facing(49_152), "the creature stands east");
    let c = w.combatant(combat_common::player()).expect("combatant");
    assert_eq!(c.last_target, Some(combat_common::creature()));
    assert!(c.last_result.is_some());
    assert_eq!(w.presentation_stats().count("cutscene_hit"), 1);
}

#[test]
fn an_unknown_animation_hits_at_the_default_tick() {
    let mut w = combat_common::load(&duel_module(vec![scripted(9_999, 2, 4)]), 1);
    let events = w.step(&[]).0;
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::CutsceneAttack {
            hit_tick: Tick(91),
            animation: 9_999,
            ..
        }
    )));
    run(&mut w, 89);
    assert_eq!(creature_hp(&w), 20);
    run(&mut w, 1);
    assert_eq!(
        creature_hp(&w),
        16,
        "a critical hit lands the script's damage"
    );
    assert_eq!(
        w.presentation_stats().count("cutscene_attack"),
        1,
        "an animation the tables do not know does not stop the attack"
    );
}

#[test]
fn misses_and_other_results_and_zero_damage_deal_nothing() {
    // 4 is a miss, 5 is resisted, 0 is invalid; a hit of damage 0 is a hit
    // that deals nothing.
    let script = vec![
        scripted(ROW_SALUTE, 4, 9),
        scripted(ROW_SALUTE, 5, 9),
        scripted(ROW_SALUTE, 0, 9),
        scripted(ROW_SALUTE, 1, 0),
    ];
    let mut w = combat_common::load(&duel_module(script), 1);
    run(&mut w, 200);
    assert_eq!(creature_hp(&w), 20);
    assert_eq!(w.presentation_stats().count("cutscene_attack"), 4);
    assert_eq!(w.presentation_stats().count("cutscene_hit"), 0);
    // Only the miss is stored as the attacker's last result.
    assert_eq!(
        w.presentation_stats().count("cutscene_result_not_stored"),
        2
    );
}

#[test]
fn a_hit_on_a_creature_that_died_meanwhile_is_dropped() {
    // Two lethal hits due in the same tick: the first kills, the second is
    // dropped.
    let script = vec![scripted(ROW_SALUTE, 1, 50), scripted(ROW_SALUTE, 1, 50)];
    let mut w = combat_common::load(&duel_module(script), 1);
    let events = run(&mut w, 40);
    assert_eq!(creature_hp(&w), 0);
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e, CoreEvent::Damaged { .. }))
            .count(),
        1
    );
    assert!(events.iter().any(|e| matches!(e, CoreEvent::Died { .. })));
    assert_eq!(w.presentation_stats().count("cutscene_hit"), 1);
    assert_eq!(w.presentation_stats().count("cutscene_hit_dropped"), 1);
}

#[test]
fn a_cutscene_attack_by_or_on_something_that_is_not_a_creature_is_ignored() {
    let script = vec![
        // OBJECT_SELF is the module here.
        d(
            "CutsceneAttack",
            vec![tag("SYN_CREATURE"), i(ROW_SALUTE), i(1), i(5)],
        ),
        // A door as the target; the player as its own target.
        d(
            "AssignCommand",
            vec![
                call("GetFirstPC", vec![]),
                act(vec![
                    d(
                        "CutsceneAttack",
                        vec![tag("SYN_DOOR"), i(ROW_SALUTE), i(1), i(5)],
                    ),
                    d(
                        "CutsceneAttack",
                        vec![call("GetFirstPC", vec![]), i(ROW_SALUTE), i(1), i(5)],
                    ),
                    d(
                        "CutsceneAttack",
                        vec![E::Invalid, i(ROW_SALUTE), i(1), i(5)],
                    ),
                ]),
            ],
        ),
    ];
    let mut w = combat_common::load(&duel_module(script), 1);
    let events = run(&mut w, 100);
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, CoreEvent::CutsceneAttack { .. }))
    );
    assert_eq!(creature_hp(&w), 20);
    assert_eq!(
        w.presentation_stats()
            .count("ignored_cutscene_attack_object"),
        4
    );
}

// ---- determinism ----------------------------------------------------------------

fn busy_script() -> Vec<St> {
    vec![
        d(
            "SetGlobalFadeOut",
            vec![f(0.25), f(1.0), f(0.1), f(0.2), f(0.3)],
        ),
        d("MusicBackgroundPlay", vec![area()]),
        d("SetCameraFacing", vec![f(33.0)]),
        d("SetAreaUnescapable", vec![i(1)]),
        d(
            "DelayCommand",
            vec![
                f(1.0),
                act(vec![d("SetGlobalFadeIn", vec![f(0.5), f(2.0)])]),
            ],
        ),
        scripted(ROW_SALUTE, 1, 5),
    ]
}

#[test]
fn presentation_runs_are_deterministic_and_the_view_is_hashed() {
    let hash = |script: Vec<St>| {
        let mut w = combat_common::load(&duel_module(script), 7);
        let mut events = Vec::new();
        let mut snap = w.snapshot();
        for _ in 0..400 {
            let (e, s) = w.step(&[]);
            events.extend(e);
            snap = s;
        }
        determinism_hash(&events, &snap).expect("hash")
    };
    assert_eq!(hash(busy_script()), hash(busy_script()));
    // A different fade changes the hash: the view and the events are in it.
    let mut other = busy_script();
    other[0] = d(
        "SetGlobalFadeOut",
        vec![f(0.25), f(1.5), f(0.1), f(0.2), f(0.3)],
    );
    assert_ne!(hash(busy_script()), hash(other));
}

// ---- the defender of a scripted attack reacts at the hit ------------------

/// The duel module with the generic damage and dodge reactions on the shared model.
fn duel_module_with_reactions(script: Vec<St>) -> TestModule {
    let mut m = duel_module(script);
    let mut model = SyntheticModel::new("syn_mc");
    for (name, length, events) in [
        ("salute", 1.0, vec![(0.5, "Hit".to_owned())]),
        ("g8d1", 1.0, Vec::new()),
        ("g8g1", 1.0, Vec::new()),
        // The authored responses of `authored_world`.
        ("ready", 0.5, Vec::new()),
        ("flinch", 0.75, Vec::new()),
        ("dodge", 0.5, Vec::new()),
        ("die", 2.0, Vec::new()),
    ] {
        model.animations.push(SynAnimation {
            name: name.to_owned(),
            length,
            transition: 0.0,
            root: "syn_mc".to_owned(),
            events,
            nodes: vec![("syn_mc".to_owned(), None, Vec::new())],
        });
    }
    m.file("syn_mc.mdl", model.build().0);
    m
}

fn creature_clips(events: &[CoreEvent]) -> Vec<(String, u64)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::AnimationStarted {
                entity,
                animation,
                tick,
                ..
            } if *entity == combat_common::creature() => Some((animation.clone(), tick.0)),
            _ => None,
        })
        .collect()
}

#[test]
fn the_target_of_a_scripted_hit_flinches_at_the_hit_event() {
    // Result 1 (a hit), the "salute" clip: its hit is at tick 31.
    let mut w = combat_common::load(
        &duel_module_with_reactions(vec![scripted(ROW_SALUTE, 1, 5)]),
        1,
    );
    let mut events = w.step(&[]).0;
    assert!(
        creature_clips(&events).is_empty(),
        "nothing before the blow"
    );
    events.extend(run(&mut w, 40));
    assert_eq!(creature_clips(&events), vec![("g8d1".to_owned(), 31)]);
    assert_eq!(w.combat_stats().reactions.get("cutscene:delayed"), Some(&1));
}

#[test]
fn the_target_of_a_scripted_miss_dodges_and_an_unknown_result_shows_nothing() {
    // Result 4 is ATTACK_RESULT_MISS in the synthetic declarations.
    let mut w = combat_common::load(
        &duel_module_with_reactions(vec![scripted(ROW_SALUTE, 4, 0)]),
        1,
    );
    let mut events = w.step(&[]).0;
    events.extend(run(&mut w, 40));
    assert_eq!(creature_clips(&events), vec![("g8g1".to_owned(), 31)]);
    assert_eq!(creature_hp(&w), 20);

    let mut w = combat_common::load(
        &duel_module_with_reactions(vec![scripted(ROW_SALUTE, 99, 0)]),
        1,
    );
    let mut events = w.step(&[]).0;
    events.extend(run(&mut w, 40));
    assert!(creature_clips(&events).is_empty());
}

#[test]
fn a_parried_or_deflected_scripted_blow_is_answered_like_a_miss_and_deals_nothing() {
    // C12: 8 is ATTACK_RESULT_PARRIED, 9 DEFLECTED. The defender dodges or parries, no damage
    // lands even with a damage figure, and the result is not stored as the attacker's last one.
    for result in [8, 9] {
        let mut w = combat_common::load(
            &duel_module_with_reactions(vec![scripted(ROW_SALUTE, result, 7)]),
            1,
        );
        let mut events = w.step(&[]).0;
        events.extend(run(&mut w, 60));
        assert_eq!(
            creature_clips(&events),
            vec![("g8g1".to_owned(), 31)],
            "result {result}"
        );
        assert_eq!(creature_hp(&w), 20);
        assert_eq!(w.presentation_stats().count("cutscene_result_blocked"), 1);
        assert_eq!(w.presentation_stats().count("cutscene_hit"), 0);
    }
    // Resisted (5) and failed (6) stay without a reaction and are counted.
    let mut w = combat_common::load(
        &duel_module_with_reactions(vec![scripted(ROW_SALUTE, 5, 7), scripted(ROW_SALUTE, 6, 7)]),
        1,
    );
    let mut events = w.step(&[]).0;
    events.extend(run(&mut w, 60));
    assert!(creature_clips(&events).is_empty());
    assert_eq!(
        w.presentation_stats().count("cutscene_result_no_reaction"),
        2
    );
}

#[test]
fn a_scripted_attack_with_no_attack_clip_shows_no_reaction() {
    // An animation the tables do not know has no clip on the model.
    let mut w = combat_common::load(&duel_module_with_reactions(vec![scripted(9_999, 1, 4)]), 1);
    let mut events = w.step(&[]).0;
    events.extend(run(&mut w, 100));
    assert!(creature_clips(&events).is_empty());
    assert_eq!(creature_hp(&w), 16, "the damage still lands");
    assert_eq!(w.presentation_stats().count("cutscene_reaction_no_clip"), 1);
}

// ---- authored reactions of a scripted attack (ADR-0036 amendment 5) -------------

/// The duel module whose defenders also have the authored ready, flinch and
/// dodge clips, and a `combatanimations` mapping of `salute` for every wield:
/// a blow that lands is answered by `ready` (the parry column), a miss by
/// `dodge`, and `flinch` is the damage column's clip.
fn authored_world(script: Vec<St>, parry: Option<&str>) -> World {
    use cotoroid_core::combat::animation::{CombatAnimationCatalog, CombatAnimationEntry};
    let m = duel_module_with_reactions(script);
    let mut w = combat_common::load(&m, 1);
    let entry = CombatAnimationEntry {
        hits: 1,
        damage: std::array::from_fn(|_| Some("flinch".to_owned())),
        dodge: std::array::from_fn(|_| Some("dodge".to_owned())),
        parry: std::array::from_fn(|_| parry.map(str::to_owned)),
    };
    let mut catalog = CombatAnimationCatalog::default();
    catalog.set_row_names((0..ROW_COUNT).map(|row| match row {
        ROW_SALUTE | ROW_SALUTE_AT_PERSUADE => Some("salute".to_owned()),
        _ => None,
    }));
    catalog.insert_entry("salute", entry);
    w.set_combat_animation_catalog(catalog);
    w
}

#[test]
fn a_scripted_blow_that_lands_gets_the_mapped_ready_response_with_the_attack_clip() {
    // The defender's response is booked with the
    // attacker's clip, not at the hit event, and it is the ready response
    // of the mapping, not the damage column's flinch.
    for damage in [0, 5] {
        let mut w = authored_world(vec![scripted(ROW_SALUTE, 1, damage)], Some("ready"));
        let mut events = w.step(&[]).0;
        let attack_tick = events.iter().find_map(|e| match e {
            CoreEvent::AnimationStarted { entity, tick, .. }
                if *entity == combat_common::player() =>
            {
                Some(tick.0)
            }
            _ => None,
        });
        events.extend(run(&mut w, 60));
        assert_eq!(
            creature_clips(&events),
            vec![("ready".to_owned(), attack_tick.expect("attack clip"))],
            "damage {damage}"
        );
        assert_eq!(creature_hp(&w), 20 - damage, "the damage still lands");
        assert_eq!(w.combat_stats().reactions.get("cutscene:started"), Some(&1));
        assert_eq!(w.combat_stats().reactions.get("cutscene:delayed"), None);
    }
}

#[test]
fn a_critical_scripted_blow_takes_the_same_mapped_response() {
    // A critical result alone is no distinct flinch.
    let mut w = authored_world(vec![scripted(ROW_SALUTE, 2, 5)], Some("ready"));
    let mut events = w.step(&[]).0;
    events.extend(run(&mut w, 60));
    assert_eq!(creature_clips(&events), vec![("ready".to_owned(), 1)]);
}

#[test]
fn a_scripted_miss_starts_the_mapped_dodge_with_the_attack_clip() {
    let mut w = authored_world(vec![scripted(ROW_SALUTE, 4, 0)], Some("ready"));
    let mut events = w.step(&[]).0;
    events.extend(run(&mut w, 60));
    assert_eq!(creature_clips(&events), vec![("dodge".to_owned(), 1)]);
}

#[test]
fn a_table_without_a_parry_mapping_gives_a_scripted_hit_its_damage_reaction_at_once() {
    let mut w = authored_world(vec![scripted(ROW_SALUTE, 1, 5)], None);
    let mut events = w.step(&[]).0;
    events.extend(run(&mut w, 60));
    assert_eq!(creature_clips(&events), vec![("flinch".to_owned(), 1)]);
}

#[test]
fn the_pose_of_a_lethal_scripted_blow_is_requested_before_the_death() {
    // The paired pose first, the death at the hit.
    let mut w = authored_world(vec![scripted(ROW_SALUTE, 1, 50)], Some("ready"));
    let mut events = w.step(&[]).0;
    events.extend(run(&mut w, 60));
    let pose = events.iter().position(|e| {
        matches!(e, CoreEvent::AnimationStarted { entity, animation, .. }
            if *entity == combat_common::creature() && animation == "ready")
    });
    let death = events
        .iter()
        .position(|e| matches!(e, CoreEvent::Died { .. }));
    assert!(pose.is_some() && death.is_some(), "{events:?}");
    assert!(pose < death, "pose {pose:?} before death {death:?}");
    assert_eq!(creature_hp(&w), 0);
}

#[test]
fn a_reaction_never_cuts_the_defenders_own_running_attack_clip() {
    // The creature swings at the player and, in the same step, the player's
    // scripted blow lands on the creature: the creature's own clip owns its
    // slot, so no response is booked for it.
    let creature_swings = d(
        "AssignCommand",
        vec![
            tag("SYN_CREATURE"),
            act(vec![d(
                "CutsceneAttack",
                vec![call("GetFirstPC", vec![]), i(ROW_SALUTE), i(4), i(0)],
            )]),
        ],
    );
    let mut w = authored_world(
        vec![creature_swings, scripted(ROW_SALUTE, 1, 5)],
        Some("ready"),
    );
    let mut events = w.step(&[]).0;
    events.extend(run(&mut w, 100));
    assert_eq!(
        creature_clips(&events),
        vec![("salute".to_owned(), 1)],
        "only its own swing"
    );
    assert_eq!(
        w.combat_stats()
            .reactions
            .get("cutscene:skipped_busyreactionactive"),
        Some(&1)
    );
    assert_eq!(creature_hp(&w), 15, "the damage still lands");
}

#[test]
fn a_waiting_reaction_is_dropped_when_its_defender_starts_its_own_swing() {
    // A generic reaction waits for the hit event (tick 31); the creature
    // swings at tick 16, so the flinch would cut the swing.
    let creature_swings = d(
        "DelayCommand",
        vec![
            f(0.25),
            act(vec![d(
                "AssignCommand",
                vec![
                    tag("SYN_CREATURE"),
                    act(vec![d(
                        "CutsceneAttack",
                        vec![call("GetFirstPC", vec![]), i(ROW_SALUTE), i(4), i(0)],
                    )]),
                ],
            )]),
        ],
    );
    let mut w = combat_common::load(
        &duel_module_with_reactions(vec![scripted(ROW_SALUTE, 1, 5), creature_swings]),
        1,
    );
    let mut events = w.step(&[]).0;
    events.extend(run(&mut w, 100));
    let clips = creature_clips(&events);
    assert_eq!(clips.len(), 1, "{clips:?}");
    assert_eq!(clips[0].0, "salute");
}

// ---- the animation argument is an animations.2da row (ADR-0029 amendment 2) ---------

fn attacker_clips(events: &[CoreEvent]) -> Vec<(String, Option<u64>)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::AnimationStarted {
                entity,
                animation,
                ticks,
                ..
            } if *entity == combat_common::player() => Some((animation.clone(), *ticks)),
            _ => None,
        })
        .collect()
}

fn hit_tick_of(events: &[CoreEvent]) -> Option<u64> {
    events.iter().find_map(|e| match e {
        CoreEvent::CutsceneAttack { hit_tick, .. } => Some(hit_tick.0),
        _ => None,
    })
}

#[test]
fn rows_the_old_table_gave_to_other_clips_play_the_clip_the_row_names() {
    // Row 114 was `persuade` and row 115 `activate` in the constant table;
    // the synthetic rows name `salute` and `die`.
    let mut w = combat_common::load(
        &duel_module(vec![scripted(ROW_SALUTE_AT_PERSUADE, 1, 5)]),
        1,
    );
    let events = w.step(&[]).0;
    assert_eq!(
        attacker_clips(&events),
        vec![("salute".to_owned(), Some(60))]
    );
    assert_eq!(hit_tick_of(&events), Some(31), "the clip's hit event");
    assert_eq!(w.presentation_stats().count("cutscene_animation_clip"), 1);

    let mut w = combat_common::load(&duel_module(vec![scripted(ROW_DIE_AT_ACTIVATE, 1, 5)]), 1);
    let events = w.step(&[]).0;
    assert_eq!(attacker_clips(&events), vec![("die".to_owned(), Some(120))]);
    assert_eq!(
        hit_tick_of(&events),
        Some(91),
        "a clip with no hit event hits at the default tick"
    );
}

#[test]
fn the_rows_of_the_scripted_attack_are_resolved_through_the_content_not_the_constants() {
    // 104 was ANIMATION_FIREFORGET_SALUTE; here its row has no name.
    let mut w = combat_common::load(
        &duel_module(vec![scripted(ROW_FORMER_SALUTE_CONSTANT, 1, 5)]),
        1,
    );
    let events = w.step(&[]).0;
    assert!(attacker_clips(&events).is_empty());
    assert_eq!(hit_tick_of(&events), Some(91));
    assert_eq!(
        w.presentation_stats().count("cutscene_animation_row_empty"),
        1
    );
}

#[test]
fn a_row_that_is_empty_out_of_range_or_negative_plays_nothing_and_the_damage_lands() {
    let script = vec![
        scripted(ROW_EMPTY, 1, 1),
        scripted(9_999, 1, 1),
        scripted(-1, 1, 1),
        scripted(i32::MAX, 1, 1),
        scripted(i32::MIN, 1, 1),
    ];
    let mut w = combat_common::load(&duel_module(script), 1);
    let mut events = w.step(&[]).0;
    assert!(attacker_clips(&events).is_empty());
    events.extend(run(&mut w, 100));
    let s = w.presentation_stats();
    assert_eq!(s.count("cutscene_animation_row_empty"), 1);
    assert_eq!(s.count("cutscene_animation_row_out_of_range"), 4);
    assert_eq!(s.count("cutscene_attack"), 5);
    assert_eq!(s.count("cutscene_hit"), 5, "every scripted hit lands");
    assert_eq!(creature_hp(&w), 15);
}

#[test]
fn a_row_naming_a_clip_the_model_lacks_plays_nothing() {
    let mut w = combat_common::load(&duel_module(vec![scripted(ROW_MISSING_CLIP, 1, 5)]), 1);
    let mut events = w.step(&[]).0;
    assert!(attacker_clips(&events).is_empty());
    assert_eq!(hit_tick_of(&events), Some(91));
    events.extend(run(&mut w, 100));
    assert_eq!(creature_hp(&w), 15);
    assert_eq!(
        w.presentation_stats()
            .count("cutscene_animation_clip_missing"),
        1
    );
}

#[test]
fn a_model_with_a_default_clip_plays_it_for_a_row_it_lacks_and_no_reaction_follows() {
    let mut m = duel_module(vec![scripted(ROW_MISSING_CLIP, 1, 5)]);
    let mut model = SyntheticModel::new("syn_mc");
    for (name, length) in [("default", 0.5), ("g8d1", 1.0), ("die", 2.0)] {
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
    let mut w = combat_common::load(&m, 1);
    let mut events = w.step(&[]).0;
    assert_eq!(
        attacker_clips(&events),
        vec![("default".to_owned(), Some(30))]
    );
    assert_eq!(hit_tick_of(&events), Some(91));
    events.extend(run(&mut w, 100));
    assert!(creature_clips(&events).is_empty());
    let s = w.presentation_stats();
    assert_eq!(s.count("cutscene_animation_fell_back_to_default"), 1);
    assert_eq!(s.count("cutscene_reaction_no_clip"), 1);
}

#[test]
fn without_an_animations_table_the_attack_plays_no_clip_and_is_counted() {
    // The bare combat module has no `animations.2da`.
    let mut m = combat_common::module();
    m.script("t_load", vec![scripted(ROW_SALUTE, 1, 5)])
        .on_module_load("t_load");
    let mut w = combat_common::load(&m, 1);
    let mut events = w.step(&[]).0;
    assert!(attacker_clips(&events).is_empty());
    events.extend(run(&mut w, 100));
    assert_eq!(creature_hp(&w), 15);
    assert_eq!(
        w.presentation_stats().count("cutscene_animation_no_table"),
        1
    );
}

#[test]
fn the_defender_reacts_at_the_hit_event_of_a_clip_a_former_constant_collided_with() {
    // Row 114 (was `persuade`) names `salute`, whose hit event is at tick 31.
    let mut w = combat_common::load(
        &duel_module_with_reactions(vec![scripted(ROW_SALUTE_AT_PERSUADE, 1, 5)]),
        1,
    );
    let mut events = w.step(&[]).0;
    assert!(creature_clips(&events).is_empty());
    events.extend(run(&mut w, 40));
    assert_eq!(creature_clips(&events), vec![("g8d1".to_owned(), 31)]);
    assert_eq!(creature_hp(&w), 15);
    assert_eq!(w.presentation_stats().count("cutscene_reaction_no_clip"), 0);
}

#[test]
fn the_animation_rows_are_part_of_the_content_fingerprint() {
    use cotoroid_core::world_save::ContentManifest;
    let fingerprint = |rows: &[Option<&str>]| {
        let mut w = combat_common::load(&duel_module(Vec::new()), 1);
        let mut catalog = cotoroid_core::combat::animation::CombatAnimationCatalog::default();
        catalog.set_row_names(rows.iter().map(|r| r.map(str::to_owned)));
        w.set_combat_animation_catalog(catalog);
        ContentManifest::of(&w).expect("manifest").fingerprint("p")
    };
    let a = fingerprint(&[None, Some("salute")]);
    assert_eq!(
        a,
        fingerprint(&[None, Some("SALUTE")]),
        "names are lowercased"
    );
    assert_ne!(a, fingerprint(&[None, Some("bow")]));
    assert_ne!(a, fingerprint(&[Some("salute"), None]));
    let text = {
        let w = combat_common::load(&duel_module(Vec::new()), 1);
        ContentManifest::of(&w)
            .expect("manifest")
            .canonical_text("p")
    };
    assert!(text.starts_with("cotoroid-content-1\n"));
}

#[test]
fn set_fixed_variance_tells_the_frontend_a_playback_rate_and_keeps_no_state() {
    let m = with_sound(module(vec![
        d("SoundObjectPlay", vec![tag("SYN_SOUND")]),
        d(
            "SoundObjectSetFixedVariance",
            vec![tag("SYN_SOUND"), f(1.5)],
        ),
        d(
            "SoundObjectSetFixedVariance",
            vec![tag("SYN_SOUND"), f(9.0)],
        ),
        // Not a sound object: ignored.
        d("SoundObjectSetFixedVariance", vec![tag("SYN_PLC"), f(2.0)]),
    ]));
    let mut w = load(&m);
    let (events, snap) = w.step(&[]);
    let sound = EntityId::new(7, 0);
    let on = |cue| PresentationChange::Sound { entity: sound, cue };
    assert_eq!(
        changes(&events),
        [
            on(SoundCue::Play),
            on(SoundCue::PlaybackRate { rate_milli: 1500 }),
            on(SoundCue::PlaybackRate { rate_milli: 2000 }),
        ]
    );
    assert_eq!(snap.presentation.sounds.len(), 1);
    assert_eq!(snap.presentation.sounds[0].volume, None);
}

// ---- a scripted deflection of a bolt leads the bolt ----------------------

/// A world where the player, the scripted attacker, holds a blaster pistol
/// (or nothing when `ranged` is false), so `CutsceneAttack` is a ranged attack.
fn scripted_shooter(result: i32, ranged: bool) -> World {
    use cotoroid_core::items::slots::RIGHT_WEAPON;
    use cotoroid_core::items::store::{Item, ItemLocation};
    let mut m = duel_module_with_reactions(vec![scripted(ROW_SALUTE, result, 7)]);
    let mut t = TwoDa::new(
        [
            "label",
            "equipableslots",
            "itemclass",
            "weaponwield",
            "weapontype",
            "rangedweapon",
            "numdice",
            "dietoroll",
            "critthreat",
            "crithitmult",
        ]
        .iter()
        .map(|c| (*c).to_owned())
        .collect(),
    );
    t.push_row(
        [
            "Pistol",
            "0x0030",
            "w_blstrpstl",
            "4",
            "1",
            "1",
            "1",
            "6",
            "1",
            "2",
        ]
        .iter()
        .map(|c| Some((*c).to_owned()))
        .collect(),
    );
    m.file("baseitems.2da", t.to_binary().expect("2da"));
    let mut w = combat_common::load(&m, 1);
    if ranged {
        w.add_item(Item {
            template: None,
            tag: "syn_pistol".into(),
            base_item: 0,
            stack_size: 1,
            charges: 0,
            plot: false,
            identified: true,
            stolen: false,
            droppable: true,
            non_equippable: false,
            properties: 0,
            props: Vec::new(),
            model_variation: 1,
            texture_variation: 0,
            value: 0,
            text: None,
            upgrades: Vec::new(),
            arrived: 0,
            location: ItemLocation::Equipped {
                owner: combat_common::player(),
                slot: RIGHT_WEAPON,
            },
        })
        .expect("equip pistol");
    }
    w
}

#[test]
fn a_scripted_deflection_by_a_ranged_attacker_starts_the_pose_six_ticks_before_the_bolt() {
    // The salute clip's hit is at tick 31; a parried (8) or deflected (9) bolt's
    // pose starts at 25, once.
    for result in [8, 9] {
        let mut w = scripted_shooter(result, true);
        let mut events = w.step(&[]).0;
        events.extend(run(&mut w, 60));
        assert_eq!(
            creature_clips(&events),
            vec![("g8g1".to_owned(), 25)],
            "result {result}"
        );
    }
}

#[test]
fn a_scripted_miss_or_a_melee_deflection_keeps_the_pose_at_the_hit() {
    let mut w = scripted_shooter(4, true);
    let mut events = w.step(&[]).0;
    events.extend(run(&mut w, 60));
    assert_eq!(creature_clips(&events), vec![("g8g1".to_owned(), 31)]);
    let mut w = scripted_shooter(9, false);
    let mut events = w.step(&[]).0;
    events.extend(run(&mut w, 60));
    assert_eq!(creature_clips(&events), vec![("g8g1".to_owned(), 31)]);
}

/// An attack request whose animation row has no name (empty, out of range or
/// no table) plays the attacker's idle; the damage still lands at the
/// default tick and no reaction follows. A row that names a clip the model
/// lacks keeps playing nothing.
#[test]
fn an_attack_with_an_unnamed_animation_plays_the_attackers_idle() {
    let build = |row: i32| {
        let mut m = duel_module(vec![scripted(row, 1, 5)]);
        let mut model = SyntheticModel::new("syn_mc");
        for (name, length) in [("pause1", 1.5), ("die", 2.0)] {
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
        m
    };
    for row in [ROW_EMPTY, 9_999, -1] {
        let mut w = combat_common::load(&build(row), 1);
        let mut events = w.step(&[]).0;
        assert_eq!(
            attacker_clips(&events),
            vec![("pause1".to_owned(), Some(90))],
            "row {row}"
        );
        assert_eq!(hit_tick_of(&events), Some(91), "row {row}");
        events.extend(run(&mut w, 100));
        assert_eq!(creature_hp(&w), 15, "row {row}");
        assert_eq!(
            w.presentation_stats()
                .count("cutscene_animation_idle_fallback"),
            1
        );
    }
    let mut w = combat_common::load(&build(ROW_MISSING_CLIP), 1);
    let events = w.step(&[]).0;
    assert!(attacker_clips(&events).is_empty());
}
