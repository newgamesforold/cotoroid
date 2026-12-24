// SPDX-License-Identifier: GPL-3.0-or-later

//! `playtest sweep`: the summary of one policy run per seed over a range of
//! seeds.
//!
//! The CLI plays each seed as a normal recording named `NAME-seedN`; this
//! module owns the parts that need no world: the seed range, the directory
//! rules, the summary data and its two renderings. Nothing here reads a clock
//! or iterates an unordered collection, so the same rows always give the same
//! bytes.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use cotoroid_core::PlayerSpec;
use serde::{Deserialize, Serialize};

use crate::error::PlaytestError;
use crate::evidence::{EntryTick, FinalEvidence};
use crate::recording::{PlaytestReport, RECORDING_FORMAT_VERSION, validate_run_name};
use crate::replay::load_recorded_checkpoints;

/// Folder under the playtest logs that holds the sweep summaries.
pub const SWEEP_DIR: &str = "sweeps";

/// The most seeds one sweep may name (a typo guard, not a limit of the tool).
pub const MAX_SWEEP_SEEDS: u64 = 10_000;

/// Replay verdict text of a recording that reproduced exactly.
pub const REPLAY_OK: &str = "OK";

/// Parses `A..B` (both ends included) or a single `N`.
pub(crate) fn parse_inclusive_range(text: &str) -> Option<(u64, u64)> {
    let text = text.trim();
    if let Some((a, b)) = text.split_once("..") {
        let first: u64 = a.trim().parse().ok()?;
        let last: u64 = b.trim().parse().ok()?;
        (first <= last).then_some((first, last))
    } else {
        let n: u64 = text.parse().ok()?;
        Some((n, n))
    }
}

/// A non-empty, inclusive range of RNG seeds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeedRange {
    pub first: u64,
    pub last: u64,
}

impl SeedRange {
    /// Parses `A..B` (inclusive, so `1..40` is forty seeds) or a single `N`.
    ///
    /// # Errors
    /// [`PlaytestError::InvalidSeedRange`] on anything else, an empty range
    /// (`B < A`) or more than [`MAX_SWEEP_SEEDS`] seeds.
    pub fn parse(text: &str) -> Result<Self, PlaytestError> {
        let bad = || PlaytestError::InvalidSeedRange(text.to_string());
        let (first, last) = parse_inclusive_range(text).ok_or_else(bad)?;
        if last - first >= MAX_SWEEP_SEEDS {
            return Err(bad());
        }
        Ok(Self { first, last })
    }

    /// The seeds in order.
    pub fn seeds(&self) -> std::ops::RangeInclusive<u64> {
        self.first..=self.last
    }

    /// How many seeds the range holds.
    #[must_use]
    pub fn len(&self) -> usize {
        usize::try_from(self.last - self.first + 1).unwrap_or(usize::MAX)
    }

    /// A range holds at least one seed.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        false
    }
}

/// Name of the recording a sweep makes for `seed`.
#[must_use]
pub fn seed_run_name(sweep: &str, seed: u64) -> String {
    format!("{sweep}-seed{seed}")
}

/// Where a sweep writes, once its name and recordings have been checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SweepPlan {
    /// `<playtest logs>/sweeps/<name>`: holds `summary.json` and `summary.txt`.
    pub summary_dir: PathBuf,
}

