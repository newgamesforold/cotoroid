// SPDX-License-Identifier: GPL-3.0-or-later

//! The job queue, trigger tests and destruction (ADR-0012 sections 3-5).

use std::collections::BTreeSet;

use cotoroid_protocol::{
    CoreEvent, DropReason, EntityId, EntityKind, Facing, PlayContext, ScriptHook, ScriptObject,
    ScriptSource,
};

use super::host::bump;
use super::state::{EventData, Job};
use crate::geometry::{Point2, polygon_contains, round_half_even_saturating};
use crate::party::ESCORT_GRACE_TICKS;
use crate::world::{TICK_RATE_HZ, World};

use super::HEARTBEAT_TICKS;
use crate::stealth::mix;

/// A creature's heartbeat interval is `3000 + uniform(0..1199)` ms.
const HEARTBEAT_CREATURE_MIN_MS: u64 = 3000;
const HEARTBEAT_CREATURE_SPREAD_MS: u64 = 1200;
/// Keeps the heartbeat draw apart from the other hashes of an owner and a tick.
const HEARTBEAT_SALT: u64 = 0x4845_4152_5442_4541;

/// Largest delay accepted, in ticks (about 2,300 years at 60 Hz); longer
/// delays are clamped.
const MAX_DELAY_TICKS: i64 = 1 << 42;

/// A script delay in seconds as whole ticks: `seconds * 60` (exact in `f64`:
/// an `f32` times 60 needs at most 30 significant bits), rounded half to
/// even (ADR-0006). Negative, zero and non-finite delays are 0 ticks.
#[must_use]
pub(crate) fn delay_ticks(seconds: f32) -> u64 {
    if !seconds.is_finite() || seconds <= 0.0 {
        return 0;
    }
    let ticks = round_half_even_saturating(f64::from(seconds) * f64::from(TICK_RATE_HZ));
    u64::try_from(ticks.clamp(0, MAX_DELAY_TICKS)).unwrap_or(0)
}

/// A script facing (degrees counter-clockwise from +X, "0 = East, 90 =
/// North") as a core [`Facing`] (65,536 per turn, 0 = model looks along +Y):
/// `(degrees - 90) * 65536 / 360` in `f64`, rounded half to even, wrapped
/// into one turn. `None` for a non-finite value.
#[must_use]
pub(crate) fn script_degrees_to_facing(degrees: f32) -> Option<Facing> {
    if !degrees.is_finite() {
        return None;
    }
    let units = (f64::from(degrees) - 90.0) * 65_536.0 / 360.0;
    let rounded = round_half_even_saturating(units).rem_euclid(65_536);
    u16::try_from(rounded).ok().map(Facing)
}

/// A core facing as script degrees in `[0, 360)`.
#[must_use]
pub(crate) fn facing_to_script_degrees(facing: Facing) -> f32 {
    // facing * 360 / 65536 is exact in f64 (a division by a power of two).
    let mut d = f64::from(facing.0) * 360.0 / 65_536.0 + 90.0;
    if d >= 360.0 {
        d -= 360.0;
    }
    d as f32
}

impl World {
    /// The period in ticks of the heartbeat of `owner` whose previous beat fell due at `due`
    /// A creature (the player and party included) draws
    /// `3000 + uniform(0..1199)` ms each beat, 180..=251 ticks; a placeable, door, trigger,
    /// area-of-effect object, the area and the module keep 6 s, 360 ticks. The draw is a hash of
    /// the world seed, the owner's identity and `due`, not a stream, so it needs no saved
    /// state and moves no other random outcome (ADR-0051).
    #[must_use]
    pub fn heartbeat_period(&self, owner: ScriptObject, due: u64) -> u64 {
        let ScriptObject::Entity(id) = owner else {
            return HEARTBEAT_TICKS;
        };
        let creature = self
            .entities
            .get(&id)
            .is_some_and(|e| matches!(e.kind, EntityKind::Player | EntityKind::Creature));
        if !creature {
            return HEARTBEAT_TICKS;
        }
        let seed = self.combat.dice.seed();
        let seed = u64::from_le_bytes([
            seed[0], seed[1], seed[2], seed[3], seed[4], seed[5], seed[6], seed[7],
        ]);
        let word = mix(seed ^ mix(self.stream_identity(id) ^ mix(due ^ HEARTBEAT_SALT)));
        let ms = HEARTBEAT_CREATURE_MIN_MS + word % HEARTBEAT_CREATURE_SPREAD_MS;
        ms * u64::from(TICK_RATE_HZ) / 1000
    }

