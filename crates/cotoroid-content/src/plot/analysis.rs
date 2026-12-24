// SPDX-License-Identifier: GPL-3.0-or-later

//! The questions asked of the plot-route graph: which modules are reachable
//! from the start, which journal entries have a setter and which of those
//! are reachable, which globals are read without a writer. Every answer is
//! backed by node ids; [`Analysis::why_entry`] returns the chain that makes a
//! journal entry reachable.
//!
//! The invariants of `content check` (`plot.*`) are computed from here.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use super::model::{EdgeKind, NodeId, NodeKind, PlotGraph};
use super::reach::{
    Adjacency, ChainStep, ModuleGraph, Reachability, StartInfo, choose_start, closure_union,
    module_graph,
};
use crate::report::{
    PLOT_GLOBALS_READ_WRITTEN, PLOT_JOURNAL_END_REACHABLE, PLOT_JOURNAL_ENTRY_SETTER,
    PLOT_MODULES_REACHABLE, PLOT_TRANSITIONS_TARGET, ScopeReport,
};
use crate::script_effects::{ArgStatus, Coverage, DynReason, EffectKind};

/// Why a journal entry (or the end entries of a category) is not shown
/// reachable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum NotReached {
    /// A setter exists and its module is not reachable from the start.
    SetterInUnreachableModule,
    /// A setter exists, no reachable path leads to it, and no module's
    /// content runs it (a conversation nobody starts, an unused script).
    SetterUnattached,
    /// The only possible setters are calls with a non-constant tag or entry.
    SetterOnlyBehindDynamicArguments,
    /// No setter anywhere in the graph.
    NoSetterFound,
}

impl NotReached {
    /// One-line description.
    #[must_use]
    pub fn describe(self) -> &'static str {
        match self {
            Self::SetterInUnreachableModule => "setter in an unreachable module",
            Self::SetterUnattached => "setter in content that no module starts",
            Self::SetterOnlyBehindDynamicArguments => "setter only behind dynamic arguments",
            Self::NoSetterFound => "no setter found",
        }
    }

    /// Short stable name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::SetterInUnreachableModule => "setter-in-unreachable-module",
            Self::SetterUnattached => "setter-unattached",
            Self::SetterOnlyBehindDynamicArguments => "setter-only-dynamic",
            Self::NoSetterFound => "no-setter",
        }
    }
}

/// The state of one journal entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryReport {
    /// The entry node.
    pub node: NodeId,
    /// The entry id.
    pub id: u32,
    /// The entry completes the quest.
    pub end: bool,
    /// Sources with a constant setter edge into the entry.
    pub setters: Vec<NodeId>,
    /// A setter source is reached from the start.
    pub reached: bool,
    /// When not reached: why.
    pub why_not: Option<NotReached>,
}

/// The state of one journal category.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CategoryReport {
    /// The category node.
    pub node: NodeId,
    /// The tag.
    pub tag: String,
    /// Entries in file order.
    pub entries: Vec<EntryReport>,
}

impl CategoryReport {
    /// The category has an end entry.
    #[must_use]
    pub fn has_end(&self) -> bool {
        self.entries.iter().any(|e| e.end)
    }

    /// Some end entry is reached.
    #[must_use]
    pub fn end_reached(&self) -> bool {
        self.entries.iter().any(|e| e.end && e.reached)
    }

    /// The reason the end entries are not reached (the one with the most
    /// evidence of a setter), when none is.
    #[must_use]
    pub fn end_why_not(&self) -> Option<NotReached> {
        if !self.has_end() || self.end_reached() {
            return None;
        }
        self.entries
            .iter()
            .filter(|e| e.end)
            .filter_map(|e| e.why_not)
            .min()
    }
}

