// SPDX-License-Identifier: GPL-3.0-or-later

//! The oracle comparison: a resolved [`VirtualInstall`] against a real
//! installed game folder (read-only).
//!
//! The first acceptance test of the mod manager is that vanilla plus K1CP
//! resolved virtually equals the folder HoloPatcher produced. The scope is
//! `dialog.tlk`, everything under `override/`, the `.mod`/`.rim`/`.erf`
//! files of `modules/`, and everything under the voice-over folder
//! (`streamwaves/`, `streamvoice/` in KotOR II) and `lips/`.
//! Paths compare case-insensitively. Anything else in the install (the
//! `backup/` folder, `installlog.txt`, `chitin.key`, the BIFs...) is ignored.
//!
//! Content is compared by type, and only when the bytes differ:
//!
//! - GFF files (the known GFF extensions, and any file with a `V3.2`
//!   signature) as parsed field trees: file type, struct ids, labels, field
//!   types, values and list order. The first differing field path is
//!   reported.
//! - 2DA files as parsed tables: columns, row labels and cells.
//! - TLK files by entries: the language, the text bytes and the sound
//!   resref. The flag bits, the sound length and the variances are not
//!   compared: PyKotor rewrites every entry with all three flag bits set and
//!   the sound length zeroed (see `patcher/tlk_patch.rs`), which changes no
//!   text or sound.
//! - Capsules (`.mod`, `.rim`, `.erf`) by entry list (resref and type, in
//!   order per name) and then each entry by the rules above. Build dates and
//!   descriptions are not compared.
//! - Everything else byte for byte.
//!
//! Reports carry paths, offsets and lengths, not game text: a difference
//! never quotes more than a few characters of content.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use cotoroid_formats::erf::{ErfIndex, ErfKind};
use cotoroid_formats::gff::{Gff, Struct, Value};
use cotoroid_formats::resref::ResRef16;
use cotoroid_formats::rim::RimIndex;
use cotoroid_formats::tlk::Tlk;
use cotoroid_formats::twoda::TwoDa;
use serde::Serialize;

use crate::vfs::{CapsuleKind, VfsError, VirtualInstall, ext_of_type, extension};

/// The longest detail text of a difference, in characters.
const DETAIL_MAX: usize = 120;

/// Extensions compared as GFF trees (any other file with a GFF signature is
/// compared as one too).
const GFF_EXTENSIONS: &[&str] = &[
    "utc", "uti", "utp", "utd", "ute", "utm", "uts", "utt", "utw", "git", "are", "ifo", "dlg",
    "jrl", "fac", "gui", "pth", "bic", "gff", "gic", "itp", "ptm", "ptt",
];

/// Errors of the comparison itself (differences are results, not errors).
#[derive(Debug, thiserror::Error)]
pub enum DiffError {
    /// The install folder cannot be read.
    #[error("{context}: {source}")]
    Io {
        /// What was being done.
        context: String,
        /// The error.
        #[source]
        source: std::io::Error,
    },
    /// The virtual install failed.
    #[error(transparent)]
    Vfs(#[from] VfsError),
}

/// Options of [`diff_install`].
#[derive(Debug, Clone, Copy)]
pub struct DiffOptions {
    /// How many [`Difference`] records to keep. Counts are always complete.
    pub keep: usize,
}

impl Default for DiffOptions {
    fn default() -> Self {
        Self { keep: 50 }
    }
}

/// Counts per outcome.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Counts {
    /// Byte-identical.
    pub identical: u64,
    /// Different bytes, equal by value.
    pub equal_by_value: u64,
    /// Different.
    pub different: u64,
    /// Only in the virtual install.
    pub only_in_virtual: u64,
    /// Only in the installed folder.
    pub only_in_install: u64,
}

impl Counts {
    /// True when nothing differs.
    #[must_use]
    pub fn clean(&self) -> bool {
        self.different == 0 && self.only_in_virtual == 0 && self.only_in_install == 0
    }
}

/// What kind of difference a record describes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DiffKind {
    /// Present only in the virtual install.
    OnlyInVirtual,
    /// Present only in the installed folder.
    OnlyInInstall,
    /// Both present, content differs.
    Content,
    /// Both capsules, their kinds differ.
    Capsule,
    /// A file could not be read.
    Unreadable,
}

/// One difference.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Difference {
    /// The game-folder path (lowercase); a capsule entry is
    /// `<capsule path>:<resref>.<ext>`.
    pub path: String,
    /// The kind.
    pub kind: DiffKind,
    /// The comparison that found it: `gff`, `2da`, `tlk`, `bytes`, `file`,
    /// `capsule`.
    pub format: String,
    /// The first difference: a field path, a cell, a StrRef or an offset.
    pub detail: String,
}

