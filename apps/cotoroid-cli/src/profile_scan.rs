// SPDX-License-Identifier: GPL-3.0-or-later

//! `formats scan --profile`: parse every archive reachable through a content
//! profile, then every 2DA, GFF-family, TLK, LYT, VIS and walkmesh resource
//! inside them. The talk tables in the install root (`dialog.tlk`) are scanned
//! too, and the profile's `surfacemat.2da` is resolved so that the walkmesh
//! checks know which faces are walkable.
//!
//! "Reachable" means every container the resource stack indexes (Override,
//! global lips, `patch.erf`, both texture packs, the stream directories,
//! `rims/*.rim`, every BIF named by `chitin.key`) plus, per selected module,
//! **every** capsule file that exists for it: `X.mod`, `X_s.rim`, `X.rim` and
//! `lips/X_loc.mod`. A `.rim` that a `.mod` shadows in the live stack is still
//! scanned, so that the run covers each byte-level resource of the install.
//! Shadowed resources are scanned too: the question here is "does it parse",
//! not "which one wins" (that is `resources trace`).
//!
//! Output is counts only. A failure line names the provider, the resource key
//! and the parser's error text, which is the minimum needed to categorise it.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use anyhow::Context;
use cotoroid_formats::twoda::TwoDa;
use cotoroid_resources::{
    ArchiveOpener, ContentProfile, FormatsArchiveOpener, ProviderId, ProviderKind, ResRef,
    ResourceKey, ResourceManager, ResourceType, SharedProvider, StackOptions, find_entry_ci,
    list_dir,
};
use rayon::prelude::*;

use crate::formats_extra::{DialogTlkSummary, SurfaceTable, scan_talk_table};
use crate::formats_scan::{Kind, TypeStats, parse_one_with};
use crate::install_files::{ModuleFiles, module_files};

/// Which module capsules to scan besides the global layers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModuleSelection {
    /// Global layers only.
    None,
    /// One module by (case-insensitive) name.
    One(String),
    /// Every module found in `modules/`.
    All,
}

/// Options of a profile scan.
#[derive(Debug, Clone)]
pub struct ScanOptions {
    /// Module capsules to include.
    pub modules: ModuleSelection,
    /// Stack options (texture quality and so on).
    pub stack: StackOptions,
}

/// One failed resource.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    /// Provider id.
    pub provider: String,
    /// `resref.ext`.
    pub resource: String,
    /// The parser's error text.
    pub error: String,
}

/// Per-layer totals.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct GroupStats {
    /// Containers in the group.
    pub containers: usize,
    /// All entries, of any type.
    pub entries: usize,
    /// 2DA and GFF-family entries (parsed).
    pub parsed: usize,
    /// Of those, the ones that parsed.
    pub ok: usize,
    /// Of those, the ones that failed.
    pub failed: usize,
}

/// The result of a profile scan.
#[derive(Debug, Default)]
pub struct ProfileScanReport {
    /// Containers opened successfully.
    pub archives_opened: usize,
    /// `(container, error)` for every container that did not open.
    pub archive_failures: Vec<(String, String)>,
    /// Counters by extension (`2da`, `utc`, ...).
    pub by_type: BTreeMap<String, TypeStats>,
    /// Totals by layer label.
    pub by_group: BTreeMap<String, GroupStats>,
    /// Every failure, in scan order.
    pub failures: Vec<Failure>,
    /// Entries of every type seen.
    pub entries_total: usize,
    /// Entries per raw type id, for all types.
    pub entries_by_type_id: BTreeMap<u16, usize>,
    /// Entries whose resref has a character outside `[a-z0-9_]` (rule N4:
    /// reported, never rejected).
    pub nonstandard_names: usize,
    /// Modules whose capsules were scanned.
    pub modules_scanned: usize,
    /// Indexing notes per diagnostic code, summed over all containers.
    pub diagnostics: BTreeMap<String, usize>,
    /// Structure statistics of the models and textures that parsed.
    pub assets: crate::asset_scan::AssetStats,
    /// Providers searched for a model's MDX when its own container has none
    /// (precedence order: the global stack, then the siblings of the module
    /// capsule being scanned).
    pairing: Vec<SharedProvider>,
    /// Files affected by each oddity of the TLK, LYT, VIS and walkmesh
    /// readers, keyed `ext:code` (walkmesh checks are `ext:check:name`).
    pub notes: BTreeMap<String, usize>,
    /// The talk tables in the install root (`dialog.tlk`, `dialogf.tlk`).
    pub dialog_tlks: Vec<DialogTlkSummary>,
    /// Rows of the profile's `surfacemat.2da`, used for the walkable-aware
    /// walkmesh checks, if it was found.
    pub surface_rows: Option<usize>,
    /// WAV durations in milliseconds per provider layer label, for the
    /// percentile table.
    pub wav_durations: BTreeMap<String, Vec<u64>>,
}

