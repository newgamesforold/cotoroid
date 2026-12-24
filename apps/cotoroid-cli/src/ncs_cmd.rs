// SPDX-License-Identifier: GPL-3.0-or-later

//! `ncs scan|actions|frequency` and `inspect ncs`: compiled scripts and the
//! engine-action registry.
//!
//! * `ncs scan` decodes every NCS reachable through a content profile
//!   (Override, global archives, every module capsule, chitin), re-encodes it
//!   and compares the bytes. Counts per layer; failures by category.
//! * `ncs actions` builds the action registry from the profile's own
//!   `nwscript.nss` and prints a summary. `--json` writes the full registry
//!   (game-derived: it goes to `private/caches/<profile>/ncs/`).
//! * `ncs frequency` counts `ACTION` call sites per routine across the
//!   scripts that *win* in the resource stack, and writes CSV and JSON to the
//!   output directory (default `private/logs/ncs`; game-derived, never
//!   commit).
//! * `ncs args` counts the constant arguments of the call sites of chosen
//!   routines (`ncs_args.rs`).
//! * `inspect ncs <file>` prints counts for one file; `--disasm` prints the
//!   disassembly (for the owner, not for agents).
//!
//! Nothing here prints script content except `--disasm`. Engine-action names
//! and signatures are an interface and do appear in reports.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, bail};
use clap::{Args, Subcommand};
use cotoroid_core::script::ScriptEngine;
use cotoroid_formats::ncs::{ActionNames, Ncs, NcsError, Opcode};
use cotoroid_ncs::ActionRegistry;
use cotoroid_ncs::actions::{SimpleEnv, world_free_binding};
use cotoroid_resources::{
    ArchiveOpener, ContentProfile, FormatsArchiveOpener, ProviderId, ProviderKind, ResRef,
    ResourceKey, ResourceManager, SharedProvider, StackOptions,
};
use rayon::prelude::*;
use serde::Serialize;

use crate::context::{ConfigArgs, load_from_cwd};
use crate::formats_scan::NCS_TYPE_ID;
use crate::install_files::{ModuleFiles, module_files};

/// Arguments of `ncs`.
#[derive(Debug, Args)]
pub struct NcsArgs {
    #[command(subcommand)]
    kind: NcsKind,
}

#[derive(Debug, Subcommand)]
enum NcsKind {
    /// Decode and re-encode every NCS in the profile; counts per layer.
    Scan(ScanArgs),
    /// Build the engine-action registry from the profile's nwscript.nss.
    Actions(ActionsArgs),
    /// Call-site frequency of engine actions over the winning scripts.
    Frequency(FrequencyArgs),
    /// Run scripts on the NCS VM with the recording stub host.
    Run(crate::ncs_run::RunArgs),
    /// Constant arguments of the call sites of chosen routines (counts only).
    Args(crate::ncs_args::ArgsArgs),
    /// Compile every mod script shipped with its NCS and compare (the M5 compiler oracle).
    CompileCheck(crate::ncs_compile_check::CompileCheckArgs),
}

#[derive(Debug, Args)]
struct ScanArgs {
    /// Skip module capsules (scan only the global layers).
    #[arg(long)]
    global_only: bool,
    /// Write every failure (provider, resource, error) to this file
    /// (game-derived names: keep it under private/logs/).
    #[arg(long, value_name = "FILE")]
    failures_out: Option<PathBuf>,
    /// Write one line per distinct script (`sha256 size instructions resref`)
    /// to this file, for the PyKotor cross-check (`tooling/crosscheck/ncs_crosscheck.py`).
    /// Game-derived names: keep it under private/logs/.
    #[arg(long, value_name = "FILE")]
    listing: Option<PathBuf>,
}

#[derive(Debug, Args)]
struct ActionsArgs {
    /// Write the full registry as JSON to private/caches/<profile>/ncs/registry.json.
    #[arg(long)]
    json: bool,
    /// Write one line per routine (`id name signature bound`) to this file
    /// (game-derived names: keep it under private/logs/).
    #[arg(long, value_name = "FILE")]
    handlers_out: Option<PathBuf>,
}

#[derive(Debug, Args)]
struct FrequencyArgs {
    /// Directory for the CSV and JSON files (default: <private>/logs/ncs).
    #[arg(long, value_name = "DIR")]
    out_dir: Option<PathBuf>,
    /// How many routines the printed ranking shows.
    #[arg(long, default_value_t = 50)]
    top: usize,
    /// Only the scripts of this module's capsules (resolved with the module
    /// loaded), instead of every winning script.
    #[arg(long, value_name = "NAME")]
    module: Option<String>,
    /// Also list the winning scripts that call ROUTINE (names only; game
    /// resrefs: keep the output under private/logs/); repeatable.
    #[arg(long = "scripts-of", value_name = "ROUTINE")]
    scripts_of: Vec<String>,
}

/// Arguments of `inspect ncs`.
#[derive(Debug, Args)]
pub struct InspectNcs {
    /// The NCS file to read.
    file: PathBuf,
    /// Print the disassembly (game content: redirect it to private/logs/).
    #[arg(long)]
    disasm: bool,
}

/// An [`ActionNames`] source backed by a registry.
#[derive(Debug, Clone, Copy)]
pub struct RegistryNames<'a>(pub &'a ActionRegistry);

impl ActionNames for RegistryNames<'_> {
    fn action_name(&self, id: u16) -> Option<&str> {
        self.0.routine(id).map(|r| r.name.as_str())
    }
}

/// The registry as read from a profile.
#[derive(Debug)]
pub struct LoadedRegistry {
    /// The registry.
    pub registry: ActionRegistry,
    /// Provider that holds the winning `nwscript.nss`.
    pub provider: String,
    /// Providers that also hold a (shadowed) `nwscript.nss`.
    pub shadowed: usize,
    /// Size of the source in bytes.
    pub source_size: usize,
}

/// Builds the action registry from the winning `nwscript.nss` of a manager.
///
/// # Errors
///
/// The resource is absent or does not parse.
pub fn load_registry(manager: &ResourceManager) -> anyhow::Result<LoadedRegistry> {
    let key = ResourceKey::parse("nwscript.nss").context("internal: bad key")?;
    let resolved = manager
        .resolve(&key)?
        .context("nwscript.nss is not in the profile's resource stack")?;
    let registry = ActionRegistry::from_nss_bytes(&resolved.bytes)
        .map_err(|e| anyhow::anyhow!("nwscript.nss does not parse: {e}"))?;
    Ok(LoadedRegistry {
        registry,
        provider: resolved.provider.to_string(),
        shadowed: resolved.shadowed.len(),
        source_size: resolved.bytes.len(),
    })
}

/// Replaces hex and decimal digit runs with `#` after the first words, so
/// failures group by kind. `UnknownOpcode` keeps its byte pair (which pair is
/// the whole point of the category).
fn error_category(e: &NcsError) -> String {
    match e {
        NcsError::UnknownOpcode {
            opcode, type_byte, ..
        } => format!("unknown instruction 0x{opcode:02x}/0x{type_byte:02x}"),
        other => {
            let text = other.to_string();
            let mut out = String::with_capacity(text.len());
            let mut in_digits = false;
            for c in text.chars() {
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
    }
}

// ---- ncs scan ---------------------------------------------------------------

/// Per-layer totals of an NCS scan.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct LayerStats {
    /// Containers in the layer.
    pub containers: usize,
    /// NCS entries.
    pub scripts: usize,
    /// Entries that decoded.
    pub ok: usize,
    /// Entries that failed to decode.
    pub failed: usize,
    /// Decoded entries whose re-encoding equals the input byte for byte.
    pub byte_exact: usize,
    /// Decoded entries with at least one jump that does not land on an
    /// instruction start inside the script.
    pub flow_violations: usize,
}

/// One failed script.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanFailure {
    /// Provider id.
    pub provider: String,
    /// `resref.ncs`.
    pub resource: String,
    /// The error text.
    pub error: String,
    /// Grouping key.
    pub category: String,
}

