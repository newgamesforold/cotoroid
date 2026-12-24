// SPDX-License-Identifier: GPL-3.0-or-later

//! `ActionForceMoveToObject`, `ActionForceMoveToLocation`,
//! `ActionMoveAwayFromObject` (ADR-0012 amendment 5, `specs/scheduler.md`
//! section 17), `ActionRandomWalk` (amendment 11, section 19, implemented
//! in `random_walk.rs`) and `ActionForceFollowObject` (amendment 46,
//! `follow_object.rs`), bound by name and signature with the core's other world
//! routines (registered from `routines.rs`).
//!
//! # Forced moves
//!
//! A forced move is a `MoveTo` with a time limit (`Action::MoveTo` with
//! `force_ticks_left`). The subject plans a path through the ADR-0015
//! follower and walks it; arriving within `fRange` of the goal ends the
//! action. KotOR.js documents the fourth parameter of its move action as
//! "the amount of time to search for path before jumping to the object", with
//! 30 seconds the default: the core takes that as the rule. When the time
//! runs out, the subject is **placed at the goal** (as `ActionJumpToObject`
//! does) and the action ends. Until then:
//!
//! * a plan that fails (the goal is off the walkmesh, or no path joins the
//!   two) leaves the action waiting, and plans again every 60 ticks;
//! * a path that ends short of the range (blockers held it, ADR-0015
//!   amendment 4) is planned again every 60 ticks too; a path that ends at
//!   its goal counts as arrived;
//! * a goal object that is gone ends the action.
//!
//! A timeout of zero, a negative one or a non-finite one is the default 30
//! seconds. The forced move is not committed: a player's steer or a
//! `ClearAllActions` cancels it like any move.
//!
//! # Moving away
//!
//! `ActionMoveAwayFromObject(oFleeFrom, bRun, fMoveAwayRange)` walks to the
//! point `fMoveAwayRange` from `oFleeFrom` on the ground line from it through
//! the subject (KotOR.js; the nwscript comment). The point is computed when
//! the action reaches the front of the queue, from the positions then. The
//! action ends at once when the subject is already at least that far away,
//! when `oFleeFrom` is not an entity, or when no point of the line from a
//! quarter of the range to the full range lies on the walkmesh and further
//! from `oFleeFrom` than the subject; otherwise the point farthest along the
//! line (full range, then 3/4, 1/2, 1/4) that is on the walkmesh is taken,
//! and the action becomes an ordinary move to it. A subject exactly on
//! `oFleeFrom` moves along its own facing.
//!
//! # Walking
//!
//! `bRun` is read as `ActionMoveToObject` reads it: false walks the path at
//! the creature's walk rate (`creaturespeed.2da` `walkrate`) and reports the
//! `Walk` gait, true runs it.
//!
//! Nothing here names a module, tag or resref of the game.

use cotoroid_ncs::NssType;
use cotoroid_ncs::vm::{ActionCall, ActionHandler, EngineType, HostError, HostValue, ObjectId};
use cotoroid_protocol::{Position, ScriptObject};

use super::follow_object::FollowObject;
use super::objects;
use super::random_walk::RandomWalk;
use super::scheduler::delay_ticks;
use super::state::{Action, MoveGoal, QueuedAction};
use crate::angle::{UNIT_VECTOR_SCALE, unit_vector};
use crate::geometry::quantise_mm;
use crate::world::{World, from_mm3, to_mm3};

type R = Result<HostValue, HostError>;

use NssType::{Float as F, Int as I, Location as L, Object as O, Void};

/// `(name, return type, parameter types, handler)` of the routines of this
/// file (K1 `nwscript.nss` signatures).
pub(super) const TABLE: &[(&str, NssType, &[NssType], ActionHandler<World>)] = &[
    (
        "ActionForceMoveToObject",
        Void,
        &[O, I, F, F],
        action_force_move_to_object,
    ),
    (
        "ActionForceMoveToLocation",
        Void,
        &[L, I, F],
        action_force_move_to_location,
    ),
    (
        "ActionMoveAwayFromObject",
        Void,
        &[O, I, F],
        action_move_away_from_object,
    ),
    ("ActionRandomWalk", Void, &[], action_random_walk),
    (
        "ActionForceFollowObject",
        Void,
        &[O, F],
        action_force_follow_object,
    ),
];

/// The default time limit of a forced move: 30 s.
pub const DEFAULT_FORCE_TIMEOUT_TICKS: u64 = 30 * 60;