impl ProfileScanReport {
    /// True when every container opened, every parsed resource parsed, every
    /// model round-trips and the talk tables in the install root parse.
    #[must_use]
    pub fn is_clean(&self) -> bool {
        self.archive_failures.is_empty()
            && self.failures.is_empty()
            && self.by_type.values().all(|s| s.roundtrip_broken == 0)
            && self.dialog_tlks.iter().all(|d| d.error.is_none())
    }

    /// Failures grouped by category: the parser's message with digit runs
    /// replaced by `#`.
    #[must_use]
    pub fn failure_categories(&self) -> BTreeMap<String, usize> {
        let mut out = BTreeMap::new();
        for f in &self.failures {
            *out.entry(category(&f.error)).or_insert(0) += 1;
        }
        out
    }

    /// Text report (counts only).
    #[must_use]
    pub fn render(&self, profile: &ContentProfile) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "profile: {}", profile.id);
        let _ = writeln!(
            out,
            "containers opened: {}   failed to open: {}   modules scanned: {}",
            self.archives_opened,
            self.archive_failures.len(),
            self.modules_scanned
        );
        let _ = writeln!(
            out,
            "entries (all types): {}   distinct type ids: {}   names outside [a-z0-9_]: {}",
            self.entries_total,
            self.entries_by_type_id.len(),
            self.nonstandard_names
        );
        let _ = writeln!(out);
        let _ = writeln!(
            out,
            "{:<6} {:>7} {:>7} {:>7} {:>11} {:>16}",
            "type", "files", "ok", "fail", "byte_exact", "roundtrip_broken"
        );
        let mut total = TypeStats::default();
        for (ext, s) in &self.by_type {
            let _ = writeln!(
                out,
                "{:<6} {:>7} {:>7} {:>7} {:>11} {:>16}",
                ext, s.files, s.ok, s.failed, s.byte_exact, s.roundtrip_broken
            );
            total.files += s.files;
            total.ok += s.ok;
            total.failed += s.failed;
            total.byte_exact += s.byte_exact;
            total.roundtrip_broken += s.roundtrip_broken;
        }
        let _ = writeln!(
            out,
            "{:<6} {:>7} {:>7} {:>7} {:>11} {:>16}",
            "total", total.files, total.ok, total.failed, total.byte_exact, total.roundtrip_broken
        );
        let _ = writeln!(out);
        let _ = writeln!(
            out,
            "{:<18} {:>10} {:>9} {:>8} {:>7} {:>7}",
            "layer", "containers", "entries", "parsed", "ok", "fail"
        );
        for (label, g) in &self.by_group {
            let _ = writeln!(
                out,
                "{:<18} {:>10} {:>9} {:>8} {:>7} {:>7}",
                label, g.containers, g.entries, g.parsed, g.ok, g.failed
            );
        }
        out.push_str(&self.assets.render());
        out.push_str(&render_wav_durations(&self.wav_durations));
        if !self.dialog_tlks.is_empty() {
            let _ = writeln!(out);
            let _ = writeln!(out, "talk tables:");
            for d in &self.dialog_tlks {
                let _ = writeln!(out, "  {}", d.render());
            }
        }
        if let Some(rows) = self.surface_rows {
            let _ = writeln!(out);
            let _ = writeln!(
                out,
                "surfacemat.2da: {rows} rows (walkmesh checks are walkable-aware)"
            );
        }
        if !self.notes.is_empty() {
            let _ = writeln!(out);
            let _ = writeln!(out, "format notes (files affected):");
            for (code, n) in &self.notes {
                let _ = writeln!(out, "  {n:>6}  {code}");
            }
        }
        if !self.diagnostics.is_empty() {
            let _ = writeln!(out);
            let _ = writeln!(out, "indexing notes:");
            for (code, n) in &self.diagnostics {
                let _ = writeln!(out, "  {code}: {n}");
            }
        }
        if !self.archive_failures.is_empty() {
            let _ = writeln!(out);
            let _ = writeln!(out, "containers that failed to open:");
            for (name, err) in &self.archive_failures {
                let _ = writeln!(out, "  {name}: {err}");
            }
        }
        if !self.failures.is_empty() {
            let _ = writeln!(out);
            let _ = writeln!(out, "failure categories ({} total):", self.failures.len());
            for (cat, n) in self.failure_categories() {
                let _ = writeln!(out, "  {n:>6}  {cat}");
            }
            let _ = writeln!(out, "first failures (provider, resource):");
            for f in self.failures.iter().take(20) {
                let _ = writeln!(out, "  {} {}", f.provider, f.resource);
            }
        }
        out
    }

    /// One line per failure: provider, resource, error.
    #[must_use]
    pub fn render_failures(&self) -> String {
        let mut out = String::new();
        for f in &self.failures {
            let _ = writeln!(out, "{}\t{}\t{}", f.provider, f.resource, f.error);
        }
        out
    }
}

