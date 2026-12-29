// SPDX-License-Identifier: GPL-3.0-or-later

//! The party tactician, phase 4 (ADR-0056 decision 11): safety and movement.
//!
//! Everything here runs only for a companion the tactician decides for
//! ([`smart_member`]: Smart, in the party, not the leader, alive, no action
//! the player ordered, free play, no conversation), and never in solo mode.
//! With Classic nothing here runs, and where the player steers or sends the
//! leader is never touched. One thing holds for everybody in the party, with
//! either setting: the walk to what the player ordered keeps out of found
//! mines too ([`ordered_walk`]).
//!
//! # Found mines ([`World::plan_move_party`])
//!
//! A path the core plans for such a member (following the leader, joining
//! a fight, the approach to an attack, a script's move) keeps out of the
//! areas of the traps and mines the party can see (found, or laid: the ones
//! the snapshot lists, so nothing undetected is avoided) that would go off
//! under that member (its own faction's mines do not), by
//! [`MINE_MARGIN_MM`]. When the walkmesh path comes into one, the detour
//! grid (`crate::detour::detour_round`) plans round it and round the
//! placeables. A zone the member stands in is left out (it walks out of
//! it); a zone within its margin of the start or goal keeps no margin. When
//! the goal is inside a zone, or no route keeps out, today's path stays and
//! the attempt is counted (`AiStats::tactics_mine_kept`).
//!
//! The walk to an action the player ordered does the same (ADR-0056 amendment
//! 4). The mine that the action is about is left out: one stops before it.
//!
//! # Persistent area effects
//!
//! The core models none: `EffectAreaOfEffect` is unmodelled (no K1CP script
//! constructs it; `effects::kind::UNMODELLED_TYPES`), and no object applies
//! effects to whoever stands in it. Nothing here steps out of one.
//!
//! # Ranged spacing: removed
//!
//! A first build stepped a ranged member back from a melee foe. It was
//! removed before merging (ADR-0056 decision 11.3): this engine has no
//! attacks of opportunity and no penalty for shooting in melee, so a step
//! back only cost a round.
//!
//! # Retreat ([`World::tactics_retreat`])
//!
//! A member below [`RETREAT_HP_PERCENT`] of its hit points with a hostile
//! within [`RETREAT_FOE_NEAR_MM`], in this order: (1) phase-3 triage runs
//! first and may heal anyone, the member included; (2) a heal already
//! queued at it, or one another companion the tactician decides for can
//! give it, means it fights on; (3) it uses a heal or pack of its own on
//! itself; (4) else it falls back. Not when it is the last member still
//! fighting, nor when the only other one is the leader and the leader is
//! in combat (it would abandon it). The point is behind the leader as seen
//! from the foes, or [`RETREAT_STEP_MM`] away from the foes' middle (up to a
//! quarter turn either side), the one farthest from the nearest foe and
//! farther than it stands now, on the walkmesh in a straight unclipped
//! step, outside the found mines' areas, on or beside explored ground (a
//! cell of `World::explored_ground` or a neighbour), and within
//! [`SAFETY_LEADER_RANGE_MM`] of the leader (or no farther from it than now). It walks there and holds for [`RETREAT_HOLD_TICKS`] at a
//! time (while it holds, it does not follow). A melee foe that comes within
//! [`RETREAT_PRESSED_MM`] moves it again, at most [`RETREAT_MAX_MOVES`]
//! times, [`RETREAT_COOLDOWN_TICKS`] apart; after that, or with nowhere to
//! go, it fights. It resumes once above [`RESUME_HP_PERCENT`], and the
//! retreat ends when no hostile is near.
//!
//! Integers only, no die, no clock, no hash container; candidates in fixed
//! orders, ties to the first.

use cotoroid_protocol::{
    ActionId, EntityId, Facing, PartyTactics, PlayContext, Position, RejectReason, ScriptObject,
};
use serde::{Deserialize, Serialize};

