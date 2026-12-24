// SPDX-License-Identifier: GPL-3.0-or-later

//! `playtest round`: the plan file of a round across the route and the
//! combined table of its sweeps.
//!
//! A plan is a private text file with one scenario per line:
//!
//! ```text
//! # name  start-save  destination  max-ticks
//! sides   seam-sides  tar_m03aa    120000
//! ```
//!
//! `start-save` is a bare Cotoroid save name, `save:ID` for an original save
//! (a folder or an index id), or `-` for a new game at the Endar Spire.
//! Blank lines and lines that start with `#` are skipped. Nothing here reads a
//! clock or iterates an unordered collection.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use thiserror::Error;

use crate::error::PlaytestError;
use crate::recording::validate_run_name;
use crate::scenario::StartKind;
use crate::sweep::{REPLAY_OK, SweepRow};

/// Why a plan cannot be used.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum PlanError {
    #[error("plan line {line}: {message}")]
    Line { line: usize, message: String },
    #[error("the plan has no scenario")]
    Empty,
}

/// Where a plan line starts its runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanStart {
    /// A new game at the Endar Spire (`-`).
    NewGame,
    /// A Cotoroid save, by bare name.
    CotoroidSave(String),
    /// An original save, by folder or index id (`save:ID`).
    OriginalSave(String),
}

impl PlanStart {
    /// The start kind and the name given for it.
    #[must_use]
    pub fn kind_and_name(&self) -> (StartKind, &str) {
        match self {
            Self::NewGame => (StartKind::NewGame, ""),
            Self::CotoroidSave(n) => (StartKind::CotoroidSave, n),
            Self::OriginalSave(n) => (StartKind::OriginalSave, n),
        }
    }
}

/// One scenario of a plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanLine {
    pub name: String,
    pub start: PlanStart,
    /// Destination module, lowercase.
    pub destination: String,
    pub max_ticks: u64,
}

/// Parses a plan file.
///
/// # Errors
/// [`PlanError`] naming the first bad line: a field count other than four, a
/// scenario name that is not a valid run name or is used twice, an empty
/// start, a tick limit that is not a positive number; or a plan without any
/// scenario.
pub fn parse_plan(text: &str) -> Result<Vec<PlanLine>, PlanError> {
    let mut lines = Vec::new();
    let mut seen = BTreeSet::new();
    for (idx, raw) in text.lines().enumerate() {
        let line = idx + 1;
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let bad = |message: String| PlanError::Line { line, message };
        let fields: Vec<&str> = trimmed.split_whitespace().collect();
        let [name, start, destination, ticks] = fields.as_slice() else {
            return Err(bad(format!(
                "expected `name start-save destination max-ticks`, found {} field(s)",
                fields.len()
            )));
        };
        validate_run_name(name).map_err(|e| bad(e.to_string()))?;
        if !seen.insert((*name).to_ascii_lowercase()) {
            return Err(bad(format!("scenario `{name}` is named twice")));
        }
        let start = if *start == "-" {
            PlanStart::NewGame
        } else if let Some(id) = start.strip_prefix("save:") {
            if id.is_empty() {
                return Err(bad("`save:` names no save".to_string()));
            }
            PlanStart::OriginalSave(id.to_string())
        } else {
            PlanStart::CotoroidSave((*start).to_string())
        };
        let max_ticks: u64 = ticks
            .replace('_', "")
            .parse()
            .ok()
            .filter(|t| *t > 0)
            .ok_or_else(|| bad(format!("`{ticks}` is not a positive tick limit")))?;
        lines.push(PlanLine {
            name: (*name).to_string(),
            start,
            destination: destination.to_ascii_lowercase(),
            max_ticks,
        });
    }
    if lines.is_empty() {
        return Err(PlanError::Empty);
    }
    Ok(lines)
}

/// One seed of a sweep, with what the summary row does not carry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeedOutcome {
    pub row: SweepRow,
    /// The run ended in `TerminalOutcome::Cycling`.
    pub cycling: bool,
    /// The run ended in `TerminalOutcome::NoProgress`.
    pub no_progress: bool,
}

/// One line of the combined table of a round.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoundRow {
    pub scenario: String,
    pub seeds: usize,
    pub completed: usize,
    pub party_down: usize,
    /// Runs that did not finish, did not lose the party and cycled between
    /// modules.
    pub cycling: usize,
    /// Runs that made no progress for the budget of ticks.
    pub no_progress: usize,
    /// Runs that hit the tick limit without cycling.
    pub tick_limit: usize,
    /// Stalled or locked-control timeouts, without cycling.
    pub stalled: usize,
    /// Any other end: an engine or policy failure.
    pub other: usize,
    /// Runs that failed before they finished (a refused start, a bad save).
    pub errors: usize,
    /// Replays that did not reproduce (a mismatch or an error).
    pub replay_failed: usize,
    /// Median tick count of the runs that finished, if any did.
    pub median_ticks: Option<u64>,
    /// The first error message, if any run failed before it finished.
    pub first_error: Option<String>,
}

