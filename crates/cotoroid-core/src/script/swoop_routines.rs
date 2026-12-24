// SPDX-License-Identifier: GPL-3.0-or-later

//! KotOR II's swoop upgrade routines (`specs/minigame.md`
//! `SWU-`): `SWMG_GetSwoopUpgrade` and `ShowSwoopUpgradeScreen`. Both are
//! optional against a registry
//! ([`ONE_GAME_ROUTINES`](super::routines::ONE_GAME_ROUTINES)).
//!
//! Nothing here names a module, tag, resref or script of the game.

use cotoroid_ncs::NssType;
use cotoroid_ncs::vm::{ActionCall, ActionHandler, HostError, HostValue, Vector};

use crate::world::World;

type R = Result<HostValue, HostError>;

use NssType::{Float as F, Int as I, Object as O, Vector as V, Void};

/// `(name, return type, parameter types, handler)` of every routine of this
/// file (KotOR II `nwscript.nss` prototypes).
pub(super) const TABLE: &[(&str, NssType, &[NssType], ActionHandler<World>)] = &[
    ("SWMG_GetSwoopUpgrade", I, &[I], get_swoop_upgrade),
    (
        "ShowSwoopUpgradeScreen",
        Void,
        &[],
        show_swoop_upgrade_screen,
    ),
    // The race routines KotOR II added. Outside a real session
    // they answer the typed default and are counted.
    ("SWMG_SetJumpSpeed", Void, &[F], set_jump_speed),
    ("SWMG_PlayerApplyForce", Void, &[V], player_apply_force),
    ("SWMG_GetTrackPosition", V, &[O], get_track_position),
    ("SWMG_SetFollowerPosition", V, &[V], set_follower_position),
    (
        "SWMG_DestroyMiniGameObject",
        Void,
        &[O],
        destroy_minigame_object,
    ),
];

/// Counts a call the core answered with a default.
fn defaulted(w: &mut World, key: &str) {
    *w.party
        .stats
        .routine_defaults
        .entry(key.to_owned())
        .or_insert(0) += 1;
}

/// `SWMG_GetSwoopUpgrade(nSlot)`: the `level` column of the row equipped in
/// the slot; 0 for a slot out of range (counted).
fn get_swoop_upgrade(w: &mut World, c: ActionCall<'_>) -> R {
    let slot = match c.args.first() {
        Some(HostValue::Int(v)) => *v,
        _ => -1,
    };
    if !(0..i32::try_from(crate::minigame::SWOOP_SLOTS).unwrap_or(3)).contains(&slot) {
        defaulted(w, "SWMG_GetSwoopUpgrade");
    }
    Ok(HostValue::Int(w.swoop_upgrade_level(slot)))
}

/// `ShowSwoopUpgradeScreen()`: asks for the screen (v46, ADR-0066); a call
/// while it is open is counted as `swoop_upgrade_screen`.
fn show_swoop_upgrade_screen(w: &mut World, _c: ActionCall<'_>) -> R {
    if !w.swoop_request_screen() {
        defaulted(w, "swoop_upgrade_screen");
    }
    Ok(HostValue::Void)
}

/// The real session answers the five race routines; without one they are
/// counted defaults (the stand-in has no craft to move).
fn real_or_default(w: &mut World, c: &ActionCall<'_>, key: &str) -> Option<R> {
    let r = super::minigame_play_routines::dispatch(w, c);
    if r.is_none() {
        defaulted(w, key);
    }
    r
}

/// `SWMG_SetJumpSpeed(fSpeed)`:.
fn set_jump_speed(w: &mut World, c: ActionCall<'_>) -> R {
    real_or_default(w, &c, "SWMG_SetJumpSpeed").unwrap_or(Ok(HostValue::Void))
}

/// `SWMG_PlayerApplyForce(vForce)`:.
fn player_apply_force(w: &mut World, c: ActionCall<'_>) -> R {
    real_or_default(w, &c, "SWMG_PlayerApplyForce").unwrap_or(Ok(HostValue::Void))
}

/// `SWMG_GetTrackPosition(oFollower)`:.
fn get_track_position(w: &mut World, c: ActionCall<'_>) -> R {
    real_or_default(w, &c, "SWMG_GetTrackPosition")
        .unwrap_or_else(|| Ok(HostValue::Vector(Vector::default())))
}

/// `SWMG_SetFollowerPosition(vPos)`:.
fn set_follower_position(w: &mut World, c: ActionCall<'_>) -> R {
    real_or_default(w, &c, "SWMG_SetFollowerPosition")
        .unwrap_or_else(|| Ok(HostValue::Vector(Vector::default())))
}

/// `SWMG_DestroyMiniGameObject(oObject)`:.
fn destroy_minigame_object(w: &mut World, c: ActionCall<'_>) -> R {
    real_or_default(w, &c, "SWMG_DestroyMiniGameObject").unwrap_or(Ok(HostValue::Void))
}