    /// The tick number as a `u64`.
    pub(crate) fn now(&self) -> u64 {
        self.tick().0
    }

    /// Queues `job` due at `due` (a past or present tick runs in this tick's
    /// script phase).
    pub(crate) fn queue_job(&mut self, due: u64, job: Job) {
        if let Some(s) = self.script.as_mut() {
            s.push(due, job);
        }
    }

    /// Carries out the destruction of `entity` now when one is already due
    /// (`DestroyObject` with no delay earlier in the same tick): its queued
    /// job is taken out and run. `true` when it went. For the routines that
    /// put a party table's creature back: the body about to go is not the
    /// creature that stands there (ADR-0027 amendment 28).
    pub(crate) fn destroy_if_due(&mut self, entity: EntityId) -> bool {
        let now = self.now();
        let Some((due, job)) = self.script.as_deref_mut().and_then(|s| {
            let key = s
                .queue
                .range(..=(now, u64::MAX))
                .find(|(_, j)| matches!(j, Job::Destroy { entity: e, .. } if *e == entity))
                .map(|(k, _)| *k)?;
            s.queue.remove(&key).map(|j| (key.0, j))
        }) else {
            return false;
        };
        self.run_job(due, job);
        true
    }

    /// Step 4 of the tick: polygon crossings of creatures and the player.
    pub(crate) fn trigger_phase(&mut self) {
        // The encounter update first (ADR-0053
        // amendment 1): a wave admitted by this tick's crossings spawns
        // from the next tick, after its `OnEntered` has run.
        self.encounter_phase();
        let tick = self.tick();
        let now = tick.0;
        // The main character enters with a companion that leads (ADR-0027
        // amendment 32).
        let escorted = self.escorted_main();
        let main = self.player();
        let leader = self.control.leader().or(main);
        let talking = !matches!(self.control.context(), PlayContext::World);
        let scenes: BTreeSet<EntityId> = escorted
            .and(self.script.as_deref())
            .map(|s| s.polygons.keys().copied())
            .into_iter()
            .flatten()
            .filter(|t| self.scene_trigger(*t))
            .collect();
        let Some(state) = self.script.as_deref_mut() else {
            return;
        };
        if state.polygons.is_empty() {
            return;
        }
        let movers: Vec<(EntityId, Point2)> = self
            .entities
            .iter()
            .filter(|(_, e)| matches!(e.kind, EntityKind::Player | EntityKind::Creature))
            .map(|(id, e)| {
                let c = |v: i64| i32::try_from(v).unwrap_or(0);
                (*id, Point2::new(c(e.position.x_mm), c(e.position.y_mm)))
            })
            .collect();
        let mut fired = Vec::new();
        for (trigger, poly) in &state.polygons {
            if !self.entities.contains_key(trigger) {
                continue;
            }
            // An encounter set inactive fires nothing.
            if state
                .obj(ScriptObject::Entity(*trigger))
                .is_some_and(|o| o.encounter_inactive)
            {
                continue;
            }
            let inside_now = state.occupants.entry(*trigger).or_default();
            inside_now.retain(|m| self.entities.contains_key(m));
            // The main character entered with the leader and has not been
            // here itself yet: it stays inside while the leader is or a
            // conversation lasts, and a little longer.
            let held = main.filter(|_| state.escorted.contains_key(trigger));
            if let Some(main) = held {
                let stands = |who: Option<EntityId>| {
                    movers
                        .iter()
                        .any(|(m, p)| Some(*m) == who && polygon_contains(poly, *p))
                };
                let until = state.escorted.get(trigger).copied().unwrap_or(0);
                if stands(Some(main)) || !inside_now.contains(&main) {
                    state.escorted.remove(trigger);
                } else if talking || stands(leader) {
                    state
                        .escorted
                        .insert(*trigger, now.saturating_add(ESCORT_GRACE_TICKS));
                } else if now >= until {
                    state.escorted.remove(trigger);
                }
            }
            for (mover, p) in &movers {
                let inside = polygon_contains(poly, *p)
                    || (held == Some(*mover) && state.escorted.contains_key(trigger));
                let was = inside_now.contains(mover);
                if inside && !was {
                    inside_now.insert(*mover);
                    fired.push((*trigger, *mover, true));
                } else if !inside && was {
                    inside_now.remove(mover);
                    fired.push((*trigger, *mover, false));
                }
            }
            if let Some((leader, main)) = escorted
                && fired.contains(&(*trigger, leader, true))
                && scenes.contains(trigger)
                && inside_now.insert(main)
            {
                state
                    .escorted
                    .insert(*trigger, now.saturating_add(ESCORT_GRACE_TICKS));
                fired.push((*trigger, main, true));
            }
        }
        // The first trigger phase of an arrival (the area's `OnEnter` waits
        // in the queue): what the placement of the leader enters, and the
        // main character entering with it, runs before the area's `OnEnter`;
        // the followers' enters run after it (ADR-0012 amendment 40).
        let arrival = (!fired.is_empty())
            .then(|| state.queue.range(..=(now, u64::MAX)))
            .into_iter()
            .flatten()
            .find(|(_, j)| {
                matches!(
                    j,
                    Job::Hook {
                        owner: ScriptObject::Area,
                        hook: ScriptHook::Enter,
                        ..
                    }
                )
            })
            .map(|(k, _)| *k);
        let placed: Vec<bool> = fired
            .iter()
            .map(|&(trigger, mover, entered)| {
                arrival.is_some()
                    && entered
                    && leader.is_some_and(|l| {
                        mover == l || (Some(mover) == main && fired.contains(&(trigger, l, true)))
                    })
            })
            .collect();
        let mut placement_jobs = Vec::new();
        let mut leaving = Vec::new();
        let mut trap_entries = Vec::new();
        let mut encounter_crossings = Vec::new();
        for ((trigger, mover, entered), placed) in fired.into_iter().zip(placed) {
            let who = Some(ScriptObject::Entity(mover));
            let (hook, data) = if entered {
                self.out.push(CoreEvent::TriggerEntered {
                    tick,
                    trigger,
                    entity: mover,
                });
                (
                    ScriptHook::Enter,
                    EventData {
                        entering: who,
                        ..EventData::default()
                    },
                )
            } else {
                self.out.push(CoreEvent::TriggerExited {
                    tick,
                    trigger,
                    entity: mover,
                });
                (
                    ScriptHook::Exit,
                    EventData {
                        exiting: who,
                        ..EventData::default()
                    },
                )
            };
            // A trigger that links to a module and is entered by the leader
            // changes module instead of running its `OnEnter` (ADR-0023).
            if entered && World::leads_away(&self.control, &self.transit.links, trigger, mover) {
                leaving.push(trigger);
                continue;
            }
            if entered {
                trap_entries.push((trigger, mover));
            }
            // An encounter runs its hooks for every crossing
            // (ADR-0053 amendment 1).
            encounter_crossings.push((trigger, mover, entered));
            let job = Job::Hook {
                owner: ScriptObject::Entity(trigger),
                hook,
                data,
            };
            if placed {
                placement_jobs.push(job);
            } else {
                state.push(now, job);
            }
        }
        if let Some(key) = arrival.filter(|_| !placement_jobs.is_empty()) {
            // The area's `OnEnter` and what was queued behind it for this
            // tick go behind the placement's enters, in their order.
            let behind: Vec<(u64, Job)> = state
                .queue
                .range(key..=(now, u64::MAX))
                .map(|(k, _)| *k)
                .collect::<Vec<_>>()
                .into_iter()
                .filter_map(|k| state.queue.remove(&k).map(|j| (k.0, j)))
                .collect();
            for job in placement_jobs {
                state.push(key.0, job);
            }
            for (due, job) in behind {
                state.push(due, job);
            }
        }
        for trigger in leaving {
            self.request_trigger_transition(trigger);
        }
        // A trap in the area goes off (ADR-0030 amendment 3).
        for (trigger, mover) in trap_entries {
            self.trap_entered(trigger, mover);
        }
        // After the hooks are queued: admission runs before `OnEntered`.
        for (trigger, mover, entered) in encounter_crossings {
            self.encounter_crossed(trigger, mover, entered);
        }
    }

