// SPDX-License-Identifier: GPL-3.0-or-later

//! The real minigame session (ADR-0049 decisions 3 to 7): integer state
//! stepped once per world tick, with the content's scripts run between the
//! parts of a step. No float lives here.

use std::sync::Arc;

use cotoroid_protocol::{
    CameraOwner, CoreEvent, MinigameKind, PlayContext, Position, ScriptHook, ScriptObject,
    ScriptSource, SteerStopReason,
};

use super::collide::{sphere_box_swept, sphere_sphere_swept};
use super::compile::{Compiled, TICKS_PER_SECOND, compile};
use super::fixed::{
    MICRO, Q30_ONE, advance_toward, clamp_i64, div_micro, div_round_half_even, mul_micro,
    rotate_by_aim, rotate_q30, sample_position, sample_rotation, wrap_degrees_micro,
};
use crate::minigame::{FollowerRole, MinigameMode};
use crate::script::EventData;
use crate::world::World;

/// The world's RNG stream the real minigames draw from (ADR-0049 decision 4).
pub const MINIGAME_STREAM: u64 = 12;
/// Bullets alive at once; a shot beyond that is refused and counted.
pub const MAX_BULLETS: usize = 1024;
/// The time of day a session starts at, in milliseconds (noon).
const DAY_START_MS: u64 = 12 * 3_600_000;
/// Gravity on a jump, micro-units per second squared (45.8).
const JUMP_GRAVITY_MICRO: i64 = 45_800_000;

/// The craft the player steers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Craft {
    /// Speed in micro-units per second.
    pub speed: i64,
    /// Minimum speed (not a floor).
    pub min_speed: i64,
    /// The speed the craft moves toward.
    pub target_speed: i64,
    /// Acceleration per second.
    pub accel: i64,
    /// Lateral acceleration per second.
    pub lateral_accel: i64,
    /// Lateral velocity, micro-units per second.
    pub lateral_velocity: i64,
    /// Offset in micro (units across a race, degrees on a turret).
    pub offset: [i64; 3],
    /// The offset's origin.
    pub origin: [i64; 3],
    /// Tunnel limits.
    pub tunnel_pos: [i64; 3],
    /// See `tunnel_pos`.
    pub tunnel_neg: [i64; 3],
    /// Axes that wrap (non-zero).
    pub tunnel_inf: [i64; 3],
    /// Invulnerability a start of it gives, seconds in micro.
    pub invincibility: i64,
    /// Time along the track, microseconds.
    pub track_time_us: i64,
    /// Times the content raised the target speed.
    pub raises: u16,
    /// Upward velocity of a jump, micro-units per second (KotOR II,
    /// provisional).
    pub jump_velocity: i64,
    /// A jump or a vertical force is in progress: gravity acts and the height
    /// (`offset[2]`) integrates the velocity until it returns to the floor.
    /// Never set in KotOR I, so its races are unchanged.
    pub airborne: bool,
    /// The approach to the target speed pauses for the next step (a bump that
    /// took hit points). Never set while bumping is off.
    pub speed_paused: bool,
}

/// A bullet in flight.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bullet {
    /// Id, ascending in firing order.
    pub id: u32,
    /// The follower that fired it.
    pub shooter: u16,
    /// The bank.
    pub bank: u8,
    /// Position in millimetres.
    pub position: [i64; 3],
    /// Travel per tick in millimetres.
    pub velocity: [i64; 3],
    /// Ticks left to live.
    pub ticks_left: u32,
    /// Hit points a hit takes.
    pub damage: i32,
    /// 1 hits the player, 2 enemies that are not triggers.
    pub target_type: i32,
}

/// The state of one follower.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FollowerState {
    /// Hit points.
    pub hp: i32,
    /// Maximum hit points.
    pub max_hp: i32,
    /// Dead (its `OnDeath` has run).
    pub dead: bool,
    /// Invulnerable until this clock tick.
    pub invulnerable_until: u64,
    /// Time along its track, microseconds.
    pub track_time_us: i64,
    /// Whole passes of the track completed.
    pub passes: u32,
    /// Position now and at the start of the tick, millimetres.
    pub position: [i64; 3],
    /// See `position`.
    pub prev_position: [i64; 3],
    /// Rotation, Q30.
    pub rotation: [i32; 4],
    /// The craft was touching it at the last step.
    pub touching: bool,
}

/// The held input.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HeldInput {
    /// Steering, thousandths.
    pub steer: i16,
    /// Fire is held.
    pub fire: bool,
    /// Jump is held.
    pub jump: bool,
}

/// One real minigame session.
#[derive(Debug, Clone)]
pub struct PlaySession {
    /// The declaration and assets as integers.
    pub compiled: Arc<Compiled>,
    /// Ticks stepped.
    pub clock_ticks: u64,
    /// The player's craft.
    pub craft: Craft,
    /// Followers by index.
    pub followers: Vec<FollowerState>,
    /// Bullets in flight, by id.
    pub bullets: Vec<Bullet>,
    /// The next bullet id.
    pub next_bullet: u32,
    /// Shots refused for the bullet cap.
    pub refused_bullets: u64,
    /// When each follower's banks fire next (clock tick), by follower, bank.
    pub next_shot: Vec<Vec<u64>>,
    /// Held input.
    pub input: HeldInput,
    /// Aim delta received this tick, in micro-degrees, `x` and `z`.
    pub aim: [i64; 2],
    /// The hit the running `OnDamage` is about (follower, change).
    pub pending_damage: Option<(usize, i32)>,
    /// The follower the player last touched.
    pub last_follower_hit: Option<usize>,
    /// The obstacle the player last touched.
    pub last_obstacle_hit: Option<usize>,
    /// The last change of hit points.
    pub last_hp_change: i32,
    /// The follower the running script is about.
    pub current: Option<usize>,
    /// Draws made from the minigame stream.
    pub draws: u64,
    /// The speed blur the content asked for, thousandths.
    pub speed_blur_milli: Option<u32>,
    /// Near and far clip in millimetres (a script may set them).
    pub clip_mm: (i64, i64),
    /// The game has ended (`EndGame`): steps stop.
    pub ended: bool,
    /// The followers the craft touched at the last step (bumping only), so a
    /// hit script runs when a touch begins.
    pub bump_touching: std::collections::BTreeSet<usize>,
}