impl RoundRow {
    /// The line of `scenario` from the outcomes of its seeds.
    #[must_use]
    pub fn of(scenario: &str, outcomes: &[SeedOutcome]) -> Self {
        let mut row = Self {
            scenario: scenario.to_string(),
            seeds: outcomes.len(),
            completed: 0,
            party_down: 0,
            cycling: 0,
            no_progress: 0,
            tick_limit: 0,
            stalled: 0,
            other: 0,
            errors: 0,
            replay_failed: 0,
            median_ticks: None,
            first_error: None,
        };
        let mut ticks = Vec::new();
        for o in outcomes {
            let r = &o.row;
            if r.error.is_some() {
                row.errors += 1;
                if row.first_error.is_none() {
                    row.first_error.clone_from(&r.error);
                }
                continue;
            }
            ticks.push(r.ticks);
            if r.replay.as_deref().is_some_and(|v| v != REPLAY_OK) {
                row.replay_failed += 1;
            }
            match r.outcome.as_str() {
                "Completed" => row.completed += 1,
                "PartyDown" | "PlayerDied" => row.party_down += 1,
                _ if o.cycling => row.cycling += 1,
                _ if o.no_progress => row.no_progress += 1,
                "TickLimit" => row.tick_limit += 1,
                "Stalled" | "LockedControlTimeout" => row.stalled += 1,
                _ => row.other += 1,
            }
        }
        row.median_ticks = median(&mut ticks);
        row
    }

    /// Whether the line shows a failure of the tool itself, not of the bot:
    /// a run that did not start or a replay that did not reproduce.
    #[must_use]
    pub fn tool_failed(&self) -> bool {
        self.errors > 0 || self.replay_failed > 0
    }
}

/// The median of `values` (the mean of the middle pair of an even count), or
/// `None`.
fn median(values: &mut [u64]) -> Option<u64> {
    if values.is_empty() {
        return None;
    }
    values.sort_unstable();
    let mid = values.len() / 2;
    Some(if values.len() % 2 == 1 {
        values[mid]
    } else {
        u64::midpoint(values[mid - 1], values[mid])
    })
}

/// The combined table of a round: one line per scenario.
#[must_use]
pub fn render_round(name: &str, rows: &[RoundRow]) -> String {
    let mut out = String::new();
    let width = rows
        .iter()
        .map(|r| r.scenario.len())
        .max()
        .unwrap_or(8)
        .max(8);
    let _ = writeln!(out, "round {name}");
    let _ = writeln!(
        out,
        "{:<width$}  {:>9} {:>10} {:>8} {:>11} {:>10} {:>7} {:>6} {:>7} {:>13}",
        "scenario",
        "completed",
        "party down",
        "cycling",
        "no progress",
        "tick limit",
        "stalled",
        "other",
        "errors",
        "median ticks",
    );
    for r in rows {
        let _ = writeln!(
            out,
            "{:<width$}  {:>9} {:>10} {:>8} {:>11} {:>10} {:>7} {:>6} {:>7} {:>13}",
            r.scenario,
            format!("{}/{}", r.completed, r.seeds),
            r.party_down,
            r.cycling,
            r.no_progress,
            r.tick_limit,
            r.stalled,
            r.other,
            r.errors,
            r.median_ticks
                .map_or_else(|| "-".to_string(), |t| t.to_string()),
        );
    }
    for r in rows {
        if let Some(e) = &r.first_error {
            let _ = writeln!(
                out,
                "FAILED {}: {} run(s) did not start or finish: {e}",
                r.scenario, r.errors
            );
        }
        if r.replay_failed > 0 {
            let _ = writeln!(
                out,
                "FAILED {}: {} replay(s) did not reproduce",
                r.scenario, r.replay_failed
            );
        }
    }
    out
}

