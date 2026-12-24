// SPDX-License-Identifier: GPL-3.0-or-later

//! `saves scan` and the work `saves index` shares with it: find save
//! folders, open them with `cotoroid-save`, hash, classify, deduplicate by
//! content hash and record failures.
//!
//! Everything here is read-only with respect to the saves. The only writes
//! are the quarantine **records** (`<quarantine>/<save-id>/reason.txt`); a
//! failing save is never copied or moved. Output is counts, tags and codes,
//! never file content.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use anyhow::Context;
use cotoroid_formats::gff::Gff;
use cotoroid_resources::{
    ContentProfile, LayerStackBuilder, ProfileId, ResolvedConfig, ResourceManager, StackOptions,
    find_entry_ci, list_dir,
};
use cotoroid_save::classify::{
    Classification, ContentCatalogue, Presence, SaveClass, classify, invalid_reason,
};
use cotoroid_save::digest::{FolderDigest, digest_folder};
use cotoroid_save::discover::discover_saves;
use cotoroid_save::{ErfArchive, FileKind, OriginalSave, SaveError};
use rayon::prelude::*;

use crate::saves_index::{IndexEntry, build_entry, display_path, id_of};

/// A catalogue that can be shared between threads.
pub type SyncCatalogue = dyn ContentCatalogue + Send + Sync;

/// A catalogue that knows nothing (everything is `Unknown`).
#[derive(Debug, Clone, Copy, Default)]
pub struct BlindCatalogue;

impl ContentCatalogue for BlindCatalogue {
    fn has_module(&self, _name: &str) -> Presence {
        Presence::Unknown
    }

    fn has_resource(&self, _key: &cotoroid_resources::ResourceKey) -> Presence {
        Presence::Unknown
    }
}

/// The two profile catalogues and notes on how they were built.
pub struct Catalogues {
    /// The vanilla profile.
    pub vanilla: Box<SyncCatalogue>,
    /// The K1CP profile.
    pub k1cp: Box<SyncCatalogue>,
    /// What could not be built (fixed text).
    pub notes: Vec<String>,
}

impl std::fmt::Debug for Catalogues {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Catalogues")
            .field("notes", &self.notes)
            .finish_non_exhaustive()
    }
}

/// Open the resource manager of one profile: Override, streams, global lips,
/// `patch.erf`, the texture packs, `rims/` and every BIF of `chitin.key`
/// (`ResourceManager::open_profile`). No module is loaded; classification
/// only asks for module names, existence and 2DA/texture lookups.
///
/// If the archives cannot be opened (no `chitin.key`, a malformed container)
/// the manager is built from the directory layers and the module list only;
/// the second value says so, and resource lookups then answer `Unknown`.
///
/// # Errors
///
/// Resolver errors while scanning the install directories.
pub fn build_profile_catalogue(
    profile: &ContentProfile,
) -> anyhow::Result<(ResourceManager, Option<String>)> {
    match ResourceManager::open_profile(profile, StackOptions::default()) {
        Ok((manager, _report)) => Ok((manager, None)),
        Err(e) => {
            let (builder, _) =
                LayerStackBuilder::from_profile(profile, StackOptions::default(), None)
                    .with_context(|| format!("cannot index the {} install", profile.id))?;
            let manager = builder
                .build()
                .with_context(|| format!("cannot build the {} resource manager", profile.id))?;
            Ok((
                manager,
                Some(format!(
                    "{}: archives not opened ({e}); only modules and loose files answer",
                    profile.id
                )),
            ))
        }
    }
}

/// Build both catalogues from the configuration. An install that is missing
/// or fails to index gets a [`BlindCatalogue`] and a note.
#[must_use]
pub fn build_catalogues(cfg: &ResolvedConfig) -> Catalogues {
    let mut notes = Vec::new();
    let mut make = |id: ProfileId| -> Box<SyncCatalogue> {
        let profile = cfg.profile(id);
        if !profile.install_root.is_dir() {
            notes.push(format!("{id}: install root not found; catalogue is blind"));
            return Box::new(BlindCatalogue);
        }
        match build_profile_catalogue(&profile) {
            Ok((m, note)) => {
                notes.extend(note);
                Box::new(m)
            }
            Err(e) => {
                notes.push(format!("{id}: {e:#}; catalogue is blind"));
                Box::new(BlindCatalogue)
            }
        }
    };
    let vanilla = make(ProfileId::K1Vanilla);
    let k1cp = make(ProfileId::K1Patched);
    Catalogues {
        vanilla,
        k1cp,
        notes,
    }
}

