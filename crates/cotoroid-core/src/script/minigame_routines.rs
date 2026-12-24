// SPDX-License-Identifier: GPL-3.0-or-later

//! The minigame routines (`SWMG_*`, the module clock and a few sound and game
//! routines the minigame scripts call), bound by name and signature with the
//! core's other world routines. They answer from the stand-in's virtual
//! minigame ([`crate::minigame::Session`]); outside a session they answer
//! like the unimplemented ones (the typed default), except the clock, which
//! then reads the tick. ADR-0041, `specs/minigame.md`.
//!
//! Nothing here names a module, tag or resref of the game.

use cotoroid_ncs::NssType;
use cotoroid_ncs::vm::{
    ActionCall, ActionHandler, HostError, HostValue, ObjectId, ScriptString, Vector,
};

use crate::minigame::{FollowerRole, Session, decode_follower, encode_follower};
use crate::world::{TICK_RATE_HZ, World};

type R = Result<HostValue, HostError>;

use NssType::{Float as F, Int as I, Object as O, String as S, Vector as V, Void};

/// `(name, return type, parameter types, handler)` of every routine.
pub(super) const TABLE: &[(&str, NssType, &[NssType], ActionHandler<World>)] = &[
    // the clock
    ("GetTimeHour", I, &[], get_time_hour),
    ("GetTimeMinute", I, &[], get_time_minute),
    ("GetTimeSecond", I, &[], get_time_second),
    ("GetTimeMillisecond", I, &[], get_time_millisecond),
    ("EndGame", Void, &[I], end_game),
    // sounds the minigame scripts tune
    ("SoundObjectGetPitchVariance", F, &[O], no_float),
    (
        "SoundObjectSetFixedVariance",
        Void,
        &[O, F],
        set_fixed_variance,
    ),
    // the followers
    ("SWMG_GetPlayer", O, &[], get_player),
    ("SWMG_GetEnemyCount", I, &[], get_enemy_count),
    ("SWMG_GetEnemy", O, &[I], get_enemy),
    ("SWMG_GetObstacleCount", I, &[], get_obstacle_count),
    ("SWMG_GetObstacle", O, &[I], get_obstacle),
    ("SWMG_GetObjectByName", O, &[S], get_object_by_name),
    ("SWMG_GetObjectName", S, &[O], get_object_name),
    ("SWMG_IsFollower", I, &[O], is_follower),
    ("SWMG_IsPlayer", I, &[O], is_player),
    ("SWMG_IsEnemy", I, &[O], is_enemy),
    ("SWMG_IsTrigger", I, &[O], is_trigger),
    ("SWMG_IsObstacle", I, &[O], is_obstacle),
    ("SWMG_GetHitPoints", I, &[O], get_hit_points),
    ("SWMG_GetMaxHitPoints", I, &[O], get_max_hit_points),
    ("SWMG_SetMaxHitPoints", Void, &[O, I], set_max_hit_points),
    ("SWMG_SetFollowerHitPoints", Void, &[O, I], set_hit_points),
    (
        "SWMG_AdjustFollowerHitPoints",
        I,
        &[O, I, I],
        adjust_hit_points,
    ),
    ("SWMG_GetSphereRadius", F, &[O], get_sphere_radius),
    ("SWMG_SetSphereRadius", Void, &[O, F], no_op),
    ("SWMG_GetNumLoops", I, &[O], get_num_loops),
    ("SWMG_SetNumLoops", Void, &[O, I], no_op),
    ("SWMG_GetPosition", V, &[O], get_position),
    ("SWMG_GetGunBankCount", I, &[O], get_gun_bank_count),
    ("SWMG_GetIsInvulnerable", I, &[O], get_is_invulnerable),
    (
        "SWMG_StartInvulnerability",
        Void,
        &[O],
        start_invulnerability,
    ),
    // what the running script is about
    ("SWMG_GetLastFollowerHit", O, &[], get_last_follower_hit),
    ("SWMG_GetLastObstacleHit", O, &[], no_object),
    ("SWMG_GetLastHPChange", I, &[], get_last_hp_change),
    ("SWMG_GetLastEvent", S, &[], no_string),
    ("SWMG_GetLastEventModelName", S, &[], no_string),
    ("SWMG_OnDamage", Void, &[], on_damage),
    ("SWMG_OnDeath", Void, &[], on_death),
    ("SWMG_OnBulletHit", Void, &[], no_op),
    ("SWMG_OnObstacleHit", Void, &[], no_op),
    // the player's craft
    ("SWMG_GetPlayerSpeed", F, &[], get_speed),
    ("SWMG_SetPlayerSpeed", Void, &[F], set_speed),
    ("SWMG_GetPlayerMinSpeed", F, &[], get_min_speed),
    ("SWMG_SetPlayerMinSpeed", Void, &[F], set_min_speed),
    ("SWMG_GetPlayerMaxSpeed", F, &[], get_max_speed),
    ("SWMG_SetPlayerMaxSpeed", Void, &[F], set_max_speed),
    ("SWMG_GetPlayerAccelerationPerSecond", F, &[], get_accel),
    ("SWMG_SetPlayerAccelerationPerSecond", Void, &[F], set_accel),
    ("SWMG_GetLateralAccelerationPerSecond", F, &[], get_lateral),
    (
        "SWMG_SetLateralAccelerationPerSecond",
        Void,
        &[F],
        set_lateral,
    ),
    ("SWMG_GetPlayerInvincibility", F, &[], get_invincibility),
    ("SWMG_SetPlayerInvincibility", Void, &[F], set_invincibility),
    ("SWMG_GetPlayerOffset", V, &[], get_offset),
    ("SWMG_SetPlayerOffset", Void, &[V], set_offset),
    ("SWMG_GetPlayerOrigin", V, &[], get_origin),
    ("SWMG_SetPlayerOrigin", Void, &[V], set_origin),
    ("SWMG_GetPlayerTunnelPos", V, &[], get_tunnel_pos),
    ("SWMG_SetPlayerTunnelPos", Void, &[V], set_tunnel_pos),
    ("SWMG_GetPlayerTunnelNeg", V, &[], get_tunnel_neg),
    ("SWMG_SetPlayerTunnelNeg", Void, &[V], set_tunnel_neg),
    ("SWMG_GetPlayerTunnelInfinite", V, &[], get_tunnel_inf),
    ("SWMG_SetPlayerTunnelInfinite", Void, &[V], set_tunnel_inf),
    ("SWMG_GetCameraNearClip", F, &[], get_near_clip),
    ("SWMG_GetCameraFarClip", F, &[], get_far_clip),
    ("SWMG_SetCameraClip", Void, &[F, F], set_clip),
    // presentation (nothing to show)
    ("SWMG_PlayAnimation", Void, &[O, S, I, I, I], no_op),
    ("SWMG_RemoveAnimation", Void, &[O, S], no_op),
    ("SWMG_SetSpeedBlurEffect", Void, &[I, F], no_op),
];

