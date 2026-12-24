// SPDX-License-Identifier: GPL-3.0-or-later

use cotoroid_content::plot::PlotGraph;
use cotoroid_protocol::{CoreEvent, ModuleView, QueryResult, WorldSnapshot};

/// Owned observation consumed by the policy at a decision step.
#[derive(Debug)]
pub struct Observation<'a> {
    /// World state snapshot.
    pub snapshot: &'a WorldSnapshot,
    /// Ordered events from the preceding step.
    pub events: &'a [CoreEvent],
    /// Current module view (including descriptors of runtime-created entities).
    pub module: &'a ModuleView,
    /// Results of queries requested in previous rounds of this step.
    pub query_results: &'a [QueryResult],
    /// Read-only reference to the content-derived plot graph.
    pub graph: &'a PlotGraph,
}

/// Whether a conversation holds the party: every kind but a bark, which is
/// spoken over the world and leaves the player in control.
pub(crate) fn holds_party(dialogue: &cotoroid_protocol::DialogueView) -> bool {
    dialogue.kind != cotoroid_protocol::DialogueKind::Bark
}