/// Percentile `p` (0 to 100) of an ascending list by the lower nearest rank:
/// index `(n - 1) * p / 100`. `None` for an empty list.
fn percentile(sorted: &[u64], p: usize) -> Option<u64> {
    let last = sorted.len().checked_sub(1)?;
    sorted.get(last * p / 100).copied()
}

/// The WAV duration table: per layer, count and min/p50/p90/p99/max in
/// milliseconds. Empty when no WAV had a duration.
fn render_wav_durations(durations: &BTreeMap<String, Vec<u64>>) -> String {
    if durations.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "{:<18} {:>7} {:>8} {:>8} {:>8} {:>8} {:>8}   (WAV duration, ms)",
        "layer", "n", "min", "p50", "p90", "p99", "max"
    );
    for (label, list) in durations {
        let mut sorted = list.clone();
        sorted.sort_unstable();
        let cell = |p| percentile(&sorted, p).map_or("-".to_owned(), |v| v.to_string());
        let _ = writeln!(
            out,
            "{:<18} {:>7} {:>8} {:>8} {:>8} {:>8} {:>8}",
            label,
            sorted.len(),
            cell(0),
            cell(50),
            cell(90),
            cell(99),
            cell(100)
        );
    }
    out
}

/// Replaces every run of ASCII digits with `#`.
fn category(error: &str) -> String {
    let mut out = String::with_capacity(error.len());
    let mut in_digits = false;
    for c in error.chars() {
        if c.is_ascii_digit() {
            if !in_digits {
                out.push('#');
            }
            in_digits = true;
        } else {
            in_digits = false;
            out.push(c);
        }
    }
    out
}

/// Result of parsing one resource.
struct Outcome {
    key: ResourceKey,
    kind: Kind,
    result: Result<(bool, bool, Vec<String>, Option<u64>), String>,
}

