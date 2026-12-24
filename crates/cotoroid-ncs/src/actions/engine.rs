// SPDX-License-Identifier: GPL-3.0-or-later

//! Constants of the engine build that scripts can query.
//!
//! `ShipBuild()` says whether the executable is a shipping build, which
//! scripts use to switch their debug output off. The routine takes no
//! argument and nothing in the world can change its answer, so it is
//! world-free. Cotoroid reimplements the retail executable, which is a
//! shipping build: the handler returns `TRUE`. (KotOR.js returns `FALSE`, so
//! that debug branches run; no other reference engine implements the
//! routine, and the retail behaviour is the one scripts were shipped
//! against. About 840 call sites in the K1CP scripts test it.)

use crate::binding::BindError;
use crate::nss::NssType;
use crate::vm::{ActionCall, HostError, HostValue};

use super::{ActionBinder, ActionEnv, add};

/// The value `ShipBuild()` returns (`TRUE`: a shipping build).
pub const SHIP_BUILD: i32 = 1;

fn ship_build<S: ActionEnv>(_env: &mut S, _call: ActionCall<'_>) -> Result<HostValue, HostError> {
    Ok(HostValue::Int(SHIP_BUILD))
}

pub(super) fn register<S: ActionEnv>(binder: &mut ActionBinder<S>) -> Result<(), BindError> {
    add(binder, "ShipBuild", NssType::Int, &[], ship_build::<S>)
}
