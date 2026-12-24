// SPDX-License-Identifier: GPL-3.0-or-later

//! The ADR-0041 stand-in session, moved here unchanged by ADR-0049 (decision
//! 2) and frozen: it keeps its `f32` state, which no snapshot, save or hash
//! sees. See the module docs of [`crate::minigame`].

use std::collections::BTreeMap;
use std::sync::Arc;

use cotoroid_protocol::{MinigameKind, ScriptHook, ScriptObject, ScriptSource};

use super::MinigameStandIn;
use super::decl::{FollowerRole, MinigameDecl};
use super::play::assets::PlayAssets;
use super::play::compile::compile;
use super::play::fixed::sample_position;
use crate::script::EventData;
use crate::world::World;

/// The virtual time of one step of the stand-in's loop, in milliseconds: one
/// centisecond, the resolution of the race time the content records.
pub const STEP_MS: u64 = 10;

/// The longest a stand-in session runs, in virtual milliseconds (ten
/// minutes): a session that has not ended by then is abandoned and counted.
pub const MAX_SESSION_MS: u64 = 600_000;

/// How far along the track one unit of the player's speed moves the craft in
/// a second. The research measures about 1.0375 on one
/// track and 0.979 on the others; where the content keeps that scale is not
/// known, so the stand-in moves one track unit per speed unit.
pub const FORWARD_SCALE: f32 = 1.0;

/// The movement scale of the lateral response when the area gives none
/// (M = 100, the areas' `MovementPerSec`).
const DEFAULT_MOVEMENT_PER_SEC: f32 = 100.0;

/// The virtual time of day a session starts at, in milliseconds (noon).
const DAY_START_MS: u64 = 12 * 3_600_000;

/// The state of one stand-in session: a virtual minigame that exists only
/// while the content's scripts run against it.
#[derive(Debug, Clone)]
pub struct Session {
    /// The virtual clock, in milliseconds since the session began.
    pub clock_ms: u64,
    /// The player's speed (`SWMG_GetPlayerSpeed`).
    pub speed: f32,
    /// The player's minimum speed.
    pub min_speed: f32,
    /// The player's maximum speed.
    pub max_speed: f32,
    /// The player's acceleration per second.
    pub accel: f32,
    /// The lateral acceleration per second.
    pub lateral_accel: f32,
    /// The camera clip planes.
    pub clip: (f32, f32),
    /// Tunnel limits and other vectors the scripts set.
    pub tunnel_pos: [f32; 3],
    /// See `tunnel_pos`.
    pub tunnel_neg: [f32; 3],
    /// See `tunnel_pos`.
    pub tunnel_inf: [f32; 3],
    /// See `tunnel_pos`.
    pub offset: [f32; 3],
    /// See `tunnel_pos`.
    pub origin: [f32; 3],
    /// The player's invincibility period in seconds.
    pub invincibility: f32,
    /// The player's position: `x` across the track, `y` along it.
    pub position: [f32; 3],
    /// The player's lateral velocity.
    pub lateral_velocity: f32,
    /// The steering input, -1 to 1 (the stand-in does not steer: 0).
    pub steer: f32,
    /// The hit the running `OnDamage` script is about, as (follower, change
    /// of hit points), until `SWMG_OnDamage` applies it (
    /// the script sees the hit points from before the hit).
    pub pending_damage: Option<(usize, i32)>,
    /// When each follower's gun banks fire next, in virtual milliseconds, by
    /// follower index and bank.
    pub next_shot_ms: Vec<Vec<u64>>,
    /// Hit points by follower index.
    pub hp: Vec<i32>,
    /// Maximum hit points by follower index.
    pub max_hp: Vec<i32>,
    /// The virtual time until which a follower is invulnerable.
    pub invulnerable_until: Vec<u64>,
    /// The follower the running script is about (`OnDeath`, `OnDamage`).
    pub current: Option<usize>,
    /// The follower the player last hit (`SWMG_GetLastFollowerHit`).
    pub last_follower_hit: Option<usize>,
    /// The last change of hit points (`SWMG_GetLastHPChange`).
    pub last_hp_change: i32,
    /// The hit points lookups rewrote, for the counters.
    pub dead: Vec<bool>,
}