use super::support::{foes_seen, heal_option, heal_pending, needs_heal_below, vitality};
use super::tactics::{smart_member, with_store};
use crate::angle::{UNIT_VECTOR_SCALE, facing_from_direction, unit_vector};
use crate::blocking::{Blockers, BlockingIndex};
use crate::combat::ROUND_TICKS;
use crate::detour::{AvoidZone, body_discs, crosses_zones, detour_round, straight};
use crate::interact::Errand;
use crate::locomotion::MoveCause;
use crate::script::{Action, MoveGoal, QueuedAction};
use crate::world::{EXPLORED_CELL_MM, PlannedMove, World};

/// Room kept from a found mine's or trap's area (mm, provisional): about a
/// body, so a member does not brush its edge.
pub const MINE_MARGIN_MM: i64 = 500;
/// A safety move ends within this ground distance of the leader, unless it
/// ends no farther from the leader than the member stands now (mm,
/// provisional).
pub const SAFETY_LEADER_RANGE_MM: i64 = 8_000;
/// A member below this share of its maximum hit points (whole per cent) may
/// fall back (provisional).
pub const RETREAT_HP_PERCENT: i64 = 20;
/// ... and fights again once at or above this share (provisional).
pub const RESUME_HP_PERCENT: i64 = 40;
/// It falls back only with a hostile it sees within this distance (mm,
/// provisional); with none, a retreat ends.
pub const RETREAT_FOE_NEAR_MM: i64 = 10_000;
/// How far a retreat walks away from the foes (mm, provisional).
pub const RETREAT_STEP_MM: i64 = 6_000;
/// How far behind the leader (seen from the foes) a retreat may end (mm,
/// provisional).
pub const RETREAT_BEHIND_LEADER_MM: i64 = 2_500;
/// A melee foe this near a retreating member moves it again (mm,
/// provisional).
pub const RETREAT_PRESSED_MM: i64 = 2_500;
/// A retreating member moves again at most once in this many ticks.
pub const RETREAT_COOLDOWN_TICKS: u64 = 2 * ROUND_TICKS;
/// The most moves of one retreat.
pub const RETREAT_MAX_MOVES: u32 = 3;
/// A retreating member holds for this many ticks at a time.
pub const RETREAT_HOLD_TICKS: u64 = ROUND_TICKS;
/// A safety move stops within this distance of its point (mm).
pub const ARRIVE_MM: i64 = 300;
/// The turns tried either side of the ideal direction, in sixteenths of a
/// turn, in order.
const SPREAD: [i32; 9] = [0, 1, -1, 2, -2, 3, -3, 4, -4];
/// A sixteenth of a turn, in facing units.
const SIXTEENTH: i32 = Facing::QUARTER_TURN as i32 / 4;

/// What the tactician keeps of a member between rounds (saved; empty under
/// Classic).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MemberSafety {
    /// The retreat it is in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retreat: Option<Retreat>,
}

/// A retreat in progress.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Retreat {
    /// Where it falls back to.
    pub point: Position,
    /// The tick of its last move.
    pub moved: u64,
    /// The moves made.
    pub moves: u32,
}

fn ground_dist_sq(a: Position, b: Position) -> i128 {
    let dx = i128::from(a.x_mm) - i128::from(b.x_mm);
    let dy = i128::from(a.y_mm) - i128::from(b.y_mm);
    dx * dx + dy * dy
}

fn within(a: Position, b: Position, mm: i64) -> bool {
    ground_dist_sq(a, b) <= i128::from(mm) * i128::from(mm)
}

/// The point `mm` from `from` along `facing`.
#[must_use]
pub fn along(from: Position, facing: Facing, mm: i64) -> Position {
    let (ux, uy) = unit_vector(facing);
    let scale = |u: i64| {
        i64::try_from(i128::from(u) * i128::from(mm) / i128::from(UNIT_VECTOR_SCALE)).unwrap_or(0)
    };
    Position::new(from.x_mm + scale(ux), from.y_mm + scale(uy), from.z_mm)
}