fn ticks_of(seconds_micro: i64) -> u64 {
    let t = div_round_half_even(
        i128::from(seconds_micro.max(0)) * i128::from(TICKS_PER_SECOND),
        i128::from(MICRO),
    );
    u64::try_from(t).unwrap_or(u64::MAX)
}

/// The clock reading of tick `n` in microseconds, half to even.
fn clock_us(n: u64) -> i64 {
    let v = div_round_half_even(i128::from(n) * 1_000_000, i128::from(TICKS_PER_SECOND));
    i64::try_from(v).unwrap_or(i64::MAX)
}

/// Passes of one bump step.
const BUMP_PASSES: usize = 3;
/// What a bump leaves beyond the two radii: 1.1 units, in millimetres.
const BUMP_MARGIN_MM: i64 = 1100;

/// A touch of the player's craft in the first pass of a bump step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BumpTouch {
    /// The follower touched, never the player (0).
    pub other: usize,
    /// The two were not touching at the last step.
    pub begin: bool,
    /// It is a trigger: its hit script runs and nothing else.
    pub trigger: bool,
}

/// How far the craft at `me` moves across and up (millimetres) to stand
/// `want` from `other`: along the line between them, zero when it is already
/// that far. On the same spot the push is across, to the negative side.
fn bump_push(me: [i64; 3], other: [i64; 3], want: i64) -> [i64; 2] {
    let d = [
        i128::from(me[0]) - i128::from(other[0]),
        i128::from(me[1]) - i128::from(other[1]),
        i128::from(me[2]) - i128::from(other[2]),
    ];
    let len = isqrt_i128(d[0] * d[0] + d[1] * d[1] + d[2] * d[2]);
    if len >= i128::from(want) {
        return [0, 0];
    }
    if len == 0 {
        return [-want, 0];
    }
    let at = |k: usize| div_round_half_even(d[k] * i128::from(want), len) - d[k];
    [
        i64::try_from(at(0)).unwrap_or(0),
        i64::try_from(at(2)).unwrap_or(0),
    ]
}

fn isqrt_i128(v: i128) -> i128 {
    if v <= 0 { 0 } else { v.isqrt() }
}

impl PlaySession {
    /// A session at the start of the module.
    #[must_use]
    pub fn new(compiled: Arc<Compiled>) -> Self {
        let player = &compiled.followers[0];
        let craft = Craft {
            speed: 0,
            min_speed: player.min_speed_micro,
            target_speed: player.max_speed_micro,
            accel: player.accel_micro,
            lateral_accel: compiled.lateral_accel_micro,
            lateral_velocity: 0,
            offset: player.start_offset_micro,
            origin: [0; 3],
            tunnel_pos: player.tunnel_pos_micro,
            tunnel_neg: player.tunnel_neg_micro,
            tunnel_inf: [
                i64::from(player.tunnel_infinite[0]),
                i64::from(player.tunnel_infinite[1]),
                i64::from(player.tunnel_infinite[2]),
            ],
            invincibility: i64::from(player.invince_ticks) * MICRO / TICKS_PER_SECOND,
            track_time_us: 0,
            raises: 0,
            jump_velocity: 0,
            airborne: false,
            speed_paused: false,
        };
        let followers: Vec<FollowerState> = compiled
            .followers
            .iter()
            .map(|f| FollowerState {
                hp: f.hit_points,
                max_hp: f.max_hit_points,
                dead: false,
                invulnerable_until: 0,
                track_time_us: 0,
                passes: 0,
                position: f.layout_mm,
                prev_position: f.layout_mm,
                rotation: [0, 0, 0, Q30_ONE],
                touching: false,
            })
            .collect();
        let next_shot = compiled
            .followers
            .iter()
            .map(|f| vec![0; f.banks.len()])
            .collect();
        let compiled_clip = compiled.clip_mm;
        let mut s = Self {
            compiled,
            clock_ticks: 0,
            craft,
            followers,
            bullets: Vec::new(),
            next_bullet: 1,
            refused_bullets: 0,
            next_shot,
            input: HeldInput::default(),
            aim: [0; 2],
            pending_damage: None,
            last_follower_hit: None,
            last_obstacle_hit: None,
            last_hp_change: 0,
            current: None,
            draws: 0,
            speed_blur_milli: None,
            clip_mm: compiled_clip,
            ended: false,
            bump_touching: std::collections::BTreeSet::new(),
        };
        s.place_all();
        for f in &mut s.followers {
            f.prev_position = f.position;
        }
        s
    }

    /// Race or turret.
    #[must_use]
    pub fn kind(&self) -> MinigameKind {
        self.compiled.kind
    }

    /// The time of day in milliseconds: `clock_ticks * 1000 / 60`, floor, from
    /// noon.
    #[must_use]
    pub fn day_ms(&self) -> u64 {
        (DAY_START_MS + self.clock_ticks.saturating_mul(1000) / TICKS_PER_SECOND.unsigned_abs())
            % 86_400_000
    }

    /// The player's craft is alive.
    #[must_use]
    pub fn craft_alive(&self) -> bool {
        !self.followers[0].dead && self.followers[0].hp > 0
    }

    fn is_race(&self) -> bool {
        self.compiled.kind == MinigameKind::Race
    }