/// The default scan roots: the saves root of the lab, and the `saves/`
/// directory of each install and of the vanilla source snapshot, when they
/// exist.
#[must_use]
pub fn default_roots(cfg: &ResolvedConfig) -> Vec<PathBuf> {
    let mut roots = vec![cfg.saves_root.clone()];
    for install in [
        &cfg.vanilla_reference,
        &cfg.k1cp_reference,
        &cfg.vanilla_source,
    ] {
        if let Ok(entries) = list_dir(install)
            && let Some(e) = find_entry_ci(&entries, "saves", true)
        {
            roots.push(install.join(&e.name));
        }
    }
    let mut seen = BTreeSet::new();
    roots.retain(|r| r.is_dir() && seen.insert(r.clone()));
    roots
}

/// Options of a scan.
#[derive(Debug, Clone, Default)]
pub struct ScanOptions {
    /// Check the container and GFF round trips (reads every byte of every
    /// `SAVEGAME.sav`).
    pub roundtrip: bool,
    /// Where to write `<id>/reason.txt` records; `None` writes nothing.
    pub quarantine_dir: Option<PathBuf>,
}

/// Round-trip results of one save.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RoundTrip {
    /// `SAVEGAME.sav` rewritten byte-identically (`None`: not loaded).
    pub sav_identical: Option<bool>,
    /// Nested module archives opened.
    pub nested_total: usize,
    /// Of those, rewritten byte-identically.
    pub nested_identical: usize,
    /// Per GFF file: `(model equal after read-write-read, bytes identical)`.
    pub gff: BTreeMap<String, (bool, bool)>,
}

/// One processed folder.
#[derive(Debug, Clone)]
pub struct FolderResult {
    /// The index entry.
    pub entry: IndexEntry,
    /// Round-trip results when requested.
    pub roundtrip: Option<RoundTrip>,
    /// Failures: `(file tag or "folder", code, message)`.
    pub failures: Vec<(String, String, String)>,
    /// The classification.
    pub class: SaveClass,
}

fn roundtrip_of(save: &OriginalSave) -> RoundTrip {
    let mut rt = RoundTrip::default();
    if let Some(sg) = save.savegame.loaded() {
        if let (Ok(archive), Ok(on_disk)) = (sg.read_archive(), std::fs::read(sg.path())) {
            rt.sav_identical = Some(archive.to_bytes().is_ok_and(|w| w == on_disk));
            for (i, _) in sg.module_entries() {
                let Ok(bytes) = sg.read_entry(i) else {
                    continue;
                };
                rt.nested_total += 1;
                if ErfArchive::from_bytes(&bytes, 2)
                    .and_then(|a| a.to_bytes())
                    .is_ok_and(|w| w == bytes)
                {
                    rt.nested_identical += 1;
                }
            }
        } else {
            rt.sav_identical = Some(false);
        }
    }
    for f in &save.files {
        if !matches!(
            f.kind,
            FileKind::SaveNfo | FileKind::GlobalVars | FileKind::PartyTable | FileKind::Pifo
        ) || save.error_of(f.kind).is_some()
        {
            continue;
        }
        let Ok(bytes) = std::fs::read(save.path.join(&f.name)) else {
            continue;
        };
        let Ok(a) = Gff::parse(&bytes) else { continue };
        let Ok(w) = a.to_bytes() else {
            rt.gff.insert(f.kind.tag().to_owned(), (false, false));
            continue;
        };
        let equal = Gff::parse(&w).is_ok_and(|b| b == a);
        rt.gff.insert(f.kind.tag().to_owned(), (equal, w == bytes));
    }
    rt
}

fn open_failure_class(e: &SaveError) -> Classification {
    Classification {
        class: SaveClass::Invalid,
        inferred: true,
        invalid_reason: Some(format!("unreadable: folder: {}", e.code())),
        vanilla: cotoroid_save::classify::ProfileVerdict::default(),
        k1cp: cotoroid_save::classify::ProfileVerdict::default(),
    }
}