/// The points `mm` from `from` in the [`SPREAD`] directions about `facing`.
#[must_use]
pub fn fan(from: Position, facing: Facing, mm: i64) -> Vec<Position> {
    SPREAD
        .iter()
        .map(|s| {
            let turn = i32::from(facing.0).wrapping_add(s * SIXTEENTH);
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let f = Facing(turn.rem_euclid(1 << 16) as u16);
            along(from, f, mm)
        })
        .collect()
}

/// The facing that looks from `from` towards `to` (`None` when they meet).
fn facing_to(from: Position, to: Position) -> Option<Facing> {
    facing_from_direction(to.x_mm - from.x_mm, to.y_mm - from.y_mm)
}

/// Whether the phase-4 behaviours apply to `member` now.
#[must_use]
pub fn moves_for(world: &World, member: EntityId) -> bool {
    smart_member(world, member) && !world.control.solo()
}

/// Whether action `id` of `actor` is one the player ordered, whose walk keeps
/// out of found mines whoever leads and with either party tactics (ADR-0056
/// amendment 4): in the party, in free play, and not in a conversation.
#[must_use]
pub(crate) fn ordered_walk(world: &World, actor: EntityId, id: ActionId) -> bool {
    world.control.in_party(actor)
        && world.control.context() == PlayContext::World
        && !world.in_conversation(ScriptObject::Entity(actor))
        && world
            .script
            .as_deref()
            .and_then(|s| s.objects.get(&actor))
            .is_some_and(|o| o.actions.iter().any(|q| q.id == id && q.user))
}

/// Whether a walk of `walker` keeps out of the found mines: the tactician
/// plans it, or it leads to what the player ordered.
fn keeps_out(world: &World, walker: EntityId, errand: Option<Errand>) -> bool {
    errand.is_some_and(|e| e.is_ordered) || moves_for(world, walker)
}

/// The areas of the traps and mines the party can see that would go off
/// under `member` (see the module docs), ascending trap id. The one that the
/// walk is about (`except`) is left out.
#[must_use]
pub fn mine_zones(world: &World, member: EntityId, except: Option<EntityId>) -> Vec<AvoidZone> {
    let Some(state) = world.script.as_deref() else {
        return Vec::new();
    };
    world
        .traps
        .traps
        .iter()
        .filter(|(id, t)| t.armed && (t.flagged || t.laid) && world.entities.contains_key(id))
        .filter(|(id, _)| Some(**id) != except && world.trap_would_fire_on(**id, member))
        .filter_map(|(id, _)| {
            let poly = state.polygons.get(id)?;
            AvoidZone::new(
                poly.iter()
                    .map(|p| [i64::from(p.x), i64::from(p.y)])
                    .collect(),
                MINE_MARGIN_MM,
            )
        })
        .collect()
}

/// The zones a route from `start` to `goal` keeps out of: none it starts in,
/// no margin for one its start or goal is within the margin of. `None` when
/// the goal is inside one (no route keeps out).
#[must_use]
pub fn zones_for_route(
    zones: Vec<AvoidZone>,
    start: Position,
    goal: Position,
) -> Option<Vec<AvoidZone>> {
    let (s, g) = ([start.x_mm, start.y_mm], [goal.x_mm, goal.y_mm]);
    let mut out = Vec::with_capacity(zones.len());
    for mut z in zones {
        if z.contains(g) {
            return None;
        }
        if z.contains(s) {
            continue;
        }
        if z.near_segment(s, s, z.margin) || z.near_segment(g, g, z.margin) {
            z.margin = 0;
        }
        out.push(z);
    }
    Some(out)
}

/// Whether `id` is alive and below `percent` of its hit points.
fn below(world: &World, id: EntityId, percent: i64) -> bool {
    vitality(world, id).is_some_and(|(hp, max)| hp * 100 < max * percent)
}

/// Whether `member` is in a retreat.
#[must_use]
pub fn retreating(world: &World, member: EntityId) -> bool {
    world
        .ai
        .safety
        .get(&member)
        .is_some_and(|s| s.retreat.is_some())
}