/// Checks a sweep before anything runs: the name follows the rules of a run
/// name, the logs folder is the approved one, and neither the sweep folder
/// nor any recording `NAME-seedN` exists yet.
///
/// # Errors
/// [`PlaytestError`]: invalid name (of the sweep or of a seed recording),
/// unapproved folder, or [`PlaytestError::RunAlreadyExists`].
pub fn plan_sweep(
    playtest_logs: &Path,
    approved_logs_root: &Path,
    name: &str,
    seeds: SeedRange,
) -> Result<SweepPlan, PlaytestError> {
    validate_run_name(name)?;
    if !playtest_logs.starts_with(approved_logs_root) {
        return Err(PlaytestError::UnapprovedLogDirectory(
            playtest_logs.to_path_buf(),
        ));
    }
    let summary_dir = playtest_logs.join(SWEEP_DIR).join(name);
    if summary_dir.exists() {
        return Err(PlaytestError::RunAlreadyExists(format!(
            "{SWEEP_DIR}/{name}"
        )));
    }
    for seed in seeds.seeds() {
        let run = seed_run_name(name, seed);
        validate_run_name(&run)?;
        if playtest_logs.join(&run).exists() {
            return Err(PlaytestError::RunAlreadyExists(run));
        }
    }
    Ok(SweepPlan { summary_dir })
}

/// One seed of a sweep.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SweepRow {
    pub seed: u64,
    /// The recording, `NAME-seedN`.
    pub run_name: String,
    /// `TerminalOutcome` name, or `Error` when the run itself failed.
    pub outcome: String,
    pub completed: bool,
    pub ticks: u64,
    pub commands: usize,
    pub checkpoints: usize,
    /// Digest of the last checkpoint (empty after an error).
    pub final_digest: String,
    /// `OK`, `MISMATCH <interval>` or `ERROR <message>`; absent without `--replay`.
    pub replay: Option<String>,
    /// Message of a run that failed before it finished.
    pub error: Option<String>,
    /// The module the run entered last for the first time (from `final.json`;
    /// absent for a run recorded before the file existed).
    #[serde(default)]
    pub furthest_module: Option<String>,
    /// The player's level at the end.
    #[serde(default)]
    pub level: Option<u32>,
    /// The player's experience at the end.
    #[serde(default)]
    pub xp: Option<i32>,
    /// The party's credits at the end.
    #[serde(default)]
    pub credits: Option<u32>,
    /// Every module entry after the first module, with its tick.
    #[serde(default)]
    pub module_entries: Option<Vec<EntryTick>>,
    /// (route-v21) How far a run with a goal plan got.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goals: Option<crate::goals::GoalSummary>,
}

impl SweepRow {
    /// The row of a run that finished (whatever its outcome).
    #[must_use]
    pub fn from_report(
        seed: u64,
        run_name: String,
        report: &PlaytestReport,
        final_digest: String,
    ) -> Self {
        Self {
            seed,
            run_name,
            outcome: format!("{:?}", report.outcome),
            completed: report.completed,
            ticks: report.final_tick,
            commands: report.commands_sent,
            checkpoints: report.checkpoints_recorded,
            final_digest,
            replay: None,
            error: None,
            furthest_module: None,
            level: None,
            xp: None,
            credits: None,
            module_entries: None,
            goals: None,
        }
    }

    /// The row with where the run ended, from its `final.json`.
    #[must_use]
    pub fn with_final(mut self, f: &FinalEvidence) -> Self {
        self.furthest_module = Some(f.furthest_module.clone());
        self.level = f.player().and_then(|p| p.sheet.level);
        self.xp = f.player().and_then(|p| p.sheet.xp);
        self.credits = f.credits;
        self.module_entries = Some(f.module_entries.clone());
        self.goals.clone_from(&f.goals);
        self
    }

    /// The row with the end of the run read from `final.json` in `run_dir`;
    /// unchanged when the file is missing or unreadable (an older recording).
    #[must_use]
    pub fn with_final_from(self, run_dir: &Path) -> Self {
        match read_final_evidence(run_dir) {
            Some(f) => self.with_final(&f),
            None => self,
        }
    }

    /// The row of a run that failed before it finished.
    #[must_use]
    pub fn from_error(seed: u64, run_name: String, message: String) -> Self {
        Self {
            seed,
            run_name,
            outcome: "Error".to_string(),
            completed: false,
            ticks: 0,
            commands: 0,
            checkpoints: 0,
            final_digest: String::new(),
            replay: None,
            error: Some(message),
            furthest_module: None,
            level: None,
            xp: None,
            credits: None,
            module_entries: None,
            goals: None,
        }
    }
}

