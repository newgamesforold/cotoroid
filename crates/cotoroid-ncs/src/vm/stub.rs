// SPDX-License-Identifier: GPL-3.0-or-later

//! A host with no engine behind it, for tests and for surveying content.
//!
//! [`StubHost`] answers every routine with the typed default of its return
//! type (`0`, `0.0`, `""`, `OBJECT_INVALID`, the zero vector, an empty engine
//! structure, nothing for `void`), records every call, and records the
//! continuations it receives as `action` arguments. Optionally it runs each
//! continuation at once, nested inside the call, up to a depth and a count.
//!
//! With [`StubHost::with_handlers`] the routines that have a bound handler
//! (the world-free engine actions of [`crate::actions`]) are answered by that
//! handler against a [`SimpleEnv`] instead of by the typed default, so
//! conversions, string and vector maths, dice and the engine-structure
//! constructors behave as in the real engine; every other routine is still
//! stubbed.

use crate::actions::SimpleEnv;
use crate::binding::Binding;
use crate::nss::NssType;

use super::continuation::Continuation;
use super::error::HostError;
use super::exec::{Outcome, Vm};
use super::host::{ActionCall, ActionHandler, Host};
use super::program::Program;
use super::value::HostValue;

/// One recorded engine-action call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallRecord {
    /// Routine id.
    pub routine: u16,
    /// Argument count from the instruction.
    pub supplied: u8,
    /// Types of the arguments passed (defaults included).
    pub arg_types: Vec<NssType>,
    /// Arguments beyond the prototype (see [`ActionCall::extra`]).
    pub extra_args: usize,
    /// Nesting depth (0: the script itself; 1: a continuation it created...).
    pub depth: usize,
    /// Whether a bound handler answered the call (otherwise the typed
    /// default did).
    pub handled: bool,
}

/// A continuation received as an `action` argument.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReceivedContinuation {
    /// The routine it was passed to.
    pub routine: u16,
    /// Nesting depth of the run that created it.
    pub depth: usize,
    /// The continuation.
    pub continuation: Continuation,
}

/// A continuation the stub ran.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FollowedRun {
    /// Depth of the run (1 for a continuation created by the script itself).
    pub depth: usize,
    /// How it ended.
    pub outcome: Outcome,
    /// Instructions it executed.
    pub instructions: u64,
}

#[derive(Debug, Clone, Copy)]
struct Follow<'a> {
    vm: Vm<'a>,
    program: &'a Program,
    max_depth: usize,
    max_runs: usize,
}

/// The recording stub host.
/// World-free handlers and the state they run against.
#[derive(Debug)]
struct Handlers<'a> {
    binding: &'a Binding<ActionHandler<SimpleEnv>>,
    env: SimpleEnv,
}

#[derive(Debug, Default)]
pub struct StubHost<'a> {
    handlers: Option<Handlers<'a>>,
    calls: Vec<CallRecord>,
    continuations: Vec<ReceivedContinuation>,
    followed: Vec<FollowedRun>,
    follow: Option<Follow<'a>>,
    depth: usize,
}

impl<'a> StubHost<'a> {
    /// A stub that records continuations without running them.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A stub that also runs every continuation it receives, immediately and
    /// nested inside the call, with `vm` against `program`, as long as the
    /// nesting depth stays at most `max_depth` and at most `max_runs`
    /// continuations have run in total.
    #[must_use]
    pub fn following(vm: Vm<'a>, program: &'a Program, max_depth: usize, max_runs: usize) -> Self {
        Self {
            follow: Some(Follow {
                vm,
                program,
                max_depth,
                max_runs,
            }),
            ..Self::default()
        }
    }

    /// Answer the routines that have a handler in `binding` (normally
    /// [`world_free_binding`](crate::actions::world_free_binding)) with that
    /// handler, running against `env`; every other routine is still
    /// stubbed. Without this call the stub answers everything with typed
    /// defaults.
    #[must_use]
    pub fn with_handlers(
        mut self,
        binding: &'a Binding<ActionHandler<SimpleEnv>>,
        env: SimpleEnv,
    ) -> Self {
        self.handlers = Some(Handlers { binding, env });
        self
    }

    /// The state the handlers ran against (random source, log, structure
    /// store), if handlers are installed.
    #[must_use]
    pub fn env(&self) -> Option<&SimpleEnv> {
        self.handlers.as_ref().map(|h| &h.env)
    }

    /// Every call, in order.
    #[must_use]
    pub fn calls(&self) -> &[CallRecord] {
        &self.calls
    }

    /// Every continuation received, in order.
    #[must_use]
    pub fn continuations(&self) -> &[ReceivedContinuation] {
        &self.continuations
    }

    /// Every continuation run, in the order the runs finished.
    #[must_use]
    pub fn followed(&self) -> &[FollowedRun] {
        &self.followed
    }

    /// Forget everything recorded.
    pub fn clear(&mut self) {
        self.calls.clear();
        self.continuations.clear();
        self.followed.clear();
    }
}

impl Host for StubHost<'_> {
    fn call(&mut self, call: ActionCall<'_>) -> Result<HostValue, HostError> {
        let routine = call.routine;
        let handler = self
            .handlers
            .as_ref()
            .and_then(|h| h.binding.handler(routine.id))
            .copied();
        self.calls.push(CallRecord {
            routine: routine.id,
            supplied: call.supplied,
            arg_types: call.args.iter().map(HostValue::ty).collect(),
            extra_args: call.extra.len(),
            depth: self.depth,
            handled: handler.is_some(),
        });
        let mut received = Vec::new();
        for arg in &call.args {
            if let HostValue::Action(c) = arg {
                self.continuations.push(ReceivedContinuation {
                    routine: routine.id,
                    depth: self.depth,
                    continuation: (**c).clone(),
                });
                received.push((**c).clone());
            }
        }
        if let Some(f) = self.follow {
            for cont in received {
                if self.depth >= f.max_depth || self.followed.len() >= f.max_runs {
                    break;
                }
                self.depth += 1;
                let report = f.vm.resume(f.program, &cont, &cont.context, self);
                self.depth -= 1;
                self.followed.push(FollowedRun {
                    depth: self.depth + 1,
                    outcome: report.outcome,
                    instructions: report.instructions,
                });
            }
        }
        if let (Some(handler), Some(h)) = (handler, self.handlers.as_mut()) {
            return handler(&mut h.env, call);
        }
        HostValue::default_of(routine.ret).ok_or_else(|| HostError::Failed {
            routine: routine.id,
            message: format!("no default for return type {}", routine.ret),
        })
    }
}