/// The hostiles `member` sees within `mm`, with their positions (ascending
/// id).
fn foes_within(world: &World, member: EntityId, mm: i64) -> Vec<(EntityId, Position)> {
    let Some(here) = world.entities.get(&member).map(|e| e.position) else {
        return Vec::new();
    };
    foes_seen(world, member)
        .into_iter()
        .filter_map(|f| world.entities.get(&f).map(|e| (f, e.position)))
        .filter(|(_, p)| within(here, *p, mm))
        .collect()
}

/// Whether `member` may leave the fight against `foes`: another living
/// member that is not retreating fights on, and that one is not the leader
/// alone in a fight (in combat, or one of `foes` within
/// [`RETREAT_FOE_NEAR_MM`] of it).
fn may_leave(world: &World, member: EntityId, foes: &[(EntityId, Position)]) -> bool {
    let others: Vec<EntityId> = world
        .control
        .party()
        .iter()
        .copied()
        .filter(|m| *m != member && !world.is_dead(*m) && !retreating(world, *m))
        .collect();
    match others.as_slice() {
        [] => false,
        [only] if Some(*only) == world.control.leader() => {
            let near = world.entities.get(only).is_some_and(|e| {
                foes.iter()
                    .any(|(_, p)| within(e.position, *p, RETREAT_FOE_NEAR_MM))
            });
            !world.in_combat(*only) && !near
        }
        _ => true,
    }
}

/// The found mines a way of `member` round somebody keeps out of, as
/// [`zones_for_route`] gives them. Empty for a walk that goes over them.
pub(crate) fn mines_on_the_way(
    world: &World,
    member: EntityId,
    start: Position,
    corners: &[Position],
    errand: Option<Errand>,
) -> Vec<AvoidZone> {
    if world.traps.traps.is_empty() || !keeps_out(world, member, errand) {
        return Vec::new();
    }
    let zones = mine_zones(world, member, errand.and_then(|e| e.target));
    corners
        .last()
        .and_then(|&goal| zones_for_route(zones, start, goal))
        .unwrap_or_default()
}

impl World {
    /// (ADR-0056 phase 4) What the tactician keeps of each companion between
    /// rounds (tests and tooling).
    #[must_use]
    pub fn tactics_safety(&self) -> &std::collections::BTreeMap<EntityId, MemberSafety> {
        &self.ai.safety
    }

    /// The tactician's safety record of `member` (made when missing).
    fn safety_mut(&mut self, member: EntityId) -> &mut MemberSafety {
        self.ai.safety.entry(member).or_default()
    }

    /// Ends `member`'s retreat, if any.
    fn end_retreat(&mut self, member: EntityId) {
        if let Some(s) = self.ai.safety.get_mut(&member) {
            s.retreat = None;
            self.ai.safety.remove(&member);
        }
    }

    /// Whether the follow default leaves `member` where it is: it holds in a
    /// retreat (ADR-0056 phase 4).
    pub(crate) fn safety_holds(&self, member: EntityId) -> bool {
        !self.ai.safety.is_empty() && retreating(self, member) && moves_for(self, member)
    }

    /// The errand of the walk `walker` is on, as far as found mines matter:
    /// `None` unless it leads to what the player ordered.
    pub(crate) fn errand_of(&self, walker: EntityId) -> Option<Errand> {
        let Some(MoveCause::Action(id)) = self.entities.get(&walker)?.locomotion.cause() else {
            return None;
        };
        if !ordered_walk(self, walker, id) {
            return None;
        }
        let queue = &self.script.as_deref()?.objects.get(&walker)?.actions;
        let target = queue.iter().find_map(|q| match &q.action {
            Action::Skill(a) if q.id == id => Some(a.target),
            _ => None,
        });
        Some(Errand {
            target,
            reach: None,
            is_ordered: true,
        })
    }