/// The result of `ncs scan`.
#[derive(Debug, Default)]
pub struct NcsScanReport {
    /// Containers opened.
    pub containers_opened: usize,
    /// `(container, error)` for containers that did not open.
    pub container_failures: Vec<(String, String)>,
    /// Modules whose capsules were scanned.
    pub modules_scanned: usize,
    /// Totals by layer label.
    pub by_layer: BTreeMap<String, LayerStats>,
    /// Every failure, in scan order.
    pub failures: Vec<ScanFailure>,
    /// Instructions over all decoded scripts.
    pub instructions: u64,
    /// Opcode histogram over all decoded scripts.
    pub histogram: BTreeMap<Opcode, u64>,
    /// Decoded scripts with bytes after the declared end.
    pub with_trailing_bytes: usize,
    /// Jumps that do not land on an instruction start (all scripts).
    pub flow_violation_jumps: usize,
    /// `STORE_STATE` instructions.
    pub store_states: u64,
    /// Of those, followed by a `JMP` whose target is the instruction after the
    /// stored block and whose resume point (start + 16) is an instruction start.
    pub store_state_pattern_ok: u64,
    /// Subroutines found (entry, `JSR` targets, stored-state resume points).
    pub subroutines: u64,
    /// Basic blocks found.
    pub basic_blocks: u64,
    /// Size in bytes of the largest decoded script.
    pub largest_script_bytes: usize,
    /// When `Some`, filled with one row per distinct script content, keyed by
    /// SHA-256: `(size, instructions, first resref)`. Set it before scanning.
    pub listing: Option<BTreeMap<String, (usize, usize, String)>>,
}

impl NcsScanReport {
    /// Totals over all layers.
    #[must_use]
    pub fn totals(&self) -> LayerStats {
        let mut t = LayerStats::default();
        for s in self.by_layer.values() {
            t.containers += s.containers;
            t.scripts += s.scripts;
            t.ok += s.ok;
            t.failed += s.failed;
            t.byte_exact += s.byte_exact;
            t.flow_violations += s.flow_violations;
        }
        t
    }

    /// True when every container opened, every script decoded and
    /// re-encoded identically, and every jump is valid.
    #[must_use]
    pub fn is_clean(&self) -> bool {
        let t = self.totals();
        self.container_failures.is_empty()
            && t.failed == 0
            && t.byte_exact == t.ok
            && t.flow_violations == 0
    }

    /// Failures grouped by category.
    #[must_use]
    pub fn failure_categories(&self) -> BTreeMap<String, usize> {
        let mut out = BTreeMap::new();
        for f in &self.failures {
            *out.entry(f.category.clone()).or_insert(0) += 1;
        }
        out
    }

