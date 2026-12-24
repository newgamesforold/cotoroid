// SPDX-License-Identifier: GPL-3.0-or-later

//! The dialogue and journal invariants on a synthetic resource stack: one
//! conversation that breaks each invariant a known number of times.

#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::sync::Arc;

use cotoroid_content::report::{
    DLG_LINKS_IN_RANGE, DLG_LINKS_KIND, DLG_NODES_REACHABLE, DLG_PARSE, DLG_QUEST_CATEGORY,
    DLG_QUEST_ENTRY, DLG_SCRIPTS_RESOLVE, DLG_SOUND_RESOLVE, DLG_STRREFS_RESOLVE, DLG_VO_DURATION,
    DLG_VO_RESOLVE, JRL_END_ENTRY, JRL_IDS_UNIQUE, JRL_PARSE, JRL_TAGS_UNIQUE,
};
use cotoroid_content::{Checker, ScopeReport, TalkTable};
use cotoroid_formats::dlg::{Dlg, DlgLink, DlgNode};
use cotoroid_formats::gff::{LocString, ResRef};
use cotoroid_formats::jrl::{Jrl, JrlCategory, JrlEntry};
use cotoroid_resources::{
    MemoryProvider, ProviderKind, ResourceKey, ResourceManager, SharedProvider,
};

fn rr(s: &str) -> ResRef {
    ResRef::new(s)
}

/// A mono 8 kHz 16-bit PCM WAV of `ms` milliseconds.
fn pcm_wav(ms: u32) -> Vec<u8> {
    let data_len = 16 * ms;
    let mut b = Vec::new();
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data_len).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&8000u32.to_le_bytes());
    b.extend_from_slice(&16000u32.to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data_len.to_le_bytes());
    b.resize(b.len() + data_len as usize, 0);
    b
}

fn text(strref: u32) -> Option<LocString> {
    Some(LocString {
        strref: Some(strref),
        substrings: Vec::new(),
    })
}

fn link(index: u32, active: &str) -> DlgLink {
    DlgLink {
        index: Some(index),
        active: Some(rr(active)),
        ..DlgLink::default()
    }
}

/// start -> e0 -> r0 -> e1 -> (bad link); e2 and r1 are unreachable.
fn sample_dlg() -> Dlg {
    let mut d = Dlg::default();
    d.header.end_conversation = Some(rr("s_end_missing"));
    d.starting.push(link(0, "s_ok"));
    d.entries.push(DlgNode {
        text: text(5),
        script: Some(rr("s_ok")),
        vo_resref: Some(rr("vo_ok")),
        sound: Some(rr("fx_ok")),
        quest: Some("q1".into()),
        quest_entry: Some(2),
        reply_links: Some(vec![link(0, "s_missing")]),
        ..DlgNode::default()
    });
    d.entries.push(DlgNode {
        text: text(999),
        vo_resref: Some(rr("vo_gone")),
        quest: Some("q_nope".into()),
        quest_entry: Some(1),
        reply_links: Some(vec![link(5, "")]),
        ..DlgNode::default()
    });
    d.entries.push(DlgNode {
        text: text(1),
        vo_resref: Some(rr("bad")),
        reply_links: Some(vec![]),
        ..DlgNode::default()
    });
    d.replies.push(DlgNode {
        text: text(6),
        quest: Some("Q1".into()),
        quest_entry: Some(9),
        entry_links: Some(vec![link(1, "")]),
        ..DlgNode::default()
    });
    d.replies.push(DlgNode {
        reply_links: Some(vec![link(0, "")]),
        entry_links: Some(vec![]),
        ..DlgNode::default()
    });
    d
}

fn entry(id: u32, end: u16) -> JrlEntry {
    JrlEntry {
        id: Some(id),
        end: Some(end),
        ..JrlEntry::default()
    }
}

fn category(tag: &str, entries: Vec<JrlEntry>) -> JrlCategory {
    JrlCategory {
        tag: Some(tag.into()),
        entries,
        ..JrlCategory::default()
    }
}