    /// Where a follower's track node is, without any offset of its own, and
    /// its rotation (`SWMG_GetTrackPosition`).
    #[must_use]
    pub fn track_node(&self, i: usize) -> ([i64; 3], [i32; 4]) {
        let c = &self.compiled;
        let Some(f) = c.followers.get(i) else {
            return ([0; 3], [0, 0, 0, Q30_ONE]);
        };
        let time = if i == 0 {
            self.craft.track_time_us
        } else {
            self.followers[i].track_time_us
        };
        let mut pos = f.layout_mm;
        // The hook node rests away from the model origin; the animation's keys
        // are offsets from there (a craft whose layout place is the origin
        // still starts on its course).
        if let Some(rest) = c.assets.hook_rest.get(&f.name) {
            for k in 0..3 {
                pos[k] = pos[k].saturating_add(rest[k]);
            }
        }
        let mut rot = [0, 0, 0, Q30_ONE];
        if let Some(track) = c.assets.tracks.get(&f.name) {
            let s = sample_position(&track.positions, time);
            for k in 0..3 {
                pos[k] = pos[k].saturating_add(s[k]);
            }
            if !track.rotations.is_empty() {
                rot = sample_rotation(&track.rotations, time);
            }
        }
        (pos, rot)
    }

    /// Recomputes every follower's position and rotation from its track time.
    fn place_all(&mut self) {
        for i in 0..self.compiled.followers.len() {
            let (mut pos, rot) = self.track_node(i);
            if i == 0 && self.is_race() {
                for (p, o) in pos.iter_mut().zip(self.craft.offset) {
                    *p = p.saturating_add(o / 1000);
                }
            }
            self.followers[i].position = pos;
            self.followers[i].rotation = rot;
        }
    }

    /// The length of a follower's track in microseconds, 0 when it has none.
    fn track_length(&self, i: usize) -> i64 {
        self.compiled
            .assets
            .tracks
            .get(&self.compiled.followers[i].name)
            .map_or(0, |t| t.length_us)
    }

    /// Moves a track time by `dt`, applying `Num_Loops`: returns whether a
    /// pass of the track ended.
    fn advance_track(&mut self, i: usize, dt: i64) -> bool {
        let length = self.track_length(i);
        let loops = self.compiled.followers[i].num_loops;
        let (time, passes) = if i == 0 {
            (self.craft.track_time_us, self.followers[0].passes)
        } else {
            (self.followers[i].track_time_us, self.followers[i].passes)
        };
        let mut time = time.saturating_add(dt);
        let mut passes = passes;
        let mut wrapped = false;
        if length > 0 && time >= length {
            let limit = if loops == 0 { 1 } else { loops };
            if limit < 0 {
                time = time.rem_euclid(length);
                passes = passes.saturating_add(1);
                wrapped = true;
            } else if passes < u32::try_from(limit).unwrap_or(u32::MAX) {
                passes += 1;
                wrapped = true;
                if passes >= u32::try_from(limit).unwrap_or(u32::MAX) {
                    time = length;
                } else {
                    time -= length;
                }
            } else {
                time = length;
            }
        }
        if i == 0 {
            self.craft.track_time_us = time;
        } else {
            self.followers[i].track_time_us = time;
        }
        self.followers[i].passes = passes;
        wrapped
    }

    /// Step 2: the craft from the held input. Returns whether the player's
    /// track wrapped.
    pub fn step_craft(&mut self) -> bool {
        // Speed toward the target; no floor.
        let per_tick = div_round_half_even(
            i128::from(self.craft.accel.max(0)),
            i128::from(TICKS_PER_SECOND),
        );
        let step = i64::try_from(per_tick).unwrap_or(i64::MAX);
        if self.craft.speed_paused {
            self.craft.speed_paused = false;
        } else {
            self.craft.speed = advance_toward(self.craft.speed, self.craft.target_speed, step);
        }
        // Forward: track time moves at speed / M of real time.
        let m = self.compiled.movement_per_sec_micro.max(1);
        let dt = div_round_half_even(
            i128::from(self.craft.speed) * 1_000_000,
            i128::from(m) * i128::from(TICKS_PER_SECOND),
        );
        let dt = i64::try_from(dt).unwrap_or(0).max(0);
        let wrapped = self.advance_track(0, dt);
        let steer_micro = i64::from(self.input.steer) * 1000;
        if self.is_race() {
            if self.compiled.use_inertia {
                let l = self.craft.lateral_accel;
                let ratio = div_micro(l, m).min(TICKS_PER_SECOND * MICRO);
                let drive = mul_micro(l, steer_micro);
                let drag = mul_micro(ratio, self.craft.lateral_velocity);
                let dw = div_round_half_even(
                    i128::from(drive.saturating_sub(drag)),
                    i128::from(TICKS_PER_SECOND),
                );
                self.craft.lateral_velocity = self
                    .craft
                    .lateral_velocity
                    .saturating_add(i64::try_from(dw).unwrap_or(0));
                let dx = div_round_half_even(
                    i128::from(self.craft.lateral_velocity),
                    i128::from(TICKS_PER_SECOND),
                );
                let x = self.craft.offset[0].saturating_add(i64::try_from(dx).unwrap_or(0));
                let (pos, neg) = (
                    self.craft.tunnel_pos[0].saturating_abs(),
                    self.craft.tunnel_neg[0].saturating_abs(),
                );
                self.craft.offset[0] = if pos > 0 || neg > 0 {
                    clamp_i64(
                        x,
                        self.craft.origin[0].saturating_sub(neg),
                        self.craft.origin[0].saturating_add(pos),
                    )
                } else {
                    x
                };
            }
            self.step_jump();
        } else {
            // The turret: the offset is a rotation in degrees.
            let aim = self.aim;
            self.aim = [0; 2];
            for (axis, delta) in [(0usize, aim[0]), (2usize, aim[1])] {
                let v = self.craft.offset[axis].saturating_add(delta);
                self.craft.offset[axis] = if self.craft.tunnel_inf[axis] != 0 {
                    wrap_degrees_micro(v)
                } else {
                    clamp_i64(
                        v,
                        self.craft.origin[axis]
                            .saturating_sub(self.craft.tunnel_neg[axis].saturating_abs()),
                        self.craft.origin[axis]
                            .saturating_add(self.craft.tunnel_pos[axis].saturating_abs()),
                    )
                };
            }
        }
        wrapped
    }