fn scan_container(
    report: &mut ProfileScanReport,
    provider: &SharedProvider,
    surface: Option<&SurfaceTable>,
) {
    let group_label = provider.kind().to_string();
    report.archives_opened += 1;
    let keys = match provider.keys() {
        Ok(k) => k,
        Err(e) => {
            report
                .archive_failures
                .push((provider.id().to_string(), e.to_string()));
            return;
        }
    };
    for d in provider.diagnostics() {
        *report
            .diagnostics
            .entry(format!("{:?}", d.code))
            .or_insert(0) += 1;
    }
    let group = report.by_group.entry(group_label).or_default();
    group.containers += 1;
    group.entries += keys.len();
    report.entries_total += keys.len();
    for k in &keys {
        *report.entries_by_type_id.entry(k.restype.id()).or_insert(0) += 1;
        if k.resref
            .as_bytes()
            .iter()
            .any(|b| !(b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'_'))
        {
            report.nonstandard_names += 1;
        }
    }

    let targets: Vec<(ResourceKey, Kind)> = keys
        .iter()
        .filter_map(|k| Kind::from_type_id(k.restype.id()).map(|kind| (*k, kind)))
        .collect();
    let outcomes: Vec<Outcome> = targets
        .par_iter()
        .map(|(key, kind)| {
            let result = match provider.read(key) {
                Ok(Some(bytes)) => {
                    let duration = (*kind == Kind::Wav)
                        .then(|| crate::formats_audio::wav_duration_ms(&bytes))
                        .flatten();
                    parse_one_with(*kind, &bytes, false, surface)
                        .map(|p| (p.byte_exact, p.roundtrip_ok, p.notes, duration))
                }
                Ok(None) => Err("listed by the provider but not readable".to_owned()),
                Err(e) => Err(format!("read error: {e}")),
            };
            Outcome {
                key: *key,
                kind: *kind,
                result,
            }
        })
        .collect();

    let label = provider.kind().to_string();
    for o in outcomes {
        let ext = o.key.restype.to_string();
        let stats = report.by_type.entry(ext.clone()).or_default();
        stats.files += 1;
        let group = report.by_group.entry(label.clone()).or_default();
        group.parsed += 1;
        match o.result {
            Ok((byte_exact, roundtrip_ok, notes, duration)) => {
                if let Some(ms) = duration {
                    report
                        .wav_durations
                        .entry(label.clone())
                        .or_default()
                        .push(ms);
                }
                for note in notes {
                    *report.notes.entry(format!("{ext}:{note}")).or_default() += 1;
                }
                stats.ok += 1;
                stats.byte_exact += usize::from(byte_exact);
                stats.roundtrip_broken += usize::from(!roundtrip_ok);
                group.ok += 1;
            }
            Err(error) => {
                stats.failed += 1;
                group.failed += 1;
                report.failures.push(Failure {
                    provider: provider.id().to_string(),
                    resource: format!("{}.{}", o.key.resref, ext),
                    error: format!("[{}] {error}", o.kind.label()),
                });
            }
        }
    }

    scan_assets_in(report, provider, &keys, &label);
}

/// Parses the models and textures of a container (see [`crate::asset_scan`]).
fn scan_assets_in(
    report: &mut ProfileScanReport,
    provider: &SharedProvider,
    keys: &[ResourceKey],
    label: &str,
) {
    for o in crate::asset_scan::scan_assets(provider, keys, &report.pairing) {
        let ext = o.key.restype.to_string();
        let stats = report.by_type.entry(ext.clone()).or_default();
        stats.files += 1;
        let group = report.by_group.entry(label.to_owned()).or_default();
        group.parsed += 1;
        match o.result {
            Ok(facts) => {
                stats.ok += 1;
                group.ok += 1;
                report.assets.absorb(&facts);
            }
            Err(error) => {
                stats.failed += 1;
                group.failed += 1;
                report.failures.push(Failure {
                    provider: provider.id().to_string(),
                    resource: format!("{}.{}", o.key.resref, ext),
                    error: format!("[{ext}] {error}"),
                });
            }
        }
    }
}