/// The result of [`diff_install`].
#[derive(Debug, Clone, Default, Serialize)]
pub struct DiffReport {
    /// Counts over files (a capsule is one file).
    pub files: Counts,
    /// Counts over entries of capsules that were opened (those whose bytes
    /// differ).
    pub capsule_entries: Counts,
    /// File counts per area: `dialog.tlk`, `override`, `modules`,
    /// `streamwaves`, `lips`.
    pub areas: BTreeMap<String, Counts>,
    /// How many differences were found, kept or not.
    pub differences_total: usize,
    /// The first differences, in path order.
    pub differences: Vec<Difference>,
}

impl DiffReport {
    /// True when the install matches the virtual install.
    #[must_use]
    pub fn is_clean(&self) -> bool {
        self.differences_total == 0 && self.files.clean() && self.capsule_entries.clean()
    }
}

/// How two contents compare.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Same bytes.
    Identical,
    /// Different bytes, same value.
    EqualByValue,
    /// Different; the format compared and the first difference.
    Different {
        /// `gff`, `2da`, `tlk` or `bytes`.
        format: &'static str,
        /// The first difference.
        detail: String,
    },
}

/// The area of a normalised path, `None` when out of scope.
#[must_use]
pub fn area_of(path: &str) -> Option<&'static str> {
    if path == "dialog.tlk" {
        return Some("dialog.tlk");
    }
    let (top, rest) = path.split_once('/')?;
    if rest.is_empty() {
        return None;
    }
    match top {
        "override" => Some("override"),
        "streamwaves" => Some("streamwaves"),
        "streamvoice" => Some("streamvoice"),
        "lips" => Some("lips"),
        "modules" => (!rest.contains('/') && matches!(extension(rest), "mod" | "rim" | "erf"))
            .then_some("modules"),
        _ => None,
    }
}

fn clip(mut s: String) -> String {
    if s.chars().count() > DETAIL_MAX {
        s = s.chars().take(DETAIL_MAX).collect::<String>() + "...";
    }
    s
}