/// Process one save folder.
#[must_use]
pub fn process_folder(
    lab_root: &Path,
    dir: &Path,
    cats: (&SyncCatalogue, &SyncCatalogue),
    options: &ScanOptions,
) -> FolderResult {
    let mut failures = Vec::new();
    let (entry, class, roundtrip) = match OriginalSave::open(dir) {
        Ok(save) => {
            for (k, e) in save.failures() {
                failures.push((k.tag().to_owned(), e.code().to_owned(), e.to_string()));
            }
            if let Some(reason) = invalid_reason(&save)
                && reason.starts_with("incomplete")
            {
                failures.push(("folder".into(), "incomplete".into(), reason));
            }
            let digest: Option<FolderDigest> = match digest_folder(&save) {
                Ok(d) => Some(d),
                Err(e) => {
                    failures.push(("folder".into(), e.code().to_owned(), e.to_string()));
                    None
                }
            };
            let class = classify(&save, cats.0, cats.1);
            let entry = build_entry(lab_root, &save, digest.as_ref(), &class);
            let rt = options.roundtrip.then(|| roundtrip_of(&save));
            (entry, class, rt)
        }
        Err(e) => {
            failures.push(("folder".into(), e.code().to_owned(), e.to_string()));
            // Not openable at all: a minimal entry so the failure is indexed.
            let class = open_failure_class(&e);
            let mut shell = OriginalSave {
                path: dir.to_path_buf(),
                folder_name: dir
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                slot: None,
                completeness: cotoroid_save::Completeness::Partial {
                    missing: FileKind::REQUIRED.to_vec(),
                },
                info: cotoroid_save::Part::Absent,
                globals: cotoroid_save::Part::Absent,
                party: cotoroid_save::Part::Absent,
                savegame: cotoroid_save::Part::Absent,
                screen: cotoroid_save::Part::Absent,
                pifo: cotoroid_save::Part::Absent,
                files: Vec::new(),
                total_bytes: 0,
                extra_files: Vec::new(),
                other_entries: Vec::new(),
            };
            shell.slot = cotoroid_save::SlotName::parse(&shell.folder_name);
            let entry = build_entry(lab_root, &shell, None, &class);
            (entry, class, None)
        }
    };
    FolderResult {
        class: class.class,
        entry,
        roundtrip,
        failures,
    }
}

/// Aggregate numbers of a scan (counts only).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScanStats {
    /// Folders reached from the roots (before deduplication).
    pub folders_found: usize,
    /// Unique saves by content hash.
    pub unique: usize,
    /// Folders skipped as duplicates of an earlier one.
    pub duplicates: usize,
    /// Per file tag: `[ok, absent, failed]` over unique saves.
    pub files: BTreeMap<String, [usize; 3]>,
    /// Unique saves per class name.
    pub classes: BTreeMap<String, usize>,
    /// Unique saves per completeness.
    pub completeness: BTreeMap<String, usize>,
    /// Failure counts per `file tag: code`.
    pub failure_codes: BTreeMap<String, usize>,
    /// Distinct `LASTMODULE` values.
    pub distinct_modules: usize,
    /// Unique saves whose party table carries KotOR II's additions.
    pub kotor2_saves: usize,
    /// Round trip totals: `SAVEGAME.sav` identical / loaded.
    pub sav_roundtrip: Option<(usize, usize)>,
    /// Round trip totals: nested archives identical / total.
    pub nested_roundtrip: Option<(usize, usize)>,
    /// Round trip totals per GFF tag: `(files, model equal, bytes identical)`.
    pub gff_roundtrip: BTreeMap<String, (usize, usize, usize)>,
    /// Check names that answered at least one reference, per profile.
    pub evidence: BTreeMap<String, BTreeSet<String>>,
}

/// The outcome of a scan.
#[derive(Debug, Clone, Default)]
pub struct ScanReport {
    /// Unique entries in processing order (not yet sorted).
    pub entries: Vec<IndexEntry>,
    /// Failures per entry id: `(file tag, code, message)`.
    pub failures: BTreeMap<String, Vec<(String, String, String)>>,
    /// Counts.
    pub stats: ScanStats,
    /// Per root: `(shown path, folders found)`.
    pub roots: Vec<(String, usize)>,
    /// Notes from discovery and catalogue building.
    pub notes: Vec<String>,
}