/// Readers and writers of one global.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlobalReport {
    /// The global node.
    pub node: NodeId,
    /// The lowercase name.
    pub name: String,
    /// Scripts that read it.
    pub readers: BTreeSet<NodeId>,
    /// Scripts that write it (any value).
    pub writers: BTreeSet<NodeId>,
    /// A writer is reached from the start.
    pub writer_reached: bool,
    /// The content's table declares the name.
    pub declared: bool,
}

/// Everything computed from a graph for one start.
#[derive(Debug, Clone)]
pub struct Analysis {
    /// The start module.
    pub start: StartInfo,
    /// Reachability from the start.
    pub reach: Reachability,
    /// Per module (lowercase name, present modules only): reached.
    pub modules: BTreeMap<String, bool>,
    /// Journal categories in file order.
    pub categories: Vec<CategoryReport>,
    /// Globals that are read or written, by name.
    pub globals: BTreeMap<String, GlobalReport>,
    /// Transitions whose target module is not in the install: `(source node,
    /// target)`.
    pub dangling_transitions: Vec<(NodeId, String)>,
    /// Transitions with an entry waypoint that the target module lacks.
    pub missing_entry_waypoints: Vec<(NodeId, String, String)>,
    /// Edge index.
    adj: Adjacency,
    /// The module-level structure.
    pub module_graph: ModuleGraph,
}

