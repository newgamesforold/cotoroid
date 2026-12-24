// SPDX-License-Identifier: GPL-3.0-or-later

//! The core as the VM's [`Host`]: dispatch to bound handlers, the fallback
//! for unimplemented routines, and running one program on the world.

use std::sync::Arc;

use cotoroid_ncs::vm::{
    ActionCall, Continuation, Host, HostError, HostValue, Limits, Outcome, Program, ScriptContext,
    Value, Vm,
};
use cotoroid_protocol::{CoreEvent, DropReason, ScriptObject, ScriptOutcome, ScriptSource};

/// How a run ended, for callers that need its result (dialogue conditions).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RunEnd {
    /// The run was refused (nesting limit, tick budget) or scripts are off.
    Refused,
    /// It completed; the top cell when it is an `int`.
    Completed(Option<i32>),
    /// The VM aborted it.
    Aborted,
    /// It ran out of instructions.
    BudgetExhausted,
}

use super::ScriptMode;
use super::engine::ScriptEngine;
use super::objects;
use super::state::{EventData, Frame};
use crate::world::World;

/// The host of one run: the world and the engine (an `Arc` clone, so the
/// world can be borrowed mutably by handlers while the binding is read).
pub(crate) struct WorldHost<'w> {
    pub(crate) world: &'w mut World,
    pub(crate) engine: Arc<ScriptEngine>,
    pub(crate) strict: bool,
}

/// The name of an action argument's routine kind for the counters.
pub(crate) fn source_name(source: ScriptSource) -> String {
    match source {
        ScriptSource::Hook(h) => format!("hook:{h:?}"),
        ScriptSource::Delay => "delay".into(),
        ScriptSource::Assign => "assign".into(),
        ScriptSource::DoCommand => "do_command".into(),
        ScriptSource::Dialogue(role) => format!("dialogue:{role:?}"),
        ScriptSource::Spell(_) => "spell".into(),
        ScriptSource::PartySelection => "party_selection".into(),
        ScriptSource::GalaxyMap => "galaxy_map".into(),
        ScriptSource::Pazaak => "pazaak".into(),
        ScriptSource::RapidTransit => "rapid_transit".into(),
        ScriptSource::MapOpened => "map_opened".into(),
    }
}

pub(crate) fn bump(map: &mut std::collections::BTreeMap<String, u64>, key: &str) {
    if let Some(v) = map.get_mut(key) {
        *v += 1;
    } else {
        map.insert(key.to_owned(), 1);
    }
}

impl Host for WorldHost<'_> {
    fn call(&mut self, call: ActionCall<'_>) -> Result<HostValue, HostError> {
        let routine = call.routine;
        // The core's own handler first, then the world-free handler of
        // `cotoroid-ncs` (ADR-0012 amendment 1); both are "implemented".
        if let Some((handler, world_free)) = self.engine.dispatch_handler(routine.id) {
            if let Some(s) = self.world.script.as_mut() {
                s.stats.implemented_calls += 1;
                if world_free {
                    s.stats.world_free_calls += 1;
                }
                bump(&mut s.stats.implemented_by_routine, &routine.name);
            }
            let tracing = self
                .world
                .script
                .as_ref()
                .is_some_and(|s| s.read_trace.is_some());
            if !tracing {
                return handler(self.world, call);
            }
            // A dialogue pick is recording what its conditions read
            // (ADR-0046 amendment 2): the call is noted with its answer.
            let kind = self.engine.read_kind(routine.id);
            let noted = ActionCall {
                routine: call.routine,
                supplied: call.supplied,
                args: call.args.clone(),
                extra: call.extra.clone(),
                context: call.context,
            };
            let answer = handler(self.world, call);
            if let Some(t) = self
                .world
                .script
                .as_mut()
                .and_then(|s| s.read_trace.as_mut())
            {
                t.note(kind, &noted, answer.as_ref().ok());
            }
            return answer;
        }
        if let Some(t) = self
            .world
            .script
            .as_mut()
            .and_then(|s| s.read_trace.as_mut())
        {
            t.unchecked = true;
        }
        let tick = self.world.tick();
        if let Some(s) = self.world.script.as_mut() {
            s.stats.fallback_calls += 1;
            bump(&mut s.stats.fallback_by_routine, &routine.name);
            let lost = call
                .args
                .iter()
                .filter(|a| matches!(a, HostValue::Action(_)))
                .count() as u64;
            if lost > 0 {
                let e = s
                    .stats
                    .continuations_dropped
                    .entry("unimplemented_routine".into())
                    .or_insert(0);
                *e += lost;
            }
            let script = s.current_script().to_string();
            self.world.out.push(CoreEvent::ScriptActionUnimplemented {
                tick,
                script,
                routine: routine.name.clone(),
            });
        }
        if self.strict {
            return Err(HostError::Unbound {
                routine: routine.id,
                name: routine.name.clone(),
            });
        }
        HostValue::default_of(routine.ret).ok_or_else(|| HostError::Failed {
            routine: routine.id,
            message: format!("no default for return type {}", routine.ret),
        })
    }
}

impl World {
    /// Whether a script object exists (module and area always do).
    pub(crate) fn object_exists(&self, object: ScriptObject) -> bool {
        match object {
            ScriptObject::Module | ScriptObject::Area => true,
            ScriptObject::Entity(id) => self.entities.contains_key(&id),
        }
    }