    /// Drops what the tactician kept of members that left or died;
    /// everything when the setting is not Smart.
    pub(crate) fn prune_safety(&mut self) {
        if self.ai.safety.is_empty() {
            return;
        }
        if self.settings.party_tactics != PartyTactics::Smart {
            self.ai.safety.clear();
            return;
        }
        let keep: Vec<(EntityId, MemberSafety)> = self
            .ai
            .safety
            .iter()
            .filter(|(m, s)| {
                self.control.in_party(**m) && !self.is_dead(**m) && s.retreat.is_some()
            })
            .map(|(m, s)| (*m, *s))
            .collect();
        self.ai.safety = keep.into_iter().collect();
    }

    /// (ADR-0056 phase 4) [`World::plan_move`] for a path the core plans for
    /// a party member: for a member the tactician decides for, and on the way
    /// to what the player ordered, it keeps out of the found mines' areas when
    /// it can (see the module docs). For anyone else, the same as `plan_move`.
    pub(crate) fn plan_move_party(
        &mut self,
        entity: EntityId,
        target: Position,
    ) -> Result<PlannedMove, RejectReason> {
        self.plan_move_party_for(entity, target, None)
    }

    /// [`World::plan_move_party`] with the `errand` of
    /// [`World::plan_move_for`].
    pub(crate) fn plan_move_party_for(
        &mut self,
        entity: EntityId,
        target: Position,
        errand: Option<Errand>,
    ) -> Result<PlannedMove, RejectReason> {
        let planned = self.plan_move_for(entity, target, errand)?;
        if !planned.on_mesh || self.traps.traps.is_empty() || !keeps_out(self, entity, errand) {
            return Ok(planned);
        }
        // What the tactician did is counted, not the player's orders.
        let counted = u64::from(moves_for(self, entity));
        let zones = mine_zones(self, entity, errand.and_then(|e| e.target));
        let Some(start) = self.entities.get(&entity).map(|e| e.position) else {
            return Ok(planned);
        };
        if zones.is_empty() || !crosses_zones(&zones, start, &planned.corners) {
            return Ok(planned);
        }
        let way = match zones_for_route(zones, start, planned.goal) {
            Some(zones) if !crosses_zones(&zones, start, &planned.corners) => return Ok(planned),
            Some(zones) => self.route_round(entity, start, &planned.corners, &zones),
            None => None,
        };
        match way {
            Some(corners) => {
                self.ai.stats.tactics_mine_detours += counted;
                let goal = corners.last().copied().unwrap_or(planned.goal);
                Ok(PlannedMove {
                    corners,
                    goal,
                    on_mesh: true,
                })
            }
            None => {
                self.ai.stats.tactics_mine_kept += counted;
                Ok(planned)
            }
        }
    }

    /// A route for `entity` from `start` to the end of `corners` that keeps
    /// out of `zones` and clear of the placeables, and round the creatures
    /// when there is such a way (ADR-0015 amendment 32).
    fn route_round(
        &self,
        entity: EntityId,
        start: Position,
        corners: &[Position],
        zones: &[AvoidZone],
    ) -> Option<Vec<Position>> {
        let module = self.module.as_deref()?;
        let empty = BlockingIndex::new();
        let index = self.blocking.index.as_deref().unwrap_or(&empty);
        let (active, bodies) = self.blocking_context(index);
        let gate =
            Blockers::new(index, &active, &bodies, entity).with_room(self.walking_room_of(entity));
        let mut all = body_discs(&gate, start, *corners.last()?, 1);
        all.extend_from_slice(zones);
        detour_round(&module.walkmesh, &gate, &all, start, corners)
            .or_else(|| detour_round(&module.walkmesh, &gate, zones, start, corners))
    }