    /// The height the craft rests on: the lower bound of the tunnel on the
    /// vertical axis (KotOR II).
    fn jump_floor(&self) -> i64 {
        self.craft.origin[2].saturating_sub(self.craft.tunnel_neg[2].saturating_abs())
    }

    /// `SWMG_SetJumpSpeed`: stores the upward velocity, replacing
    /// the one there (no airborne guard). Races only.
    pub fn set_jump_speed(&mut self, velocity_micro: i64) {
        self.craft.jump_velocity = velocity_micro;
        self.craft.airborne = true;
    }

    /// `SWMG_PlayerApplyForce` (open): the vector is in track axes
    /// (x across, y along, z up) and adds to the velocity state. Across goes
    /// to the lateral velocity (so the lateral drag is its only decay, a
    /// provisional choice); up goes to the jump velocity. Along is not
    /// modelled: returns whether a non-zero along part was dropped.
    pub fn apply_force(&mut self, force_micro: [i64; 3]) -> bool {
        self.craft.lateral_velocity = self.craft.lateral_velocity.saturating_add(force_micro[0]);
        if force_micro[2] != 0 {
            self.craft.jump_velocity = self.craft.jump_velocity.saturating_add(force_micro[2]);
            self.craft.airborne = true;
        }
        force_micro[1] != 0
    }

    /// `SWMG_SetFollowerPosition` for the player: the offset is kept,
    /// clamped to the tunnel on each axis that has a bound, and the velocity
    /// state is cleared. A craft left above the floor falls.
    pub fn set_player_offset_clamped(&mut self, offset_micro: [i64; 3]) {
        let mut o = offset_micro;
        for (k, v) in o.iter_mut().enumerate() {
            let (pos, neg) = (
                self.craft.tunnel_pos[k].saturating_abs(),
                self.craft.tunnel_neg[k].saturating_abs(),
            );
            if pos > 0 || neg > 0 {
                *v = clamp_i64(
                    *v,
                    self.craft.origin[k].saturating_sub(neg),
                    self.craft.origin[k].saturating_add(pos),
                );
            }
        }
        self.craft.offset = o;
        self.craft.lateral_velocity = 0;
        self.craft.jump_velocity = 0;
        self.craft.airborne = o[2] > self.jump_floor();
    }

    /// One step of a jump: the height takes the velocity, then
    /// gravity takes from the velocity; the height stops at the tunnel's
    /// bounds and the jump ends at the lower one. Driving is not touched.
    fn step_jump(&mut self) {
        if !self.craft.airborne {
            return;
        }
        let floor = self.jump_floor();
        let dz = div_round_half_even(
            i128::from(self.craft.jump_velocity),
            i128::from(TICKS_PER_SECOND),
        );
        let dv = div_round_half_even(i128::from(JUMP_GRAVITY_MICRO), i128::from(TICKS_PER_SECOND));
        let mut h = self.craft.offset[2].saturating_add(i64::try_from(dz).unwrap_or(0));
        self.craft.jump_velocity = self
            .craft
            .jump_velocity
            .saturating_sub(i64::try_from(dv).unwrap_or(0));
        let (pos, neg) = (
            self.craft.tunnel_pos[2].saturating_abs(),
            self.craft.tunnel_neg[2].saturating_abs(),
        );
        if pos > 0 || neg > 0 {
            h = h.min(self.craft.origin[2].saturating_add(pos));
        }
        if h <= floor {
            h = floor;
            self.craft.jump_velocity = 0;
            self.craft.airborne = false;
        }
        self.craft.offset[2] = h;
    }

    /// `SWMG_DestroyMiniGameObject`: the object is gone at once, with
    /// no death script; the player is not guarded.
    pub fn destroy(&mut self, i: usize) -> bool {
        match self.followers.get_mut(i) {
            Some(f) => {
                f.dead = true;
                true
            }
            None => false,
        }
    }

    /// Step 3: followers other than the player advance along their tracks.
    /// Returns the indices whose track wrapped, ascending.
    pub fn step_followers(&mut self) -> Vec<usize> {
        let dt = clock_us(self.clock_ticks) - clock_us(self.clock_ticks.saturating_sub(1));
        let mut wraps = Vec::new();
        for i in 1..self.followers.len() {
            if self.followers[i].dead {
                continue;
            }
            let moving = self.track_length(i) > 0;
            if moving && self.advance_track(i, dt) {
                wraps.push(i);
            }
        }
        wraps
    }

    /// Remembers where everything was at the start of the step.
    pub fn begin_step(&mut self) {
        for f in &mut self.followers {
            f.prev_position = f.position;
        }
    }

    /// Recomputes positions after the craft and followers moved.
    pub fn end_motion(&mut self) {
        self.place_all();
    }

    /// Whether the follower is invulnerable now.
    #[must_use]
    pub fn invulnerable(&self, i: usize) -> bool {
        self.followers
            .get(i)
            .is_some_and(|f| f.invulnerable_until > self.clock_ticks)
    }

    /// Starts the invulnerability period of a follower.
    pub fn start_invulnerability(&mut self, i: usize) {
        let until = self
            .clock_ticks
            .saturating_add(ticks_of(self.craft.invincibility));
        if let Some(f) = self.followers.get_mut(i) {
            f.invulnerable_until = until;
        }
    }