// ---- helpers --------------------------------------------------------------------

fn note(w: &mut World, c: &ActionCall<'_>) {
    *w.minigame
        .stats
        .routine_calls
        .entry(c.routine.name.clone())
        .or_insert(0) += 1;
}

/// The follower an object argument names. A script of a follower runs with the
/// module as its caller (`ScriptObject` has no follower), so the module
/// handle stands for the follower the running script is about
/// (`OBJECT_SELF`).
fn follower(w: &World, c: &ActionCall<'_>, i: usize) -> Option<usize> {
    match c.args.get(i) {
        Some(HostValue::Object(o)) => decode_follower(*o).or_else(|| {
            (super::objects::decode(*o) == Some(cotoroid_protocol::ScriptObject::Module))
                .then(|| w.minigame.session.as_ref().and_then(|s| s.current))
                .flatten()
        }),
        _ => None,
    }
}

fn float(c: &ActionCall<'_>, i: usize) -> f32 {
    match c.args.get(i) {
        Some(HostValue::Float(v)) => *v,
        _ => 0.0,
    }
}

fn int(c: &ActionCall<'_>, i: usize) -> i32 {
    match c.args.get(i) {
        Some(HostValue::Int(v)) => *v,
        _ => 0,
    }
}

fn vector(c: &ActionCall<'_>, i: usize) -> [f32; 3] {
    match c.args.get(i) {
        Some(HostValue::Vector(v)) => [v.x, v.y, v.z],
        _ => [0.0; 3],
    }
}

