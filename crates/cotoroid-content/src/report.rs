// SPDX-License-Identifier: GPL-3.0-or-later

//! Invariant results and their text and JSON renderings.
//!
//! Everything here is names and counts: an example is a resref plus a site
//! (`entry 12 link 3`) and, for a broken reference, the name it points at.
//! No dialogue text, no journal text.

use std::collections::BTreeMap;
use std::fmt::Write as _;

/// The most examples kept per invariant (per scope; after a merge, in total).
pub const MAX_EXAMPLES: usize = 5;

/// How seriously a failure counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    /// A reference that cannot be followed or a file that cannot be read.
    Error,
    /// A property worth knowing that is not necessarily wrong (for example
    /// an unreachable node, which K1CP restores in places).
    Info,
}

/// One invariant: its id, severity and what it means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvariantInfo {
    /// Stable id, `area.what`.
    pub id: &'static str,
    /// Severity of a failure.
    pub severity: Severity,
    /// One line: what "checked" counts and what "failed" means.
    pub description: &'static str,
}

/// DLG parses.
pub const DLG_PARSE: &str = "dlg.parse";
/// Link indices in range.
pub const DLG_LINKS_IN_RANGE: &str = "dlg.links.in_range";
/// No wrong-kind link lists.
pub const DLG_LINKS_KIND: &str = "dlg.links.kind";
/// Nodes reachable from the starting list.
pub const DLG_NODES_REACHABLE: &str = "dlg.nodes.reachable";
/// Scripts resolve.
pub const DLG_SCRIPTS_RESOLVE: &str = "dlg.scripts.resolve";
/// Talk-table references resolve.
pub const DLG_STRREFS_RESOLVE: &str = "dlg.strrefs.resolve";
/// Voice-over WAVs resolve.
pub const DLG_VO_RESOLVE: &str = "dlg.vo.resolve";
/// Voice-over WAVs have a computable duration.
pub const DLG_VO_DURATION: &str = "dlg.vo.duration";
/// Sound-effect WAVs resolve.
pub const DLG_SOUND_RESOLVE: &str = "dlg.sound.resolve";
/// Quest tags name a journal category.
pub const DLG_QUEST_CATEGORY: &str = "dlg.quest.category";
/// Quest entries exist in their category.
pub const DLG_QUEST_ENTRY: &str = "dlg.quest.entry";
/// The journal parses.
pub const JRL_PARSE: &str = "jrl.parse";
/// Journal categories have unique, present entry ids.
pub const JRL_IDS_UNIQUE: &str = "jrl.entry_ids_unique";
/// Journal categories have an end entry.
pub const JRL_END_ENTRY: &str = "jrl.end_entry";
/// Journal categories have unique, present tags.
pub const JRL_TAGS_UNIQUE: &str = "jrl.tags_unique";
/// Journal categories with an end entry whose end entries are shown reachable.
pub const PLOT_JOURNAL_END_REACHABLE: &str = "plot.journal.end_reachable";
/// Journal entries that have a setter (a conversation node or a script).
pub const PLOT_JOURNAL_ENTRY_SETTER: &str = "plot.journal.entry_has_setter";
/// Modules reachable from the start module.
pub const PLOT_MODULES_REACHABLE: &str = "plot.modules.reachable";
/// Globals that scripts read and some script writes.
pub const PLOT_GLOBALS_READ_WRITTEN: &str = "plot.globals.read_has_writer";
/// Module transitions whose target module exists.
pub const PLOT_TRANSITIONS_TARGET: &str = "plot.transitions.target_exists";

