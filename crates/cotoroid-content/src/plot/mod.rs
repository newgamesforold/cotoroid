// SPDX-License-Identifier: GPL-3.0-or-later

//! The plot-route graph (T2): how the plot can advance through quests,
//! conversations, global variables and module transitions, built statically
//! from an installed profile (`specs/plot-graph.md`, `docs/PLAN.md` section 6).
//!
//! * [`model`] is the graph.
//! * [`build`] builds it from the resource stacks of every module.
//! * [`reach`] searches it from the start module.
//! * [`analysis`] asks the questions and renders the `plot.*` invariants.
//! * [`export`] writes the graph as JSON (to `private/logs/` only).

pub mod analysis;
pub mod build;
pub mod export;
pub mod model;
pub mod reach;

use cotoroid_ncs::ActionRegistry;
use cotoroid_resources::{ResRef, ResourceKey, ResourceType};

pub use analysis::{
    Analysis, CategoryReport, EntryReport, GlobalReport, NotReached, PlotSummary, UnreachedCategory,
};
pub use build::{ModuleSwitch, build_graph};
pub use model::{
    CHAIN_LEVELS, ConditionChain, Edge, EdgeKind, NodeId, NodeKind, PLOT_PART_COST, PlotGraph,
    ReplyEffects, UpgradePart,
};
pub use reach::{Adjacency, ChainStep, Reachability, StartInfo};

use crate::profile::ContentError;

/// A graph with its analysis and summary.
#[derive(Debug, Clone)]
pub struct PlotRun {
    /// The graph.
    pub graph: PlotGraph,
    /// The analysis from the chosen start.
    pub analysis: Analysis,
    /// Counts for display.
    pub summary: PlotSummary,
}

/// The action registry of the profile: the winner of `nwscript.nss` with no
/// module loaded (ADR-0009).
///
/// # Errors
///
/// [`ContentError::Plot`] if the file is missing or does not parse, or a
/// stack error.
pub fn load_registry(src: &mut dyn ModuleSwitch) -> Result<ActionRegistry, ContentError> {
    src.enter(None)?;
    let key = ResRef::new(build::NWSCRIPT)
        .map(|r| ResourceKey::new(r, ResourceType::Nss))
        .map_err(|e| ContentError::Plot(e.to_string()))?;
    let bytes = src
        .manager()
        .resolve(&key)?
        .map(|r| r.bytes)
        .ok_or_else(|| ContentError::Plot("nwscript.nss is not in the resource stack".into()))?;
    ActionRegistry::from_nss_bytes(&bytes)
        .map_err(|e| ContentError::Plot(format!("nwscript.nss does not parse: {e}")))
}

/// Build the graph of an install and analyse it.
///
/// `from` names the start module; without it the start is derived from the
/// module graph.
///
/// # Errors
///
/// A [`ContentError`] if the registry cannot be built, the stacks fail, or
/// the start cannot be chosen.
pub fn run_plot(
    src: &mut dyn ModuleSwitch,
    profile: &str,
    from: Option<&str>,
) -> Result<PlotRun, ContentError> {
    let registry = load_registry(src)?;
    let graph = build_graph(src, &registry, profile)?;
    let analysis = analysis::analyze(&graph, from).map_err(ContentError::Plot)?;
    let summary = analysis.summary(&graph);
    Ok(PlotRun {
        graph,
        analysis,
        summary,
    })
}
