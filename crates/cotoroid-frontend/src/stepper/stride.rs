// SPDX-License-Identifier: GPL-3.0-or-later

//! Locomotion and loop bookkeeping for the animation state .
//!
//! Presentation only: nothing here reaches the core, the protocol or a save.
//! The core owns where an entity is and how fast it moves; this module only
//! watches the two latest snapshots and decides how a frontend should play the
//! clip for it.
//!
//! * **Stride (A2).** The walk and run loops play at `measured ground speed /
//!   the clip's natural ground speed`, so the feet follow haste and slow and
//!   stop when the entity is held against a blocker (then the resting idle
//!   plays). The measure is the horizontal distance between the previous and
//!   the current snapshot (one tick), smoothed so a corner or a stopping step
//!   does not flicker the rate. The natural speed is the entity's own: the
//!   `creaturespeed.2da` `walkrate` or `runrate` of its appearance row, which
//!   the clips match within about 3% (see
//!   [`crate::gait_speeds`]). An entity with no sheet, no appearance row or no
//!   rate falls back to the core's own gait speed (the first version of A2);
//!   that reference leaves the run clip about a fifth too fast for the ground
//!   covered, because the core runs at 4.5 m/s and the clips at about 5.4.
//!   Where `appearance.2da` `walkdist` or `rundist`
//!   is usable, the frontend plays the clip at `measured ground speed * clip
//!   length / that distance` instead ([`Stepper::entity_stride_cycle`]); this
//!   ratio is then only the fallback and the stall and smoothing bookkeeping.
//! * **Idle phase (A4).** A resting loop starts at a fraction of its length
//!   taken from a hash of the entity id, so a crowd does not breathe in
//!   lockstep. No RNG is involved: the same id always gives the same offset.
//! * **Stale loops (A6).** A looping cue without a duration (`ticks: None`)
//!   plays "until the next animation". It is dropped when the entity starts
//!   to move and when an event says its actions were cleared. Without that,
//!   the cue would reappear when the entity stops walking.

use std::collections::BTreeMap;

use cotoroid_core::{
    PLAYER_SPEED_MM_PER_TICK, PLAYER_WALK_MM_PER_TICK, SYNTHETIC_SPEED_MM_PER_TICK, TICK_RATE_HZ,
};
use cotoroid_protocol::{
    AttackEndReason, CancelCause, CastFailure, CoreEvent, EntityId, EntityKind, Gait,
    InteractionFailure, Position, SteerStopReason, Tick,
};

use super::{AnimationCue, CueCondition, GaitSpeeds, Stepper};

/// The clip of the forceful-talk loop (`ANIMATION_LOOPING_TALK_FORCEFUL`).
const FORCEFUL_TALK_CLIP: &str = "tlkforce";

/// Consecutive ticks with a gait set but no ground covered after which the
/// entity counts as held against a blocker and plays its resting idle
/// (**provisional**: 6 ticks = 0.1 s, long enough that a one-tick stall at a
/// corner or a door does not flicker the clip).
pub const STALL_TICKS: u32 = 6;

/// Weight of the newest tick in the smoothed stride ratio (**provisional**:
/// 0.5 is about one tick behind a creature that sets off, so its feet keep up
/// with it, and still evens out a corner).
pub(super) const STRIDE_SMOOTHING: f32 = 0.5;

/// Lowest stride playback rate while the entity still moves. A tick without
/// ground covered counts as zero instead.
pub const MIN_STRIDE_SCALE: f32 = 0.1;

/// Highest stride playback rate (a teleport inside one tick is not a run).
pub const MAX_STRIDE_SCALE: f32 = 3.0;

/// What the stepper remembers per moving entity.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StrideTrack {
    /// The gait the track belongs to; a gait change starts a new track.
    pub gait: Gait,
    /// Smoothed `measured / reference` ground speed, the reference being the
    /// entity's natural clip speed or the core's gait speed (see
    /// [`Stepper::stride_reference_mm_per_tick`]).
    pub ratio: f32,
    /// Ticks in a row with a gait set and no ground covered.
    pub stalled_ticks: u32,
}

/// The measured ground speed of a moving entity and the ground distance of one
/// cycle of its gait clip (see [`Stepper::entity_stride_cycle`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StrideCycle {
    /// The smoothed ground speed in metres per second.
    pub measured_mps: f64,
    /// `walkdist` or `rundist` of the entity's appearance, if usable.
    pub cycle_m: Option<f64>,
}

impl StrideTrack {
    /// A new track: no ground covered yet, not stalled.
    const fn fresh(gait: Gait) -> Self {
        Self {
            gait,
            ratio: 0.0,
            stalled_ticks: 0,
        }
    }

    /// Whether the entity is held against a blocker (see [`STALL_TICKS`]).
    #[must_use]
    pub const fn is_stalled(&self) -> bool {
        self.stalled_ticks >= STALL_TICKS
    }
}

/// Horizontal distance between two positions, in millimetres.
fn horizontal_mm(a: Position, b: Position) -> f64 {
    let dx = (b.x_mm - a.x_mm) as f64;
    let dy = (b.y_mm - a.y_mm) as f64;
    (dx * dx + dy * dy).sqrt()
}

/// The start phase of a resting loop for entity `id`, in `[0, 1)`: a hash of
/// the handle (a SplitMix64 finaliser), so it needs no RNG state and is the
/// same on every run.
#[must_use]
pub fn idle_phase_offset(id: EntityId) -> f32 {
    let mut x = (u64::from(id.index) << 32) | u64::from(id.generation);
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    // 24 bits fit an f32 mantissa exactly.
    (x >> 40) as f32 / (1_u64 << 24) as f32
}

impl Stepper {
    /// The core's `(run, walk)` speeds in millimetres per tick. The core moves
    /// every creature at these provisional constants (ADR-0015 section 5), and
    /// the synthetic world at its own. This is the stride reference of an entity
    /// that has no natural speed of its own.
    fn nominal_speeds_mm_per_tick(&self) -> (f64, f64) {
        let run = if self.world.module_view().is_some() {
            PLAYER_SPEED_MM_PER_TICK
        } else {
            SYNTHETIC_SPEED_MM_PER_TICK
        };
        (run as f64, PLAYER_WALK_MM_PER_TICK.min(run) as f64)
    }

    /// Gives the stepper the natural walk and run speeds per appearance row,
    /// read once when a session opens (see [`crate::gait_speeds`]).
    pub fn set_gait_speeds(&mut self, speeds: GaitSpeeds) {
        self.gait_speeds = speeds;
    }