/// All invariants, in display order.
pub const INVARIANTS: &[InvariantInfo] = &[
    InvariantInfo {
        id: DLG_PARSE,
        severity: Severity::Error,
        description: "DLGs in scope that resolve and parse as a typed conversation",
    },
    InvariantInfo {
        id: DLG_LINKS_IN_RANGE,
        severity: Severity::Error,
        description: "links (starting list included) whose index points into the right list",
    },
    InvariantInfo {
        id: DLG_LINKS_KIND,
        severity: Severity::Error,
        description: "nodes without a link list of the wrong kind (entry -> entries, reply -> replies)",
    },
    InvariantInfo {
        id: DLG_NODES_REACHABLE,
        severity: Severity::Info,
        description: "nodes reachable from the starting list (unreachable is counted, not an error)",
    },
    InvariantInfo {
        id: DLG_SCRIPTS_RESOLVE,
        severity: Severity::Error,
        description: "script references (conditions, actions, end scripts) that resolve to an NCS in the module's stack",
    },
    InvariantInfo {
        id: DLG_STRREFS_RESOLVE,
        severity: Severity::Error,
        description: "node text references that lie inside dialog.tlk",
    },
    InvariantInfo {
        id: DLG_VO_RESOLVE,
        severity: Severity::Info,
        description: "voice-over references that resolve to a WAV in the module's stack (a missing file is recorded, not an error)",
    },
    InvariantInfo {
        id: DLG_VO_DURATION,
        severity: Severity::Error,
        description: "distinct resolved voice-over WAVs whose header gives a duration",
    },
    InvariantInfo {
        id: DLG_SOUND_RESOLVE,
        severity: Severity::Error,
        description: "sound-effect references that resolve to a WAV in the module's stack",
    },
    InvariantInfo {
        id: DLG_QUEST_CATEGORY,
        severity: Severity::Error,
        description: "quest references whose tag names a journal category",
    },
    InvariantInfo {
        id: DLG_QUEST_ENTRY,
        severity: Severity::Error,
        description: "quest references with an entry id that exists in the named category",
    },
    InvariantInfo {
        id: JRL_PARSE,
        severity: Severity::Error,
        description: "journals (global.jrl) that resolve and parse",
    },
    InvariantInfo {
        id: JRL_IDS_UNIQUE,
        severity: Severity::Error,
        description: "journal categories whose entries all have an id and no id repeats",
    },
    InvariantInfo {
        id: JRL_END_ENTRY,
        severity: Severity::Error,
        description: "journal categories with at least one end entry",
    },
    InvariantInfo {
        id: JRL_TAGS_UNIQUE,
        severity: Severity::Error,
        description: "journal categories with a non-empty tag that no earlier category has",
    },
    InvariantInfo {
        id: PLOT_JOURNAL_END_REACHABLE,
        severity: Severity::Info,
        description: "journal categories with an end entry in which some end entry has a setter reachable from the start module (static analysis; dynamic arguments are not followed)",
    },
    InvariantInfo {
        id: PLOT_JOURNAL_ENTRY_SETTER,
        severity: Severity::Info,
        description: "journal entries that a conversation node or a script sets with constant arguments",
    },
    InvariantInfo {
        id: PLOT_MODULES_REACHABLE,
        severity: Severity::Info,
        description: "modules reachable from the start module over door, trigger and StartNewModule transitions",
    },
    InvariantInfo {
        id: PLOT_GLOBALS_READ_WRITTEN,
        severity: Severity::Info,
        description: "globals read by some script that some script also writes",
    },
    InvariantInfo {
        id: PLOT_TRANSITIONS_TARGET,
        severity: Severity::Error,
        description: "module transitions (doors, triggers, StartNewModule) whose target module is in the install",
    },
];

/// The info record of an invariant id.
#[must_use]
pub fn info(id: &str) -> Option<&'static InvariantInfo> {
    INVARIANTS.iter().find(|i| i.id == id)
}

/// Checked, failed and a few examples of one invariant.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InvariantResult {
    /// Things examined.
    pub checked: u64,
    /// Of those, the ones that failed.
    pub failed: u64,
    /// Up to [`MAX_EXAMPLES`] failures: names and indices only.
    pub examples: Vec<String>,
}

impl InvariantResult {
    /// Things that passed.
    #[must_use]
    pub fn passed(&self) -> u64 {
        self.checked.saturating_sub(self.failed)
    }
}

/// The results of one scope (a module, the global layers, the journal) or of
/// a merge of scopes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScopeReport {
    /// What was checked.
    pub scope: String,
    /// Results by invariant id.
    pub results: BTreeMap<&'static str, InvariantResult>,
    /// Plain counters (sizes, informational tallies).
    pub counters: BTreeMap<&'static str, u64>,
    /// Durations in milliseconds of the distinct voice-over WAVs (per scope).
    pub vo_durations_ms: Vec<u64>,
    /// Names of the scripts that did not resolve in this scope.
    pub unresolved_scripts: std::collections::BTreeSet<String>,
}

impl ScopeReport {
    /// An empty report.
    #[must_use]
    pub fn new(scope: impl Into<String>) -> Self {
        Self {
            scope: scope.into(),
            ..Self::default()
        }
    }

    /// Record one examined thing; `example` is built only for a failure.
    pub fn record(&mut self, id: &'static str, ok: bool, example: impl FnOnce() -> String) {
        let r = self.results.entry(id).or_default();
        r.checked += 1;
        if !ok {
            r.failed += 1;
            if r.examples.len() < MAX_EXAMPLES {
                r.examples.push(example());
            }
        }
    }