    /// `o` held within the craft's tunnel across and up.
    fn bump_clamp(&self, mut o: [i64; 3]) -> [i64; 3] {
        let c = &self.craft;
        for k in [0usize, 2] {
            let (pos, neg) = (
                c.tunnel_pos[k].saturating_abs(),
                c.tunnel_neg[k].saturating_abs(),
            );
            if pos > 0 || neg > 0 {
                o[k] = clamp_i64(
                    o[k],
                    c.origin[k].saturating_sub(neg),
                    c.origin[k].saturating_add(pos),
                );
            }
        }
        o
    }

    /// Bumping (KotOR II races; `DoBumping` of the
    /// area). The player's craft alone is tested, against every follower that
    /// is not an obstacle, by the swept sphere test. Up to three passes, the
    /// followers it touches push it away to the two radii plus 1.1 units, the
    /// pushes averaged and clamped to the tunnel; a trigger pushes nobody. A
    /// rival is never moved, and two rivals never touch. Returns the first
    /// pass's touches; `World::play_step` does what they cost. No speed is
    /// exchanged. With bumping off nothing runs.
    pub fn bump(&mut self) -> Vec<BumpTouch> {
        let c = Arc::clone(&self.compiled);
        if !c.do_bumping || !self.is_race() || !self.craft_alive() || self.followers[0].dead {
            return Vec::new();
        }
        let mut first: Vec<BumpTouch> = Vec::new();
        for pass in 0..BUMP_PASSES {
            let me = &self.followers[0];
            let touched: Vec<usize> = (1..self.followers.len())
                .filter(|&i| {
                    let f = &self.followers[i];
                    c.followers[i].role != FollowerRole::Obstacle
                        && !f.dead
                        && sphere_sphere_swept(
                            me.prev_position,
                            me.position,
                            c.followers[0].radius_mm,
                            f.prev_position,
                            f.position,
                            c.followers[i].radius_mm,
                        )
                })
                .collect();
            if pass == 0 {
                first = touched
                    .iter()
                    .map(|&other| BumpTouch {
                        other,
                        begin: !self.bump_touching.contains(&other),
                        trigger: c.followers[other].trigger,
                    })
                    .collect();
                self.bump_touching = touched.iter().copied().collect();
            }
            let mut sum = [0i64; 2];
            let mut count = 0i64;
            for &i in touched.iter().filter(|&&i| !c.followers[i].trigger) {
                let want = c.followers[0]
                    .radius_mm
                    .saturating_add(c.followers[i].radius_mm)
                    .saturating_add(BUMP_MARGIN_MM);
                let push = bump_push(me.position, self.followers[i].position, want);
                sum = [
                    sum[0].saturating_add(push[0]),
                    sum[1].saturating_add(push[1]),
                ];
                count += 1;
            }
            if count == 0 {
                break;
            }
            let mean = |v: i64| {
                i64::try_from(div_round_half_even(i128::from(v), i128::from(count)))
                    .unwrap_or(0)
                    .saturating_mul(1000)
            };
            let mut off = self.craft.offset;
            off[0] = off[0].saturating_add(mean(sum[0]));
            off[2] = off[2].saturating_add(mean(sum[1]));
            self.craft.offset = self.bump_clamp(off);
            if self.craft.offset[2] > self.jump_floor() {
                self.craft.airborne = true;
            }
            self.place_all();
        }
        first
    }

    /// Starts the invulnerability a bump gives: a rival's own period, twice
    /// the player's for the player, whose speed also waits a step.
    pub fn bump_started(&mut self, i: usize) {
        let period = if i == 0 {
            self.craft.speed_paused = true;
            ticks_of(self.craft.invincibility).saturating_mul(2)
        } else {
            u64::from(self.compiled.followers[i].invince_ticks)
        };
        self.followers[i].invulnerable_until = self.clock_ticks.saturating_add(period);
    }

    /// Step 8: the swept contacts of the craft, enemies in index order, then
    /// obstacles. Returns `(follower, obstacle)` entries that began now.
    pub fn contacts(&mut self) -> Vec<(Option<usize>, Option<usize>)> {
        let mut entries = Vec::new();
        if !self.craft_alive() {
            return entries;
        }
        let c = Arc::clone(&self.compiled);
        let (p0, p1) = (self.followers[0].prev_position, self.followers[0].position);
        let r = c.followers[0].radius_mm;
        for (i, f) in c.followers.iter().enumerate().skip(1) {
            let state = &self.followers[i];
            let hit = !state.dead
                && match f.role {
                    FollowerRole::Enemy => sphere_sphere_swept(
                        p0,
                        p1,
                        r,
                        state.prev_position,
                        state.position,
                        f.radius_mm,
                    ),
                    FollowerRole::Obstacle => f.hitbox.is_some_and(|b| {
                        let lo = [
                            b.min_mm[0].saturating_add(f.layout_mm[0]),
                            b.min_mm[1].saturating_add(f.layout_mm[1]),
                            b.min_mm[2].saturating_add(f.layout_mm[2]),
                        ];
                        let hi = [
                            b.max_mm[0].saturating_add(f.layout_mm[0]),
                            b.max_mm[1].saturating_add(f.layout_mm[1]),
                            b.max_mm[2].saturating_add(f.layout_mm[2]),
                        ];
                        sphere_box_swept(p0, p1, r, lo, hi)
                    }),
                    FollowerRole::Player => false,
                };
            let was = state.touching;
            self.followers[i].touching = hit;
            if hit && !was {
                match f.role {
                    FollowerRole::Enemy => entries.push((Some(i), None)),
                    FollowerRole::Obstacle => entries.push((None, Some(i))),
                    FollowerRole::Player => {}
                }
            }
        }
        entries
    }

    /// The shots due now from the banks of `shooter`: `(bank, damage)`; the
    /// timers move on.
    pub fn due_shots(&mut self, shooter: usize) -> Vec<usize> {
        let mut due = Vec::new();
        let now = self.clock_ticks;
        let banks = &self.compiled.followers[shooter].banks;
        for (b, bank) in banks.iter().enumerate() {
            if bank.damage <= 0 {
                continue;
            }
            let next = &mut self.next_shot[shooter][b];
            if now >= *next {
                *next = now + u64::from(bank.interval_ticks);
                due.push(b);
            }
        }
        due
    }