/// Run the analysis.
///
/// `from` names the start module; without it the start is derived from the
/// module graph (see [`choose_start`]).
///
/// # Errors
///
/// A message when the start cannot be chosen.
pub fn analyze(g: &PlotGraph, from: Option<&str>) -> Result<Analysis, String> {
    let adj = Adjacency::new(g);
    let mg = module_graph(g, &adj);
    let start = choose_start(g, &mg, from)?;
    let start_nodes: Vec<NodeId> = start
        .modules
        .iter()
        .filter_map(|m| g.modules.get(m).and_then(|i| i.node))
        .collect();
    let reach = Reachability::compute(g, &adj, &start_nodes);

    let modules: BTreeMap<String, bool> = g
        .modules
        .iter()
        .filter(|(_, i)| i.present)
        .map(|(n, i)| (n.clone(), i.node.is_some_and(|id| reach.is_reached(id))))
        .collect();
    let unreachable_modules: Vec<NodeId> = g
        .modules
        .iter()
        .filter(|(n, i)| i.present && modules.get(*n) == Some(&false))
        .filter_map(|(_, i)| i.node)
        .collect();
    let in_unreachable = closure_union(g, &adj, &unreachable_modules);

    // Setters per journal entry (constant edges only).
    let mut setters: BTreeMap<NodeId, Vec<NodeId>> = BTreeMap::new();
    for e in adj.edges() {
        if e.kind == EdgeKind::SetsJournal && g.kind(e.to) == NodeKind::JournalEntry {
            setters.entry(e.to).or_default().push(e.from);
        }
    }
    let categories: Vec<CategoryReport> = g
        .journal
        .iter()
        .map(|c| {
            let lc = c.tag.to_ascii_lowercase();
            let dynamic_for = |id: u32| {
                g.dynamic_journal.iter().any(|d| {
                    d.tag.as_deref().is_none_or(|t| t == lc.as_str())
                        && d.entries.as_ref().is_none_or(|ids| ids.contains(&id))
                })
            };
            let entries = c
                .entries
                .iter()
                .map(|e| {
                    let srcs = setters.get(&e.node).cloned().unwrap_or_default();
                    let reached = reach.is_reached(e.node);
                    let why_not = if reached {
                        None
                    } else if !srcs.is_empty() {
                        if srcs.iter().any(|s| in_unreachable[s.index()]) {
                            Some(NotReached::SetterInUnreachableModule)
                        } else {
                            Some(NotReached::SetterUnattached)
                        }
                    } else if dynamic_for(e.id) {
                        Some(NotReached::SetterOnlyBehindDynamicArguments)
                    } else {
                        Some(NotReached::NoSetterFound)
                    };
                    EntryReport {
                        node: e.node,
                        id: e.id,
                        end: e.end,
                        setters: srcs,
                        reached,
                        why_not,
                    }
                })
                .collect();
            CategoryReport {
                node: c.node,
                tag: c.tag.clone(),
                entries,
            }
        })
        .collect();

    // Globals: readers and writers.
    let mut value_of: BTreeMap<NodeId, NodeId> = BTreeMap::new();
    for e in adj.edges() {
        if e.kind == EdgeKind::ValueOf {
            value_of.insert(e.from, e.to);
        }
    }
    let mut globals: BTreeMap<String, GlobalReport> = BTreeMap::new();
    for n in g.node_ids().filter(|n| g.kind(*n) == NodeKind::Global) {
        let name = g.attr(n, "name").unwrap_or_default().to_owned();
        globals.insert(
            name.clone(),
            GlobalReport {
                node: n,
                declared: g.declared_globals.contains(&name),
                name,
                readers: BTreeSet::new(),
                writers: BTreeSet::new(),
                writer_reached: false,
            },
        );
    }
    let by_node: BTreeMap<NodeId, String> = globals
        .iter()
        .map(|(name, r)| (r.node, name.clone()))
        .collect();
    for e in adj.edges() {
        let global = match g.kind(e.to) {
            NodeKind::Global => e.to,
            NodeKind::GlobalValue => match value_of.get(&e.to) {
                Some(g) => *g,
                None => continue,
            },
            _ => continue,
        };
        let Some(name) = by_node.get(&global) else {
            continue;
        };
        let Some(r) = globals.get_mut(name) else {
            continue;
        };
        match e.kind {
            EdgeKind::ReadsGlobal => {
                r.readers.insert(e.from);
            }
            EdgeKind::WritesGlobal => {
                r.writers.insert(e.from);
                if reach.is_reached(e.from) {
                    r.writer_reached = true;
                }
            }
            _ => {}
        }
    }

    // Transitions.
    let mut dangling = Vec::new();
    let mut missing_wp = Vec::new();
    let mut seen: BTreeSet<(NodeId, String)> = BTreeSet::new();
    for t in &g.transitions {
        if !seen.insert((t.source, t.target.clone())) {
            continue;
        }
        match g.modules.get(&t.target) {
            Some(info) if info.present => {
                if !t.entry.is_empty() && !info.waypoints.contains(&t.entry) {
                    missing_wp.push((t.source, t.target.clone(), t.entry.clone()));
                }
            }
            _ => dangling.push((t.source, t.target.clone())),
        }
    }

    Ok(Analysis {
        start,
        reach,
        modules,
        categories,
        globals,
        dangling_transitions: dangling,
        missing_entry_waypoints: missing_wp,
        adj,
        module_graph: mg,
    })
}

impl Analysis {
    /// The category with this tag (exact, then ignoring case) and its entry.
    #[must_use]
    pub fn find_entry(&self, tag: &str, id: u32) -> Option<(&CategoryReport, &EntryReport)> {
        let cat = self.categories.iter().find(|c| c.tag == tag).or_else(|| {
            self.categories
                .iter()
                .find(|c| c.tag.eq_ignore_ascii_case(tag))
        })?;
        let e = cat.entries.iter().find(|e| e.id == id)?;
        Some((cat, e))
    }

    /// The evidence chain that makes `node` reachable from the start.
    #[must_use]
    pub fn chain(&self, node: NodeId) -> Vec<ChainStep> {
        self.reach.chain(&self.adj, node)
    }

    /// The edge index (for tools that walk the graph).
    #[must_use]
    pub fn adjacency(&self) -> &Adjacency {
        &self.adj
    }