impl Session {
    fn new(decl: &MinigameDecl) -> Self {
        let n = decl.follower_count();
        let hp: Vec<i32> = decl.followers().map(|f| f.hit_points).collect();
        let max_hp: Vec<i32> = decl
            .followers()
            .map(|f| f.max_hit_points.max(f.hit_points))
            .collect();
        Self {
            clock_ms: 0,
            speed: 0.0,
            min_speed: decl.player.min_speed,
            max_speed: decl.player.max_speed,
            accel: decl.player.accel_secs,
            lateral_accel: decl.lateral_accel,
            clip: (decl.near_clip, decl.far_clip),
            tunnel_pos: decl.player.tunnel_pos,
            tunnel_neg: decl.player.tunnel_neg,
            tunnel_inf: decl.player.tunnel_inf,
            offset: [0.0; 3],
            origin: [0.0; 3],
            invincibility: decl.player.invince_period,
            position: [0.0; 3],
            lateral_velocity: 0.0,
            steer: 0.0,
            pending_damage: None,
            next_shot_ms: decl
                .followers()
                .map(|f| vec![0; f.gun_banks.len()])
                .collect(),
            hp,
            max_hp,
            invulnerable_until: vec![0; n],
            current: None,
            last_follower_hit: None,
            last_hp_change: 0,
            dead: vec![false; n],
        }
    }

    /// The virtual time of day in milliseconds.
    #[must_use]
    pub fn day_ms(&self) -> u64 {
        (DAY_START_MS + self.clock_ms) % 86_400_000
    }
}

/// A pickup the winning player drives through (ADR-0041 amendment 2): an
/// enemy of a race marked `Trigger`, where the
/// layout places it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pickup {
    /// The follower's index (`1 + ` its place in the enemy list).
    pub index: usize,
    /// Its place along the track, in track units (as `SWMG_GetPosition`).
    pub y: f32,
    /// Its place across the track from the start of the player's course.
    pub dx: f32,
    /// How far across it can be met: its sphere radius plus the player's.
    pub reach: f32,
}

/// The course of a race as the real game places it (ADR-0049 decision 5 and
/// amendment 2): the player's start, and the pickups ordered along the track.
/// `None` for a game that is not a race, or when the player's track model was
/// not read: without it the course is not known, and the stand-in runs as it
/// did before (no pickups, the craft starting at the origin).
///
/// A follower's place is its layout place, plus its `modelhook` node's rest
/// position, plus its track's first position key; a pickup that moves is
/// taken where it starts.
#[must_use]
pub fn race_course(
    decl: &MinigameDecl,
    assets: &Arc<PlayAssets>,
) -> Option<([f32; 3], Vec<Pickup>)> {
    if MinigameKind::from_type(decl.kind) != MinigameKind::Race
        || !assets.tracks.contains_key(&decl.player.name)
    {
        return None;
    }
    let c = compile(decl, assets);
    let place = |i: usize| -> [i64; 3] {
        let f = &c.followers[i];
        let mut p = f.layout_mm;
        if let Some(rest) = assets.hook_rest.get(&f.name) {
            for k in 0..3 {
                p[k] = p[k].saturating_add(rest[k]);
            }
        }
        if let Some(track) = assets.tracks.get(&f.name) {
            let s = sample_position(&track.positions, 0);
            for k in 0..3 {
                p[k] = p[k].saturating_add(s[k]);
            }
        }
        p
    };
    #[allow(clippy::cast_precision_loss)]
    let units = |mm: i64| mm as f32 / 1000.0;
    let start = place(0);
    let player_radius = c.followers.first().map_or(0, |f| f.radius_mm);
    let mut pickups: Vec<Pickup> = c
        .followers
        .iter()
        .enumerate()
        .filter(|(_, f)| f.role == FollowerRole::Enemy && f.trigger)
        .map(|(i, f)| {
            let p = place(i);
            Pickup {
                index: i,
                y: units(p[1]),
                dx: units(p[0].saturating_sub(start[0])),
                reach: units(f.radius_mm.saturating_add(player_radius)),
            }
        })
        .collect();
    pickups.sort_by(|a, b| a.y.total_cmp(&b.y).then(a.index.cmp(&b.index)));
    Some((start.map(units), pickups))
}

