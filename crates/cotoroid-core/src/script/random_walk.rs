// SPDX-License-Identifier: GPL-3.0-or-later

//! `ActionRandomWalk` (ADR-0012 amendment 11, `specs/scheduler.md` section
//! 19).
//!
//! # What the action does
//!
//! (medium confidence for the bounds and the queue effect, low for the gait)
//! replaces the earlier "one leg, then the next
//! action" reading:
//!
//! * **Home.** The creature's position when `ActionRandomWalk` is issued is
//!   its home ([`RandomWalk::home`]); every leg is drawn around it, not around
//!   where the creature stands, and the walk repeats indefinitely.
//! * **A leg.** When the action is at the front and no leg is under way, it
//!   draws whole-metre offsets in `-7..=+7` on each horizontal axis from home
//!   (two draws from the walk stream) and validates the point against the
//!   walkmesh (the point is snapped on it and a path to it must exist). An
//!   invalid point shrinks both offsets by a factor of 0.75 (integer
//!   millimetres) and tries again, up to [`ATTEMPTS`] (20) attempts. The path is
//!   **walked** (walk gait, not run) as the path of this action
//!   (`MoveCause::Action`), exactly like a `MoveTo`.
//! * **Every other action is discarded.** Each time the walk runs it removes
//!   every other action queued for the creature, so an action queued after it
//!   never runs (counted per kind in `random_walk_behind`).
//! * **The pause.** When a leg ends (arrived, or the follower gave up in front
//!   of a blocker, ADR-0015 amendment 4) the creature stands for 3 s
//!   ([`PAUSE_TICKS`]), then draws the next leg: the wait that stands between
//!   the leg and the walk in every original save. A leg that found no
//!   candidate also waits that long before it tries again.
//! * **Ending.** The action never completes by itself: it strolls until the
//!   queue is cleared (`ClearAllActions`, a steer) or the creature dies. While
//!   a conversation (not a bark) names the creature as its owner, listener or
//!   speaker, the walk holds: no leg is drawn and one under way stops.
//! * **Redundant calls.** `ActionRandomWalk` while the last action of the
//!   queue already is a random walk adds nothing (counted).
//!
//! # Randomness
//!
//! Every draw comes from [`ScriptEnv::walk_rng`](super::env::ScriptEnv):
//! stream [`WALK_STREAM`](super::env::WALK_STREAM) of the world's generator,
//! a stream of its own (the movement, script, combat and variant streams
//! never move when a creature strolls). Creatures are stepped in handle order
//! in the action phase, so the draws are a function of the seed and of the
//! commands. The stream is made from the world's key the first time a walk
//! draws; it is saved as its position (`ADR-0031` amendment 11).
//!
//! Nothing here names a module, tag or resref of the game.

use cotoroid_ncs::actions::ScriptRng as _;
use cotoroid_protocol::{ActionId, DialogueKind, EntityId, Position, ScriptObject};
use serde::{Deserialize, Serialize};

use super::state::Action;
use crate::locomotion::{Locomotion, MoveCause};
use crate::world::{PlannedMove, World, from_mm3, to_mm3};

/// Attempts at one leg (each shrinks the offsets by 0.75) before the leg is
/// given up until the pause is over.
pub const ATTEMPTS: u32 = 20;
/// Tries of `GetRandomDestination`.
const DESTINATION_ATTEMPTS: u32 = 20;
/// The offset bound on each horizontal axis from home (mm): 7 m either way.
pub const HALF_RANGE_MM: i64 = 7_000;
/// The rest between legs: 3 s, what every saved walk of the original has.
pub const PAUSE_TICKS: u32 = 180;

/// The state of an `ActionRandomWalk` on a queue (saved with the queue).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RandomWalk {
    /// Where the creature stood when the walk was issued; every leg is
    /// drawn around it. `None` in a save from before: the position
    /// at the first step is taken then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home: Option<Position>,
    /// The point of the leg under way (`None` between legs).
    pub target: Option<Position>,
    /// Ticks left standing before the next leg is drawn.
    pub pause_left: u32,
    /// Legs started so far.
    pub legs: u32,
}

impl World {
    /// Whether a conversation that is not a bark names `id`.
    pub(super) fn is_in_conversation(&self, id: EntityId) -> bool {
        self.script
            .as_deref()
            .and_then(|s| s.dialogue.active.as_ref())
            .is_some_and(|c| {
                c.kind != DialogueKind::Bark
                    && (c.owner == ScriptObject::Entity(id)
                        || c.listener == Some(id)
                        || c.speaker == Some(id)
                        || c.node_listener == Some(id))
            })
    }

    /// Draws a leg of `id` around `home` (see the module docs) and returns
    /// the first point of the shrinking series that is on the walkmesh and
    /// has a path.
    fn pick_walk_leg(&mut self, id: EntityId, home: Position) -> Option<(Position, PlannedMove)> {
        let scope = self.walk_scope(id);
        let span = u32::try_from(2 * HALF_RANGE_MM / 1_000 + 1).unwrap_or(15);
        let mut dx =
            (i64::from(self.env.walk_rng(scope).below(span)) - HALF_RANGE_MM / 1_000) * 1_000;
        let mut dy =
            (i64::from(self.env.walk_rng(scope).below(span)) - HALF_RANGE_MM / 1_000) * 1_000;
        for _ in 0..ATTEMPTS {
            let probe = Position::new(home.x_mm + dx, home.y_mm + dy, home.z_mm);
            dx = dx * 3 / 4;
            dy = dy * 3 / 4;
            let goal = match self.walkmesh() {
                None => probe,
                Some(mesh) => match mesh.snap(to_mm3(probe)) {
                    Some(snapped) => from_mm3(snapped),
                    None => continue,
                },
            };
            let Ok(planned) = self.plan_move(id, goal) else {
                continue;
            };
            return Some((goal, planned));
        }
        None
    }

