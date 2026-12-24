// SPDX-License-Identifier: GPL-3.0-or-later

use cotoroid_protocol::{CoreCommand, EntityId, Query};
use serde::{Deserialize, Serialize};

/// Evaluated candidate score and ranking information.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CandidateScore {
    /// Graph node or action target description.
    pub target: String,
    /// Associated entity handle if resolved.
    pub entity_id: Option<EntityId>,
    /// Ranking score (lower distance / higher priority).
    pub score: i64,
    /// Explanatory details for candidate evaluation.
    pub detail: String,
}

/// Active goal or sub-goal description.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoalInfo {
    /// Category/kind of goal (e.g. "combat", "dialogue", "transition", "heal").
    pub kind: String,
    /// Graph node identifier of the destination/target if applicable.
    pub target_node: Option<String>,
    /// Entity handle if bound.
    pub entity_id: Option<EntityId>,
    /// Short summary of the goal.
    pub summary: String,
}

/// Chosen action selected by policy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChosenAction {
    /// Action name or intent description.
    pub name: String,
    /// Target graph node name if applicable.
    pub target_node: Option<String>,
    /// Target entity handle if applicable.
    pub entity_id: Option<EntityId>,
    /// Chosen command body (if emitting a command this tick).
    pub command: Option<CoreCommand>,
}

/// Structured explanation for a decision or transition of state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecisionReason {
    /// Distinct reason code (e.g. "hp_below_threshold", "hostile_in_sight").
    pub code: String,
    /// Human-readable explanation.
    pub explanation: String,
}

/// The decision produced by the policy.
#[derive(Debug, Clone, Default)]
pub struct Decision {
    /// Queries requested by the policy (processed in the same tick before stepping).
    pub queries: Vec<Query>,
    /// Commands to execute (at most 1 state-changing command).
    pub commands: Vec<CoreCommand>,
    /// Structured reasons for this decision.
    pub reasons: Vec<DecisionReason>,
    /// Evaluated candidates and their ranking/scores.
    pub candidates: Vec<CandidateScore>,
    /// Selected action.
    pub chosen_action: Option<ChosenAction>,
    /// Active goal info.
    pub goal: Option<GoalInfo>,
}
