// SPDX-License-Identifier: GPL-3.0-or-later

//! `cotoroid-playtest`: Headless deterministic playtest bot, runner adapter,
//! recording writer, and replay verifier.

pub mod binding;
pub mod compare;
pub mod decision;
pub mod error;
pub mod evidence;
pub mod fingerprint;
pub mod goals;
pub mod ledger;
pub mod observation;
pub mod plan;
pub mod policy;
pub mod recording;
pub mod replay;
pub mod route_policy;
pub mod runner;
pub mod scenario;
pub mod sweep;
pub mod why;

pub use binding::EntityBinder;
pub use compare::{EntriesDiff, SeedDiff, SweepComparison, compare_sweeps};
pub use decision::{CandidateScore, ChosenAction, Decision, DecisionReason, GoalInfo};
pub use error::PlaytestError;
pub use evidence::{
    CycleVerdict, CycleWatch, EVENT_RING_CAPACITY, EntryTick, EventRing, FinalEvidence,
    MemberFinal, MemberSheet, Milestone, PartyRead, read_final, read_party,
};
pub use fingerprint::{
    FP_PROFILE, FP_START_MODULE_RESOURCES, FP_WORLD_CONTENT, content_fingerprints,
    resource_reads_digest, verify_content_fingerprints,
};
pub use goals::{
    GoalCheck, GoalFacts, GoalHint, GoalPlan, GoalProgress, GoalReached, GoalSummary,
    Milestone as GoalMilestone, MilestoneKind,
};
pub use observation::Observation;
pub use plan::{
    PlanError, PlanLine, PlanStart, RoundRow, SeedOutcome, check_recording_names, parse_plan,
    render_round,
};
pub use policy::Policy;
pub use recording::{
    CheckpointRecord, CommandRecord, DecisionRecord, POLICY_VERSION, PlaytestReport,
    RECORDING_FORMAT_VERSION, RecordingHeader, RecordingWriter, TerminalOutcome, detect_build_info,
    resolve_run_dir, validate_run_name,
};
pub use replay::{
    PlaytestReplayer, TickRange, dense_diagnose_divergence, event_lines, format_event_line,
    load_recorded_checkpoints, load_recorded_commands, load_recording_header,
};
pub use route_policy::{
    RoutePolicy, granted_force_class, module_area, planet_of_module, planet_to_pick, planned_level,
    trigger_stand_point,
};
pub use runner::{PlaytestRunner, checkpoint_due, compute_checkpoint_digest, is_state_changing};
pub use scenario::{BuildPlan, ScenarioConfig, StartKind};
pub use sweep::read_final_evidence;
pub use sweep::{
    MAX_SWEEP_SEEDS, REPLAY_OK, SWEEP_DIR, SeedRange, SweepPlan, SweepRow, SweepSettings,
    SweepSummary, SweepTotals, final_digest, plan_sweep, seed_run_name,
};