fn vec3(v: [f32; 3]) -> HostValue {
    HostValue::Vector(Vector {
        x: v[0],
        y: v[1],
        z: v[2],
    })
}

fn session(w: &mut World) -> Option<&mut Session> {
    w.minigame.session.as_mut()
}

fn role(w: &World, index: usize) -> Option<FollowerRole> {
    let decl = w.minigame.decl.as_ref()?;
    if index == 0 {
        Some(FollowerRole::Player)
    } else if index <= decl.enemies.len() {
        Some(FollowerRole::Enemy)
    } else if index < decl.follower_count() {
        Some(FollowerRole::Obstacle)
    } else {
        None
    }
}

fn done() -> R {
    Ok(HostValue::Void)
}

fn invalid() -> R {
    Ok(HostValue::Object(ObjectId::INVALID))
}

// ---- the clock ------------------------------------------------------------------

/// The time of day in milliseconds: the session's virtual clock, else the
/// tick (`tick * 1000 / 60`).
fn day_ms(w: &World) -> u64 {
    match w.minigame.session.as_ref() {
        Some(s) => s.day_ms(),
        None => (w.tick().0.saturating_mul(1000) / u64::from(TICK_RATE_HZ)) % 86_400_000,
    }
}

fn get_time_hour(w: &mut World, c: ActionCall<'_>) -> R {
    if let Some(r) = super::minigame_play_routines::dispatch(w, &c) {
        return r;
    }
    note(w, &c);
    Ok(HostValue::Int(
        i32::try_from(day_ms(w) / 3_600_000).unwrap_or(0),
    ))
}

fn get_time_minute(w: &mut World, c: ActionCall<'_>) -> R {
    if let Some(r) = super::minigame_play_routines::dispatch(w, &c) {
        return r;
    }
    note(w, &c);
    Ok(HostValue::Int(
        i32::try_from(day_ms(w) / 60_000 % 60).unwrap_or(0),
    ))
}

fn get_time_second(w: &mut World, c: ActionCall<'_>) -> R {
    if let Some(r) = super::minigame_play_routines::dispatch(w, &c) {
        return r;
    }
    note(w, &c);
    Ok(HostValue::Int(
        i32::try_from(day_ms(w) / 1000 % 60).unwrap_or(0),
    ))
}

fn get_time_millisecond(w: &mut World, c: ActionCall<'_>) -> R {
    if let Some(r) = super::minigame_play_routines::dispatch(w, &c) {
        return r;
    }
    note(w, &c);
    Ok(HostValue::Int(i32::try_from(day_ms(w) % 1000).unwrap_or(0)))
}

/// `EndGame(nShowEndGameGui)`: the game is over (the
/// turret game's loss). Counted; the first call sends
/// [`cotoroid_protocol::CoreEvent::GameEnded`] and the world keeps the tick
/// ([`World::game_ended`]); the event's kind says whether a script had started
/// the credit sequence (the campaign's end, ADR-0050) or not (a loss: a
/// frontend shows its game-over screen).
fn end_game(w: &mut World, c: ActionCall<'_>) -> R {
    if let Some(r) = super::minigame_play_routines::dispatch(w, &c) {
        return r;
    }
    note(w, &c);
    let show = int(&c, 0);
    *w.minigame.stats.end_game.entry(show).or_insert(0) += 1;
    w.end_game(show != 0);
    done()
}

// ---- no-ops and defaults ----------------------------------------------------------

/// `SoundObjectSetFixedVariance(object, M)`: the race script's meter value for the
/// engine sound. The core keeps no sound state; it tells the frontend the playback
/// rate (`1 + M/3`) through a presentation change.
fn set_fixed_variance(w: &mut World, c: ActionCall<'_>) -> R {
    note(w, &c);
    super::presentation_routines::sound_object_set_fixed_variance(w, &c)
}

fn no_op(w: &mut World, c: ActionCall<'_>) -> R {
    if let Some(r) = super::minigame_play_routines::dispatch(w, &c) {
        return r;
    }
    note(w, &c);
    done()
}