/// The ending of a session: how the loop knows the content has finished.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ending {
    /// A module change is pending or a continuation that starts one is
    /// queued.
    Content,
    /// The loop ran out of virtual time.
    Abandoned,
}

impl World {
    /// The stand-in's phase of a tick: runs the session of the module just
    /// entered once the module-load scripts of the tick have run (the
    /// original starts a minigame's objects after the module is loaded).
    pub(crate) fn minigame_phase(&mut self) {
        // The real game (ADR-0049) opens and steps first.
        self.play_phase();
        if !self.minigame.armed
            || !matches!(
                self.settings.minigame_stand_in,
                MinigameStandIn::Win | MinigameStandIn::Lose
            )
        {
            return;
        }
        let Some(decl) = self.minigame.decl.clone() else {
            return;
        };
        if self.script.is_none() {
            return;
        }
        self.minigame.armed = false;
        self.run_minigame_session(&decl);
    }

    fn mg_run(&mut self, name: &str, source_hook: ScriptHook, current: usize) -> bool {
        let Some(program) = self
            .script
            .as_deref()
            .and_then(|s| s.engine.program(name).cloned())
        else {
            self.minigame.stats.scripts_missing += 1;
            return false;
        };
        if let Some(s) = self.minigame.session.as_mut() {
            s.current = Some(current);
        }
        self.minigame.stats.script_runs += 1;
        let _ = self.run_program(
            &program,
            None,
            ScriptObject::Module,
            ScriptSource::Hook(source_hook),
            EventData::default(),
        );
        true
    }

    /// Runs the follower's script in `slot`, if it has one.
    fn mg_script(&mut self, decl: &MinigameDecl, index: usize, slot: &str, hook: ScriptHook) {
        let name = decl
            .followers()
            .nth(index)
            .and_then(|f| f.scripts.get(slot))
            .cloned();
        if let Some(name) = name {
            self.mg_run(&name, hook, index);
        }
    }

    /// Whether the content has ended the minigame: a module change is
    /// pending, the game has ended (`EndGame`), or a continuation queued
    /// since `seq_before` runs a program that ends one (`enders`).
    fn mg_ended(&self, seq_before: u64, enders: &BTreeMap<String, bool>) -> bool {
        if self.pending_transition().is_some() || self.game_ended.is_some() {
            return true;
        }
        let Some(state) = self.script.as_deref() else {
            return false;
        };
        state.queue.iter().any(|((_, seq), job)| {
            *seq >= seq_before
                && matches!(
                    job,
                    crate::script::Job::Continuation { continuation, .. }
                        if enders.get(&continuation.script.name).copied().unwrap_or(false)
                )
        })
    }

    /// The programs that end a minigame, by name: those that call
    /// `StartNewModule` (the finish, the last kill) or `EndGame` (the
    /// turret game's loss).
    fn mg_enders(&self) -> BTreeMap<String, bool> {
        let Some(state) = self.script.as_deref() else {
            return BTreeMap::new();
        };
        let registry = state.engine.registry();
        let routines: Vec<u16> = ["StartNewModule", "EndGame"]
            .iter()
            .filter_map(|n| registry.routine_by_name(n).map(|r| r.id))
            .collect();
        state
            .engine
            .programs()
            .iter()
            .map(|(name, p)| {
                let ends = routines
                    .iter()
                    .any(|r| crate::transition::program_calls(p, *r));
                (name.clone(), ends)
            })
            .collect()
    }