/// Find, open, classify and deduplicate the saves below `roots`.
#[must_use]
pub fn scan(
    lab_root: &Path,
    roots: &[PathBuf],
    cats: (&SyncCatalogue, &SyncCatalogue),
    options: &ScanOptions,
) -> ScanReport {
    let mut report = ScanReport::default();
    let mut folders: Vec<PathBuf> = Vec::new();
    let mut seen = BTreeSet::new();
    for root in roots {
        let shown = display_path(lab_root, root);
        match discover_saves(root) {
            Ok(d) => {
                report.roots.push((shown.clone(), d.saves.len()));
                for n in d.notes {
                    report.notes.push(format!("{shown}: {n}"));
                }
                for s in d.saves {
                    if seen.insert(s.clone()) {
                        folders.push(s);
                    }
                }
            }
            Err(e) => {
                report.roots.push((shown.clone(), 0));
                report.notes.push(format!("{shown}: {e}"));
            }
        }
    }
    report.stats.folders_found = folders.len();

    let results: Vec<FolderResult> = folders
        .par_iter()
        .map(|dir| process_folder(lab_root, dir, cats, options))
        .collect();

    let mut by_hash: BTreeMap<String, usize> = BTreeMap::new();
    let mut roundtrips: Vec<Option<RoundTrip>> = Vec::new();
    for r in results {
        match by_hash.get(&r.entry.content_hash) {
            Some(&i) => {
                if let Some(e) = report.entries.get_mut(i) {
                    e.also_at.push(r.entry.path.clone());
                }
                report.stats.duplicates += 1;
            }
            None => {
                by_hash.insert(r.entry.content_hash.clone(), report.entries.len());
                if !r.failures.is_empty() {
                    report.failures.insert(r.entry.id.clone(), r.failures);
                }
                roundtrips.push(r.roundtrip);
                report.entries.push(r.entry);
            }
        }
    }
    report.stats.unique = report.entries.len();
    fill_stats(&mut report, &roundtrips);
    report
}

fn fill_stats(report: &mut ScanReport, roundtrips: &[Option<RoundTrip>]) {
    let stats = &mut report.stats;
    let mut modules = BTreeSet::new();
    for e in &report.entries {
        for (tag, f) in &e.files {
            let slot = stats.files.entry(tag.clone()).or_default();
            match f.status.as_str() {
                "ok" => slot[0] += 1,
                "absent" => slot[1] += 1,
                _ => slot[2] += 1,
            }
        }
        *stats
            .classes
            .entry(e.classification.class.clone())
            .or_default() += 1;
        *stats
            .completeness
            .entry(e.completeness.clone())
            .or_default() += 1;
        if let Some(m) = &e.module {
            modules.insert(m.clone());
        }
        if e.party.as_ref().is_some_and(|p| p.kotor2.is_some()) {
            stats.kotor2_saves += 1;
        }
        for (profile, v) in [
            ("k1-vanilla", &e.classification.vanilla),
            ("k1-patched", &e.classification.k1cp),
        ] {
            if let Some(v) = v {
                for (check, c) in &v.checks {
                    if c.checked > 0 {
                        stats
                            .evidence
                            .entry(profile.to_owned())
                            .or_default()
                            .insert(check.clone());
                    }
                }
            }
        }
    }
    stats.distinct_modules = modules.len();
    for fs in report.failures.values() {
        for (tag, code, _) in fs {
            *stats
                .failure_codes
                .entry(format!("{tag}: {code}"))
                .or_default() += 1;
        }
    }
    if roundtrips.iter().any(Option::is_some) {
        let (mut sav_ok, mut sav_n, mut nest_ok, mut nest_n) = (0, 0, 0, 0);
        for rt in roundtrips.iter().flatten() {
            if let Some(ok) = rt.sav_identical {
                sav_n += 1;
                sav_ok += usize::from(ok);
            }
            nest_n += rt.nested_total;
            nest_ok += rt.nested_identical;
            for (tag, (eq, id)) in &rt.gff {
                let t = stats.gff_roundtrip.entry(tag.clone()).or_default();
                t.0 += 1;
                t.1 += usize::from(*eq);
                t.2 += usize::from(*id);
            }
        }
        stats.sav_roundtrip = Some((sav_ok, sav_n));
        stats.nested_roundtrip = Some((nest_ok, nest_n));
    }
}