    /// Text report (counts only).
    #[must_use]
    pub fn render(&self, profile: &ContentProfile) -> String {
        let mut out = String::new();
        let t = self.totals();
        let _ = writeln!(out, "profile: {}", profile.id);
        let _ = writeln!(
            out,
            "containers scanned: {}   failed to open: {}   modules scanned: {}",
            self.containers_opened,
            self.container_failures.len(),
            self.modules_scanned
        );
        let _ = writeln!(
            out,
            "ncs scripts: {}   decoded: {}   failed: {}   byte-exact round trip: {}   with a bad jump: {}",
            t.scripts, t.ok, t.failed, t.byte_exact, t.flow_violations
        );
        let _ = writeln!(
            out,
            "bad jumps: {}   scripts with trailing bytes: {}   instructions: {}",
            self.flow_violation_jumps, self.with_trailing_bytes, self.instructions
        );
        let _ = writeln!(
            out,
            "stored states: {} ({} followed by the JMP-over pattern)   subroutines: {}   basic blocks: {}",
            self.store_states, self.store_state_pattern_ok, self.subroutines, self.basic_blocks
        );
        let _ = writeln!(out, "largest script: {} bytes", self.largest_script_bytes);
        let _ = writeln!(out);
        let _ = writeln!(
            out,
            "{:<18} {:>10} {:>9} {:>8} {:>7} {:>11} {:>9}",
            "layer", "containers", "scripts", "ok", "fail", "byte_exact", "bad_jump"
        );
        for (label, s) in &self.by_layer {
            let _ = writeln!(
                out,
                "{:<18} {:>10} {:>9} {:>8} {:>7} {:>11} {:>9}",
                label, s.containers, s.scripts, s.ok, s.failed, s.byte_exact, s.flow_violations
            );
        }
        let _ = writeln!(out);
        let _ = writeln!(
            out,
            "opcode histogram ({} distinct, {} instructions):",
            self.histogram.len(),
            self.instructions
        );
        let mut ranked: Vec<(&Opcode, &u64)> = self.histogram.iter().collect();
        ranked.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        for (op, n) in ranked {
            let (b, ty) = op.bytes();
            let _ = writeln!(out, "  {:<14} 0x{b:02x}/0x{ty:02x} {n:>10}", op.mnemonic());
        }
        let unused: Vec<&str> = Opcode::ALL
            .iter()
            .filter(|o| !self.histogram.contains_key(*o))
            .map(|o| o.mnemonic())
            .collect();
        let _ = writeln!(
            out,
            "table entries never seen ({}): {}",
            unused.len(),
            unused.join(" ")
        );
        if !self.container_failures.is_empty() {
            let _ = writeln!(out, "\ncontainers that failed to open:");
            for (name, err) in &self.container_failures {
                let _ = writeln!(out, "  {name}: {err}");
            }
        }
        if !self.failures.is_empty() {
            let _ = writeln!(out, "\nfailure categories ({} total):", self.failures.len());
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

/// Decoded facts, or `(error text, category)`.
type DecodeResult = Result<Decoded, (String, String)>;

/// Facts about one decoded script.
struct Decoded {
    instructions: usize,
    size: usize,
    sha256: Option<String>,
    store_states: u64,
    store_state_pattern_ok: u64,
    subroutines: u64,
    basic_blocks: u64,
    byte_exact: bool,
    bad_jumps: usize,
    trailing: bool,
    histogram: BTreeMap<Opcode, usize>,
}

/// Counts `STORE_STATE` instructions and those that match the compiler's
/// pattern: the next instruction is a `JMP` that skips the stored block, and
/// `start + 16` (the resume point) is the instruction after that `JMP`.
fn store_state_stats(ncs: &Ncs) -> (u64, u64) {
    let mut total = 0;
    let mut ok = 0;
    for (i, ins) in ncs.instructions.iter().enumerate() {
        if ins.opcode != Opcode::StoreState {
            continue;
        }
        total += 1;
        let next_is_jmp = ncs
            .instructions
            .get(i + 1)
            .is_some_and(|n| n.opcode == Opcode::Jmp);
        let resume = ncs.instructions.get(i + 2).map(|n| u64::from(n.offset));
        if next_is_jmp && resume == Some(u64::from(ins.offset) + 16) {
            ok += 1;
        }
    }
    (total, ok)
}

fn decode_one(bytes: &[u8], with_sha: bool) -> Result<Decoded, NcsError> {
    let ncs = Ncs::parse(bytes)?;
    let byte_exact = ncs.to_bytes().is_ok_and(|w| w == bytes);
    let (store_states, store_state_pattern_ok) = store_state_stats(&ncs);
    Ok(Decoded {
        instructions: ncs.instructions.len(),
        size: bytes.len(),
        sha256: with_sha.then(|| crate::resources_cmd::sha256_hex(bytes)),
        store_states,
        store_state_pattern_ok,
        subroutines: ncs.subroutines().len() as u64,
        basic_blocks: ncs.basic_blocks().len() as u64,
        byte_exact,
        bad_jumps: ncs.check_flow().len(),
        trailing: !ncs.trailing.is_empty(),
        histogram: ncs.opcode_histogram(),
    })
}

fn scan_container(report: &mut NcsScanReport, provider: &SharedProvider) {
    report.containers_opened += 1;
    let keys = match provider.keys() {
        Ok(k) => k,
        Err(e) => {
            report
                .container_failures
                .push((provider.id().to_string(), e.to_string()));
            return;
        }
    };
    let label = provider.kind().to_string();
    let group = report.by_layer.entry(label.clone()).or_default();
    group.containers += 1;
    let targets: Vec<&ResourceKey> = keys
        .iter()
        .filter(|k| k.restype.id() == NCS_TYPE_ID)
        .collect();
    let with_sha = report.listing.is_some();
    let outcomes: Vec<(&ResourceKey, DecodeResult)> = targets
        .par_iter()
        .map(|key| {
            let result = match provider.read(key) {
                Ok(Some(bytes)) => {
                    decode_one(&bytes, with_sha).map_err(|e| (e.to_string(), error_category(&e)))
                }
                Ok(None) => Err((
                    "listed by the provider but not readable".to_owned(),
                    "listed but not readable".to_owned(),
                )),
                Err(e) => Err((format!("read error: {e}"), "read error".to_owned())),
            };
            (*key, result)
        })
        .collect();
    for (key, result) in outcomes {
        let group = report.by_layer.entry(label.clone()).or_default();
        group.scripts += 1;
        match result {
            Ok(d) => {
                group.ok += 1;
                group.byte_exact += usize::from(d.byte_exact);
                group.flow_violations += usize::from(d.bad_jumps > 0);
                report.flow_violation_jumps += d.bad_jumps;
                report.with_trailing_bytes += usize::from(d.trailing);
                report.instructions += d.instructions as u64;
                if let (Some(listing), Some(sha)) = (report.listing.as_mut(), d.sha256) {
                    listing
                        .entry(sha)
                        .or_insert((d.size, d.instructions, key.resref.to_string()));
                }
                report.largest_script_bytes = report.largest_script_bytes.max(d.size);
                report.store_states += d.store_states;
                report.store_state_pattern_ok += d.store_state_pattern_ok;
                report.subroutines += d.subroutines;
                report.basic_blocks += d.basic_blocks;
                for (op, n) in d.histogram {
                    *report.histogram.entry(op).or_insert(0) += n as u64;
                }
            }
            Err((error, category)) => {
                group.failed += 1;
                report.failures.push(ScanFailure {
                    provider: provider.id().to_string(),
                    resource: format!("{}.ncs", key.resref),
                    error,
                    category,
                });
            }
        }
    }
}

fn scan_module_capsules(
    report: &mut NcsScanReport,
    opener: &FormatsArchiveOpener,
    files: &ModuleFiles,
) {
    let name = &files.name;
    let fail = |report: &mut NcsScanReport, id: &ProviderId, e: String| {
        report.container_failures.push((id.to_string(), e));
    };
    if let Some(p) = &files.mod_path {
        let id = ProviderId::new(format!("module:{name}.mod"));
        match opener.open_erf(id.clone(), ProviderKind::ModuleCapsule, p) {
            Ok(provider) => scan_container(report, &provider),
            Err(e) => fail(report, &id, e.to_string()),
        }
    }
    for (path, suffix) in [(&files.s_rim_path, "_s.rim"), (&files.rim_path, ".rim")] {
        if let Some(p) = path {
            let id = ProviderId::new(format!("module:{name}{suffix}"));
            match opener.open_rim(id.clone(), ProviderKind::ModuleCapsule, p) {
                Ok(provider) => scan_container(report, &provider),
                Err(e) => fail(report, &id, e.to_string()),
            }
        }
    }
    if let Some(p) = &files.loc_path {
        let id = ProviderId::new(format!("lips:{name}_loc.mod"));
        match opener.open_erf(id.clone(), ProviderKind::ModuleLips, p) {
            Ok(provider) => scan_container(report, &provider),
            Err(e) => fail(report, &id, e.to_string()),
        }
    }
}

/// Scans every NCS reachable through a profile, shadowed copies included.
///
/// # Errors
///
/// The profile cannot be opened or `modules/` cannot be listed. Per-script
/// failures are in the report.
pub fn scan_profile(
    profile: &ContentProfile,
    stack: StackOptions,
    include_modules: bool,
) -> anyhow::Result<NcsScanReport> {
    scan_profile_with(profile, stack, include_modules, false)
}

/// [`scan_profile`] that can also collect [`NcsScanReport::listing`].
///
/// # Errors
///
/// As [`scan_profile`].
pub fn scan_profile_with(
    profile: &ContentProfile,
    stack: StackOptions,
    include_modules: bool,
    listing: bool,
) -> anyhow::Result<NcsScanReport> {
    let (manager, _) = ResourceManager::open_profile(profile, stack)
        .with_context(|| format!("cannot open the {} profile", profile.id))?;
    let mut report = NcsScanReport {
        listing: listing.then(BTreeMap::new),
        ..NcsScanReport::default()
    };
    for provider in manager.providers() {
        scan_container(&mut report, provider);
    }
    if include_modules {
        let opener = FormatsArchiveOpener::new();
        for files in module_files(&profile.install_root)?.values() {
            scan_module_capsules(&mut report, &opener, files);
            report.modules_scanned += 1;
        }
    }
    Ok(report)
}

// ---- ncs frequency ----------------------------------------------------------

/// Call-site statistics of one routine.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct RoutineUse {
    /// `ACTION` instructions that call it.
    pub call_sites: usize,
    /// Distinct winning scripts with at least one such instruction.
    pub distinct_scripts: usize,
}

/// The frequency report for one profile.
#[derive(Debug, Default)]
pub struct FrequencyReport {
    /// Profile id.
    pub profile: String,
    /// Registry fingerprint (hex).
    pub fingerprint: String,
    /// Routines in the registry.
    pub routines: usize,
    /// Distinct winning scripts decoded.
    pub scripts: usize,
    /// Winning scripts that failed to decode.
    pub failed_scripts: usize,
    /// Winning scripts by the layer they come from.
    pub winners_by_layer: BTreeMap<String, usize>,
    /// Contexts examined: the global stack plus this many modules.
    pub modules: usize,
    /// All `ACTION` call sites in winning scripts.
    pub call_sites: usize,
    /// Call sites whose routine id is outside the registry.
    pub unknown_id_sites: usize,
    /// Call sites whose argument count is outside the routine's
    /// required..=declared parameter range.
    pub argc_out_of_range_sites: usize,
    /// Call sites whose argument count equals the declared parameter count.
    pub argc_equals_declared_sites: usize,
    /// The same, by routine id.
    pub argc_out_of_range_by_routine: BTreeMap<(u16, u8), usize>,
    /// Per routine id.
    pub by_routine: BTreeMap<u16, RoutineUse>,
    /// Routines with a handler bound (the world-free handlers of
    /// `cotoroid-ncs::actions`).
    pub implemented: usize,
    /// Ids of the routines with a handler bound.
    pub implemented_ids: BTreeSet<u16>,
    /// Call sites of routines with a handler.
    pub implemented_call_sites: usize,
    /// The winning scripts that call each routine, by id (resrefs of the
    /// scripts, lowercase).
    pub scripts_by_routine: BTreeMap<u16, BTreeSet<String>>,
}

impl FrequencyReport {
    /// `(id, use)` ranked by call sites, then distinct scripts, then id.
    #[must_use]
    pub fn ranked(&self) -> Vec<(u16, RoutineUse)> {
        let mut v: Vec<(u16, RoutineUse)> = self.by_routine.iter().map(|(k, u)| (*k, *u)).collect();
        v.sort_by(|a, b| {
            b.1.call_sites
                .cmp(&a.1.call_sites)
                .then(b.1.distinct_scripts.cmp(&a.1.distinct_scripts))
                .then(a.0.cmp(&b.0))
        });
        v
    }

    /// Registry routines that no winning script calls, in id order.
    #[must_use]
    pub fn never_called(&self, registry: &ActionRegistry) -> Vec<u16> {
        registry
            .routines()
            .iter()
            .map(|r| r.id)
            .filter(|id| !self.by_routine.contains_key(id))
            .collect()
    }

    /// Routines that a winning script calls and that have no handler, in id
    /// order. Such a call falls through to the fallback at run time.
    #[must_use]
    pub fn called_without_handler(&self) -> Vec<u16> {
        self.by_routine
            .keys()
            .copied()
            .filter(|id| !self.implemented_ids.contains(id))
            .collect()
    }

    /// Whether every winning script decoded and every call reaches a known
    /// routine that has a handler.
    #[must_use]
    pub fn is_clean(&self) -> bool {
        self.failed_scripts == 0
            && self.unknown_id_sites == 0
            && self.called_without_handler().is_empty()
    }

    /// Percentage of call sites whose routine has a handler.
    #[must_use]
    pub fn weighted_coverage_percent(&self) -> f64 {
        if self.call_sites == 0 {
            0.0
        } else {
            100.0 * self.implemented_call_sites as f64 / self.call_sites as f64
        }
    }

    /// How many of the most-called routines cover at least each given
    /// percentage of all call sites: `(percent, routines)`.
    #[must_use]
    pub fn routines_for_coverage(&self, percents: &[usize]) -> Vec<(usize, usize)> {
        let ranked = self.ranked();
        percents
            .iter()
            .map(|&pct| {
                let target = self.call_sites * pct;
                let mut acc = 0usize;
                let mut n = 0usize;
                for (_, u) in &ranked {
                    if acc * 100 >= target {
                        break;
                    }
                    acc += u.call_sites;
                    n += 1;
                }
                (pct, n)
            })
            .collect()
    }

    /// Text report: totals and the top `top` routines.
    #[must_use]
    pub fn render(&self, registry: &ActionRegistry, top: usize) -> String {
        let mut out = String::new();
        let never = self.never_called(registry);
        let _ = writeln!(out, "profile: {}", self.profile);
        let _ = writeln!(
            out,
            "registry: {} routines, fingerprint {}",
            self.routines, self.fingerprint
        );
        let _ = writeln!(
            out,
            "winning scripts decoded: {}   failed: {}   module contexts: {}",
            self.scripts, self.failed_scripts, self.modules
        );
        for (layer, n) in &self.winners_by_layer {
            let _ = writeln!(out, "  winners from {layer:<18} {n:>8}");
        }
        let _ = writeln!(
            out,
            "call sites: {}   routines called: {}   never called: {}",
            self.call_sites,
            self.by_routine.len() - self.unknown_ids(registry),
            never.len()
        );
        let _ = writeln!(
            out,
            "call sites with an id outside the registry: {}   with an argument count outside the declared range: {}",
            self.unknown_id_sites, self.argc_out_of_range_sites
        );
        let _ = writeln!(
            out,
            "call sites whose argument count equals the declared parameter count: {}",
            self.argc_equals_declared_sites
        );
        for ((id, argc), n) in &self.argc_out_of_range_by_routine {
            if let Some(r) = registry.routine(*id) {
                let required = r.params.iter().filter(|p| p.default.is_none()).count();
                let _ = writeln!(
                    out,
                    "  {} declares {required}..={} arguments, called with {argc}: {n} site(s)",
                    r.name,
                    r.params.len()
                );
            }
        }
        let cover: Vec<String> = self
            .routines_for_coverage(&[50, 80, 90, 95, 99])
            .iter()
            .map(|(pct, n)| format!("{pct}%: {n}"))
            .collect();
        let _ = writeln!(
            out,
            "routines needed to cover a share of all call sites ({})",
            cover.join(", ")
        );
        let _ = writeln!(
            out,
            "implemented routines: {} ({:.2}% of call sites)",
            self.implemented,
            self.weighted_coverage_percent()
        );
        let missing = self.called_without_handler();
        let _ = writeln!(out, "routines called without a handler: {}", missing.len());
        for id in missing {
            let name = registry
                .routine(id)
                .map_or("<unknown>", |r| r.name.as_str());
            let sites = self.by_routine.get(&id).map_or(0, |u| u.call_sites);
            let _ = writeln!(out, "  {name} ({id}): {sites} call site(s)");
        }
        let _ = writeln!(
            out,
            "\n{:>4} {:>5} {:<36} {:>10} {:>8}",
            "rank", "id", "routine", "call_sites", "scripts"
        );
        for (rank, (id, u)) in self.ranked().into_iter().take(top).enumerate() {
            let name = registry
                .routine(id)
                .map_or("<unknown>", |r| r.name.as_str());
            let _ = writeln!(
                out,
                "{:>4} {:>5} {:<36} {:>10} {:>8}",
                rank + 1,
                id,
                name,
                u.call_sites,
                u.distinct_scripts
            );
        }
        out
    }

    fn unknown_ids(&self, registry: &ActionRegistry) -> usize {
        self.by_routine
            .keys()
            .filter(|id| registry.routine(**id).is_none())
            .count()
    }

    /// CSV: one row per registry routine (id order) plus one per unknown id.
    #[must_use]
    pub fn to_csv(&self, registry: &ActionRegistry) -> String {
        let mut out =
            String::from("id,name,call_sites,distinct_scripts,params,returns,implemented\n");
        for r in registry.routines() {
            let u = self.by_routine.get(&r.id).copied().unwrap_or_default();
            let _ = writeln!(
                out,
                "{},{},{},{},{},{},{}",
                r.id,
                r.name,
                u.call_sites,
                u.distinct_scripts,
                r.params.len(),
                r.ret,
                u8::from(self.implemented_ids.contains(&r.id))
            );
        }
        for (id, u) in &self.by_routine {
            if registry.routine(*id).is_none() {
                let _ = writeln!(
                    out,
                    "{id},<unknown>,{},{},,,0",
                    u.call_sites, u.distinct_scripts
                );
            }
        }
        out
    }

    /// JSON: totals, the full ranking and the never-called list.
    ///
    /// # Errors
    ///
    /// Serialisation cannot fail for these types; the error is passed on.
    pub fn to_json(&self, registry: &ActionRegistry) -> anyhow::Result<String> {
        #[derive(Serialize)]
        struct Row<'a> {
            rank: usize,
            id: u16,
            name: &'a str,
            call_sites: usize,
            distinct_scripts: usize,
        }
        #[derive(Serialize)]
        struct Doc<'a> {
            profile: &'a str,
            fingerprint: &'a str,
            routines: usize,
            winning_scripts: usize,
            failed_scripts: usize,
            module_contexts: usize,
            call_sites: usize,
            unknown_id_sites: usize,
            argc_out_of_range_sites: usize,
            implemented_routines: usize,
            implemented_call_sites: usize,
            weighted_coverage_percent: f64,
            routines_for_coverage: Vec<(usize, usize)>,
            ranking: Vec<Row<'a>>,
            never_called: Vec<&'a str>,
        }
        let ranking = self
            .ranked()
            .into_iter()
            .enumerate()
            .map(|(i, (id, u))| Row {
                rank: i + 1,
                id,
                name: registry
                    .routine(id)
                    .map_or("<unknown>", |r| r.name.as_str()),
                call_sites: u.call_sites,
                distinct_scripts: u.distinct_scripts,
            })
            .collect();
        let never_called = self
            .never_called(registry)
            .into_iter()
            .filter_map(|id| registry.routine(id).map(|r| r.name.as_str()))
            .collect();
        let doc = Doc {
            profile: &self.profile,
            fingerprint: &self.fingerprint,
            routines: self.routines,
            winning_scripts: self.scripts,
            failed_scripts: self.failed_scripts,
            module_contexts: self.modules,
            call_sites: self.call_sites,
            unknown_id_sites: self.unknown_id_sites,
            argc_out_of_range_sites: self.argc_out_of_range_sites,
            implemented_routines: self.implemented,
            implemented_call_sites: self.implemented_call_sites,
            weighted_coverage_percent: self.weighted_coverage_percent(),
            routines_for_coverage: self.routines_for_coverage(&[50, 80, 90, 95, 99]),
            ranking,
            never_called,
        };
        Ok(serde_json::to_string_pretty(&doc)? + "\n")
    }
}