    /// Where `member` at `here` can step to at `p` (see the module docs): on
    /// the walkmesh in a straight unclipped step, out of the found mines'
    /// areas, on explored ground, near enough to the leader. The point with
    /// its height.
    fn safe_ground(
        &self,
        member: EntityId,
        here: Position,
        p: Position,
        zones: &[AvoidZone],
    ) -> Option<Position> {
        let end = match self.walkmesh() {
            Some(mesh) => straight(mesh, here, (p.x_mm, p.y_mm))?,
            None => p,
        };
        let s = [here.x_mm, here.y_mm];
        let e = [end.x_mm, end.y_mm];
        if zones.iter().any(|z| {
            let margin = if z.near_segment(s, s, z.margin) {
                0
            } else {
                z.margin
            };
            !z.contains(s) && z.near_segment(s, e, margin)
        }) {
            return None;
        }
        let cell = |mm: i64| i32::try_from(mm.div_euclid(EXPLORED_CELL_MM)).unwrap_or(i32::MAX);
        let (cx, cy) = (cell(end.x_mm), cell(end.y_mm));
        let seen = (-1..=1).any(|dx| {
            (-1..=1).any(|dy| {
                self.explored
                    .contains(&(cx.saturating_add(dx), cy.saturating_add(dy)))
            })
        });
        if !seen {
            return None;
        }
        let leader = self
            .control
            .leader()
            .filter(|l| *l != member)
            .and_then(|l| self.entities.get(&l))
            .map(|e| e.position);
        if let Some(l) = leader
            && !within(end, l, SAFETY_LEADER_RANGE_MM)
            && ground_dist_sq(end, l) > ground_dist_sq(here, l)
        {
            return None;
        }
        Some(end)
    }

    /// Queues a move of `member` to `point` (a script move, not the
    /// player's).
    fn queue_safety_move(&mut self, member: EntityId, point: Position) {
        let id = self.next_action_id();
        if let Some(o) = self
            .script
            .as_deref_mut()
            .and_then(|s| s.objects.get_mut(&member))
        {
            o.actions.push_back(QueuedAction {
                id,
                action: Action::MoveTo {
                    goal: MoveGoal::Point(point),
                    range_mm: ARRIVE_MM,
                    started: false,
                    force_ticks_left: None,
                    walk: false,
                },
                started: false,
                user: false,
            });
        }
    }

    /// Queues a hold of [`RETREAT_HOLD_TICKS`] on `member`.
    fn queue_hold(&mut self, member: EntityId) {
        let id = self.next_action_id();
        if let Some(o) = self
            .script
            .as_deref_mut()
            .and_then(|s| s.objects.get_mut(&member))
        {
            o.actions.push_back(QueuedAction {
                id,
                action: Action::Wait {
                    ticks_left: RETREAT_HOLD_TICKS,
                },
                started: false,
                user: false,
            });
        }
    }

    /// The point a retreat of `member` from `foes` goes to (see the module
    /// docs).
    fn retreat_point(
        &self,
        member: EntityId,
        here: Position,
        foes: &[(EntityId, Position)],
    ) -> Option<Position> {
        let n = i64::try_from(foes.len()).ok().filter(|n| *n > 0)?;
        let mid = Position::new(
            foes.iter().map(|f| f.1.x_mm).sum::<i64>() / n,
            foes.iter().map(|f| f.1.y_mm).sum::<i64>() / n,
            here.z_mm,
        );
        let nearest = |p: Position| {
            foes.iter()
                .map(|f| ground_dist_sq(p, f.1))
                .min()
                .unwrap_or(0)
        };
        let mut candidates = Vec::new();
        if let Some(l) = self
            .control
            .leader()
            .and_then(|l| self.entities.get(&l))
            .map(|e| e.position)
            && let Some(f) = facing_to(mid, l)
        {
            candidates.push(along(l, f, RETREAT_BEHIND_LEADER_MM));
        }
        if let Some(away) = facing_to(mid, here) {
            candidates.extend(fan(here, away, RETREAT_STEP_MM));
        }
        let zones = mine_zones(self, member, None);
        let now = nearest(here);
        let mut best: Option<(i128, Position)> = None;
        for p in candidates {
            let Some(end) = self.safe_ground(member, here, p, &zones) else {
                continue;
            };
            let d = nearest(end);
            if d > now && best.is_none_or(|b| d > b.0) {
                best = Some((d, end));
            }
        }
        best.map(|b| b.1)
    }