    /// Step 5 of the tick: run due jobs in `(due, sequence)` order until
    /// none is due or the per-tick budget is spent (at least one job runs
    /// per tick, so the queue always makes progress).
    pub(crate) fn script_phase(&mut self) {
        let tick = self.tick();
        let now = tick.0;
        let mut ran = false;
        loop {
            let Some(state) = self.script.as_mut() else {
                return;
            };
            let Some((&key, _)) = state.queue.first_key_value() else {
                break;
            };
            if key.0 > now {
                break;
            }
            if ran && state.tick_instructions >= state.config.tick_instructions {
                let deferred = state.queue.range(..=(now, u64::MAX)).count();
                state.stats.tick_budget_hits += 1;
                self.out.push(CoreEvent::ScriptBudgetHit {
                    tick,
                    deferred: u32::try_from(deferred).unwrap_or(u32::MAX),
                });
                break;
            }
            let Some(job) = state.queue.remove(&key) else {
                break;
            };
            ran = true;
            state.chain_enter(key, now);
            self.run_job(key.0, job);
            if let Some(state) = self.script.as_mut() {
                state.chain_leave();
            }
        }
        if let Some(state) = self.script.as_mut() {
            state.chain_end();
            state.stats.max_tick_instructions = state
                .stats
                .max_tick_instructions
                .max(state.tick_instructions);
        }
    }