    /// The ground speed in millimetres per tick that entity `id`'s `gait` clip
    /// covers at its natural rate (the stride reference): the
    /// `creaturespeed.2da` walkrate or runrate of the appearance row of its
    /// sheet, else the core's own gait speed. `None` for `Gait::Stop`.
    #[must_use]
    pub fn stride_reference_mm_per_tick(&self, id: EntityId, gait: Gait) -> Option<f64> {
        let (core_run, core_walk) = self.nominal_speeds_mm_per_tick();
        let core = match gait {
            Gait::Run => core_run,
            Gait::Walk => core_walk,
            Gait::Stop => return None,
        };
        let natural = self
            .world
            .sheet(id)
            .and_then(|sheet| self.gait_speeds.natural(sheet.appearance))
            .map(|n| match gait {
                Gait::Walk => n.walk_mps,
                _ => n.run_mps,
            })
            .map(|mps| mps * 1000.0 / f64::from(TICK_RATE_HZ));
        Some(natural.unwrap_or(core))
    }

    /// The stride track of entity `id`, if it has a gait.
    #[must_use]
    pub fn stride_track(&self, id: EntityId) -> Option<&StrideTrack> {
        self.stride.get(&id)
    }

    /// The ground distance in metres of one cycle of entity `id`'s `gait`
    /// clip: `appearance.2da` `walkdist` or `rundist` of its appearance row
    /// (read as a distance per cycle, `stride-measurement.md`).
    /// `None` for `Gait::Stop`, an entity with no sheet or table row, or a
    /// cell that is missing or not positive; the rate then falls back to the
    /// `creaturespeed.2da` scaling.
    #[must_use]
    pub fn stride_cycle_m(&self, id: EntityId, gait: Gait) -> Option<f64> {
        let cycle = self
            .world
            .sheet(id)
            .and_then(|sheet| self.gait_speeds.cycle_distances(sheet.appearance))?;
        match gait {
            Gait::Walk => cycle.walk_m,
            Gait::Run => cycle.run_m,
            Gait::Stop => None,
        }
    }

    /// The measured ground speed of entity `index` in metres per second (the
    /// smoothed stride ratio times its reference speed) and the ground
    /// distance of one cycle of its gait clip ([`Self::stride_cycle_m`]), for
    /// the stride rate `speed * clip length / cycle distance`. `None`
    /// when the entity has no gait or no stride track of that gait.
    #[must_use]
    pub fn entity_stride_cycle(&self, index: usize) -> Option<StrideCycle> {
        let view = self.entity_view(index)?;
        let gait = view.gait?;
        let track = self.stride.get(&view.id).filter(|t| t.gait == gait)?;
        let reference = self.stride_reference_mm_per_tick(view.id, gait)?;
        Some(StrideCycle {
            measured_mps: f64::from(track.ratio) * reference * f64::from(TICK_RATE_HZ) / 1000.0,
            cycle_m: self.stride_cycle_m(view.id, gait),
        })
    }

    /// Updates the stride tracks from the two latest snapshots and drops the
    /// stale loops of entities that started to move. Called once per tick,
    /// after the snapshots are swapped; a held tick (no time passed) changes
    /// nothing.
    pub(super) fn note_locomotion(&mut self, held: bool) {
        if held {
            return;
        }
        let mut next: BTreeMap<EntityId, StrideTrack> = BTreeMap::new();
        let mut started: Vec<EntityId> = Vec::new();
        for view in &self.current.entities {
            let Some(gait) = view.gait else {
                continue;
            };
            let Some(reference) = self.stride_reference_mm_per_tick(view.id, gait) else {
                continue;
            };
            let before = Self::view_of(&self.previous, view.id);
            if before.is_none_or(|p| p.gait.is_none()) {
                started.push(view.id);
            }
            let moved = before.map_or(0.0, |p| horizontal_mm(p.position, view.position));
            let known = self.stride.get(&view.id).filter(|t| t.gait == gait);
            let mut track = known.copied().unwrap_or_else(|| StrideTrack::fresh(gait));
            let instant = if moved > 0.0 {
                track.stalled_ticks = 0;
                ((moved / reference) as f32).clamp(MIN_STRIDE_SCALE, MAX_STRIDE_SCALE)
            } else {
                // The feet slow down with the body before the idle takes over.
                track.stalled_ticks = track.stalled_ticks.saturating_add(1);
                0.0
            };
            track.ratio = if known.is_none() {
                instant
            } else {
                track.ratio + (instant - track.ratio) * STRIDE_SMOOTHING
            };
            next.insert(view.id, track);
        }
        self.stride = next;

        let now = self.current.tick;
        for id in started {
            // A stale open loop, or a trap work clip (disarming, laying a
            // mine) the actor walked away from: its action was dropped, so
            // the clip must not come back when the actor stops.
            if self.animations.get(&id).is_some_and(|c| {
                c.tick < now
                    && ((c.looping
                        && c.ticks.is_none()
                        && !self.keeps_pose(id, c)
                        && !self.keeps_talk_under_walk(id, c))
                        || cotoroid_core::use_actions::trap::WORK_CLIPS
                            .contains(&c.animation.as_str()))
            }) {
                self.animations.remove(&id);
            }
        }
    }

    /// Whether `cue` is a forceful-talk loop of a living creature out of combat
    /// that starts to walk: the loop is kept, its phase going on under the gait
    /// (it counts from the cue's own start), so a new request for it does not
    /// restart it (ADR-0034 amendment 7, `specs/presentation.md` A6).
    fn keeps_talk_under_walk(&self, id: EntityId, cue: &AnimationCue) -> bool {
        cue.animation == FORCEFUL_TALK_CLIP
            && Self::view_of(&self.current, id).is_some_and(|v| !v.dead && !v.in_combat)
    }

    /// Records the cue of an `AnimationStarted` event. A new cue replaces the
    /// entity's earlier one, open loop or not (A6). The cue of a staged actor
    /// that a stunt clip drives is ignored: the staging record owns its clip
    /// (ADR-0033). A staged actor without a stunt clip is drawn in its own
    /// place on its own clips, and takes the cue (amendment 2: Saul
    /// Karath's prone loop before his death clip).
    pub(super) fn note_animation_started(
        &mut self,
        tick: Tick,
        entity: EntityId,
        animation: &str,
        looping: bool,
        speed_milli: u32,
        ticks: Option<u64>,
    ) {
        let stunt_driven = self
            .current
            .dialogue
            .as_ref()
            .and_then(|d| d.staging.as_ref())
            .and_then(|st| st.actor(entity))
            .is_some_and(|a| a.clip.is_some());
        if looping && super::is_model_loop(animation) {
            self.model_loops.insert(entity, animation.to_owned());
        }
        if stunt_driven {
            return;
        }
        // A forceful talk already playing on a walking creature goes on at its
        // own phase: asking for it again does not restart it.
        if looping
            && ticks.is_none()
            && animation == FORCEFUL_TALK_CLIP
            && self.animations.get(&entity).is_some_and(|c| {
                c.animation == animation
                    && c.looping
                    && c.ticks.is_none()
                    && c.condition == CueCondition::Any
            })
            && Self::view_of(&self.current, entity)
                .is_some_and(|v| v.gait.is_some() && !v.dead && !v.in_combat)
        {
            return;
        }
        self.cues += 1;
        self.animations.insert(
            entity,
            AnimationCue {
                serial: self.cues,
                tick,
                animation: animation.to_owned(),
                candidates: vec![animation.to_owned()],
                looping,
                speed_milli,
                ticks,
                condition: CueCondition::Any,
            },
        );
    }

