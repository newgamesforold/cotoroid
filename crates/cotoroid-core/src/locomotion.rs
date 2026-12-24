// SPDX-License-Identifier: GPL-3.0-or-later

//! One movement owner per entity (ADR-0015 decision 1) and the steering
//! intent (ADR-0015 decisions 3 to 5; `specs/movement.md`).
//!
//! Each entity has one [`Locomotion`]. Only the movement phase of the tick
//! advances it; commands, actions and scripts only replace it. A planned
//! path names its [`MoveCause`], so a `MoveTo` action knows whether the path
//! it planned is still the one being walked.

use cotoroid_protocol::{ActionId, CommandId, Facing, Gait, Position};

use crate::angle::{UNIT_VECTOR_SCALE, unit_vector};
use crate::blocking::{Blockers, Hit};
use crate::walkmesh::{AreaWalkmesh, StepResult};
use crate::world::MAX_ABS_COORD_MM;

/// **Fallback** walk speed: 30 mm per tick = 1.8 m/s, 40% of the fallback run
/// constant ([`crate::PLAYER_SPEED_MM_PER_TICK`], 75 mm per tick). A
/// creature takes its own speeds from `creaturespeed.2da`
/// through `appearance.2da` `moverate` (ADR-0015 amendment 6, `crate::gait`:
/// Normal is 28 and 90 mm per tick); the constants stand in when that content
/// is missing (synthetic worlds) and stay provisional there.
pub const PLAYER_WALK_MM_PER_TICK: i64 = 30;

/// **Provisional** steering turn rate: 1,638 facing units per tick, which is
/// 3 pi rad/s (1.5 turns per second) at 60 Hz, rounded down from 1,638.4
/// (ADR-0015 decision 3). Turning has an animation and a delay and is not
/// instantaneous (observed in the original game, medium-high confidence); the value is KotOR.js `TURN_SPEED_FAST`
/// (`src/engine/TurnSpeeds.ts`, used for keyboard and stick movement). No
/// content column holds a creature turn rate, and the original's rate is not
/// yet confirmed, so it is provisional. Positions never depend on it:
/// the step follows the heading from the first tick and only the facing
/// lags (the turn rate is not yet confirmed; test `steer_position_does_not_depend_on_turn_rate`).
/// 20 ticks turn 32,760 units, 8 short of a half turn; the 21st completes it.
pub const STEER_TURN_UNITS_PER_TICK: u32 = 1_638;

/// What started a planned path.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
pub enum MoveCause {
    /// A `MoveIntent` with this command id.
    Player(CommandId),
    /// A queued `MoveTo` action with this id.
    Action(ActionId),
    /// The synthetic world's wandering entity picked a target.
    Wander,
    /// A party member follows the leader (the core's follow default,
    /// ADR-0027). It never reports `TargetReached`.
    Follow,
}

/// How an entity moves (ADR-0015 decision 1).
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum Locomotion {
    /// Not moving.
    #[default]
    Idle,
    /// Walking a planned path.
    Path {
        /// Remaining corners; the last is `goal`.
        corners: Vec<Position>,
        /// The (height-snapped) goal.
        goal: Position,
        /// What planned it.
        cause: MoveCause,
        /// Walked at the walk rate: a scripted move whose `bRun` was false.
        /// Every other path runs. Left out while false, so a running path
        /// saves as it did before scripted walking.
        #[serde(default, skip_serializing_if = "is_false")]
        walk: bool,
    },
    /// Steered along a world heading (direct movement).
    Steer {
        /// The heading, as a facing.
        heading: Facing,
        /// `Walk` or `Run` (never `Stop`).
        gait: Gait,
    },
}

impl Locomotion {
    /// The goal of a path.
    #[must_use]
    pub fn goal(&self) -> Option<Position> {
        match self {
            Self::Path { goal, .. } => Some(*goal),
            _ => None,
        }
    }

    /// The gait the snapshot reports: `Walk` on a walked path (a scripted
    /// move with `bRun` false), `Run` on any other path, the steer's gait,
    /// `None` when idle.
    #[must_use]
    pub fn gait(&self) -> Option<Gait> {
        match self {
            Self::Idle => None,
            Self::Path { walk: true, .. } => Some(Gait::Walk),
            Self::Path { .. } => Some(Gait::Run),
            Self::Steer { gait, .. } => Some(*gait),
        }
    }

