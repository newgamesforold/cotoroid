// SPDX-License-Identifier: GPL-3.0-or-later

//! VM and host errors. Every failure of a script run is one of these; the VM
//! never panics.

use cotoroid_formats::ncs::Opcode;

use crate::nss::NssType;

use super::program::ScriptDigest;

/// An engine action could not be carried out.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum HostError {
    /// No handler is bound to the routine (ADR-0009 "missing").
    #[error("unimplemented action {routine} {name}")]
    Unbound {
        /// Routine id.
        routine: u16,
        /// Routine name.
        name: String,
    },
    /// The handler refused the call (bad argument value, missing object...).
    #[error("action {routine} failed: {message}")]
    Failed {
        /// Routine id.
        routine: u16,
        /// What went wrong (no content text).
        message: String,
    },
}

impl HostError {
    /// Short category name.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Unbound { .. } => "unbound_action",
            Self::Failed { .. } => "action_failed",
        }
    }
}

/// Why a script run aborted. `at` is the byte offset of the instruction that
/// failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum VmError {
    /// A jump, call or resume point that is not the start of an instruction.
    #[error("{at}: control transfer to {target}, which is not an instruction start")]
    BadJump {
        /// Offset of the transferring instruction (or the resume offset).
        at: u32,
        /// The target.
        target: i64,
    },
    /// An instruction needed more cells than the stack holds.
    #[error("{at}: {opcode}: stack underflow")]
    StackUnderflow {
        /// Offset.
        at: u32,
        /// The instruction.
        opcode: Opcode,
    },
    /// The stack would exceed [`Limits::max_stack_cells`](super::Limits).
    #[error("{at}: stack overflow (limit {limit} cells)")]
    StackOverflow {
        /// Offset.
        at: u32,
        /// The limit.
        limit: usize,
    },
    /// A byte offset or size that is not a multiple of 4.
    #[error("{at}: {opcode}: {value} is not a multiple of 4")]
    Misaligned {
        /// Offset.
        at: u32,
        /// The instruction.
        opcode: Opcode,
        /// The offending operand.
        value: i64,
    },
    /// A stack- or base-pointer-relative access outside the live stack.
    #[error(
        "{at}: {opcode}: access at relative offset {offset} (size {size}) is outside the stack"
    )]
    BadStackAccess {
        /// Offset of the instruction.
        at: u32,
        /// The instruction.
        opcode: Opcode,
        /// The relative byte offset.
        offset: i64,
        /// The access size in bytes.
        size: i64,
    },
    /// A cell of the wrong type.
    #[error("{at}: {opcode}: expected {expected}, found {found}")]
    TypeMismatch {
        /// Offset.
        at: u32,
        /// The instruction.
        opcode: Opcode,
        /// Type the instruction needs.
        expected: NssType,
        /// Type on the stack.
        found: NssType,
    },
    /// Integer or float division or modulo by zero.
    #[error("{at}: {opcode}: division by zero")]
    DivisionByZero {
        /// Offset.
        at: u32,
        /// The instruction.
        opcode: Opcode,
    },
    /// `i32::MIN / -1` or `i32::MIN % -1`.
    #[error("{at}: {opcode}: integer overflow")]
    IntegerOverflow {
        /// Offset.
        at: u32,
        /// The instruction.
        opcode: Opcode,
    },
    /// Nested `JSR` deeper than [`Limits::max_call_depth`](super::Limits).
    #[error("{at}: call depth over {limit}")]
    CallDepth {
        /// Offset.
        at: u32,
        /// The limit.
        limit: usize,
    },
    /// A string longer than [`Limits::max_string_len`](super::Limits).
    #[error("{at}: string of {len} bytes over the limit of {limit}")]
    StringTooLong {
        /// Offset.
        at: u32,
        /// Length that would result.
        len: usize,
        /// The limit.
        limit: usize,
    },
    /// More string bytes created in one run than
    /// [`Limits::max_string_bytes`](super::Limits).
    #[error("{at}: string allocation budget of {limit} bytes exhausted")]
    StringBudget {
        /// Offset.
        at: u32,
        /// The limit.
        limit: u64,
    },
    /// A `CONSTO` operand other than `OBJECT_SELF` or an `OBJECT_INVALID`
    /// spelling.
    #[error("{at}: CONSTO: unknown object constant {value:#x}")]
    BadObjectConstant {
        /// Offset.
        at: u32,
        /// The operand.
        value: i32,
    },
    /// An `ACTION` whose routine id is not in the registry.
    #[error("{at}: ACTION: routine {routine} is not in the registry")]
    UnknownRoutine {
        /// Offset.
        at: u32,
        /// Routine id.
        routine: u16,
    },
    /// An `ACTION` whose argument count does not fit the prototype: more
    /// arguments than declared, or a missing argument without a default.
    #[error(
        "{at}: ACTION {routine}: {supplied} arguments supplied, prototype declares {declared} ({required} required)"
    )]
    ArgumentCount {
        /// Offset.
        at: u32,
        /// Routine id.
        routine: u16,
        /// Count from the instruction.
        supplied: u8,
        /// Parameters in the prototype.
        declared: usize,
        /// Parameters without a default.
        required: usize,
    },
    /// An `action` argument with no preceding `STORE_STATE`.
    #[error("{at}: ACTION {routine}: no stored state for the action argument")]
    NoStoredState {
        /// Offset.
        at: u32,
        /// Routine id.
        routine: u16,
    },
    /// A parameter type the VM cannot pass (`void`), or an omitted argument
    /// whose default the VM cannot build.
    #[error("{at}: ACTION {routine}: cannot pass parameter {param}")]
    BadParameter {
        /// Offset.
        at: u32,
        /// Routine id.
        routine: u16,
        /// Parameter index.
        param: usize,
    },
    /// The host returned a value of another type than the prototype's.
    #[error("{at}: ACTION {routine}: host returned {found}, prototype returns {expected}")]
    ReturnType {
        /// Offset.
        at: u32,
        /// Routine id.
        routine: u16,
        /// Prototype return type.
        expected: NssType,
        /// What the host returned.
        found: NssType,
    },
    /// The host reported an error.
    #[error("{at}: {error}")]
    Host {
        /// Offset.
        at: u32,
        /// The error.
        error: HostError,
    },
    /// An instruction whose operands do not have the shape its opcode
    /// needs (only possible for hand-built instruction lists).
    #[error("{at}: {opcode}: malformed operands")]
    MalformedInstruction {
        /// Offset.
        at: u32,
        /// The instruction.
        opcode: Opcode,
    },
    /// A continuation was resumed against a different script.
    #[error("continuation belongs to script {expected}, not {found}")]
    WrongScript {
        /// Digest named by the continuation.
        expected: ScriptDigest,
        /// Digest of the program supplied.
        found: ScriptDigest,
    },
}