/// One winning script: its provider and key.
type WinnerKey = (String, ResourceKey);

/// `ACTION` call sites of a decoded script, or `None` if it did not decode.
fn calls_of(
    manager: &ResourceManager,
    provider: &ProviderId,
    key: &ResourceKey,
) -> Option<Vec<(u16, u8)>> {
    let bytes = manager.read_from(provider, key).ok().flatten()?;
    let ncs = Ncs::parse(&bytes).ok()?;
    Some(ncs.action_calls().collect())
}

/// Computes the frequency report: every script that wins in some context of
/// the stack (the global stack, then each module in turn) is decoded once.
///
/// # Errors
///
/// Opening the profile, switching modules, or provider errors.
pub fn frequency(
    profile: &ContentProfile,
    stack: StackOptions,
    registry: &ActionRegistry,
) -> anyhow::Result<FrequencyReport> {
    frequency_in(profile, stack, registry, None)
}

/// The routines of `registry` that have a handler: the core's own and the
/// world-free ones, from the one definition in `cotoroid-core`
/// ([`ScriptEngine::implemented_ids`]). `ncs frequency` and `ncs actions` both
/// count "implemented" with it, as `module scripts` does.
///
/// # Errors
///
/// When the world-free handlers cannot be registered.
pub fn implemented_routine_ids(registry: &ActionRegistry) -> anyhow::Result<BTreeSet<u16>> {
    ScriptEngine::implemented_ids(registry).context("cannot bind the handlers")
}

