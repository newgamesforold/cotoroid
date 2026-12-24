// SPDX-License-Identifier: GPL-3.0-or-later

//! TLK, LYT, VIS and walkmesh (WOK/PWK/DWK) support for `inspect` and
//! `formats scan`.
//!
//! Everything printed here is a count, a size, a flag or a language id. No
//! string of a talk table, no room or door name and no coordinate is ever
//! written to the output, so the commands are safe to run on game content.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::Path;

use cotoroid_formats::lyt::{LineEnding, Lyt};
use cotoroid_formats::tlk::{self, Tlk, TlkError, TlkIndex};
use cotoroid_formats::vis::Vis;
use cotoroid_formats::walkmesh::{Validation, Walkmesh, WalkmeshKind};

use crate::formats_scan::{Kind, Parsed};

/// Which surface materials are walkable. Lives in `cotoroid-formats` since
/// Surface materials (the core walkmesh uses it); re-exported for existing callers.
pub use cotoroid_formats::surfacemat::SurfaceTable;

fn dedup(mut notes: Vec<String>) -> Vec<String> {
    notes.sort();
    notes.dedup();
    notes
}

fn new_parsed(json: String, byte_exact: bool, roundtrip_ok: bool, notes: Vec<String>) -> Parsed {
    Parsed {
        json,
        byte_exact,
        roundtrip_ok,
        notes: dedup(notes),
    }
}

/// Parse a TLK, LYT, VIS or walkmesh and report. The notes are one per
/// oddity kind per file (not per occurrence).
///
/// # Errors
///
/// The parser's error text; a kind that is not one of the four is an error.
pub fn parse_extra(
    kind: Kind,
    bytes: &[u8],
    with_json: bool,
    surface: Option<&SurfaceTable>,
) -> Result<Parsed, String> {
    match kind {
        Kind::Tlk => parse_tlk(bytes, with_json),
        Kind::Lyt => parse_lyt(bytes, with_json),
        Kind::Vis => parse_vis(bytes, with_json),
        Kind::Bwm => parse_bwm(bytes, with_json, surface),
        _ => Err("not a TLK, LYT, VIS or walkmesh kind".to_owned()),
    }
}

fn parse_tlk(bytes: &[u8], with_json: bool) -> Result<Parsed, String> {
    let index = TlkIndex::parse(bytes).map_err(|e| e.to_string())?;
    let mut notes = tlk_notes(&index);
    let stats = decode_all(&index, bytes, &mut notes);
    let model = Tlk::parse(bytes).map_err(|e| e.to_string())?;
    let written = model.to_bytes();
    let (byte_exact, roundtrip_ok) = match &written {
        Ok(w) => (w == bytes, Tlk::parse(w).is_ok_and(|m| m == model)),
        Err(_) => (false, false),
    };
    let json = if with_json {
        format!(
            "{{\"format\":\"tlk\",\"language\":{},\"entries\":{},\"with_text\":{},\"with_sound\":{}}}",
            index.language_id(),
            index.len(),
            stats.with_text,
            index.entries().iter().filter(|e| e.has_sound()).count()
        )
    } else {
        String::new()
    };
    Ok(new_parsed(json, byte_exact, roundtrip_ok, notes))
}

fn tlk_notes(index: &TlkIndex) -> Vec<String> {
    let r = index.report();
    let mut notes = Vec::new();
    let mut add = |cond: bool, code: &str| {
        if cond {
            notes.push(code.to_owned());
        }
    };
    add(!r.canonical, "not-canonical");
    add(r.unknown_language, "unknown-language");
    add(r.unknown_flag_bits > 0, "unknown-flag-bits");
    add(r.text_clear_with_extent > 0, "text-clear-with-extent");
    add(r.sound_clear_with_resref > 0, "sound-clear-with-resref");
    add(
        r.sound_length_clear_with_value > 0,
        "sound-length-clear-with-value",
    );
    add(r.bad_sound_length > 0, "bad-sound-length");
    add(r.resref_junk_after_nul > 0, "resref-junk-after-nul");
    add(r.out_of_order_extents > 0, "out-of-order-extents");
    add(r.gap_extents > 0, "gap-extents");
    add(r.trailing_bytes > 0, "trailing-bytes");
    add(r.table_gap > 0, "gap-between-table-and-strings");
    notes
}

