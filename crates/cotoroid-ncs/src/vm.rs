// SPDX-License-Identifier: GPL-3.0-or-later

//! The NCS virtual machine.
//!
//! [`Vm::run`] executes a decoded script ([`Program`]) from its first
//! instruction with a [`ScriptContext`]; engine actions go to a [`Host`],
//! with arguments and return values checked against the routine's prototype
//! in the [`ActionRegistry`](crate::ActionRegistry). `STORE_STATE` captures a
//! [`Continuation`] that the host receives as the value of an `action`
//! argument and can later run with [`Vm::resume`].
//!
//! Semantics: `specs/ncs-vm.md`; decisions: ADR-0011. The VM is
//! deterministic (no hashing, clocks or randomness; floats limited to IEEE
//! basic operations, ADR-0006) and never panics: every failure is a
//! [`VmError`] inside [`Outcome::Aborted`], and runaway scripts end with
//! [`Outcome::BudgetExhausted`].

mod continuation;
mod error;
mod exec;
mod host;
mod program;
mod stub;
mod value;

pub use continuation::{Continuation, ScriptContext};
pub use error::{HostError, VmError};
pub use exec::{
    DEFAULT_INSTRUCTION_BUDGET, DEFAULT_MAX_CALL_DEPTH, DEFAULT_MAX_STACK_CELLS,
    DEFAULT_MAX_STRING_BYTES, DEFAULT_MAX_STRING_LEN, Limits, Outcome, RunReport, TraceStep, Vm,
    shift_left, shift_right, unsigned_shift_right,
};
pub use host::{ActionCall, ActionHandler, BoundHost, Host};
pub use program::{Program, ScriptDigest, ScriptRef};
pub use stub::{CallRecord, FollowedRun, ReceivedContinuation, StubHost};
pub use value::{EngineHandle, EngineType, HostValue, ObjectId, ScriptString, Value, Vector};