/// `(core handlers, world-free handlers the core does not also have)`.
///
/// # Errors
///
/// As [`implemented_routine_ids`].
pub fn implemented_split(registry: &ActionRegistry) -> anyhow::Result<(usize, usize)> {
    ScriptEngine::implemented_split(registry).context("cannot bind the handlers")
}

/// [`frequency`] restricted to one module: only the scripts of its capsules,
/// resolved with the module loaded (so an Override copy still wins). With
/// `None`, every winning script.
///
/// # Errors
///
/// As [`frequency`].
pub fn frequency_in(
    profile: &ContentProfile,
    stack: StackOptions,
    registry: &ActionRegistry,
    only_module: Option<&ResRef>,
) -> anyhow::Result<FrequencyReport> {
    let (mut manager, _) = ResourceManager::open_profile(profile, stack)
        .with_context(|| format!("cannot open the {} profile", profile.id))?;
    let mut report = FrequencyReport {
        profile: profile.id.to_string(),
        fingerprint: registry.fingerprint().to_hex(),
        routines: registry.routines().len(),
        ..FrequencyReport::default()
    };
    // The implemented set: the core's own handlers and the world-free ones,
    // from the one definition in `cotoroid-core`.
    let implemented = implemented_routine_ids(registry)?;

    let mut seen: BTreeSet<WinnerKey> = BTreeSet::new();
    let mut calls: Vec<(String, Vec<(u16, u8)>)> = Vec::new();

    let mut collect = |manager: &ResourceManager,
                       keys: BTreeSet<ResourceKey>,
                       report: &mut FrequencyReport|
     -> anyhow::Result<()> {
        let mut fresh: Vec<(ProviderId, ResourceKey)> = Vec::new();
        for key in keys {
            let Some(found) = manager.lookup(&key)? else {
                continue;
            };
            if seen.insert((found.provider.to_string(), key)) {
                *report
                    .winners_by_layer
                    .entry(found.kind.to_string())
                    .or_insert(0) += 1;
                fresh.push((found.provider, key));
            }
        }
        let decoded: Vec<Option<Vec<(u16, u8)>>> = fresh
            .par_iter()
            .map(|(provider, key)| calls_of(manager, provider, key))
            .collect();
        for (d, (_, key)) in decoded.into_iter().zip(&fresh) {
            match d {
                Some(c) => calls.push((key.resref.to_string().to_ascii_lowercase(), c)),
                None => report.failed_scripts += 1,
            }
        }
        Ok(())
    };

    let ncs_keys = |providers: &mut dyn Iterator<Item = &SharedProvider>| -> anyhow::Result<BTreeSet<ResourceKey>> {
        let mut keys = BTreeSet::new();
        for p in providers {
            keys.extend(p.keys()?.into_iter().filter(|k| k.restype.id() == NCS_TYPE_ID));
        }
        Ok(keys)
    };

    let names: Vec<ResRef> = if let Some(m) = only_module {
        vec![*m]
    } else {
        let global = ncs_keys(&mut manager.providers())?;
        collect(&manager, global, &mut report)?;
        manager.module_names()?
    };
    for name in &names {
        manager
            .set_module_by_name(Some(name))
            .with_context(|| format!("cannot load module `{name}`"))?;
        let module_keys = {
            let mut layers = [ProviderKind::ModuleCapsule, ProviderKind::ModuleLips]
                .into_iter()
                .flat_map(|k| manager.layer(k).iter());
            ncs_keys(&mut layers)?
        };
        collect(&manager, module_keys, &mut report)?;
        report.modules += 1;
    }
    manager.set_module_by_name(None)?;

    report.scripts = calls.len();
    for (script_name, script) in &calls {
        let mut in_script: BTreeSet<u16> = BTreeSet::new();
        for &(id, argc) in script {
            report.call_sites += 1;
            report
                .scripts_by_routine
                .entry(id)
                .or_default()
                .insert(script_name.clone());
            let entry = report.by_routine.entry(id).or_default();
            entry.call_sites += 1;
            if in_script.insert(id) {
                entry.distinct_scripts += 1;
            }
            match registry.routine(id) {
                None => report.unknown_id_sites += 1,
                Some(r) => {
                    let required = r.params.iter().filter(|p| p.default.is_none()).count();
                    if usize::from(argc) == r.params.len() {
                        report.argc_equals_declared_sites += 1;
                    }
                    if usize::from(argc) < required || usize::from(argc) > r.params.len() {
                        report.argc_out_of_range_sites += 1;
                        *report
                            .argc_out_of_range_by_routine
                            .entry((id, argc))
                            .or_insert(0) += 1;
                    }
                    if implemented.contains(&id) {
                        report.implemented_call_sites += 1;
                    }
                }
            }
        }
    }
    report.implemented = implemented.len();
    report.implemented_ids = implemented;
    Ok(report)
}