    /// Record `n` examined things that all passed.
    pub fn pass_many(&mut self, id: &'static str, n: u64) {
        self.results.entry(id).or_default().checked += n;
    }

    /// Record `checked` examined things of which `failed` failed, with
    /// examples (only the first few are kept).
    pub fn bulk(
        &mut self,
        id: &'static str,
        checked: u64,
        failed: u64,
        examples: impl IntoIterator<Item = String>,
    ) {
        let r = self.results.entry(id).or_default();
        r.checked += checked;
        r.failed += failed;
        for e in examples {
            if r.examples.len() >= MAX_EXAMPLES {
                break;
            }
            r.examples.push(e);
        }
    }

    /// Add to a counter.
    pub fn count(&mut self, name: &'static str, n: u64) {
        *self.counters.entry(name).or_default() += n;
    }

    /// Fold `other` into this report. Examples are prefixed with the other
    /// scope's name so a merged report says where each came from.
    pub fn merge(&mut self, other: &Self) {
        for (id, r) in &other.results {
            let mine = self.results.entry(id).or_default();
            mine.checked += r.checked;
            mine.failed += r.failed;
            for e in &r.examples {
                if mine.examples.len() >= MAX_EXAMPLES {
                    break;
                }
                mine.examples.push(format!("{}/{e}", other.scope));
            }
        }
        for (name, n) in &other.counters {
            *self.counters.entry(name).or_default() += n;
        }
        self.vo_durations_ms
            .extend_from_slice(&other.vo_durations_ms);
        self.unresolved_scripts
            .extend(other.unresolved_scripts.iter().cloned());
    }

    /// Failures of error-severity invariants.
    #[must_use]
    pub fn error_failures(&self) -> u64 {
        self.results
            .iter()
            .filter(|(id, _)| info(id).is_some_and(|i| i.severity == Severity::Error))
            .map(|(_, r)| r.failed)
            .sum()
    }

    /// The invariant table: one line per invariant that was exercised, and
    /// the examples of each failing one.
    #[must_use]
    pub fn render_table(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(
            out,
            "{:<32} {:>9} {:>9} {:>9}  severity",
            "invariant", "checked", "passed", "failed"
        );
        for inv in INVARIANTS {
            let Some(r) = self.results.get(inv.id) else {
                continue;
            };
            let sev = match inv.severity {
                Severity::Error => "error",
                Severity::Info => "info",
            };
            let _ = writeln!(
                out,
                "{:<32} {:>9} {:>9} {:>9}  {sev}",
                inv.id,
                r.checked,
                r.passed(),
                r.failed
            );
        }
        for inv in INVARIANTS {
            let Some(r) = self.results.get(inv.id) else {
                continue;
            };
            if r.failed == 0 {
                continue;
            }
            let _ = writeln!(out, "  {} examples ({} failed):", inv.id, r.failed);
            for e in &r.examples {
                let _ = writeln!(out, "    {e}");
            }
        }
        out
    }

    /// The counters and the voice-over duration percentiles.
    #[must_use]
    pub fn render_counters(&self) -> String {
        let mut out = String::new();
        for (name, n) in &self.counters {
            let _ = writeln!(out, "  {name:<34} {n}");
        }
        if let Some(p) = Percentiles::of(&self.vo_durations_ms) {
            let _ = writeln!(
                out,
                "  vo duration ms (n={}): min {} p50 {} p90 {} p99 {} max {}",
                p.n, p.min, p.p50, p.p90, p.p99, p.max
            );
        }
        out
    }

    /// JSON of this report.
    #[must_use]
    pub fn to_json(&self) -> serde_json::Value {
        let results: serde_json::Map<String, serde_json::Value> = self
            .results
            .iter()
            .map(|(id, r)| {
                (
                    (*id).to_owned(),
                    serde_json::json!({
                        "checked": r.checked,
                        "passed": r.passed(),
                        "failed": r.failed,
                        "examples": r.examples,
                    }),
                )
            })
            .collect();
        let counters: serde_json::Map<String, serde_json::Value> = self
            .counters
            .iter()
            .map(|(k, v)| ((*k).to_owned(), serde_json::json!(v)))
            .collect();
        let vo = Percentiles::of(&self.vo_durations_ms).map(|p| {
            serde_json::json!({
                "n": p.n, "min": p.min, "p50": p.p50, "p90": p.p90, "p99": p.p99, "max": p.max,
            })
        });
        serde_json::json!({
            "scope": self.scope,
            "results": results,
            "counters": counters,
            "vo_duration_ms": vo,
        })
    }
}