    /// Render the chain to an entry as one line per step (ids only).
    ///
    /// # Errors
    ///
    /// A message if the entry does not exist.
    pub fn why_entry(&self, g: &PlotGraph, tag: &str, id: u32) -> Result<String, String> {
        let (cat, e) = self
            .find_entry(tag, id)
            .ok_or_else(|| format!("no journal entry `{tag}` {id}"))?;
        let mut out = String::new();
        let _ = writeln!(
            out,
            "{} {}{}: start {} ({})",
            g.name(cat.node),
            e.id,
            if e.end { " [end]" } else { "" },
            self.start.modules.join(", "),
            self.start.how
        );
        if e.reached {
            let chain = self.chain(e.node);
            let _ = writeln!(out, "reachable in {} steps:", chain.len());
            if let Some(first) = chain.first() {
                let _ = writeln!(out, "  {}", g.name(first.from));
            }
            for s in chain {
                let label = if s.label.is_empty() {
                    String::new()
                } else {
                    format!(" [{}]", s.label)
                };
                let _ = writeln!(out, "  --{}{}--> {}", s.kind.name(), label, g.name(s.to));
            }
        } else {
            let why = e.why_not.map_or("unknown", NotReached::describe);
            let _ = writeln!(out, "not reached: {why}");
            for s in e.setters.iter().take(10) {
                let _ = writeln!(out, "  setter {}", g.name(*s));
            }
            if e.setters.len() > 10 {
                let _ = writeln!(out, "  ... {} more", e.setters.len() - 10);
            }
        }
        Ok(out)
    }

    /// The `plot.*` invariants as a scope report.
    #[must_use]
    pub fn invariants(&self, g: &PlotGraph) -> ScopeReport {
        let mut rep = ScopeReport::new("(plot)");
        for c in self.categories.iter().filter(|c| c.has_end()) {
            let why = c.end_why_not().map_or("", NotReached::name);
            rep.record(PLOT_JOURNAL_END_REACHABLE, c.end_reached(), || {
                format!("{} ({why})", c.tag)
            });
        }
        for c in &self.categories {
            for e in &c.entries {
                rep.record(PLOT_JOURNAL_ENTRY_SETTER, !e.setters.is_empty(), || {
                    format!("{} {}", c.tag, e.id)
                });
            }
        }
        for (m, reached) in &self.modules {
            rep.record(PLOT_MODULES_REACHABLE, *reached, || m.clone());
        }
        for r in self.globals.values().filter(|r| !r.readers.is_empty()) {
            rep.record(PLOT_GLOBALS_READ_WRITTEN, !r.writers.is_empty(), || {
                r.name.clone()
            });
        }
        let total_transitions = {
            let mut s: BTreeSet<(NodeId, &str)> = BTreeSet::new();
            for t in &g.transitions {
                s.insert((t.source, t.target.as_str()));
            }
            s.len() as u64
        };
        let names: Vec<String> = self
            .dangling_transitions
            .iter()
            .map(|(s, t)| format!("{} -> {t}", g.name(*s)))
            .collect();
        rep.bulk(
            PLOT_TRANSITIONS_TARGET,
            total_transitions,
            self.dangling_transitions.len() as u64,
            names,
        );
        rep.count("plot.start_roots", self.start.roots.len() as u64);
        rep.count(
            "plot.transitions.entry_waypoint_missing",
            self.missing_entry_waypoints.len() as u64,
        );
        for (name, n) in &g.counters {
            rep.count(name, *n);
        }
        rep
    }

