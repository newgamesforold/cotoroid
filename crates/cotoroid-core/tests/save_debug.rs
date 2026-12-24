// SPDX-License-Identifier: GPL-3.0-or-later

//! The debug section of a save (ADR-0059): the Standard set every save
//! carries, the Full capture, the run's history, refused commands, the
//! recent-commands option, investigation entries, and entries a reader does
//! not know.

use crate::interact_common;
use crate::scripts_common::TestModule;
use crate::transition_common;

use cotoroid_core::World;
use cotoroid_core::debug::{DebugCapture, DebugOptions, RunEvent};
use cotoroid_core::world_save::debug::DebugSection;
use cotoroid_core::world_save::{RestoreContext, Restored, SaveInfo, restore_world, save_world};
use cotoroid_protocol::{EntityId, QueueMode};
use cotoroid_save::native::{CsbValue, NativeSave, csb};

use interact_common::{cmd, interact};
use transition_common::*;

fn info() -> SaveInfo {
    SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    }
}

/// A world in module B with module A kept, a refused command on the way.
fn travelled() -> (World, TestModule) {
    let a = module_a();
    let b = module_b();
    let mut w = world(&a, &b);
    run(&mut w, 3);
    let _ = w.step(&[cmd(1, interact(EntityId::new(999, 0), QueueMode::Replace))]);
    w.force_transition(MOD_B, "");
    run(&mut w, 2);
    (w, b)
}

fn save_bytes(w: &World) -> Vec<u8> {
    save_world(w, &info())
        .expect("saves")
        .to_bytes()
        .expect("writes")
}

fn section_of(bytes: &[u8]) -> DebugSection {
    let save = NativeSave::parse(bytes).expect("parses");
    let tree = csb::to_value(&save.payload).expect("tree");
    let debug = tree.field("debug").expect("a debug section");
    csb::from_slice(&csb::from_value(debug).expect("encodes")).expect("a section")
}

fn restore(b: &TestModule, bytes: &[u8]) -> Restored {
    let save = NativeSave::parse(bytes).expect("parses");
    let mut manager = b.manager();
    restore_world(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: "synthetic",
            talk: None,
            module_source: None,
        },
    )
    .expect("restores")
}

#[test]
fn a_standard_save_carries_the_small_set_and_no_counters_adr0059() {
    let (w, _) = travelled();
    let bytes = save_bytes(&w);
    let s = section_of(&bytes);
    let names: Vec<&str> = s.entries.keys().map(String::as_str).collect();
    for want in ["commands.refused", "script.health", "transit.recent"] {
        assert!(names.contains(&want), "{want} in {names:?}");
    }
    assert!(
        !names
            .iter()
            .any(|n| n.starts_with("world.") || n.starts_with("kept.")),
        "no whole counters at Standard: {names:?}"
    );
    assert!(s.encoded_len() < 32 * 1024, "{} bytes", s.encoded_len());
    // The modules entered are read from the file alone (`inspect --actions`).
    let parsed = NativeSave::parse(&bytes).expect("parses");
    let read = cotoroid_core::world_save::save_actions(&parsed).expect("decodes");
    assert_eq!(read.entered, w.transition_stats().entered);
    assert!(!read.entered.is_empty());
    // The world itself holds no counter any more.
    let tree = csb::to_value(&NativeSave::parse(&bytes).expect("parses").payload).expect("tree");
    let world = tree.field("world").expect("world");
    assert!(world.field("control_stats").is_none());
    assert!(world.path(&["perception", "stats"]).is_none());
}

#[test]
fn refused_commands_are_counted_with_their_kind_and_reason_adr0059() {
    let (w, _) = travelled();
    let r = w.debug_refusals();
    assert_eq!(r.recent.len(), 1);
    assert_eq!(r.recent[0].command, "Interact");
    assert_eq!(r.recent[0].reason, "UnknownTarget");
    assert_eq!(
        r.counts
            .get(&("Interact".to_owned(), "UnknownTarget".to_owned())),
        Some(&1)
    );
}

#[test]
fn a_restore_is_written_in_the_run_history_with_the_save_name_adr0059() {
    let (w, b) = travelled();
    let bytes = save_bytes(&w);
    let snapshot = NativeSave::parse(&bytes)
        .expect("parses")
        .header
        .snapshot_hash;
    let mut back = restore(&b, &bytes).world;
    back.debug_name_restore("C:/somewhere/my run.cotsav");
    let Some(RunEvent::Restored {
        name,
        snapshot: s,
        migrated_from,
        ..
    }) = back.debug_run().back()
    else {
        panic!("a restore event");
    };
    assert_eq!(
        name.as_deref(),
        Some("my run"),
        "the bare name, never a path"
    );
    assert_eq!(*s, snapshot);
    assert_eq!(*migrated_from, None);
    // The refusals came back from the section; the history goes on.
    assert_eq!(back.debug_refusals().recent.len(), 1);
    let again = save_bytes(&back);
    assert!(section_of(&again).entries.contains_key("run"));
    assert_eq!(
        cotoroid_core::world_save::without_debug(&again),
        cotoroid_core::world_save::without_debug(&bytes),
        "the world part is the same"
    );
}