/// Totals over the rows of a sweep.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SweepTotals {
    pub runs: usize,
    pub completed: usize,
    /// `completed / runs` (0 when there are no runs).
    pub completion_rate: f64,
    /// Number of runs per outcome name.
    pub outcomes: BTreeMap<String, usize>,
    /// Replays that reproduced exactly (0 without `--replay`).
    pub replay_ok: usize,
    /// Replays that did not (a mismatch or an error).
    pub replay_failed: usize,
    /// Runs that failed before they finished.
    pub errors: usize,
}

impl SweepTotals {
    /// Totals of `rows`.
    #[must_use]
    pub fn of(rows: &[SweepRow]) -> Self {
        let mut outcomes = BTreeMap::new();
        let mut completed = 0;
        let mut replay_ok = 0;
        let mut replay_failed = 0;
        let mut errors = 0;
        for row in rows {
            *outcomes.entry(row.outcome.clone()).or_insert(0) += 1;
            if row.completed {
                completed += 1;
            }
            match row.replay.as_deref() {
                Some(REPLAY_OK) => replay_ok += 1,
                Some(_) => replay_failed += 1,
                None => {}
            }
            if row.error.is_some() {
                errors += 1;
            }
        }
        #[allow(clippy::cast_precision_loss)]
        let completion_rate = if rows.is_empty() {
            0.0
        } else {
            completed as f64 / rows.len() as f64
        };
        Self {
            runs: rows.len(),
            completed,
            completion_rate,
            outcomes,
            replay_ok,
            replay_failed,
            errors,
        }
    }
}

/// What a sweep ran: written to `summary.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SweepSummary {
    pub name: String,
    pub scenario: String,
    pub profile: String,
    pub destination: String,
    pub policy_version: String,
    pub protocol_version: u32,
    pub recording_format_version: u32,
    pub build_commit: String,
    pub dirty: bool,
    pub player_spec: PlayerSpec,
    pub first_seed: u64,
    pub last_seed: u64,
    /// Whether `--replay` was given.
    pub replay_checked: bool,
    /// False while the sweep is still running (the file is rewritten after
    /// each seed).
    pub complete: bool,
    pub rows: Vec<SweepRow>,
    pub totals: SweepTotals,
}

/// The settings a sweep shares across its seeds (header data of the summary).
#[derive(Debug, Clone)]
pub struct SweepSettings {
    pub name: String,
    pub scenario: String,
    pub profile: String,
    pub destination: String,
    pub policy_version: String,
    pub protocol_version: u32,
    pub build_commit: String,
    pub dirty: bool,
    pub player_spec: PlayerSpec,
    pub seeds: SeedRange,
    pub replay_checked: bool,
}

impl SweepSummary {
    /// The summary of `rows` (the rows done so far, in seed order).
    #[must_use]
    pub fn new(settings: &SweepSettings, rows: Vec<SweepRow>) -> Self {
        let totals = SweepTotals::of(&rows);
        Self {
            name: settings.name.clone(),
            scenario: settings.scenario.clone(),
            profile: settings.profile.clone(),
            destination: settings.destination.clone(),
            policy_version: settings.policy_version.clone(),
            protocol_version: settings.protocol_version,
            recording_format_version: RECORDING_FORMAT_VERSION,
            build_commit: settings.build_commit.clone(),
            dirty: settings.dirty,
            player_spec: settings.player_spec.clone(),
            first_seed: settings.seeds.first,
            last_seed: settings.seeds.last,
            replay_checked: settings.replay_checked,
            complete: rows.len() == settings.seeds.len(),
            rows,
            totals,
        }
    }