    /// Runs `program` (from the start, or from `cont`) with `caller` as
    /// `OBJECT_SELF`, and reports it as a `ScriptRan` event. Runs nested in
    /// another run count against the same per-tick budget; a nested run is
    /// dropped beyond the nesting limit, or when the tick's budget is
    /// already spent (otherwise events signalled from event scripts could
    /// fan out exponentially within one tick). Returns how the run ended.
    pub(crate) fn run_program(
        &mut self,
        program: &Arc<Program>,
        cont: Option<&Continuation>,
        caller: ScriptObject,
        source: ScriptSource,
        data: EventData,
    ) -> RunEnd {
        self.run_program_var(program, cont, caller, source, data, None)
    }

    /// [`Self::run_program`] with the run-script variable of an
    /// `ExecuteScript` call (`GetRunScriptVar`); `None` keeps the
    /// continuation's own, or `-1`.
    pub(crate) fn run_program_var(
        &mut self,
        program: &Arc<Program>,
        cont: Option<&Continuation>,
        caller: ScriptObject,
        source: ScriptSource,
        data: EventData,
        script_var: Option<i32>,
    ) -> RunEnd {
        let tick = self.tick();
        let Some(state) = self.script.as_mut() else {
            return RunEnd::Refused;
        };
        let name: Arc<str> = Arc::from(program.script().name.as_str());
        let refused = if state.frames.len() >= state.config.max_nesting {
            Some((DropReason::NestingLimit, "nesting_limit"))
        } else if !state.frames.is_empty()
            && state.tick_instructions >= state.config.tick_instructions
        {
            Some((DropReason::TickBudget, "tick_budget"))
        } else {
            None
        };
        if let Some((reason, key)) = refused {
            let limit = state.config.max_nesting;
            bump(&mut state.stats.continuations_dropped, key);
            let first = state
                .stats
                .abort_sites
                .insert((name.to_string(), key.to_owned()), None)
                .is_none();
            // A script left unrun is never silent: the first refusal of each
            // script and kind is written to the log (ADR-0012 amendment 43).
            if first {
                let why = match reason {
                    DropReason::NestingLimit => format!("nested deeper than {limit} runs"),
                    _ => "the tick's instruction budget is spent".to_owned(),
                };
                self.push_script_log(tick.0, format!("warning: script {name} not run: {why}"));
            }
            self.out.push(CoreEvent::ContinuationDropped {
                tick,
                script: name.to_string(),
                reason,
            });
            return RunEnd::Refused;
        }
        let engine = state.engine.clone();
        let config = state.config;
        state.frames.push(Frame {
            script: name.clone(),
            caller,
            data,
            source,
            iterators: super::state::Iterators::default(),
        });
        let script_var = script_var.unwrap_or_else(|| cont.map_or(-1, |c| c.context.script_var));
        let ctx = ScriptContext {
            caller: objects::encode(caller),
            script_var,
        };
        let vm = Vm::new(engine.registry()).with_limits(Limits {
            instruction_budget: config.script_instructions,
            ..Limits::default()
        });
        let report = {
            let mut host = WorldHost {
                world: self,
                engine: engine.clone(),
                strict: config.mode == ScriptMode::Strict,
            };
            match cont {
                Some(c) => vm.resume(program, c, &ctx, &mut host),
                None => vm.run(program, &ctx, &mut host),
            }
        };
        let Some(state) = self.script.as_mut() else {
            return RunEnd::Refused;
        };
        state.frames.pop();
        state.tick_instructions = state.tick_instructions.saturating_add(report.instructions);
        let stats = &mut state.stats;
        stats.runs += 1;
        stats.max_run_instructions = stats.max_run_instructions.max(report.instructions);
        bump(&mut stats.runs_by_source, &source_name(source));
        if cont.is_some() {
            stats.continuations_run += 1;
        }
        let mut end = RunEnd::Aborted;
        let mut over_budget = None;
        let outcome = match report.outcome {
            Outcome::Completed { return_value } => {
                stats.completed += 1;
                end = RunEnd::Completed(match return_value {
                    Some(Value::Int(v)) => Some(v),
                    _ => None,
                });
                ScriptOutcome::Completed
            }
            Outcome::BudgetExhausted => {
                end = RunEnd::BudgetExhausted;
                stats.budget_exhausted += 1;
                if let std::collections::btree_map::Entry::Vacant(v) = stats
                    .abort_sites
                    .entry((name.to_string(), "budget_exhausted".to_owned()))
                {
                    v.insert(None);
                    over_budget = Some(config.script_instructions);
                }
                ScriptOutcome::BudgetExhausted
            }
            Outcome::Aborted { error } => {
                let kind = error.kind().to_owned();
                bump(&mut stats.aborted, &kind);
                stats
                    .abort_sites
                    .entry((name.to_string(), kind.clone()))
                    .or_insert(error.offset());
                ScriptOutcome::Aborted {
                    kind,
                    offset: error.offset(),
                }
            }
        };
        self.out.push(CoreEvent::ScriptRan {
            tick,
            script: name.to_string(),
            caller,
            source,
            outcome,
            instructions: report.instructions,
        });
        if let Some(limit) = over_budget {
            self.push_script_log(
                tick.0,
                format!("warning: script {name} stopped after {limit} instructions"),
            );
        }
        end
    }

    /// Fires `hook` on `owner` if the owner has a script for it.
    pub(crate) fn fire_hook(
        &mut self,
        owner: ScriptObject,
        hook: cotoroid_protocol::ScriptHook,
        data: EventData,
    ) {
        if !self.object_exists(owner) {
            return;
        }
        let Some(state) = self.script.as_ref() else {
            return;
        };
        let Some(name) = state.obj(owner).and_then(|o| o.hooks.get(&hook)) else {
            return;
        };
        let Some(program) = state.engine.program(name).cloned() else {
            return;
        };
        let _ = self.run_program(&program, None, owner, ScriptSource::Hook(hook), data);
    }
}