/// Checks that every recording name of a round (`ROUND-SCENARIO-seedN`) is a
/// valid run name.
///
/// # Errors
/// [`PlaytestError::InvalidRunName`] for the first name that is too long or
/// not valid.
pub fn check_recording_names(
    round: &str,
    lines: &[PlanLine],
    last_seed: u64,
) -> Result<(), PlaytestError> {
    for l in lines {
        validate_run_name(&format!("{round}-{}-seed{last_seed}", l.name))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outcome(seed: u64, outcome: &str, ticks: u64, cycling: bool) -> SeedOutcome {
        let mut row = SweepRow::from_error(seed, format!("r-seed{seed}"), String::new());
        row.error = None;
        row.outcome = outcome.to_string();
        row.completed = outcome == "Completed";
        row.ticks = ticks;
        SeedOutcome {
            row,
            cycling,
            no_progress: outcome == "NoProgress",
        }
    }

    #[test]
    fn a_plan_reads_its_lines_skips_comments_and_lowercases_the_destination() {
        let text = "# a comment\n\nsides seam-sides TAR_M03AA 120_000\nnew - tar_m02aa 5000\nreal save:0123abcd tar_m03aa 9\n";
        let plan = parse_plan(text).expect("plan");
        assert_eq!(plan.len(), 3);
        assert_eq!(plan[0].start, PlanStart::CotoroidSave("seam-sides".into()));
        assert_eq!(plan[0].destination, "tar_m03aa");
        assert_eq!(plan[0].max_ticks, 120_000);
        assert_eq!(plan[1].start, PlanStart::NewGame);
        assert_eq!(plan[2].start, PlanStart::OriginalSave("0123abcd".into()));
        assert_eq!(
            plan[2].start.kind_and_name(),
            (StartKind::OriginalSave, "0123abcd")
        );
    }

    #[test]
    fn a_bad_plan_line_is_refused_with_its_number() {
        let e = parse_plan("a b c\n").expect_err("three fields");
        assert!(e.to_string().starts_with("plan line 1:"), "{e}");
        let e = parse_plan("# x\na b c 0\n").expect_err("zero ticks");
        assert!(e.to_string().starts_with("plan line 2:"), "{e}");
        let e = parse_plan("a b c 1\na d e 2\n").expect_err("same name twice");
        assert!(e.to_string().contains("twice"), "{e}");
        let e = parse_plan("bad/name b c 1\n").expect_err("run name");
        assert!(e.to_string().starts_with("plan line 1:"), "{e}");
        let e = parse_plan("a save: c 1\n").expect_err("empty id");
        assert!(e.to_string().contains("names no save"), "{e}");
        assert_eq!(parse_plan("# only\n").expect_err("empty"), PlanError::Empty);
    }

    #[test]
    fn the_round_table_has_a_no_progress_column() {
        let r = RoundRow::of(
            "s",
            &[
                outcome(1, "NoProgress", 60_000, false),
                outcome(2, "TickLimit", 900, false),
            ],
        );
        assert_eq!((r.no_progress, r.tick_limit, r.other), (1, 1, 0));
        let text = render_round("n", &[r]);
        assert!(text.contains("no progress"), "{text}");
    }

    #[test]
    fn the_round_row_sorts_outcomes_into_exclusive_columns_and_takes_the_median() {
        let outcomes = [
            outcome(1, "Completed", 100, false),
            outcome(2, "PartyDown", 300, false),
            outcome(3, "TickLimit", 900, true),
            outcome(4, "TickLimit", 900, false),
            outcome(5, "Stalled", 500, false),
            outcome(6, "LockedControlTimeout", 700, true),
            outcome(7, "EngineFailure", 50, false),
        ];
        let r = RoundRow::of("s", &outcomes);
        assert_eq!(
            (
                r.completed,
                r.party_down,
                r.cycling,
                r.tick_limit,
                r.stalled,
                r.other
            ),
            (1, 1, 2, 1, 1, 1)
        );
        assert_eq!(r.median_ticks, Some(500));
        assert_eq!(r.seeds, 7);
        assert!(!r.tool_failed());
        let text = render_round("n", &[r]);
        assert!(text.contains("1/7"), "{text}");
        assert!(text.contains("median ticks"), "{text}");
    }

    #[test]
    fn a_run_that_did_not_start_fails_the_line_and_the_table_says_so() {
        let mut bad = outcome(1, "Error", 0, false);
        bad.row.error = Some("the save cannot be restored (x)".to_string());
        let r = RoundRow::of("s", &[bad, outcome(2, "Completed", 10, false)]);
        assert_eq!(r.errors, 1);
        assert!(r.tool_failed());
        assert_eq!(r.median_ticks, Some(10));
        let text = render_round("n", &[r]);
        assert!(text.contains("FAILED s: 1 run(s)"), "{text}");
        assert!(text.contains("cannot be restored"), "{text}");
    }

    #[test]
    fn a_replay_that_did_not_reproduce_fails_the_line() {
        let mut o = outcome(1, "Completed", 10, false);
        o.row.replay = Some("MISMATCH 0..=300".to_string());
        let r = RoundRow::of("s", &[o]);
        assert!(r.tool_failed());
        assert!(render_round("n", &[r]).contains("did not reproduce"));
    }

    #[test]
    fn the_median_of_an_even_count_is_the_middle_pair_mean() {
        assert_eq!(median(&mut [4, 2, 8, 6]), Some(5));
        assert_eq!(median(&mut []), None);
    }
}