fn no_float(w: &mut World, c: ActionCall<'_>) -> R {
    if let Some(r) = super::minigame_play_routines::dispatch(w, &c) {
        return r;
    }
    note(w, &c);
    Ok(HostValue::Float(0.0))
}

fn no_object(w: &mut World, c: ActionCall<'_>) -> R {
    if let Some(r) = super::minigame_play_routines::dispatch(w, &c) {
        return r;
    }
    note(w, &c);
    invalid()
}

fn no_string(w: &mut World, c: ActionCall<'_>) -> R {
    if let Some(r) = super::minigame_play_routines::dispatch(w, &c) {
        return r;
    }
    note(w, &c);
    Ok(HostValue::String(ScriptString::from("")))
}

// ---- the followers --------------------------------------------------------------

fn get_player(w: &mut World, c: ActionCall<'_>) -> R {
    if let Some(r) = super::minigame_play_routines::dispatch(w, &c) {
        return r;
    }
    note(w, &c);
    if w.minigame.decl.is_some() {
        Ok(HostValue::Object(encode_follower(0)))
    } else {
        invalid()
    }
}

fn get_enemy_count(w: &mut World, c: ActionCall<'_>) -> R {
    if let Some(r) = super::minigame_play_routines::dispatch(w, &c) {
        return r;
    }
    note(w, &c);
    let n = w.minigame.decl.as_ref().map_or(0, |d| d.enemies.len());
    Ok(HostValue::Int(i32::try_from(n).unwrap_or(0)))
}

fn get_enemy(w: &mut World, c: ActionCall<'_>) -> R {
    if let Some(r) = super::minigame_play_routines::dispatch(w, &c) {
        return r;
    }
    note(w, &c);
    let n = w.minigame.decl.as_ref().map_or(0, |d| d.enemies.len());
    match usize::try_from(int(&c, 0)) {
        Ok(i) if i < n => Ok(HostValue::Object(encode_follower(1 + i))),
        _ => invalid(),
    }
}

fn get_obstacle_count(w: &mut World, c: ActionCall<'_>) -> R {
    if let Some(r) = super::minigame_play_routines::dispatch(w, &c) {
        return r;
    }
    note(w, &c);
    let n = w.minigame.decl.as_ref().map_or(0, |d| d.obstacles.len());
    Ok(HostValue::Int(i32::try_from(n).unwrap_or(0)))
}

fn get_obstacle(w: &mut World, c: ActionCall<'_>) -> R {
    if let Some(r) = super::minigame_play_routines::dispatch(w, &c) {
        return r;
    }
    note(w, &c);
    let Some(d) = w.minigame.decl.as_ref() else {
        return invalid();
    };
    match usize::try_from(int(&c, 0)) {
        Ok(i) if i < d.obstacles.len() => {
            Ok(HostValue::Object(encode_follower(1 + d.enemies.len() + i)))
        }
        _ => invalid(),
    }
}

fn get_object_by_name(w: &mut World, c: ActionCall<'_>) -> R {
    if let Some(r) = super::minigame_play_routines::dispatch(w, &c) {
        return r;
    }
    note(w, &c);
    let name = match c.args.first() {
        Some(HostValue::String(s)) => String::from_utf8_lossy(s.as_bytes())
            .trim()
            .to_ascii_lowercase(),
        _ => String::new(),
    };
    let found = w.minigame.decl.as_ref().and_then(|d| {
        d.followers()
            .position(|f| !f.name.is_empty() && f.name == name)
    });
    match found {
        Some(i) => Ok(HostValue::Object(encode_follower(i))),
        None => invalid(),
    }
}

fn get_object_name(w: &mut World, c: ActionCall<'_>) -> R {
    if let Some(r) = super::minigame_play_routines::dispatch(w, &c) {
        return r;
    }
    note(w, &c);
    let name = follower(w, &c, 0)
        .and_then(|i| {
            w.minigame
                .decl
                .as_ref()
                .and_then(|d| d.followers().nth(i).map(|f| f.name.clone()))
        })
        .unwrap_or_default();
    Ok(HostValue::String(ScriptString::from(name.as_str())))
}

