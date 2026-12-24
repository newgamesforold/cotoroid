// SPDX-License-Identifier: GPL-3.0-or-later

//! The minigame routines as the real session answers them (ADR-0049 decision
//! 11). The table is the stand-in's (`minigame_routines.rs`); each of its
//! handlers first offers the call to [`dispatch`], which answers it when a
//! real session is open and otherwise returns `None`, so the stand-in's own
//! code runs unchanged.
//!
//! This is the routine boundary: floats are read from the script and written
//! back here and nowhere else in the real game. Values are quantised once, on
//! the way in, and `micro as f64 / 1e6` on the way out.

use cotoroid_ncs::vm::{ActionCall, HostError, HostValue, ObjectId, ScriptString, Vector};
use cotoroid_protocol::{CoreEvent, MinigameKind};

use crate::minigame::play::fixed::{micro_from_f32, micro_to_f32};
use crate::minigame::{FollowerRole, decode_follower, encode_follower};
use crate::world::World;

type R = Result<HostValue, HostError>;

fn done() -> R {
    Ok(HostValue::Void)
}

fn invalid() -> R {
    Ok(HostValue::Object(ObjectId::INVALID))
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

fn vector(c: &ActionCall<'_>, i: usize) -> [i64; 3] {
    match c.args.get(i) {
        Some(HostValue::Vector(v)) => [
            micro_from_f32(v.x),
            micro_from_f32(v.y),
            micro_from_f32(v.z),
        ],
        _ => [0; 3],
    }
}

fn vec3(v: [i64; 3]) -> HostValue {
    HostValue::Vector(Vector {
        x: micro_to_f32(v[0]),
        y: micro_to_f32(v[1]),
        z: micro_to_f32(v[2]),
    })
}

/// Millimetres as a script's units.
fn units(mm: i64) -> f32 {
    micro_to_f32(mm.saturating_mul(1000))
}

/// The follower an object argument names; the module handle stands for the
/// follower whose script is running (`OBJECT_SELF`).
fn follower(w: &World, c: &ActionCall<'_>, i: usize) -> Option<usize> {
    let p = w.minigame.play.as_ref()?;
    let n = p.followers.len();
    match c.args.get(i) {
        Some(HostValue::Object(o)) => decode_follower(*o)
            .or_else(|| {
                (crate::script::objects::decode(*o)
                    == Some(cotoroid_protocol::ScriptObject::Module))
                .then_some(p.current)
                .flatten()
            })
            .filter(|i| *i < n),
        _ => None,
    }
}

fn note(w: &mut World, c: &ActionCall<'_>) {
    *w.minigame
        .stats
        .routine_calls
        .entry(c.routine.name.clone())
        .or_insert(0) += 1;
}

fn follower_u16(i: usize) -> u16 {
    u16::try_from(i).unwrap_or(u16::MAX)
}

/// Answers `c` from the real session, or `None` when none is open or the
/// routine is not one the real game answers.
pub(super) fn dispatch(w: &mut World, c: &ActionCall<'_>) -> Option<R> {
    w.minigame.play.as_ref()?;
    let name = c.routine.name.as_str();
    let known = matches!(
        name,
        "GetTimeHour"
            | "GetTimeMinute"
            | "GetTimeSecond"
            | "GetTimeMillisecond"
            | "SWMG_GetPlayer"
            | "SWMG_GetEnemyCount"
            | "SWMG_GetEnemy"
            | "SWMG_GetObstacleCount"
            | "SWMG_GetObstacle"
            | "SWMG_GetObjectByName"
            | "SWMG_GetObjectName"
            | "SWMG_IsFollower"
            | "SWMG_IsPlayer"
            | "SWMG_IsEnemy"
            | "SWMG_IsTrigger"
            | "SWMG_IsObstacle"
            | "SWMG_GetHitPoints"
            | "SWMG_GetMaxHitPoints"
            | "SWMG_SetMaxHitPoints"
            | "SWMG_SetFollowerHitPoints"
            | "SWMG_AdjustFollowerHitPoints"
            | "SWMG_GetSphereRadius"
            | "SWMG_GetNumLoops"
            | "SWMG_GetPosition"
            | "SWMG_GetGunBankCount"
            | "SWMG_GetIsInvulnerable"
            | "SWMG_StartInvulnerability"
            | "SWMG_GetLastFollowerHit"
            | "SWMG_GetLastObstacleHit"
            | "SWMG_GetLastHPChange"
            | "SWMG_OnDamage"
            | "SWMG_OnDeath"
            | "SWMG_GetPlayerSpeed"
            | "SWMG_SetPlayerSpeed"
            | "SWMG_GetPlayerMinSpeed"
            | "SWMG_SetPlayerMinSpeed"
            | "SWMG_GetPlayerMaxSpeed"
            | "SWMG_SetPlayerMaxSpeed"
            | "SWMG_GetPlayerAccelerationPerSecond"
            | "SWMG_SetPlayerAccelerationPerSecond"
            | "SWMG_GetLateralAccelerationPerSecond"
            | "SWMG_SetLateralAccelerationPerSecond"
            | "SWMG_GetPlayerInvincibility"
            | "SWMG_SetPlayerInvincibility"
            | "SWMG_GetPlayerOffset"
            | "SWMG_SetPlayerOffset"
            | "SWMG_GetPlayerOrigin"
            | "SWMG_SetPlayerOrigin"
            | "SWMG_GetPlayerTunnelPos"
            | "SWMG_SetPlayerTunnelPos"
            | "SWMG_GetPlayerTunnelNeg"
            | "SWMG_SetPlayerTunnelNeg"
            | "SWMG_GetPlayerTunnelInfinite"
            | "SWMG_SetPlayerTunnelInfinite"
            | "SWMG_GetCameraNearClip"
            | "SWMG_GetCameraFarClip"
            | "SWMG_SetCameraClip"
            | "SWMG_PlayAnimation"
            | "SWMG_RemoveAnimation"
            | "SWMG_SetSpeedBlurEffect"
            | "SWMG_SetJumpSpeed"
            | "SWMG_PlayerApplyForce"
            | "SWMG_GetTrackPosition"
            | "SWMG_SetFollowerPosition"
            | "SWMG_DestroyMiniGameObject"
    );
    if !known {
        return None;
    }
    note(w, c);
    Some(answer(w, c, name))
}

fn answer(w: &mut World, c: &ActionCall<'_>, name: &str) -> R {
    let tick = w.tick;
    let me = follower(w, c, 0);
    let enemies = w.play_enemy_count();
    let Some(p) = w.minigame.play.as_mut() else {
        return done();
    };
    let day = p.day_ms();
    let int_ret = |v: i64| Ok(HostValue::Int(i32::try_from(v).unwrap_or(0)));
    match name {
        "GetTimeHour" => int_ret(i64::try_from(day / 3_600_000).unwrap_or(0)),
        "GetTimeMinute" => int_ret(i64::try_from(day / 60_000 % 60).unwrap_or(0)),
        "GetTimeSecond" => int_ret(i64::try_from(day / 1000 % 60).unwrap_or(0)),
        "GetTimeMillisecond" => int_ret(i64::try_from(day % 1000).unwrap_or(0)),
        "SWMG_GetPlayer" => Ok(HostValue::Object(encode_follower(0))),
        "SWMG_GetEnemyCount" => int_ret(i64::try_from(enemies).unwrap_or(0)),
        "SWMG_GetEnemy" => match usize::try_from(int(c, 0)) {
            Ok(i) if i < enemies => Ok(HostValue::Object(encode_follower(1 + i))),
            _ => invalid(),
        },
        "SWMG_GetObstacleCount" => {
            let n = p
                .compiled
                .followers
                .iter()
                .filter(|f| f.role == FollowerRole::Obstacle)
                .count();
            int_ret(i64::try_from(n).unwrap_or(0))
        }
        "SWMG_GetObstacle" => {
            let first = 1 + p
                .compiled
                .followers
                .iter()
                .filter(|f| f.role == FollowerRole::Enemy)
                .count();
            let n = p.compiled.followers.len();
            match usize::try_from(int(c, 0)) {
                Ok(i) if first + i < n => Ok(HostValue::Object(encode_follower(first + i))),
                _ => invalid(),
            }
        }
        "SWMG_GetObjectByName" => {
            let want = match c.args.first() {
                Some(HostValue::String(s)) => String::from_utf8_lossy(s.as_bytes())
                    .trim()
                    .to_ascii_lowercase(),
                _ => String::new(),
            };
            match p
                .compiled
                .followers
                .iter()
                .position(|f| !f.name.is_empty() && f.name == want)
            {
                Some(i) => Ok(HostValue::Object(encode_follower(i))),
                None => invalid(),
            }
        }
        "SWMG_GetObjectName" => {
            let n = me
                .and_then(|i| p.compiled.followers.get(i).map(|f| f.name.clone()))
                .unwrap_or_default();
            Ok(HostValue::String(ScriptString::from(n.as_str())))
        }
        "SWMG_IsFollower" => int_ret(i64::from(me.is_some())),
        "SWMG_IsPlayer" | "SWMG_IsEnemy" | "SWMG_IsObstacle" => {
            let want = match name {
                "SWMG_IsPlayer" => FollowerRole::Player,
                "SWMG_IsEnemy" => FollowerRole::Enemy,
                _ => FollowerRole::Obstacle,
            };
            let r = me.and_then(|i| p.compiled.followers.get(i)).map(|f| f.role);
            int_ret(i64::from(r == Some(want)))
        }
        "SWMG_IsTrigger" => {
            let yes = me
                .and_then(|i| p.compiled.followers.get(i))
                .is_some_and(|f| f.role == FollowerRole::Enemy && f.trigger);
            int_ret(i64::from(yes))
        }
        "SWMG_GetHitPoints" => int_ret(me.map_or(0, |i| i64::from(p.followers[i].hp))),
        "SWMG_GetMaxHitPoints" => int_ret(me.map_or(0, |i| i64::from(p.followers[i].max_hp))),
        "SWMG_SetMaxHitPoints" => {
            if let Some(i) = me {
                p.followers[i].max_hp = int(c, 1);
            }
            done()
        }
        "SWMG_SetFollowerHitPoints" | "SWMG_AdjustFollowerHitPoints" => {
            let mut now = 0;
            if let Some(i) = me {
                let before = p.followers[i].hp;
                let v = int(c, 1);
                let absolute = name == "SWMG_SetFollowerHitPoints" || int(c, 2) != 0;
                p.followers[i].hp = if absolute {
                    v
                } else {
                    before.saturating_add(v)
                };
                now = p.followers[i].hp;
                let change = now.saturating_sub(before);
                if change != 0 {
                    w.out.push(CoreEvent::MinigameDamaged {
                        tick,
                        follower: follower_u16(i),
                        change,
                    });
                }
            }
            if name == "SWMG_SetFollowerHitPoints" {
                done()
            } else {
                Ok(HostValue::Int(now))
            }
        }
        "SWMG_GetSphereRadius" => Ok(HostValue::Float(units(
            me.map_or(0, |i| p.compiled.followers[i].radius_mm),
        ))),
        "SWMG_GetNumLoops" => {
            int_ret(me.map_or(0, |i| i64::from(p.compiled.followers[i].num_loops)))
        }
        "SWMG_GetPosition" => {
            let pos = me.map_or([0; 3], |i| p.followers[i].position);
            Ok(HostValue::Vector(Vector {
                x: units(pos[0]),
                y: units(pos[1]),
                z: units(pos[2]),
            }))
        }
        "SWMG_GetGunBankCount" => int_ret(me.map_or(0, |i| {
            i64::try_from(p.compiled.followers[i].banks.len()).unwrap_or(0)
        })),
        "SWMG_GetIsInvulnerable" => int_ret(i64::from(me.is_some_and(|i| p.invulnerable(i)))),
        "SWMG_StartInvulnerability" => {
            if let Some(i) = me {
                p.start_invulnerability(i);
            }
            done()
        }
        "SWMG_GetLastFollowerHit" => match p.last_follower_hit {
            Some(i) => Ok(HostValue::Object(encode_follower(i))),
            None => invalid(),
        },
        "SWMG_GetLastObstacleHit" => match p.last_obstacle_hit {
            Some(i) => Ok(HostValue::Object(encode_follower(i))),
            None => invalid(),
        },
        "SWMG_GetLastHPChange" => int_ret(i64::from(p.last_hp_change)),
        "SWMG_OnDamage" => {
            if let Some((i, change)) = p.pending_damage
                && p.current == Some(i)
            {
                p.pending_damage = None;
                p.followers[i].hp = p.followers[i].hp.saturating_add(change);
            }
            done()
        }
        "SWMG_OnDeath" => {
            if let Some(i) = p.current {
                p.followers[i].hp = 0;
                p.followers[i].dead = true;
            }
            done()
        }
        "SWMG_GetPlayerSpeed" => Ok(HostValue::Float(micro_to_f32(p.craft.speed))),
        "SWMG_SetPlayerSpeed" => {
            p.craft.speed = micro_from_f32(float(c, 0));
            done()
        }
        "SWMG_GetPlayerMinSpeed" => Ok(HostValue::Float(micro_to_f32(p.craft.min_speed))),
        "SWMG_SetPlayerMinSpeed" => {
            p.craft.min_speed = micro_from_f32(float(c, 0));
            done()
        }
        "SWMG_GetPlayerMaxSpeed" => Ok(HostValue::Float(micro_to_f32(p.craft.target_speed))),
        "SWMG_SetPlayerMaxSpeed" => {
            let v = micro_from_f32(float(c, 0));
            if v > p.craft.target_speed {
                p.craft.raises = p.craft.raises.saturating_add(1);
            }
            p.craft.target_speed = v;
            done()
        }
        "SWMG_GetPlayerAccelerationPerSecond" => Ok(HostValue::Float(micro_to_f32(p.craft.accel))),
        "SWMG_SetPlayerAccelerationPerSecond" => {
            p.craft.accel = micro_from_f32(float(c, 0));
            done()
        }
        "SWMG_GetLateralAccelerationPerSecond" => {
            Ok(HostValue::Float(micro_to_f32(p.craft.lateral_accel)))
        }
        "SWMG_SetLateralAccelerationPerSecond" => {
            p.craft.lateral_accel = micro_from_f32(float(c, 0));
            done()
        }
        "SWMG_GetPlayerInvincibility" => Ok(HostValue::Float(micro_to_f32(p.craft.invincibility))),
        "SWMG_SetPlayerInvincibility" => {
            p.craft.invincibility = micro_from_f32(float(c, 0));
            done()
        }
        "SWMG_GetPlayerOffset" => Ok(vec3(p.craft.offset)),
        "SWMG_SetPlayerOffset" => {
            p.craft.offset = vector(c, 0);
            done()
        }
        "SWMG_GetPlayerOrigin" => Ok(vec3(p.craft.origin)),
        "SWMG_SetPlayerOrigin" => {
            p.craft.origin = vector(c, 0);
            done()
        }
        "SWMG_GetPlayerTunnelPos" => Ok(vec3(p.craft.tunnel_pos)),
        "SWMG_SetPlayerTunnelPos" => {
            p.craft.tunnel_pos = vector(c, 0);
            done()
        }
        "SWMG_GetPlayerTunnelNeg" => Ok(vec3(p.craft.tunnel_neg)),
        "SWMG_SetPlayerTunnelNeg" => {
            p.craft.tunnel_neg = vector(c, 0);
            done()
        }
        "SWMG_GetPlayerTunnelInfinite" => Ok(vec3(p.craft.tunnel_inf.map(|v| v * 1_000_000))),
        "SWMG_SetPlayerTunnelInfinite" => {
            p.craft.tunnel_inf = vector(c, 0);
            done()
        }
        "SWMG_GetCameraNearClip" => Ok(HostValue::Float(units(p.clip_mm.0))),
        "SWMG_GetCameraFarClip" => Ok(HostValue::Float(units(p.clip_mm.1))),
        "SWMG_SetCameraClip" => {
            let near = crate::minigame::play::fixed::mm_from_unit_f32(float(c, 0));
            let far = crate::minigame::play::fixed::mm_from_unit_f32(float(c, 1));
            p.clip_mm = (near, far);
            done()
        }
        "SWMG_PlayAnimation" => {
            if let Some(i) = me {
                let animation = match c.args.get(1) {
                    Some(HostValue::String(s)) => {
                        String::from_utf8_lossy(s.as_bytes()).into_owned()
                    }
                    _ => String::new(),
                };
                w.out.push(CoreEvent::MinigameAnimation {
                    tick,
                    follower: follower_u16(i),
                    animation,
                    looping: int(c, 2),
                    queue: int(c, 3),
                    overlay: int(c, 4),
                });
            }
            done()
        }
        "SWMG_RemoveAnimation" => {
            if let Some(i) = me {
                let animation = match c.args.get(1) {
                    Some(HostValue::String(s)) => {
                        String::from_utf8_lossy(s.as_bytes()).into_owned()
                    }
                    _ => String::new(),
                };
                w.out.push(CoreEvent::MinigameAnimationRemoved {
                    tick,
                    follower: follower_u16(i),
                    animation,
                });
            }
            done()
        }
        "SWMG_SetSpeedBlurEffect" => {
            p.speed_blur_milli = (int(c, 0) != 0).then(|| {
                u32::try_from(micro_from_f32(float(c, 1)).max(0) / 1000).unwrap_or(u32::MAX)
            });
            done()
        }
        // KotOR II only (`ONE_GAME_ROUTINES`;, `specs/minigame.md`
        // section 11). A call a race cannot use is counted, not dropped.
        "SWMG_SetJumpSpeed" => {
            if p.kind() == MinigameKind::Race {
                p.set_jump_speed(micro_from_f32(float(c, 0)));
            } else {
                count(w, &format!("{name}:turret"));
            }
            done()
        }
        "SWMG_PlayerApplyForce" => {
            if p.kind() == MinigameKind::Race {
                if p.apply_force(vector(c, 0)) {
                    count(w, &format!("{name}:along_ignored"));
                }
            } else {
                count(w, &format!("{name}:turret"));
            }
            done()
        }
        "SWMG_GetTrackPosition" => {
            let pos = me.map_or([0; 3], |i| p.track_node(i).0);
            Ok(HostValue::Vector(Vector {
                x: units(pos[0]),
                y: units(pos[1]),
                z: units(pos[2]),
            }))
        }
        "SWMG_SetFollowerPosition" => {
            // The acting follower is the one whose script runs; only the
            // player has an offset.
            if p.current == Some(0) && p.kind() == MinigameKind::Race {
                p.set_player_offset_clamped(vector(c, 0));
            } else {
                count(w, &format!("{name}:not_modelled"));
            }
            // Declared to return a vector; the original gives none.
            Ok(vec3([0; 3]))
        }
        "SWMG_DestroyMiniGameObject" => {
            if let Some(i) = me {
                p.destroy(i);
            }
            done()
        }
        _ => done(),
    }
}

/// Counts a call the real session could not use.
fn count(w: &mut World, key: &str) {
    *w.minigame
        .stats
        .routine_calls
        .entry(key.to_owned())
        .or_insert(0) += 1;
}