    /// Adds a bullet, or refuses it at the cap.
    pub fn spawn_bullet(
        &mut self,
        shooter: usize,
        bank: usize,
        direction: [i32; 3],
    ) -> Option<u32> {
        if self.bullets.len() >= MAX_BULLETS {
            self.refused_bullets += 1;
            return None;
        }
        let b = &self.compiled.followers[shooter].banks[bank];
        let id = self.next_bullet;
        self.next_bullet = self.next_bullet.wrapping_add(1);
        let speed = i128::from(b.speed_mm_per_tick);
        let mut velocity = [0i64; 3];
        for k in 0..3 {
            velocity[k] = i64::try_from(div_round_half_even(
                i128::from(direction[k]) * speed,
                i128::from(Q30_ONE),
            ))
            .unwrap_or(0);
        }
        // The shot leaves its gun's muzzle (ADR-0049 amendment 12, provisional):
        // the player's in a turret game turns with the aim, as
        // its direction does; any other turns with its follower.
        let centre = self.followers[shooter].position;
        let position = match b.muzzle_mm {
            None => centre,
            Some(m) => {
                let off = if shooter == 0 && self.kind() == MinigameKind::Turret {
                    rotate_by_aim(self.craft.offset[2], self.craft.offset[0], m)
                } else {
                    rotate_q30(self.followers[shooter].rotation, m)
                };
                [
                    centre[0].saturating_add(off[0]),
                    centre[1].saturating_add(off[1]),
                    centre[2].saturating_add(off[2]),
                ]
            }
        };
        self.bullets.push(Bullet {
            id,
            shooter: u16::try_from(shooter).unwrap_or(u16::MAX),
            bank: u8::try_from(bank).unwrap_or(u8::MAX),
            position,
            velocity,
            ticks_left: b.life_ticks,
            damage: b.damage,
            target_type: b.target_type,
        });
        Some(id)
    }

    /// The distance between two points in millimetres, rounded down.
    #[must_use]
    pub fn distance_mm(a: [i64; 3], b: [i64; 3]) -> i64 {
        let mut sq: i128 = 0;
        for k in 0..3 {
            let d = i128::from(a[k]) - i128::from(b[k]);
            sq += d * d;
        }
        i64::try_from(isqrt_i128(sq)).unwrap_or(i64::MAX)
    }

    /// The craft's position as a protocol position.
    #[must_use]
    pub fn craft_position(&self) -> Position {
        let p = self.followers[0].position;
        Position {
            x_mm: p[0],
            y_mm: p[1],
            z_mm: p[2],
        }
    }
}

// ---- the world's side ----------------------------------------------------------

impl World {
    /// Whether a real session is open.
    #[must_use]
    pub fn minigame_play_open(&self) -> bool {
        self.minigame.play.is_some()
    }

    /// Whether a save would be inside a real session: it is open, or the
    /// module is armed to open one (ADR-0049 decision 8).
    #[must_use]
    pub fn minigame_play_pending(&self) -> bool {
        self.minigame.play.is_some()
            || (self.minigame.armed
                && self.settings.minigame_stand_in == MinigameMode::Play
                && self.minigame.decl.is_some())
    }

    /// Runs one script of the real session with the follower as `current`;
    /// `current` is cleared afterwards.
    fn play_run(&mut self, name: &str, hook: ScriptHook, current: usize) {
        let Some(program) = self
            .script
            .as_deref()
            .and_then(|s| s.engine.program(name).cloned())
        else {
            self.minigame.stats.scripts_missing += 1;
            return;
        };
        if let Some(p) = self.minigame.play.as_mut() {
            p.current = Some(current);
        }
        self.minigame.stats.script_runs += 1;
        let _ = self.run_program(
            &program,
            None,
            ScriptObject::Module,
            ScriptSource::Hook(hook),
            EventData::default(),
        );
        if let Some(p) = self.minigame.play.as_mut() {
            p.current = None;
        }
    }

    /// Runs the script of `slot` of follower `i`, if it has one.
    pub(crate) fn play_script(&mut self, i: usize, slot: &str, hook: ScriptHook) {
        let name = self
            .minigame
            .play
            .as_ref()
            .and_then(|p| p.compiled.followers.get(i))
            .and_then(|f| f.scripts.get(slot))
            .cloned();
        if let Some(name) = name {
            self.play_run(&name, hook, i);
        }
    }

    /// The phase of a tick for a real session: opens the session of the
    /// module just entered, or steps the open one (ADR-0049 decision 3).
    pub(crate) fn play_phase(&mut self) {
        if self.minigame.play.is_none() {
            if self.minigame.armed
                && self.settings.minigame_stand_in == MinigameMode::Play
                && self.script.is_some()
                && self.minigame.decl.is_some()
            {
                self.minigame.armed = false;
                self.play_open();
            }
            return;
        }
        self.play_step();
    }

