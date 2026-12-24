// SPDX-License-Identifier: GPL-3.0-or-later

//! Scripts in the world: the scheduler, object events, action queues and the
//! world-dependent engine actions (ADR-0012, `specs/scheduler.md`).
//!
//! A module world loaded with scripts enabled carries a [`ScriptState`]:
//! the profile's engine-action registry with the core's handlers bound by
//! name and signature (ADR-0009), the programs its event hooks name, and the
//! script-side state of every object (tag, hooks, locals, action queue,
//! flags), the globals, and one queue of due work.
//!
//! # The tick (ADR-0012 section 3)
//!
//! [`World::step`](crate::World::step) runs, in this order:
//!
//! 1. the frontend's commands, in order;
//! 2. the **action phase**: every entity with queued actions, in handle
//!    order, advances its front action by one step (`ActionDoCommand` runs
//!    its continuation here);
//! 3. **movement**: every moving entity, in handle order; then, every 60th
//!    tick, **perception** (ADR-0024): each change of what a creature hears or
//!    sees queues its `OnPerception` hook due now;
//! 4. **triggers**: every trigger and encounter polygon, in handle order,
//!    against every creature and the player, in handle order; crossings queue
//!    `OnEnter`/`OnExit` for this tick;
//! 5. the **script phase**: queued jobs due at or before this tick run in
//!    `(due tick, sequence)` order, including jobs they queue for this tick,
//!    until the queue has none left or the per-tick budget is spent;
//! 6. the **dialogue phase** (ADR-0018, `crate::dialogue`): the conversation
//!    in progress, then a start requested during the tick.
//!
//! Nothing here reads a clock, iterates a hash container or draws an
//! unseeded random number.

mod actions;
pub(crate) mod ai_routines;
pub mod animation;
mod audit_routines;
mod combat_routines;
mod constants;
mod craft_routines;
mod dialogue_param_routines;
pub mod duel;
mod effect_routines;
mod engine;
mod env;
mod execute;
mod faction_routines;
mod follow_object;
mod follow_owner;
mod force_form_routines;
mod galaxy_routines;
mod host;
mod install;
mod interact_routines;
mod item_hook_routines;
mod item_routines;
mod k2_ai_routines;
mod k2_batch_routines;
mod k2_world_routines;
mod levelup_routines;
mod loose_end_routines;
mod map_routines;
mod minigame_play_routines;
mod minigame_routines;
mod move_routines;
mod object_routines;
mod objects;
mod party_routines;
mod pazaak_routines;
mod perception_routines;
mod plain_routines;
mod power_routines;
mod presentation_routines;
mod puppet_routines;
mod random_walk;
pub mod read_trace;
pub(crate) mod reclaim;
mod remaining_routines;
mod routines;
mod scheduler;
mod shape_routines;
mod sheet;
mod skill_routines;
mod small_routines;
mod spawn_scan;
pub(crate) use spawn_scan::{ObjectTypes, SpawnScan, waypoint_names};
mod state;
mod stealth_routines;
mod store_routines;
mod swoop_routines;
mod transition_routines;
mod trap_routines;
mod upgrade_routines;
mod use_routines;

use std::collections::BTreeMap;