/// Totals of decoding every entry once.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DecodeStats {
    /// Entries with the text bit set.
    pub with_text: usize,
    /// Entries decoded without error.
    pub decoded: usize,
    /// Entries whose language has no built-in decoder.
    pub unsupported_codepage: usize,
    /// Entries with a NUL byte inside the text.
    pub with_nul: usize,
    /// Entries whose text is empty although the text bit is set.
    pub empty: usize,
    /// Longest text, in bytes.
    pub max_len: usize,
    /// Sum of the text lengths, in bytes.
    pub total_bytes: u64,
}

/// Decode every entry once (the T1 requirement for TLK). The decoded text is
/// dropped immediately; only counts survive.
fn decode_all(index: &TlkIndex, data: &[u8], notes: &mut Vec<String>) -> DecodeStats {
    let mut s = DecodeStats::default();
    for (i, e) in index.entries().iter().enumerate() {
        let strref = u32::try_from(i).unwrap_or(u32::MAX);
        if !e.has_text() {
            continue;
        }
        s.with_text += 1;
        let Some(bytes) = index.text_bytes(data, strref) else {
            notes.push("text-bytes-unavailable".to_owned());
            continue;
        };
        s.max_len = s.max_len.max(bytes.len());
        s.total_bytes += bytes.len() as u64;
        if bytes.is_empty() {
            s.empty += 1;
        }
        if bytes.contains(&0) {
            s.with_nul += 1;
        }
        match tlk::decode_text(index.language_id(), bytes) {
            Ok(_) => s.decoded += 1,
            Err(TlkError::UnsupportedCodePage { .. }) => s.unsupported_codepage += 1,
            Err(_) => notes.push("decode-error".to_owned()),
        }
    }
    if s.with_nul > 0 {
        notes.push("nul-inside-text".to_owned());
    }
    if s.unsupported_codepage > 0 {
        notes.push("unsupported-codepage".to_owned());
    }
    s
}

fn lyt_shape_json(l: &Lyt) -> String {
    format!(
        "{{\"format\":\"lyt\",\"rooms\":{},\"tracks\":{},\"obstacles\":{},\"door_hooks\":{}}}",
        l.rooms.len(),
        l.tracks.len(),
        l.obstacles.len(),
        l.door_hooks.len()
    )
}

fn parse_lyt(bytes: &[u8], with_json: bool) -> Result<Parsed, String> {
    let (model, found) = Lyt::parse(bytes).map_err(|e| e.to_string())?;
    let notes = found.iter().map(|n| n.kind.code().to_owned()).collect();
    let mut byte_exact = false;
    let mut roundtrip_ok = false;
    for eol in [LineEnding::Lf, LineEnding::CrLf] {
        if let Ok(w) = model.to_bytes(eol) {
            byte_exact |= w == bytes;
            roundtrip_ok = Lyt::parse(&w).is_ok_and(|(m, _)| m == model);
        }
    }
    let json = if with_json {
        lyt_shape_json(&model)
    } else {
        String::new()
    };
    Ok(new_parsed(json, byte_exact, roundtrip_ok, notes))
}

fn vis_shape_json(v: &Vis) -> String {
    format!(
        "{{\"format\":\"vis\",\"blocks\":{},\"children\":{}}}",
        v.blocks.len(),
        v.blocks.iter().map(|b| b.visible.len()).sum::<usize>()
    )
}

fn parse_vis(bytes: &[u8], with_json: bool) -> Result<Parsed, String> {
    let (model, found) = Vis::parse(bytes).map_err(|e| e.to_string())?;
    let notes = found.iter().map(|n| n.kind.code().to_owned()).collect();
    let mut byte_exact = false;
    let mut roundtrip_ok = false;
    for eol in [LineEnding::Lf, LineEnding::CrLf] {
        if let Ok(w) = model.to_bytes(eol) {
            byte_exact |= w == bytes;
            roundtrip_ok = Vis::parse(&w).is_ok_and(|(m, _)| m == model);
        }
    }
    let json = if with_json {
        vis_shape_json(&model)
    } else {
        String::new()
    };
    Ok(new_parsed(json, byte_exact, roundtrip_ok, notes))
}

/// Every failing check of a validation, as a note `check:<name>`: one note
/// per failing check per mesh, whatever the number of failing elements.
fn validation_notes(v: &Validation) -> Vec<String> {
    v.failures()
        .into_iter()
        .map(|(name, _)| format!("check:{name}"))
        .collect()
}

