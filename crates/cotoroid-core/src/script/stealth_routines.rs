// SPDX-License-Identifier: GPL-3.0-or-later

//! The area's stealth XP flags (ADR-0024 amendment 7,
//! `specs/engine-actions.md`): `GetStealthXPEnabled`, `SetStealthXPEnabled`,
//! `GetMaxStealthXP`, `SetMaxStealthXP`, `GetStealthXPDecrement` and
//! `SetStealthXPDecrement`. `SetMaxStealthXP` only lowers the current pool to the new maximum
//! (ADR-0024 amendment 22). The award itself is
//! `AwardStealthXP` in `loose_end_routines.rs`.

use cotoroid_ncs::NssType;
use cotoroid_ncs::vm::{ActionCall, ActionHandler, HostError, HostValue};

use crate::world::World;

type R = Result<HostValue, HostError>;

use NssType::{Int as I, Void};

/// `(name, return type, parameter types, handler)` of this file.
pub(super) const TABLE: &[(&str, NssType, &[NssType], ActionHandler<World>)] = &[
    ("GetStealthXPEnabled", I, &[], get_enabled),
    ("SetStealthXPEnabled", Void, &[I], set_enabled),
    ("GetMaxStealthXP", I, &[], get_max),
    ("SetMaxStealthXP", Void, &[I], set_max),
    ("GetStealthXPDecrement", I, &[], get_decrement),
    ("SetStealthXPDecrement", Void, &[I], set_decrement),
];

fn arg(c: &ActionCall<'_>) -> i32 {
    match c.args.first() {
        Some(HostValue::Int(v)) => *v,
        _ => 0,
    }
}

fn get_enabled(w: &mut World, _c: ActionCall<'_>) -> R {
    Ok(HostValue::Int(i32::from(w.stealth.xp_enabled)))
}

fn set_enabled(w: &mut World, c: ActionCall<'_>) -> R {
    w.stealth.xp_enabled = arg(&c) != 0;
    Ok(HostValue::Void)
}

fn get_max(w: &mut World, _c: ActionCall<'_>) -> R {
    Ok(HostValue::Int(w.stealth.max_xp))
}

fn set_max(w: &mut World, c: ActionCall<'_>) -> R {
    let n = arg(&c).max(0);
    w.stealth.max_xp = n;
    w.objects.stealth_xp = w.objects.stealth_xp.clamp(0, n);
    Ok(HostValue::Void)
}

fn get_decrement(w: &mut World, _c: ActionCall<'_>) -> R {
    Ok(HostValue::Int(w.stealth.decrement))
}

fn set_decrement(w: &mut World, c: ActionCall<'_>) -> R {
    w.stealth.decrement = arg(&c).max(0);
    Ok(HostValue::Void)
}
