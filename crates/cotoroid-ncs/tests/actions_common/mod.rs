// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared helpers for the world-free handler tests.
//!
//! The registry used here is **synthesised from the handlers themselves**:
//! one prototype per registered handler, written as `ret Name(params);` from
//! the signature it was registered with. Nothing here comes from game
//! content, and the registry agrees with the handler set by construction.
//! (Whether the signatures agree with the real `nwscript.nss` is checked by
//! the local-only test `actions_local.rs` and by `ncs actions`.)

#![allow(dead_code, unreachable_pub, clippy::unwrap_used)]

use cotoroid_formats::ncs::{Ncs, Opcode, Operands};
use cotoroid_ncs::actions::{ActionEnv, SimpleEnv, handler_signatures, world_free_binder};
use cotoroid_ncs::vm::{
    ActionCall, ActionHandler, BoundHost, Host, HostError, HostValue, ObjectId, Program, RunReport,
    ScriptContext, Vm,
};
use cotoroid_ncs::{ActionRegistry, Binding, NssType};

/// An `nwscript.nss`-shaped source declaring `extra` followed by one
/// prototype per handler registered by name (constructor handlers that are
/// discovered from the registry are not included).
pub fn synth_source(extra: &str) -> String {
    let empty = ActionRegistry::from_nss_bytes(b"").unwrap();
    let binder = world_free_binder::<SimpleEnv>(&empty).unwrap();
    let mut out = String::from(extra);
    for (name, sig) in handler_signatures(&binder) {
        out.push_str(&format!("{} {}(", sig.ret, name));
        for (i, p) in sig.params.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            out.push_str(&format!("{p} a{i}"));
        }
        out.push_str(");\n");
    }
    out
}

/// The synthesised registry (see the module documentation).
pub fn registry() -> ActionRegistry {
    ActionRegistry::from_nss_bytes(synth_source("").as_bytes()).unwrap()
}

/// The world-free handlers bound to `registry`.
pub fn binding(registry: &ActionRegistry) -> Binding<ActionHandler<SimpleEnv>> {
    cotoroid_ncs::actions::world_free_binding(registry).unwrap()
}

/// The caller used by [`ctx`].
pub const CALLER: ObjectId = ObjectId(0x0000_1234);

/// A context whose caller is [`CALLER`].
pub fn ctx() -> ScriptContext {
    ScriptContext::new(CALLER)
}

/// Call routine `name` directly on a fresh [`SimpleEnv`] (seed 0) with
/// `args` (one per parameter, defaults already filled in).
pub fn invoke(
    registry: &ActionRegistry,
    name: &str,
    args: Vec<HostValue>,
) -> Result<HostValue, HostError> {
    let mut env = SimpleEnv::default();
    invoke_with(registry, &mut env, name, args)
}

/// Call routine `name` on `env`.
pub fn invoke_with(
    registry: &ActionRegistry,
    env: &mut SimpleEnv,
    name: &str,
    args: Vec<HostValue>,
) -> Result<HostValue, HostError> {
    let binding = binding(registry);
    invoke_bound(&binding, registry, env, name, args)
}

/// Call routine `name` through an existing binding.
pub fn invoke_bound(
    binding: &Binding<ActionHandler<SimpleEnv>>,
    registry: &ActionRegistry,
    env: &mut SimpleEnv,
    name: &str,
    args: Vec<HostValue>,
) -> Result<HostValue, HostError> {
    let routine = registry.routine_by_name(name).expect("routine in registry");
    let context = ctx();
    let call = ActionCall {
        routine,
        supplied: u8::try_from(args.len()).unwrap(),
        args,
        extra: Vec::new(),
        context: &context,
    };
    let handler = binding.handler(routine.id).expect("handler bound");
    handler(env, call)
}

/// Run `ops` (a complete NCS body) on the VM against `registry`, with the
/// world-free handlers bound and a default [`SimpleEnv`].
pub fn run_script(
    registry: &ActionRegistry,
    ops: Vec<(Opcode, Operands)>,
) -> (RunReport, SimpleEnv) {
    let ncs = Ncs::assemble(ops).expect("assembles");
    let program = Program::from_ncs("synthetic", ncs).expect("encodes");
    let binding = binding(registry);
    let mut host = BoundHost::new(&binding, SimpleEnv::default());
    let report = Vm::new(registry).run(&program, &ctx(), &mut host);
    (report, host.state)
}

// ---- instruction shorthands -------------------------------------------------------

pub fn ci(v: i32) -> (Opcode, Operands) {
    (Opcode::ConstI, Operands::Int(v))
}
pub fn cf(v: f32) -> (Opcode, Operands) {
    (Opcode::ConstF, Operands::Float(v.to_bits()))
}
pub fn cs(s: &str) -> (Opcode, Operands) {
    (Opcode::ConstS, Operands::Str(s.as_bytes().to_vec()))
}
pub fn action(registry: &ActionRegistry, name: &str, arg_count: u8) -> (Opcode, Operands) {
    let id = registry
        .routine_by_name(name)
        .expect("routine in registry")
        .id;
    (
        Opcode::Action,
        Operands::Action {
            routine: id,
            arg_count,
        },
    )
}
pub fn n(op: Opcode) -> (Opcode, Operands) {
    (op, Operands::None)
}

/// The type a routine returns, as the registry declares it.
pub fn ret_type(registry: &ActionRegistry, name: &str) -> NssType {
    registry.routine_by_name(name).expect("routine").ret
}

// Silence unused-import warnings in test crates that use only part of this.
const _: Option<&dyn Host> = None;
const _: fn(&mut SimpleEnv) -> &mut dyn cotoroid_ncs::actions::ScriptRng = ActionEnv::rng;