fn bwm_shape_json(m: &Walkmesh) -> String {
    format!(
        "{{\"format\":\"bwm\",\"type\":{},\"vertices\":{},\"faces\":{},\"aabb\":{},\"adjacency\":{},\"edges\":{},\"perimeters\":{}}}",
        m.kind.raw(),
        m.vertices.len(),
        m.faces.len(),
        m.aabb.len(),
        m.adjacency.len(),
        m.edges.len(),
        m.perimeters.len()
    )
}

fn parse_bwm(
    bytes: &[u8],
    with_json: bool,
    surface: Option<&SurfaceTable>,
) -> Result<Parsed, String> {
    let mesh = Walkmesh::parse(bytes).map_err(|e| e.to_string())?;
    let validation = match surface {
        Some(t) => mesh.validate_with(&|m| t.walkable(m)),
        None => mesh.validate(),
    };
    let notes = validation_notes(&validation);
    // Compare through bytes: NaN-valued stored floats make `==` on models
    // useless, and the writer is deterministic.
    let written = mesh.to_bytes();
    let (byte_exact, roundtrip_ok) = match &written {
        Ok(w) => (
            w == bytes,
            Walkmesh::parse(w)
                .and_then(|m| m.to_bytes())
                .is_ok_and(|again| &again == w),
        ),
        Err(_) => (false, false),
    };
    let json = if with_json {
        bwm_shape_json(&mesh)
    } else {
        String::new()
    };
    Ok(new_parsed(json, byte_exact, roundtrip_ok, notes))
}

// ---------------------------------------------------------------------------
// inspect shapes
// ---------------------------------------------------------------------------

/// Shape of a TLK: counts only.
///
/// # Errors
///
/// The parser's error text.
pub fn tlk_shape(bytes: &[u8]) -> Result<String, String> {
    let index = TlkIndex::parse(bytes).map_err(|e| e.to_string())?;
    let mut notes = Vec::new();
    let d = decode_all(&index, bytes, &mut notes);
    let r = index.report();
    let mut out = String::new();
    let _ = writeln!(out, "format: tlk");
    let _ = writeln!(out, "language_id: {}", index.language_id());
    let _ = writeln!(
        out,
        "language: {}",
        index.language().map_or("unknown", tlk::TlkLanguage::name)
    );
    let _ = writeln!(out, "entries: {}", index.len());
    let _ = writeln!(out, "string_offset: {}", index.string_offset());
    let _ = writeln!(out, "file_bytes: {}", index.input_len());
    let _ = writeln!(out, "canonical: {}", r.canonical);
    let _ = writeln!(out, "entries_with_text: {}", d.with_text);
    let _ = writeln!(
        out,
        "entries_with_sound: {}",
        index.entries().iter().filter(|e| e.has_sound()).count()
    );
    let _ = writeln!(
        out,
        "entries_with_sound_length: {}",
        index
            .entries()
            .iter()
            .filter(|e| e.has_sound_length())
            .count()
    );
    let _ = writeln!(out, "empty_texts: {}", d.empty);
    let _ = writeln!(out, "texts_with_nul: {}", d.with_nul);
    let _ = writeln!(out, "decoded_ok: {}", d.decoded);
    let _ = writeln!(out, "unsupported_codepage: {}", d.unsupported_codepage);
    let _ = writeln!(out, "max_text_bytes: {}", d.max_len);
    let _ = writeln!(out, "total_text_bytes: {}", d.total_bytes);
    let _ = writeln!(out, "unknown_flag_bits: {}", r.unknown_flag_bits);
    let _ = writeln!(out, "text_clear_with_extent: {}", r.text_clear_with_extent);
    let _ = writeln!(out, "trailing_bytes: {}", r.trailing_bytes);
    Ok(out)
}