    /// Whether this is a steer.
    #[must_use]
    pub fn is_steer(&self) -> bool {
        matches!(self, Self::Steer { .. })
    }

    /// The cause of a path.
    #[must_use]
    pub fn cause(&self) -> Option<MoveCause> {
        match self {
            Self::Path { cause, .. } => Some(*cause),
            _ => None,
        }
    }
}

#[allow(clippy::trivially_copy_pass_by_ref)]
const fn is_false(v: &bool) -> bool {
    !*v
}

/// The facing after one tick of turning from `facing` toward `heading`
/// along the shorter arc by at most `rate` units, never overshooting. An
/// exact half turn goes clockwise (the signed difference is `-32,768`).
#[must_use]
pub fn turn_toward(facing: Facing, heading: Facing, rate: u32) -> Facing {
    let diff = i32::from(heading.0.wrapping_sub(facing.0) as i16);
    let rate = i32::try_from(rate.min(65_536)).unwrap_or(65_536);
    if diff.abs() <= rate {
        return heading;
    }
    let turn = if diff > 0 { rate } else { -rate };
    // `turn` is within +/-65,536; wrap into one turn.
    Facing((i32::from(facing.0) + turn).rem_euclid(65_536) as u16)
}

/// The ground step of one tick along `heading` at `speed` millimetres:
/// [`unit_vector`] times the speed divided by `2^30`, truncated toward zero
/// (so opposite headings give exactly opposite steps, and a step is never
/// longer than `speed`).
#[must_use]
pub fn heading_step(heading: Facing, speed: i64) -> (i64, i64) {
    let (ux, uy) = unit_vector(heading);
    let speed = i128::from(speed.max(0));
    let scale = i128::from(UNIT_VECTOR_SCALE);
    let c = |u: i64| i64::try_from(i128::from(u) * speed / scale).unwrap_or(0);
    (c(ux), c(uy))
}

/// Resolves one steering step from `from`. With a walkmesh the step follows
/// the slide rule of [`AreaWalkmesh::resolve_step`] (`None` when `from` is
/// off the walkable mesh: the actor holds still); without one it is a
/// straight line, clamped to the world bounds.
#[must_use]
pub fn steer_step(
    walkmesh: Option<&AreaWalkmesh>,
    from: Position,
    (dx, dy): (i64, i64),
) -> Option<(Position, u8)> {
    match walkmesh {
        Some(mesh) => {
            let p = crate::world::to_mm3(from);
            mesh.resolve_step(p, dx, dy)
                .map(|StepResult { end, blocks, .. }| (crate::world::from_mm3(end), blocks))
        }
        None => {
            let c = |v: i64, d: i64| {
                v.saturating_add(d)
                    .clamp(-MAX_ABS_COORD_MM, MAX_ABS_COORD_MM)
            };
            Some((
                Position::new(c(from.x_mm, dx), c(from.y_mm, dy), from.z_mm),
                0,
            ))
        }
    }
}

/// Whether `kept` is still at least half the way of the step `from -> to`.
#[must_use]
pub fn half_the_way(from: Position, to: Position, kept: Position) -> bool {
    let (dx, dy) = (
        i128::from(to.x_mm - from.x_mm),
        i128::from(to.y_mm - from.y_mm),
    );
    let (kx, ky) = (
        i128::from(kept.x_mm - from.x_mm),
        i128::from(kept.y_mm - from.y_mm),
    );
    2 * (dx * kx + dy * ky) >= dx * dx + dy * dy
}

