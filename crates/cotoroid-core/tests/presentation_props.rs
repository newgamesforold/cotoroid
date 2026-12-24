// SPDX-License-Identifier: GPL-3.0-or-later

//! Property test (ADR-0029): random presentation scripts (fades with any
//! float, cameras, music, sounds, movies, interface routines, scripted
//! attacks) never panic, keep the fade within its bounds, and replay to the
//! same hash.

use crate::combat_common;
use crate::scripts_common;

use cotoroid_core::determinism_hash;
use cotoroid_formats::mdl::synthetic::{SynAnimation, SyntheticModel};
use cotoroid_protocol::FadePhase;
use proptest::prelude::*;
use scripts_common::{E, St, TestModule, act, call, d, s, tag};

fn float() -> impl Strategy<Value = E> {
    prop_oneof![
        (-1.0f32..4.0).prop_map(E::F),
        Just(E::F(f32::NAN)),
        Just(E::F(f32::INFINITY)),
        Just(E::F(f32::NEG_INFINITY)),
        Just(E::F(0.0)),
        Just(E::F(1.0e9)),
    ]
}

fn int() -> impl Strategy<Value = E> {
    prop_oneof![(-3i32..12).prop_map(E::I), any::<i32>().prop_map(E::I)]
}

fn object() -> impl Strategy<Value = E> {
    prop_oneof![
        Just(E::SelfObj),
        Just(E::Invalid),
        Just(tag("SYN_CREATURE")),
        Just(tag("SYN_DOOR")),
        Just(tag("nobody")),
        Just(call("GetFirstPC", vec![])),
        Just(call("GetArea", vec![E::SelfObj])),
        Just(call("GetModule", vec![])),
    ]
}

fn text() -> impl Strategy<Value = E> {
    prop_oneof![
        Just(s("")),
        Just(s("A Name")),
        Just(s("syn_sound")),
        "[a-zA-Z_ ]{0,12}".prop_map(|t| s(&t)),
    ]
}

fn call_strategy() -> impl Strategy<Value = St> {
    let fades = (float(), float(), float(), float(), float(), any::<bool>()).prop_map(
        |(a, b, c, e, g, out)| {
            d(
                if out {
                    "SetGlobalFadeOut"
                } else {
                    "SetGlobalFadeIn"
                },
                vec![a, b, c, e, g],
            )
        },
    );
    let area_ints = (
        prop_oneof![
            Just("MusicBackgroundSetDelay"),
            Just("MusicBackgroundChangeDay"),
            Just("MusicBackgroundChangeNight"),
            Just("MusicBattleChange"),
            Just("AmbientSoundChangeDay"),
            Just("AmbientSoundChangeNight"),
            Just("AmbientSoundSetDayVolume"),
            Just("AmbientSoundSetNightVolume"),
            Just("SoundObjectSetVolume"),
            Just("SetCameraMode"),
            Just("BarkString"),
        ],
        object(),
        int(),
    )
        .prop_map(|(n, o, v)| d(n, vec![o, v]));
    let objects = (
        prop_oneof![
            Just("MusicBackgroundPlay"),
            Just("MusicBackgroundStop"),
            Just("MusicBattlePlay"),
            Just("MusicBattleStop"),
            Just("AmbientSoundPlay"),
            Just("AmbientSoundStop"),
            Just("SoundObjectPlay"),
            Just("SoundObjectStop"),
        ],
        object(),
    )
        .prop_map(|(n, o)| d(n, vec![o]));
    let ints = (
        prop_oneof![
            Just("SetAreaUnescapable"),
            Just("PlayRumblePattern"),
            Just("StopRumblePattern"),
            Just("EnableVideoEffect"),
            Just("ShowTutorialWindow"),
            Just("PlayMovieQueue"),
        ],
        int(),
    )
        .prop_map(|(n, v)| d(n, vec![v]));
    let texts = (prop_oneof![Just("PlaySound"), Just("PlayMovie")], text())
        .prop_map(|(n, t)| d(n, vec![t]));
    let misc = prop_oneof![
        float().prop_map(|v| d("SetCameraFacing", vec![v])),
        float().prop_map(|v| d("SetMusicVolume", vec![v])),
        (object(), float()).prop_map(|(o, v)| d("SoundObjectFadeAndStop", vec![o, v])),
        (text(), int()).prop_map(|(t, v)| d("QueueMovie", vec![t, v])),
        (int(), int(), int()).prop_map(|(a, b, c)| d("SetReturnStrref", vec![a, b, c])),
        (object(), int(), int(), int())
            .prop_map(|(o, a, b, c)| d("SetLightsaberPowered", vec![o, a, b, c])),
        Just(d("DisableVideoEffect", vec![])),
        Just(d("HoldWorldFadeInForDialog", vec![])),
        (object(), int(), int(), int()).prop_map(|(o, a, b, c)| d(
            "AssignCommand",
            vec![
                call("GetFirstPC", vec![]),
                act(vec![d("CutsceneAttack", vec![o, a, b, c])])
            ]
        )),
    ];
    prop_oneof![fades, area_ints, objects, ints, texts, misc]
}

fn model(script: &[St]) -> TestModule {
    let mut m = combat_common::module();
    let mut mdl = SyntheticModel::new("syn_mc");
    for (name, length, events) in [
        ("salute", 1.0, vec![(0.5, "Hit".to_owned())]),
        ("die", 2.0, Vec::new()),
    ] {
        mdl.animations.push(SynAnimation {
            name: name.to_owned(),
            length,
            transition: 0.0,
            root: "syn_mc".to_owned(),
            events,
            nodes: vec![("syn_mc".to_owned(), None, Vec::new())],
        });
    }
    m.file("syn_mc.mdl", mdl.build().0);
    m.script("t_load", script.to_vec()).on_module_load("t_load");
    m
}

fn run(script: &[St]) -> String {
    let m = model(script);
    let mut w = combat_common::load(&m, 3);
    let mut events = Vec::new();
    let mut snap = w.snapshot();
    for _ in 0..300 {
        let (e, sn) = w.step(&[]);
        events.extend(e);
        let fade = sn.presentation.fade;
        assert!(fade.alpha_permille <= 1000);
        match fade.phase {
            FadePhase::Clear => assert_eq!(fade.alpha_permille, 0),
            FadePhase::Held => assert_eq!(fade.alpha_permille, 1000),
            _ => {}
        }
        snap = sn;
    }
    determinism_hash(&events, &snap).expect("hash")
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn random_presentation_scripts_never_panic_stay_in_bounds_and_replay(
        script in proptest::collection::vec(call_strategy(), 1..24)
    ) {
        // `run` panics on a broken invariant; the two runs must agree.
        prop_assert_eq!(run(&script), run(&script));
    }
}
