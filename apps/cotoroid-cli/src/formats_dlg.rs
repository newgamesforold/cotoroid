// SPDX-License-Identifier: GPL-3.0-or-later

//! DLG and JRL support for `inspect` and `formats scan`.
//!
//! Both are typed views over a GFF (`cotoroid_formats::dlg`, `::jrl`). The
//! scan parses the GFF, builds the view, checks that the view lost nothing
//! (same struct and field counts after a write-back, and an identical view
//! when read again), and reports one note per oddity kind per file. Nothing
//! printed here contains text, tags, names or resrefs: only counts. (The JSON
//! that `formats scan` hashes for the PyKotor cross-check is the canonical
//! GFF JSON, as before the typed views existed.)

use std::collections::BTreeSet;
use std::fmt::Write as _;

use cotoroid_formats::dlg::{Dlg, DlgIssueKind};
use cotoroid_formats::gff::Gff;
use cotoroid_formats::jrl::{Jrl, JrlIssueKind};

use crate::canonical_json;
use crate::formats_scan::{Kind, Parsed};
use crate::inspect::gff_shape_of;

fn parsed(json: String, byte_exact: bool, roundtrip_ok: bool, notes: Vec<String>) -> Parsed {
    let mut notes = notes;
    notes.sort();
    notes.dedup();
    Parsed {
        json,
        byte_exact,
        roundtrip_ok,
        notes,
    }
}

/// Byte-exactness and re-read stability of the GFF layer.
fn gff_layer(gff: &Gff, bytes: &[u8]) -> (bool, bool) {
    match gff.to_bytes() {
        Ok(w) => (w == bytes, Gff::parse(&w).is_ok_and(|m| &m == gff)),
        Err(_) => (false, false),
    }
}

/// Parse a DLG or JRL through its typed view and report.
///
/// # Errors
///
/// The parser's error text; a kind that is not DLG or JRL is an error.
pub fn parse_dlg_jrl(kind: Kind, bytes: &[u8], with_json: bool) -> Result<Parsed, String> {
    let gff = Gff::parse(bytes).map_err(|e| e.to_string())?;
    let (byte_exact, gff_ok) = gff_layer(&gff, bytes);
    match kind {
        Kind::Dlg => {
            let dlg = Dlg::from_gff(&gff).map_err(|e| e.to_string())?;
            let view_ok = Dlg::from_gff(&dlg.to_gff()).is_ok_and(|again| again == dlg)
                && gff_shape_of(&dlg.to_gff()) == gff_shape_of(&gff);
            let notes = dlg_notes(&dlg);
            let json = if with_json {
                canonical_json::gff_to_json(&gff)
            } else {
                String::new()
            };
            Ok(parsed(json, byte_exact, gff_ok && view_ok, notes))
        }
        Kind::Jrl => {
            let jrl = Jrl::from_gff(&gff).map_err(|e| e.to_string())?;
            let view_ok = Jrl::from_gff(&jrl.to_gff()).is_ok_and(|again| again == jrl)
                && gff_shape_of(&jrl.to_gff()) == gff_shape_of(&gff);
            let notes = jrl_notes(&jrl);
            let json = if with_json {
                canonical_json::gff_to_json(&gff)
            } else {
                String::new()
            };
            Ok(parsed(json, byte_exact, gff_ok && view_ok, notes))
        }
        _ => Err("not a DLG or JRL kind".to_owned()),
    }
}

fn dlg_notes(d: &Dlg) -> Vec<String> {
    let v = d.validate();
    let mut notes = Vec::new();
    let mut add = |cond: bool, code: &str| {
        if cond {
            notes.push(code.to_owned());
        }
    };
    add(
        v.issues
            .iter()
            .any(|i| matches!(i.kind, DlgIssueKind::LinkOutOfRange { .. })),
        "link-out-of-range",
    );
    add(
        v.issues
            .iter()
            .any(|i| matches!(i.kind, DlgIssueKind::LinkWithoutIndex)),
        "link-without-index",
    );
    add(v.wrong_link_lists() > 0, "wrong-link-list");
    add(
        !v.unreachable_entries.is_empty() || !v.unreachable_replies.is_empty(),
        "unreachable-nodes",
    );
    add(v.back_edges > 0, "cycles");
    add(d.starting.is_empty(), "no-starting-list");
    add(d.entries.is_empty(), "no-entries");
    add(!d.anomalies().is_empty(), "field-anomalies");
    add(!d.unmodelled_labels().is_empty(), "unmodelled-fields");
    notes
}