/// The end of a steered step from `from` to `to`, kept the body's personal
/// space `room` from the edges of the floor (ADR-0015 amendment 24): pushed
/// back out, so a step into a wall slides along it. Where the body does not
/// fit, it holds still, unless the step takes it farther from the edges.
#[must_use]
pub fn steer_clear(
    mesh: &AreaWalkmesh,
    gate: Option<&Blockers<'_>>,
    from: Position,
    to: Position,
    room: i64,
    speed: i64,
) -> Position {
    use crate::world::{from_mm3, to_mm3};
    let (a, b) = (to_mm3(from), to_mm3(to));
    match mesh.keep_clear(a, b, room, speed) {
        Some(kept) if kept == b => to,
        Some(kept) => {
            let kept = from_mm3(kept);
            if gate.is_none_or(|g| g.hit(to, kept).is_none()) {
                kept
            } else if mesh.wall_gap(b, room) >= mesh.wall_gap(a, room) {
                // Between a wall and a crate, where it does not fit: it
                // walks on as long as it comes no nearer to the wall.
                to
            } else {
                from
            }
        }
        None if mesh.wall_gap(b, room) > mesh.wall_gap(a, room) => to,
        None => from,
    }
}

/// Ground distance rounded up, in millimetres.
fn ceil_distance_xy(a: Position, b: Position) -> i128 {
    let dx = i128::from(b.x_mm) - i128::from(a.x_mm);
    let dy = i128::from(b.y_mm) - i128::from(a.y_mm);
    let sq = dx * dx + dy * dy;
    let floor = sq.isqrt();
    if floor * floor < sq { floor + 1 } else { floor }
}

/// Walks from `from` along the remaining path corners for one tick (`speed`
/// is the budget, carried over corners). Returns the new position and
/// consumes reached corners. `specs/movement.md` section 5a is the rule.
///
/// A corner is reached when its ground distance rounded up is within the
/// budget, and the entity then stands exactly on it (a funnel corner is a
/// vertex of a walkable face; the goal is on a walkable face). The partial
/// step toward the next corner ends on a lattice point of the walkmesh near
/// the exact point of the segment ([`lattice_step_on_mesh`]): a path may run
/// exactly along a boundary edge (a corner on a vertex, the next corner on
/// the same edge), and the point truncated toward the start, which the walk
/// used to be used, can then land a fraction of a millimetre on the far
/// side of the edge, off the mesh.
///
/// If no such point exists, the straight line to the corner has strayed out
/// of the mesh (rounding moved the entity a millimetre or two off the line
/// the planner drew, which may pass a wall corner by less than that). The
/// leg to the next corner is then planned again from where the entity
/// stands, once per tick, and the corners after it are kept (they may be a
/// detour round a crate); if that fails too, the truncated step is
/// resolved by the steering rule ([`AreaWalkmesh::resolve_step`]), which
/// always ends on a walkable face. A start the walkmesh does not locate (an
/// entity placed off the mesh) keeps the unresolved truncated step with the
/// height of the mesh under it, if any.
pub fn walk_path(
    from: Position,
    corners: &mut Vec<Position>,
    speed: i64,
    walkmesh: &AreaWalkmesh,
) -> Position {
    walk_path_gated(from, corners, speed, walkmesh, None).pos
}

/// One tick of path walking ([`walk_path_gated`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PathWalk {
    /// Where the entity ends the tick.
    pub pos: Position,
    /// The blocker that stopped a leg of the walk this tick, if any
    /// (ADR-0015 amendment 4).
    pub blocked: Option<Hit>,
    /// Whether the entity slid along that blocker.
    pub slid: bool,
    /// The handedness of the slide ([`Blockers::slide_vector`]): the one the
    /// follower came with, or the one it took this tick.
    pub handed: i8,
}

