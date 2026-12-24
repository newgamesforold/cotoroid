// SPDX-License-Identifier: GPL-3.0-or-later

//! World-free engine actions.
//!
//! An engine action is *world-free* when its result depends only on its
//! arguments, the [`ScriptContext`](crate::vm::ScriptContext) and, for the
//! random routines, an injected deterministic random source. Maths, strings,
//! conversions, vectors, dice and the constructors and accessors of the
//! engine structures belong here; anything that reads or writes the world
//! (objects, areas, globals, the clock, the party) does not. The
//! classification rules are in `specs/engine-actions.md`.
//!
//! Handlers are plain functions over a host state `S: ActionEnv` and are
//! registered **by routine name and signature** with a
//! [`Binder`] (ADR-0009); no routine id appears in this crate.
//! [`register_world_free`] registers all of them and [`world_free_binding`]
//! binds them to a registry. The core registers the same handlers when it
//! implements its host; [`StubHost`](crate::vm::StubHost) uses them through
//! [`SimpleEnv`].
//!
//! Everything here is deterministic (ADR-0006): floating point is limited to
//! IEEE basic operations (the transcendentals in [`math`] are software
//! implementations), random numbers come from [`ScriptRng`], and logging goes
//! to the host's sink ([`ActionEnv::write_log`]); nothing writes to stdout.

use std::collections::BTreeMap;

use crate::binding::{BindError, Binder, Binding};
use crate::nss::NssType;
use crate::registry::ActionRegistry;
use crate::vm::{
    ActionCall, ActionHandler, EngineHandle, EngineType, HostError, HostValue, ObjectId,
    ScriptString, Vector,
};

pub mod convert;
pub mod engine;
mod env;
pub mod log;
pub mod math;
pub mod random;
pub mod string;
pub mod structs;
pub mod units;
pub mod vector;

pub use env::{
    DEFAULT_LOG_CAPACITY, DEFAULT_STRUCT_CAPACITY, LogEntry, LogKind, ScriptRng, SeededRng,
    SimpleEnv, StructRecord, StructStore, VecStructStore,
};

/// What a world-free handler needs from the host state it runs against: a
/// random source, a log sink and a store for engine structures.
pub trait ActionEnv {
    /// The deterministic random source (`Random`, `d2`..`d100`).
    fn rng(&mut self) -> &mut dyn ScriptRng;

    /// Record one log entry (`PrintString` and friends). The host decides
    /// what happens to it; the library never prints.
    fn write_log(&mut self, entry: LogEntry);

    /// The store that owns the `effect`, `event`, `location` and `talent`
    /// values made by the constructor routines.
    fn structs(&mut self) -> &mut dyn StructStore;
}

/// A binder over [`ActionHandler`]s for host state `S`.
pub type ActionBinder<S> = Binder<ActionHandler<S>>;

/// Register `handler` for routine `name` with the given signature.
pub(crate) fn add<S>(
    binder: &mut ActionBinder<S>,
    name: &str,
    ret: NssType,
    params: &[NssType],
    handler: ActionHandler<S>,
) -> Result<(), BindError> {
    binder.register(
        name,
        crate::nss::Signature {
            ret,
            params: params.to_vec(),
        },
        handler,
    )
}

/// Register every world-free handler of this crate with `binder`.
///
/// Handlers whose routine set is defined by a rule over the registry (the
/// engine-structure constructors) are registered for the routines of
/// `registry` that match; every other handler is registered by name, so a
/// registry without that routine reports it as `extra` when bound.
///
/// # Errors
///
/// [`BindError::DuplicateHandler`] if two modules claim the same routine
/// name (a programming error caught by the unit tests).
pub fn register_world_free<S: ActionEnv>(
    binder: &mut ActionBinder<S>,
    registry: &ActionRegistry,
) -> Result<(), BindError> {
    math::register(binder)?;
    vector::register(binder)?;
    units::register(binder)?;
    convert::register(binder)?;
    engine::register(binder)?;
    string::register(binder)?;
    log::register(binder)?;
    random::register(binder)?;
    structs::register(binder, registry)?;
    Ok(())
}

/// The names of the world-free routines whose result is a function of their
/// arguments alone: maths, vectors, units, conversions and strings. They use
/// no random source, log or structure store, so calling one changes nothing
/// and calling it again with the same arguments gives the same answer
/// (ADR-0046 amendment 2). Sorted.
///
/// # Errors
///
/// [`BindError::DuplicateHandler`] as [`register_world_free`].
pub fn pure_routine_names() -> Result<Vec<String>, BindError> {
    let mut binder: ActionBinder<SimpleEnv> = Binder::new();
    math::register(&mut binder)?;
    vector::register(&mut binder)?;
    units::register(&mut binder)?;
    convert::register(&mut binder)?;
    string::register(&mut binder)?;
    let mut names: Vec<String> = binder.names().map(str::to_owned).collect();
    names.sort();
    Ok(names)
}