    fn run_minigame_session(&mut self, decl: &Arc<MinigameDecl>) {
        let mode = self.settings.minigame_stand_in;
        let module = self.module_name().unwrap_or_default().to_owned();
        let enders = self.mg_enders();
        let seq_before = self.script.as_deref().map_or(0, |s| s.next_seq);
        let course = self
            .minigame
            .assets
            .as_ref()
            .and_then(|a| race_course(decl, a));
        let mut session = Session::new(decl);
        // The craft starts on its course, where the real game puts it
        // (ADR-0041 amendment 2); across the track it stays at the origin.
        if let Some((start, _)) = &course {
            session.position[1] = start[1];
        }
        self.minigame.session = Some(session);
        // Only a winning player drives through the pickups.
        let pickups = match (mode, course) {
            (MinigameStandIn::Win, Some((_, p))) => p,
            _ => Vec::new(),
        };
        let mut next_pickup = 0;

        // The objects are created: enemies, obstacles, then the player.
        let enemies = decl.enemies.len();
        for i in 1..=enemies {
            self.mg_script(decl, i, "OnCreate", ScriptHook::Spawn);
        }
        for i in (1 + enemies)..decl.follower_count() {
            self.mg_script(decl, i, "OnCreate", ScriptHook::Spawn);
        }
        self.mg_script(decl, 0, "OnCreate", ScriptHook::Spawn);

        let mut ending = Ending::Abandoned;
        let mut steps = 0u64;
        while self
            .minigame
            .session
            .as_ref()
            .is_some_and(|s| s.clock_ms < MAX_SESSION_MS)
        {
            steps += 1;
            let mut fire = false;
            if let Some(s) = self.minigame.session.as_mut() {
                s.clock_ms += STEP_MS;
                advance(s, decl);
                // A winning player holds fire (the content shifts gear when
                // the speed allows); a losing one only
                // starts the craft and never shifts up.
                fire = match mode {
                    MinigameStandIn::Win => true,
                    MinigameStandIn::Lose => s.max_speed <= 0.0,
                    MinigameStandIn::Off | MinigameStandIn::Play => false,
                };
            }
            if fire {
                // As the real session does while fire is held (ADR-0049
                // amendment 15): a race may shift gear in either slot.
                self.mg_script(decl, 0, "OnFire", ScriptHook::UserDefined);
                self.mg_script(decl, 0, "OnAccelerate", ScriptHook::UserDefined);
            }
            self.mg_script(decl, 0, "OnHeartbeat", ScriptHook::Heartbeat);
            self.mg_combat(decl, mode);
            self.mg_pickups(decl, &pickups, &mut next_pickup);
            if self.mg_ended(seq_before, &enders) {
                ending = Ending::Content;
                break;
            }
        }
        let virtual_ms = self.minigame.session.take().map_or(0, |s| s.clock_ms);
        let stats = &mut self.minigame.stats;
        stats.steps += steps;
        stats.virtual_ms += virtual_ms;
        let key = match ending {
            Ending::Content => "ended",
            Ending::Abandoned => "abandoned",
        };
        *stats.sessions.entry(key.to_owned()).or_insert(0) += 1;
        stats.log.push(format!(
            "{module}: type {} {} {key} after {virtual_ms} ms",
            decl.kind,
            mode.word()
        ));
    }