    /// The death cue (`D2`): `die` while the entity is dead, with no fixed
    /// length. The frontend plays the model's own clip for its own length and
    /// holds the last frame; the cue ends when the entity is no longer dead
    /// or another cue replaces it.
    pub(super) fn note_died(&mut self, tick: Tick, entity: EntityId) {
        // A bashed container gets no `die` cue (`shows_wrecked`).
        if self.world.destroyed_container(entity) {
            return;
        }
        self.cues += 1;
        self.animations.insert(
            entity,
            AnimationCue {
                serial: self.cues,
                tick,
                animation: "die".to_string(),
                candidates: vec!["die".to_string(), "cdie".to_string()],
                looping: false,
                speed_milli: 1000,
                ticks: None,
                condition: CueCondition::Dead,
            },
        );
    }

    /// The cue of a door or placeable changing state (`D2`): the opening or
    /// closing clip, with no fixed length, for as long as the object stays in
    /// the new state. The frontend plays the model's clip for its own length
    /// and holds the last frame instead of cutting to the resting pose. The
    /// core's collision timing is unchanged.
    pub(super) fn note_open_state(
        &mut self,
        tick: Tick,
        entity: EntityId,
        open: bool,
        by: Option<EntityId>,
        snapshot: &cotoroid_protocol::WorldSnapshot,
    ) {
        let kind = Self::view_of(&self.current, entity)
            .or_else(|| Self::view_of(snapshot, entity))
            .map(|e| e.kind);
        let candidates = match kind {
            Some(EntityKind::Door) => {
                let side = if let Some(actor_id) = by {
                    if let (Some(actor), Some(door)) = (
                        Self::view_of(&self.current, actor_id)
                            .or_else(|| Self::view_of(snapshot, actor_id)),
                        Self::view_of(&self.current, entity)
                            .or_else(|| Self::view_of(snapshot, entity)),
                    ) {
                        let dx = actor.position.x_mm - door.position.x_mm;
                        let dy = actor.position.y_mm - door.position.y_mm;
                        let (fx, fy) = cotoroid_core::angle::unit_vector(door.facing);
                        let dot = i128::from(dx) * i128::from(fx) + i128::from(dy) * i128::from(fy);
                        if dot < 0 { 2 } else { 1 }
                    } else {
                        *self.door_sides.get(&entity).unwrap_or(&1)
                    }
                } else {
                    1
                };
                self.door_sides.insert(entity, side);
                if open {
                    if side == 2 {
                        vec!["opening2".to_string(), "opening1".to_string()]
                    } else {
                        vec!["opening1".to_string(), "opening2".to_string()]
                    }
                } else if side == 2 {
                    vec!["closing2".to_string(), "closing1".to_string()]
                } else {
                    vec!["closing1".to_string(), "closing2".to_string()]
                }
            }
            // A placeable destroyed by damage is opened by the core in the
            // same step as its `Died`: its `die` cue stays. A
            // destroyed container plays its opening instead.
            Some(EntityKind::Placeable) if self.shows_wrecked(entity) => return,
            Some(EntityKind::Placeable) => {
                if open {
                    vec!["close2open".to_string(), "open".to_string()]
                } else {
                    vec!["open2close".to_string(), "close".to_string()]
                }
            }
            _ => return,
        };
        self.cues += 1;
        self.animations.insert(
            entity,
            AnimationCue {
                serial: self.cues,
                tick,
                animation: candidates[0].clone(),
                candidates,
                looping: false,
                speed_milli: 1000,
                ticks: None,
                condition: CueCondition::Open(open),
            },
        );
    }

    /// Drops the looping cue without a duration of `id`, if it has one.
    pub(super) fn drop_open_loop(&mut self, id: EntityId) {
        if self
            .animations
            .get(&id)
            .is_some_and(|c| c.looping && c.ticks.is_none() && !self.keeps_pose(id, c))
        {
            self.animations.remove(&id);
        }
    }

    /// Follows the casts that have started: a
    /// `CastStarted` notes the tick, a power that took effect forgets it, and
    /// a cast that failed after it started (cleared, moved away from, its
    /// caster dead) takes the caster's cues of the cast with it, hold loop or
    /// not, so a cancelled cast never leaves the caster posed. A cast that
    /// failed before it started has no entry and touches nothing.
    pub(super) fn note_cast_events(&mut self, event: &CoreEvent) {
        match event {
            CoreEvent::CastStarted { tick, caster, .. } => {
                self.casts.insert(*caster, *tick);
                self.cast_holds.remove(caster);
            }
            // The cast took effect, but its caster holds the pose until the
            // action ends; keep its start so a `CastCut` can take the pose.
            CoreEvent::CastCompleted { caster, .. } => {
                if let Some(start) = self.casts.remove(caster) {
                    self.cast_holds.insert(*caster, start);
                }
            }
            // A cast cut after it took effect: its pose ends now.
            CoreEvent::CastCut { caster, .. } => {
                // A restored world (`hydrate_casts`) notes a cast in `casts` even past
                // its effect.
                if let Some(start) = self
                    .cast_holds
                    .remove(caster)
                    .or_else(|| self.casts.remove(caster))
                    && self.animations.get(caster).is_some_and(|c| c.tick >= start)
                {
                    self.animations.remove(caster);
                }
            }
            CoreEvent::CastFailed { caster, .. } => {
                if let Some(start) = self.casts.remove(caster)
                    && self.animations.get(caster).is_some_and(|c| c.tick >= start)
                {
                    self.animations.remove(caster);
                }
            }
            CoreEvent::EntityDestroyed { entity, .. } => {
                self.casts.remove(entity);
                self.cast_holds.remove(entity);
            }
            _ => {}
        }
    }

    /// Shows the cue of every cast a restored world has under way:
    /// the core derives it from the saved round, the power's row and the
    /// model, so the caster holds its pose from the phase it was in. Called
    /// when a stepper is made around a world.
    pub(super) fn hydrate_casts(&mut self) {
        let ids: Vec<EntityId> = self.current.entities.iter().map(|e| e.id).collect();
        for id in ids {
            let Some(cue) = self.world.cast_cue_now(id) else {
                continue;
            };
            self.cues += 1;
            self.animations.insert(
                id,
                AnimationCue {
                    serial: self.cues,
                    tick: Tick(cue.tick),
                    animation: cue.clip.to_owned(),
                    candidates: vec![cue.clip.to_owned()],
                    looping: cue.looping,
                    speed_milli: 1000,
                    ticks: Some(cue.ticks),
                    condition: CueCondition::Any,
                },
            );
            self.casts.insert(id, Tick(cue.tick));
        }
    }