fn is_role(w: &mut World, c: &ActionCall<'_>, want: FollowerRole) -> R {
    note(w, c);
    let yes = follower(w, c, 0).and_then(|i| role(w, i)) == Some(want);
    Ok(HostValue::Int(i32::from(yes)))
}

fn is_follower(w: &mut World, c: ActionCall<'_>) -> R {
    if let Some(r) = super::minigame_play_routines::dispatch(w, &c) {
        return r;
    }
    note(w, &c);
    let yes = follower(w, &c, 0).and_then(|i| role(w, i)).is_some();
    Ok(HostValue::Int(i32::from(yes)))
}

fn is_player(w: &mut World, c: ActionCall<'_>) -> R {
    if let Some(r) = super::minigame_play_routines::dispatch(w, &c) {
        return r;
    }
    is_role(w, &c, FollowerRole::Player)
}

fn is_enemy(w: &mut World, c: ActionCall<'_>) -> R {
    if let Some(r) = super::minigame_play_routines::dispatch(w, &c) {
        return r;
    }
    is_role(w, &c, FollowerRole::Enemy)
}

fn is_obstacle(w: &mut World, c: ActionCall<'_>) -> R {
    if let Some(r) = super::minigame_play_routines::dispatch(w, &c) {
        return r;
    }
    is_role(w, &c, FollowerRole::Obstacle)
}

/// `SWMG_IsTrigger`: an enemy the area marks as a trigger (a pickup).
fn is_trigger(w: &mut World, c: ActionCall<'_>) -> R {
    if let Some(r) = super::minigame_play_routines::dispatch(w, &c) {
        return r;
    }
    note(w, &c);
    let yes = follower(w, &c, 0).is_some_and(|i| {
        w.minigame
            .decl
            .as_ref()
            .is_some_and(|d| i >= 1 && i <= d.enemies.len() && d.enemies[i - 1].trigger)
    });
    Ok(HostValue::Int(i32::from(yes)))
}

fn get_hit_points(w: &mut World, c: ActionCall<'_>) -> R {
    if let Some(r) = super::minigame_play_routines::dispatch(w, &c) {
        return r;
    }
    note(w, &c);
    let hp = follower(w, &c, 0)
        .and_then(|i| session(w).and_then(|s| s.hp.get(i).copied()))
        .unwrap_or(0);
    Ok(HostValue::Int(hp))
}

fn get_max_hit_points(w: &mut World, c: ActionCall<'_>) -> R {
    if let Some(r) = super::minigame_play_routines::dispatch(w, &c) {
        return r;
    }
    note(w, &c);
    let hp = follower(w, &c, 0)
        .and_then(|i| session(w).and_then(|s| s.max_hp.get(i).copied()))
        .unwrap_or(0);
    Ok(HostValue::Int(hp))
}

fn set_max_hit_points(w: &mut World, c: ActionCall<'_>) -> R {
    if let Some(r) = super::minigame_play_routines::dispatch(w, &c) {
        return r;
    }
    note(w, &c);
    let v = int(&c, 1);
    if let (Some(i), Some(s)) = (follower(w, &c, 0), session(w))
        && let Some(m) = s.max_hp.get_mut(i)
    {
        *m = v;
    }
    done()
}

fn set_hit_points(w: &mut World, c: ActionCall<'_>) -> R {
    if let Some(r) = super::minigame_play_routines::dispatch(w, &c) {
        return r;
    }
    note(w, &c);
    let v = int(&c, 1);
    if let (Some(i), Some(s)) = (follower(w, &c, 0), session(w))
        && let Some(h) = s.hp.get_mut(i)
    {
        *h = v;
    }
    done()
}

/// `SWMG_AdjustFollowerHitPoints(oFollower, nHP, nAbsolute)`: adds `nHP`, or
/// sets it when `nAbsolute` is not 0; returns the new hit points.
fn adjust_hit_points(w: &mut World, c: ActionCall<'_>) -> R {
    if let Some(r) = super::minigame_play_routines::dispatch(w, &c) {
        return r;
    }
    note(w, &c);
    let (delta, absolute) = (int(&c, 1), int(&c, 2) != 0);
    let mut now = 0;
    if let (Some(i), Some(s)) = (follower(w, &c, 0), session(w))
        && let Some(h) = s.hp.get_mut(i)
    {
        *h = if absolute {
            delta
        } else {
            h.saturating_add(delta)
        };
        now = *h;
    }
    Ok(HostValue::Int(now))
}