    /// The shots of one step. A win fires the player's gun banks at the
    /// first living enemy that is a target (not a `Trigger`), each bank at
    /// its own rate, every shot a hit of the bank's damage;
    /// a loss lets every living target fire its banks at the player.
    /// A shooter without a bank that does damage hits once a step, for all
    /// the hit points its target has.
    fn mg_combat(&mut self, decl: &Arc<MinigameDecl>, mode: MinigameStandIn) {
        let Some(s) = self.minigame.session.as_ref() else {
            return;
        };
        let alive = |i: usize| !s.dead.get(i).copied().unwrap_or(true);
        let targets: Vec<usize> = (1..=decl.enemies.len())
            .filter(|i| !decl.enemies[i - 1].trigger)
            .collect();
        let pairs: Vec<(usize, usize)> = match mode {
            MinigameStandIn::Off | MinigameStandIn::Play => Vec::new(),
            MinigameStandIn::Win => targets
                .iter()
                .copied()
                .find(|i| alive(*i))
                .map(|t| vec![(0, t)])
                .unwrap_or_default(),
            MinigameStandIn::Lose if alive(0) => targets
                .iter()
                .copied()
                .filter(|i| alive(*i))
                .map(|i| (i, 0))
                .collect(),
            MinigameStandIn::Lose => Vec::new(),
        };
        for (shooter, target) in pairs {
            for damage in self.mg_shots(decl, shooter, target) {
                let target_alive = self
                    .minigame
                    .session
                    .as_ref()
                    .is_some_and(|s| !s.dead[target]);
                if target_alive {
                    self.mg_hit(decl, shooter, target, damage);
                }
            }
        }
    }

    /// The pickups the craft has reached in this step (ADR-0041 amendment 2).
    /// The winning player steers through every pickup within the tunnel's
    /// reach and around every obstacle: each one whose place along the track
    /// the craft has passed is met once, in order. A meeting is the real
    /// game's contact (ADR-0049 decision 7): the pickup is the last follower
    /// hit and the player's `OnHitFollower` script runs, so the content's own
    /// script decides what the pickup does (a boost, unless
    /// the player is still invulnerable). A pickup the script takes to 0 hit
    /// points or less is dead and its `OnDeath` script runs. A pickup beyond
    /// the tunnel's limits about its origin, by more than the two radii, is
    /// out of reach and passed by.
    fn mg_pickups(&mut self, decl: &Arc<MinigameDecl>, pickups: &[Pickup], next: &mut usize) {
        while let Some(p) = pickups.get(*next) {
            let Some(s) = self.minigame.session.as_mut() else {
                return;
            };
            if s.position[1] < p.y {
                return;
            }
            *next += 1;
            let (pos, neg) = (s.tunnel_pos[0].abs(), s.tunnel_neg[0].abs());
            let limited = pos > 0.0 || neg > 0.0;
            let out_of_reach = limited
                && (p.dx > s.origin[0] + pos + p.reach || p.dx < s.origin[0] - neg - p.reach);
            if out_of_reach || s.dead.get(p.index).copied().unwrap_or(true) {
                continue;
            }
            s.last_follower_hit = Some(p.index);
            self.mg_script(decl, 0, "OnHitFollower", ScriptHook::UserDefined);
            let Some(s) = self.minigame.session.as_mut() else {
                return;
            };
            if s.hp[p.index] <= 0 && !s.dead[p.index] {
                s.dead[p.index] = true;
                self.mg_script(decl, p.index, "OnDeath", ScriptHook::Death);
            }
        }
    }

    /// The damage of each shot `shooter` fires at `target` in this step.
    fn mg_shots(&mut self, decl: &MinigameDecl, shooter: usize, target: usize) -> Vec<i32> {
        let Some(s) = self.minigame.session.as_mut() else {
            return Vec::new();
        };
        let banks = decl
            .followers()
            .nth(shooter)
            .map(|f| f.gun_banks.as_slice())
            .unwrap_or_default();
        let mut shots = Vec::new();
        for (b, bank) in banks.iter().enumerate() {
            if bank.damage <= 0 {
                continue;
            }
            let next = &mut s.next_shot_ms[shooter][b];
            if s.clock_ms >= *next {
                shots.push(bank.damage);
                let every = (f64::from(bank.rate_of_fire.max(0.0)) * 1000.0).round() as u64;
                *next = s.clock_ms + every.max(STEP_MS);
            }
        }
        if !banks.iter().any(|b| b.damage > 0) {
            // No bank that does damage: one hit a step, for all the target has.
            shots.push(s.hp[target].max(1));
        }
        shots
    }