impl VmError {
    /// Short category name, stable for reports.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::BadJump { .. } => "bad_jump",
            Self::StackUnderflow { .. } => "stack_underflow",
            Self::StackOverflow { .. } => "stack_overflow",
            Self::Misaligned { .. } => "misaligned",
            Self::BadStackAccess { .. } => "bad_stack_access",
            Self::TypeMismatch { .. } => "type_mismatch",
            Self::DivisionByZero { .. } => "division_by_zero",
            Self::IntegerOverflow { .. } => "integer_overflow",
            Self::CallDepth { .. } => "call_depth",
            Self::StringTooLong { .. } => "string_too_long",
            Self::StringBudget { .. } => "string_budget",
            Self::BadObjectConstant { .. } => "bad_object_constant",
            Self::UnknownRoutine { .. } => "unknown_routine",
            Self::ArgumentCount { .. } => "argument_count",
            Self::NoStoredState { .. } => "no_stored_state",
            Self::BadParameter { .. } => "bad_parameter",
            Self::ReturnType { .. } => "return_type",
            Self::Host { error, .. } => error.kind(),
            Self::MalformedInstruction { .. } => "malformed_instruction",
            Self::WrongScript { .. } => "wrong_script",
        }
    }

    /// Offset of the failing instruction, where there is one.
    #[must_use]
    pub const fn offset(&self) -> Option<u32> {
        match self {
            Self::BadJump { at, .. }
            | Self::StackUnderflow { at, .. }
            | Self::StackOverflow { at, .. }
            | Self::Misaligned { at, .. }
            | Self::BadStackAccess { at, .. }
            | Self::TypeMismatch { at, .. }
            | Self::DivisionByZero { at, .. }
            | Self::IntegerOverflow { at, .. }
            | Self::CallDepth { at, .. }
            | Self::StringTooLong { at, .. }
            | Self::StringBudget { at, .. }
            | Self::BadObjectConstant { at, .. }
            | Self::UnknownRoutine { at, .. }
            | Self::ArgumentCount { at, .. }
            | Self::NoStoredState { at, .. }
            | Self::BadParameter { at, .. }
            | Self::ReturnType { at, .. }
            | Self::MalformedInstruction { at, .. }
            | Self::Host { at, .. } => Some(*at),
            Self::WrongScript { .. } => None,
        }
    }
}