/// A binder holding every world-free handler (see [`register_world_free`]).
///
/// # Errors
///
/// As [`register_world_free`].
pub fn world_free_binder<S: ActionEnv>(
    registry: &ActionRegistry,
) -> Result<ActionBinder<S>, BindError> {
    let mut binder = Binder::new();
    register_world_free(&mut binder, registry)?;
    Ok(binder)
}

/// Every world-free handler bound to `registry`. Check
/// [`Binding::report`] for `extra` and `mismatched` handlers (errors in the
/// sense of ADR-0009 decision 5).
///
/// # Errors
///
/// As [`register_world_free`].
pub fn world_free_binding<S: ActionEnv>(
    registry: &ActionRegistry,
) -> Result<Binding<ActionHandler<S>>, BindError> {
    Ok(world_free_binder(registry)?.bind(registry))
}

// ---- argument and result helpers shared by the handler modules -----------------

/// A failure of the handler for the call's routine. The message never
/// contains script data.
pub(crate) fn failed(call: &ActionCall<'_>, message: impl Into<String>) -> HostError {
    HostError::Failed {
        routine: call.routine.id,
        message: message.into(),
    }
}

fn bad_arg(call: &ActionCall<'_>, index: usize, want: NssType) -> HostError {
    failed(
        call,
        format!("argument {index} of {} is not a {want}", call.routine.name),
    )
}

/// Argument `index` as an `int`. The VM type-checks arguments against the
/// prototype, so a mismatch means the handler was registered with the wrong
/// signature; it is reported as an error, never a panic.
pub(crate) fn int_arg(call: &ActionCall<'_>, index: usize) -> Result<i32, HostError> {
    match call.args.get(index) {
        Some(HostValue::Int(v)) => Ok(*v),
        _ => Err(bad_arg(call, index, NssType::Int)),
    }
}

/// Argument `index` as a `float`.
pub(crate) fn float_arg(call: &ActionCall<'_>, index: usize) -> Result<f32, HostError> {
    match call.args.get(index) {
        Some(HostValue::Float(v)) => Ok(*v),
        _ => Err(bad_arg(call, index, NssType::Float)),
    }
}

/// Argument `index` as a `string`.
pub(crate) fn string_arg<'c>(
    call: &'c ActionCall<'_>,
    index: usize,
) -> Result<&'c ScriptString, HostError> {
    match call.args.get(index) {
        Some(HostValue::String(v)) => Ok(v),
        _ => Err(bad_arg(call, index, NssType::String)),
    }
}

/// Argument `index` as an `object`.
pub(crate) fn object_arg(call: &ActionCall<'_>, index: usize) -> Result<ObjectId, HostError> {
    match call.args.get(index) {
        Some(HostValue::Object(v)) => Ok(*v),
        _ => Err(bad_arg(call, index, NssType::Object)),
    }
}

/// Argument `index` as a `vector`.
pub(crate) fn vector_arg(call: &ActionCall<'_>, index: usize) -> Result<Vector, HostError> {
    match call.args.get(index) {
        Some(HostValue::Vector(v)) => Ok(*v),
        _ => Err(bad_arg(call, index, NssType::Vector)),
    }
}

/// Argument `index` as an engine structure of type `ty`.
pub(crate) fn engine_arg(
    call: &ActionCall<'_>,
    index: usize,
    ty: EngineType,
) -> Result<EngineHandle, HostError> {
    match call.args.get(index) {
        Some(HostValue::Engine(t, h)) if *t == ty => Ok(*h),
        _ => Err(bad_arg(call, index, ty.nss_type())),
    }
}

/// A `string` result from raw bytes.
pub(crate) fn string_result(bytes: Vec<u8>) -> HostValue {
    HostValue::String(ScriptString::from(bytes))
}

/// Names of the routines registered in `binder`, for reports.
#[must_use]
pub fn handler_names<S>(binder: &ActionBinder<S>) -> Vec<String> {
    binder.names().map(str::to_owned).collect()
}

/// Per-name signature table of the handlers in `binder` (name order), for
/// tests and reports.
#[must_use]
pub fn handler_signatures<S>(binder: &ActionBinder<S>) -> BTreeMap<String, crate::nss::Signature> {
    binder
        .signatures()
        .map(|(n, s)| (n.to_owned(), s.clone()))
        .collect()
}