    fn drop_job(&mut self, script: &str, reason: DropReason) {
        let tick = self.tick();
        if let Some(s) = self.script.as_mut() {
            let key = match reason {
                DropReason::CallerGone => "caller_gone",
                DropReason::ProgramMissing => "program_missing",
                DropReason::InvalidAssignee => "invalid_assignee",
                DropReason::NestingLimit => "nesting_limit",
                DropReason::TickBudget => "tick_budget",
                _ => "other",
            };
            bump(&mut s.stats.continuations_dropped, key);
        }
        self.out.push(CoreEvent::ContinuationDropped {
            tick,
            script: script.to_owned(),
            reason,
        });
    }

    /// Runs a continuation with `caller` as `OBJECT_SELF`, or drops it.
    pub(crate) fn run_continuation(
        &mut self,
        caller: ScriptObject,
        source: ScriptSource,
        cont: &cotoroid_ncs::vm::Continuation,
        entering: Option<ScriptObject>,
    ) {
        if !self.object_exists(caller) {
            self.drop_job(&cont.script.name, DropReason::CallerGone);
            return;
        }
        let program = self.script.as_ref().and_then(|s| {
            s.engine
                .program_with_digest(&cont.script.name, &cont.script.digest)
                .cloned()
        });
        match program {
            Some(p) => {
                let _ = self.run_program(
                    &p,
                    Some(cont),
                    caller,
                    source,
                    EventData {
                        entering,
                        ..EventData::default()
                    },
                );
            }
            None => self.drop_job(&cont.script.name, DropReason::ProgramMissing),
        }
    }

    fn run_job(&mut self, due: u64, job: Job) {
        match job {
            Job::Hook { owner, hook, data } => self.fire_hook(owner, hook, data),
            Job::Heartbeat { owner } => {
                if !self.object_exists(owner) {
                    return;
                }
                // A conversation does not hold the beat: world time runs on
                // (ADR-0012 amendment 23).
                let period = self.heartbeat_period(owner, due);
                self.queue_job(due.saturating_add(period), Job::Heartbeat { owner });
                // An inactive encounter skips its heartbeat.
                if self
                    .script
                    .as_deref()
                    .and_then(|s| s.obj(owner))
                    .is_some_and(|o| o.encounter_inactive)
                {
                    return;
                }
                self.fire_hook(owner, ScriptHook::Heartbeat, EventData::default());
            }
            Job::Continuation {
                caller,
                source,
                continuation,
                entering,
            } => self.run_continuation(caller, source, &continuation, entering),
            Job::Destroy {
                entity,
                fade,
                hold_ticks,
            } => {
                if fade && self.player() != Some(entity) && self.entities.contains_key(&entity) {
                    self.fade_out(entity, hold_ticks);
                }
                self.destroy_entity(entity);
            }
            Job::DestroyItem { item } => {
                self.destroy_item(item);
            }
            Job::LockBlast {
                actor,
                target,
                trap_type,
            } => self.blast_lock(actor, target, trap_type),
            Job::BlastedDoorOpens { actor, door } => self.open_blasted_door(actor, door),
            Job::GrenadeImpact {
                actor,
                action,
                cast,
            } => self.grenade_lands(actor, action, &cast),
            Job::RangedDischarge {
                actor,
                action,
                round,
                slot,
            } => self.ranged_discharge(actor, action, round, slot),
            Job::RangedDamage {
                actor,
                action,
                target,
                amount,
                damage_type,
                off_hand,
                shot_off_hand,
                mode_stun,
            } => self.ranged_damage_arrives(
                actor,
                action,
                target,
                amount,
                damage_type,
                off_hand,
                shot_off_hand,
                mode_stun,
            ),
            Job::DeflectedBolt { bolt } => self.deflected_bolt_flies(bolt),
            Job::ReturnedBolt {
                actor,
                action,
                amount,
                damage_type,
            } => self.returned_bolt_arrives(actor, action, amount, damage_type),
            Job::Fade { entity } => self.fade_corpse(entity),
        }
    }