fn jrl_notes(j: &Jrl) -> Vec<String> {
    let v = j.validate();
    let mut notes = Vec::new();
    let mut add = |kind: JrlIssueKind, code: &str| {
        if v.count(kind) > 0 {
            notes.push(code.to_owned());
        }
    };
    add(JrlIssueKind::CategoryWithoutTag, "category-without-tag");
    add(JrlIssueKind::DuplicateTag, "duplicate-tag");
    add(JrlIssueKind::EntryWithoutId, "entry-without-id");
    add(JrlIssueKind::DuplicateEntryId, "duplicate-entry-id");
    add(JrlIssueKind::NoEndEntry, "category-without-end-entry");
    let unmodelled = !j.extra.is_empty()
        || j.categories
            .iter()
            .any(|c| !c.extra.is_empty() || c.entries.iter().any(|e| !e.extra.is_empty()));
    if unmodelled {
        notes.push("unmodelled-fields".to_owned());
    }
    notes
}

fn read_gff(bytes: &[u8]) -> Result<Gff, String> {
    Gff::parse(bytes).map_err(|e| e.to_string())
}

/// Shape of a DLG: counts only.
///
/// # Errors
///
/// The parser's error text.
pub fn dlg_shape(bytes: &[u8]) -> Result<String, String> {
    let gff = read_gff(bytes)?;
    let d = Dlg::from_gff(&gff).map_err(|e| e.to_string())?;
    let v = d.validate();
    let nodes = || d.entries.iter().chain(&d.replies);
    let count =
        |f: &dyn Fn(&cotoroid_formats::dlg::DlgNode) -> bool| nodes().filter(|n| f(n)).count();
    let scripts = d.script_refs();
    let distinct_scripts: BTreeSet<&str> = scripts.iter().map(|s| s.resref.as_str()).collect();
    let h = &d.header;
    let mut out = String::new();
    let _ = writeln!(out, "format: dlg");
    let _ = writeln!(out, "entries: {}", d.entries.len());
    let _ = writeln!(out, "replies: {}", d.replies.len());
    let _ = writeln!(out, "starting_links: {}", d.starting.len());
    let _ = writeln!(out, "stunts: {}", d.stunts.len());
    let _ = writeln!(out, "links_checked: {}", v.links_checked);
    let _ = writeln!(out, "links_in_range: {}", v.links_in_range);
    let _ = writeln!(out, "link_issues: {}", v.issues.len());
    let _ = writeln!(out, "wrong_link_lists: {}", v.wrong_link_lists());
    let _ = writeln!(out, "reachable_entries: {}", v.reachable_entries);
    let _ = writeln!(out, "reachable_replies: {}", v.reachable_replies);
    let _ = writeln!(out, "unreachable_entries: {}", v.unreachable_entries.len());
    let _ = writeln!(out, "unreachable_replies: {}", v.unreachable_replies.len());
    let _ = writeln!(out, "back_edges: {}", v.back_edges);
    let _ = writeln!(
        out,
        "nodes_with_strref: {}",
        count(&|n| n.text.as_ref().is_some_and(|t| t.strref.is_some()))
    );
    let _ = writeln!(
        out,
        "nodes_with_embedded_text: {}",
        count(&|n| n.text.as_ref().is_some_and(|t| !t.substrings.is_empty()))
    );
    let _ = writeln!(out, "nodes_empty_text: {}", d.empty_text_nodes().len());
    let _ = writeln!(
        out,
        "nodes_with_voice: {}",
        count(&|n| n.vo_resref.as_ref().is_some_and(|r| !r.is_empty()))
    );
    let _ = writeln!(
        out,
        "nodes_with_sound: {}",
        count(&|n| n.sound.as_ref().is_some_and(|r| !r.is_empty()))
    );
    let _ = writeln!(
        out,
        "nodes_with_script: {}",
        count(&|n| n.script.as_ref().is_some_and(|r| !r.is_empty()))
    );
    let _ = writeln!(out, "nodes_with_quest: {}", d.quest_refs().len());
    let _ = writeln!(out, "nodes_with_anims: {}", count(&|n| !n.anims.is_empty()));
    let _ = writeln!(out, "script_references: {}", scripts.len());
    let _ = writeln!(out, "distinct_scripts: {}", distinct_scripts.len());
    let _ = writeln!(out, "skippable: {:?}", h.skippable);
    let _ = writeln!(out, "conversation_type: {:?}", h.conversation_type);
    let _ = writeln!(out, "animated_cut: {:?}", h.animated_cut);
    let _ = writeln!(out, "old_hit_check: {:?}", h.old_hit_check);
    let _ = writeln!(
        out,
        "end_scripts: {}",
        [&h.end_conversation, &h.end_conver_abort]
            .iter()
            .filter(|r| r.as_ref().is_some_and(|r| !r.is_empty()))
            .count()
    );
    let _ = writeln!(out, "field_anomalies: {}", d.anomalies().len());
    let _ = writeln!(out, "unmodelled_labels: {}", d.unmodelled_labels().len());
    for ((kind, label), n) in d.unmodelled_counts() {
        let _ = writeln!(out, "unmodelled {kind}.{label}: {n}");
    }
    Ok(out)
}

