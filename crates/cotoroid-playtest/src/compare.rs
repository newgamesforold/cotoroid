// SPDX-License-Identifier: GPL-3.0-or-later

//! `playtest compare A B`: two sweep summaries, seed by seed.
//!
//! The comparison is a pure function of the two summaries. Its totals say how
//! many seeds moved, which is the measure of noise between two rounds: a
//! change to the engine or the policy should move more seeds than two rounds
//! of the same code do.
//!
//! Only what both summaries hold is compared. A summary made before `final.json`
//! existed has no furthest module, experience or entry ticks, and those fields
//! are skipped for its seeds rather than reported as changed.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use crate::evidence::EntryTick;
use crate::sweep::{SweepRow, SweepSummary};

/// How one seed differs between two summaries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeedDiff {
    /// The seed.
    pub seed: u64,
    /// The outcome in each summary, when it differs.
    pub outcome: Option<(String, String)>,
    /// The furthest module in each, when both are known and differ.
    pub furthest: Option<(String, String)>,
    /// The player's experience in each, when both are known and differ.
    pub xp: Option<(i32, i32)>,
    /// When the module entries differ (both known): how many each has and the
    /// first entry where they part.
    pub entries: Option<EntriesDiff>,
}

/// The module entries of one seed in two summaries, when they differ.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntriesDiff {
    /// Entries in A.
    pub count_a: usize,
    /// Entries in B.
    pub count_b: usize,
    /// The first position where they differ, with each side's entry.
    pub first: (Option<EntryTick>, Option<EntryTick>),
}

impl SeedDiff {
    fn is_empty(&self) -> bool {
        self.outcome.is_none()
            && self.furthest.is_none()
            && self.xp.is_none()
            && self.entries.is_none()
    }
}

/// The result of [`compare_sweeps`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SweepComparison {
    /// Name of summary A.
    pub name_a: String,
    /// Name of summary B.
    pub name_b: String,
    /// Seeds in both summaries.
    pub compared: usize,
    /// Seeds of both whose outcome, furthest module, entry ticks or XP differ.
    pub moved: usize,
    /// Seeds whose outcome differs.
    pub outcome_changed: usize,
    /// Seeds whose furthest module differs.
    pub furthest_changed: usize,
    /// Seeds whose entry ticks differ.
    pub entries_changed: usize,
    /// Seeds whose experience differs.
    pub xp_changed: usize,
    /// Seeds only A ran.
    pub only_in_a: Vec<u64>,
    /// Seeds only B ran.
    pub only_in_b: Vec<u64>,
    /// The seeds that moved, in seed order.
    pub diffs: Vec<SeedDiff>,
}

fn first_entry_difference(
    a: &[EntryTick],
    b: &[EntryTick],
) -> Option<(Option<EntryTick>, Option<EntryTick>)> {
    (0..a.len().max(b.len()))
        .find(|&i| a.get(i) != b.get(i))
        .map(|i| (a.get(i).cloned(), b.get(i).cloned()))
}

fn diff_row(a: &SweepRow, b: &SweepRow) -> SeedDiff {
    let outcome = (a.outcome != b.outcome).then(|| (a.outcome.clone(), b.outcome.clone()));
    let furthest = match (&a.furthest_module, &b.furthest_module) {
        (Some(x), Some(y)) if x != y => Some((x.clone(), y.clone())),
        _ => None,
    };
    let xp = match (a.xp, b.xp) {
        (Some(x), Some(y)) if x != y => Some((x, y)),
        _ => None,
    };
    let entries = match (&a.module_entries, &b.module_entries) {
        (Some(x), Some(y)) => first_entry_difference(x, y).map(|first| EntriesDiff {
            count_a: x.len(),
            count_b: y.len(),
            first,
        }),
        _ => None,
    };
    SeedDiff {
        seed: a.seed,
        outcome,
        furthest,
        xp,
        entries,
    }
}

/// Compares two sweep summaries seed by seed.
#[must_use]
pub fn compare_sweeps(a: &SweepSummary, b: &SweepSummary) -> SweepComparison {
    let rows_b: BTreeMap<u64, &SweepRow> = b.rows.iter().map(|r| (r.seed, r)).collect();
    let rows_a: BTreeMap<u64, &SweepRow> = a.rows.iter().map(|r| (r.seed, r)).collect();
    let mut cmp = SweepComparison {
        name_a: a.name.clone(),
        name_b: b.name.clone(),
        compared: 0,
        moved: 0,
        outcome_changed: 0,
        furthest_changed: 0,
        entries_changed: 0,
        xp_changed: 0,
        only_in_a: Vec::new(),
        only_in_b: Vec::new(),
        diffs: Vec::new(),
    };
    for (seed, row_a) in &rows_a {
        let Some(row_b) = rows_b.get(seed) else {
            cmp.only_in_a.push(*seed);
            continue;
        };
        cmp.compared += 1;
        let diff = diff_row(row_a, row_b);
        cmp.outcome_changed += usize::from(diff.outcome.is_some());
        cmp.furthest_changed += usize::from(diff.furthest.is_some());
        cmp.entries_changed += usize::from(diff.entries.is_some());
        cmp.xp_changed += usize::from(diff.xp.is_some());
        if !diff.is_empty() {
            cmp.moved += 1;
            cmp.diffs.push(diff);
        }
    }
    cmp.only_in_b = rows_b
        .keys()
        .filter(|s| !rows_a.contains_key(s))
        .copied()
        .collect();
    cmp
}

fn entry_text(e: &Option<EntryTick>) -> String {
    e.as_ref().map_or_else(
        || "none".to_string(),
        |e| format!("{}@{}", e.module, e.tick),
    )
}

impl SweepComparison {
    /// The text report: one line per seed that moved, then the totals.
    #[must_use]
    pub fn render(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "compare {} -> {}", self.name_a, self.name_b);
        for d in &self.diffs {
            let mut parts: Vec<String> = Vec::new();
            if let Some((x, y)) = &d.outcome {
                parts.push(format!("outcome {x} -> {y}"));
            }
            if let Some((x, y)) = &d.furthest {
                parts.push(format!("furthest {x} -> {y}"));
            }
            if let Some((x, y)) = &d.xp {
                parts.push(format!("xp {x} -> {y}"));
            }
            if let Some(e) = &d.entries {
                parts.push(format!(
                    "entries {} -> {}, first difference {} vs {}",
                    e.count_a,
                    e.count_b,
                    entry_text(&e.first.0),
                    entry_text(&e.first.1)
                ));
            }
            let _ = writeln!(out, "seed {}: {}", d.seed, parts.join("; "));
        }
        let pct = if self.compared == 0 {
            0.0
        } else {
            #[allow(clippy::cast_precision_loss)]
            let p = self.moved as f64 * 100.0 / self.compared as f64;
            p
        };
        let _ = writeln!(
            out,
            "moved {}/{} seeds ({:.1} percent): outcome {}, furthest module {}, entry ticks {}, xp {}",
            self.moved,
            self.compared,
            pct,
            self.outcome_changed,
            self.furthest_changed,
            self.entries_changed,
            self.xp_changed
        );
        if !self.only_in_a.is_empty() {
            let _ = writeln!(out, "only in {}: seeds {:?}", self.name_a, self.only_in_a);
        }
        if !self.only_in_b.is_empty() {
            let _ = writeln!(out, "only in {}: seeds {:?}", self.name_b, self.only_in_b);
        }
        out
    }
}