fn get_sphere_radius(w: &mut World, c: ActionCall<'_>) -> R {
    if let Some(r) = super::minigame_play_routines::dispatch(w, &c) {
        return r;
    }
    note(w, &c);
    let r = follower(w, &c, 0)
        .and_then(|i| {
            w.minigame
                .decl
                .as_ref()
                .and_then(|d| d.followers().nth(i).map(|f| f.sphere_radius))
        })
        .unwrap_or(0.0);
    Ok(HostValue::Float(r))
}

fn get_num_loops(w: &mut World, c: ActionCall<'_>) -> R {
    if let Some(r) = super::minigame_play_routines::dispatch(w, &c) {
        return r;
    }
    note(w, &c);
    let n = follower(w, &c, 0)
        .and_then(|i| {
            w.minigame
                .decl
                .as_ref()
                .and_then(|d| d.followers().nth(i).map(|f| f.num_loops))
        })
        .unwrap_or(0);
    Ok(HostValue::Int(n))
}

fn get_gun_bank_count(w: &mut World, c: ActionCall<'_>) -> R {
    if let Some(r) = super::minigame_play_routines::dispatch(w, &c) {
        return r;
    }
    note(w, &c);
    let n = follower(w, &c, 0)
        .and_then(|i| {
            w.minigame
                .decl
                .as_ref()
                .and_then(|d| d.followers().nth(i).map(|f| f.gun_banks.len()))
        })
        .unwrap_or(0);
    Ok(HostValue::Int(i32::try_from(n).unwrap_or(0)))
}

/// `SWMG_GetPosition(oFollower)`: the player's position along the track; the
/// other followers have none in the virtual minigame (the origin).
fn get_position(w: &mut World, c: ActionCall<'_>) -> R {
    if let Some(r) = super::minigame_play_routines::dispatch(w, &c) {
        return r;
    }
    note(w, &c);
    let p = match (follower(w, &c, 0), session(w)) {
        (Some(0), Some(s)) => s.position,
        _ => [0.0; 3],
    };
    Ok(vec3(p))
}

fn get_is_invulnerable(w: &mut World, c: ActionCall<'_>) -> R {
    if let Some(r) = super::minigame_play_routines::dispatch(w, &c) {
        return r;
    }
    note(w, &c);
    let yes = match (follower(w, &c, 0), session(w)) {
        (Some(i), Some(s)) => s.invulnerable_until.get(i).is_some_and(|t| *t > s.clock_ms),
        _ => false,
    };
    Ok(HostValue::Int(i32::from(yes)))
}

fn start_invulnerability(w: &mut World, c: ActionCall<'_>) -> R {
    if let Some(r) = super::minigame_play_routines::dispatch(w, &c) {
        return r;
    }
    note(w, &c);
    if let (Some(i), Some(s)) = (follower(w, &c, 0), session(w)) {
        let until = s
            .clock_ms
            .saturating_add((f64::from(s.invincibility.max(0.0)) * 1000.0) as u64);
        if let Some(t) = s.invulnerable_until.get_mut(i) {
            *t = until;
        }
    }
    done()
}

fn get_last_follower_hit(w: &mut World, c: ActionCall<'_>) -> R {
    if let Some(r) = super::minigame_play_routines::dispatch(w, &c) {
        return r;
    }
    note(w, &c);
    match session(w).and_then(|s| s.last_follower_hit) {
        Some(i) => Ok(HostValue::Object(encode_follower(i))),
        None => invalid(),
    }
}

fn get_last_hp_change(w: &mut World, c: ActionCall<'_>) -> R {
    if let Some(r) = super::minigame_play_routines::dispatch(w, &c) {
        return r;
    }
    note(w, &c);
    Ok(HostValue::Int(session(w).map_or(0, |s| s.last_hp_change)))
}

