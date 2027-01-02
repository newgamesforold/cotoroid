// SPDX-License-Identifier: GPL-3.0-or-later

//! `ActionForceFollowObject(oFollow, fFollowDistance)` (ADR-0012 amendment
//! 46): the subject follows an object "until a `ClearAllActions()` is called",
//! as the routine's comment says. Both games declare it.
//!
//! The action stays at the front of the queue and moves its subject itself:
//!
//! * within the follow distance it stands. Bodies do not overlap, so between
//!   two creatures the distance is never less than their two radii and
//!   [`CONTACT_MARGIN_MM`];
//! * once it has come near, the object must get [`SLACK_MM`] farther off than
//!   that before it runs after it again; it plans again every
//!   [`REPLAN_TICKS`] while the object moves on;
//! * with no path, or when others hold it up until the path is given up, it
//!   waits [`RETRY_TICKS`] and tries again. It is never teleported.
//!
//! It ends by a clear of the queue, and when the object is gone or the
//! subject dies. What is queued behind it waits.
//!
//! [`FollowObject::wait`] is [`RESTING`] once it came near; otherwise it has
//! still to get there and sets off at any distance.
//!
//! PROVISIONAL: the numbers, and standing still while the subject is in a
//! conversation. The original is described as looking at how far the object
//! has moved, not at the gap between the two.
//!
//! Nothing here names a module, tag or resref of the game.

use cotoroid_protocol::{ActionId, EntityId, Position, ScriptObject, SteerStopReason};
use serde::{Deserialize, Serialize};

use super::state::Action;
use crate::locomotion::{Locomotion, MoveCause};
use crate::world::World;

/// The room left between two bodies that stand together, millimetres.
const CONTACT_MARGIN_MM: i64 = 100;
/// How much farther than the follow distance the object gets before the
/// subject that had come near sets off again, millimetres.
const SLACK_MM: i64 = 3_000;
/// How far the object may move from where the path leads before the path is
/// planned again, millimetres.
const GOAL_DRIFT_MM: i64 = 250;
/// Ticks between two looks at a path under way: a quarter of a second.
const REPLAN_TICKS: u32 = 15;
/// Ticks before a follow that found no way tries again: two seconds.
const RETRY_TICKS: u32 = 120;
/// The [`FollowObject::wait`] of a subject that came near and rests.
const RESTING: u32 = u32::MAX;

/// The state of an `ActionForceFollowObject` on a queue (saved with the
/// queue).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FollowObject {
    /// `oFollow`.
    pub target: EntityId,
    /// `fFollowDistance`, millimetres.
    pub range_mm: i64,
    /// Ticks before the next plan, or [`RESTING`]. Left out while 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub wait: u32,
}

fn is_zero(v: &u32) -> bool {
    *v == 0
}

impl FollowObject {
    /// A fresh action.
    #[must_use]
    pub const fn new(target: EntityId, range_mm: i64) -> Self {
        Self {
            target,
            range_mm,
            wait: 0,
        }
    }
}

/// Whether `a` and `b` are farther apart on the ground than `mm`.
fn apart(a: Position, b: Position, mm: i64) -> bool {
    let dx = i128::from(a.x_mm) - i128::from(b.x_mm);
    let dy = i128::from(a.y_mm) - i128::from(b.y_mm);
    let mm = i128::from(mm.max(0));
    dx * dx + dy * dy > mm * mm
}

impl World {
    /// Queues on `subject` what its own `ActionForceFollowObject` would
    /// (tests and tools only).
    #[doc(hidden)]
    pub fn test_follow_object(&mut self, subject: EntityId, target: EntityId, range_mm: i64) {
        super::routines::queue_action(
            self,
            Some(ScriptObject::Entity(subject)),
            Action::FollowObject(FollowObject::new(target, range_mm)),
        );
    }

    fn store_follow_object(&mut self, owner: ScriptObject, front_id: ActionId, f: FollowObject) {
        if let Some(q) = self
            .script
            .as_deref_mut()
            .and_then(|s| s.obj_mut(owner))
            .and_then(|o| o.actions.front_mut())
            && q.id == front_id
        {
            q.action = Action::FollowObject(f);
        }
    }

    /// Steps the `FollowObject` at the front of `owner`'s queue for one tick
    /// (module docs).
    pub(crate) fn step_follow_object(
        &mut self,
        owner: ScriptObject,
        front_id: ActionId,
        mut f: FollowObject,
    ) {
        let cause = MoveCause::Action(front_id);
        let ScriptObject::Entity(id) = owner else {
            self.pop_action(owner);
            return;
        };
        let Some(subject) = self.entities.get(&id) else {
            return;
        };
        let here = subject.position;
        let goal = subject.locomotion.goal();
        let under_way = subject.locomotion.cause() == Some(cause);
        let gave_up = subject.gave_up == Some(cause);
        let there = self
            .entities
            .get(&f.target)
            .map(|e| e.position)
            .filter(|_| f.target != id && !self.is_dead(id));
        let Some(there) = there else {
            if under_way {
                self.replace_locomotion(id, Locomotion::Idle, None);
            }
            self.pop_action(owner);
            return;
        };
        let bodies = self
            .body_radius_mm(id)
            .zip(self.body_radius_mm(f.target))
            .map_or(0, |(a, b)| a + b + CONTACT_MARGIN_MM);
        let near = f.range_mm.max(bodies);
        let came_near = !apart(here, there, near);
        if came_near || self.is_immobile(id) || self.is_in_conversation(id) {
            if under_way {
                self.replace_locomotion(id, Locomotion::Idle, None);
            }
            // Held on the way it goes on afterwards; near, it rests.
            if came_near && f.wait != RESTING {
                f.wait = RESTING;
                self.store_follow_object(owner, front_id, f);
            }
            return;
        }
        if gave_up && !under_way {
            // Held up for good on this path: a pause, then a fresh try.
            if let Some(e) = self.entities.get_mut(&id) {
                e.gave_up = None;
            }
            f.wait = RETRY_TICKS;
            self.store_follow_object(owner, front_id, f);
            return;
        }
        let rested = f.wait == RESTING;
        if f.wait > 0 && !rested {
            f.wait -= 1;
            self.store_follow_object(owner, front_id, f);
            return;
        }
        let set_off = if under_way {
            goal.is_none_or(|g| apart(g, there, GOAL_DRIFT_MM))
        } else {
            !rested || apart(here, there, near + SLACK_MM)
        };
        if !set_off {
            return;
        }
        f.wait = match self.plan_move_party(id, there) {
            Ok(planned) => {
                self.begin_move_at(id, planned, cause, SteerStopReason::ScriptedMove, false);
                REPLAN_TICKS
            }
            Err(_) => {
                if under_way {
                    self.replace_locomotion(id, Locomotion::Idle, None);
                }
                RETRY_TICKS
            }
        };
        self.store_follow_object(owner, front_id, f);
    }
}