fn open_module_files(
    report: &mut ProfileScanReport,
    opener: &FormatsArchiveOpener,
    files: &ModuleFiles,
    surface: Option<&SurfaceTable>,
) {
    let name = &files.name;
    let mut opened: Vec<SharedProvider> = Vec::new();
    if let Some(p) = &files.mod_path {
        let id = ProviderId::new(format!("module:{name}.mod"));
        match opener.open_erf(id.clone(), ProviderKind::ModuleCapsule, p) {
            Ok(provider) => opened.push(provider),
            Err(e) => report
                .archive_failures
                .push((id.to_string(), e.to_string())),
        }
    }
    for (path, suffix) in [(&files.s_rim_path, "_s.rim"), (&files.rim_path, ".rim")] {
        if let Some(p) = path {
            let id = ProviderId::new(format!("module:{name}{suffix}"));
            match opener.open_rim(id.clone(), ProviderKind::ModuleCapsule, p) {
                Ok(provider) => opened.push(provider),
                Err(e) => report
                    .archive_failures
                    .push((id.to_string(), e.to_string())),
            }
        }
    }
    if let Some(p) = &files.loc_path {
        let id = ProviderId::new(format!("lips:{name}_loc.mod"));
        match opener.open_erf(id.clone(), ProviderKind::ModuleLips, p) {
            Ok(provider) => opened.push(provider),
            Err(e) => report
                .archive_failures
                .push((id.to_string(), e.to_string())),
        }
    }
    // A model's MDX may sit in a sibling capsule: let the asset scan find it.
    let global = report.pairing.len();
    report.pairing.extend(opened.iter().cloned());
    for provider in &opened {
        scan_container(report, provider, surface);
    }
    report.pairing.truncate(global);
}

/// The walkable flags of the profile's `surfacemat.2da`, resolved through the
/// stack (so a K1CP Override copy wins), or `None` if there is none.
fn load_surface_table(manager: &ResourceManager) -> Option<SurfaceTable> {
    let key = ResourceKey::new(ResRef::new("surfacemat").ok()?, ResourceType::TwoDa);
    let resolved = manager.resolve(&key).ok().flatten()?;
    let table = TwoDa::parse(&resolved.bytes).ok()?;
    Some(SurfaceTable::from_twoda(&table))
}

/// Scans `dialog.tlk` and `dialogf.tlk` in the install root (found
/// case-insensitively; a missing file is simply not listed).
fn scan_talk_tables(root: &std::path::Path) -> anyhow::Result<Vec<DialogTlkSummary>> {
    let entries = list_dir(root)?;
    let mut out = Vec::new();
    for name in ["dialog.tlk", "dialogf.tlk"] {
        if let Some(e) = find_entry_ci(&entries, name, false) {
            out.push(scan_talk_table(&root.join(&e.name)));
        }
    }
    Ok(out)
}