    /// One hit of `damage` on `target`: the change is noted
    /// (`SWMG_GetLastHPChange`) and the target's `OnDamage` script runs while
    /// its hit points are still those from before the hit; `SWMG_OnDamage`
    /// inside it applies the change. Without the script
    /// the change is applied at once. A follower whose hit points are then 0
    /// or less is dead and its `OnDeath` script runs.
    fn mg_hit(&mut self, decl: &Arc<MinigameDecl>, shooter: usize, target: usize, damage: i32) {
        let has_script = decl
            .followers()
            .nth(target)
            .is_some_and(|f| f.scripts.contains_key("OnDamage"));
        let Some(s) = self.minigame.session.as_mut() else {
            return;
        };
        s.last_hp_change = -damage;
        if shooter == 0 {
            s.last_follower_hit = Some(target);
        }
        if has_script {
            s.pending_damage = Some((target, -damage));
            self.mg_script(decl, target, "OnDamage", ScriptHook::Damaged);
        } else {
            s.hp[target] = s.hp[target].saturating_sub(damage);
        }
        let Some(s) = self.minigame.session.as_mut() else {
            return;
        };
        s.pending_damage = None;
        if s.hp[target] <= 0 && !s.dead[target] {
            s.dead[target] = true;
            self.mg_script(decl, target, "OnDeath", ScriptHook::Death);
        }
    }
}