    /// Drops the open loop of the entity an event says had its actions
    /// cleared: a steer, an interaction, an attack or a cast that ended with
    /// `ClearAllActions`. A plain `ClearAllActions` on an entity that was
    /// doing none of these has no event, so its loop stays until the next cue,
    /// movement or conversation node.
    pub(super) fn note_cleared_actions(&mut self, event: &CoreEvent) {
        let cleared = match event {
            CoreEvent::SteerStopped {
                actor,
                reason: SteerStopReason::ClearAllActions,
                ..
            }
            | CoreEvent::InteractionFailed {
                actor,
                reason: InteractionFailure::Cancelled(CancelCause::ClearAllActions),
                ..
            }
            | CoreEvent::AttackEnded {
                actor,
                reason: AttackEndReason::Cancelled(CancelCause::ClearAllActions),
                ..
            } => Some(*actor),
            CoreEvent::CastFailed {
                caster,
                reason: CastFailure::Cancelled(CancelCause::ClearAllActions),
                ..
            }
            | CoreEvent::CastCut {
                caster,
                reason: CastFailure::Cancelled(CancelCause::ClearAllActions),
                ..
            } => Some(*caster),
            _ => None,
        };
        if let Some(id) = cleared {
            self.drop_open_loop(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use cotoroid_protocol::{ActionId, EntityKind};

    use super::super::StepperConfig;
    use super::*;

    fn module_stepper() -> Stepper {
        let manager = cotoroid_core::synthetic::manager().unwrap();
        let loaded =
            cotoroid_core::load_module(&manager, cotoroid_core::synthetic::SYNTHETIC_MODULE, 0)
                .unwrap();
        Stepper::with_world(loaded.world, StepperConfig::new(0))
    }

    /// Makes the snapshots say: `id` had `gait` and moved `mm` along +X in the
    /// latest tick, and runs the per-tick bookkeeping.
    fn tick_with_move(s: &mut Stepper, id: EntityId, gait: Option<Gait>, mm: i64) {
        s.previous = s.current.clone();
        s.current.tick = Tick(s.current.tick.0 + 1);
        let view = s.current.entities.iter_mut().find(|e| e.id == id).unwrap();
        view.position.x_mm += mm;
        view.gait = gait;
        s.note_locomotion(false);
    }

    fn player(s: &Stepper) -> EntityId {
        s.entity_id(s.player_index().unwrap()).unwrap()
    }

    fn insert_cue(s: &mut Stepper, id: EntityId, tick: Tick, looping: bool, ticks: Option<u64>) {
        s.cues += 1;
        s.animations.insert(
            id,
            AnimationCue {
                serial: s.cues,
                tick,
                animation: "sit".into(),
                candidates: vec!["sit".into()],
                looping,
                speed_milli: 1000,
                ticks,
                condition: CueCondition::Any,
            },
        );
    }

    #[test]
    fn idle_phase_offset_is_stable_spread_and_in_range() {
        let a = EntityId::new(3, 0);
        assert_eq!(idle_phase_offset(a), idle_phase_offset(EntityId::new(3, 0)));
        let offsets: Vec<f32> = (0..64)
            .map(|i| idle_phase_offset(EntityId::new(i, 0)))
            .collect();
        assert!(offsets.iter().all(|o| (0.0..1.0).contains(o)));
        // Neighbouring handles do not start in lockstep: 64 handles give 64
        // different phases, spread over the whole loop.
        let mut sorted = offsets.clone();
        sorted.sort_by(f32::total_cmp);
        sorted.dedup();
        assert_eq!(sorted.len(), 64);
        assert!(sorted[0] < 0.2 && sorted[63] > 0.8, "{sorted:?}");
        // A new generation in the same slot is another entity.
        assert_ne!(
            idle_phase_offset(EntityId::new(3, 0)),
            idle_phase_offset(EntityId::new(3, 1))
        );
    }

    #[test]
    fn stride_ratio_is_one_at_the_cores_own_gait_speed() {
        let mut s = module_stepper();
        let id = player(&s);
        let (run, walk) = s.nominal_speeds_mm_per_tick();
        for _ in 0..10 {
            tick_with_move(&mut s, id, Some(Gait::Run), run as i64);
        }
        let t = s.stride_track(id).copied().unwrap();
        assert!((t.ratio - 1.0).abs() < 1e-4, "{t:?}");
        assert!(!t.is_stalled());
        // The walk gait is compared with the walk speed, not the run speed.
        for _ in 0..10 {
            tick_with_move(&mut s, id, Some(Gait::Walk), walk as i64);
        }
        let t = s.stride_track(id).copied().unwrap();
        assert_eq!(t.gait, Gait::Walk);
        assert!((t.ratio - 1.0).abs() < 1e-4, "{t:?}");
        let state = s.entity_animation_state(s.player_index().unwrap()).unwrap();
        assert_eq!(state.body_candidates, vec!["walk", "cwalk", "default"]);
        assert!(state.locomotion);
        assert!((state.speed - 1.0).abs() < 1e-4);
    }

    /// Tables that give the appearance row `appearance` the rates `walk` and
    /// `run` (m/s), through a `moverate` that names a `creaturespeed` row; the
    /// rows before it have no `moverate`.
    fn speeds_for(appearance: i32, walk: &str, run: &str) -> GaitSpeeds {
        use cotoroid_formats::twoda::TwoDa;
        let mut appearances = TwoDa::new(vec!["label".into(), "moverate".into()]);
        for row in 0..=appearance {
            let moverate = (row == appearance).then(|| "own".to_owned());
            appearances.push_row(vec![Some(format!("a{row}")), moverate]);
        }
        let mut speeds = TwoDa::new(vec!["2daname".into(), "walkrate".into(), "runrate".into()]);
        speeds.push_row(vec![
            Some("own".into()),
            Some(walk.to_owned()),
            Some(run.to_owned()),
        ]);
        GaitSpeeds::from_tables(&appearances, &speeds)
    }

    fn appearance_of(s: &Stepper, id: EntityId) -> i32 {
        s.world
            .sheet(id)
            .expect("the player has a sheet")
            .appearance
    }

    /// Tables like [`speeds_for`] that also give the row `walkdist` and
    /// `rundist` cells (`****` leaves one empty).
    fn speeds_with_distances(
        appearance: i32,
        walk: &str,
        run: &str,
        walkdist: &str,
        rundist: &str,
    ) -> GaitSpeeds {
        use cotoroid_formats::twoda::TwoDa;
        let cell = |c: &str| (c != "****").then(|| c.to_owned());
        let mut appearances = TwoDa::new(vec![
            "label".into(),
            "moverate".into(),
            "walkdist".into(),
            "rundist".into(),
        ]);
        for row in 0..=appearance {
            let own = row == appearance;
            appearances.push_row(vec![
                Some(format!("a{row}")),
                own.then(|| "own".to_owned()),
                if own { cell(walkdist) } else { None },
                if own { cell(rundist) } else { None },
            ]);
        }
        let mut speeds = TwoDa::new(vec!["2daname".into(), "walkrate".into(), "runrate".into()]);
        speeds.push_row(vec![
            Some("own".into()),
            Some(walk.to_owned()),
            Some(run.to_owned()),
        ]);
        GaitSpeeds::from_tables(&appearances, &speeds)
    }

    #[test]
    fn the_stride_cycle_pairs_the_measured_speed_with_the_appearances_walkdist() {
        let mut s = module_stepper();
        let index = s.player_index().unwrap();
        let id = player(&s);
        let appearance = appearance_of(&s, id);
        // No gait, no cycle.
        assert_eq!(s.entity_stride_cycle(index), None);

        // 1.70 / 5.40 m/s clips with cycle distances of 1.81 and 3.96 m.
        s.set_gait_speeds(speeds_with_distances(
            appearance, "1.70", "5.40", "1.81", "3.96",
        ));
        assert_eq!(s.stride_cycle_m(id, Gait::Walk), Some(1.81));
        assert_eq!(s.stride_cycle_m(id, Gait::Run), Some(3.96));
        assert_eq!(s.stride_cycle_m(id, Gait::Stop), None);

        // Running at the core's 75 mm per tick = 4.5 m/s on the ground.
        let (core_run, _) = s.nominal_speeds_mm_per_tick();
        for _ in 0..30 {
            tick_with_move(&mut s, id, Some(Gait::Run), core_run as i64);
        }
        let c = s.entity_stride_cycle(index).expect("a run track");
        assert!((c.measured_mps - 4.5).abs() < 1e-3, "{c:?}");
        assert_eq!(c.cycle_m, Some(3.96));
        // The rate a frontend derives: a run clip of 0.73 s plays at
        // 4.5 * 0.73 / 3.96 = 0.83 of its natural rate.
        let rate = c.measured_mps * 0.73 / c.cycle_m.unwrap();
        assert!((rate - 0.8295).abs() < 0.01, "{rate}");

        // A walk uses the walk distance, and the measured speed follows.
        let (_, core_walk) = s.nominal_speeds_mm_per_tick();
        for _ in 0..30 {
            tick_with_move(&mut s, id, Some(Gait::Walk), core_walk as i64);
        }
        let c = s.entity_stride_cycle(index).unwrap();
        assert!((c.measured_mps - 1.8).abs() < 1e-3, "{c:?}");
        assert_eq!(c.cycle_m, Some(1.81));

        // A missing or non-positive cell leaves no cycle: the creaturespeed
        // scaling stays in force.
        for cell in ["****", "0", "-1"] {
            s.set_gait_speeds(speeds_with_distances(
                appearance, "1.70", "5.40", cell, cell,
            ));
            assert_eq!(
                s.entity_stride_cycle(index).unwrap().cycle_m,
                None,
                "{cell}"
            );
        }
        // No tables at all: still the measured speed (against the core's reference).
        s.set_gait_speeds(GaitSpeeds::none());
        // (The smoothed ratio settles against the new reference.)
        for _ in 0..60 {
            tick_with_move(&mut s, id, Some(Gait::Walk), core_walk as i64);
        }
        let c = s.entity_stride_cycle(index).unwrap();
        assert_eq!(c.cycle_m, None);
        assert!((c.measured_mps - 1.8).abs() < 1e-3, "{c:?}");
    }

    #[test]
    fn the_stride_reference_is_the_entitys_natural_clip_speed() {
        let mut s = module_stepper();
        let index = s.player_index().unwrap();
        let id = player(&s);
        let (core_run, core_walk) = s.nominal_speeds_mm_per_tick();
        // Without tables: the core's gait speeds (the first version of A2).
        assert_eq!(
            s.stride_reference_mm_per_tick(id, Gait::Run),
            Some(core_run)
        );
        assert_eq!(
            s.stride_reference_mm_per_tick(id, Gait::Walk),
            Some(core_walk)
        );

        // The creature's appearance row names 1.70 / 5.40 m/s: 28.33 / 90 mm per tick.
        s.set_gait_speeds(speeds_for(appearance_of(&s, id), "1.70", "5.40"));
        let run = s.stride_reference_mm_per_tick(id, Gait::Run).unwrap();
        let walk = s.stride_reference_mm_per_tick(id, Gait::Walk).unwrap();
        assert!((run - 90.0).abs() < 1e-9 && (walk - 1700.0 / 60.0).abs() < 1e-9);
        assert_eq!(s.stride_reference_mm_per_tick(id, Gait::Stop), None);

        // Moving at the core's 75 mm per tick, the run clip (authored for 90)
        // plays at 75 / 90: the feet then match the ground.
        for _ in 0..20 {
            tick_with_move(&mut s, id, Some(Gait::Run), core_run as i64);
        }
        let ratio = s.stride_track(id).unwrap().ratio;
        assert!((ratio - 75.0 / 90.0).abs() < 1e-4, "{ratio}");
        let state = s.entity_animation_state(index).unwrap();
        assert!(state.locomotion && (state.speed - 75.0 / 90.0).abs() < 1e-4);
        // Haste is still read from the ground covered, now against the clip.
        for _ in 0..40 {
            tick_with_move(&mut s, id, Some(Gait::Run), 2 * core_run as i64);
        }
        assert!((s.stride_track(id).unwrap().ratio - 150.0 / 90.0).abs() < 0.01);
        // The walk gait uses the walk rate: 1.8 m/s on a 1.70 m/s clip.
        for _ in 0..20 {
            tick_with_move(&mut s, id, Some(Gait::Walk), core_walk as i64);
        }
        let ratio = s.stride_track(id).unwrap().ratio;
        assert!((ratio - 30.0 / (1700.0 / 60.0)).abs() < 1e-4, "{ratio}");
    }

    #[test]
    fn an_entity_with_no_natural_speed_falls_back_to_the_cores_gait_speed() {
        let mut s = module_stepper();
        let id = player(&s);
        let (core_run, core_walk) = s.nominal_speeds_mm_per_tick();
        let appearance = appearance_of(&s, id);
        // A table for another appearance row only: this entity has none.
        s.set_gait_speeds(speeds_for(appearance + 3, "1.70", "5.40"));
        assert_eq!(
            s.stride_reference_mm_per_tick(id, Gait::Run),
            Some(core_run)
        );
        // A row that cannot move (0 / 0) has none either.
        s.set_gait_speeds(speeds_for(appearance, "0", "0"));
        assert_eq!(
            s.stride_reference_mm_per_tick(id, Gait::Walk),
            Some(core_walk)
        );
        // An entity with no sheet (a handle the world does not know).
        s.set_gait_speeds(speeds_for(appearance, "1.70", "5.40"));
        let unknown = EntityId::new(900, 0);
        assert_eq!(
            s.stride_reference_mm_per_tick(unknown, Gait::Run),
            Some(core_run)
        );
        // And the ratio then reads one at the core's own pace.
        s.set_gait_speeds(speeds_for(appearance + 3, "1.70", "5.40"));
        for _ in 0..10 {
            tick_with_move(&mut s, id, Some(Gait::Run), core_run as i64);
        }
        assert!((s.stride_track(id).unwrap().ratio - 1.0).abs() < 1e-4);
    }

    #[test]
    fn stride_ratio_follows_haste_and_slow() {
        let mut s = module_stepper();
        let id = player(&s);
        let (run, _) = s.nominal_speeds_mm_per_tick();
        // Hasted: twice the ground per tick, so the clip plays twice as fast.
        for _ in 0..30 {
            tick_with_move(&mut s, id, Some(Gait::Run), 2 * run as i64);
        }
        let hasted = s.stride_track(id).unwrap().ratio;
        assert!((hasted - 2.0).abs() < 0.01, "{hasted}");
        // Slowed to half: the rate eases down, it does not jump.
        tick_with_move(&mut s, id, Some(Gait::Run), (run / 2.0) as i64);
        let first = s.stride_track(id).unwrap().ratio;
        assert!(first < hasted && first > 1.0, "{first}");
        for _ in 0..40 {
            tick_with_move(&mut s, id, Some(Gait::Run), (run / 2.0) as i64);
        }
        let slowed = s.stride_track(id).unwrap().ratio;
        assert!((slowed - 0.5).abs() < 0.01, "{slowed}");
        // Never below the floor, never above the ceiling.
        for _ in 0..60 {
            tick_with_move(&mut s, id, Some(Gait::Run), 1);
        }
        assert!(s.stride_track(id).unwrap().ratio >= MIN_STRIDE_SCALE);
        for _ in 0..60 {
            tick_with_move(&mut s, id, Some(Gait::Run), 100_000);
        }
        assert!(s.stride_track(id).unwrap().ratio <= MAX_STRIDE_SCALE);
    }

    #[test]
    fn a_gait_with_no_ground_covered_plays_the_idle_after_a_short_stall() {
        let mut s = module_stepper();
        let index = s.player_index().unwrap();
        let id = player(&s);
        let (run, _) = s.nominal_speeds_mm_per_tick();
        for _ in 0..5 {
            tick_with_move(&mut s, id, Some(Gait::Run), run as i64);
        }
        // Held against a blocker: the gait stays set, the position does not move.
        for ticks_stalled in 1..=STALL_TICKS {
            tick_with_move(&mut s, id, Some(Gait::Run), 0);
            let state = s.entity_animation_state(index).unwrap();
            if ticks_stalled < STALL_TICKS {
                // A one-tick hitch (a corner, a door) keeps the run loop.
                assert_eq!(state.body_candidates[0], "run", "tick {ticks_stalled}");
                assert!(state.locomotion);
            } else {
                assert_eq!(state.body_candidates[0], "pause1");
                assert!(!state.locomotion);
                assert!(state.looping);
            }
        }
        // It moves again: the run loop is back at once.
        tick_with_move(&mut s, id, Some(Gait::Run), run as i64);
        let state = s.entity_animation_state(index).unwrap();
        assert_eq!(state.body_candidates[0], "run");
        assert!(state.locomotion);
    }

    #[test]
    fn the_feet_slow_down_as_soon_as_no_ground_is_covered() {
        let mut s = module_stepper();
        let index = s.player_index().unwrap();
        let id = player(&s);
        let (run, _) = s.nominal_speeds_mm_per_tick();
        for _ in 0..10 {
            tick_with_move(&mut s, id, Some(Gait::Run), run as i64);
        }
        let mut before = s.entity_animation_state(index).unwrap().speed;
        for _ in 1..STALL_TICKS {
            tick_with_move(&mut s, id, Some(Gait::Run), 0);
            let state = s.entity_animation_state(index).unwrap();
            assert!(state.locomotion && state.speed <= before * 0.6, "{state:?}");
            before = state.speed;
        }
        assert!(before < 0.05, "{before}");
    }

    #[test]
    fn the_stride_keeps_up_with_a_creature_that_sets_off() {
        let mut s = module_stepper();
        let id = player(&s);
        let (run, _) = s.nominal_speeds_mm_per_tick();
        // What the clip covers and what the body does, in millimetres.
        let (mut clip, mut body) = (0.0, 0.0);
        for tick in 0..30 {
            let mm = cotoroid_core::ramped_speed(run as i64, tick);
            tick_with_move(&mut s, id, Some(Gait::Run), mm);
            clip += f64::from(s.stride_track(id).unwrap().ratio) * run;
            body += mm as f64;
        }
        // Less than a tenth of a metre apart after half a second.
        assert!((body - clip).abs() < 100.0, "body {body}, clip {clip}");
    }

    #[test]
    fn a_gait_change_or_a_stop_starts_a_new_track() {
        let mut s = module_stepper();
        let id = player(&s);
        let (run, walk) = s.nominal_speeds_mm_per_tick();
        for _ in 0..10 {
            tick_with_move(&mut s, id, Some(Gait::Run), 2 * run as i64);
        }
        // Walking at the walk speed: the ratio is read against the walk
        // speed from the first tick, not blended with the hasted run.
        tick_with_move(&mut s, id, Some(Gait::Walk), walk as i64);
        let t = s.stride_track(id).unwrap();
        assert_eq!((t.gait, t.stalled_ticks), (Gait::Walk, 0));
        assert!((t.ratio - 1.0).abs() < 1e-4, "{t:?}");
        tick_with_move(&mut s, id, None, 0);
        assert!(s.stride_track(id).is_none());
    }

    #[test]
    fn held_ticks_do_not_count_as_a_stall() {
        let mut s = module_stepper();
        let id = player(&s);
        let (run, _) = s.nominal_speeds_mm_per_tick();
        for _ in 0..3 {
            tick_with_move(&mut s, id, Some(Gait::Run), run as i64);
        }
        for _ in 0..30 {
            s.previous = s.current.clone();
            s.note_locomotion(true);
        }
        assert_eq!(s.stride_track(id).unwrap().stalled_ticks, 0);
    }

    #[test]
    fn a_looping_cue_without_a_duration_is_dropped_when_the_entity_starts_to_move() {
        let mut s = module_stepper();
        let index = s.player_index().unwrap();
        let id = player(&s);
        let now = s.current.tick;
        insert_cue(&mut s, id, now, true, None);
        assert_eq!(s.entity_animation_state(index).unwrap().serial, s.cues);
        let (run, _) = s.nominal_speeds_mm_per_tick();
        tick_with_move(&mut s, id, Some(Gait::Run), run as i64);
        assert!(s.animation_cue(index).is_none());
        // It does not come back when the entity stops.
        for _ in 0..3 {
            tick_with_move(&mut s, id, Some(Gait::Run), run as i64);
        }
        tick_with_move(&mut s, id, None, 0);
        let state = s.entity_animation_state(index).unwrap();
        assert_eq!(state.serial, 0);
        assert_eq!(state.body_candidates[0], "pause1");
    }

    /// A forceful talk loop is not a stale loop when its speaker walks: it stays,
    /// and asking for it again on the walking creature keeps the same cue.
    #[test]
    fn a_forceful_talk_loop_goes_on_under_a_walk_and_is_not_restarted_by_a_request() {
        let mut s = module_stepper();
        let index = s.player_index().unwrap();
        let id = player(&s);
        let now = s.current.tick;
        insert_cue(&mut s, id, now, true, None);
        s.animations.get_mut(&id).unwrap().animation = FORCEFUL_TALK_CLIP.to_owned();
        let serial = s.cues;
        let (run, _) = s.nominal_speeds_mm_per_tick();
        tick_with_move(&mut s, id, Some(Gait::Run), run as i64);
        assert!(s.animation_cue(index).is_some());
        s.note_animation_started(s.current.tick, id, FORCEFUL_TALK_CLIP, true, 1000, None);
        assert_eq!(s.cues, serial, "no new cue");
        assert_eq!(s.animation_cue(index).unwrap().serial, serial);
        // Standing, a request is a new cue as ever.
        tick_with_move(&mut s, id, None, 0);
        s.note_animation_started(s.current.tick, id, FORCEFUL_TALK_CLIP, true, 1000, None);
        assert_eq!(s.cues, serial + 1);
    }

    #[test]
    fn a_cue_that_started_with_the_move_or_that_ends_by_itself_is_kept() {
        let mut s = module_stepper();
        let index = s.player_index().unwrap();
        let id = player(&s);
        let (run, _) = s.nominal_speeds_mm_per_tick();
        // Started in the same tick as the move (not older than it): kept.
        let same = Tick(s.current.tick.0 + 1);
        insert_cue(&mut s, id, same, true, None);
        tick_with_move(&mut s, id, Some(Gait::Run), run as i64);
        assert!(s.animation_cue(index).is_some());
        // A cue with a duration expires on its own and is never dropped here.
        tick_with_move(&mut s, id, None, 0);
        let earlier = s.tick();
        insert_cue(&mut s, id, earlier, true, Some(300));
        tick_with_move(&mut s, id, Some(Gait::Run), run as i64);
        assert!(s.animation_cue(index).is_some());
        // A one-shot cue is not an open loop.
        tick_with_move(&mut s, id, None, 0);
        let earlier = s.tick();
        insert_cue(&mut s, id, earlier, false, None);
        tick_with_move(&mut s, id, Some(Gait::Run), run as i64);
        assert!(s.animation_cue(index).is_some());
        // A cue that arrives while the entity already moves is not "the start".
        tick_with_move(&mut s, id, Some(Gait::Run), run as i64);
        let now = s.tick();
        insert_cue(&mut s, id, now, true, None);
        tick_with_move(&mut s, id, Some(Gait::Run), run as i64);
        assert!(s.animation_cue(index).is_some());
    }

    #[test]
    fn a_trap_work_clip_ends_when_its_actor_walks_off_and_does_not_come_back() {
        for clip in cotoroid_core::use_actions::trap::WORK_CLIPS {
            let mut s = module_stepper();
            let index = s.player_index().unwrap();
            let id = player(&s);
            let earlier = s.tick();
            insert_cue(&mut s, id, earlier, false, Some(270));
            s.animations.get_mut(&id).unwrap().animation = clip.to_owned();
            // Standing: the clip plays.
            tick_with_move(&mut s, id, None, 0);
            assert!(s.animation_cue(index).is_some(), "{clip}");
            // Walked off (the disarm was dropped): gone, and not back on the stop.
            let (run, _) = s.nominal_speeds_mm_per_tick();
            tick_with_move(&mut s, id, Some(Gait::Run), run as i64);
            assert!(s.animation_cue(index).is_none(), "{clip}");
            tick_with_move(&mut s, id, None, 0);
            assert_eq!(s.entity_animation_state(index).unwrap().serial, 0, "{clip}");
        }
    }

    #[test]
    fn a_new_cue_replaces_an_open_loop() {
        let mut s = module_stepper();
        let index = s.player_index().unwrap();
        let id = player(&s);
        let now = s.tick();
        insert_cue(&mut s, id, now, true, None);
        let first = s.cues;
        // The same path the `AnimationStarted` event takes.
        s.note_animation_started(Tick(now.0 + 5), id, "bow", false, 1000, Some(30));
        let cue = s.animation_cue(index).unwrap();
        assert!(cue.serial > first);
        assert_eq!(cue.animation, "bow");
        assert!(!cue.looping);
    }

    #[test]
    fn cleared_actions_drop_an_open_loop() {
        let mut s = module_stepper();
        let index = s.player_index().unwrap();
        let id = player(&s);
        let other = EntityId::new(id.index + 1, 0);
        let now = s.tick();
        let events = [
            CoreEvent::SteerStopped {
                tick: now,
                actor: id,
                reason: SteerStopReason::ClearAllActions,
            },
            CoreEvent::InteractionFailed {
                tick: now,
                action: ActionId(1),
                actor: id,
                target: other,
                reason: InteractionFailure::Cancelled(CancelCause::ClearAllActions),
            },
            CoreEvent::AttackEnded {
                tick: now,
                action: ActionId(1),
                actor: id,
                target: other,
                rounds: 0,
                reason: AttackEndReason::Cancelled(CancelCause::ClearAllActions),
            },
            CoreEvent::CastFailed {
                tick: now,
                action: ActionId(1),
                caster: id,
                spell: 1,
                reason: CastFailure::Cancelled(CancelCause::ClearAllActions),
            },
        ];
        for event in &events {
            insert_cue(&mut s, id, now, true, None);
            s.note_cleared_actions(event);
            assert!(s.animation_cue(index).is_none(), "{event:?}");
        }
        // Other causes, other actors and cues that end by themselves stay.
        let keeps = [
            CoreEvent::SteerStopped {
                tick: now,
                actor: id,
                reason: SteerStopReason::MoveIntent,
            },
            CoreEvent::SteerStopped {
                tick: now,
                actor: other,
                reason: SteerStopReason::ClearAllActions,
            },
            CoreEvent::AttackEnded {
                tick: now,
                action: ActionId(1),
                actor: id,
                target: other,
                rounds: 0,
                reason: AttackEndReason::Cancelled(CancelCause::Replaced),
            },
        ];
        insert_cue(&mut s, id, now, true, None);
        for event in &keeps {
            s.note_cleared_actions(event);
            assert!(s.animation_cue(index).is_some(), "{event:?}");
        }
        insert_cue(&mut s, id, now, true, Some(60));
        s.note_cleared_actions(&events[0]);
        assert!(s.animation_cue(index).is_some());
    }

    fn cast_started(tick: Tick, caster: EntityId) -> CoreEvent {
        CoreEvent::CastStarted {
            tick,
            action: ActionId(1),
            caster,
            spell: 1,
            target: None,
            location: None,
            cost: 0,
            impact_tick: Tick(tick.0 + 90),
            end_tick: Tick(tick.0 + 179),
            fake: false,
        }
    }

    fn cast_failed(tick: Tick, caster: EntityId, cause: CancelCause) -> CoreEvent {
        CoreEvent::CastFailed {
            tick,
            action: ActionId(1),
            caster,
            spell: 1,
            reason: CastFailure::Cancelled(cause),
        }
    }

    #[test]
    fn a_cast_cancelled_after_it_started_takes_its_hold_loop_with_it() {
        let mut s = module_stepper();
        let index = s.player_index().unwrap();
        let id = player(&s);
        let start = Tick(10);
        // The conjure, the cast's start, then the hold loop with its own end.
        s.note_animation_started(start, id, "castout1", false, 1000, Some(40));
        s.note_cast_events(&cast_started(start, id));
        s.note_animation_started(Tick(50), id, "castoutlp1", true, 1000, Some(50));
        assert_eq!(s.animation_cue(index).unwrap().animation, "castoutlp1");
        // Each way a started cast ends early takes the loop, though it has a
        // duration: `note_cleared_actions` alone would keep it.
        for cause in [
            CancelCause::ClearAllActions,
            CancelCause::MoveIntent,
            CancelCause::Replaced,
        ] {
            s.note_animation_started(start, id, "castout1", false, 1000, Some(40));
            s.note_cast_events(&cast_started(start, id));
            s.note_animation_started(Tick(50), id, "castoutlp1", true, 1000, Some(50));
            let failed = cast_failed(Tick(60), id, cause);
            s.note_cleared_actions(&failed);
            s.note_cast_events(&failed);
            assert!(s.animation_cue(index).is_none(), "{cause:?}");
        }
    }

    #[test]
    fn a_cast_cut_after_it_took_effect_takes_its_hold_loop_with_it() {
        let mut s = module_stepper();
        let index = s.player_index().unwrap();
        let id = player(&s);
        let completed = CoreEvent::CastCompleted {
            tick: Tick(21),
            action: ActionId(1),
            caster: id,
            spell: 1,
            target: None,
            location: None,
            spent: 0,
            force_points: 0,
            impact_ran: true,
        };
        for cause in [CancelCause::ClearAllActions, CancelCause::MoveIntent] {
            s.note_animation_started(Tick(10), id, "castout1", false, 1000, Some(40));
            s.note_cast_events(&cast_started(Tick(10), id));
            s.note_cast_events(&completed);
            s.note_animation_started(Tick(50), id, "castoutlp1", true, 1000, Some(50));
            let cut = CoreEvent::CastCut {
                tick: Tick(60),
                action: ActionId(1),
                caster: id,
                spell: 1,
                reason: CastFailure::Cancelled(cause),
            };
            s.note_cleared_actions(&cut);
            s.note_cast_events(&cut);
            assert!(s.animation_cue(index).is_none(), "{cause:?}");
        }
        // A cut of a cast seen only by a restore (`hydrate_casts` notes it in
        // `casts`) drops the pose too.
        s.casts.insert(id, Tick(70));
        s.note_animation_started(Tick(70), id, "castoutlp1", true, 1000, Some(50));
        s.note_cast_events(&CoreEvent::CastCut {
            tick: Tick(80),
            action: ActionId(2),
            caster: id,
            spell: 1,
            reason: CastFailure::CasterDead,
        });
        assert!(s.animation_cue(index).is_none());
    }

    #[test]
    fn a_cast_that_failed_before_it_started_or_took_effect_leaves_the_cue() {
        let mut s = module_stepper();
        let index = s.player_index().unwrap();
        let id = player(&s);
        // Never started (out of range, cancelled on the way): an unrelated
        // cue with a duration stays.
        s.note_animation_started(Tick(5), id, "bow", true, 1000, Some(600));
        s.note_cast_events(&cast_failed(Tick(6), id, CancelCause::ClearAllActions));
        assert_eq!(s.animation_cue(index).unwrap().animation, "bow");
        // Took effect: the sequence ends by itself, and a later event of the
        // entity does not touch what plays after it.
        s.note_cast_events(&cast_started(Tick(10), id));
        s.note_animation_started(Tick(10), id, "castout1", false, 1000, Some(40));
        s.note_cast_events(&CoreEvent::CastCompleted {
            tick: Tick(100),
            action: ActionId(1),
            caster: id,
            spell: 1,
            target: None,
            location: None,
            spent: 0,
            force_points: 0,
            impact_ran: false,
        });
        s.note_animation_started(Tick(100), id, "catchsab", false, 1000, Some(30));
        s.note_cast_events(&cast_failed(Tick(101), id, CancelCause::ClearAllActions));
        assert_eq!(s.animation_cue(index).unwrap().animation, "catchsab");
    }

    #[test]
    fn only_creatures_get_a_resting_phase_offset_and_the_stride_starts_at_zero() {
        let mut s = module_stepper();
        let index = s.player_index().unwrap();
        let id = player(&s);
        let state = s.entity_animation_state(index).unwrap();
        assert_eq!(state.phase_offset, idle_phase_offset(id));
        // A door's closed pose is not a creature's idle loop.
        let door = (0..s.entity_count())
            .find(|i| s.entity_kind(*i) == Some(EntityKind::Door))
            .expect("the synthetic module has a door");
        assert_eq!(s.entity_animation_state(door).unwrap().phase_offset, 0.0);
        // A moving entity's stride starts at phase 0 (the feet plant on a fixed pose).
        let (run, _) = s.nominal_speeds_mm_per_tick();
        tick_with_move(&mut s, id, Some(Gait::Run), run as i64);
        assert_eq!(s.entity_animation_state(index).unwrap().phase_offset, 0.0);
    }
}