    /// The text table: one line per seed, then the totals and the rate.
    #[must_use]
    pub fn render_text(&self) -> String {
        use std::fmt::Write as _;
        let mut out = String::new();
        let _ = writeln!(
            out,
            "sweep {}: scenario={} profile={} destination={} seeds {}..{} policy={} protocol=v{} commit={}{}",
            self.name,
            self.scenario,
            self.profile,
            self.destination,
            self.first_seed,
            self.last_seed,
            self.policy_version,
            self.protocol_version,
            self.build_commit.get(..12).unwrap_or(&self.build_commit),
            if self.dirty { " (dirty)" } else { "" },
        );
        let _ = writeln!(
            out,
            "player: {}",
            serde_json::to_string(&self.player_spec).unwrap_or_default()
        );
        let _ = writeln!(
            out,
            "{:>6}  {:<14} {:>8} {:>6} {:>7}  {:<10} {:>3} {:>7} {:>7}  {:<16}  replay",
            "seed",
            "outcome",
            "ticks",
            "cmds",
            "checks",
            "furthest",
            "lvl",
            "xp",
            "credits",
            "final digest"
        );
        let num = |n: Option<String>| n.unwrap_or_else(|| "-".to_string());
        for row in &self.rows {
            let digest = row.final_digest.get(..16).unwrap_or("");
            let digest = if digest.is_empty() { "-" } else { digest };
            let _ = write!(
                out,
                "{:>6}  {:<14} {:>8} {:>6} {:>7}  {:<10} {:>3} {:>7} {:>7}  {:<16}  {}",
                row.seed,
                row.outcome,
                row.ticks,
                row.commands,
                row.checkpoints,
                row.furthest_module.as_deref().unwrap_or("-"),
                num(row.level.map(|v| v.to_string())),
                num(row.xp.map(|v| v.to_string())),
                num(row.credits.map(|v| v.to_string())),
                digest,
                row.replay.as_deref().unwrap_or("-"),
            );
            if let Some(g) = &row.goals {
                let _ = write!(
                    out,
                    "  goals {}/{} main, {}/{} all, last={}, on={}",
                    g.main_reached,
                    g.main_total,
                    g.reached,
                    g.total,
                    g.last_main.as_deref().unwrap_or("-"),
                    g.working_on.as_deref().unwrap_or("-"),
                );
            }
            if let Some(e) = &row.error {
                let _ = write!(out, "  [{e}]");
            }
            out.push('\n');
        }
        out.push_str(&self.render_totals());
        out
    }

    /// The totals lines: completion rate, outcome counts, replay verdicts.
    #[must_use]
    pub fn render_totals(&self) -> String {
        use std::fmt::Write as _;
        let t = &self.totals;
        let mut out = String::new();
        let _ = writeln!(
            out,
            "completed {}/{} ({:.1} percent){}",
            t.completed,
            t.runs,
            t.completion_rate * 100.0,
            if self.complete { "" } else { "  [incomplete]" },
        );
        let outcomes: Vec<String> = t.outcomes.iter().map(|(k, v)| format!("{k} {v}")).collect();
        let _ = writeln!(out, "outcomes: {}", outcomes.join(", "));
        if self.replay_checked {
            let _ = writeln!(
                out,
                "replay: {} OK, {} failed",
                t.replay_ok, t.replay_failed
            );
        }
        if t.errors > 0 {
            let _ = writeln!(
                out,
                "errors: {} run(s) failed before they finished",
                t.errors
            );
        }
        out
    }

    /// Writes `summary.json` and `summary.txt` into `dir` (created if needed).
    ///
    /// # Errors
    /// [`PlaytestError`] on I/O or JSON failure.
    pub fn write(&self, dir: &Path) -> Result<(), PlaytestError> {
        std::fs::create_dir_all(dir).map_err(|e| PlaytestError::Io {
            path: dir.to_path_buf(),
            source: e,
        })?;
        let mut json = serde_json::to_vec_pretty(self)?;
        json.push(b'\n');
        for (file, bytes) in [
            ("summary.json", json),
            ("summary.txt", self.render_text().into_bytes()),
        ] {
            let path = dir.join(file);
            std::fs::write(&path, bytes).map_err(|e| PlaytestError::Io { path, source: e })?;
        }
        Ok(())
    }