/// Min, median, 90th, 99th percentile and max of a list of durations, by the
/// lower nearest rank (index `(n - 1) * p / 100` of the sorted list).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Percentiles {
    /// Count.
    pub n: usize,
    /// Smallest.
    pub min: u64,
    /// 50th percentile.
    pub p50: u64,
    /// 90th percentile.
    pub p90: u64,
    /// 99th percentile.
    pub p99: u64,
    /// Largest.
    pub max: u64,
}

impl Percentiles {
    /// `None` for an empty list.
    #[must_use]
    pub fn of(values: &[u64]) -> Option<Self> {
        let mut sorted = values.to_vec();
        sorted.sort_unstable();
        let last = sorted.len().checked_sub(1)?;
        let at = |p: usize| sorted[last * p / 100];
        Some(Self {
            n: sorted.len(),
            min: sorted[0],
            p50: at(50),
            p90: at(90),
            p99: at(99),
            max: sorted[last],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_counts_and_caps_examples() {
        let mut r = ScopeReport::new("m");
        for i in 0..10 {
            r.record(DLG_PARSE, i % 2 == 0, || format!("bad {i}"));
        }
        let res = &r.results[DLG_PARSE];
        assert_eq!((res.checked, res.failed, res.passed()), (10, 5, 5));
        assert_eq!(res.examples.len(), MAX_EXAMPLES);
        assert_eq!(res.examples[0], "bad 1");
        r.pass_many(DLG_PARSE, 3);
        r.bulk(
            DLG_LINKS_IN_RANGE,
            4,
            2,
            ["a", "b", "c", "d", "e", "f", "g"].map(String::from),
        );
        assert_eq!(r.results[DLG_PARSE].checked, 13);
        assert_eq!(r.results[DLG_LINKS_IN_RANGE].examples.len(), MAX_EXAMPLES);
        assert_eq!(r.error_failures(), 7);
    }

    #[test]
    fn merge_sums_and_prefixes_examples_with_the_scope() {
        let mut a = ScopeReport::new("one");
        a.record(DLG_PARSE, false, || "x".into());
        a.count("dlg.files", 2);
        a.vo_durations_ms = vec![5, 1];
        let mut b = ScopeReport::new("two");
        b.record(DLG_PARSE, true, String::new);
        b.record(DLG_PARSE, false, || "y".into());
        b.count("dlg.files", 3);
        b.vo_durations_ms = vec![9];
        let mut total = ScopeReport::new("total");
        total.merge(&a);
        total.merge(&b);
        let r = &total.results[DLG_PARSE];
        assert_eq!((r.checked, r.failed), (3, 2));
        assert_eq!(r.examples, vec!["one/x", "two/y"]);
        assert_eq!(total.counters["dlg.files"], 5);
        assert_eq!(total.vo_durations_ms, vec![5, 1, 9]);
    }

    #[test]
    fn percentiles_use_the_lower_nearest_rank() {
        assert_eq!(Percentiles::of(&[]), None);
        let p = Percentiles::of(&[10, 40, 20, 30, 50]).unwrap();
        assert_eq!(
            (p.n, p.min, p.p50, p.p90, p.p99, p.max),
            (5, 10, 30, 40, 40, 50)
        );
        let one = Percentiles::of(&[7]).unwrap();
        assert_eq!((one.min, one.p50, one.max), (7, 7, 7));
    }

    #[test]
    fn table_lists_only_exercised_invariants_and_failure_examples() {
        let mut r = ScopeReport::new("m");
        r.pass_many(DLG_PARSE, 4);
        r.record(DLG_SCRIPTS_RESOLVE, false, || "d entry 1 -> gone".into());
        let t = r.render_table();
        assert!(t.contains("dlg.parse"));
        assert!(!t.contains("dlg.vo.resolve"));
        assert!(t.contains("dlg.scripts.resolve examples (1 failed):"));
        assert!(t.contains("d entry 1 -> gone"));
        let j = r.to_json();
        assert_eq!(j["results"]["dlg.parse"]["checked"], 4);
        assert_eq!(j["scope"], "m");
    }

    #[test]
    fn every_invariant_id_is_unique_and_described() {
        let mut ids: Vec<&str> = INVARIANTS.iter().map(|i| i.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), INVARIANTS.len());
        assert!(INVARIANTS.iter().all(|i| !i.description.is_empty()));
        assert!(info("dlg.parse").is_some() && info("nope").is_none());
    }
}