    /// `GetRandomDestination(oCreature, rangeLimit)`: the
    /// place `id` stands moved by a whole number of metres on each axis, from
    /// minus `range_m` to one less than `range_m` (the walk stream of `id`),
    /// on the walkable ground. A point that is not walkable is tried again up
    /// to [`DESTINATION_ATTEMPTS`] times with the offset shorter and turned;
    /// by how much is provisional (three quarters, a right angle). `None`
    /// when no point is walkable.
    pub fn random_destination(&mut self, id: EntityId, range_m: i32) -> Option<Position> {
        let here = self.entities.get(&id)?.position;
        let range = range_m.clamp(1, 1_000);
        let scope = self.walk_scope(id);
        let span = u32::try_from(2 * range).unwrap_or(2);
        let mut draw =
            || (i64::from(self.env.walk_rng(scope).below(span)) - i64::from(range)) * 1_000;
        let (mut dx, mut dy) = (draw(), draw());
        for _ in 0..DESTINATION_ATTEMPTS {
            let probe = Position::new(here.x_mm + dx, here.y_mm + dy, here.z_mm);
            let Some(mesh) = self.walkmesh() else {
                return Some(probe);
            };
            if let Some(snapped) = mesh.snap(to_mm3(probe)) {
                return Some(from_mm3(snapped));
            }
            (dx, dy) = (-dy * 3 / 4, dx * 3 / 4);
        }
        None
    }

    fn store_random_walk(&mut self, owner: ScriptObject, front_id: ActionId, rw: RandomWalk) {
        if let Some(q) = self
            .script
            .as_deref_mut()
            .and_then(|s| s.obj_mut(owner))
            .and_then(|o| o.actions.front_mut())
            && q.id == front_id
        {
            q.action = Action::RandomWalk(rw);
        }
    }

    /// Steps the `RandomWalk` at the front of `owner`'s queue (action id
    /// `front_id`) for one tick. See the module docs.
    pub(crate) fn step_random_walk(
        &mut self,
        owner: ScriptObject,
        front_id: ActionId,
        mut rw: RandomWalk,
    ) {
        let ScriptObject::Entity(id) = owner else {
            self.pop_action(owner);
            return;
        };
        let Some(entity) = self.entities.get(&id) else {
            self.pop_action(owner);
            return;
        };
        let walking = entity.locomotion.cause() == Some(MoveCause::Action(front_id));
        let here = entity.position;
        if self.is_dead(id) {
            if walking {
                self.replace_locomotion(id, Locomotion::Idle, None);
            }
            self.pop_action(owner);
            self.objects.stats.random_walk_yielded += 1;
            return;
        }
        if self.is_in_conversation(id) {
            if walking {
                self.replace_locomotion(id, Locomotion::Idle, None);
            }
            if rw.target.take().is_some() {
                self.store_random_walk(owner, front_id, rw);
            }
            self.objects.stats.random_walk_held += 1;
            return;
        }
        // Every other action queued for the creature is
        // discarded each time the walk runs.
        self.discard_actions_behind(owner);
        let home = *rw.home.get_or_insert(here);
        if rw.target.is_some() {
            if walking {
                return;
            }
            // The leg is over: arrived, or stopped short.
            let arrived = self
                .entities
                .get(&id)
                .is_some_and(|e| e.arrived == Some(MoveCause::Action(front_id)));
            self.objects.stats.random_walk_legs_ended += 1;
            self.objects.stats.random_walk_legs_arrived += u64::from(arrived);
            rw.target = None;
            rw.pause_left = PAUSE_TICKS;
            self.store_random_walk(owner, front_id, rw);
            return;
        }
        // Standing between legs, or about to start the first.
        if rw.pause_left > 0 {
            rw.pause_left -= 1;
            self.store_random_walk(owner, front_id, rw);
            return;
        }
        match self.pick_walk_leg(id, home) {
            Some((goal, planned)) => {
                // A walk, not a run.
                self.begin_move_at(
                    id,
                    planned,
                    MoveCause::Action(front_id),
                    cotoroid_protocol::SteerStopReason::ScriptedMove,
                    true,
                );
                self.objects.stats.random_walk_legs_started += 1;
                rw.target = Some(goal);
                rw.legs = rw.legs.saturating_add(1);
            }
            None => {
                self.objects.stats.random_walk_legs_unplannable += 1;
                rw.pause_left = PAUSE_TICKS;
            }
        }
        self.store_random_walk(owner, front_id, rw);
    }

    /// Removes every action behind the front one of `owner`'s queue and
    /// counts their kinds (`random_walk_behind`).
    fn discard_actions_behind(&mut self, owner: ScriptObject) {
        let Some(queue) = self
            .script
            .as_deref_mut()
            .and_then(|s| s.obj_mut(owner))
            .map(|o| &mut o.actions)
        else {
            return;
        };
        if queue.len() < 2 {
            return;
        }
        let kinds: Vec<&'static str> = queue.iter().skip(1).map(|q| q.action.kind_name()).collect();
        queue.truncate(1);
        for kind in kinds {
            *self
                .objects
                .stats
                .random_walk_behind
                .entry(kind.to_owned())
                .or_insert(0) += 1;
        }
    }
}
