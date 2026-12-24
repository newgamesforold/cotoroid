// SPDX-License-Identifier: GPL-3.0-or-later

//! Surrender and group faction change (`specs/party.md`
//! section 14).
//!
//! * `ActionSurrenderToEnemies()` queues the surrender of the caller; it
//!   runs when the action reaches the front (`QuickAct::Surrender`) and does
//!   what `SurrenderToEnemies` does (`perception_routines.rs`).
//! * `SurrenderRetainBuffs()` is the same, now, and spares the effects the
//!   caller applied itself (ADR-0012 amendment 41).
//! * `SurrenderByFaction(nFactionFrom, nFactionTo)` and
//!   `ChangeFactionByFaction(nFactionFrom, nFactionTo)` move every creature
//!   (not the player) of one faction to another; the surrender also clears
//!   their actions and the attacks that were aimed at them
//!   (`World::change_faction_group`).
//!
//! Nothing here names a faction of the game: the numbers are the scripts'.

use cotoroid_ncs::NssType;
use cotoroid_ncs::vm::{ActionCall, ActionHandler, HostError, HostValue};
use cotoroid_protocol::ScriptObject;

use super::objects;
use super::routines::queue_action;
use super::state::{Action, QuickAct};
use crate::world::World;

type R = Result<HostValue, HostError>;

use NssType::{Int as I, Void};

/// `(name, return type, parameter types, handler)` of every routine of this
/// file (K1 `nwscript.nss` signatures).
pub(super) const TABLE: &[(&str, NssType, &[NssType], ActionHandler<World>)] = &[
    (
        "ActionSurrenderToEnemies",
        Void,
        &[],
        action_surrender_to_enemies,
    ),
    ("SurrenderRetainBuffs", Void, &[], surrender_retain_buffs),
    ("SurrenderByFaction", Void, &[I, I], surrender_by_faction),
    (
        "ChangeFactionByFaction",
        Void,
        &[I, I],
        change_faction_by_faction,
    ),
];

fn arg_int(c: &ActionCall<'_>, i: usize) -> i32 {
    match c.args.get(i) {
        Some(HostValue::Int(v)) => *v,
        _ => 0,
    }
}

fn caller(w: &World, c: &ActionCall<'_>) -> Option<ScriptObject> {
    objects::decode(c.context.caller).filter(|o| w.object_exists(*o))
}

/// `ActionSurrenderToEnemies()`: queued on the caller.
fn action_surrender_to_enemies(w: &mut World, c: ActionCall<'_>) -> R {
    let owner = caller(w, &c);
    queue_action(w, owner, Action::Quick(QuickAct::Surrender));
    Ok(HostValue::Void)
}

/// `SurrenderRetainBuffs`: at once, for the caller.
fn surrender_retain_buffs(w: &mut World, c: ActionCall<'_>) -> R {
    if let Some(ScriptObject::Entity(me)) = caller(w, &c) {
        w.surrender_to_enemies_of(me, true);
    }
    Ok(HostValue::Void)
}

/// `SurrenderByFaction(nFactionFrom, nFactionTo)`.
fn surrender_by_faction(w: &mut World, c: ActionCall<'_>) -> R {
    w.change_faction_group(arg_int(&c, 0), arg_int(&c, 1), true);
    Ok(HostValue::Void)
}

/// `ChangeFactionByFaction(nFactionFrom, nFactionTo)`.
fn change_faction_by_faction(w: &mut World, c: ActionCall<'_>) -> R {
    w.change_faction_group(arg_int(&c, 0), arg_int(&c, 1), false);
    Ok(HostValue::Void)
}