/// Scans a content profile.
///
/// # Errors
///
/// Failure to open the profile's stack at all (for example a missing
/// `chitin.key`, a missing BIF, or a corrupt global container), an unknown
/// module name, or an I/O error listing `modules/`. Parse failures of single
/// resources and failures to open a module capsule are reported in the
/// result.
pub fn scan_profile(
    profile: &ContentProfile,
    options: &ScanOptions,
) -> anyhow::Result<ProfileScanReport> {
    let (manager, build) = ResourceManager::open_profile(profile, options.stack)
        .with_context(|| format!("cannot open the {} profile", profile.id))?;
    let mut report = ProfileScanReport::default();
    for d in &build.diagnostics {
        *report
            .diagnostics
            .entry(format!("{:?}", d.code))
            .or_insert(0) += 1;
    }
    report.pairing = manager.providers().cloned().collect();
    let surface = load_surface_table(&manager);
    report.surface_rows = surface.as_ref().map(SurfaceTable::len);
    for provider in manager.providers() {
        scan_container(&mut report, provider, surface.as_ref());
    }
    report.dialog_tlks = scan_talk_tables(&profile.install_root)?;

    let wanted: Vec<ModuleFiles> = match &options.modules {
        ModuleSelection::None => Vec::new(),
        ModuleSelection::All => module_files(&profile.install_root)?.into_values().collect(),
        ModuleSelection::One(name) => {
            let lower = name.to_ascii_lowercase();
            let mut all = module_files(&profile.install_root)?;
            let one = all
                .remove(&lower)
                .with_context(|| format!("module `{name}` has no capsule files"))?;
            vec![one]
        }
    };
    let opener = FormatsArchiveOpener::new();
    for files in &wanted {
        open_module_files(&mut report, &opener, files, surface.as_ref());
        report.modules_scanned += 1;
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_formats::bif::{Bif, BifResource};
    use cotoroid_formats::erf::{Erf, ErfKind};
    use cotoroid_formats::gff::{FileType, Gff, Value};
    use cotoroid_formats::key::{KeyBifEntry, KeyEntry, KeyFile};
    use cotoroid_formats::resref::ResRef16;
    use cotoroid_formats::rim::Rim;
    use cotoroid_formats::twoda::TwoDa;
    use cotoroid_resources::ProfileId;

    fn good_gff() -> Vec<u8> {
        let mut g = Gff::new(FileType::from_tag("UTC ").unwrap());
        g.root.push("Tag", Value::Byte(1));
        g.to_bytes().unwrap()
    }

    fn good_2da() -> Vec<u8> {
        let mut t = TwoDa::new(vec!["A".into()]);
        t.push_row(vec![Some("x".into())]);
        t.to_binary().unwrap()
    }

    /// A tiny synthetic install: chitin with one good 2DA, one bad 2DA and a
    /// non-parsed wav; a good and a bad GFF in patch.erf; two modules.
    fn install() -> (tempfile::TempDir, ContentProfile) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("data")).unwrap();
        std::fs::create_dir_all(root.join("modules")).unwrap();
        let bif = Bif {
            resources: vec![
                BifResource {
                    res_type: 2017,
                    data: good_2da(),
                },
                BifResource {
                    res_type: 2017,
                    data: b"2DA V2.b\n".to_vec(),
                },
                BifResource {
                    res_type: 4,
                    data: b"RIFF".to_vec(),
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
                    resref: ResRef16::new("good").unwrap(),
                    res_type: 2017,
                    resource_id: KeyEntry::make_id(0, 0),
                },
                KeyEntry {
                    resref: ResRef16::new("bad").unwrap(),
                    res_type: 2017,
                    resource_id: KeyEntry::make_id(0, 1),
                },
                KeyEntry {
                    resref: ResRef16::new("snd").unwrap(),
                    res_type: 4,
                    resource_id: KeyEntry::make_id(0, 2),
                },
            ],
            ..KeyFile::default()
        };
        std::fs::write(root.join("chitin.key"), key.to_bytes().unwrap()).unwrap();
        let mut patch = Erf::new(ErfKind::Erf);
        patch.push(ResRef16::new("u1").unwrap(), 2027, good_gff());
        patch.push(
            ResRef16::new("u2").unwrap(),
            2027,
            b"GFF V3.2 junk".to_vec(),
        );
        std::fs::write(root.join("patch.erf"), patch.to_bytes().unwrap()).unwrap();
        let mut rim = Rim::default();
        rim.push(ResRef16::new("m").unwrap(), 2014, good_gff());
        std::fs::write(root.join("modules/m01.rim"), rim.to_bytes().unwrap()).unwrap();
        let mut md = Erf::new(ErfKind::Mod);
        md.push(ResRef16::new("m").unwrap(), 2014, good_gff());
        std::fs::write(root.join("modules/m01.mod"), md.to_bytes().unwrap()).unwrap();
        std::fs::write(root.join("modules/m02.rim"), b"RIM V1.0 broken").unwrap();
        let profile = ContentProfile {
            id: ProfileId::K1Patched,
            install_root: root.to_path_buf(),
            language: "en".into(),
            k1cp_version: None,
            k1cp_hotfix: None,
            mod_set: None,
        };
        (dir, profile)
    }

    fn options(modules: ModuleSelection) -> ScanOptions {
        ScanOptions {
            modules,
            stack: StackOptions::default(),
        }
    }

    #[test]
    fn global_scan_counts_per_type_and_categorises_failures() {
        let (_dir, profile) = install();
        let r = scan_profile(&profile, &options(ModuleSelection::None)).unwrap();
        assert_eq!(r.by_type["2da"].files, 2);
        assert_eq!(r.by_type["2da"].ok, 1);
        assert_eq!(r.by_type["2da"].failed, 1);
        assert_eq!(r.by_type["utc"].files, 2);
        assert_eq!(r.by_type["utc"].ok, 1);
        // The synthetic WAV is a bare "RIFF" tag: WAV headers
        // are parsed, so it is a third (header) failure.
        assert_eq!(r.failures.len(), 3);
        assert_eq!(r.entries_by_type_id[&4], 1);
        assert_eq!((r.by_type["wav"].files, r.by_type["wav"].failed), (1, 1));
        assert_eq!(r.entries_by_type_id[&4], 1, "wav counted but not parsed");
        assert_eq!(r.modules_scanned, 0);
        assert!(!r.is_clean());
        let cats = r.failure_categories();
        assert_eq!(cats.values().sum::<usize>(), 3);
        assert!(r.render(&profile).contains("failure categories (3 total)"));
    }

    #[test]
    fn module_capsules_all_scanned_including_the_rim_shadowed_by_a_mod() {
        let (_dir, profile) = install();
        let r = scan_profile(&profile, &options(ModuleSelection::One("M01".into()))).unwrap();
        assert_eq!(r.modules_scanned, 1);
        assert_eq!(r.by_type["ifo"].files, 2, "m01.mod and m01.rim");
        assert!(r.archive_failures.is_empty());

        let r = scan_profile(&profile, &options(ModuleSelection::All)).unwrap();
        assert_eq!(r.modules_scanned, 2);
        assert_eq!(r.archive_failures.len(), 1);
        assert!(r.archive_failures[0].0.contains("m02.rim"));

        assert!(scan_profile(&profile, &options(ModuleSelection::One("nope".into()))).is_err());
    }

    #[test]
    fn digit_runs_are_masked_in_categories() {
        assert_eq!(
            category("GFF: offset 1234 past 99 bytes (42)"),
            "GFF: offset # past # bytes (#)"
        );
    }

    /// A patch.erf holding a surface table, a layout, two visibility lists
    /// (one unreadable), a walkmesh whose adjacency rows disagree with the
    /// walkable faces, and a talk table in the install root.
    #[test]
    fn talk_tables_layouts_and_walkmeshes_are_scanned() {
        use cotoroid_formats::lyt::{LineEnding, Lyt, LytRoom};
        use cotoroid_formats::tlk::{Tlk, TlkRecord};
        use cotoroid_formats::walkmesh::{Walkmesh, WalkmeshKind};

        let (_dir, profile) = install();
        let root = &profile.install_root;
        let mut surface = TwoDa::new(vec!["Label".into(), "Walk".into()]);
        surface.push_row(vec![Some("none".into()), Some("0".into())]);
        surface.push_row(vec![Some("dirt".into()), Some("1".into())]);

        let mut lyt = Lyt::default();
        lyt.rooms.push(LytRoom {
            name: "room_a".into(),
            position: [0.0; 3],
        });
        let mut mesh = Walkmesh::new(WalkmeshKind::Area);
        mesh.vertices = vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        mesh.push_face([0, 1, 2], 1);
        // One walkable face but no adjacency row: a mismatch the walkable
        // aware check must find.

        let mut patch = Erf::new(ErfKind::Erf);
        patch.push(
            ResRef16::new("surfacemat").unwrap(),
            2017,
            surface.to_binary().unwrap(),
        );
        patch.push(
            ResRef16::new("m01").unwrap(),
            3000,
            lyt.to_bytes(LineEnding::CrLf).unwrap(),
        );
        patch.push(
            ResRef16::new("m01").unwrap(),
            3001,
            b"room_a 1\n  room_a\n".to_vec(),
        );
        patch.push(ResRef16::new("bad").unwrap(), 3001, b"  orphan\n".to_vec());
        patch.push(
            ResRef16::new("room_a").unwrap(),
            2016,
            mesh.to_bytes().unwrap(),
        );
        std::fs::write(root.join("patch.erf"), patch.to_bytes().unwrap()).unwrap();

        let mut tlk = Tlk::new(0);
        tlk.push(TlkRecord::with_text("secret text").unwrap());
        std::fs::write(root.join("Dialog.TLK"), tlk.to_bytes().unwrap()).unwrap();

        let r = scan_profile(&profile, &options(ModuleSelection::None)).unwrap();
        assert_eq!(r.surface_rows, Some(2));
        assert_eq!(r.by_type["lyt"].ok, 1);
        assert_eq!(r.by_type["lyt"].byte_exact, 1, "CRLF canonical text");
        assert_eq!(r.by_type["vis"].files, 2);
        assert_eq!(r.by_type["vis"].failed, 1);
        assert_eq!(r.by_type["wok"].ok, 1);
        assert_eq!(r.by_type["wok"].byte_exact, 1);
        assert_eq!(r.notes["vis:self-reference"], 1);
        assert_eq!(r.notes["wok:check:adjacency-rows-mismatch"], 1);
        assert_eq!(r.dialog_tlks.len(), 1);
        assert_eq!(r.dialog_tlks[0].entries, 1);
        assert!(r.dialog_tlks[0].canonical && r.dialog_tlks[0].byte_exact);
        let text = r.render(&profile);
        assert!(text.contains("talk tables:"));
        assert!(text.contains("format notes (files affected):"));
        assert!(text.contains("surfacemat.2da: 2 rows"));
        assert!(!text.contains("secret text") && !text.contains("room_a"));
        assert!(
            r.failure_categories()
                .keys()
                .any(|k| k.contains("child before") || k.contains("child line"))
        );
    }

    /// A WAV in a container has its duration collected (per layer), and a
    /// DLG goes through its typed view.
    #[test]
    fn wav_durations_and_typed_dlgs_are_scanned() {
        use cotoroid_formats::dlg::{Dlg, DlgLink, DlgNode};

        let (_dir, profile) = install();
        let data_len = 16 * 250u32;
        let mut wav = b"RIFF".to_vec();
        wav.extend_from_slice(&(36 + data_len).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&8000u32.to_le_bytes());
        wav.extend_from_slice(&16000u32.to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_len.to_le_bytes());
        wav.resize(wav.len() + data_len as usize, 0);
        let mut dlg = Dlg::default();
        dlg.starting.push(DlgLink {
            index: Some(3),
            ..DlgLink::default()
        });
        dlg.entries.push(DlgNode::default());
        let mut patch = Erf::new(ErfKind::Erf);
        patch.push(ResRef16::new("vo").unwrap(), 4, wav);
        patch.push(
            ResRef16::new("talk").unwrap(),
            2029,
            dlg.to_bytes().unwrap(),
        );
        std::fs::write(
            profile.install_root.join("patch.erf"),
            patch.to_bytes().unwrap(),
        )
        .unwrap();

        let r = scan_profile(&profile, &options(ModuleSelection::None)).unwrap();
        assert_eq!(r.wav_durations["5:patch-erf"], vec![250]);
        assert_eq!(r.by_type["dlg"].ok, 1);
        assert_eq!(r.by_type["dlg"].roundtrip_broken, 0);
        // A start link past the end of the entry list is a note, not a failure.
        assert_eq!(r.notes["dlg:link-out-of-range"], 1);
        let text = r.render(&profile);
        assert!(text.contains("(WAV duration, ms)"));
        assert!(text.contains("5:patch-erf"));
        assert_eq!(percentile(&[1, 2, 3, 4, 5], 50), Some(3));
        assert_eq!(percentile(&[], 50), None);
    }

    #[test]
    fn a_broken_talk_table_makes_the_scan_unclean() {
        let (_dir, profile) = install();
        std::fs::write(profile.install_root.join("dialog.tlk"), b"not a tlk").unwrap();
        let r = scan_profile(&profile, &options(ModuleSelection::None)).unwrap();
        assert!(r.dialog_tlks[0].error.is_some());
        assert!(!r.is_clean());
        assert!(r.render(&profile).contains("dialog.tlk: FAILED"));
    }
}