// ---- commands ---------------------------------------------------------------

fn write_file(path: &Path, text: &str) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("cannot create {}", parent.display()))?;
    }
    std::fs::write(path, text).with_context(|| format!("cannot write {}", path.display()))
}

/// Runs `ncs`.
///
/// # Errors
///
/// Configuration, opening and I/O errors.
pub fn run(args: &NcsArgs, config_args: &ConfigArgs) -> anyhow::Result<ExitCode> {
    let loaded = load_from_cwd(config_args)?;
    let profile = loaded.config.active_profile();
    match &args.kind {
        NcsKind::Run(a) => crate::ncs_run::run(a, config_args),
        NcsKind::Args(a) => crate::ncs_args::run(a, config_args),
        NcsKind::CompileCheck(a) => crate::ncs_compile_check::run(a, config_args),
        NcsKind::Scan(a) => {
            let report = scan_profile_with(
                &profile,
                StackOptions::default(),
                !a.global_only,
                a.listing.is_some(),
            )?;
            print!("{}", report.render(&profile));
            if let (Some(path), Some(rows)) = (&a.listing, &report.listing) {
                let mut text = String::new();
                for (sha, (size, instructions, resref)) in rows {
                    let _ = writeln!(text, "{sha}	{size}	{instructions}	{resref}");
                }
                write_file(path, &text)?;
            }
            if let Some(path) = &a.failures_out {
                write_file(path, &report.render_failures())?;
            }
            Ok(if report.is_clean() {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            })
        }
        NcsKind::Actions(a) => {
            let (manager, _) = ResourceManager::open_profile(&profile, StackOptions::default())
                .with_context(|| format!("cannot open the {} profile", profile.id))?;
            let loaded_registry = load_registry(&manager)?;
            let reg = &loaded_registry.registry;
            let s = reg.summary();
            println!("profile: {}", profile.id);
            println!(
                "nwscript.nss: {} ({} bytes, {} shadowed copies)",
                loaded_registry.provider, loaded_registry.source_size, loaded_registry.shadowed
            );
            println!("fingerprint (sha256): {}", reg.fingerprint());
            println!("constants: {}", s.constants);
            for (ty, n) in &s.constants_by_type {
                println!("  {ty:<8} {n:>6}");
            }
            println!("routines: {}", s.routines);
            for (ty, n) in &s.routines_by_return_type {
                println!("  returns {ty:<8} {n:>6}");
            }
            println!("most parameters on one routine: {}", s.max_params);
            let binding = world_free_binding::<SimpleEnv>(reg)
                .context("cannot bind the world-free handlers")?;
            let bind = binding.report();
            let implemented = implemented_routine_ids(reg)?;
            let (core_own, world_free_only) = implemented_split(reg)?;
            println!(
                "implemented routines: {} of {} ({} core handlers, {} more world-free only); {} without a handler",
                implemented.len(),
                reg.routines().len(),
                core_own,
                world_free_only,
                reg.routines().len() - implemented.len()
            );
            println!(
                "world-free handlers (cotoroid-ncs alone): {} bound, {} routines with no world-free handler, {} extra, {} mismatched",
                binding.bound_count(),
                bind.missing.len(),
                bind.extra.len(),
                bind.mismatched.len()
            );
            for name in &bind.extra {
                println!("  extra handler (not in this nwscript.nss): {name}");
            }
            for m in &bind.mismatched {
                println!("  signature mismatch: {} (id {})", m.name, m.id);
            }
            if let Some(path) = &a.handlers_out {
                let mut text = String::new();
                for r in reg.routines() {
                    let _ = writeln!(
                        text,
                        "{}	{}	{}	{}",
                        r.id,
                        r.name,
                        r.signature_string(),
                        u8::from(implemented.contains(&r.id))
                    );
                }
                write_file(path, &text)?;
            }
            if a.json {
                let path = loaded
                    .config
                    .cache_root
                    .join(profile.id.to_string())
                    .join("ncs")
                    .join("registry.json");
                let json = serde_json::to_string_pretty(reg)? + "\n";
                write_file(&path, &json)?;
                println!("registry written to {}", path.display());
            }
            // Informational: `ncs run` refuses to start when the handlers do not
            // match the registry (ADR-0009), and the T1 test checks both profiles.
            Ok(ExitCode::SUCCESS)
        }
        NcsKind::Frequency(a) => {
            let (manager, _) = ResourceManager::open_profile(&profile, StackOptions::default())
                .with_context(|| format!("cannot open the {} profile", profile.id))?;
            let loaded_registry = load_registry(&manager)?;
            drop(manager);
            let module: Option<ResRef> = match &a.module {
                Some(m) => Some(
                    m.parse()
                        .with_context(|| format!("bad module name `{m}`"))?,
                ),
                None => None,
            };
            let report = frequency_in(
                &profile,
                StackOptions::default(),
                &loaded_registry.registry,
                module.as_ref(),
            )?;
            print!("{}", report.render(&loaded_registry.registry, a.top));
            for name in &a.scripts_of {
                let Some(r) = loaded_registry.registry.routine_by_name(name) else {
                    println!("scripts of {name}: no such routine");
                    continue;
                };
                let scripts = report.scripts_by_routine.get(&r.id);
                println!(
                    "scripts of {name}: {} [{}]",
                    scripts.map_or(0, BTreeSet::len),
                    scripts
                        .map(|s| s.iter().cloned().collect::<Vec<_>>().join(" "))
                        .unwrap_or_default()
                );
            }
            let dir = a
                .out_dir
                .clone()
                .unwrap_or_else(|| loaded.config.private_root.join("logs").join("ncs"));
            let stem = match &module {
                Some(m) => format!("{}_frequency_{m}", profile.id),
                None => format!("{}_frequency", profile.id),
            };
            write_file(
                &dir.join(format!("{stem}.csv")),
                &report.to_csv(&loaded_registry.registry),
            )?;
            write_file(
                &dir.join(format!("{stem}.json")),
                &report.to_json(&loaded_registry.registry)?,
            )?;
            println!(
                "\nwritten: {}",
                dir.join(format!("{stem}.{{csv,json}}")).display()
            );
            Ok(if report.is_clean() {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            })
        }
    }
}

/// Counts-only summary of one NCS file.
///
/// # Errors
///
/// The script does not decode.
pub fn shape(bytes: &[u8]) -> Result<String, NcsError> {
    let ncs = Ncs::parse(bytes)?;
    let mut out = String::new();
    let flow = ncs.check_flow();
    let subs = ncs.subroutines();
    let blocks = ncs.basic_blocks();
    let _ = writeln!(out, "format: ncs");
    let _ = writeln!(out, "size: {}", bytes.len());
    let _ = writeln!(out, "instructions: {}", ncs.instructions.len());
    let _ = writeln!(out, "trailing_bytes: {}", ncs.trailing.len());
    let calls: Vec<(u16, u8)> = ncs.action_calls().collect();
    let distinct: BTreeSet<u16> = calls.iter().map(|c| c.0).collect();
    let _ = writeln!(out, "action_call_sites: {}", calls.len());
    let _ = writeln!(out, "actions_called: {}", distinct.len());
    let _ = writeln!(out, "subroutines: {}", subs.len());
    let _ = writeln!(out, "basic_blocks: {}", blocks.len());
    let _ = writeln!(out, "bad_jumps: {}", flow.len());
    let _ = writeln!(out, "opcodes:");
    for (op, n) in ncs.opcode_histogram() {
        let _ = writeln!(out, "  {:<14} {n}", op.mnemonic());
    }
    Ok(out)
}