    fn play_open(&mut self) {
        let Some(decl) = self.minigame.decl.clone() else {
            return;
        };
        let assets = self
            .minigame
            .assets
            .clone()
            .unwrap_or_else(|| Arc::new(super::assets::PlayAssets::default()));
        let compiled = Arc::new(compile(&decl, &assets));
        let kind = compiled.kind;
        self.minigame.play = Some(Box::new(PlaySession::new(compiled)));
        self.control.open_screen(PlayContext::Minigame { kind });
        self.control.set_camera(CameraOwner::Content);
        if let Some(leader) = self.control.leader() {
            self.stop_steer(leader, SteerStopReason::Minigame);
        }
        let tick = self.tick;
        self.out.push(CoreEvent::MinigameOpened { tick, kind });
        *self
            .minigame
            .stats
            .sessions
            .entry("play_opened".to_owned())
            .or_insert(0) += 1;
        if let Some(a) = self.minigame.assets.as_ref() {
            let c = a.counts;
            let line = format!(
                "play opened: type {}, tracks read {} missing {} without animation {} without hook {}; hit boxes read {} missing {}; followers {}",
                decl.kind,
                c.tracks_read,
                c.tracks_missing,
                c.animations_missing,
                c.hooks_missing,
                c.hitboxes_read,
                c.hitboxes_missing,
                decl.follower_count()
            );
            self.minigame.stats.log.push(line);
        }
        // The objects are created: enemies, obstacles, then the player.
        let n = decl_followers(self);
        let enemies = self.play_enemy_count();
        for i in 1..=enemies {
            self.play_script(i, "OnCreate", ScriptHook::Spawn);
        }
        for i in (1 + enemies)..n {
            self.play_script(i, "OnCreate", ScriptHook::Spawn);
        }
        self.play_script(0, "OnCreate", ScriptHook::Spawn);
    }

    /// The number of enemies of the open session.
    pub(crate) fn play_enemy_count(&self) -> usize {
        self.minigame.play.as_ref().map_or(0, |p| {
            p.compiled
                .followers
                .iter()
                .filter(|f| f.role == FollowerRole::Enemy)
                .count()
        })
    }

    /// Closes the session with the module: `MinigameClosed`, the context
    /// back to the world.
    pub(crate) fn close_minigame_session(&mut self) {
        if self.minigame.play.take().is_some() {
            let tick = self.tick;
            self.out.push(CoreEvent::MinigameClosed { tick });
            self.control.close_screen();
            self.control.set_camera(CameraOwner::Player);
        }
    }

    fn play_step(&mut self) {
        let Some(p) = self.minigame.play.as_mut() else {
            return;
        };
        if p.ended || self.game_ended.is_some() {
            if let Some(p) = self.minigame.play.as_mut() {
                p.ended = true;
            }
            return;
        }
        let tick = self.tick;
        // 1 and 2.
        p.clock_ticks += 1;
        p.begin_step();
        let player_wrapped = p.step_craft();
        // 3.
        let wraps = p.step_followers();
        p.end_motion();
        self.minigame.stats.steps += 1;
        if player_wrapped {
            self.play_script(0, "OnTrackLoop", ScriptHook::UserDefined);
        }
        for i in wraps {
            self.play_script(i, "OnTrackLoop", ScriptHook::UserDefined);
        }
        // 4.
        // The held buttons' scripts run every tick they are held; content
        // guards itself (a gear only at speed, a jump only from the ground).
        // KotOR I shifts gear in `OnFire`; KotOR II's races leave it empty
        // and shift in `OnAccelerate`, and jump in `OnBrake` (`MG-` rows of
        // `specs/minigame.md`).
        let held = self
            .minigame
            .play
            .as_ref()
            .filter(|p| p.craft_alive())
            .map_or_else(HeldInput::default, |p| p.input);
        if held.fire {
            self.play_player_fire();
            self.play_script(0, "OnFire", ScriptHook::UserDefined);
            self.play_script(0, "OnAccelerate", ScriptHook::UserDefined);
        }
        if held.jump {
            self.play_script(0, "OnBrake", ScriptHook::UserDefined);
        }
        // 5.
        let n = self.minigame.play.as_ref().map_or(0, |p| p.followers.len());
        for i in 0..n {
            let skip = self
                .minigame
                .play
                .as_ref()
                .is_none_or(|p| i > 0 && p.followers[i].dead);
            if !skip {
                self.play_script(i, "OnHeartbeat", ScriptHook::Heartbeat);
            }
        }
        // 6 and 7.
        self.play_enemy_fire();
        self.play_bullets();
        // 8.
        let entries = self
            .minigame
            .play
            .as_mut()
            .map(|p| p.contacts())
            .unwrap_or_default();
        // Bumping (KotOR II): a touched rival is hurt before any hit script
        // runs, the player after all of them.
        let bumps = self
            .minigame
            .play
            .as_mut()
            .map(|p| p.bump())
            .unwrap_or_default();
        self.play_bump_rivals(&bumps);
        for (follower, obstacle) in entries {
            if let Some(p) = self.minigame.play.as_mut() {
                if let Some(i) = follower {
                    p.last_follower_hit = Some(i);
                }
                if let Some(i) = obstacle {
                    p.last_obstacle_hit = Some(i);
                }
            }
            self.out.push(CoreEvent::MinigameContact {
                tick,
                follower: follower.and_then(|i| u16::try_from(i).ok()),
                obstacle: obstacle.and_then(|i| u16::try_from(i).ok()),
            });
            if follower.is_some() {
                self.play_script(0, "OnHitFollower", ScriptHook::UserDefined);
            } else {
                self.play_script(0, "OnHitObstacle", ScriptHook::UserDefined);
            }
        }
        self.play_bump_hits(&bumps);
        // 9.
        self.play_deaths();
    }

    /// What a bump costs the rivals, before the hit scripts:
    /// each one touched whose invincibility has run out takes the player's
    /// `Bump_Damage`, 0 included, as a bullet's hit is taken (its `OnDamage`
    /// or the native change) and starts its invincibility.
    fn play_bump_rivals(&mut self, touches: &[BumpTouch]) {
        for t in touches.iter().filter(|t| !t.trigger) {
            let Some(damage) = self
                .minigame
                .play
                .as_ref()
                .filter(|p| !p.invulnerable(t.other))
                .map(|p| p.compiled.followers[0].bump_damage)
            else {
                continue;
            };
            self.play_hit(0, t.other, damage);
            if let Some(p) = self.minigame.play.as_mut() {
                p.bump_started(t.other);
            }
        }
    }