/// Shape of a JRL: counts only.
///
/// # Errors
///
/// The parser's error text.
pub fn jrl_shape(bytes: &[u8]) -> Result<String, String> {
    let gff = read_gff(bytes)?;
    let j = Jrl::from_gff(&gff).map_err(|e| e.to_string())?;
    let v = j.validate();
    let entries: usize = j.categories.iter().map(|c| c.entries.len()).sum();
    let end_entries = j
        .categories
        .iter()
        .flat_map(|c| &c.entries)
        .filter(|e| e.is_end())
        .count();
    let mut out = String::new();
    let _ = writeln!(out, "format: jrl");
    let _ = writeln!(out, "categories: {}", j.categories.len());
    let _ = writeln!(out, "entries: {entries}");
    let _ = writeln!(out, "end_entries: {end_entries}");
    let _ = writeln!(out, "categories_with_end: {}", v.categories_with_end);
    let _ = writeln!(
        out,
        "categories_with_unique_ids: {}",
        v.categories_with_unique_ids
    );
    let _ = writeln!(out, "issues: {}", v.issues.len());
    for kind in [
        JrlIssueKind::CategoryWithoutTag,
        JrlIssueKind::DuplicateTag,
        JrlIssueKind::EntryWithoutId,
        JrlIssueKind::DuplicateEntryId,
        JrlIssueKind::NoEndEntry,
    ] {
        let _ = writeln!(out, "issue.{kind:?}: {}", v.count(kind));
    }
    let _ = writeln!(
        out,
        "entries_with_strref: {}",
        j.categories
            .iter()
            .flat_map(|c| &c.entries)
            .filter(|e| e.text.as_ref().is_some_and(|t| t.strref.is_some()))
            .count()
    );
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_formats::dlg::{DlgLink, DlgNode};
    use cotoroid_formats::gff::{LocString, ResRef};
    use cotoroid_formats::jrl::{JrlCategory, JrlEntry};

    fn sample_dlg() -> Dlg {
        let text = |n: u32| {
            Some(LocString {
                strref: Some(n),
                substrings: Vec::new(),
            })
        };
        let link = |i: u32| DlgLink {
            index: Some(i),
            ..DlgLink::default()
        };
        let mut d = Dlg::default();
        d.entries.push(DlgNode {
            text: text(1000),
            script: Some(ResRef::new("secret_script")),
            quest: Some("SecretQuest".into()),
            reply_links: Some(vec![link(0), link(7)]),
            ..DlgNode::default()
        });
        d.entries.push(DlgNode {
            text: text(1001),
            reply_links: Some(vec![]),
            ..DlgNode::default()
        });
        d.replies.push(DlgNode {
            text: text(1002),
            entry_links: Some(vec![]),
            ..DlgNode::default()
        });
        d.starting.push(link(0));
        d
    }

    #[test]
    fn dlg_scan_reports_notes_and_roundtrips() {
        let bytes = sample_dlg().to_bytes().unwrap();
        let p = parse_dlg_jrl(Kind::Dlg, &bytes, true).unwrap();
        assert!(p.roundtrip_ok);
        assert!(p.byte_exact, "written by the same writer");
        assert_eq!(p.notes, vec!["link-out-of-range", "unreachable-nodes"]);
        assert!(
            p.json.starts_with("{\"format\":\"gff\""),
            "the canonical GFF JSON of the earlier scans"
        );
    }

    #[test]
    fn dlg_shape_has_counts_and_no_names() {
        let bytes = sample_dlg().to_bytes().unwrap();
        let text = dlg_shape(&bytes).unwrap();
        assert!(text.contains("entries: 2\n"));
        assert!(text.contains("links_in_range: 2\n"));
        assert!(text.contains("unreachable_entries: 1\n"));
        assert!(text.contains("nodes_with_quest: 1\n"));
        assert!(text.contains("old_hit_check: "));
        assert!(!text.contains("secret") && !text.contains("Secret"));
    }

    #[test]
    fn jrl_scan_and_shape() {
        let j = Jrl {
            categories: vec![JrlCategory {
                tag: Some("SecretTag".into()),
                entries: vec![
                    JrlEntry {
                        id: Some(1),
                        end: Some(0),
                        ..JrlEntry::default()
                    },
                    JrlEntry {
                        id: Some(1),
                        end: Some(0),
                        ..JrlEntry::default()
                    },
                ],
                ..JrlCategory::default()
            }],
            ..Jrl::default()
        };
        let bytes = j.to_bytes().unwrap();
        let p = parse_dlg_jrl(Kind::Jrl, &bytes, false).unwrap();
        assert!(p.roundtrip_ok);
        assert_eq!(
            p.notes,
            vec!["category-without-end-entry", "duplicate-entry-id"]
        );
        let text = jrl_shape(&bytes).unwrap();
        assert!(text.contains("categories: 1\n") && text.contains("entries: 2\n"));
        assert!(!text.contains("Secret"));
    }

    #[test]
    fn wrong_kinds_and_garbage_are_errors() {
        let bytes = sample_dlg().to_bytes().unwrap();
        assert!(parse_dlg_jrl(Kind::Jrl, &bytes, false).is_err());
        assert!(parse_dlg_jrl(Kind::Dlg, b"garbage", false).is_err());
        assert!(parse_dlg_jrl(Kind::Gff, &bytes, false).is_err());
        assert!(dlg_shape(b"garbage").is_err());
        assert!(jrl_shape(&bytes).is_err());
    }
}