/// One line per entry: `strref`, flags in hex, text length, SHA-256 of the
/// raw text bytes, the lowercased voice-over resref and the sound length
/// bits. No text is printed, but the voice-over names are game-derived: keep
/// the output under `private/logs/`.
///
/// # Errors
///
/// The parser's error text.
pub fn tlk_listing(bytes: &[u8]) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    let index = TlkIndex::parse(bytes).map_err(|e| e.to_string())?;
    let mut out = String::new();
    for (i, e) in index.entries().iter().enumerate() {
        let strref = u32::try_from(i).unwrap_or(u32::MAX);
        let text = index.text_bytes(bytes, strref).unwrap_or_default();
        let digest = Sha256::digest(text);
        let hex = digest.iter().fold(String::new(), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        });
        let sound = cotoroid_formats::resref::ResRef16::from_raw(&e.sound_resref);
        let _ = writeln!(
            out,
            "{i}\t{:#x}\t{}\t{hex}\t{sound}\t{}",
            e.flags,
            text.len(),
            e.sound_length_bits
        );
    }
    Ok(out)
}

/// Shape of a LYT: counts only.
///
/// # Errors
///
/// The parser's error text.
pub fn lyt_shape(bytes: &[u8]) -> Result<String, String> {
    let (lyt, notes) = Lyt::parse(bytes).map_err(|e| e.to_string())?;
    let mut out = String::new();
    let _ = writeln!(out, "format: lyt");
    let _ = writeln!(out, "preamble_lines: {}", lyt.preamble.len());
    let _ = writeln!(out, "file_dependency: {}", lyt.file_dependency.is_some());
    let _ = writeln!(out, "rooms: {}", lyt.rooms.len());
    let _ = writeln!(out, "tracks: {}", lyt.tracks.len());
    let _ = writeln!(out, "obstacles: {}", lyt.obstacles.len());
    let _ = writeln!(out, "door_hooks: {}", lyt.door_hooks.len());
    let rooms: BTreeSet<String> = lyt.rooms.iter().map(|r| r.key()).collect();
    let _ = writeln!(out, "distinct_room_names: {}", rooms.len());
    let unknown_hook_rooms = lyt
        .door_hooks
        .iter()
        .filter(|h| !rooms.contains(&h.room.to_ascii_lowercase()))
        .count();
    let _ = writeln!(out, "door_hooks_in_unknown_room: {unknown_hook_rooms}");
    write_notes(&mut out, notes.iter().map(|n| n.kind.code()));
    Ok(out)
}

/// Shape of a VIS: counts only.
///
/// # Errors
///
/// The parser's error text.
pub fn vis_shape(bytes: &[u8]) -> Result<String, String> {
    let (vis, notes) = Vis::parse(bytes).map_err(|e| e.to_string())?;
    let mut out = String::new();
    let _ = writeln!(out, "format: vis");
    let _ = writeln!(out, "blocks: {}", vis.blocks.len());
    let rooms: BTreeSet<String> = vis
        .blocks
        .iter()
        .map(|b| b.room.to_ascii_lowercase())
        .collect();
    let pairs: BTreeSet<(String, String)> = vis
        .blocks
        .iter()
        .flat_map(|b| {
            b.visible
                .iter()
                .map(|c| (b.room.to_ascii_lowercase(), c.to_ascii_lowercase()))
        })
        .collect();
    let names: BTreeSet<String> = vis
        .blocks
        .iter()
        .flat_map(|b| std::iter::once(&b.room).chain(&b.visible))
        .map(|n| n.to_ascii_lowercase())
        .collect();
    let _ = writeln!(out, "distinct_names: {}", names.len());
    let _ = writeln!(out, "distinct_rooms: {}", rooms.len());
    let _ = writeln!(out, "distinct_pairs: {}", pairs.len());
    let _ = writeln!(
        out,
        "children: {}",
        vis.blocks.iter().map(|b| b.visible.len()).sum::<usize>()
    );
    let _ = writeln!(
        out,
        "max_children: {}",
        vis.blocks
            .iter()
            .map(|b| b.visible.len())
            .max()
            .unwrap_or(0)
    );
    let _ = writeln!(
        out,
        "empty_blocks: {}",
        vis.blocks.iter().filter(|b| b.visible.is_empty()).count()
    );
    write_notes(&mut out, notes.iter().map(|n| n.kind.code()));
    Ok(out)
}