pub use engine::{EngineError, ScriptEngine};
pub use env::{CoreRng, CoreStructStore, LOG_CAPACITY, STRUCT_HANDLE_BASE, ScriptEnv, WALK_STREAM};
pub use execute::{ExecuteLoadReport, ExecuteStats, MAX_SCRIPT_NAME};
pub(crate) use execute::{close_over_execute, executed_closure};
pub use follow_object::FollowObject;
pub use follow_owner::FollowOwner;
pub(crate) use host::RunEnd;
pub(crate) use install::{
    EntitySeed, Inputs, ScriptContent, build_dialogues, install, make_spawn_template, seed_hooks,
    seed_state, static_forces_plot,
};
pub use install::{HookRecord, ScriptLoadReport, fired_hook, hook_owner};
pub use item_hook_routines::names as item_hook_routine_names;
pub use item_routines::names as item_routine_names;
pub use move_routines::{DEFAULT_FORCE_TIMEOUT_TICKS, force_ticks};
pub use objects::{
    decode as decode_object, decode_item as decode_item_object, encode as encode_object,
    encode_item as encode_item_object,
};
pub use random_walk::{
    ATTEMPTS as WALK_ATTEMPTS, HALF_RANGE_MM as WALK_HALF_RANGE_MM,
    PAUSE_TICKS as WALK_PAUSE_TICKS, RandomWalk,
};
pub(crate) use routines::{duration_arg, restore_action};
pub(crate) use scheduler::{delay_ticks, delay_ticks as delay_ticks_of};
pub use shape_routines::{Shape, in_shape};
pub use spawn_scan::SpawnLoadReport;
pub(crate) use state::shared_tables;
pub use state::{
    Action, Assault, EventData, EventValue, Globals, Interner, Iterators, Job, Locals,
    LocationValue, MoveGoal, ObjState, ObjectCursor, QueuedAction, QuickAct, ScriptState,
    SpawnTemplate, ZeroDelayChain, clear_keeps, steer_cancels,
};

/// The heartbeat period of everything but a creature: 6 s, 360 ticks at 60 Hz
/// (reone `include/reone/game/object/area.h` L42; ADR-0012 section 4).
/// A creature draws 3000..4199 ms each beat
/// ([`crate::World::heartbeat_period`]).
pub const HEARTBEAT_TICKS: u64 = 360;

/// Default instruction budget of one script run: the original engine's cap
/// (ADR-0012 amendment 43).
pub const DEFAULT_SCRIPT_INSTRUCTIONS: u64 = 131_071;

/// Default instruction budget of all script runs in one tick.
pub const DEFAULT_TICK_INSTRUCTIONS: u64 = 2_000_000;

/// Default limit on synchronously nested script runs (a script signalling
/// an event whose script signals another, ...).
pub const DEFAULT_MAX_NESTING: usize = 8;

/// How many zero-delay hops a chain of script work may take inside one tick
/// (ADR-0012 amendment 44). A job queued with no delay (`DelayCommand` with a
/// delay of 0 or less or not a number, `AssignCommand`, a hook queued for
/// the tick) from a run counts one hop more than that run; work queued
/// before the tick, and the heartbeats, count 0, and a synchronous nested
/// run (`SignalEvent`, `ExecuteScript`) counts as its caller. Script work
/// more than this many hops from the start of its chain is queued for the next
/// tick, where it counts 0 again; nothing is dropped. Not a setting: the
/// count lives only inside one script phase and saves are taken between
/// ticks.
pub const MAX_ZERO_DELAY_HOPS: u32 = 8;

fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// What a call of an unimplemented engine routine does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum ScriptMode {
    /// Scripts do not run.
    Off,
    /// The call returns its type's default, is counted, and emits
    /// `ScriptActionUnimplemented`.
    #[default]
    Fallback,
    /// As `Fallback`, then the script aborts (`unbound_action`).
    Strict,
}

/// Script settings of a world.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ScriptConfig {
    /// Unimplemented-routine behaviour, or off.
    pub mode: ScriptMode,
    /// Instruction budget of one run.
    pub script_instructions: u64,
    /// Instruction budget of all runs in one tick (checked between runs).
    pub tick_instructions: u64,
    /// Nesting limit for synchronous runs.
    pub max_nesting: usize,
}

impl Default for ScriptConfig {
    fn default() -> Self {
        Self {
            mode: ScriptMode::Fallback,
            script_instructions: DEFAULT_SCRIPT_INSTRUCTIONS,
            tick_instructions: DEFAULT_TICK_INSTRUCTIONS,
            max_nesting: DEFAULT_MAX_NESTING,
        }
    }
}

