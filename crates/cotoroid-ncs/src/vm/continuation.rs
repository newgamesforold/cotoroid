// SPDX-License-Identifier: GPL-3.0-or-later

//! Script context and `STORE_STATE` continuations.

use serde::{Deserialize, Serialize};

use super::program::ScriptRef;
use super::value::{ObjectId, Value};

/// What the engine passes to a script run besides the code.
///
/// KotOR I passes the caller (`OBJECT_SELF`) and, for scripts started by
/// `ExecuteScript`, the run-script variable read by `GetRunScriptVar`.
/// Everything else a script can ask about its situation (the entering
/// object, the user-defined event number, the last opener, ...) is state of
/// the host, read through engine actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ScriptContext {
    /// `OBJECT_SELF`: what `CONSTO 0` pushes and an `OBJECT_SELF` default
    /// argument resolves to.
    pub caller: ObjectId,
    /// The `ExecuteScript` script variable; `-1` when the script was not
    /// started that way.
    pub script_var: i32,
}

impl ScriptContext {
    /// A context with this caller and no script variable.
    #[must_use]
    pub const fn new(caller: ObjectId) -> Self {
        Self {
            caller,
            script_var: -1,
        }
    }
}

impl Default for ScriptContext {
    fn default() -> Self {
        Self::new(ObjectId::INVALID)
    }
}

/// A deferred piece of script, captured by `STORE_STATE` and handed to the
/// host as the value of an `action` argument (`DelayCommand`,
/// `AssignCommand`, `ActionDoCommand`).
///
/// It is plain data: it can be cloned, compared, serialised and stored in a
/// scheduler queue or a save, and run later with
/// [`Vm::resume`](super::Vm::resume) against the [`Program`](super::Program)
/// whose digest it names. Running it rebuilds the stack as
/// `globals ++ locals` with the base pointer between the two segments, then
/// executes from [`resume_offset`](Self::resume_offset) until the block's
/// `RETN`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Continuation {
    /// The script the code belongs to.
    pub script: ScriptRef,
    /// Byte offset where execution resumes (`STORE_STATE` offset + 16).
    pub resume_offset: u32,
    /// The `bp`-byte segment just below the base pointer (the script's
    /// globals), bottom to top.
    pub globals: Vec<Value>,
    /// The `sp`-byte segment at the top of the stack (the enclosing
    /// function's locals), bottom to top.
    pub locals: Vec<Value>,
    /// The context of the run that captured it. A scheduler resumes
    /// `DelayCommand` work with this context and `AssignCommand` work with
    /// the caller replaced by the assignee.
    pub context: ScriptContext,
}