/// Shape of a walkmesh: counts only, plus the validation counters.
///
/// `surface` adds the walkable-aware checks.
///
/// # Errors
///
/// The parser's error text.
pub fn bwm_shape(bytes: &[u8], surface: Option<&SurfaceTable>) -> Result<String, String> {
    let m = Walkmesh::parse(bytes).map_err(|e| e.to_string())?;
    let v = match surface {
        Some(t) => m.validate_with(&|id| t.walkable(id)),
        None => m.validate(),
    };
    let mut out = String::new();
    let _ = writeln!(out, "format: bwm");
    let _ = writeln!(
        out,
        "type: {} ({})",
        m.kind.raw(),
        match m.kind {
            WalkmeshKind::Area => "area",
            WalkmeshKind::Object => "object",
        }
    );
    let _ = writeln!(out, "file_bytes: {}", bytes.len());
    let _ = writeln!(out, "vertices: {}", m.vertices.len());
    let _ = writeln!(out, "faces: {}", m.faces.len());
    let materials: BTreeSet<u32> = m.materials.iter().copied().collect();
    let _ = writeln!(out, "distinct_materials: {}", materials.len());
    let _ = writeln!(out, "aabb_nodes: {}", m.aabb.len());
    let _ = writeln!(
        out,
        "aabb_leaves: {}",
        m.aabb.iter().filter(|n| n.is_leaf()).count()
    );
    let _ = writeln!(out, "adjacency_rows: {}", m.adjacency.len());
    let _ = writeln!(out, "edges: {}", m.edges.len());
    let transitions: BTreeSet<i32> = m
        .edges
        .iter()
        .map(|e| e.transition)
        .filter(|&t| t != -1)
        .collect();
    let _ = writeln!(out, "distinct_transitions: {}", transitions.len());
    let _ = writeln!(out, "perimeters: {}", m.perimeters.len());
    let canonical = m.to_bytes().is_ok_and(|w| w == bytes);
    let _ = writeln!(out, "canonical_layout: {canonical}");
    let _ = writeln!(out, "header_unknown: {}", m.header_unknown);
    let _ = writeln!(
        out,
        "walkable_aware_checks: {}",
        surface.is_some_and(|t| !t.is_empty())
    );
    let failures = v.failures();
    let _ = writeln!(out, "failing_checks: {}", failures.len());
    for (name, n) in failures {
        let _ = writeln!(out, "check.{name}: {n}");
    }
    Ok(out)
}

fn write_notes<'a>(out: &mut String, codes: impl Iterator<Item = &'a str>) {
    let mut counts = std::collections::BTreeMap::<&str, usize>::new();
    for c in codes {
        *counts.entry(c).or_default() += 1;
    }
    let _ = writeln!(out, "notes: {}", counts.values().sum::<usize>());
    for (code, n) in counts {
        let _ = writeln!(out, "note.{code}: {n}");
    }
}

// ---------------------------------------------------------------------------
// dialog.tlk
// ---------------------------------------------------------------------------

/// What `formats scan --profile` found out about one talk table file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DialogTlkSummary {
    /// File name as found on disk.
    pub file: String,
    /// Size in bytes.
    pub bytes: u64,
    /// Header language id.
    pub language_id: u32,
    /// English name of the language, or `unknown`.
    pub language: String,
    /// Entry count.
    pub entries: usize,
    /// Decoding totals.
    pub decode: DecodeStats,
    /// Layout is canonical.
    pub canonical: bool,
    /// `write(parse(x)) == x`.
    pub byte_exact: bool,
    /// The lazy reader (from a `Read + Seek`) and the slice reader agree.
    pub readers_agree: bool,
    /// Oddity codes.
    pub notes: Vec<String>,
    /// Set if the file did not parse.
    pub error: Option<String>,
}

impl DialogTlkSummary {
    /// One-line text for the report.
    #[must_use]
    pub fn render(&self) -> String {
        if let Some(e) = &self.error {
            return format!("{}: FAILED: {e}", self.file);
        }
        format!(
            "{}: {} bytes, language {} ({}), {} entries, {} with text ({} decoded, {} empty, {} with NUL, {} unsupported code page, longest {} bytes), canonical {}, byte-exact {}, lazy==slice {}{}",
            self.file,
            self.bytes,
            self.language_id,
            self.language,
            self.entries,
            self.decode.with_text,
            self.decode.decoded,
            self.decode.empty,
            self.decode.with_nul,
            self.decode.unsupported_codepage,
            self.decode.max_len,
            self.canonical,
            self.byte_exact,
            self.readers_agree,
            if self.notes.is_empty() {
                String::new()
            } else {
                format!(", notes [{}]", self.notes.join(", "))
            }
        )
    }
}