/// Render the stats as text (counts and codes only).
#[must_use]
pub fn render_stats(report: &ScanReport) -> String {
    let s = &report.stats;
    let mut out = String::new();
    let _ = writeln!(out, "roots:");
    for (path, n) in &report.roots {
        let _ = writeln!(out, "  {path}: {n} folders");
    }
    let _ = writeln!(
        out,
        "folders: {} found, {} unique by content, {} duplicates",
        s.folders_found, s.unique, s.duplicates
    );
    let _ = writeln!(out, "files (ok / absent / failed):");
    for (tag, [ok, absent, failed]) in &s.files {
        let _ = writeln!(out, "  {tag}: {ok} / {absent} / {failed}");
    }
    let _ = writeln!(out, "completeness:");
    for (k, v) in &s.completeness {
        let _ = writeln!(out, "  {k}: {v}");
    }
    let _ = writeln!(out, "classes (inferred):");
    for (k, v) in &s.classes {
        let _ = writeln!(out, "  {k}: {v}");
    }
    for (profile, checks) in &s.evidence {
        let list: Vec<&str> = checks.iter().map(String::as_str).collect();
        let _ = writeln!(out, "  evidence against {profile}: {}", list.join(", "));
    }
    let _ = writeln!(out, "distinct modules (LASTMODULE): {}", s.distinct_modules);
    if s.kotor2_saves > 0 {
        let _ = writeln!(out, "KotOR II saves: {}", s.kotor2_saves);
    }
    if s.failure_codes.is_empty() {
        let _ = writeln!(out, "failures: none");
    } else {
        let _ = writeln!(out, "failures:");
        for (k, v) in &s.failure_codes {
            let _ = writeln!(out, "  {k}: {v}");
        }
    }
    if let Some((ok, n)) = s.sav_roundtrip {
        let _ = writeln!(out, "round trip:");
        let _ = writeln!(out, "  SAVEGAME.sav byte-identical: {ok} / {n}");
        if let Some((ok, n)) = s.nested_roundtrip {
            let _ = writeln!(out, "  nested module archives byte-identical: {ok} / {n}");
        }
        for (tag, (n, eq, id)) in &s.gff_roundtrip {
            let _ = writeln!(
                out,
                "  {tag} (GFF): model-equal {eq} / {n}, byte-identical {id} / {n}"
            );
        }
    }
    for n in &report.notes {
        let _ = writeln!(out, "note: {n}");
    }
    out
}

/// Write `<dir>/<id>/reason.txt` for every entry with failures or an
/// `invalid` class. Records only: nothing is copied or moved.
///
/// # Errors
///
/// I/O errors creating the record.
pub fn write_quarantine(dir: &Path, report: &ScanReport) -> anyhow::Result<usize> {
    let mut written = 0;
    for e in &report.entries {
        let failures = report.failures.get(&e.id);
        let invalid = e.classification.class == SaveClass::Invalid.as_str();
        if failures.is_none() && !invalid {
            continue;
        }
        if !e.id.bytes().all(|b| b.is_ascii_hexdigit())
            || e.id.len() != id_of(&e.content_hash).len()
        {
            continue;
        }
        let rec_dir = dir.join(&e.id);
        std::fs::create_dir_all(&rec_dir)
            .with_context(|| format!("cannot create {}", rec_dir.display()))?;
        let mut text = String::new();
        let _ = writeln!(text, "save-id: {}", e.id);
        let _ = writeln!(text, "path: {}", e.path);
        for p in &e.also_at {
            let _ = writeln!(text, "also-at: {p}");
        }
        let _ = writeln!(text, "content-hash: {}", e.content_hash);
        let _ = writeln!(text, "class: {} (inferred)", e.classification.class);
        if let Some(r) = &e.classification.reason {
            let _ = writeln!(text, "reason: {r}");
        }
        for (tag, code, msg) in failures.into_iter().flatten() {
            let _ = writeln!(text, "failure: {tag}: {code}: {msg}");
        }
        let _ = writeln!(
            text,
            "note: this is a record only; the save was not copied or moved"
        );
        let path = rec_dir.join("reason.txt");
        std::fs::write(&path, text).with_context(|| format!("cannot write {}", path.display()))?;
        written += 1;
    }
    Ok(written)
}