/// Counters of a scripted world (tooling; not part of the determinism hash,
/// which covers the events).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ScriptStats {
    /// Script runs (hooks and continuations).
    pub runs: u64,
    /// Runs that completed.
    pub completed: u64,
    /// Aborted runs by VM error kind.
    pub aborted: BTreeMap<String, u64>,
    /// First abort per (script, kind): the failing offset.
    pub abort_sites: BTreeMap<(String, String), Option<u32>>,
    /// Runs that hit the per-script budget.
    pub budget_exhausted: u64,
    /// Ticks whose per-tick budget ran out.
    pub tick_budget_hits: u64,
    /// Script jobs put off to the next tick by the zero-delay hop limit
    /// ([`MAX_ZERO_DELAY_HOPS`]). Left out of a save while 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub zero_delay_put_off: u64,
    /// Runs by source (`hook:<name>`, `delay`, `assign`, `do_command`).
    pub runs_by_source: BTreeMap<String, u64>,
    /// Continuations received, by routine kind (`delay`, `assign`,
    /// `do_command`).
    pub continuations_scheduled: BTreeMap<String, u64>,
    /// Continuations that ran.
    pub continuations_run: u64,
    /// Continuations (and queued events) dropped, by reason.
    pub continuations_dropped: BTreeMap<String, u64>,
    /// Calls of implemented routines.
    pub implemented_calls: u64,
    /// Calls of unimplemented routines (fallback).
    pub fallback_calls: u64,
    /// Implemented calls by routine name.
    pub implemented_by_routine: BTreeMap<String, u64>,
    /// Fallback calls by routine name.
    pub fallback_by_routine: BTreeMap<String, u64>,
    /// Calls answered by a world-free handler of `cotoroid-ncs` (a subset of
    /// `implemented_calls`).
    pub world_free_calls: u64,
    /// Actions refused because the object was not commandable.
    pub refused_uncommandable: u64,
    /// Animations started (`ActionPlayAnimation` at the front of a queue,
    /// `PlayAnimation`).
    pub animations_started: u64,
    /// Animation requests with a constant the tables do not know (the
    /// action failed at once), by constant.
    pub animations_unknown: BTreeMap<i32, u64>,
    /// Animations that needed a length the model did not supply
    /// (`UNAVAILABLE_ANIMATION_TICKS` was used).
    pub animation_length_unavailable: u64,
    /// Animation requests on an object that is not an entity.
    pub animation_no_entity: u64,
    /// Log entries dropped because the script log was full.
    pub log_dropped: u64,
    /// Tag lookups that matched only when case was ignored.
    pub tag_case_mismatches: u64,
    /// Local-boolean accesses past the game's last (ignored), by index.
    pub local_boolean_out_of_range: BTreeMap<i32, u64>,
    /// Local-number accesses past the game's last (ignored).
    pub local_number_out_of_range: u64,
    /// `SetLocalNumber` values outside `-128..=127` (stored wrapped).
    pub local_number_wrapped: u64,
    /// Local-number accesses at an index above the declared 0, by index.
    pub local_number_beyond_declared: BTreeMap<i32, u64>,
    /// `SetGlobalNumber` values outside `-128..=127` (stored wrapped).
    pub global_number_wrapped: u64,
    /// Movement actions that could not start (no path, not movable).
    pub moves_failed: u64,
    /// `MoveTo` actions that arrived within their range.
    pub moves_arrived: u64,
    /// `MoveTo` paths replaced before they ended (by a player command, a
    /// teleport, `ClearAllActions`, another move; ADR-0015 decision 2).
    pub moves_interrupted: u64,
    /// `MoveTo` paths that reached their planned goal outside the range of a
    /// goal object that moved meanwhile.
    pub moves_ended_out_of_range: u64,
    /// Queued actions cancelled by an accepted steer (ADR-0015 decision 3).
    pub actions_cancelled_by_steer: u64,
    /// Entities destroyed.
    pub destroyed: u64,
    /// Destroy requests refused (the player; already gone).
    pub destroy_refused: u64,
    /// Instructions of the longest run.
    pub max_run_instructions: u64,
    /// Instructions of the busiest tick.
    pub max_tick_instructions: u64,
    /// `ExecuteScript` and `GetRunScriptVar` counters (ADR-0012 amendment 4).
    pub execute: ExecuteStats,
}