/// `SWMG_OnDamage()`: the default damage handling of the follower the script
/// is about: the change of the hit that runs the script is applied, once
/// (until then the script sees the hit points from before the hit).
fn on_damage(w: &mut World, c: ActionCall<'_>) -> R {
    if let Some(r) = super::minigame_play_routines::dispatch(w, &c) {
        return r;
    }
    note(w, &c);
    if let Some(s) = session(w)
        && let Some((i, change)) = s.pending_damage
        && s.current == Some(i)
    {
        s.pending_damage = None;
        if let Some(h) = s.hp.get_mut(i) {
            *h = h.saturating_add(change);
        }
    }
    done()
}

/// `SWMG_OnDeath()`: the default death handling: the follower is destroyed.
fn on_death(w: &mut World, c: ActionCall<'_>) -> R {
    if let Some(r) = super::minigame_play_routines::dispatch(w, &c) {
        return r;
    }
    note(w, &c);
    if let Some(s) = session(w)
        && let Some(i) = s.current
    {
        if let Some(h) = s.hp.get_mut(i) {
            *h = 0;
        }
        if let Some(d) = s.dead.get_mut(i) {
            *d = true;
        }
    }
    done()
}

// ---- the player's craft -----------------------------------------------------------

macro_rules! float_field {
    ($get:ident, $set:ident, $field:ident) => {
        fn $get(w: &mut World, c: ActionCall<'_>) -> R {
            if let Some(r) = super::minigame_play_routines::dispatch(w, &c) {
                return r;
            }
            note(w, &c);
            Ok(HostValue::Float(session(w).map_or(0.0, |s| s.$field)))
        }
        fn $set(w: &mut World, c: ActionCall<'_>) -> R {
            if let Some(r) = super::minigame_play_routines::dispatch(w, &c) {
                return r;
            }
            note(w, &c);
            let v = float(&c, 0);
            if let Some(s) = session(w) {
                s.$field = v;
            }
            done()
        }
    };
}

macro_rules! vector_field {
    ($get:ident, $set:ident, $field:ident) => {
        fn $get(w: &mut World, c: ActionCall<'_>) -> R {
            if let Some(r) = super::minigame_play_routines::dispatch(w, &c) {
                return r;
            }
            note(w, &c);
            Ok(vec3(session(w).map_or([0.0; 3], |s| s.$field)))
        }
        fn $set(w: &mut World, c: ActionCall<'_>) -> R {
            if let Some(r) = super::minigame_play_routines::dispatch(w, &c) {
                return r;
            }
            note(w, &c);
            let v = vector(&c, 0);
            if let Some(s) = session(w) {
                s.$field = v;
            }
            done()
        }
    };
}

float_field!(get_speed, set_speed, speed);
float_field!(get_min_speed, set_min_speed, min_speed);
float_field!(get_max_speed, set_max_speed, max_speed);
float_field!(get_accel, set_accel, accel);
float_field!(get_lateral, set_lateral, lateral_accel);
float_field!(get_invincibility, set_invincibility, invincibility);
vector_field!(get_offset, set_offset, offset);
vector_field!(get_origin, set_origin, origin);
vector_field!(get_tunnel_pos, set_tunnel_pos, tunnel_pos);
vector_field!(get_tunnel_neg, set_tunnel_neg, tunnel_neg);
vector_field!(get_tunnel_inf, set_tunnel_inf, tunnel_inf);

fn get_near_clip(w: &mut World, c: ActionCall<'_>) -> R {
    if let Some(r) = super::minigame_play_routines::dispatch(w, &c) {
        return r;
    }
    note(w, &c);
    Ok(HostValue::Float(session(w).map_or(0.0, |s| s.clip.0)))
}

fn get_far_clip(w: &mut World, c: ActionCall<'_>) -> R {
    if let Some(r) = super::minigame_play_routines::dispatch(w, &c) {
        return r;
    }
    note(w, &c);
    Ok(HostValue::Float(session(w).map_or(0.0, |s| s.clip.1)))
}

fn set_clip(w: &mut World, c: ActionCall<'_>) -> R {
    if let Some(r) = super::minigame_play_routines::dispatch(w, &c) {
        return r;
    }
    note(w, &c);
    let (near, far) = (float(&c, 0), float(&c, 1));
    if let Some(s) = session(w) {
        s.clip = (near, far);
    }
    done()
}