    /// Counts for the summary.
    #[must_use]
    pub fn summary(&self, g: &PlotGraph) -> PlotSummary {
        let end_entries: u64 = self
            .categories
            .iter()
            .flat_map(|c| &c.entries)
            .filter(|e| e.end)
            .count() as u64;
        let end_reached: u64 = self
            .categories
            .iter()
            .flat_map(|c| &c.entries)
            .filter(|e| e.end && e.reached)
            .count() as u64;
        let cats_with_end = self.categories.iter().filter(|c| c.has_end()).count() as u64;
        let cats_reached = self
            .categories
            .iter()
            .filter(|c| c.has_end() && c.end_reached())
            .count() as u64;
        let mut unreached = Vec::new();
        let mut reasons: BTreeMap<NotReached, u64> = BTreeMap::new();
        for c in self
            .categories
            .iter()
            .filter(|c| c.has_end() && !c.end_reached())
        {
            let why = c.end_why_not().unwrap_or(NotReached::NoSetterFound);
            *reasons.entry(why).or_default() += 1;
            unreached.push(UnreachedCategory {
                tag: c.tag.clone(),
                end_ids: c.entries.iter().filter(|e| e.end).map(|e| e.id).collect(),
                why,
            });
        }
        let all_entries: u64 = self.categories.iter().map(|c| c.entries.len() as u64).sum();
        let entries_with_setter: u64 = self
            .categories
            .iter()
            .flat_map(|c| &c.entries)
            .filter(|e| !e.setters.is_empty())
            .count() as u64;
        let entries_reached: u64 = self
            .categories
            .iter()
            .flat_map(|c| &c.entries)
            .filter(|e| e.reached)
            .count() as u64;
        let read: Vec<&GlobalReport> = self
            .globals
            .values()
            .filter(|r| !r.readers.is_empty())
            .collect();
        PlotSummary {
            profile: g.profile.clone(),
            fingerprint: g.fingerprint.clone(),
            start: self.start.clone(),
            nodes: g.nodes_by_kind(),
            edges: g.edges_by_kind(),
            modules_total: self.modules.len() as u64,
            modules_reachable: self.modules.values().filter(|r| **r).count() as u64,
            unreachable_modules: self
                .modules
                .iter()
                .filter(|(_, r)| !**r)
                .map(|(m, _)| m.clone())
                .collect(),
            categories: self.categories.len() as u64,
            categories_with_end: cats_with_end,
            categories_end_reached: cats_reached,
            end_entries,
            end_entries_reached: end_reached,
            entries: all_entries,
            entries_with_setter,
            entries_reached,
            unreached,
            reasons,
            globals_read: read.len() as u64,
            globals_read_unwritten: read.iter().filter(|r| r.writers.is_empty()).count() as u64,
            globals_read_unwritten_declared: read
                .iter()
                .filter(|r| r.writers.is_empty() && r.declared)
                .count() as u64,
            globals_written_unread: self
                .globals
                .values()
                .filter(|r| r.readers.is_empty() && !r.writers.is_empty())
                .count() as u64,
            globals_read_unwritten_names: read
                .iter()
                .filter(|r| r.writers.is_empty())
                .map(|r| r.name.clone())
                .collect(),
            dangling_transitions: self.dangling_transitions.len() as u64,
            transitions: {
                let mut s: BTreeSet<(NodeId, &str)> = BTreeSet::new();
                for t in &g.transitions {
                    s.insert((t.source, t.target.as_str()));
                }
                s.len() as u64
            },
            coverage: g.coverage.clone(),
            counters: g.counters.clone(),
        }
    }
}

/// A category whose end entries are not shown reachable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnreachedCategory {
    /// The tag.
    pub tag: String,
    /// Ids of the end entries.
    pub end_ids: Vec<u32>,
    /// The reason.
    pub why: NotReached,
}