/// Runs `inspect ncs`.
///
/// # Errors
///
/// The file cannot be read or does not decode.
pub fn inspect(args: &InspectNcs, config_args: &ConfigArgs) -> anyhow::Result<ExitCode> {
    let bytes = std::fs::read(&args.file)
        .with_context(|| format!("cannot read {}", args.file.display()))?;
    if args.disasm {
        let ncs = Ncs::parse(&bytes)
            .with_context(|| format!("cannot parse {} as NCS", args.file.display()))?;
        let loaded = try_registry(config_args);
        let names = loaded.as_ref().map(|l| RegistryNames(&l.registry));
        print!(
            "{}",
            ncs.disassemble(names.as_ref().map(|n| n as &dyn ActionNames))
        );
    } else {
        match shape(&bytes) {
            Ok(text) => print!("{text}"),
            Err(e) => bail!("cannot parse {} as NCS: {e}", args.file.display()),
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// Best-effort registry of the configured profile, for naming actions.
fn try_registry(config_args: &ConfigArgs) -> Option<LoadedRegistry> {
    let loaded = load_from_cwd(config_args).ok()?;
    let profile = loaded.config.active_profile();
    let (manager, _) = ResourceManager::open_profile(&profile, StackOptions::default()).ok()?;
    load_registry(&manager).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_formats::bif::{Bif, BifResource};
    use cotoroid_formats::erf::{Erf, ErfKind};
    use cotoroid_formats::key::{KeyBifEntry, KeyEntry, KeyFile};
    use cotoroid_formats::ncs::Operands;
    use cotoroid_formats::resref::ResRef16;
    use cotoroid_formats::rim::Rim;
    use cotoroid_resources::ProfileId;

    const NSS: &str = "\
int TRUE = 1;
int Alpha(int a, int b = 0);
void Beta();
object Gamma(object o);
void Delta(int x);
";

    fn script(calls: &[(u16, u8)]) -> Vec<u8> {
        let mut ops = Vec::new();
        for &(routine, arg_count) in calls {
            ops.push((Opcode::Action, Operands::Action { routine, arg_count }));
        }
        ops.push((Opcode::Retn, Operands::None));
        Ncs::assemble(ops).unwrap().to_bytes().unwrap()
    }

    /// Chitin: nwscript.nss, `a` (Alpha x2, Beta), `b` (Gamma). Override: a
    /// replacement `a` (Alpha once). patch.erf: nothing. Module m01 (.mod):
    /// `c` (Alpha, Delta). Module m02 (.rim + _s.rim): `c` (Beta) in the
    /// _s.rim, which a missing .mod leaves live. One bad script `bad`.
    fn install() -> (tempfile::TempDir, ContentProfile) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("data")).unwrap();
        std::fs::create_dir_all(root.join("modules")).unwrap();
        std::fs::create_dir_all(root.join("Override")).unwrap();
        let bif = Bif {
            resources: vec![
                BifResource {
                    res_type: 2009,
                    data: NSS.as_bytes().to_vec(),
                },
                BifResource {
                    res_type: u32::from(NCS_TYPE_ID),
                    data: script(&[(0, 2), (0, 1), (1, 0)]),
                },
                BifResource {
                    res_type: u32::from(NCS_TYPE_ID),
                    data: script(&[(2, 1)]),
                },
                BifResource {
                    res_type: u32::from(NCS_TYPE_ID),
                    data: b"NCS V1.0 garbage".to_vec(),
                },
            ],
        };
        let bytes = bif.to_bytes_as(0).unwrap();
        std::fs::write(root.join("data/a.bif"), &bytes).unwrap();
        let entry = |name: &str, ty: u16, idx: u32| KeyEntry {
            resref: ResRef16::new(name).unwrap(),
            res_type: ty,
            resource_id: KeyEntry::make_id(0, idx),
        };
        let key = KeyFile {
            bifs: vec![KeyBifEntry {
                file_size: u32::try_from(bytes.len()).unwrap(),
                name: "data\\a.bif".into(),
                drives: 1,
            }],
            resources: vec![
                entry("nwscript", 2009, 0),
                entry("a", NCS_TYPE_ID, 1),
                entry("b", NCS_TYPE_ID, 2),
                entry("bad", NCS_TYPE_ID, 3),
            ],
            ..KeyFile::default()
        };
        std::fs::write(root.join("chitin.key"), key.to_bytes().unwrap()).unwrap();
        std::fs::write(root.join("Override/a.ncs"), script(&[(0, 2)])).unwrap();
        let mut md = Erf::new(ErfKind::Mod);
        md.push(
            ResRef16::new("c").unwrap(),
            NCS_TYPE_ID,
            script(&[(0, 2), (3, 1)]),
        );
        std::fs::write(root.join("modules/m01.mod"), md.to_bytes().unwrap()).unwrap();
        let mut rim = Rim::default();
        rim.push(ResRef16::new("zz").unwrap(), 2014, b"x".to_vec());
        std::fs::write(root.join("modules/m02.rim"), rim.to_bytes().unwrap()).unwrap();
        let mut srim = Rim::default();
        srim.push(ResRef16::new("c").unwrap(), NCS_TYPE_ID, script(&[(1, 0)]));
        std::fs::write(root.join("modules/m02_s.rim"), srim.to_bytes().unwrap()).unwrap();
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

    #[test]
    fn registry_is_read_from_the_stack() {
        let (_dir, profile) = install();
        let (manager, _) =
            ResourceManager::open_profile(&profile, StackOptions::default()).unwrap();
        let l = load_registry(&manager).unwrap();
        assert_eq!(l.registry.routines().len(), 4);
        assert_eq!(l.provider, "chitin:data/a.bif");
        assert_eq!(l.source_size, NSS.len());
    }

    #[test]
    fn scan_counts_every_copy_and_categorises_failures() {
        let (_dir, profile) = install();
        let r = scan_profile(&profile, StackOptions::default(), true).unwrap();
        // chitin: a, b, bad; override: a; m01.mod: c; m02_s.rim: c
        let t = r.totals();
        assert_eq!(t.scripts, 6);
        assert_eq!(t.ok, 5);
        assert_eq!(t.failed, 1);
        assert_eq!(t.byte_exact, 5);
        assert_eq!(r.modules_scanned, 2);
        assert_eq!(r.failures.len(), 1);
        assert_eq!(r.failures[0].resource, "bad.ncs");
        assert_eq!(r.histogram[&Opcode::Action], 3 + 1 + 1 + 2 + 1);
        assert_eq!(r.histogram[&Opcode::Retn], 5);
        assert!(!r.is_clean());
        let text = r.render(&profile);
        assert!(text.contains("ncs scripts: 6"));
        assert!(text.contains("failure categories (1 total)"));
        // Global only skips the module capsules.
        let g = scan_profile(&profile, StackOptions::default(), false).unwrap();
        assert_eq!(g.totals().scripts, 4);
        assert_eq!(g.modules_scanned, 0);
    }

    #[test]
    fn frequency_counts_winning_scripts_only() {
        let (_dir, profile) = install();
        let (manager, _) =
            ResourceManager::open_profile(&profile, StackOptions::default()).unwrap();
        let reg = load_registry(&manager).unwrap().registry;
        let r = frequency(&profile, StackOptions::default(), &reg).unwrap();
        // Winners: override a (Alpha), chitin b (Gamma), chitin bad (fails),
        // m01 c (Alpha, Delta), m02 c (Beta). The chitin `a` never wins.
        assert_eq!(r.scripts, 4);
        assert_eq!(r.failed_scripts, 1);
        assert_eq!(r.modules, 2);
        assert_eq!(r.call_sites, 1 + 1 + 2 + 1);
        assert_eq!(
            r.by_routine[&0],
            RoutineUse {
                call_sites: 2,
                distinct_scripts: 2
            }
        );
        assert_eq!(
            r.by_routine[&1],
            RoutineUse {
                call_sites: 1,
                distinct_scripts: 1
            }
        );
        assert_eq!(
            r.by_routine[&2],
            RoutineUse {
                call_sites: 1,
                distinct_scripts: 1
            }
        );
        assert_eq!(
            r.by_routine[&3],
            RoutineUse {
                call_sites: 1,
                distinct_scripts: 1
            }
        );
        assert_eq!(r.unknown_id_sites, 0);
        // Alpha(a, b=0): argc 2 is fine; Beta(): argc 0; Gamma(o): 1; Delta(x): 1.
        assert_eq!(r.argc_out_of_range_sites, 0);
        assert_eq!(r.implemented, 0);
        assert!((r.weighted_coverage_percent() - 0.0).abs() < f64::EPSILON);
        assert!(r.never_called(&reg).is_empty());
        let ranked = r.ranked();
        assert_eq!(ranked[0].0, 0);
        let csv = r.to_csv(&reg);
        assert!(csv.starts_with(
            "id,name,call_sites,distinct_scripts,params,returns,implemented\n0,Alpha,2,2,2,int,0\n"
        ));
        let json = r.to_json(&reg).unwrap();
        assert!(json.contains("\"call_sites\": 5"));
        let text = r.render(&reg, 2);
        assert!(text.contains("Alpha"));
    }

    #[test]
    fn a_called_routine_without_a_handler_fails_the_report() {
        let mut r = FrequencyReport::default();
        r.by_routine.insert(
            7,
            RoutineUse {
                call_sites: 3,
                distinct_scripts: 2,
            },
        );
        assert_eq!(r.called_without_handler(), vec![7]);
        assert!(!r.is_clean());

        r.implemented_ids.insert(7);
        assert!(r.called_without_handler().is_empty());
        assert!(r.is_clean());
    }

    #[test]
    fn a_routine_nothing_calls_does_not_fail_the_report() {
        // Declared and handler-less, but absent from `by_routine`.
        let r = FrequencyReport {
            routines: 1,
            ..FrequencyReport::default()
        };
        assert!(r.called_without_handler().is_empty());
        assert!(r.is_clean());
    }

    #[test]
    fn implemented_counts_the_cores_handlers_and_the_world_free_ones() {
        // `Random` is world-free only, `ActionRandomWalk` is the core's own,
        // the third has neither (one source of truth).
        let reg = ActionRegistry::from_nss_bytes(
            b"int Random(int nMaxInteger);
void ActionRandomWalk();
void NoHandlerAtAll();
",
        )
        .unwrap();
        let ids = implemented_routine_ids(&reg).unwrap();
        let id = |name: &str| reg.routine_by_name(name).unwrap().id;
        assert_eq!(ids.len(), 2);
        assert!(ids.contains(&id("Random")) && ids.contains(&id("ActionRandomWalk")));
        assert!(!ids.contains(&id("NoHandlerAtAll")));
        assert_eq!(implemented_split(&reg).unwrap(), (1, 1));
    }

    #[test]
    fn frequency_can_be_limited_to_one_module() {
        let (_dir, profile) = install();
        let (manager, _) =
            ResourceManager::open_profile(&profile, StackOptions::default()).unwrap();
        let reg = load_registry(&manager).unwrap().registry;
        let m01: ResRef = "m01".parse().unwrap();
        let r = frequency_in(&profile, StackOptions::default(), &reg, Some(&m01)).unwrap();
        // Only m01's capsule script `c` (Alpha, Delta).
        assert_eq!(r.scripts, 1);
        assert_eq!(r.modules, 1);
        assert_eq!(r.call_sites, 2);
        assert_eq!(r.by_routine[&0].call_sites, 1);
        assert_eq!(r.by_routine[&3].call_sites, 1);
    }

    #[test]
    fn run_all_runs_every_winner_once() {
        use crate::ncs_run::{RunAllSummary, run_all};
        use cotoroid_ncs::vm::Limits;
        let (_dir, profile) = install();
        let (manager, _) =
            ResourceManager::open_profile(&profile, StackOptions::default()).unwrap();
        let reg = load_registry(&manager).unwrap().registry;
        let runs = run_all(&profile, &reg, Limits::default(), 0, None, None).unwrap();
        // Winners: override a, chitin b, chitin bad, m01 c, m02 c.
        assert_eq!(runs.len(), 5);
        let s = RunAllSummary::of(&runs, &reg);
        assert_eq!(s.decode_failures, 1);
        // `a`, `b` and m01 `c` call routines with arguments nobody pushed;
        // m02 `c` calls Beta() and completes.
        assert_eq!(s.outcomes.get("completed"), Some(&1));
        assert_eq!(s.aborts.get("stack_underflow").map(|a| a.0), Some(3));
        let m01: ResRef = "m01".parse().unwrap();
        let one = run_all(&profile, &reg, Limits::default(), 0, None, Some(&m01)).unwrap();
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].context, "m01");
        let text = s.render(&reg, 5, "header");
        assert!(text.contains("stack_underflow"), "{text}");
        let tsv = crate::ncs_run::render_tsv(&runs, &reg);
        assert_eq!(tsv.lines().count(), 6);
    }

    #[test]
    fn unknown_ids_and_bad_argc_are_flagged() {
        let (_dir, profile) = install();
        let (manager, _) =
            ResourceManager::open_profile(&profile, StackOptions::default()).unwrap();
        let reg = load_registry(&manager).unwrap().registry;
        std::fs::write(
            profile.install_root.join("Override/a.ncs"),
            script(&[(99, 0), (2, 5)]),
        )
        .unwrap();
        let r = frequency(&profile, StackOptions::default(), &reg).unwrap();
        assert_eq!(r.unknown_id_sites, 1);
        assert_eq!(r.argc_out_of_range_sites, 1);
    }

    #[test]
    fn shape_is_counts_only() {
        let text = shape(&script(&[(0, 1)])).unwrap();
        assert!(text.contains("instructions: 2\n"));
        assert!(text.contains("action_call_sites: 1\n"));
        assert!(text.contains("subroutines: 1\n"));
        assert!(shape(b"junk").is_err());
    }

    #[test]
    fn error_categories_keep_the_opcode_pair() {
        let e = NcsError::UnknownOpcode {
            offset: 99,
            opcode: 0x7e,
            type_byte: 1,
        };
        assert_eq!(error_category(&e), "unknown instruction 0x7e/0x01");
        let e = NcsError::TruncatedOpcode { offset: 1234 };
        assert_eq!(
            error_category(&e),
            "instruction at offset # is cut off after its first byte"
        );
    }

    #[test]
    fn names_adapter() {
        let reg = ActionRegistry::from_nss_bytes(NSS.as_bytes()).unwrap();
        let n = RegistryNames(&reg);
        assert_eq!(n.action_name(1), Some("Beta"));
        assert_eq!(n.action_name(9), None);
    }
}