fn clip_cell(s: &str) -> String {
    let t: String = s.chars().take(20).collect();
    if s.chars().count() > 20 {
        format!("{t}...")
    } else {
        t
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Class {
    Gff,
    TwoDa,
    Tlk,
    Raw,
}

fn classify(ext: &str, bytes: &[u8]) -> Class {
    let ext = ext.to_ascii_lowercase();
    if GFF_EXTENSIONS.contains(&ext.as_str()) {
        return Class::Gff;
    }
    match ext.as_str() {
        "2da" => return Class::TwoDa,
        "tlk" => return Class::Tlk,
        _ => {}
    }
    let gff_signature = bytes.len() >= 8
        && &bytes[4..8] == b"V3.2"
        && bytes[..4]
            .iter()
            .all(|b| b.is_ascii_uppercase() || *b == b' ');
    if gff_signature {
        Class::Gff
    } else {
        Class::Raw
    }
}

/// Compares two contents of the extension `ext`: bytes first, values only
/// when the bytes differ.
#[must_use]
pub fn compare_content(ext: &str, virt: &[u8], inst: &[u8]) -> Outcome {
    if virt == inst {
        return Outcome::Identical;
    }
    let class = if classify(ext, virt) == Class::Raw {
        classify(ext, inst)
    } else {
        classify(ext, virt)
    };
    let valued = match class {
        Class::Gff => Some(("gff", compare_gff(virt, inst))),
        Class::TwoDa => Some(("2da", compare_2da(virt, inst))),
        Class::Tlk => Some(("tlk", compare_tlk(virt, inst))),
        Class::Raw => None,
    };
    match valued {
        Some((_, Ok(None))) => Outcome::EqualByValue,
        Some((format, Ok(Some(detail)))) => Outcome::Different {
            format,
            detail: clip(detail),
        },
        Some((_, Err(()))) | None => Outcome::Different {
            format: "bytes",
            detail: byte_detail(virt, inst),
        },
    }
}

fn byte_detail(a: &[u8], b: &[u8]) -> String {
    match a.iter().zip(b).position(|(x, y)| x != y) {
        Some(i) => format!(
            "first byte difference at offset {i} (lengths {} vs {})",
            a.len(),
            b.len()
        ),
        None => format!("lengths differ ({} vs {})", a.len(), b.len()),
    }
}

// ------------------------------------------------------------------ GFF

fn compare_gff(virt: &[u8], inst: &[u8]) -> Result<Option<String>, ()> {
    match (Gff::parse(virt), Gff::parse(inst)) {
        (Ok(a), Ok(b)) => Ok(gff_first_diff(&a, &b)),
        (Err(e), Ok(_)) => Ok(Some(format!("the virtual file does not parse as GFF: {e}"))),
        (Ok(_), Err(e)) => Ok(Some(format!(
            "the installed file does not parse as GFF: {e}"
        ))),
        (Err(_), Err(_)) => Err(()),
    }
}

/// The first difference between two parsed GFF files, as a field path and a
/// short description; `None` when they are equal by value.
#[must_use]
pub fn gff_first_diff(a: &Gff, b: &Gff) -> Option<String> {
    if a.file_type != b.file_type {
        return Some(format!(
            "file type {:?} vs {:?}",
            a.file_type.to_text(),
            b.file_type.to_text()
        ));
    }
    struct_diff(&a.root, &b.root, "root")
}

fn struct_diff(a: &Struct, b: &Struct, path: &str) -> Option<String> {
    if a.id != b.id {
        return Some(format!("{path}: struct id {} vs {}", a.id, b.id));
    }
    for (i, (fa, fb)) in a.fields.iter().zip(&b.fields).enumerate() {
        if fa.label != fb.label {
            return Some(format!(
                "{path}: field #{i} label `{}` vs `{}`",
                clip_cell(&fa.label),
                clip_cell(&fb.label)
            ));
        }
        let here = format!("{path}.{}", fa.label);
        if let Some(d) = value_diff(&fa.value, &fb.value, &here) {
            return Some(d);
        }
    }
    (a.fields.len() != b.fields.len()).then(|| {
        format!(
            "{path}: field count {} vs {}",
            a.fields.len(),
            b.fields.len()
        )
    })
}

fn value_diff(a: &Value, b: &Value, path: &str) -> Option<String> {
    if a.field_type() != b.field_type() {
        return Some(format!(
            "{path}: type {} vs {}",
            a.field_type().name(),
            b.field_type().name()
        ));
    }
    match (a, b) {
        (Value::Struct(x), Value::Struct(y)) => struct_diff(x, y, path),
        (Value::List(x), Value::List(y)) => {
            for (i, (sx, sy)) in x.iter().zip(y).enumerate() {
                if let Some(d) = struct_diff(sx, sy, &format!("{path}[{i}]")) {
                    return Some(d);
                }
            }
            (x.len() != y.len()).then(|| format!("{path}: list length {} vs {}", x.len(), y.len()))
        }
        _ if a == b => None,
        (Value::ExoString(x), Value::ExoString(y)) => Some(format!(
            "{path}: string differs (length {} vs {})",
            x.len(),
            y.len()
        )),
        (Value::ResRef(x), Value::ResRef(y)) => Some(format!(
            "{path}: resref differs (length {} vs {})",
            x.as_str().len(),
            y.as_str().len()
        )),
        (Value::LocString(x), Value::LocString(y)) => Some(if x.strref == y.strref {
            format!(
                "{path}: substrings differ ({} vs {} entries)",
                x.substrings.len(),
                y.substrings.len()
            )
        } else {
            format!("{path}: strref {:?} vs {:?}", x.strref, y.strref)
        }),
        (Value::Void(x), Value::Void(y)) => Some(format!(
            "{path}: binary differs (lengths {} vs {})",
            x.len(),
            y.len()
        )),
        (Value::Float(x), Value::Float(y)) => Some(format!("{path}: {x:?} vs {y:?}")),
        (Value::Double(x), Value::Double(y)) => Some(format!("{path}: {x:?} vs {y:?}")),
        (Value::Orientation(x), Value::Orientation(y)) => Some(format!("{path}: {x:?} vs {y:?}")),
        (Value::Vector(x), Value::Vector(y)) => Some(format!("{path}: {x:?} vs {y:?}")),
        _ => match (a.as_integer(), b.as_integer()) {
            (Some(x), Some(y)) => Some(format!("{path}: {x} vs {y}")),
            _ => Some(format!("{path}: value differs")),
        },
    }
}

// ------------------------------------------------------------------ 2DA

fn compare_2da(virt: &[u8], inst: &[u8]) -> Result<Option<String>, ()> {
    match (TwoDa::parse(virt), TwoDa::parse(inst)) {
        (Ok(a), Ok(b)) => Ok(twoda_first_diff(&a, &b)),
        (Err(e), Ok(_)) => Ok(Some(format!("the virtual file does not parse as 2DA: {e}"))),
        (Ok(_), Err(e)) => Ok(Some(format!(
            "the installed file does not parse as 2DA: {e}"
        ))),
        (Err(_), Err(_)) => Err(()),
    }
}

/// The first difference between two parsed 2DA tables; `None` when equal.
#[must_use]
pub fn twoda_first_diff(a: &TwoDa, b: &TwoDa) -> Option<String> {
    if a.columns != b.columns {
        return Some(format!(
            "columns differ ({} vs {})",
            a.columns.len(),
            b.columns.len()
        ));
    }
    for (i, (ra, rb)) in a.rows.iter().zip(&b.rows).enumerate() {
        if ra.label != rb.label {
            return Some(format!(
                "row {i}: label `{}` vs `{}`",
                clip_cell(&ra.label),
                clip_cell(&rb.label)
            ));
        }
        if ra.cells.len() != rb.cells.len() {
            return Some(format!(
                "row {i}: cell count {} vs {}",
                ra.cells.len(),
                rb.cells.len()
            ));
        }
        for (c, (ca, cb)) in ra.cells.iter().zip(&rb.cells).enumerate() {
            if ca != cb {
                let show = |v: &Option<String>| v.as_deref().map_or("****".to_owned(), clip_cell);
                let col = a.columns.get(c).map_or("?", String::as_str);
                return Some(format!(
                    "row {i} column {col}: `{}` vs `{}`",
                    show(ca),
                    show(cb)
                ));
            }
        }
    }
    (a.rows.len() != b.rows.len())
        .then(|| format!("row count {} vs {}", a.rows.len(), b.rows.len()))
}

// ------------------------------------------------------------------ TLK

fn compare_tlk(virt: &[u8], inst: &[u8]) -> Result<Option<String>, ()> {
    match (Tlk::parse(virt), Tlk::parse(inst)) {
        (Ok(a), Ok(b)) => Ok(tlk_first_diff(&a, &b)),
        (Err(e), Ok(_)) => Ok(Some(format!("the virtual file does not parse as TLK: {e}"))),
        (Ok(_), Err(e)) => Ok(Some(format!(
            "the installed file does not parse as TLK: {e}"
        ))),
        (Err(_), Err(_)) => Err(()),
    }
}

fn sound_of(raw: &[u8; 16]) -> Vec<u8> {
    let end = raw.iter().position(|b| *b == 0).unwrap_or(raw.len());
    raw[..end].to_ascii_lowercase()
}

/// The first difference between two parsed talk tables; `None` when equal
/// by value (language, text bytes and sound resref of every StrRef).
#[must_use]
pub fn tlk_first_diff(a: &Tlk, b: &Tlk) -> Option<String> {
    if a.language != b.language {
        return Some(format!("language {} vs {}", a.language, b.language));
    }
    for (i, (ea, eb)) in a.entries.iter().zip(&b.entries).enumerate() {
        if ea.text != eb.text {
            return Some(format!(
                "StrRef {i}: text differs (length {} vs {})",
                ea.text.len(),
                eb.text.len()
            ));
        }
        if sound_of(&ea.sound_resref) != sound_of(&eb.sound_resref) {
            return Some(format!("StrRef {i}: sound resref differs"));
        }
    }
    (a.entries.len() != b.entries.len())
        .then(|| format!("entry count {} vs {}", a.entries.len(), b.entries.len()))
}

// ------------------------------------------------------------- capsules

struct InstEntries {
    kind: CapsuleKind,
    entries: Vec<(String, u16, Vec<u8>)>,
}

fn inst_capsule(bytes: &[u8]) -> Result<InstEntries, String> {
    let name = |r: &ResRef16| cotoroid_formats::text::decode(r.as_bytes()).to_lowercase();
    let slice = |offset: u32, size: u32| -> Result<Vec<u8>, String> {
        let start = offset as usize;
        let end = start.saturating_add(size as usize);
        bytes
            .get(start..end)
            .map(<[u8]>::to_vec)
            .ok_or_else(|| "an entry lies outside the file".to_owned())
    };
    let mut entries = Vec::new();
    if bytes.starts_with(b"RIM ") {
        let idx = RimIndex::parse(bytes).map_err(|e| e.to_string())?;
        for e in &idx.entries {
            entries.push((name(&e.resref), e.res_type, slice(e.offset, e.size)?));
        }
        Ok(InstEntries {
            kind: CapsuleKind::Rim,
            entries,
        })
    } else {
        let idx = ErfIndex::parse(bytes).map_err(|e| e.to_string())?;
        let kind = match idx.header.kind {
            ErfKind::Mod => CapsuleKind::Mod,
            ErfKind::Sav => CapsuleKind::Sav,
            ErfKind::Hak => CapsuleKind::Hak,
            _ => CapsuleKind::Erf,
        };
        for e in &idx.entries {
            entries.push((name(&e.resref), e.res_type, slice(e.offset, e.size)?));
        }
        Ok(InstEntries { kind, entries })
    }
}

// ------------------------------------------------------------ the diff

#[derive(Clone, Copy)]
enum Which {
    Identical,
    EqualByValue,
    Different,
    OnlyVirtual,
    OnlyInstall,
}

fn bump(counts: &mut Counts, which: Which) {
    match which {
        Which::Identical => counts.identical += 1,
        Which::EqualByValue => counts.equal_by_value += 1,
        Which::Different => counts.different += 1,
        Which::OnlyVirtual => counts.only_in_virtual += 1,
        Which::OnlyInstall => counts.only_in_install += 1,
    }
}

struct Collector {
    report: DiffReport,
    keep: usize,
}

impl Collector {
    fn record(&mut self, path: &str, kind: DiffKind, format: &str, detail: String) {
        self.report.differences_total += 1;
        if self.report.differences.len() < self.keep {
            self.report.differences.push(Difference {
                path: path.to_owned(),
                kind,
                format: format.to_owned(),
                detail: clip(detail),
            });
        }
    }
}

fn walk(dir: &Path, rel: &str, out: &mut BTreeMap<String, PathBuf>) -> Result<(), DiffError> {
    let io = |context: String| move |source| DiffError::Io { context, source };
    let rd = fs::read_dir(dir).map_err(io(format!("cannot list {}", dir.display())))?;
    for entry in rd {
        let entry = entry.map_err(io(format!("cannot list {}", dir.display())))?;
        let name = entry.file_name().to_string_lossy().to_lowercase();
        let key = format!("{rel}/{name}");
        let ty = entry
            .file_type()
            .map_err(io(format!("cannot stat {}", entry.path().display())))?;
        if ty.is_dir() {
            walk(&entry.path(), &key, out)?;
        } else if ty.is_file() {
            out.insert(key, entry.path());
        }
    }
    Ok(())
}

/// Lists the in-scope files of an installed folder, by lowercase path.
fn install_files(install: &Path) -> Result<BTreeMap<String, PathBuf>, DiffError> {
    let mut all = BTreeMap::new();
    let rd = fs::read_dir(install).map_err(|source| DiffError::Io {
        context: format!("cannot list {}", install.display()),
        source,
    })?;
    for entry in rd {
        let entry = entry.map_err(|source| DiffError::Io {
            context: format!("cannot list {}", install.display()),
            source,
        })?;
        let name = entry.file_name().to_string_lossy().to_lowercase();
        let Ok(ty) = entry.file_type() else { continue };
        if ty.is_file() && name == "dialog.tlk" {
            all.insert(name, entry.path());
        } else if ty.is_dir()
            && matches!(
                name.as_str(),
                "override" | "modules" | "streamwaves" | "streamvoice" | "lips"
            )
        {
            walk(&entry.path(), &name, &mut all)?;
        }
    }
    all.retain(|k, _| area_of(k).is_some());
    Ok(all)
}

/// Compares the virtual install with the installed game folder `install`
/// (never written to).
///
/// # Errors
///
/// An unreadable install folder. Unreadable single files are reported as
/// differences.
pub fn diff_install(
    vfs: &VirtualInstall,
    install: &Path,
    options: &DiffOptions,
) -> Result<DiffReport, DiffError> {
    let inst = install_files(install)?;
    let mut virt: BTreeSet<String> = BTreeSet::new();
    if vfs.exists("dialog.tlk") {
        virt.insert("dialog.tlk".to_owned());
    }
    for top in ["override", "modules", "streamwaves", "streamvoice", "lips"] {
        virt.extend(
            vfs.list_tree(top)
                .into_iter()
                .filter(|p| area_of(p).is_some()),
        );
    }
    let paths: BTreeSet<&String> = virt.iter().chain(inst.keys()).collect();
    let mut col = Collector {
        report: DiffReport::default(),
        keep: options.keep,
    };
    for path in paths {
        let area = area_of(path).unwrap_or("other");
        let which = match (virt.contains(path), inst.get(path)) {
            (true, Some(file)) => compare_file(vfs, path, file, &mut col),
            (true, None) => {
                col.record(
                    path,
                    DiffKind::OnlyInVirtual,
                    "file",
                    "not in the install".into(),
                );
                Which::OnlyVirtual
            }
            (false, Some(_)) => {
                col.record(
                    path,
                    DiffKind::OnlyInInstall,
                    "file",
                    "not in the virtual install".into(),
                );
                Which::OnlyInstall
            }
            (false, None) => continue,
        };
        bump(&mut col.report.files, which);
        bump(col.report.areas.entry(area.to_owned()).or_default(), which);
    }
    Ok(col.report)
}

fn compare_file(vfs: &VirtualInstall, path: &str, file: &Path, col: &mut Collector) -> Which {
    let inst_bytes = match fs::read(file) {
        Ok(b) => b,
        Err(e) => {
            col.record(
                path,
                DiffKind::Unreadable,
                "file",
                format!("installed file: {e}"),
            );
            return Which::Different;
        }
    };
    let is_capsule = area_of(path) == Some("modules");
    // An overlay capsule has no single content; compare it by entries.
    let overlay_capsule = is_capsule && matches!(vfs.content_of(path), Ok(None));
    if !overlay_capsule {
        let virt_bytes = match vfs.read(path) {
            Ok(Some(b)) => b,
            Ok(None) => {
                col.record(
                    path,
                    DiffKind::OnlyInInstall,
                    "file",
                    "not in the virtual install".into(),
                );
                return Which::OnlyInstall;
            }
            Err(e) => {
                col.record(
                    path,
                    DiffKind::Unreadable,
                    "file",
                    format!("virtual file: {e}"),
                );
                return Which::Different;
            }
        };
        if virt_bytes == inst_bytes {
            return Which::Identical;
        }
        if !is_capsule {
            return match compare_content(extension(path), &virt_bytes, &inst_bytes) {
                Outcome::Identical => Which::Identical,
                Outcome::EqualByValue => Which::EqualByValue,
                Outcome::Different { format, detail } => {
                    col.record(path, DiffKind::Content, format, detail);
                    Which::Different
                }
            };
        }
    }
    compare_capsule(vfs, path, &inst_bytes, col)
}

fn compare_capsule(
    vfs: &VirtualInstall,
    path: &str,
    inst_bytes: &[u8],
    col: &mut Collector,
) -> Which {
    let node = match vfs.capsule_entries(path) {
        Ok(Some(n)) => n,
        Ok(None) => {
            col.record(
                path,
                DiffKind::OnlyInInstall,
                "capsule",
                "not in the virtual install".into(),
            );
            return Which::OnlyInstall;
        }
        Err(e) => {
            col.record(
                path,
                DiffKind::Unreadable,
                "capsule",
                format!("virtual capsule: {e}"),
            );
            return Which::Different;
        }
    };
    let inst = match inst_capsule(inst_bytes) {
        Ok(i) => i,
        Err(e) => {
            col.record(
                path,
                DiffKind::Unreadable,
                "capsule",
                format!("installed capsule: {e}"),
            );
            return Which::Different;
        }
    };
    let mut clean = true;
    if node.kind != inst.kind {
        clean = false;
        col.record(
            path,
            DiffKind::Capsule,
            "capsule",
            format!("kind {:?} vs {:?}", node.kind, inst.kind),
        );
    }
    type Key = (String, u16);
    let mut virt: BTreeMap<Key, Vec<usize>> = BTreeMap::new();
    for (i, e) in node.entries.iter().enumerate() {
        virt.entry((e.resref.clone(), e.res_type))
            .or_default()
            .push(i);
    }
    let mut instm: BTreeMap<Key, Vec<usize>> = BTreeMap::new();
    for (i, (r, t, _)) in inst.entries.iter().enumerate() {
        instm.entry((r.clone(), *t)).or_default().push(i);
    }
    let keys: BTreeSet<&Key> = virt.keys().chain(instm.keys()).collect();
    let empty = Vec::new();
    for key in keys {
        let ext = ext_of_type(key.1);
        let epath = format!("{path}:{}.{ext}", key.0);
        let v = virt.get(key).unwrap_or(&empty);
        let n = instm.get(key).unwrap_or(&empty);
        for pair in 0..v.len().max(n.len()) {
            let which = match (v.get(pair), n.get(pair)) {
                (Some(&vi), Some(&ni)) => match vfs.read_content(&node.entries[vi].content) {
                    Ok(vbytes) => match compare_content(&ext, &vbytes, &inst.entries[ni].2) {
                        Outcome::Identical => Which::Identical,
                        Outcome::EqualByValue => Which::EqualByValue,
                        Outcome::Different { format, detail } => {
                            col.record(&epath, DiffKind::Content, format, detail);
                            Which::Different
                        }
                    },
                    Err(e) => {
                        col.record(
                            &epath,
                            DiffKind::Unreadable,
                            "capsule",
                            format!("virtual entry: {e}"),
                        );
                        Which::Different
                    }
                },
                (Some(_), None) => {
                    col.record(
                        &epath,
                        DiffKind::OnlyInVirtual,
                        "capsule",
                        "entry not in the installed capsule".into(),
                    );
                    Which::OnlyVirtual
                }
                (None, Some(_)) => {
                    col.record(
                        &epath,
                        DiffKind::OnlyInInstall,
                        "capsule",
                        "entry not in the virtual capsule".into(),
                    );
                    Which::OnlyInstall
                }
                (None, None) => continue,
            };
            if !matches!(which, Which::Identical | Which::EqualByValue) {
                clean = false;
            }
            bump(&mut col.report.capsule_entries, which);
        }
    }
    if clean {
        Which::EqualByValue
    } else {
        Which::Different
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_formats::erf::Erf;
    use cotoroid_formats::gff::{Field, FileType};
    use cotoroid_formats::rim::Rim;
    use cotoroid_formats::tlk::TlkRecord;

    use crate::vfs::res_type_of;

    fn gff(tag: &str, build: impl FnOnce(&mut Gff)) -> Vec<u8> {
        let mut g = Gff::new(FileType::from_tag(tag).unwrap());
        build(&mut g);
        g.to_bytes().unwrap()
    }

    fn item_gff(second_tag: &str) -> Vec<u8> {
        gff("UTI ", |g| {
            g.root.push("Tag", Value::ExoString("it".into()));
            let mut list = Vec::new();
            for tag in ["one", second_tag] {
                let mut s = Struct::new(0);
                s.fields
                    .push(Field::new("Name", Value::ExoString(tag.into())));
                list.push(s);
            }
            g.root.push("Props", Value::List(list));
        })
    }

    fn rim(items: &[(&str, &str, &[u8])]) -> Vec<u8> {
        let mut r = Rim::default();
        for (n, ext, d) in items {
            r.push(
                ResRef16::new(n).unwrap(),
                res_type_of(ext).unwrap(),
                d.to_vec(),
            );
        }
        r.to_bytes().unwrap()
    }

    fn erf(items: &[(&str, &str, &[u8])]) -> Vec<u8> {
        let mut e = Erf::new(ErfKind::Mod);
        for (n, ext, d) in items {
            e.push(
                ResRef16::new(n).unwrap(),
                res_type_of(ext).unwrap(),
                d.to_vec(),
            );
        }
        e.to_bytes().unwrap()
    }

    fn tlk(texts: &[&str], flags: u32) -> Vec<u8> {
        let mut t = Tlk::new(0);
        for s in texts {
            let mut r = TlkRecord::with_text(s).unwrap();
            r.flags = flags;
            t.push(r);
        }
        t.to_bytes().unwrap()
    }

    const TWODA_TEXT: &str = "2DA V2.0\n\nA B\n0 x y\n1 p q\n";

    fn twoda_binary(cell: &str) -> Vec<u8> {
        let mut t = TwoDa::new(vec!["A".into(), "B".into()]);
        t.push_row(vec![Some("x".into()), Some("y".into())]);
        t.push_row(vec![Some("p".into()), Some(cell.into())]);
        t.to_binary().unwrap()
    }

    fn put(root: &Path, rel: &str, bytes: &[u8]) {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, bytes).unwrap();
    }

    fn find<'a>(r: &'a DiffReport, path: &str) -> &'a Difference {
        r.differences
            .iter()
            .find(|d| d.path == path)
            .unwrap_or_else(|| panic!("no difference for {path}: {:?}", r.differences))
    }

    #[test]
    fn gff_trailing_bytes_are_equal_by_value() {
        let a = item_gff("two");
        let mut b = a.clone();
        b.extend_from_slice(&[0; 8]);
        assert!(
            Gff::parse(&b).is_ok(),
            "the parser tolerates trailing bytes"
        );
        assert_eq!(compare_content("uti", &a, &b), Outcome::EqualByValue);
    }

    #[test]
    fn gff_difference_names_the_field_path() {
        let out = compare_content("uti", &item_gff("two"), &item_gff("tree"));
        let Outcome::Different { format, detail } = out else {
            panic!("{out:?}")
        };
        assert_eq!(format, "gff");
        assert!(detail.starts_with("root.Props[1].Name"), "{detail}");
    }

    #[test]
    fn unknown_extension_with_gff_signature_is_a_gff() {
        let out = compare_content("xyz", &item_gff("two"), &item_gff("tree"));
        assert!(matches!(out, Outcome::Different { format: "gff", .. }));
        let out = compare_content("xyz", b"aaaa", b"aabb");
        let Outcome::Different { format, detail } = out else {
            panic!()
        };
        assert_eq!(format, "bytes");
        assert!(detail.contains("offset 2"), "{detail}");
    }

    #[test]
    fn twoda_text_and_binary_are_equal_by_value() {
        let out = compare_content("2da", TWODA_TEXT.as_bytes(), &twoda_binary("q"));
        assert_eq!(out, Outcome::EqualByValue);
        let out = compare_content("2da", TWODA_TEXT.as_bytes(), &twoda_binary("z"));
        let Outcome::Different { format, detail } = out else {
            panic!()
        };
        assert_eq!(format, "2da");
        assert_eq!(detail, "row 1 column B: `q` vs `z`");
    }

    #[test]
    fn tlk_flags_are_not_compared_text_is() {
        let a = tlk(&["a", "bb"], 1);
        assert_eq!(
            compare_content("tlk", &a, &tlk(&["a", "bb"], 7)),
            Outcome::EqualByValue
        );
        let out = compare_content("tlk", &a, &tlk(&["a", "bbb"], 1));
        let Outcome::Different { format, detail } = out else {
            panic!()
        };
        assert_eq!(format, "tlk");
        assert!(detail.starts_with("StrRef 1:"), "{detail}");
    }

    #[test]
    fn scope() {
        assert_eq!(area_of("dialog.tlk"), Some("dialog.tlk"));
        assert_eq!(area_of("override/x/y.tga"), Some("override"));
        assert_eq!(area_of("modules/a.rim"), Some("modules"));
        assert_eq!(area_of("modules/a.sav"), None);
        assert_eq!(area_of("backup/override/a.tga"), None);
        assert_eq!(area_of("installlog.txt"), None);
        assert_eq!(area_of("lips/a.lip"), Some("lips"));
    }

    #[test]
    fn install_against_virtual_install() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("base");
        let inst = dir.path().join("inst");
        let both = |rel: &str, bytes: &[u8]| {
            put(&base, rel, bytes);
            put(&inst, rel, bytes);
        };

        both("Override/same.txt", b"same");
        // Same value, different bytes (and a different case of the path).
        put(&base, "override/c.2da", &twoda_binary("q"));
        put(&inst, "Override/C.2DA", TWODA_TEXT.as_bytes());
        // A 2DA cell and a GFF field differ.
        put(&base, "override/d.2da", &twoda_binary("q"));
        put(&inst, "override/d.2da", &twoda_binary("z"));
        put(&base, "override/b.uti", &item_gff("two"));
        put(&inst, "override/b.uti", &item_gff("tree"));
        // Talk table: entry 1 differs.
        put(&base, "dialog.tlk", &tlk(&["a", "bb"], 1));
        put(&inst, "dialog.tlk", &tlk(&["a", "bc"], 7));
        // Capsules: one entry missing, one changed; equal capsule; one-sided.
        let cap = [("a", "utc", &b"utc-a"[..]), ("b", "txi", b"txi-b")];
        put(&base, "modules/m.rim", &rim(&cap));
        put(
            &inst,
            "modules/m.rim",
            &rim(&[("a", "utc", b"utc-A"), ("c", "txi", b"txi-c")]),
        );
        both("modules/same.mod", &erf(&cap));
        put(&base, "modules/only_v.mod", &erf(&cap));
        put(&inst, "modules/only_i.mod", &erf(&cap));
        // Only on one side.
        put(&inst, "override/sub/deep.tga", b"x");
        put(&base, "streamwaves/v.wav", b"w");
        // Out of scope: never compared.
        put(&inst, "backup/2026/override/x.tga", b"b");
        put(&inst, "installlog.txt", b"log");
        put(&base, "chitin.key", b"k1");
        put(&inst, "chitin.key", b"k2");

        let vfs = VirtualInstall::open(&base, &dir.path().join("cache")).unwrap();
        let r = diff_install(&vfs, &inst, &DiffOptions { keep: 100 }).unwrap();

        assert_eq!(
            r.files,
            Counts {
                identical: 2,
                equal_by_value: 1,
                different: 4,
                only_in_virtual: 2,
                only_in_install: 2,
            },
            "{r:#?}"
        );
        assert!(!r.is_clean());
        assert_eq!(r.areas["override"].equal_by_value, 1);
        assert_eq!(r.areas["modules"].identical, 1);

        assert_eq!(
            find(&r, "override/d.2da").detail,
            "row 1 column B: `q` vs `z`"
        );
        assert!(
            find(&r, "override/b.uti")
                .detail
                .starts_with("root.Props[1].Name")
        );
        assert!(find(&r, "dialog.tlk").detail.starts_with("StrRef 1:"));
        assert_eq!(
            find(&r, "modules/m.rim:b.txi").kind,
            DiffKind::OnlyInVirtual
        );
        assert_eq!(
            find(&r, "modules/m.rim:c.txi").kind,
            DiffKind::OnlyInInstall
        );
        assert_eq!(find(&r, "modules/m.rim:a.utc").format, "bytes");
        assert_eq!(find(&r, "modules/only_v.mod").kind, DiffKind::OnlyInVirtual);
        assert_eq!(find(&r, "modules/only_i.mod").kind, DiffKind::OnlyInInstall);
        assert_eq!(
            find(&r, "override/sub/deep.tga").kind,
            DiffKind::OnlyInInstall
        );
        assert_eq!(find(&r, "streamwaves/v.wav").kind, DiffKind::OnlyInVirtual);
        assert!(r.differences.iter().all(|d| !d.path.contains("backup")
            && !d.path.contains("installlog")
            && !d.path.contains("chitin")));
        assert_eq!(
            r.capsule_entries,
            Counts {
                identical: 0,
                equal_by_value: 0,
                different: 1,
                only_in_virtual: 1,
                only_in_install: 1,
            }
        );
    }

    #[test]
    fn overlay_capsule_compares_by_entries() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("base");
        let inst = dir.path().join("inst");
        let cap = [("a", "utc", &b"one"[..])];
        put(&base, "modules/m.mod", &erf(&cap));
        put(
            &inst,
            "modules/m.mod",
            &erf(&[("a", "utc", b"one"), ("n", "txi", b"new")]),
        );
        let mut vfs = VirtualInstall::open(&base, &dir.path().join("cache")).unwrap();
        let c = vfs.put_blob(b"new".to_vec());
        vfs.capsule_write_content("modules/m.mod", "n", res_type_of("txi").unwrap(), c)
            .unwrap();
        let r = diff_install(&vfs, &inst, &DiffOptions::default()).unwrap();
        assert!(r.is_clean(), "{r:#?}");
        assert_eq!(r.files.equal_by_value, 1);
        assert_eq!(r.capsule_entries.identical, 2);
    }

    #[test]
    fn keep_limits_records_not_counts() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("base");
        let inst = dir.path().join("inst");
        fs::create_dir_all(&base).unwrap();
        for i in 0..5 {
            put(&inst, &format!("override/f{i}.tga"), b"x");
        }
        let vfs = VirtualInstall::open(&base, &dir.path().join("cache")).unwrap();
        let r = diff_install(&vfs, &inst, &DiffOptions { keep: 2 }).unwrap();
        assert_eq!(r.differences.len(), 2);
        assert_eq!(r.differences_total, 5);
        assert_eq!(r.files.only_in_install, 5);
    }
}
