// SPDX-License-Identifier: GPL-3.0-or-later

//! `ActionFollowOwner(fRange)` (`specs/party.md` section 18):
//! a queued action of an active puppet.
//!
//! While it is at the front of the queue it needs an active puppet, alive and
//! commandable, with an owner `GetPUPOwner` resolves; with none it completes
//! at once. Each tick it takes the planar distance (height ignored) between
//! the puppet and its owner:
//!
//! * within `fRange`: the action completes;
//! * beyond it: the action becomes a **run** to the owner (a
//!   [`Action::MoveTo`] with tolerance `fRange` and no forced-teleport
//!   timeout) with a new `FollowOwner` of the same range queued right behind
//!   it, so the follow goes on until the owner is within range;
//! * with no path to the owner: the puppet idles for `2.0 + (rand() % 100) /
//!   50.0` seconds (2.0 to 3.98 s) and tries again. It is never teleported.
//!
//! The draw is the puppet's stream of the world's seeded generator (the walk
//! stream, as `ActionRandomWalk`'s), so a replay draws the same pauses.
//!
//! Nothing makes a puppet follow without this action: a puppet whose scripts
//! never call it stands where it is (the old party-phase follow is gone).
//!
//! Nothing here names a module, tag or resref of the game.

use cotoroid_ncs::actions::ScriptRng as _;
use cotoroid_protocol::{ActionId, Position, ScriptObject};
use serde::{Deserialize, Serialize};

use super::state::{Action, MoveGoal, QueuedAction};
use crate::locomotion::Locomotion;
use crate::world::World;

/// The state of an `ActionFollowOwner` on a queue (saved with the queue).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FollowOwner {
    /// `fRange`, millimetres.
    pub range_mm: i64,
    /// Ticks left of the pause after a path failure. Left out while 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub pause_left: u32,
}

fn is_zero(v: &u32) -> bool {
    *v == 0
}

impl FollowOwner {
    /// A fresh action with range `range_mm`.
    #[must_use]
    pub const fn new(range_mm: i64) -> Self {
        Self {
            range_mm,
            pause_left: 0,
        }
    }
}

fn ground_distance_sq(a: Position, b: Position) -> i128 {
    let dx = i128::from(a.x_mm) - i128::from(b.x_mm);
    let dy = i128::from(a.y_mm) - i128::from(b.y_mm);
    dx * dx + dy * dy
}

impl World {
    /// The pause after a path failure in ticks: `2.0 + (rand() % 100) / 50.0`
    /// seconds, the draw from the puppet's walk stream.
    fn draw_follow_pause(&mut self, id: cotoroid_protocol::EntityId) -> u32 {
        let scope = self.walk_scope(id);
        let r = self.env.walk_rng(scope).below(100);
        // (2.0 + r / 50.0) s at 60 ticks a second.
        120 + r * 6 / 5
    }

    fn store_follow_owner(&mut self, owner: ScriptObject, front_id: ActionId, f: FollowOwner) {
        if let Some(q) = self
            .script
            .as_deref_mut()
            .and_then(|s| s.obj_mut(owner))
            .and_then(|o| o.actions.front_mut())
            && q.id == front_id
        {
            q.action = Action::FollowOwner(f);
        }
    }

    /// Steps the `FollowOwner` at the front of `owner`'s queue for one tick
    /// (module docs). Returns `true` when it became a move that this tick
    /// should step at once.
    pub(crate) fn step_follow_owner(
        &mut self,
        owner: ScriptObject,
        front_id: ActionId,
        mut f: FollowOwner,
    ) -> bool {
        let ScriptObject::Entity(id) = owner else {
            self.pop_action(owner);
            return false;
        };
        let commandable = self
            .script
            .as_deref()
            .and_then(|s| s.obj(owner))
            .is_some_and(|o| o.commandable);
        let owner_e = if self.is_puppet(id) && !self.is_dead(id) && commandable {
            self.puppet_owner(id)
        } else {
            None
        };
        let (Some(owner_e), Some(here)) = (owner_e, self.entities.get(&id).map(|e| e.position))
        else {
            self.pop_action(owner);
            return false;
        };
        let Some(there) = self.entities.get(&owner_e).map(|e| e.position) else {
            self.pop_action(owner);
            return false;
        };
        if f.pause_left > 0 {
            f.pause_left -= 1;
            self.store_follow_owner(owner, front_id, f);
            return false;
        }
        let range = i128::from(f.range_mm.max(0));
        if ground_distance_sq(here, there) <= range * range {
            self.pop_action(owner);
            return false;
        }
        if self.plan_move_party(id, there).is_err() {
            // Idle, then try again; never teleport.
            self.party.stats.puppet_follow_unreachable += 1;
            if self
                .entities
                .get(&id)
                .is_some_and(|e| e.locomotion.cause().is_some())
            {
                self.replace_locomotion(id, Locomotion::Idle, None);
            }
            f.pause_left = self.draw_follow_pause(id);
            self.store_follow_owner(owner, front_id, f);
            return false;
        }
        self.party.stats.puppet_follow_plans += 1;
        // A run to the owner, then this action again.
        let move_id = self.next_action_id();
        let again_id = self.next_action_id();
        self.pop_action(owner);
        let moving = Action::MoveTo {
            goal: MoveGoal::Object(ScriptObject::Entity(owner_e)),
            range_mm: f.range_mm.max(0),
            started: false,
            force_ticks_left: None,
            walk: false,
        };
        let again = Action::FollowOwner(FollowOwner::new(f.range_mm));
        let kinds = [
            crate::debug_actions::watched_kind(&moving),
            crate::debug_actions::watched_kind(&again),
        ];
        if let Some(o) = self.script.as_deref_mut().and_then(|s| s.obj_mut(owner)) {
            o.actions.push_front(QueuedAction {
                id: move_id,
                action: moving,
                started: false,
                user: false,
            });
            o.actions.insert(
                1,
                QueuedAction {
                    id: again_id,
                    action: again,
                    started: false,
                    user: false,
                },
            );
        }
        self.debug_action_queued(owner, move_id, kinds[0]);
        self.debug_action_queued(owner, again_id, kinds[1]);
        true
    }
}