/// The craft's motion for one step.
///
/// Forward: the speed moves toward the target the
/// content set (the maximum speed) by the acceleration per second, and stops
/// at the target rather than cross it; a speed above it falls toward it. The
/// minimum speed is not a floor: the content sets it to the speed the next
/// gear needs, and a gear change does not lift the speed to it. The
/// craft moves along the track (`y`) by the speed times
/// [`FORWARD_SCALE`].
///
/// Across, when the area uses inertia: the lateral velocity `w`
/// follows `L u - (L / M) w` (`L` the lateral acceleration, `u` the steering
/// input, `M` the area's `MovementPerSec`), and the craft stays within the
/// tunnel limits about its origin: `x` is clamped to `origin - |neg|` ..
/// `origin + |pos|` when either limit is set. A clamp does not change `w`.
pub fn advance(s: &mut Session, decl: &MinigameDecl) {
    #[allow(clippy::cast_precision_loss)]
    let dt = STEP_MS as f32 / 1000.0;
    let target = s.max_speed;
    let step = s.accel.max(0.0) * dt;
    if s.speed < target {
        s.speed = (s.speed + step).min(target);
    } else if s.speed > target {
        s.speed = (s.speed - step).max(target);
    }
    s.position[1] += s.speed * FORWARD_SCALE * dt;

    if decl.use_inertia {
        let m = if decl.movement_per_sec > 0.0 {
            decl.movement_per_sec
        } else {
            DEFAULT_MOVEMENT_PER_SEC
        };
        let l = s.lateral_accel;
        s.lateral_velocity += (l * s.steer - l / m * s.lateral_velocity) * dt;
        s.position[0] += s.lateral_velocity * dt;
        let (pos, neg) = (s.tunnel_pos[0].abs(), s.tunnel_neg[0].abs());
        if pos > 0.0 || neg > 0.0 {
            s.position[0] = s.position[0].clamp(s.origin[0] - neg, s.origin[0] + pos);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    fn race() -> MinigameDecl {
        MinigameDecl {
            kind: 1,
            movement_per_sec: 100.0,
            lateral_accel: 300.0,
            use_inertia: true,
            ..MinigameDecl::default()
        }
    }

    /// Runs `advance` for `secs` virtual seconds.
    fn drive(s: &mut Session, decl: &MinigameDecl, secs: f32) {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let steps = (secs * 1000.0 / STEP_MS as f32).round() as u32;
        for _ in 0..steps {
            advance(s, decl);
        }
    }

    #[test]
    fn the_speed_moves_toward_the_target_and_stops_at_it() {
        let decl = race();
        let mut s = Session::new(&decl);
        // Gear 1: target 70, 20 per second.
        s.max_speed = 70.0;
        s.accel = 20.0;
        drive(&mut s, &decl, 1.0);
        assert!(close(s.speed, 20.0), "{}", s.speed);
        // y grew by the mean speed of the second: 10 units (to a step).
        assert!((s.position[1] - 10.0).abs() < 0.2, "{}", s.position[1]);
        drive(&mut s, &decl, 10.0);
        assert!(close(s.speed, 70.0), "stops at the target: {}", s.speed);
    }

    #[test]
    fn a_speed_above_the_target_falls_toward_it_not_at_once() {
        let decl = race();
        let mut s = Session::new(&decl);
        s.max_speed = 70.0;
        s.accel = 20.0;
        s.speed = 100.0;
        drive(&mut s, &decl, 1.0);
        assert!(close(s.speed, 80.0), "{}", s.speed);
        drive(&mut s, &decl, 5.0);
        assert!(close(s.speed, 70.0), "{}", s.speed);
    }

    #[test]
    fn a_gear_change_does_not_lift_the_speed_to_the_minimum() {
        let decl = race();
        let mut s = Session::new(&decl);
        // Gear 2 as the content sets it: target 120, 8 per second,
        // minimum 60; the craft is at 36.
        s.speed = 36.0;
        s.max_speed = 120.0;
        s.min_speed = 60.0;
        s.accel = 8.0;
        drive(&mut s, &decl, 1.0);
        assert!(close(s.speed, 44.0), "{}", s.speed);
    }

    #[test]
    fn steering_has_inertia_and_tends_to_m_times_the_input() {
        let decl = race();
        let mut s = Session::new(&decl);
        s.steer = 1.0;
        // Time constant M / L = 1/3 s: after 3 s the velocity is near 100.
        drive(&mut s, &decl, 0.1);
        assert!(s.lateral_velocity > 0.0 && s.lateral_velocity < 50.0);
        drive(&mut s, &decl, 3.0);
        assert!(
            (s.lateral_velocity - 100.0).abs() < 1.0,
            "{}",
            s.lateral_velocity
        );
        // Released, it decays toward 0.
        s.steer = 0.0;
        drive(&mut s, &decl, 3.0);
        assert!(s.lateral_velocity.abs() < 1.0, "{}", s.lateral_velocity);
    }

    #[test]
    fn the_tunnel_clamps_the_offset_and_leaves_the_velocity() {
        let decl = race();
        let mut s = Session::new(&decl);
        s.tunnel_pos = [20.0, 0.0, 0.0];
        s.tunnel_neg = [20.0, 0.0, 0.0];
        s.steer = -1.0;
        drive(&mut s, &decl, 2.0);
        assert!(close(s.position[0], -20.0), "{}", s.position[0]);
        assert!(
            s.lateral_velocity < -50.0,
            "no bounce: {}",
            s.lateral_velocity
        );
    }

    #[test]
    fn without_inertia_the_craft_does_not_drift() {
        let decl = MinigameDecl {
            use_inertia: false,
            ..race()
        };
        let mut s = Session::new(&decl);
        s.steer = 1.0;
        drive(&mut s, &decl, 1.0);
        assert!(close(s.position[0], 0.0));
    }

    #[test]
    fn the_session_starts_from_the_area_s_tunnel_and_invulnerability() {
        let mut decl = race();
        decl.player.tunnel_pos = [45.0, 0.0, 1.0];
        decl.player.tunnel_neg = [2.0, 0.0, -1.0];
        decl.player.invince_period = 0.3;
        let s = Session::new(&decl);
        assert_eq!(s.tunnel_pos, [45.0, 0.0, 1.0]);
        assert_eq!(s.tunnel_neg, [2.0, 0.0, -1.0]);
        assert!(close(s.invincibility, 0.3));
    }
}