/// Counts of an analysis, for the text report and the JSON export.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlotSummary {
    /// The profile id.
    pub profile: String,
    /// The `nwscript.nss` fingerprint (hex).
    pub fingerprint: String,
    /// The start module.
    pub start: StartInfo,
    /// Nodes by kind.
    pub nodes: BTreeMap<NodeKind, usize>,
    /// Edges by kind.
    pub edges: BTreeMap<EdgeKind, usize>,
    /// Present modules.
    pub modules_total: u64,
    /// Present modules reached from the start.
    pub modules_reachable: u64,
    /// Present modules not reached, sorted.
    pub unreachable_modules: Vec<String>,
    /// Journal categories.
    pub categories: u64,
    /// Categories with at least one end entry.
    pub categories_with_end: u64,
    /// Of those, with an end entry reached.
    pub categories_end_reached: u64,
    /// End entries in the journal.
    pub end_entries: u64,
    /// End entries reached.
    pub end_entries_reached: u64,
    /// All entries.
    pub entries: u64,
    /// Entries with a constant setter anywhere.
    pub entries_with_setter: u64,
    /// Entries reached.
    pub entries_reached: u64,
    /// Categories with end entries and none reached.
    pub unreached: Vec<UnreachedCategory>,
    /// Those categories by reason.
    pub reasons: BTreeMap<NotReached, u64>,
    /// Globals read by some script.
    pub globals_read: u64,
    /// Of those, with no writer.
    pub globals_read_unwritten: u64,
    /// Of those, declared by the content's global table.
    pub globals_read_unwritten_declared: u64,
    /// Globals written and never read.
    pub globals_written_unread: u64,
    /// Names of the globals read and never written, sorted.
    pub globals_read_unwritten_names: Vec<String>,
    /// Distinct `(source, target)` module transitions.
    pub transitions: u64,
    /// Of those, to a module that is not in the install.
    pub dangling_transitions: u64,
    /// Constant-argument coverage.
    pub coverage: Coverage,
    /// Build counters.
    pub counters: BTreeMap<&'static str, u64>,
}