/// [`walk_path`] with the blockers of doors, placeables and creatures
/// (ADR-0015 amendment 4). Every leg of the walk, from one position to the
/// next corner or to the end of the partial step, is tested against `gate`.
/// A blocked leg ends the tick: the entity slides along the blocker with
/// the step it wanted ([`Blockers::slide`]) or, if it cannot, stays where
/// the legs before it left it. Without a gate this is [`walk_path`] exactly.
pub fn walk_path_gated(
    from: Position,
    corners: &mut Vec<Position>,
    speed: i64,
    walkmesh: &AreaWalkmesh,
    gate: Option<&Blockers<'_>>,
) -> PathWalk {
    use crate::world::{from_mm3, to_mm3};

    let mut pos = from;
    let mut budget = i128::from(speed.max(0));
    let mut resolved = false;
    let mut replanned = false;
    let mut blocked: Option<Hit> = None;
    let mut slid = false;
    let mut handed = gate.map_or(0, Blockers::handed);
    // The blocker of the leg `a -> b`, with the gate that found it.
    let stop = |a: Position, b: Position, next: Position| {
        gate.and_then(|g| g.hit_toward(a, b, Some(next)).map(|h| (g, h)))
    };
    while budget > 0 {
        let Some(&next) = corners.first() else {
            break;
        };
        let d = ceil_distance_xy(pos, next);
        if d <= budget {
            if let Some((g, h)) = stop(pos, next, next) {
                if past_occupied_corner(g, walkmesh, &h, pos, corners) {
                    corners.remove(0);
                    continue;
                }
                blocked = Some(h);
                let want = (next.x_mm - pos.x_mm, next.y_mm - pos.y_mm);
                if let Some((to, taken)) = g.slide(walkmesh, pos, &h, want, true) {
                    pos = to;
                    handed = taken;
                    slid = true;
                    resolved = true;
                }
                break;
            }
            pos = next;
            budget -= d;
            corners.remove(0);
            // Corners already carry a snapped height.
            resolved = true;
            continue;
        }
        let dx = i128::from(next.x_mm) - i128::from(pos.x_mm);
        let dy = i128::from(next.y_mm) - i128::from(pos.y_mm);
        let mut step = (
            i64::try_from(dx * budget / d).unwrap_or(0),
            i64::try_from(dy * budget / d).unwrap_or(0),
        );
        if step == (0, 0) {
            // Truncation stalled a slow mover: advance 1 mm on the dominant axis.
            if dx.abs() >= dy.abs() {
                step.0 = if dx > 0 { 1 } else { -1 };
            } else {
                step.1 = if dy > 0 { 1 } else { -1 };
            }
        }
        if let Some(to) = lattice_step_on_mesh(walkmesh, pos, (dx, dy), step, budget, d) {
            if let Some((g, h)) = stop(pos, to, next) {
                if past_occupied_corner(g, walkmesh, &h, pos, corners) {
                    corners.remove(0);
                    continue;
                }
                blocked = Some(h);
                if let Some((to, taken)) = g.slide(walkmesh, pos, &h, step, true) {
                    pos = to;
                    handed = taken;
                    slid = true;
                    resolved = true;
                }
                break;
            }
            pos = to;
            resolved = true;
            break;
        }
        if !replanned
            && let Ok(path) = walkmesh.find_path(to_mm3(pos), to_mm3(next))
            && !path.corners.is_empty()
        {
            replanned = true;
            // Only the leg to the next corner is planned again: the corners
            // after it may be a detour round a crate (ADR-0015 amendment 14)
            // that a walkmesh path to the goal would cut through.
            let rest = corners.split_off(1);
            *corners = path.corners.into_iter().map(from_mm3).collect();
            corners.extend(rest);
            continue;
        }
        if let Some((to, _)) = steer_step(Some(walkmesh), pos, step) {
            if let Some((_, h)) = stop(pos, to, next) {
                blocked = Some(h);
            } else {
                pos = to;
                resolved = true;
            }
        } else {
            pos = Position::new(pos.x_mm + step.0, pos.y_mm + step.1, pos.z_mm);
            resolved = false;
        }
        break;
    }
    if !resolved {
        // The start was off the mesh: the height comes from the walkmesh
        // under the entity, if there is one.
        if let Some(snapped) = walkmesh.snap(to_mm3(pos)) {
            pos.z_mm = i64::from(snapped[2]);
        }
    }
    PathWalk {
        pos,
        blocked,
        slid,
        handed,
    }
}

/// Whether the walker at `pos`, stopped by the creature `hit`, can leave out
/// its next corner: the creature stands on it, another corner follows, and a
/// straight way leads there over the floor past the placeables (ADR-0015
/// amendment 26). Otherwise it would circle the creature until it gave up.
fn past_occupied_corner(
    gate: &Blockers<'_>,
    mesh: &AreaWalkmesh,
    hit: &Hit,
    pos: Position,
    corners: &[Position],
) -> bool {
    let &[next, after, ..] = corners else {
        return false;
    };
    gate.stands_on(hit, next)
        && gate.open_way(pos, after)
        && crate::detour::straight(mesh, pos, (after.x_mm, after.y_mm)).is_some()
}

