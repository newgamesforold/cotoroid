// SPDX-License-Identifier: GPL-3.0-or-later

//! Heartbeat periods, on the synthetic module. A creature beats every
//! 3000..4199 ms (180..=251 ticks), drawn anew each beat from a hash of the world seed;
//! everything else every 6 s; a conversation does not hold the beat.

use crate::dialogue_common;
use crate::scripts_common;

use cotoroid_core::World;
use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_protocol::PlayContext;
use dialogue_common::{module_with, two_step, until_awaiting};
use scripts_common::{TestModule, print};

fn module() -> TestModule {
    let mut m = TestModule::new();
    m.script("t_hb_c", vec![print("creature")])
        .script("t_hb_p", vec![print("placeable")])
        .hook("syn_c.utc", "ScriptHeartbeat", "t_hb_c")
        .hook("syn_p.utp", "OnHeartbeat", "t_hb_p");
    m
}

/// The ticks at which `text` was printed over `ticks` ticks of a module loaded with `seed`.
fn beats(seed: u64, text: &str, ticks: u64) -> Vec<u64> {
    let mut w = module()
        .load_seeded(
            ScriptConfig {
                mode: ScriptMode::Strict,
                ..ScriptConfig::default()
            },
            seed,
        )
        .world;
    for _ in 0..ticks {
        w.step(&[]);
    }
    w.scripts()
        .expect("scripts")
        .log
        .iter()
        .filter(|(_, t)| t == text)
        .map(|(tick, _)| *tick)
        .collect()
}

#[test]
fn a_creatures_heartbeats_fall_180_to_251_ticks_apart_and_vary() {
    let t = beats(7, "creature", 20_000);
    assert!(t.len() > 80, "{}", t.len());
    assert!((180..=251).contains(&t[0]), "first beat at {}", t[0]);
    let gaps: Vec<u64> = t.windows(2).map(|w| w[1] - w[0]).collect();
    assert!(gaps.iter().all(|g| (180..=251).contains(g)), "{gaps:?}");
    let mut distinct = gaps.clone();
    distinct.sort_unstable();
    distinct.dedup();
    assert!(distinct.len() > 10, "gaps vary: {distinct:?}");
}

#[test]
fn a_placeables_heartbeat_stays_every_360_ticks() {
    assert_eq!(beats(7, "placeable", 1_081), [360, 720, 1080]);
}

#[test]
fn the_same_seed_gives_the_same_beats_and_another_seed_others() {
    let a = beats(11, "creature", 3_000);
    assert_eq!(a, beats(11, "creature", 3_000));
    assert_ne!(a, beats(12, "creature", 3_000));
}

/// A conversation does not hold the beat: world time runs on.
#[test]
fn heartbeats_keep_running_during_a_conversation() {
    let mut m = module_with(&two_step());
    m.script("t_hb_c", vec![print("creature")])
        .hook("syn_c.utc", "ScriptHeartbeat", "t_hb_c");
    let mut w: World = dialogue_common::load(&m).world;
    let (_, snap) = until_awaiting(&mut w, 600);
    assert!(matches!(
        snap.control.context,
        PlayContext::Conversation { .. }
    ));
    let count = |w: &World| {
        w.scripts()
            .expect("scripts")
            .log
            .iter()
            .filter(|(_, t)| t == "creature")
            .count()
    };
    let before = count(&w);
    for _ in 0..600 {
        w.step(&[]);
    }
    assert!(matches!(
        w.control().context(),
        PlayContext::Conversation { .. }
    ));
    let during = count(&w) - before;
    assert!(
        (2..=4).contains(&during),
        "beats in 600 ticks of talk: {during}"
    );
}