fn arg_float(c: &ActionCall<'_>, i: usize) -> f32 {
    match c.args.get(i) {
        Some(HostValue::Float(v)) => *v,
        _ => 0.0,
    }
}

/// `bRun`, the second argument of every move routine of this file.
fn arg_run(c: &ActionCall<'_>) -> bool {
    !matches!(c.args.get(1), Some(HostValue::Int(0)) | None)
}

fn arg_object(c: &ActionCall<'_>, i: usize) -> ObjectId {
    match c.args.get(i) {
        Some(HostValue::Object(o)) => *o,
        _ => ObjectId::INVALID,
    }
}

/// The ticks of a forced move's time limit.
#[must_use]
pub fn force_ticks(seconds: f32) -> u64 {
    if !seconds.is_finite() || seconds <= 0.0 {
        DEFAULT_FORCE_TIMEOUT_TICKS
    } else {
        delay_ticks(seconds).max(1)
    }
}

pub(super) fn live(w: &World, id: ObjectId) -> Option<ScriptObject> {
    objects::decode(id).filter(|o| w.object_exists(*o))
}

/// Queues an action on the caller, unless it is not commandable (the rule of
/// every action routine, ADR-0012 decision 5) and the action has a gate
/// (amendment 28).
pub(super) fn queue(w: &mut World, c: &ActionCall<'_>, action: Action) {
    let Some(owner) = live(w, c.context.caller) else {
        return;
    };
    let kind = crate::debug_actions::watched_kind(&action);
    let Some(s) = w.script.as_deref_mut() else {
        return;
    };
    match s.obj(owner).map(|o| o.commandable) {
        None => return,
        Some(false) if !super::routines::admitted_uncommandable(&action) => {
            s.stats.refused_uncommandable += 1;
            w.debug_action_refused(owner, kind, "not_commandable");
            return;
        }
        Some(_) => {}
    }
    let id = w.next_action_id();
    if let Some(o) = w.script.as_deref_mut().and_then(|s| s.obj_mut(owner)) {
        o.actions.push_back(QueuedAction {
            id,
            action,
            started: false,
            user: false,
        });
    }
    w.debug_action_queued(owner, id, kind);
}

/// `ActionForceMoveToObject(oMoveTo, bRun, fRange, fTimeout)`.
fn action_force_move_to_object(w: &mut World, c: ActionCall<'_>) -> R {
    let Some(target) = live(w, arg_object(&c, 0)) else {
        return Ok(HostValue::Void);
    };
    let range_mm = i64::from(quantise_mm(arg_float(&c, 2)).max(0));
    w.objects.stats.forced_queued += 1;
    queue(
        w,
        &c,
        Action::MoveTo {
            goal: MoveGoal::Object(target),
            range_mm,
            started: false,
            force_ticks_left: Some(force_ticks(arg_float(&c, 3))),
            walk: !arg_run(&c),
        },
    );
    Ok(HostValue::Void)
}

/// `ActionForceMoveToLocation(lDestination, bRun, fTimeout)`.
fn action_force_move_to_location(w: &mut World, c: ActionCall<'_>) -> R {
    let Some(HostValue::Engine(EngineType::Location, h)) = c.args.first() else {
        return Ok(HostValue::Void);
    };
    let Some(l) = w
        .script
        .as_ref()
        .and_then(|s| s.locations.get(h.0))
        .copied()
    else {
        return Ok(HostValue::Void);
    };
    w.objects.stats.forced_queued += 1;
    queue(
        w,
        &c,
        Action::MoveTo {
            goal: MoveGoal::Point(l.position()),
            range_mm: 0,
            started: false,
            force_ticks_left: Some(force_ticks(arg_float(&c, 2))),
            walk: !arg_run(&c),
        },
    );
    Ok(HostValue::Void)
}

/// `ActionMoveAwayFromObject(oFleeFrom, bRun, fMoveAwayRange)`.
fn action_move_away_from_object(w: &mut World, c: ActionCall<'_>) -> R {
    let Some(from) = live(w, arg_object(&c, 0)) else {
        return Ok(HostValue::Void);
    };
    let range_mm = i64::from(quantise_mm(arg_float(&c, 2)).max(0));
    w.objects.stats.move_away_queued += 1;
    let walk = !arg_run(&c);
    queue(
        w,
        &c,
        Action::MoveAway {
            from,
            range_mm,
            walk,
        },
    );
    Ok(HostValue::Void)
}