/// The point of one path step toward a corner, on the walkmesh.
///
/// The exact end of the step is `pos + (dx, dy) * budget / d`, a rational
/// point on the segment to the corner. Its (at most four) surrounding lattice
/// points are tried in this order: `preferred` (the point truncated toward
/// `pos`, the walk of sessions 10 to 17, so a step that was already on the
/// mesh does not change); then those no farther from `pos` than `budget`
/// first, then the others (rounding away from `pos` can make a step up to
/// two millimetres longer); within each group the nearest to the exact point
/// first (squared distance by cross-multiplication in `i128`), then by `x`,
/// then by `y`. The first that is not `pos` and lies on a walkable face wins,
/// with the height of that face. `None` when no such point exists (the
/// caller then resolves a truncated step with the steering rule).
///
/// A funnel path can run exactly along a boundary edge. The exact point is
/// then on the edge, and the lattice points around it fall on both sides;
/// the nearest one that is on the mesh is within a millimetre of the planned
/// line, so the follower neither leaves the mesh nor drifts off its path.
fn lattice_step_on_mesh(
    walkmesh: &AreaWalkmesh,
    pos: Position,
    (dx, dy): (i128, i128),
    preferred: (i64, i64),
    budget: i128,
    d: i128,
) -> Option<Position> {
    let (nx, ny) = (dx * budget, dy * budget);
    let (fx, fy) = (nx.div_euclid(d), ny.div_euclid(d));
    let xs: &[i128] = if nx.rem_euclid(d) == 0 {
        &[fx]
    } else {
        &[fx, fx + 1]
    };
    let ys: &[i128] = if ny.rem_euclid(d) == 0 {
        &[fy]
    } else {
        &[fy, fy + 1]
    };
    let preferred = (i128::from(preferred.0), i128::from(preferred.1));
    let mut candidates: Vec<(bool, bool, i128, i128, i128)> = xs
        .iter()
        .flat_map(|&x| ys.iter().map(move |&y| (x, y)))
        .filter(|&(x, y)| (x, y) != (0, 0))
        .map(|(x, y)| {
            let (ex, ey) = (x * d - nx, y * d - ny);
            (
                (x, y) != preferred,
                x * x + y * y > budget * budget,
                ex * ex + ey * ey,
                x,
                y,
            )
        })
        .collect();
    candidates.sort_unstable();
    candidates.into_iter().find_map(|(_, _, _, x, y)| {
        let at = Position::new(
            pos.x_mm.checked_add(i64::try_from(x).ok()?)?,
            pos.y_mm.checked_add(i64::try_from(y).ok()?)?,
            pos.z_mm,
        );
        let snapped = walkmesh.snap(crate::world::to_mm3(at))?;
        // `to_mm3` clamps to the world bounds; a clamped point is not the
        // lattice point asked for.
        (i64::from(snapped[0]) == at.x_mm && i64::from(snapped[1]) == at.y_mm)
            .then(|| Position::new(at.x_mm, at.y_mm, i64::from(snapped[2])))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turning_takes_the_short_arc_and_never_overshoots() {
        let r = STEER_TURN_UNITS_PER_TICK;
        assert_eq!(turn_toward(Facing(0), Facing(100), r), Facing(100));
        assert_eq!(turn_toward(Facing(0), Facing(5_000), r), Facing(1_638));
        assert_eq!(turn_toward(Facing(0), Facing(60_000), r), Facing(63_898));
        assert_eq!(turn_toward(Facing(0), Facing(32_768), r), Facing(63_898));
        assert_eq!(
            turn_toward(Facing(65_000), Facing(1_000), 65_536),
            Facing(1_000)
        );
    }

    #[test]
    fn heading_steps_are_bounded_and_antipodal() {
        for f in (0..=u16::MAX).step_by(97) {
            let (x, y) = heading_step(Facing(f), 75);
            assert!(x * x + y * y <= 75 * 75, "{f}: ({x}, {y})");
            let (ox, oy) = heading_step(Facing(f.wrapping_add(Facing::HALF_TURN)), 75);
            assert_eq!((ox, oy), (-x, -y));
        }
        assert_eq!(heading_step(Facing(0), 75), (0, 75));
        assert_eq!(heading_step(Facing(Facing::QUARTER_TURN), 30), (-30, 0));
    }
}