fn sample_journal() -> Jrl {
    Jrl {
        categories: vec![category("q1", vec![entry(1, 0), entry(2, 1)])],
        ..Jrl::default()
    }
}

fn manager(dlg: Dlg) -> ResourceManager {
    let module = MemoryProvider::new("module:m", ProviderKind::ModuleCapsule)
        .with("d1.dlg", dlg.to_bytes().unwrap())
        .unwrap()
        .with("s_ok.ncs", b"NCS V1.0B".to_vec())
        .unwrap();
    let chitin = MemoryProvider::new("chitin:x", ProviderKind::Chitin)
        .with("vo_ok.wav", pcm_wav(1500))
        .unwrap()
        .with("fx_ok.wav", pcm_wav(10))
        .unwrap()
        .with("bad.wav", b"RIFFjunk".to_vec())
        .unwrap();
    let mut layers = BTreeMap::new();
    let module: SharedProvider = Arc::new(module);
    let chitin: SharedProvider = Arc::new(chitin);
    layers.insert(ProviderKind::ModuleCapsule, vec![module]);
    layers.insert(ProviderKind::Chitin, vec![chitin]);
    ResourceManager::from_layers(layers).unwrap()
}

fn cf(r: &ScopeReport, id: &str) -> (u64, u64) {
    let x = r.results.get(id).expect("invariant was exercised");
    (x.checked, x.failed)
}

#[test]
fn every_invariant_counts_exactly_what_the_synthetic_conversation_breaks() {
    let m = manager(sample_dlg());
    // Strref 6 is inside the table but has no text.
    let talk = TalkTable::from_text_flags(vec![
        true, true, true, true, true, true, false, true, true, true,
    ]);
    let journal = sample_journal();
    let mut checker = Checker::new(Some(&talk), Some(&journal));
    let keys = vec![ResourceKey::parse("d1.dlg").unwrap()];
    let r = checker.check_scope(&m, "m", &keys);

    assert_eq!(cf(&r, DLG_PARSE), (1, 0));

    assert_eq!(cf(&r, DLG_LINKS_IN_RANGE), (4, 1));
    assert_eq!(
        r.results[DLG_LINKS_IN_RANGE].examples,
        vec!["d1: entry 1 link 0 (index 5 of 2)"]
    );

    assert_eq!(cf(&r, DLG_LINKS_KIND), (5, 1));
    assert_eq!(r.results[DLG_LINKS_KIND].examples, vec!["d1: reply 1"]);

    assert_eq!(cf(&r, DLG_NODES_REACHABLE), (5, 2));
    assert_eq!(
        r.results[DLG_NODES_REACHABLE].examples,
        vec!["d1: entry 2", "d1: reply 1"]
    );
    assert_eq!(r.counters["dlg.unreachable_entries"], 1);
    assert_eq!(r.counters["dlg.unreachable_replies"], 1);

    assert_eq!(cf(&r, DLG_SCRIPTS_RESOLVE), (4, 2));
    let ex = &r.results[DLG_SCRIPTS_RESOLVE].examples;
    assert!(ex.contains(&"d1: header end script -> s_end_missing".to_owned()));
    assert!(ex.contains(&"d1: entry 0 link 0 condition -> s_missing".to_owned()));
    assert_eq!(r.counters["dlg.scripts.missing_distinct"], 2);
    assert_eq!(r.unresolved_scripts.len(), 2);

    assert_eq!(cf(&r, DLG_STRREFS_RESOLVE), (4, 1));
    assert_eq!(
        r.results[DLG_STRREFS_RESOLVE].examples,
        vec!["d1: entry 1 -> strref 999 of 10"]
    );
    assert_eq!(r.counters["dlg.strrefs.in_range_without_text"], 1);

    assert_eq!(cf(&r, DLG_VO_RESOLVE), (3, 1));
    assert_eq!(r.counters["dlg.vo.entry_refs"], 3);
    assert_eq!(r.counters["dlg.vo.entry_missing"], 1);
    assert_eq!(r.counters["dlg.vo.distinct"], 2);

    assert_eq!(cf(&r, DLG_VO_DURATION), (2, 1));
    assert_eq!(r.vo_durations_ms, vec![1500]);

    assert_eq!(cf(&r, DLG_SOUND_RESOLVE), (1, 0));

    assert_eq!(cf(&r, DLG_QUEST_CATEGORY), (3, 1));
    assert_eq!(r.counters["dlg.quest.matched_ignoring_case"], 1);
    assert_eq!(cf(&r, DLG_QUEST_ENTRY), (2, 1));
    assert_eq!(
        r.results[DLG_QUEST_ENTRY].examples,
        vec!["d1: reply 0 -> Q1 entry 9"]
    );
    assert_eq!(r.counters["dlg.quest.entry_unchecked_no_category"], 1);

    assert_eq!(r.counters["dlg.winner.module"], 1);
    // Error-severity failures: links 1, kind 1, scripts 2, strrefs 1,
    // duration 1, quest category 1, quest entry 1 (the vo.resolve and
    // reachability failures are informational).
    assert_eq!(r.error_failures(), 8);
}