/// Scan one `dialog.tlk`-style file: lazy index through a file handle, slice
/// index, every entry decoded once, full parse and write.
#[must_use]
pub fn scan_talk_table(path: &Path) -> DialogTlkSummary {
    let file = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut s = DialogTlkSummary {
        file,
        ..DialogTlkSummary::default()
    };
    let fail = |mut s: DialogTlkSummary, e: String| {
        s.error = Some(e);
        s
    };
    let data = match std::fs::read(path) {
        Ok(d) => d,
        Err(e) => return fail(s, format!("read error: {e}")),
    };
    s.bytes = data.len() as u64;
    let lazy = match std::fs::File::open(path) {
        Ok(mut f) => TlkIndex::read(&mut f),
        Err(e) => return fail(s, format!("open error: {e}")),
    };
    let slice = TlkIndex::parse(&data);
    let index = match (&lazy, &slice) {
        (Ok(a), Ok(b)) => {
            s.readers_agree = a == b;
            b.clone()
        }
        (Err(e), _) | (_, Err(e)) => return fail(s, e.to_string()),
    };
    s.language_id = index.language_id();
    s.language = index
        .language()
        .map_or("unknown", tlk::TlkLanguage::name)
        .to_owned();
    s.entries = index.len();
    s.canonical = index.report().canonical;
    let mut notes = tlk_notes(&index);
    s.decode = decode_all(&index, &data, &mut notes);
    s.byte_exact = Tlk::parse(&data)
        .and_then(|m| m.to_bytes())
        .is_ok_and(|w| w == data);
    s.notes = dedup(notes);
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_formats::tlk::TlkRecord;
    use cotoroid_formats::twoda::TwoDa;
    use cotoroid_formats::vis::VisBlock;

    fn small_tlk() -> Vec<u8> {
        let mut t = Tlk::new(0);
        t.push(TlkRecord::with_text("secret one").unwrap());
        t.push(TlkRecord::with_text("").unwrap());
        t.to_bytes().unwrap()
    }

    fn square() -> Walkmesh {
        let mut m = Walkmesh::new(WalkmeshKind::Area);
        m.vertices = vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        m.push_face([0, 1, 2], 1);
        m.adjacency = vec![[-1, -1, -1]];
        m.edges = (0..3)
            .map(|i| cotoroid_formats::walkmesh::WalkmeshEdge {
                index: i,
                transition: -1,
            })
            .collect();
        m.perimeters = vec![3];
        m.aabb = vec![cotoroid_formats::walkmesh::AabbNode {
            min: [0.0; 3],
            max: [1.0, 1.0, 0.0],
            face: 0,
            unknown: 4,
            most_significant_plane: 0,
            left: 0,
            right: 0,
        }];
        m
    }

    fn surface() -> SurfaceTable {
        let mut t = TwoDa::new(vec!["Label".into(), "Walk".into()]);
        t.push_row(vec![Some("x".into()), Some("0".into())]);
        t.push_row(vec![Some("y".into()), Some("1".into())]);
        t.push_row(vec![Some("z".into()), None]);
        SurfaceTable::from_twoda(&t)
    }

    #[test]
    fn surface_table_reads_the_walk_column() {
        let s = surface();
        assert_eq!(s.len(), 3);
        assert_eq!(s.walkable(0), Some(false));
        assert_eq!(s.walkable(1), Some(true));
        assert_eq!(s.walkable(2), None);
        assert_eq!(s.walkable(99), None);
        assert!(SurfaceTable::from_twoda(&TwoDa::new(vec!["A".into()])).is_empty());
    }

    #[test]
    fn tlk_shape_prints_counts_not_text() {
        let text = tlk_shape(&small_tlk()).unwrap();
        assert!(text.contains("entries: 2\n"), "{text}");
        assert!(text.contains("language: English\n"));
        assert!(text.contains("canonical: true\n"));
        assert!(text.contains("empty_texts: 1\n"));
        assert!(!text.contains("secret"));
        let p = parse_extra(Kind::Tlk, &small_tlk(), true, None).unwrap();
        assert!(p.byte_exact && p.roundtrip_ok && p.notes.is_empty());
        assert!(!p.json.contains("secret"));
        assert!(parse_extra(Kind::Tlk, b"junk", false, None).is_err());
    }

    #[test]
    fn lyt_and_vis_scan_report_notes_and_round_trip() {
        let lyt = b"beginlayout\n  roomcount 1\n    secretroom 1 2 3\n  trackcount 0\n  obstaclecount 0\n  doorhookcount 0\ndonelayout\n";
        let p = parse_extra(Kind::Lyt, lyt, true, None).unwrap();
        assert!(p.roundtrip_ok);
        assert!(
            !p.byte_exact,
            "different indentation is not the canonical text"
        );
        assert_eq!(
            p.json,
            "{\"format\":\"lyt\",\"rooms\":1,\"tracks\":0,\"obstacles\":0,\"door_hooks\":0}"
        );
        let shape = lyt_shape(lyt).unwrap();
        assert!(shape.contains("rooms: 1\n") && !shape.contains("secretroom"));

        let canonical = Lyt::parse(lyt).unwrap().0.to_bytes(LineEnding::Lf).unwrap();
        assert!(
            parse_extra(Kind::Lyt, &canonical, false, None)
                .unwrap()
                .byte_exact
        );
        let p = parse_extra(Kind::Lyt, b"beginlayout\n", false, None).unwrap();
        assert_eq!(p.notes, ["missing-donelayout"]);
        assert!(parse_extra(Kind::Lyt, b"roomcount 1\n", false, None).is_err());

        let vis = Vis {
            blocks: vec![VisBlock {
                room: "a".into(),
                visible: vec!["b".into()],
            }],
        }
        .to_bytes(LineEnding::Lf)
        .unwrap();
        let p = parse_extra(Kind::Vis, &vis, true, None).unwrap();
        assert!(p.byte_exact && p.roundtrip_ok);
        let shape = vis_shape(&vis).unwrap();
        assert!(shape.contains("blocks: 1\n") && shape.contains("children: 1\n"));
        assert!(parse_extra(Kind::Vis, b"  orphan\n", false, None).is_err());
    }

    #[test]
    fn bwm_scan_reports_failing_checks_per_mesh() {
        let good = square().to_bytes().unwrap();
        let p = parse_extra(Kind::Bwm, &good, true, Some(&surface())).unwrap();
        assert!(p.byte_exact && p.roundtrip_ok);
        assert!(p.notes.is_empty(), "{:?}", p.notes);

        let mut bad = square();
        bad.adjacency[0][0] = 99;
        bad.materials[0] = 77;
        let p = parse_extra(Kind::Bwm, &bad.to_bytes().unwrap(), false, Some(&surface())).unwrap();
        assert!(p.notes.contains(&"check:adjacency-out-of-range".to_owned()));
        assert!(p.notes.contains(&"check:unknown-materials".to_owned()));

        let shape = bwm_shape(&good, Some(&surface())).unwrap();
        assert!(shape.contains("faces: 1\n"));
        assert!(shape.contains("canonical_layout: true\n"));
        assert!(shape.contains("failing_checks: 0\n"));
        assert!(parse_extra(Kind::Bwm, b"BWM V1.0", false, None).is_err());
        assert!(parse_extra(Kind::Gff, b"", false, None).is_err());
    }

    #[test]
    fn tlk_listing_has_hashes_and_lengths_but_no_text() {
        let listing = tlk_listing(&small_tlk()).unwrap();
        let rows: Vec<Vec<&str>> = listing.lines().map(|l| l.split('\t').collect()).collect();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0][0], "0");
        assert_eq!(rows[0][1], "0x1");
        assert_eq!(rows[0][2], "10");
        assert_eq!(rows[0][3].len(), 64);
        assert_eq!(rows[1][2], "0");
        assert!(!listing.contains("secret"));
        assert!(tlk_listing(b"junk").is_err());
    }

    #[test]
    fn dialog_table_scan_uses_both_readers() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("dialog.tlk");
        std::fs::write(&path, small_tlk()).unwrap();
        let s = scan_talk_table(&path);
        assert_eq!(s.error, None);
        assert_eq!((s.entries, s.language_id), (2, 0));
        assert_eq!(s.language, "English");
        assert!(s.canonical && s.byte_exact && s.readers_agree);
        assert_eq!(s.decode.with_text, 2);
        assert_eq!(s.decode.decoded, 2);
        assert!(!s.render().contains("secret"));

        std::fs::write(&path, b"nope").unwrap();
        assert!(scan_talk_table(&path).error.is_some());
        assert!(
            scan_talk_table(&dir.path().join("missing.tlk"))
                .error
                .is_some()
        );
    }
}