    /// Reads a `summary.json`.
    ///
    /// # Errors
    /// [`PlaytestError`] on I/O or JSON failure.
    pub fn load(path: &Path) -> Result<Self, PlaytestError> {
        let bytes = std::fs::read(path).map_err(|e| PlaytestError::Io {
            path: path.to_path_buf(),
            source: e,
        })?;
        Ok(serde_json::from_slice(&bytes)?)
    }

    /// Whether a replay disagreed (`MISMATCH`) in any row.
    #[must_use]
    pub fn has_replay_mismatch(&self) -> bool {
        self.rows.iter().any(|r| {
            r.replay
                .as_deref()
                .is_some_and(|v| v.starts_with("MISMATCH"))
        })
    }
}

/// The `final.json` of the recording in `run_dir`, when there is a readable one.
#[must_use]
pub fn read_final_evidence(run_dir: &Path) -> Option<FinalEvidence> {
    let bytes = std::fs::read(run_dir.join("final.json")).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Digest of the last checkpoint of the recording in `run_dir`.
///
/// # Errors
/// [`PlaytestError`] when `checks.jsonl` is missing or malformed.
pub fn final_digest(run_dir: &Path) -> Result<String, PlaytestError> {
    let checks = load_recorded_checkpoints(&run_dir.join("checks.jsonl"))?;
    Ok(checks.last().map(|c| c.digest.clone()).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seed_range_is_inclusive() {
        let r = SeedRange::parse("1..40").unwrap();
        assert_eq!((r.first, r.last, r.len()), (1, 40, 40));
        assert_eq!(r.seeds().count(), 40);
        let one = SeedRange::parse("7").unwrap();
        assert_eq!(one.seeds().collect::<Vec<_>>(), vec![7]);
        assert_eq!(SeedRange::parse(" 3 .. 3 ").unwrap().len(), 1);
    }

    #[test]
    fn bad_seed_ranges_are_refused() {
        for bad in [
            "", "..", "5..", "..5", "5..4", "a..b", "1..2..3", "-1..3", "0..10000",
        ] {
            assert!(
                matches!(
                    SeedRange::parse(bad),
                    Err(PlaytestError::InvalidSeedRange(_))
                ),
                "`{bad}` should be refused"
            );
        }
        assert!(SeedRange::parse("0..9999").is_ok());
    }

    #[test]
    fn seed_recordings_are_named_name_seed_n() {
        assert_eq!(seed_run_name("s35c", 12), "s35c-seed12");
    }

    #[test]
    fn totals_count_outcomes_replays_and_errors() {
        let mk = |seed: u64, outcome: &str, completed: bool, replay: Option<&str>| SweepRow {
            seed,
            run_name: seed_run_name("t", seed),
            outcome: outcome.to_string(),
            completed,
            ticks: seed,
            commands: 0,
            checkpoints: 0,
            final_digest: "ab".repeat(32),
            replay: replay.map(str::to_string),
            error: None,
            furthest_module: None,
            level: None,
            xp: None,
            credits: None,
            module_entries: None,
            goals: None,
        };
        let err = SweepRow::from_error(5, "t-seed5".to_string(), "boom".to_string());
        let rows = vec![
            mk(1, "Completed", true, Some("OK")),
            mk(2, "PlayerDied", false, Some("OK")),
            mk(3, "Completed", true, Some("MISMATCH 0..=300")),
            mk(4, "Stalled", false, None),
            err,
        ];
        let t = SweepTotals::of(&rows);
        assert_eq!(
            (t.runs, t.completed, t.replay_ok, t.replay_failed, t.errors),
            (5, 2, 2, 1, 1)
        );
        assert!((t.completion_rate - 0.4).abs() < 1e-12);
        assert_eq!(t.outcomes["Completed"], 2);
        assert_eq!(t.outcomes["Error"], 1);
    }
}
