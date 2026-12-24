// SPDX-License-Identifier: GPL-3.0-or-later

//! The engine side of `ACTION`: the [`Host`] trait and a host that dispatches
//! through an ADR-0009 [`Binding`].

use std::fmt;

use crate::binding::Binding;
use crate::nss::Routine;

use super::continuation::ScriptContext;
use super::error::HostError;
use super::value::{EngineHandle, EngineType, HostValue, Value};

/// One engine-action call, after the VM has popped and type-checked the
/// arguments.
#[derive(Debug)]
pub struct ActionCall<'a> {
    /// The routine (id, name, prototype) from the registry.
    pub routine: &'a Routine,
    /// Argument count from the instruction (omitted trailing arguments were
    /// filled from the prototype's defaults).
    pub supplied: u8,
    /// Arguments in declaration order, one per parameter; each has the
    /// parameter's type. Positions at or beyond `supplied` hold the
    /// prototype's default, or the type's zero value where the prototype has
    /// no default (content compiled against another prototype).
    pub args: Vec<HostValue>,
    /// Arguments beyond the prototype's parameters (an instruction count
    /// above the declared count), one cell each, in argument order.
    pub extra: Vec<Value>,
    /// The context of the running script.
    pub context: &'a ScriptContext,
}

/// The engine as the VM sees it.
///
/// The VM checks the arguments against the routine's prototype before the
/// call and the return value after it; a host never sees a mistyped
/// argument, and a mistyped return aborts the script with
/// [`VmError::ReturnType`](super::VmError::ReturnType).
pub trait Host {
    /// Carry out an engine action. Return [`HostValue::Void`] for a `void`
    /// routine.
    ///
    /// # Errors
    ///
    /// A [`HostError`] aborts the script.
    fn call(&mut self, call: ActionCall<'_>) -> Result<HostValue, HostError>;

    /// Compare two engine structures of the same type (`EQUALEFFEFF` and
    /// friends, and engine cells inside `EQUALTT`). The default compares
    /// handles.
    fn engine_equal(&mut self, ty: EngineType, a: EngineHandle, b: EngineHandle) -> bool {
        let _ = ty;
        a == b
    }
}

/// A handler bound through [`Binder`](crate::Binder): a plain function over
/// the host state.
pub type ActionHandler<S> = fn(&mut S, ActionCall<'_>) -> Result<HostValue, HostError>;

/// A [`Host`] that dispatches each call through a [`Binding`]. A routine
/// without a handler fails with [`HostError::Unbound`].
pub struct BoundHost<'b, S> {
    binding: &'b Binding<ActionHandler<S>>,
    /// The host state handlers operate on.
    pub state: S,
}

impl<'b, S> BoundHost<'b, S> {
    /// A host over `binding` and `state`.
    #[must_use]
    pub const fn new(binding: &'b Binding<ActionHandler<S>>, state: S) -> Self {
        Self { binding, state }
    }
}

impl<S: fmt::Debug> fmt::Debug for BoundHost<'_, S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BoundHost")
            .field("bound", &self.binding.bound_count())
            .field("state", &self.state)
            .finish()
    }
}

impl<S> Host for BoundHost<'_, S> {
    fn call(&mut self, call: ActionCall<'_>) -> Result<HostValue, HostError> {
        match self.binding.handler(call.routine.id) {
            Some(handler) => handler(&mut self.state, call),
            None => Err(HostError::Unbound {
                routine: call.routine.id,
                name: call.routine.name.clone(),
            }),
        }
    }
}