/// `ActionForceFollowObject(oFollow, fFollowDistance)`: queues the follow (see
/// `follow_object.rs`). A distance that is negative or not finite is 0; an
/// object that is not in the world queues nothing.
fn action_force_follow_object(w: &mut World, c: ActionCall<'_>) -> R {
    let Some(ScriptObject::Entity(target)) = live(w, arg_object(&c, 0)) else {
        return Ok(HostValue::Void);
    };
    let range_mm = i64::from(quantise_mm(arg_float(&c, 1)).max(0));
    queue(
        w,
        &c,
        Action::FollowObject(FollowObject::new(target, range_mm)),
    );
    Ok(HostValue::Void)
}

/// `ActionRandomWalk()`: queues the stroll (see `random_walk.rs`), unless the
/// last action of the caller's queue already is one.
fn action_random_walk(w: &mut World, c: ActionCall<'_>) -> R {
    w.objects.stats.random_walk_queued += 1;
    let redundant = live(w, c.context.caller)
        .and_then(|owner| w.script.as_deref().and_then(|s| s.obj(owner)))
        .is_some_and(|o| {
            matches!(
                o.actions.back().map(|q| &q.action),
                Some(Action::RandomWalk(_))
            )
        });
    if redundant {
        w.objects.stats.random_walk_redundant += 1;
        return Ok(HostValue::Void);
    }
    // The position at the call is the walk's home.
    let home = live(w, c.context.caller).and_then(|o| match o {
        ScriptObject::Entity(id) => w.entities.get(&id).map(|e| e.position),
        _ => None,
    });
    queue(
        w,
        &c,
        Action::RandomWalk(RandomWalk {
            home,
            ..RandomWalk::default()
        }),
    );
    Ok(HostValue::Void)
}

impl World {
    /// The `MoveAway` action at the front of `owner`'s queue reached its
    /// turn: computes the point (see the module docs) and turns the action
    /// into a move to it. Returns whether it did; otherwise the action has
    /// been removed.
    pub(crate) fn start_move_away(
        &mut self,
        owner: ScriptObject,
        from: ScriptObject,
        range_mm: i64,
        walk: bool,
    ) -> bool {
        let goal = self.move_away_point(owner, from, range_mm);
        let Some(s) = self.script.as_deref_mut() else {
            return false;
        };
        let Some(front) = s.obj_mut(owner).and_then(|o| o.actions.front_mut()) else {
            return false;
        };
        match goal {
            Some(p) => {
                front.action = Action::MoveTo {
                    goal: MoveGoal::Point(p),
                    range_mm: 0,
                    started: false,
                    force_ticks_left: None,
                    walk,
                };
                true
            }
            None => {
                s.obj_mut(owner).map(|o| o.actions.pop_front());
                self.objects.stats.move_away_nothing += 1;
                false
            }
        }
    }

    /// The point `ActionMoveAwayFromObject` walks to, or `None` when there
    /// is nothing to do.
    fn move_away_point(
        &self,
        owner: ScriptObject,
        from: ScriptObject,
        range_mm: i64,
    ) -> Option<Position> {
        let (ScriptObject::Entity(me), ScriptObject::Entity(other)) = (owner, from) else {
            return None;
        };
        let mine = self.entities.get(&me)?;
        let there = self.entities.get(&other)?.position;
        let here = mine.position;
        let dx = i128::from(here.x_mm) - i128::from(there.x_mm);
        let dy = i128::from(here.y_mm) - i128::from(there.y_mm);
        let dist = (dx * dx + dy * dy).isqrt();
        let range = i128::from(range_mm);
        if dist >= range {
            return None;
        }
        // The line's direction: from `oFleeFrom` through the subject, or the
        // subject's facing when they coincide.
        let (ux, uy, scale) = if dist == 0 {
            let (x, y) = unit_vector(mine.facing);
            (i128::from(x), i128::from(y), i128::from(UNIT_VECTOR_SCALE))
        } else {
            (dx, dy, dist)
        };
        for quarters in [4_i128, 3, 2, 1] {
            let reach = range * quarters / 4;
            if reach <= dist {
                continue;
            }
            let x = i128::from(there.x_mm) + ux * reach / scale;
            let y = i128::from(there.y_mm) + uy * reach / scale;
            let (Ok(x), Ok(y)) = (i64::try_from(x), i64::try_from(y)) else {
                continue;
            };
            let probe = Position::new(x, y, here.z_mm);
            match self.walkmesh() {
                None => return Some(probe),
                Some(mesh) => {
                    if let Some(snapped) = mesh.snap(to_mm3(probe)) {
                        return Some(from_mm3(snapped));
                    }
                }
            }
        }
        None
    }
}