#[test]
fn a_clean_conversation_passes_everything() {
    let mut d = Dlg::default();
    d.starting.push(link(0, ""));
    d.entries.push(DlgNode {
        text: text(1),
        vo_resref: Some(rr("vo_ok")),
        reply_links: Some(vec![link(0, "s_ok")]),
        ..DlgNode::default()
    });
    d.replies.push(DlgNode {
        text: text(2),
        entry_links: Some(vec![]),
        ..DlgNode::default()
    });
    let m = manager(d);
    let talk = TalkTable::from_text_flags(vec![true; 3]);
    let journal = sample_journal();
    let mut checker = Checker::new(Some(&talk), Some(&journal));
    let r = checker.check_scope(&m, "m", &[ResourceKey::parse("d1.dlg").unwrap()]);
    assert_eq!(r.error_failures(), 0);
    assert_eq!(r.results.values().map(|x| x.failed).sum::<u64>(), 0);
    assert_eq!(cf(&r, DLG_VO_DURATION), (1, 0));
}

#[test]
fn without_a_talk_table_or_journal_those_invariants_are_skipped_and_counted() {
    let m = manager(sample_dlg());
    let mut checker = Checker::new(None, None);
    let r = checker.check_scope(&m, "m", &[ResourceKey::parse("d1.dlg").unwrap()]);
    assert!(!r.results.contains_key(DLG_STRREFS_RESOLVE));
    assert!(!r.results.contains_key(DLG_QUEST_CATEGORY));
    assert_eq!(r.counters["dlg.strrefs.unchecked_no_talk_table"], 4);
    assert_eq!(r.counters["dlg.quest.unchecked_no_journal"], 3);
}

#[test]
fn unparseable_and_missing_conversations_are_parse_failures() {
    let module = MemoryProvider::new("module:m", ProviderKind::ModuleCapsule)
        .with("junk.dlg", b"not a gff".to_vec())
        .unwrap();
    let mut layers = BTreeMap::new();
    let module: SharedProvider = Arc::new(module);
    layers.insert(ProviderKind::ModuleCapsule, vec![module]);
    let m = ResourceManager::from_layers(layers).unwrap();
    let mut checker = Checker::new(None, None);
    let keys = vec![
        ResourceKey::parse("junk.dlg").unwrap(),
        ResourceKey::parse("gone.dlg").unwrap(),
    ];
    let r = checker.check_scope(&m, "m", &keys);
    assert_eq!(cf(&r, DLG_PARSE), (2, 2));
    let ex = &r.results[DLG_PARSE].examples;
    assert!(ex[0].starts_with("junk: DLG:"));
    assert_eq!(ex[1], "gone: not found");
    assert_eq!(r.error_failures(), 2);
}