/// The dialogue, journal, audio and lip-sync kinds through the loose-file scan.
#[cfg(test)]
mod scan_tests {
    use crate::formats_scan::{Kind, scan};
    use cotoroid_formats::dlg::{Dlg, DlgLink, DlgNode};
    use cotoroid_formats::gff::{FileType, Gff, LocString};
    use cotoroid_formats::jrl::{Jrl, JrlCategory, JrlEntry};
    use cotoroid_formats::lip::{Lip, LipKeyframe};
    use cotoroid_formats::ssf::Ssf;

    fn pcm_wav() -> Vec<u8> {
        let data_len = 16 * 100u32;
        let mut b = b"RIFF".to_vec();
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

    #[test]
    fn dlg_jrl_wav_lip_and_ssf_are_counted_with_typed_readers() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut dlg = Dlg::default();
        dlg.starting.push(DlgLink {
            index: Some(0),
            ..DlgLink::default()
        });
        dlg.entries.push(DlgNode {
            text: Some(LocString {
                strref: Some(1),
                substrings: Vec::new(),
            }),
            reply_links: Some(vec![]),
            ..DlgNode::default()
        });
        std::fs::write(root.join("a.dlg"), dlg.to_bytes().unwrap()).unwrap();
        // A GFF with the wrong tag is a typed-view failure, not a GFF one.
        let utc = Gff::new(FileType::from_tag("UTC ").unwrap());
        std::fs::write(root.join("b.DLG"), utc.to_bytes().unwrap()).unwrap();
        let jrl = Jrl {
            categories: vec![JrlCategory {
                tag: Some("t".into()),
                entries: vec![JrlEntry {
                    id: Some(1),
                    end: Some(1),
                    ..JrlEntry::default()
                }],
                ..JrlCategory::default()
            }],
            ..Jrl::default()
        };
        std::fs::write(root.join("global.jrl"), jrl.to_bytes().unwrap()).unwrap();
        std::fs::write(root.join("v.wav"), pcm_wav()).unwrap();
        std::fs::write(root.join("bad.wav"), b"RIFF").unwrap();
        let lip = Lip {
            length: 1.0,
            keyframes: vec![LipKeyframe {
                time: 0.5,
                shape: 3,
            }],
            trailing: Vec::new(),
        };
        std::fs::write(root.join("l.lip"), lip.to_bytes().unwrap()).unwrap();
        std::fs::write(root.join("s.ssf"), Ssf::new_empty().to_bytes().unwrap()).unwrap();

        let r = scan(root, None).unwrap();
        assert_eq!((r.by_ext["dlg"].files, r.by_ext["dlg"].ok), (2, 1));
        assert_eq!(r.by_ext["dlg"].failed, 1);
        assert_eq!(r.by_ext["dlg"].byte_exact, 1);
        assert_eq!(r.by_ext["jrl"].ok, 1);
        assert_eq!((r.by_ext["wav"].files, r.by_ext["wav"].ok), (2, 1));
        assert_eq!(r.by_ext["lip"].byte_exact, 1);
        assert_eq!(r.by_ext["ssf"].byte_exact, 1);
        assert_eq!(r.failed(), 2);
        assert_eq!(r.roundtrip_broken(), 0);
        assert!(r.notes.contains_key("wav:encoding-pcm"));
        let failing: Vec<&str> = r.failures.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(failing, vec!["b.DLG", "bad.wav"]);
        assert!(r.failures[0].1.contains("not \"DLG \""));
    }

    #[test]
    fn extension_and_type_id_tables_route_to_the_typed_kinds() {
        for (ext, kind) in [
            ("dlg", Kind::Dlg),
            ("jrl", Kind::Jrl),
            ("wav", Kind::Wav),
            ("lip", Kind::Lip),
            ("ssf", Kind::Ssf),
        ] {
            assert_eq!(Kind::from_extension(ext), Some(kind));
        }
        for (id, kind) in [
            (2029, Kind::Dlg),
            (2056, Kind::Jrl),
            (4, Kind::Wav),
            (3004, Kind::Lip),
            (2060, Kind::Ssf),
        ] {
            assert_eq!(Kind::from_type_id(id), Some(kind));
        }
        // The PyKotor cross-check hashes DLG and JRL as GFF.
        assert_eq!(Kind::Dlg.crosscheck_label(), "gff");
        assert_eq!(Kind::Jrl.crosscheck_label(), "gff");
        assert_eq!(Kind::Wav.crosscheck_label(), "wav");
        // Everything else in the GFF family stays generic.
        assert_eq!(Kind::from_extension("git"), Some(Kind::Gff));
        assert_eq!(Kind::from_type_id(2023), Some(Kind::Gff));
    }
}