impl PlotSummary {
    /// The text report.
    #[must_use]
    pub fn render(&self) -> String {
        let mut o = String::new();
        let _ = writeln!(
            o,
            "plot: profile {}   nwscript {}",
            self.profile,
            self.fingerprint.get(..8).unwrap_or(&self.fingerprint)
        );
        let _ = writeln!(
            o,
            "start: {} ({}); roots: {}",
            self.start.modules.join(", "),
            self.start.how,
            if self.start.roots.is_empty() {
                "none".to_owned()
            } else {
                self.start
                    .roots
                    .iter()
                    .map(|(n, k)| format!("{n} ({k})"))
                    .collect::<Vec<_>>()
                    .join(", ")
            }
        );
        let _ = writeln!(o, "\nnodes:");
        for (k, n) in &self.nodes {
            let _ = writeln!(o, "  {:<18} {n:>8}", k.name());
        }
        let _ = writeln!(o, "edges:");
        for (k, n) in &self.edges {
            let _ = writeln!(o, "  {:<18} {n:>8}", k.name());
        }
        let _ = writeln!(
            o,
            "\nmodules: {} reachable of {} ({} transitions, {} to a module not in the install)",
            self.modules_reachable, self.modules_total, self.transitions, self.dangling_transitions
        );
        let _ = writeln!(
            o,
            "journal: {} categories ({} with an end entry), {} entries",
            self.categories, self.categories_with_end, self.entries
        );
        let _ = writeln!(
            o,
            "  quest end states reachable: {} of {} end entries; categories with an end reached: {} of {}",
            self.end_entries_reached,
            self.end_entries,
            self.categories_end_reached,
            self.categories_with_end
        );
        let _ = writeln!(
            o,
            "  entries with a setter: {} of {}; reached: {}",
            self.entries_with_setter, self.entries, self.entries_reached
        );
        if !self.unreached.is_empty() {
            let _ = writeln!(o, "  categories whose end entries are not shown reachable:");
            for c in &self.unreached {
                let ids: Vec<String> = c.end_ids.iter().map(u32::to_string).collect();
                let _ = writeln!(
                    o,
                    "    {} (end {}): {}",
                    c.tag,
                    ids.join(","),
                    c.why.describe()
                );
            }
        }
        let _ = writeln!(
            o,
            "globals: {} read, {} of them never written ({} declared by the global table); {} written and never read",
            self.globals_read,
            self.globals_read_unwritten,
            self.globals_read_unwritten_declared,
            self.globals_written_unread
        );
        let c = &self.coverage;
        let _ = writeln!(
            o,
            "\nscripts analysed: {} ({} ACTION calls, {} subroutines with unknown depth)",
            c.scripts, c.action_calls, c.opaque_subroutines
        );
        let _ = writeln!(
            o,
            "routine-of-interest call sites: {}  constant {}  constant-set {}  partial {}  dynamic {}",
            c.sites(),
            c.total(ArgStatus::Constant),
            c.total(ArgStatus::ConstantSet),
            c.total(ArgStatus::Partial),
            c.total(ArgStatus::Dynamic)
        );
        if let (Some(f), Some(k)) = (c.constant_fraction(), c.known_fraction()) {
            let _ = writeln!(
                o,
                "  all arguments constant: {:.2}%   fully known (constants or sets): {:.2}%",
                f * 100.0,
                k * 100.0
            );
        }
        if let (Some(f), Some(k)) = (c.key_constant_fraction(), c.key_known_fraction()) {
            let _ = writeln!(
                o,
                "  key arguments (what the call refers to) constant: {:.2}%   known: {:.2}%",
                f * 100.0,
                k * 100.0
            );
        }
        let kinds: [EffectKind; 27] = [
            EffectKind::GlobalRead,
            EffectKind::GlobalWrite,
            EffectKind::JournalAdd,
            EffectKind::JournalRemove,
            EffectKind::JournalGet,
            EffectKind::StartModule,
            EffectKind::ExecuteScript,
            EffectKind::CreateObject,
            EffectKind::GivePlotXp,
            EffectKind::LocalRead,
            EffectKind::LocalWrite,
            EffectKind::StartDialogue,
            EffectKind::ItemHeld,
            EffectKind::ItemInSlot,
            EffectKind::Attack,
            EffectKind::OpenStore,
            EffectKind::ChangeFaction,
            EffectKind::OpensGalaxyMap,
            EffectKind::OpensUpgradeScreen,
            EffectKind::Heal,
            EffectKind::Unlock,
            EffectKind::Damage,
            EffectKind::ShapeSearch,
            EffectKind::Destroy,
            EffectKind::SkillRead,
            EffectKind::Influence,
            EffectKind::Alignment,
        ];
        let _ = writeln!(
            o,
            "  {:<16} {:>8} {:>9} {:>9} {:>8} {:>8}   {:>9} {:>9}",
            "kind",
            "sites",
            "constant",
            "const-set",
            "partial",
            "dynamic",
            "key-const",
            "key-known"
        );
        for k in kinds {
            let Some(m) = c.by_kind.get(&k) else { continue };
            let get = |s: ArgStatus| m.get(&s).copied().unwrap_or(0);
            let key = c.key_by_kind.get(&k);
            let kget = |s: ArgStatus| key.and_then(|m| m.get(&s)).copied().unwrap_or(0);
            let _ = writeln!(
                o,
                "  {:<16} {:>8} {:>9} {:>9} {:>8} {:>8}   {:>9} {:>9}",
                k.name(),
                m.values().sum::<u64>(),
                get(ArgStatus::Constant),
                get(ArgStatus::ConstantSet),
                get(ArgStatus::Partial),
                get(ArgStatus::Dynamic),
                kget(ArgStatus::Constant),
                kget(ArgStatus::Constant) + kget(ArgStatus::ConstantSet)
            );
        }
        let _ = writeln!(
            o,
            "  joins reached at two stack depths (first arrival used): {}",
            c.depth_conflicts
        );
        if !c.opaque_reasons.is_empty() {
            let parts: Vec<String> = c
                .opaque_reasons
                .iter()
                .map(|(r, n)| format!("{r} {n}"))
                .collect();
            let _ = writeln!(
                o,
                "  subroutines with unknown depth, by reason: {}",
                parts.join(", ")
            );
        }
        if !c.reasons.is_empty() {
            let parts: Vec<String> = c
                .reasons
                .iter()
                .map(|(r, n): (&DynReason, &u64)| format!("{} {n}", r.name()))
                .collect();
            let _ = writeln!(o, "  arguments not known, by reason: {}", parts.join(", "));
        }
        let _ = writeln!(o, "\ncounters:");
        for (k, n) in &self.counters {
            let _ = writeln!(o, "  {k:<36} {n}");
        }
        o
    }