    /// (ADR-0056 phase 4) The retreat of `member` (see the module docs), run
    /// where the tactician decides its attack, after triage: `true` when it
    /// took the member's turn (a heal of its own, a move, a hold), `false`
    /// when the member fights on.
    pub(crate) fn tactics_retreat(
        &mut self,
        owner: Option<ScriptObject>,
        member: EntityId,
    ) -> bool {
        if !moves_for(self, member) {
            return false;
        }
        // (Decision 13) The stance's retreat threshold; Aggressive never
        // falls back (a retreat it was in ends).
        let Some(retreat_percent) = super::stance::knobs(self, member).retreat_percent else {
            self.end_retreat(member);
            return false;
        };
        let state = self.ai.safety.get(&member).and_then(|s| s.retreat);
        if state.is_some() && !below(self, member, RESUME_HP_PERCENT) {
            self.end_retreat(member);
            self.ai.stats.tactics_resumes += 1;
            return false;
        }
        let foes = foes_within(self, member, RETREAT_FOE_NEAR_MM);
        if foes.is_empty() || !may_leave(self, member, &foes) {
            self.end_retreat(member);
            return false;
        }
        if state.is_none() {
            if !below(self, member, retreat_percent) || heal_pending(self, member) {
                return false;
            }
            if self.heal_coming(member) {
                return false;
            }
            let own = with_store(self, |w, src| {
                heal_option(w, member, member, None, false, src)
            });
            if let Some(heal) = own
                && crate::script::ai_routines::cast_talent(
                    self,
                    owner,
                    heal.talent.spell,
                    heal.talent.item,
                    heal.talent.special,
                    crate::powers::CastTarget::Object(member),
                    "spell:cast",
                )
            {
                self.ai.stats.tactics_self_heals += 1;
                return true;
            }
        }
        let Some(here) = self.entities.get(&member).map(|e| e.position) else {
            return false;
        };
        let now = self.now();
        let pressed = foes.iter().any(|(f, p)| {
            let weapon = self.weapon_profile(*f);
            // A large foe reaches farther than that.
            !weapon.ranged
                && within(
                    here,
                    *p,
                    RETREAT_PRESSED_MM.max(self.attack_range_mm(*f, member, &weapon)),
                )
        });
        let point = match state {
            Some(r) if !pressed => r.point,
            Some(r)
                if now < r.moved.saturating_add(RETREAT_COOLDOWN_TICKS)
                    || r.moves >= RETREAT_MAX_MOVES =>
            {
                // Cornered: it fights this round.
                return false;
            }
            _ => {
                let Some(p) = self.retreat_point(member, here, &foes) else {
                    self.ai.stats.tactics_retreats_blocked += 1;
                    return false;
                };
                let moves = state.map_or(0, |r| r.moves) + 1;
                self.safety_mut(member).retreat = Some(Retreat {
                    point: p,
                    moved: now,
                    moves,
                });
                self.ai.stats.tactics_retreats += 1;
                p
            }
        };
        if !within(here, point, ARRIVE_MM) {
            self.queue_safety_move(member, point);
        }
        self.queue_hold(member);
        true
    }

