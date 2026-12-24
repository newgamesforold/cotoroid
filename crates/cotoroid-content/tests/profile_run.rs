// SPDX-License-Identifier: GPL-3.0-or-later

//! `run_profile` over a synthetic install on disk: a chitin with the journal
//! and a global conversation, two modules, an Override copy of a module
//! conversation, a stream directory with a voice-over, and a talk table.

#![allow(clippy::unwrap_used)]

use std::path::Path;

use cotoroid_content::report::{
    DLG_LINKS_IN_RANGE, DLG_PARSE, DLG_SCRIPTS_RESOLVE, DLG_STRREFS_RESOLVE, DLG_VO_DURATION,
    DLG_VO_RESOLVE, JRL_PARSE,
};
use cotoroid_content::{ContentError, ProfileRun, Selection, run_profile};
use cotoroid_formats::bif::{Bif, BifResource};
use cotoroid_formats::dlg::{Dlg, DlgLink, DlgNode};
use cotoroid_formats::erf::{Erf, ErfKind};
use cotoroid_formats::gff::{LocString, ResRef};
use cotoroid_formats::jrl::{Jrl, JrlCategory, JrlEntry};
use cotoroid_formats::key::{KeyBifEntry, KeyEntry, KeyFile};
use cotoroid_formats::resref::ResRef16;
use cotoroid_formats::rim::Rim;
use cotoroid_formats::tlk::{Tlk, TlkRecord};
use cotoroid_resources::{ContentProfile, ProfileId, StackOptions};

const DLG: u16 = 2029;
const JRL: u16 = 2056;
const NCS: u16 = 2010;

fn text(strref: u32) -> Option<LocString> {
    Some(LocString {
        strref: Some(strref),
        substrings: Vec::new(),
    })
}

fn link(index: u32) -> DlgLink {
    DlgLink {
        index: Some(index),
        ..DlgLink::default()
    }
}

/// start -> entry 0 (voice-over `vo_ok`, action `script`) -> reply 0.
fn conversation(script: &str, reply_index: u32) -> Vec<u8> {
    let mut d = Dlg::default();
    d.starting.push(link(0));
    d.entries.push(DlgNode {
        text: text(0),
        vo_resref: Some(ResRef::new("vo_ok")),
        script: Some(ResRef::new(script)),
        reply_links: Some(vec![link(reply_index)]),
        ..DlgNode::default()
    });
    d.replies.push(DlgNode {
        text: text(1),
        entry_links: Some(vec![]),
        ..DlgNode::default()
    });
    d.to_bytes().unwrap()
}