    /// JSON of the summary (counts, tags, ids, resrefs; no text).
    #[must_use]
    pub fn to_json(&self) -> serde_json::Value {
        let c = &self.coverage;
        let by_kind: serde_json::Map<String, serde_json::Value> = c
            .by_kind
            .iter()
            .map(|(k, m)| {
                let inner: serde_json::Map<String, serde_json::Value> = m
                    .iter()
                    .map(|(s, n)| (s.name().to_owned(), serde_json::json!(n)))
                    .collect();
                (k.name().to_owned(), serde_json::Value::Object(inner))
            })
            .collect();
        serde_json::json!({
            "profile": self.profile,
            "fingerprint": self.fingerprint,
            "start": { "modules": self.start.modules, "how": self.start.how, "roots": self.start.roots.iter().map(|(n, k)| serde_json::json!({"module": n, "reaches": k})).collect::<Vec<_>>() },
            "nodes": self.nodes.iter().map(|(k, n)| (k.name().to_owned(), serde_json::json!(n))).collect::<serde_json::Map<_, _>>(),
            "edges": self.edges.iter().map(|(k, n)| (k.name().to_owned(), serde_json::json!(n))).collect::<serde_json::Map<_, _>>(),
            "modules": { "total": self.modules_total, "reachable": self.modules_reachable, "unreachable": self.unreachable_modules },
            "transitions": { "total": self.transitions, "dangling": self.dangling_transitions },
            "journal": {
                "categories": self.categories,
                "categories_with_end": self.categories_with_end,
                "categories_end_reached": self.categories_end_reached,
                "end_entries": self.end_entries,
                "end_entries_reached": self.end_entries_reached,
                "entries": self.entries,
                "entries_with_setter": self.entries_with_setter,
                "entries_reached": self.entries_reached,
                "unreached": self.unreached.iter().map(|u| serde_json::json!({
                    "tag": u.tag, "end_ids": u.end_ids, "why": u.why.name(),
                })).collect::<Vec<_>>(),
            },
            "globals": {
                "read": self.globals_read,
                "read_unwritten": self.globals_read_unwritten,
                "read_unwritten_declared": self.globals_read_unwritten_declared,
                "written_unread": self.globals_written_unread,
                "read_unwritten_names": self.globals_read_unwritten_names,
            },
            "coverage": {
                "scripts": c.scripts,
                "action_calls": c.action_calls,
                "opaque_subroutines": c.opaque_subroutines,
                "sites": c.sites(),
                "constant": c.total(ArgStatus::Constant),
                "constant_set": c.total(ArgStatus::ConstantSet),
                "partial": c.total(ArgStatus::Partial),
                "dynamic": c.total(ArgStatus::Dynamic),
                "key_constant": c.key_total(ArgStatus::Constant),
                "key_constant_set": c.key_total(ArgStatus::ConstantSet),
                "key_partial": c.key_total(ArgStatus::Partial),
                "key_dynamic": c.key_total(ArgStatus::Dynamic),
                "depth_conflicts": c.depth_conflicts,
                "by_kind": by_kind,
                "reasons": c.reasons.iter().map(|(r, n)| (r.name().to_owned(), serde_json::json!(n))).collect::<serde_json::Map<_, _>>(),
            },
            "counters": self.counters.iter().map(|(k, n)| ((*k).to_owned(), serde_json::json!(n))).collect::<serde_json::Map<_, _>>(),
        })
    }
}