    /// Whether another companion the tactician decides for can heal
    /// `member` now (a Force heal it can pay for, or a pack).
    fn heal_coming(&mut self, member: EntityId) -> bool {
        let healers: Vec<EntityId> = self
            .control
            .party()
            .iter()
            .copied()
            .filter(|m| *m != member && smart_member(self, *m) && self.commandable(*m))
            // (Decision 13) Only a healer whose stance would heal it.
            .filter(|m| needs_heal_below(self, member, super::stance::knobs(self, *m).heal_percent))
            .collect();
        if healers.is_empty() {
            return false;
        }
        with_store(self, |w, src| {
            healers
                .iter()
                .any(|h| heal_option(w, *h, member, None, false, src).is_some())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pos(x: i64, y: i64) -> Position {
        Position::new(x, y, 0)
    }

    fn square(x0: i64, y0: i64, x1: i64, y1: i64, margin: i64) -> AvoidZone {
        AvoidZone::new(vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]], margin).unwrap()
    }

    #[test]
    fn a_zone_contains_its_inside_and_outline_only_adr0056() {
        let z = square(0, 0, 1_000, 1_000, 0);
        assert!(z.contains([500, 500]));
        assert!(z.contains([0, 500]), "the outline is in");
        assert!(z.contains([1_000, 1_000]));
        assert!(!z.contains([1_001, 500]));
        assert!(!z.contains([-1, -1]));
        // A concave L: the notch is out.
        let l = AvoidZone::new(
            vec![
                [0, 0],
                [2_000, 0],
                [2_000, 1_000],
                [1_000, 1_000],
                [1_000, 2_000],
                [0, 2_000],
            ],
            0,
        )
        .unwrap();
        assert!(l.contains([500, 1_500]));
        assert!(!l.contains([1_500, 1_500]));
        assert!(AvoidZone::new(vec![[0, 0], [1, 1]], 0).is_none());
    }

    #[test]
    fn a_segment_near_a_zone_is_blocked_by_its_margin_adr0056() {
        let z = square(0, 0, 1_000, 1_000, 500);
        // Through it.
        assert!(z.blocks(pos(-2_000, 500), pos(3_000, 500)));
        // Passing 400 mm above: inside the margin.
        assert!(z.blocks(pos(-2_000, 1_400), pos(3_000, 1_400)));
        // Passing 600 mm above: clear.
        assert!(!z.blocks(pos(-2_000, 1_600), pos(3_000, 1_600)));
        // A point.
        assert!(z.blocks(pos(1_200, 1_200), pos(1_200, 1_200)));
        assert!(!z.blocks(pos(1_400, 1_400), pos(1_400, 1_400)));
    }

    #[test]
    fn a_route_drops_the_zone_it_starts_in_and_gives_up_on_one_at_the_goal_adr0056() {
        let zones = vec![
            square(0, 0, 1_000, 1_000, 500),
            square(5_000, 0, 6_000, 1_000, 500),
        ];
        let kept = zones_for_route(zones.clone(), pos(500, 500), pos(3_000, 3_000)).unwrap();
        assert_eq!(kept.len(), 1, "the zone it stands in is left out");
        assert_eq!(kept[0].margin, 500);
        assert!(zones_for_route(zones.clone(), pos(3_000, 3_000), pos(5_500, 500)).is_none());
        // A goal beside a zone keeps no margin from it.
        let near = zones_for_route(zones, pos(3_000, 3_000), pos(6_200, 500)).unwrap();
        assert_eq!(
            near.iter().map(|z| z.margin).collect::<Vec<_>>(),
            vec![500, 0]
        );
    }

    #[test]
    fn the_fan_goes_straight_first_then_either_side_adr0056() {
        // Facing 0 looks along +Y.
        let pts = fan(pos(0, 0), Facing(0), 1_000);
        assert_eq!(pts.len(), SPREAD.len());
        assert_eq!(pts[0], pos(0, 1_000));
        // A quarter turn either side is last: -X and +X.
        let ends = [pts[7], pts[8]];
        assert!(
            ends.contains(&pos(-1_000, 0)) && ends.contains(&pos(1_000, 0)),
            "{ends:?}"
        );
        for p in &pts {
            let d = ground_dist_sq(*p, pos(0, 0)).isqrt();
            assert!((995..=1_001).contains(&d), "{p:?}");
            assert!(p.y_mm >= 0, "never towards the foe: {p:?}");
        }
    }

    #[test]
    fn the_retreat_thresholds_leave_room_for_hysteresis_adr0056() {
        const {
            assert!(RETREAT_HP_PERCENT < RESUME_HP_PERCENT);
            assert!(RETREAT_COOLDOWN_TICKS >= ROUND_TICKS);
            assert!(RETREAT_MAX_MOVES > 0);
        };
    }
}