    /// Removes an entity and its script data. The player cannot be
    /// destroyed. Pending continuations of the entity stay queued and are
    /// dropped (`CallerGone`) when they come due.
    pub fn destroy_entity(&mut self, entity: EntityId) {
        let tick = self.tick();
        let refuse = self.player() == Some(entity) || !self.entities.contains_key(&entity);
        let Some(state) = self.script.as_deref_mut() else {
            return;
        };
        if refuse {
            state.stats.destroy_refused += 1;
            return;
        }
        self.stop_steer(entity, cotoroid_protocol::SteerStopReason::Destroyed);
        // A member leaves the party first, so the table and the leader are
        // reported before the control state forgets it (ADR-0027).
        self.party_forget(entity);
        self.control.forget(entity);
        let Some(state) = self.script.as_deref_mut() else {
            return;
        };
        self.entities.remove(&entity);
        if let Some(obj) = state.objects.remove(&entity) {
            let key = obj.tag.to_ascii_lowercase();
            if let Some(list) = state.tags.get_mut(&key) {
                list.retain(|id| *id != entity);
                if list.is_empty() {
                    state.tags.remove(&key);
                }
            }
        }
        state.polygons.remove(&entity);
        state.occupants.remove(&entity);
        for inside in state.occupants.values_mut() {
            inside.remove(&entity);
        }
        state.stats.destroyed += 1;
        if let Some(c) = state.dialogue.active.as_mut()
            && let Some(st) = c.staging.as_mut()
        {
            st.remove_actor(entity);
        }
        self.drop_items_of(entity);
        self.combat.cancel_reactions_for(entity);
        self.out.push(CoreEvent::EntityDestroyed { tick, entity });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delays_round_half_even_to_ticks() {
        assert_eq!(delay_ticks(0.0), 0);
        assert_eq!(delay_ticks(-1.0), 0);
        assert_eq!(delay_ticks(f32::NAN), 0);
        assert_eq!(delay_ticks(f32::INFINITY), 0);
        assert_eq!(delay_ticks(1.0), 60);
        assert_eq!(delay_ticks(0.5), 30);
        assert_eq!(delay_ticks(0.1), 6);
        // 1/120 s is half a tick: ties to even (0); 3/120 s: 1.5 -> 2.
        assert_eq!(
            delay_ticks(1.0 / 120.0),
            1,
            "f32(1/120) is just above the tie"
        );
        assert_eq!(delay_ticks(0.025), 2);
        assert_eq!(delay_ticks(f32::MAX), 1 << 42);
    }

    #[test]
    fn script_degrees_and_facings() {
        // East (0 degrees) is a model looking along +X: three quarter turns.
        assert_eq!(script_degrees_to_facing(0.0), Some(Facing(49_152)));
        assert_eq!(script_degrees_to_facing(90.0), Some(Facing(0)));
        assert_eq!(script_degrees_to_facing(180.0), Some(Facing(16_384)));
        assert_eq!(script_degrees_to_facing(450.0), Some(Facing(0)));
        assert_eq!(script_degrees_to_facing(-270.0), Some(Facing(0)));
        assert_eq!(script_degrees_to_facing(f32::NAN), None);
        for d in [0.0_f32, 45.0, 90.0, 135.0, 180.0, 270.0, 359.0] {
            let f = script_degrees_to_facing(d).unwrap();
            let back = facing_to_script_degrees(f);
            assert!((back - d).abs() < 0.01, "{d} -> {f:?} -> {back}");
        }
        assert_eq!(facing_to_script_degrees(Facing(49_152)), 0.0);
    }
}
