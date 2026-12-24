// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! What `playtest sweep --jobs N` relies on, and the scenario record of a save
//! start, checked without game content.

use cotoroid_content::plot::PlotGraph;
use cotoroid_core::World;
use cotoroid_playtest::{PlaytestRunner, RecordingHeader, RoutePolicy, ScenarioConfig, StartKind};

fn assert_send<T: Send>() {}
fn assert_sync<T: Sync>() {}

#[test]
fn a_world_and_a_policy_can_move_to_a_thread_and_the_plot_graph_can_be_shared() {
    assert_send::<World>();
    assert_send::<RoutePolicy>();
    assert_send::<PlaytestRunner<'static>>();
    assert_sync::<PlotGraph>();
    assert_sync::<ScenarioConfig>();
}

#[test]
fn two_worlds_of_different_seeds_run_side_by_side_on_threads_as_they_run_alone() {
    fn digest(seed: u64) -> String {
        let mut w = World::synthetic(seed);
        let mut last = None;
        for _ in 0..200 {
            let (_, snap) = w.step(&[]);
            last = Some(snap);
        }
        serde_json::to_string(&last.unwrap()).unwrap()
    }
    let alone: Vec<String> = (1..=4).map(digest).collect();
    let together: Vec<String> = std::thread::scope(|s| {
        let handles: Vec<_> = (1..=4).map(|seed| s.spawn(move || digest(seed))).collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    assert_eq!(alone, together);
    assert_ne!(alone[0], alone[1], "different seeds are different worlds");
}

#[test]
fn a_header_of_a_save_start_keeps_its_start_and_an_old_header_reads_as_a_new_game() {
    let header = RecordingHeader {
        format_version: cotoroid_playtest::RECORDING_FORMAT_VERSION,
        build_commit: String::new(),
        dirty: false,
        protocol_version: cotoroid_protocol::PROTOCOL_VERSION,
        policy_version: cotoroid_playtest::POLICY_VERSION.to_string(),
        scenario: {
            let mut s = ScenarioConfig::endar_spire("k1-patched");
            s.start_kind = StartKind::OriginalSave;
            s.start_name = "0123abcd".to_string();
            s.start_sha256 = "f".repeat(64);
            s
        },
        player_spec: cotoroid_core::PlayerSpec::default(),
        seed: 4,
        content_fingerprints: std::collections::BTreeMap::new(),
    };
    let text = serde_json::to_string(&header).unwrap();
    let back: RecordingHeader = serde_json::from_str(&text).unwrap();
    assert_eq!(back.scenario.start_kind, StartKind::OriginalSave);
    assert_eq!(back.scenario.start_name, "0123abcd");
    assert_eq!(back.scenario.reseed, None);

    let mut value: serde_json::Value = serde_json::from_str(&text).unwrap();
    let scenario = value["scenario"].as_object_mut().unwrap();
    for key in ["start_kind", "start_name", "start_sha256", "reseed"] {
        scenario.remove(key);
    }
    let old: RecordingHeader = serde_json::from_value(value).unwrap();
    assert_eq!(old.scenario.start_kind, StartKind::NewGame);
    assert!(old.scenario.start_name.is_empty());
}