#[test]
fn a_full_capture_carries_every_counter_and_they_come_back_adr0059() {
    let (mut w, b) = travelled();
    w.set_debug_options(DebugOptions {
        capture: DebugCapture::Full,
        ..DebugOptions::default()
    });
    let bytes = save_bytes(&w);
    let s = section_of(&bytes);
    assert!(s.entries.contains_key("world.control_stats"));
    assert!(s.entries.contains_key("world.script.stats"));
    assert!(
        s.entries
            .contains_key(&format!("kept.{MOD_A}.perception.stats")),
        "{:?}",
        s.entries.keys().collect::<Vec<_>>()
    );
    let restored = restore(&b, &bytes);
    assert!(
        restored.debug.skipped.is_empty(),
        "{:?}",
        restored.debug.skipped
    );
    let back = restored.world;
    assert_eq!(back.control_stats(), w.control_stats());
    assert_eq!(back.script_stats(), w.script_stats());
    assert_eq!(
        back.debug_options().capture,
        DebugCapture::Standard,
        "the level is the host's, never restored"
    );
}

#[test]
fn recent_commands_are_kept_only_when_switched_on_adr0059() {
    let (mut w, b) = travelled();
    assert!(w.debug_commands().is_empty(), "off by default");
    w.set_debug_options(DebugOptions {
        recent_commands: true,
        ..DebugOptions::default()
    });
    let _ = w.step(&[cmd(2, cotoroid_protocol::CoreCommand::Wait)]);
    assert_eq!(w.debug_commands().len(), 1);
    let bytes = save_bytes(&w);
    assert!(section_of(&bytes).entries.contains_key("commands.recent"));
    assert_eq!(restore(&b, &bytes).world.debug_commands().len(), 1);
    w.set_debug_options(DebugOptions::default());
    assert!(w.debug_commands().is_empty(), "switching off forgets them");
    assert!(
        !section_of(&save_bytes(&w))
            .entries
            .contains_key("commands.recent")
    );
}

#[test]
fn an_investigation_records_only_what_is_switched_on_and_within_its_cap_adr0059() {
    let (mut w, b) = travelled();
    assert!(
        !w.debug_record("doors", &vec![1_u32, 2, 3]),
        "not switched on"
    );
    w.set_debug_options(DebugOptions {
        records: ["doors".to_owned()].into(),
        ..DebugOptions::default()
    });
    assert!(w.debug_record("doors", &vec![1_u32, 2, 3]));
    assert!(
        !w.debug_record("doors", &vec![0_u8; 300 * 1024]),
        "over the cap of one entry"
    );
    let bytes = save_bytes(&w);
    assert!(
        section_of(&bytes)
            .entries
            .contains_key("investigation.doors")
    );
    let back = restore(&b, &bytes).world;
    let got: Vec<u32> = csb::from_slice(&back.debug_records()["doors"]).expect("decodes");
    assert_eq!(got, [1, 2, 3]);
}

#[test]
fn an_entry_this_build_does_not_know_is_skipped_and_never_fails_a_restore_adr0059() {
    let (w, b) = travelled();
    let bytes = save_bytes(&w);
    let save = NativeSave::parse(&bytes).expect("parses");
    let mut tree = csb::to_value(&save.payload).expect("tree");
    let Some(CsbValue::Struct(fields)) = tree.field_mut("debug") else {
        panic!("debug");
    };
    let Some((_, CsbValue::Map(entries))) = fields.iter_mut().find(|(n, _)| n == "entries") else {
        panic!("entries");
    };
    let entry = |version: u64| {
        CsbValue::Struct(vec![
            ("version".into(), CsbValue::U(version)),
            ("bytes".into(), CsbValue::Bytes(vec![1, 2, 3])),
        ])
    };
    entries.push((CsbValue::Str("future.thing".into()), entry(1)));
    entries.push((CsbValue::Str("run".into()), entry(99)));
    entries.sort_by(|a, b| format!("{:?}", a.0).cmp(&format!("{:?}", b.0)));
    let mut header = save.header.clone();
    header.payload_bytes = 0;
    header.payload_sha256 = String::new();
    let mut forged = NativeSave::new(header, csb::from_value(&tree).expect("encodes"));
    let forged = forged.to_bytes().expect("writes");
    let restored = restore(&b, &forged);
    assert!(restored.debug.skipped.contains(&"future.thing".to_owned()));
    assert!(restored.debug.skipped.contains(&"run".to_owned()));
}