    /// The hit scripts of a bump and then what it costs the player: a touch
    /// that began runs the other's `OnHitFollower` (the player's runs with its
    /// contact, once). Then, if a rival was touched and the player's
    /// invincibility has run out, the player takes the greatest `Bump_Damage`
    /// of the rivals touched, 0 included, and starts its own.
    fn play_bump_hits(&mut self, touches: &[BumpTouch]) {
        for t in touches.iter().filter(|t| t.begin) {
            let Some(p) = self.minigame.play.as_mut() else {
                return;
            };
            let saved = p.last_follower_hit;
            p.last_follower_hit = Some(0);
            self.play_script(t.other, "OnHitFollower", ScriptHook::UserDefined);
            if let Some(p) = self.minigame.play.as_mut() {
                p.last_follower_hit = saved;
            }
        }
        let Some(p) = self.minigame.play.as_ref().filter(|p| !p.invulnerable(0)) else {
            return;
        };
        let Some((damage, other)) = touches
            .iter()
            .filter(|t| !t.trigger)
            .map(|t| (p.compiled.followers[t.other].bump_damage, t.other))
            .max_by_key(|&(d, i)| (d, std::cmp::Reverse(i)))
        else {
            return;
        };
        self.play_hit(other, 0, damage);
        if let Some(p) = self.minigame.play.as_mut() {
            p.bump_started(0);
        }
    }

    /// Step 9: every follower at 0 hit points or less and not yet dead.
    pub(crate) fn play_deaths(&mut self) {
        let n = self.minigame.play.as_ref().map_or(0, |p| p.followers.len());
        for i in 0..n {
            let due = self.minigame.play.as_ref().is_some_and(|p| {
                p.compiled.followers[i].role != FollowerRole::Obstacle
                    && !p.followers[i].dead
                    && p.followers[i].hp <= 0
            });
            if due {
                if let Some(p) = self.minigame.play.as_mut() {
                    p.followers[i].dead = true;
                }
                let tick = self.tick;
                self.out.push(CoreEvent::MinigameFollowerDied {
                    tick,
                    follower: u16::try_from(i).unwrap_or(u16::MAX),
                });
                self.play_script(i, "OnDeath", ScriptHook::Death);
            }
        }
    }

    /// Applies one command of the real minigames.
    pub(crate) fn play_command(
        &mut self,
        body: &cotoroid_protocol::CoreCommand,
    ) -> Result<(), cotoroid_protocol::RejectReason> {
        use cotoroid_protocol::{CoreCommand as C, MinigameRefusal as M, RejectReason as R};
        let Some(p) = self.minigame.play.as_mut() else {
            return Err(R::NoMinigame);
        };
        if !p.craft_alive() {
            return Err(R::CannotPlayMinigame(M::CraftDestroyed));
        }
        match body {
            C::MinigameInput { steer, fire, jump } => {
                if !(-1000..=1000).contains(steer) {
                    return Err(R::CannotPlayMinigame(M::SteerOutOfRange));
                }
                p.input = HeldInput {
                    steer: *steer,
                    fire: *fire,
                    jump: *jump,
                };
                Ok(())
            }
            C::MinigameAim { x_mdeg, z_mdeg } => {
                if p.kind() != MinigameKind::Turret {
                    return Err(R::CannotPlayMinigame(M::WrongKind));
                }
                p.aim[0] = p.aim[0].saturating_add(i64::from(*x_mdeg) * 1000);
                p.aim[1] = p.aim[1].saturating_add(i64::from(*z_mdeg) * 1000);
                Ok(())
            }
            _ => Err(R::UnsupportedCommand),
        }
    }

    /// The moving state of the open real session (the snapshot's
    /// `minigame`).
    #[must_use]
    pub(crate) fn play_view(&self) -> Option<cotoroid_protocol::MinigameView> {
        use cotoroid_protocol::{BulletView, CraftView, FollowerView, MinigameView};
        let p = self.minigame.play.as_ref()?;
        let c = &p.compiled;
        let pos = |a: [i64; 3]| Position {
            x_mm: a[0],
            y_mm: a[1],
            z_mm: a[2],
        };
        // Every living enemy, still or moving: a still pad stands at its layout
        // place plus its hook's rest (ADR-0049 am. 2), which the scene view does
        // not carry, so a frontend has no other way to draw it there (am. 4).
        let followers = (1..p.followers.len())
            .filter(|i| !p.followers[*i].dead && c.followers[*i].role == FollowerRole::Enemy)
            .map(|i| FollowerView {
                index: u16::try_from(i).unwrap_or(u16::MAX),
                position: pos(p.followers[i].position),
                rotation_q30: p.followers[i].rotation,
                hit_points: p.followers[i].hp,
            })
            .collect();
        let gone = (0..p.followers.len())
            .filter(|i| p.followers[*i].dead)
            .map(|i| u16::try_from(i).unwrap_or(u16::MAX))
            .collect();
        let micro_to_milli = |v: i64| v / 1000;
        Some(MinigameView {
            kind: p.kind(),
            clock_ticks: p.clock_ticks,
            craft: CraftView {
                position: pos(p.followers[0].position),
                offset_micro: p.craft.offset,
                speed_milli: micro_to_milli(p.craft.speed),
                target_speed_milli: micro_to_milli(p.craft.target_speed),
                raises: p.craft.raises,
                hit_points: p.followers[0].hp,
                max_hit_points: p.followers[0].max_hp,
                invulnerable: p.invulnerable(0),
                rotation_q30: p.followers[0].rotation,
            },
            followers,
            gone,
            bullets: p
                .bullets
                .iter()
                .map(|b| BulletView {
                    id: b.id,
                    shooter: b.shooter,
                    bank: b.bank,
                    position: pos(b.position),
                })
                .collect(),
            speed_blur_milli: p.speed_blur_milli,
            clip_mm: p.clip_mm,
        })
    }
}

fn decl_followers(w: &World) -> usize {
    w.minigame
        .play
        .as_ref()
        .map_or(0, |p| p.compiled.followers.len())
}