fn wav() -> Vec<u8> {
    let data_len = 16 * 250u32;
    let mut b = b"RIFF".to_vec();
    b.extend_from_slice(&(36 + data_len).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    for v in [1u16, 1] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    b.extend_from_slice(&8000u32.to_le_bytes());
    b.extend_from_slice(&16000u32.to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data_len.to_le_bytes());
    b.resize(b.len() + data_len as usize, 0);
    b
}

fn rim_with(items: &[(&str, u16, Vec<u8>)]) -> Vec<u8> {
    let mut rim = Rim::default();
    for (name, ty, data) in items {
        rim.push(ResRef16::new(name).unwrap(), *ty, data.clone());
    }
    rim.to_bytes().unwrap()
}

fn install(root: &Path) {
    for d in [
        "data",
        "modules",
        "Override",
        "streamwaves/sub",
        "streamsounds",
    ] {
        std::fs::create_dir_all(root.join(d)).unwrap();
    }
    // chitin: the journal and one global conversation (its script lives in
    // module m02 only).
    let journal = Jrl {
        categories: vec![JrlCategory {
            tag: Some("q1".into()),
            entries: vec![JrlEntry {
                id: Some(1),
                end: Some(1),
                ..JrlEntry::default()
            }],
            ..JrlCategory::default()
        }],
        ..Jrl::default()
    };
    let bif = Bif {
        resources: vec![
            BifResource {
                res_type: u32::from(JRL),
                data: journal.to_bytes().unwrap(),
            },
            BifResource {
                res_type: u32::from(DLG),
                data: conversation("only_in_m02", 0),
            },
        ],
    };
    let bytes = bif.to_bytes_as(0).unwrap();
    std::fs::write(root.join("data/a.bif"), &bytes).unwrap();
    let key = KeyFile {
        bifs: vec![KeyBifEntry {
            file_size: u32::try_from(bytes.len()).unwrap(),
            name: "data\\a.bif".into(),
            drives: 1,
        }],
        resources: vec![
            KeyEntry {
                resref: ResRef16::new("global").unwrap(),
                res_type: JRL,
                resource_id: KeyEntry::make_id(0, 0),
            },
            KeyEntry {
                resref: ResRef16::new("g1").unwrap(),
                res_type: DLG,
                resource_id: KeyEntry::make_id(0, 1),
            },
        ],
        ..KeyFile::default()
    };
    std::fs::write(root.join("chitin.key"), key.to_bytes().unwrap()).unwrap();

    // Two modules: m01 as a rim pair with a clean conversation, m02 as a
    // .mod holding the script the global conversation needs.
    std::fs::write(
        root.join("modules/m01.rim"),
        rim_with(&[("area", 2012, vec![0])]),
    )
    .unwrap();
    std::fs::write(
        root.join("modules/m01_s.rim"),
        rim_with(&[
            ("d1", DLG, conversation("script_a", 0)),
            ("script_a", NCS, vec![1]),
        ]),
    )
    .unwrap();
    let mut m02 = Erf::new(ErfKind::Mod);
    m02.push(ResRef16::new("d2").unwrap(), DLG, conversation("gone", 0));
    m02.push(ResRef16::new("only_in_m02").unwrap(), NCS, vec![1]);
    std::fs::write(root.join("modules/m02.mod"), m02.to_bytes().unwrap()).unwrap();

    // Override replaces m01's d1 with a copy whose link is out of range.
    std::fs::write(root.join("Override/d1.dlg"), conversation("script_a", 7)).unwrap();

    std::fs::write(root.join("streamwaves/sub/vo_ok.wav"), wav()).unwrap();

    let mut tlk = Tlk::new(0);
    tlk.push(TlkRecord::with_text("one").unwrap());
    tlk.push(TlkRecord::with_text("two").unwrap());
    std::fs::write(root.join("DIALOG.TLK"), tlk.to_bytes().unwrap()).unwrap();
}

fn profile(root: &Path) -> ContentProfile {
    ContentProfile {
        id: ProfileId::K1Patched,
        install_root: root.to_path_buf(),
        language: "en".into(),
        k1cp_version: None,
        k1cp_hotfix: None,
        mod_set: None,
    }
}

fn run(root: &Path, selection: &Selection) -> ProfileRun {
    run_profile(&profile(root), selection, StackOptions::default()).unwrap()
}

fn cf(r: &cotoroid_content::ScopeReport, id: &str) -> (u64, u64) {
    let x = r.results.get(id).expect("exercised");
    (x.checked, x.failed)
}

#[test]
fn one_module_resolves_through_the_override_layer() {
    let dir = tempfile::tempdir().unwrap();
    install(dir.path());
    let r = run(dir.path(), &Selection::Modules(vec!["M01".into()]));
    assert_eq!(r.profile, "k1-patched");
    assert_eq!(r.scopes.len(), 1);
    assert!(r.notes.is_empty(), "{:?}", r.notes);
    assert_eq!(cf(&r.journal, JRL_PARSE), (1, 0));

    let s = &r.scopes[0];
    assert_eq!(s.scope, "m01");
    assert_eq!(cf(s, DLG_PARSE), (1, 0));
    // The Override copy wins, and it has the out-of-range link.
    assert_eq!(s.counters["dlg.winner.override"], 1);
    assert!(!s.counters.contains_key("dlg.winner.module"));
    assert_eq!(cf(s, DLG_LINKS_IN_RANGE), (2, 1));
    // The module's capsule script resolves; the stream voice-over resolves
    // and has a duration (250 ms); both strrefs are inside the table.
    assert_eq!(cf(s, DLG_SCRIPTS_RESOLVE), (1, 0));
    assert_eq!(cf(s, DLG_VO_RESOLVE), (1, 0));
    assert_eq!(cf(s, DLG_VO_DURATION), (1, 0));
    assert_eq!(s.vo_durations_ms, vec![250]);
    assert_eq!(cf(s, DLG_STRREFS_RESOLVE), (2, 0));
    assert_eq!(r.total.results[DLG_PARSE].checked, 1);
}

#[test]
fn all_runs_the_global_scope_and_cross_checks_its_scripts_against_the_modules() {
    let dir = tempfile::tempdir().unwrap();
    install(dir.path());
    let r = run(dir.path(), &Selection::All);
    let names: Vec<&str> = r.scopes.iter().map(|s| s.scope.as_str()).collect();
    assert_eq!(names, ["(global)", "m01", "m02"]);

    let global = &r.scopes[0];
    // The chitin conversation and the Override copy of d1 are both outside
    // any module.
    assert_eq!(cf(global, DLG_PARSE), (2, 0));
    assert_eq!(global.counters["dlg.winner.chitin"], 1);
    assert_eq!(global.counters["dlg.winner.override"], 1);
    // `only_in_m02` and `script_a` are missing in the global stack but each
    // exists in some module.
    assert_eq!(cf(global, DLG_SCRIPTS_RESOLVE), (2, 2));
    assert_eq!(global.counters["dlg.scripts.missing_but_in_a_module"], 2);

    let m02 = &r.scopes[2];
    assert_eq!(cf(m02, DLG_SCRIPTS_RESOLVE), (1, 1));
    assert_eq!(m02.counters["dlg.scripts.missing_distinct"], 1);

    assert_eq!(cf(&r.total, DLG_PARSE), (4, 0));
    assert_eq!(r.total.results[DLG_SCRIPTS_RESOLVE].failed, 3);
    assert!(
        r.total.results[DLG_SCRIPTS_RESOLVE]
            .examples
            .iter()
            .all(|e| e.contains('/')),
        "merged examples are prefixed with their scope"
    );
}

#[test]
fn unknown_modules_are_errors_and_a_missing_talk_table_is_a_note() {
    let dir = tempfile::tempdir().unwrap();
    install(dir.path());
    let err = run_profile(
        &profile(dir.path()),
        &Selection::Modules(vec!["nope".into()]),
        StackOptions::default(),
    )
    .unwrap_err();
    assert!(matches!(err, ContentError::UnknownModule(n) if n == "nope"));

    std::fs::remove_file(dir.path().join("DIALOG.TLK")).unwrap();
    let r = run(dir.path(), &Selection::Modules(vec!["m01".into()]));
    assert_eq!(r.notes.len(), 1);
    assert!(r.notes[0].contains("dialog.tlk not found"));
    assert!(!r.scopes[0].results.contains_key(DLG_STRREFS_RESOLVE));
    assert_eq!(
        r.scopes[0].counters["dlg.strrefs.unchecked_no_talk_table"],
        2
    );
}