#[test]
fn the_journal_checks_find_missing_ends_repeated_ids_and_repeated_tags() {
    let mut j = sample_journal();
    j.categories
        .push(category("q2", vec![entry(1, 0), entry(1, 0)]));
    j.categories.push(category("q1", vec![entry(1, 1)]));
    let bytes = j.to_bytes().unwrap();
    let (r, parsed) = Checker::check_journal(Some(&bytes));
    assert!(parsed.is_some());
    assert_eq!(cf(&r, JRL_PARSE), (1, 0));
    assert_eq!(cf(&r, JRL_IDS_UNIQUE), (3, 1));
    assert_eq!(cf(&r, JRL_END_ENTRY), (3, 1));
    assert_eq!(cf(&r, JRL_TAGS_UNIQUE), (3, 1));
    assert_eq!(r.counters["jrl.categories"], 3);
    assert_eq!(r.counters["jrl.entries"], 5);
    assert_eq!(r.counters["jrl.end_entries"], 2);

    let (missing, none) = Checker::check_journal(None);
    assert!(none.is_none());
    assert_eq!(cf(&missing, JRL_PARSE), (1, 1));
    let (garbage, none) = Checker::check_journal(Some(b"junk"));
    assert!(none.is_none());
    assert_eq!(cf(&garbage, JRL_PARSE), (1, 1));
}

#[test]
fn talk_table_bounds() {
    let t = TalkTable::from_text_flags(vec![true, false]);
    assert!(t.contains(0) && t.contains(1) && !t.contains(2) && !t.contains(u32::MAX));
    assert!(t.has_text(0) && !t.has_text(1) && !t.has_text(7));
    assert_eq!(t.len(), 2);
    assert!(TalkTable::default().is_empty());
}

/// Reach: entries whose `Sound` and `VO_ResRef` differ, and
/// the ones that would lose a voice or a LIP because one name serves both.
#[test]
fn voice_name_counters_count_what_the_single_name_rule_drops() {
    let mut d = Dlg::default();
    d.starting.push(link(0, ""));
    let node = |sound: Option<&str>, vo: Option<&str>| DlgNode {
        text: text(1),
        sound: sound.map(rr),
        vo_resref: vo.map(rr),
        reply_links: Some(vec![]),
        ..DlgNode::default()
    };
    // Sound has neither a WAV nor a LIP; VO_ResRef has both: loses both.
    d.entries.push(node(Some("s_gone"), Some("vo_ok")));
    // Sound has both; VO_ResRef has a WAV only: loses nothing.
    d.entries.push(node(Some("vo_ok"), Some("fx_ok")));
    // Same name in both, Sound empty, and a blank VO: not counted.
    d.entries.push(node(Some("vo_ok"), Some("VO_OK")));
    d.entries.push(node(None, Some("vo_ok")));
    d.entries.push(node(Some("s_gone"), None));
    let module = MemoryProvider::new("module:m", ProviderKind::ModuleCapsule)
        .with("d1.dlg", d.to_bytes().unwrap())
        .unwrap();
    let chitin = MemoryProvider::new("chitin:x", ProviderKind::Chitin)
        .with("vo_ok.wav", pcm_wav(1500))
        .unwrap()
        .with("fx_ok.wav", pcm_wav(10))
        .unwrap()
        .with("vo_ok.lip", b"lip".to_vec())
        .unwrap();
    let mut layers = BTreeMap::new();
    let module: SharedProvider = Arc::new(module);
    let chitin: SharedProvider = Arc::new(chitin);
    layers.insert(ProviderKind::ModuleCapsule, vec![module]);
    layers.insert(ProviderKind::Chitin, vec![chitin]);
    let m = ResourceManager::from_layers(layers).unwrap();
    let mut checker = Checker::new(None, None);
    let r = checker.check_scope(&m, "m", &[ResourceKey::parse("d1.dlg").unwrap()]);
    assert_eq!(r.counters["dlg.voice.entries_sound_and_vo_differ"], 2);
    assert_eq!(r.counters["dlg.voice.sound_without_wav_vo_has"], 1);
    assert_eq!(r.counters["dlg.voice.sound_without_lip_vo_has"], 1);
}
