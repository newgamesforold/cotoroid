// SPDX-License-Identifier: GPL-3.0-or-later

//! `GetScriptParameter` and `GetScriptStringParameter` (KotOR II DLG v2).
//!
//! A KotOR II conversation hands each of its scripts up to five integers and
//! one string: a link's `Param1`..`5` and `ParamStrA` for `Active` (the `b`
//! set for `Active2`), a node's `ActionParam1`..`5` and `ActionParamStrA` for
//! `Script` (the `b` set for `Script2`). The dialogue runtime binds the tuple
//! before each such script (`DialogueState::bound_params`) and the routines
//! read the latest bound tuple: a script it starts and a
//! later ordinary call see the same values until a new binding replaces
//! them. Before any binding they read 0 and the empty string (still open in
//! the research). `GetScriptParameter`'s index is 1-based; an index outside
//! 1..=5 reads 0.
//!
//! Both routines exist only in KotOR II's `nwscript.nss`
//! ([`ONE_GAME_ROUTINES`](super::routines::ONE_GAME_ROUTINES)): a KotOR I
//! registry leaves them unbound. Nothing here names a script or a game.

use cotoroid_ncs::NssType;
use cotoroid_ncs::vm::{ActionCall, ActionHandler, HostError, HostValue};

use crate::world::World;

type R = Result<HostValue, HostError>;

use NssType::{Int as I, String as S};

/// `(name, return type, parameter types, handler)` of every routine of this
/// file (KotOR II `nwscript.nss` signatures).
pub(super) const TABLE: &[(&str, NssType, &[NssType], ActionHandler<World>)] = &[
    ("GetScriptParameter", I, &[I], get_script_parameter),
    (
        "GetScriptStringParameter",
        S,
        &[],
        get_script_string_parameter,
    ),
];

/// The latest bound tuple.
fn current(w: &World) -> Option<&crate::dialogue::ScriptCallParams> {
    Some(&w.script.as_deref()?.dialogue.bound_params)
}

fn get_script_parameter(w: &mut World, c: ActionCall<'_>) -> R {
    let index = match c.args.first() {
        Some(HostValue::Int(v)) => *v,
        _ => 0,
    };
    Ok(HostValue::Int(current(w).map_or(0, |p| p.int(index))))
}

fn get_script_string_parameter(w: &mut World, _c: ActionCall<'_>) -> R {
    let text = current(w).map_or("", |p| p.text.as_str());
    Ok(HostValue::String(text.into()))
}
