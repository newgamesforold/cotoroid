// SPDX-License-Identifier: GPL-3.0-or-later

//! Paths around placeables (ADR-0015 amendment 14).
//!
//! The area walkmesh knows the walls but not what stands on the floor: a
//! crate, a console, a table. A path planned on the walkmesh alone
//! runs straight through them, and the walker can only slide along the
//! footprint ([`crate::blocking`]) until it gives up. When a planned path
//! touches an active placeable footprint, this module plans a **detour** on a local
//! grid instead:
//!
//! 1. The region is the bounding box of the start and every corner, widened
//!    by [`DETOUR_MARGIN_MM`]. Grid points are [`DETOUR_CELL_MM`] apart (wider
//!    when the region would need more than [`DETOUR_MAX_CELLS_PER_AXIS`] per
//!    axis).
//! 2. A grid point is usable when it keeps the clearance from every active
//!    footprint. A step between two grid points (eight neighbours) is usable
//!    when the walkmesh lets it run straight to its end (no wall clipped),
//!    no footprint touches it and it keeps the clearance.
//! 3. The start and goal join the grid points within two cells of them by a
//!    straight step that no footprint touches (no clearance asked: the mover
//!    may stand beside a crate, the target may be beside one).
//! 4. A* finds the shortest route (costs in millimetres, ties by grid
//!    index), and the route is pulled tight: from each corner, the farthest
//!    following point reachable in a usable straight step becomes the next
//!    corner.
//!
//! A thing wider than the margin (a parked ship) has its ends outside that
//! region. When no route is found and the path runs into a placeable, the
//! search is made once more with a region that reaches past the widest one it
//! runs into (amendment 30).
//!
//! The clearance is the mover's body radius plus [`DETOUR_CLEARANCE_MM`];
//! if no route keeps it, the body radius alone is tried. If neither finds a
//! route the walkmesh path stays as it was (the old behaviour: slide, and
//! give up after [`crate::blocking::GIVE_UP_TICKS`]).
//!
//! # Round creatures (ADR-0015 amendment 32)
//!
//! [`round_bodies`] then leads the path round the living creatures it would
//! meet, where they stand when it is planned. Only the stretch that meets them
//! is planned anew, from about a metre before to as much after, so the
//! grid stays small however long the walk is.
//!
//! # A walking body's room (ADR-0015 amendment 26)
//!
//! With a gate that has a room ([`Blockers::with_room`]), as a planned walk
//! has, [`detour`] also runs when the path passes nearer than that room to a
//! placeable. Its clearance is the room, and the route keeps the room from
//! the edges of the floor too: a gap the body does not fit through is no way
//! if there is another. Tried in this order: the room and
//! [`DETOUR_CLEARANCE_MM`] more from the footprints, the room, the room from
//! the footprints alone. The last is looked for first: without it there is
//! none of the others, and only then, when the path runs into a footprint, a
//! way with [`DETOUR_SQUEEZE_MM`] is looked for. A footprint that holds the goal (the crate walked to)
//! is no obstacle at the last step. Closed doors the path does not lead into
//! are obstacles as well, so the way round a crate does not lead through one.
//!
//! # Walkers that are shut in (ADR-0015 amendment 38)
//!
//! When no detour is found and the path runs into a placeable, [`shut_in`]
//! looks at the walker's own side: if not even its middle gets away from where
//! it stands, the walk is not begun. Whoever is outside and walks to someone
//! shut in is not affected, unless the cage takes up most of the room.
//!
//! # Areas to keep out of (ADR-0056 phase 4)
//!
//! [`detour_round`] plans the same grid with **avoid zones** as well: ground
//! polygons ([`AvoidZone`], a found mine's or trap's area) that no step may
//! enter or come within the zone's margin of. Only the party tactician asks
//! for it (`ai::safety`); [`detour`] has no zones and plans as before.
//!
//! Everything is integer millimetres; the grid, the heap order and the pull
//! are deterministic (ADR-0006).

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap, VecDeque};

use cotoroid_protocol::{EntityId, Position};

use crate::blocking::{
    BlockerKind, Blockers, Footprint, P2, on_segment, point_near_segment, segments_touch,
};
use crate::walkmesh::AreaWalkmesh;
use crate::world::{from_mm3, to_mm3};

/// Spacing of the detour grid (mm). **Provisional**: fine enough to find a
/// gap a creature fits through, coarse enough to stay cheap.
pub const DETOUR_CELL_MM: i64 = 250;

/// How far beyond the start and the path corners the grid reaches (mm).
pub const DETOUR_MARGIN_MM: i64 = 4_000;

/// The most the margin grows by for what the path runs into (mm).
pub const DETOUR_WIDE_MAX_MM: i64 = 24_000;

/// The most grid points along one axis; a wider region gets wider cells.
pub const DETOUR_MAX_CELLS_PER_AXIS: i64 = 192;

/// Room kept between a planned detour and a footprint, beyond the mover's
/// own radius (mm). **Provisional.**
pub const DETOUR_CLEARANCE_MM: i64 = 150;

/// The least room a way round has when the body fits nowhere (mm): a gap of
/// 0.3 m is squeezed through, the bars of a cage are not. **Provisional.**
pub const DETOUR_SQUEEZE_MM: i64 = 150;

/// Room a planned walk keeps from a creature beyond the least distance, where
/// there is room for it (mm). **Provisional**: the research gives the least.
pub const BODY_CLEARANCE_MM: i64 = 150;

/// The same for a walker that goes round a creature that holds it (mm): with
/// [`crate::blocking::BODY_GAP_MM`] the 0.2 m of the original game.
pub const SIDESTEP_MM: i64 = 190;

/// How far before and after the creatures a way round them leaves the path,
/// the first where the body stands clear of walls, crates and shut doors.
const ROUND_LEADS_MM: [i64; 4] = [1_000, 600, 1_400, 300];

/// Creatures nearer to one another than this along the path are gone round
/// together (more than twice any of [`ROUND_LEADS_MM`]).
const ROUND_JOIN_MM: i64 = 3_000;

/// How far down its path a walk is led round creatures (mm). One a long walk
/// meets later is seen when the walker looks again, every
/// [`LOOK_AGAIN_TICKS`]. Ours: it bounds the cost, and most creatures farther
/// off have moved by then.
pub const ROUND_AHEAD_MM: i64 = 20_000;

/// How often a walker looks for creatures that have come onto its path.
pub const LOOK_AGAIN_TICKS: u64 = 60;

/// How far to the sides a way round creatures is looked for (mm), and beyond
/// the part of a disc over [`ROUND_COMMON_MM`].
const ROUND_MARGIN_MM: i64 = 3_000;

/// The disc [`ROUND_MARGIN_MM`] has room round on both sides (mm). A way round
/// a larger one is looked for that much farther out (ADR-0015 amendment 33).
const ROUND_COMMON_MM: i64 = 1_500;

/// Spacing of the grid on which a walker looks for a way out of what shuts it
/// in (mm). Ours: finer than [`DETOUR_CELL_MM`], as only its middle must pass.
const SHUT_IN_CELL_MM: i64 = 125;

/// A walker that gets this far from where it stands on either axis, in cells
/// (5 m), is not shut in. Ours: wider than any cage, and it bounds the cost.
const SHUT_IN_CELLS: i64 = 40;

/// How far from a goal inside a footprint its last step may start, in cells.
const MAX_REACH_CELLS: i64 = 16;

/// Grid points the search may expand before it gives up.
pub const DETOUR_MAX_EXPANSIONS: usize = 20_000;

/// A ground polygon a planned route keeps out of (see the module docs): no
/// step enters it or comes strictly nearer than `margin` to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvoidZone {
    outline: Vec<P2>,
    lo: P2,
    hi: P2,
    /// Room kept from the polygon (mm); 0: only entering it counts.
    pub margin: i64,
    /// Room the first and the last step of a route keep from it (mm), when
    /// that is not the margin.
    end_margin: Option<i64>,
}

impl AvoidZone {
    /// The zone of the polygon `outline` (ground millimetres, in order),
    /// kept `margin` away from. `None` with fewer than three corners.
    #[must_use]
    pub fn new(outline: Vec<P2>, margin: i64) -> Option<Self> {
        if outline.len() < 3 {
            return None;
        }
        let mut lo = [i64::MAX; 2];
        let mut hi = [i64::MIN; 2];
        for p in &outline {
            for k in 0..2 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        Some(Self {
            outline,
            lo,
            hi,
            margin: margin.max(0),
            end_margin: None,
        })
    }

    /// Room the first and the last step of a route keep from it (mm).
    fn at_the_ends(&self) -> i64 {
        self.end_margin.unwrap_or(self.margin)
    }

    /// The disc around a creature at `at`: a route keeps `margin` from the
    /// point, its first and last step `end_margin`.
    fn disc(at: P2, margin: i64, end_margin: i64) -> Self {
        Self {
            outline: vec![at],
            lo: at,
            hi: at,
            margin,
            end_margin: Some(end_margin),
        }
    }

    /// Whether `p` lies in the closed polygon (its outline counts as in).
    #[must_use]
    pub fn contains(&self, p: P2) -> bool {
        if p[0] < self.lo[0] || p[0] > self.hi[0] || p[1] < self.lo[1] || p[1] > self.hi[1] {
            return false;
        }
        let n = self.outline.len();
        let mut inside = false;
        for i in 0..n {
            let (a, b) = (self.outline[i], self.outline[(i + 1) % n]);
            if on_segment(a, b, p) {
                return true;
            }
            if (a[1] > p[1]) != (b[1] > p[1]) {
                // Whether the edge crosses the ray from `p` towards +X.
                let lhs =
                    (i128::from(b[0]) - i128::from(a[0])) * (i128::from(p[1]) - i128::from(a[1]));
                let rhs =
                    (i128::from(p[0]) - i128::from(a[0])) * (i128::from(b[1]) - i128::from(a[1]));
                let crosses = if b[1] > a[1] { lhs > rhs } else { lhs < rhs };
                if crosses {
                    inside = !inside;
                }
            }
        }
        inside
    }

    /// Whether the closed segment `p..q` enters the polygon or comes
    /// strictly nearer than `r` to it. A point is the segment `p..p`.
    #[must_use]
    pub fn near_segment(&self, p: P2, q: P2, r: i64) -> bool {
        let r = r.max(0);
        let (slo, shi) = (
            [p[0].min(q[0]), p[1].min(q[1])],
            [p[0].max(q[0]), p[1].max(q[1])],
        );
        if shi[0] < self.lo[0].saturating_sub(r)
            || slo[0] > self.hi[0].saturating_add(r)
            || shi[1] < self.lo[1].saturating_sub(r)
            || slo[1] > self.hi[1].saturating_add(r)
        {
            return false;
        }
        if let [at] = self.outline[..] {
            return point_near_segment(at, p, q, r);
        }
        if self.contains(p) || self.contains(q) {
            return true;
        }
        let n = self.outline.len();
        (0..n).any(|i| {
            let (a, b) = (self.outline[i], self.outline[(i + 1) % n]);
            segments_touch(p, q, a, b)
                || point_near_segment(p, a, b, r)
                || point_near_segment(q, a, b, r)
                || point_near_segment(a, p, q, r)
                || point_near_segment(b, p, q, r)
        })
    }

    /// [`Self::near_segment`] with the zone's own margin, for positions.
    #[must_use]
    pub fn blocks(&self, a: Position, b: Position) -> bool {
        self.near_segment([a.x_mm, a.y_mm], [b.x_mm, b.y_mm], self.margin)
    }
}

/// Whether walking `corners` from `start` comes into any of `zones`.
#[must_use]
pub fn crosses_zones(zones: &[AvoidZone], start: Position, corners: &[Position]) -> bool {
    let mut from = start;
    for &c in corners {
        if zones.iter().any(|z| z.blocks(from, c)) {
            return true;
        }
        from = c;
    }
    false
}

/// A route from `start` to the goal of `corners` (the last corner) that
/// keeps out of `zones` as well as clear of `gate`'s placeables (ADR-0056
/// phase 4). `None` when there is none. The caller keeps zones the start or
/// goal stands in out of `zones` (or gives them no margin).
#[must_use]
pub fn detour_round(
    mesh: &AreaWalkmesh,
    gate: &Blockers<'_>,
    zones: &[AvoidZone],
    start: Position,
    corners: &[Position],
) -> Option<Vec<Position>> {
    if gate.room() > 0 {
        return with_room(mesh, gate, zones, start, corners, DETOUR_MARGIN_MM);
    }
    let &goal = corners.last()?;
    let r = gate.mover_radius().max(0);
    [r + DETOUR_CLEARANCE_MM, r].into_iter().find_map(|clear| {
        let margin = DETOUR_MARGIN_MM;
        Grid::new(mesh, gate, zones, start, goal, corners, (clear, margin)).search()
    })
}

/// The discs a walk of `gate`'s mover from `start` to `goal` keeps out of:
/// every other living creature, standing or walking,
/// at the least distance and `extra`. Where the walk starts or ends
/// nearer to one than that, its first and last step keep as much as there is.
/// One that keeps the walker off the goal is none: it is what the walk leads
/// to, or no way round it ends there.
pub(crate) fn body_discs(
    gate: &Blockers<'_>,
    start: Position,
    goal: Position,
    extra: i64,
) -> Vec<AvoidZone> {
    gate.others()
        .filter_map(|(at, apart)| {
            let off = |p: Position| {
                i64::try_from(length((p.x_mm, p.y_mm), (at[0], at[1]))).unwrap_or(i64::MAX)
            };
            if off(goal) < apart {
                return None;
            }
            let near = off(start).min(off(goal));
            // One the walk starts on top of is left as it leaves it.
            let margin = if near * 2 < apart {
                near
            } else {
                apart + extra
            };
            (near > 0).then(|| AvoidZone::disc(at, margin, near.min(apart + extra)))
        })
        .collect()
}

/// The stretches of the path `corners` from `start`, in millimetres along it,
/// that come into one of `discs`, those close together as one. Only the first
/// [`ROUND_AHEAD_MM`] of the path are looked at.
fn met(discs: &[AvoidZone], start: Position, corners: &[Position]) -> Vec<(i64, i64)> {
    let mut found: Vec<(i64, i64)> = Vec::new();
    let mut from = start;
    let mut walked = 0_i64;
    for &to in corners {
        if walked > ROUND_AHEAD_MM {
            break;
        }
        let (p, q) = ([from.x_mm, from.y_mm], [to.x_mm, to.y_mm]);
        let len = i64::try_from(length((p[0], p[1]), (q[0], q[1]))).unwrap_or(i64::MAX);
        for z in discs
            .iter()
            .filter(|z| z.near_segment(p, q, z.at_the_ends()))
        {
            // The foot of the centre on the leg, and the chord around it.
            let v = [i128::from(q[0] - p[0]), i128::from(q[1] - p[1])];
            let w = [i128::from(z.lo[0] - p[0]), i128::from(z.lo[1] - p[1])];
            let along = (v[0] * w[0] + v[1] * w[1]) / i128::from(len.max(1));
            let along = i64::try_from(along).unwrap_or(0);
            let lo = (along - z.at_the_ends()).clamp(0, len);
            let hi = (along + z.at_the_ends()).clamp(0, len);
            if walked + lo <= ROUND_AHEAD_MM {
                found.push((walked + lo, walked + hi));
            }
        }
        walked = walked.saturating_add(len);
        from = to;
    }
    found.sort_unstable();
    let mut joined: Vec<(i64, i64)> = Vec::new();
    for (lo, hi) in found {
        match joined.last_mut() {
            Some(last) if lo - last.1 < ROUND_JOIN_MM => last.1 = last.1.max(hi),
            _ => joined.push((lo, hi)),
        }
    }
    joined
}

/// The largest margin of the `discs` that `corners` from `start` comes into.
fn widest(discs: &[AvoidZone], start: Position, corners: &[Position]) -> i64 {
    discs
        .iter()
        .filter(|z| crosses_zones(std::slice::from_ref(z), start, corners))
        .map(|z| z.margin)
        .max()
        .unwrap_or(0)
}

/// The point `along` millimetres down the path and the number of the corner
/// it lies before; the goal when the path is shorter.
fn point_along(
    mesh: &AreaWalkmesh,
    start: Position,
    corners: &[Position],
    along: i64,
) -> Option<(Position, usize)> {
    let mut from = start;
    let mut left = along;
    for (i, &to) in corners.iter().enumerate() {
        let len = i64::try_from(length((from.x_mm, from.y_mm), (to.x_mm, to.y_mm))).ok()?;
        if left < len {
            let part = |a: i64, b: i64| {
                let d = i128::from(b - a) * i128::from(left) / i128::from(len);
                a + i64::try_from(d).unwrap_or(0)
            };
            let at = (part(from.x_mm, to.x_mm), part(from.y_mm, to.y_mm));
            return straight(mesh, from, at).map(|p| (p, i));
        }
        left -= len;
        from = to;
    }
    Some((from, corners.len()))
}

/// The path `corners` of `gate`'s mover from `start`, led round the creatures
/// it meets (ADR-0015 amendment 32): each stretch of it that comes too near to
/// one is planned anew on the detour grid, with `extra` to spare, else with
/// the least distance. A stretch with no way round stays as it was, so a
/// creature in a corridor does not shut it. The way keeps out of `mines` too.
/// `None` when nothing changes.
pub(crate) fn round_bodies(
    mesh: &AreaWalkmesh,
    gate: &Blockers<'_>,
    mines: &[AvoidZone],
    start: Position,
    corners: &[Position],
    extra: i64,
) -> Option<Vec<Position>> {
    let &goal = corners.last()?;
    let stretches = met(&body_discs(gate, start, goal, 0), start, corners);
    let mut way = Vec::new();
    let mut done = 0_usize;
    let mut changed = false;
    for (lo, hi) in stretches {
        let end = |along: &dyn Fn(i64) -> i64| {
            ROUND_LEADS_MM.into_iter().find_map(|lead| {
                let at = point_along(mesh, start, corners, along(lead).max(0))?;
                let fits = at.0 == start || at.0 == goal || gate.stands_clear(mesh, at.0);
                fits.then_some(at)
            })
        };
        let (Some((a, before)), Some((b, after))) = (end(&|l| lo - l), end(&|l| hi + l)) else {
            continue;
        };
        let mut part: Vec<Position> = corners[before..after].to_vec();
        if part.last() != Some(&b) {
            part.push(b);
        }
        // The last: past the creatures but tight to a wall, as amendment 26
        // squeezes past crates, so a large body is not shut in.
        let room = gate.room();
        let tries = [(extra, room), (0, room), (0, 0)];
        let round = tries.into_iter().find_map(|(extra, wall)| {
            // One millimetre more than the least: corners are rounded.
            let mut discs = body_discs(gate, a, b, extra + 1);
            let margin = ROUND_MARGIN_MM + (widest(&discs, a, &part) - ROUND_COMMON_MM).max(0);
            discs.extend_from_slice(mines);
            let mut grid = Grid::new(mesh, gate, &discs, a, b, &part, (room, margin));
            grid.wall = wall;
            grid.obstacles = Some(gate.obstacles(a, &part));
            grid.ends = gate.holding(a, b);
            grid.only_near();
            grid.search()
        });
        let Some(round) = round else {
            continue;
        };
        way.extend_from_slice(&corners[done..before]);
        if a != start && way.last() != Some(&a) {
            way.push(a);
        }
        way.extend(round);
        done = after;
        changed = true;
    }
    way.extend_from_slice(&corners[done..]);
    way.dedup();
    changed.then_some(way)
}

/// The route for a mover with a room (see the module docs).
fn with_room(
    mesh: &AreaWalkmesh,
    gate: &Blockers<'_>,
    zones: &[AvoidZone],
    start: Position,
    corners: &[Position],
    margin: i64,
) -> Option<Vec<Position>> {
    let &goal = corners.last()?;
    let room = gate.room();
    let search = |clear: i64, wall: i64| {
        let mut grid = Grid::new(mesh, gate, zones, start, goal, corners, (clear, margin));
        grid.wall = wall;
        grid.obstacles = Some(gate.obstacles(start, corners));
        grid.ends = gate.holding(start, goal);
        grid.search()
    };
    let Some(narrow) = search(room, 0) else {
        // Nowhere does the body fit: a way it can squeeze through, when the
        // path as it is leads into a footprint.
        let mut from = [start.x_mm, start.y_mm];
        let into = gate.obstacles(start, corners);
        let blocked = corners.iter().any(|c| {
            let to = [c.x_mm, c.y_mm];
            let hit = into.iter().any(|(f, _)| f.in_way(from, to, 0));
            from = to;
            hit
        });
        return (blocked && room > DETOUR_SQUEEZE_MM)
            .then(|| search(DETOUR_SQUEEZE_MM, 0))
            .flatten();
    };
    search(room + DETOUR_CLEARANCE_MM, room)
        .or_else(|| search(room, room))
        .or(Some(narrow))
}

/// Whether walking `corners` from `start` touches an active footprint of
/// `gate`.
#[must_use]
pub fn path_blocked(gate: &Blockers<'_>, start: Position, corners: &[Position]) -> bool {
    let mut from = start;
    for &c in corners {
        if !gate.clear_of_placeables(from, c, 0) {
            return true;
        }
        from = c;
    }
    false
}

/// A detour for the walkmesh path `corners` from `start` when that path
/// touches an active footprint of `gate`: new corners ending at the same
/// goal. `None` when the path is clear (keep it) or no detour was found.
#[must_use]
pub fn detour(
    mesh: &AreaWalkmesh,
    gate: &Blockers<'_>,
    start: Position,
    corners: &[Position],
) -> Option<Vec<Position>> {
    let &goal = corners.last()?;
    if !gate.has_active_placeables() {
        return None;
    }
    if gate.room() > 0 {
        let obstacles = gate.obstacles(start, corners);
        let mut from = [start.x_mm, start.y_mm];
        let free = corners.iter().all(|c| {
            let to = [c.x_mm, c.y_mm];
            let free = obstacles
                .iter()
                .filter(|(f, _)| f.kind == BlockerKind::Placeable)
                .all(|(f, r)| !f.in_way(from, to, *r));
            from = to;
            free
        });
        if free {
            return None;
        }
        let way = |margin| with_room(mesh, gate, &[], start, corners, margin);
        return way(DETOUR_MARGIN_MM).or_else(|| way(wide_margin(gate, start, corners)?));
    }
    if !path_blocked(gate, start, corners) {
        return None;
    }
    let r = gate.mover_radius().max(0);
    let way = |margin| {
        [r + DETOUR_CLEARANCE_MM, r].into_iter().find_map(|clear| {
            Grid::new(mesh, gate, &[], start, goal, corners, (clear, margin)).search()
        })
    };
    way(DETOUR_MARGIN_MM).or_else(|| way(wide_margin(gate, start, corners)?))
}

/// Whether placeables shut the walker at `start` in, so that it does not set
/// off along `corners` (ADR-0015 amendment 38): the path runs into one, and
/// past them the walker's middle gets neither to the goal nor
/// [`SHUT_IN_CELLS`] away, but only to less than half of the ground that there
/// is round it without them. The half tells the one in a cage from the one who
/// stands in the same small room outside of it. Asked when there is no
/// [`detour`]. Doors and creatures do not shut anybody in, and neither does a
/// placeable that holds the walker or the goal, or that is the `target` it
/// walks to. A walker that gets to a place that is `near_enough` is not shut in
/// either: it can do from there what it walks for.
pub(crate) fn shut_in(
    mesh: &AreaWalkmesh,
    gate: &Blockers<'_>,
    start: Position,
    corners: &[Position],
    target: Option<EntityId>,
    near_enough: impl Fn(Position) -> bool,
) -> bool {
    let fences: Vec<&Footprint> = gate
        .obstacles(start, corners)
        .into_iter()
        .map(|(f, _)| f)
        .filter(|f| f.kind == BlockerKind::Placeable && Some(f.entity) != target)
        .collect();
    let mut from = [start.x_mm, start.y_mm];
    let blocked = corners.iter().any(|c| {
        let to = [c.x_mm, c.y_mm];
        let hit = fences.iter().any(|f| f.stops(from, to));
        from = to;
        hit
    });
    let Some(&goal) = corners.last().filter(|_| blocked) else {
        return false;
    };
    let out = |(i, j): (i64, i64), here: Position| {
        i.abs() >= SHUT_IN_CELLS
            || j.abs() >= SHUT_IN_CELLS
            || near_enough(here)
            || crate::interact::within(here, goal, 2 * SHUT_IN_CELL_MM)
                && middle_step(mesh, &fences, here, (goal.x_mm, goal.y_mm)).is_some()
    };
    let Some(cells) = ground_round(mesh, &fences, start, usize::MAX, out) else {
        return false;
    };
    ground_round(mesh, &[], start, 2 * cells, |_, _| false).is_none()
}

/// The end of a straight step of a walker's middle from `a` to `b` over the
/// floor and past `fences`, by the rule of a real step ([`Footprint::stops`]);
/// `None` when there is none.
fn middle_step(
    mesh: &AreaWalkmesh,
    fences: &[&Footprint],
    a: Position,
    b: (i64, i64),
) -> Option<Position> {
    let clear = fences
        .iter()
        .all(|f| !f.stops([a.x_mm, a.y_mm], [b.0, b.1]));
    clear.then(|| straight(mesh, a, b)).flatten()
}

/// How many cells of [`SHUT_IN_CELL_MM`] the middle of a walker at `start`
/// gets to past `fences`, up to [`SHUT_IN_CELLS`] away (see [`shut_in`]);
/// `None` as soon as it comes to a cell that is `out` or to more than `most`.
fn ground_round(
    mesh: &AreaWalkmesh,
    fences: &[&Footprint],
    start: Position,
    most: usize,
    out: impl Fn((i64, i64), Position) -> bool,
) -> Option<usize> {
    let mut seen = BTreeSet::from([(0_i64, 0_i64)]);
    let mut queue = VecDeque::from([((0_i64, 0_i64), start)]);
    while let Some((at, here)) = queue.pop_front() {
        if out(at, here) || seen.len() > most {
            return None;
        }
        for (di, dj) in [
            (1, 0),
            (0, 1),
            (-1, 0),
            (0, -1),
            (1, 1),
            (-1, 1),
            (-1, -1),
            (1, -1),
        ] {
            let cell = (at.0 + di, at.1 + dj);
            if cell.0.abs() > SHUT_IN_CELLS || cell.1.abs() > SHUT_IN_CELLS || seen.contains(&cell)
            {
                continue;
            }
            let to = (
                start.x_mm + cell.0 * SHUT_IN_CELL_MM,
                start.y_mm + cell.1 * SHUT_IN_CELL_MM,
            );
            if let Some(there) = middle_step(mesh, fences, here, to) {
                seen.insert(cell);
                queue.push_back((cell, there));
            }
        }
    }
    Some(seen.len())
}

/// The margin that reaches past the widest placeable `corners` runs into;
/// `None` when it runs into none.
fn wide_margin(gate: &Blockers<'_>, start: Position, corners: &[Position]) -> Option<i64> {
    let obstacles = gate.obstacles(start, corners);
    let mut from = [start.x_mm, start.y_mm];
    let mut widest = None;
    for c in corners {
        let to = [c.x_mm, c.y_mm];
        for (f, _) in &obstacles {
            if f.kind == BlockerKind::Placeable && f.in_way(from, to, 0) {
                let (lo, hi) = f.bounds();
                widest = widest.max(Some((hi[0] - lo[0]).max(hi[1] - lo[1])));
            }
        }
        from = to;
    }
    widest.map(|w| DETOUR_MARGIN_MM + w.min(DETOUR_WIDE_MAX_MM))
}

/// Whether the walkmesh lets a straight step run from `a` to the ground
/// point of `b` unclipped; the end with its height when it does.
pub(crate) fn straight(mesh: &AreaWalkmesh, a: Position, b: (i64, i64)) -> Option<Position> {
    let r = mesh.resolve_step(to_mm3(a), b.0 - a.x_mm, b.1 - a.y_mm)?;
    let end = from_mm3(r.end);
    (r.blocks == 0 && end.x_mm == b.0 && end.y_mm == b.1).then_some(end)
}

fn length(a: (i64, i64), b: (i64, i64)) -> u64 {
    let dx = i128::from(b.0) - i128::from(a.0);
    let dy = i128::from(b.1) - i128::from(a.1);
    u64::try_from((dx * dx + dy * dy).isqrt()).unwrap_or(u64::MAX)
}

const UNKNOWN: u8 = 0;
const FREE: u8 = 1;
const SOLID: u8 = 2;

struct Grid<'m, 'g> {
    mesh: &'m AreaWalkmesh,
    gate: &'g Blockers<'g>,
    zones: &'g [AvoidZone],
    start: Position,
    goal: Position,
    clear: i64,
    /// Room kept from the edges of the floor between two grid points.
    wall: i64,
    /// For a mover with a room: the footprints in the way, each with what the
    /// first and the last step keep from it. `None`: the gate's placeables.
    obstacles: Option<Vec<(&'g Footprint, i64)>>,
    /// With `obstacles`: the footprints that hold the start or the goal.
    ends: Vec<&'g Footprint>,
    lo: (i64, i64),
    cell: i64,
    nx: usize,
    ny: usize,
    point_state: Vec<u8>,
    walls: BTreeMap<(i64, i64, i64), bool>,
}

impl<'m, 'g> Grid<'m, 'g> {
    fn new(
        mesh: &'m AreaWalkmesh,
        gate: &'g Blockers<'g>,
        zones: &'g [AvoidZone],
        start: Position,
        goal: Position,
        corners: &[Position],
        (clear, margin): (i64, i64),
    ) -> Self {
        let mut lo = (start.x_mm, start.y_mm);
        let mut hi = lo;
        for c in corners {
            lo = (lo.0.min(c.x_mm), lo.1.min(c.y_mm));
            hi = (hi.0.max(c.x_mm), hi.1.max(c.y_mm));
        }
        lo = (lo.0 - margin, lo.1 - margin);
        hi = (hi.0 + margin, hi.1 + margin);
        let span = (hi.0 - lo.0).max(hi.1 - lo.1);
        let cell =
            DETOUR_CELL_MM.max((span + DETOUR_MAX_CELLS_PER_AXIS - 1) / DETOUR_MAX_CELLS_PER_AXIS);
        let count = |extent: i64| usize::try_from(extent / cell + 1).unwrap_or(1);
        let (nx, ny) = (count(hi.0 - lo.0), count(hi.1 - lo.1));
        Self {
            mesh,
            gate,
            zones,
            start,
            goal,
            clear,
            wall: 0,
            obstacles: None,
            ends: Vec::new(),
            lo,
            cell,
            nx,
            ny,
            point_state: vec![UNKNOWN; nx * ny],
            walls: BTreeMap::new(),
        }
    }

    fn at(&self, i: usize) -> (i64, i64) {
        let (x, y) = (i % self.nx, i / self.nx);
        let c = |n: usize| i64::try_from(n).unwrap_or(0);
        (self.lo.0 + c(x) * self.cell, self.lo.1 + c(y) * self.cell)
    }

    fn index(&self, x: i64, y: i64) -> Option<usize> {
        let (x, y) = (usize::try_from(x).ok()?, usize::try_from(y).ok()?);
        (x < self.nx && y < self.ny).then(|| y * self.nx + x)
    }

    /// The grid coordinates nearest to a ground point.
    fn cell_of(&self, p: Position) -> (i64, i64) {
        let half = self.cell / 2;
        (
            (p.x_mm - self.lo.0 + half).div_euclid(self.cell),
            (p.y_mm - self.lo.1 + half).div_euclid(self.cell),
        )
    }

    /// Whether the segment `a..b` keeps clear of the footprints: with the
    /// clearance (`clearance`), or as the first and last step do.
    fn clear_of_footprints(&self, a: Position, b: Position, clearance: bool) -> bool {
        let (p, q) = ([a.x_mm, a.y_mm], [b.x_mm, b.y_mm]);
        match &self.obstacles {
            Some(list) if clearance => {
                // The crate walked to is no obstacle to the last step only.
                list.iter().all(|(f, _)| !f.in_way(p, q, self.clear))
                    && self.ends.iter().all(|f| !f.in_way(p, q, self.clear))
            }
            Some(list) => list.iter().all(|(f, r)| !f.in_way(p, q, *r)),
            None => {
                let r = if clearance { self.clear } else { 0 };
                self.gate.clear_of_placeables(a, b, r)
            }
        }
    }

    fn usable(&mut self, i: usize) -> bool {
        if self.point_state[i] == UNKNOWN {
            let (x, y) = self.at(i);
            let p = Position::new(x, y, 0);
            self.point_state[i] = if self.clear_of_footprints(p, p, true)
                && !self.zones.iter().any(|z| z.blocks(p, p))
            {
                FREE
            } else {
                SOLID
            };
        }
        self.point_state[i] == FREE
    }

    /// A usable step from `a` to the ground point `b`, with the end's
    /// height; `clearance` asks for the margin as well as no touch.
    fn step(&mut self, a: Position, b: (i64, i64), clearance: bool) -> Option<Position> {
        let probe = Position::new(b.0, b.1, a.z_mm);
        let (p, q) = ([a.x_mm, a.y_mm], [b.0, b.1]);
        let near = |z: &AvoidZone| {
            z.near_segment(p, q, if clearance { z.margin } else { z.at_the_ends() })
        };
        if !self.clear_of_footprints(a, probe, clearance) || self.zones.iter().any(near) {
            return None;
        }
        let end = straight(self.mesh, a, b)?;
        (!clearance || self.wall == 0 || self.clear_of_walls(end)).then_some(end)
    }

    /// Whether `at` keeps the room from the edges of the floor. Remembered for
    /// each grid point and height: several steps lead to one.
    fn clear_of_walls(&mut self, at: Position) -> bool {
        let key = (at.x_mm, at.y_mm, at.z_mm);
        if let Some(&clear) = self.walls.get(&key) {
            return clear;
        }
        let clear = self.mesh.wall_gap(to_mm3(at), self.wall) >= self.wall;
        self.walls.insert(key, clear);
        clear
    }

    /// Leaves out the footprints and discs that no step on the grid can meet.
    fn only_near(&mut self) {
        let reach = self.clear.max(self.gate.room());
        let side = |n: usize| i64::try_from(n).unwrap_or(0) * self.cell;
        let hi = [self.lo.0 + side(self.nx), self.lo.1 + side(self.ny)];
        let lo = [self.lo.0, self.lo.1];
        if let Some(list) = &mut self.obstacles {
            list.retain(|(f, _)| {
                let (a, b) = f.bounds();
                (0..2).all(|k| a[k] - reach <= hi[k] && b[k] + reach >= lo[k])
            });
        }
    }

    /// Grid points near `p`, nearest first (then by index): within two cells,
    /// or for a mover with a room three, and beyond a footprint that holds `p`.
    fn around(&self, p: Position) -> Vec<usize> {
        let (cx, cy) = self.cell_of(p);
        let mut reach = if self.obstacles.is_some() { 3 } else { 2 };
        for f in self.ends.iter().filter(|f| f.contains([p.x_mm, p.y_mm])) {
            let (lo, hi) = f.bounds();
            let side = [
                p.x_mm - lo[0],
                hi[0] - p.x_mm,
                p.y_mm - lo[1],
                hi[1] - p.y_mm,
            ];
            let side = side.into_iter().max().unwrap_or(0) + self.clear;
            reach = reach.max((side / self.cell + 2).min(MAX_REACH_CELLS));
        }
        let mut out: Vec<(u64, usize)> = (-reach..=reach)
            .flat_map(|dy| (-reach..=reach).map(move |dx| (cx + dx, cy + dy)))
            .filter_map(|(x, y)| self.index(x, y))
            .map(|i| (length((p.x_mm, p.y_mm), self.at(i)), i))
            .collect();
        out.sort_unstable();
        out.into_iter().map(|(_, i)| i).collect()
    }

    fn search(mut self) -> Option<Vec<Position>> {
        let goal_xy = (self.goal.x_mm, self.goal.y_mm);
        let n = self.nx * self.ny;
        // Node `n` is the goal.
        let mut best = vec![u64::MAX; n + 1];
        let mut came: Vec<Option<usize>> = vec![None; n + 1];
        let mut height = vec![self.start.z_mm; n + 1];
        let mut closed = vec![false; n + 1];
        let mut open = BinaryHeap::new();
        let h = |p: (i64, i64)| length(p, goal_xy);

        // Grid points that reach the goal, with the cost of the last step.
        let mut to_goal: Vec<(usize, u64)> = Vec::new();
        for i in self.around(self.goal) {
            let p = self.at(i);
            // Tested from the goal's side: the walkmesh step is symmetric for
            // a straight unclipped run, and the goal is known to be on it.
            if self.usable(i) && self.step(self.goal, p, false).is_some() {
                to_goal.push((i, length(p, goal_xy)));
            }
        }
        if to_goal.is_empty() {
            return None;
        }
        for i in self.around(self.start) {
            let p = self.at(i);
            if let Some(end) = self.step(self.start, p, false) {
                let cost = length((self.start.x_mm, self.start.y_mm), p);
                if cost < best[i] {
                    best[i] = cost;
                    height[i] = end.z_mm;
                    open.push(Reverse((cost.saturating_add(h(p)), cost, i)));
                }
            }
        }
        let diagonal = length((0, 0), (self.cell, self.cell));
        let mut expansions = 0_usize;
        let mut found = false;
        while let Some(Reverse((_, cost, u))) = open.pop() {
            if closed[u] || cost > best[u] {
                continue;
            }
            closed[u] = true;
            if u == n {
                found = true;
                break;
            }
            expansions += 1;
            if expansions > DETOUR_MAX_EXPANSIONS {
                return None;
            }
            let p = self.at(u);
            let here = Position::new(p.0, p.1, height[u]);
            if let Some(&(_, last)) = to_goal.iter().find(|(i, _)| *i == u) {
                let next = cost.saturating_add(last);
                if next < best[n] {
                    best[n] = next;
                    came[n] = Some(u);
                    open.push(Reverse((next, next, n)));
                }
            }
            let (ux, uy) = (
                i64::try_from(u % self.nx).unwrap_or(0),
                i64::try_from(u / self.nx).unwrap_or(0),
            );
            for (dx, dy) in [
                (1, 0),
                (-1, 0),
                (0, 1),
                (0, -1),
                (1, 1),
                (1, -1),
                (-1, 1),
                (-1, -1),
            ] {
                let Some(v) = self.index(ux + dx, uy + dy) else {
                    continue;
                };
                if closed[v] || !self.usable(v) {
                    continue;
                }
                let w = if dx != 0 && dy != 0 {
                    diagonal
                } else {
                    length((0, 0), (self.cell, 0))
                };
                let next = cost.saturating_add(w);
                if next >= best[v] {
                    continue;
                }
                let q = self.at(v);
                let Some(end) = self.step(here, q, true) else {
                    continue;
                };
                best[v] = next;
                came[v] = Some(u);
                height[v] = end.z_mm;
                open.push(Reverse((next.saturating_add(h(q)), next, v)));
            }
        }
        if !found {
            return None;
        }
        let mut route = vec![self.goal];
        let mut at = came[n];
        while let Some(i) = at {
            let p = self.at(i);
            route.push(Position::new(p.0, p.1, height[i]));
            at = came[i];
        }
        route.push(self.start);
        route.reverse();
        Some(self.pull(&route))
    }

    /// Pulls the route tight: from each corner, the farthest following
    /// point a usable straight step reaches (keeping the clearance, except
    /// for a step that ends at the goal).
    fn pull(&mut self, route: &[Position]) -> Vec<Position> {
        let last = route.len() - 1;
        let mut corners = Vec::new();
        let mut anchor = 0;
        while anchor < last {
            let mut j = anchor + 1;
            while j < last {
                let to = route[j + 1];
                let ok = self
                    .step(route[anchor], (to.x_mm, to.y_mm), j + 1 < last)
                    .is_some();
                if !ok {
                    break;
                }
                j += 1;
            }
            corners.push(route[j]);
            anchor = j;
        }
        corners
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blocking::{BlockerKind, BlockingIndex, Body, Footprint};
    use cotoroid_formats::surfacemat::SurfaceTable;

    /// A flat room `length` by `width` mm from the origin, in 200 mm cells.
    fn room(length: i32, width: i32) -> AreaWalkmesh {
        use crate::walkmesh::RoomWalkmesh;
        use cotoroid_formats::walkmesh::{Walkmesh, WalkmeshKind};
        let mut m = Walkmesh::new(WalkmeshKind::Area);
        let (nx, ny) = (length / 200, width / 200);
        for y in 0..=ny {
            for x in 0..=nx {
                m.vertices
                    .push([(x * 200) as f32 / 1000.0, (y * 200) as f32 / 1000.0, 0.0]);
            }
        }
        let at = |x: i32, y: i32| u32::try_from(y * (nx + 1) + x).unwrap();
        for y in 0..ny {
            for x in 0..nx {
                m.push_face([at(x, y), at(x + 1, y), at(x + 1, y + 1)], 1);
                m.push_face([at(x, y), at(x + 1, y + 1), at(x, y + 1)], 1);
            }
        }
        let mut flags = vec![Some(false); 31];
        flags[1] = Some(true);
        AreaWalkmesh::build(
            &[RoomWalkmesh {
                room: 0,
                walkmesh: &m,
            }],
            &SurfaceTable::from_flags(flags),
        )
    }

    fn crate_at(id: u32, x0: i32, y0: i32, x1: i32, y1: i32) -> Footprint {
        let t = vec![
            [[x0, y0, 0], [x1, y0, 0], [x1, y1, 0]],
            [[x0, y0, 0], [x1, y1, 0], [x0, y1, 0]],
        ];
        Footprint::new(EntityId::new(id, 0), BlockerKind::Placeable, &t).unwrap()
    }

    fn pos(x: i64, y: i64) -> Position {
        Position::new(x, y, 0)
    }

    const MOVER: u32 = 1;

    fn mover_body(at: Position) -> Vec<Body> {
        vec![Body {
            id: EntityId::new(MOVER, 0),
            at: [at.x_mm, at.y_mm],
            radius: 400,
        }]
    }

    /// Walks the planned corners and checks that no leg touches a footprint
    /// and every leg runs straight on the walkmesh.
    fn assert_walkable(mesh: &AreaWalkmesh, gate: &Blockers<'_>, start: Position, c: &[Position]) {
        let mut from = start;
        for &to in c {
            assert!(
                gate.clear_of_placeables(from, to, 0),
                "{from:?} -> {to:?} touches"
            );
            assert!(
                straight(mesh, from, (to.x_mm, to.y_mm)).is_some(),
                "{from:?} -> {to:?} off mesh"
            );
            from = to;
        }
    }

    #[test]
    fn a_clear_path_is_left_alone() {
        let mesh = room(12_000, 8_000);
        let mut index = BlockingIndex::new();
        index.add(crate_at(10, 5_000, 6_000, 6_000, 7_000));
        let active = [true];
        let start = pos(1_000, 2_000);
        let bodies = mover_body(start);
        let gate = Blockers::new(&index, &active, &bodies, EntityId::new(MOVER, 0));
        assert_eq!(detour(&mesh, &gate, start, &[pos(11_000, 2_000)]), None);
    }

    #[test]
    fn a_crate_on_the_straight_line_is_walked_round() {
        let mesh = room(12_000, 8_000);
        let mut index = BlockingIndex::new();
        index.add(crate_at(10, 5_000, 2_500, 7_000, 5_500));
        let active = [true];
        let start = pos(1_000, 4_000);
        let goal = pos(11_000, 4_000);
        let bodies = mover_body(start);
        let gate = Blockers::new(&index, &active, &bodies, EntityId::new(MOVER, 0));
        assert!(path_blocked(&gate, start, &[goal]));
        let c = detour(&mesh, &gate, start, &[goal]).expect("a way round");
        assert_eq!(c.last(), Some(&goal));
        assert!(c.len() >= 2, "{c:?}");
        assert_walkable(&mesh, &gate, start, &c);
        // The pulled route stays short: well under the walk round the room.
        let mut total = 0;
        let mut from = start;
        for &to in &c {
            total += length((from.x_mm, from.y_mm), (to.x_mm, to.y_mm));
            from = to;
        }
        assert!(total < 12_500, "{total} mm: {c:?}");
    }

    /// A ship wider than the grid's margin stands across the
    /// way: the way round it lies outside the first grid.
    #[test]
    fn what_is_wider_than_the_margin_is_walked_round_too() {
        let mesh = room(24_000, 24_000);
        let mut index = BlockingIndex::new();
        index.add(crate_at(10, 10_000, 4_000, 12_000, 18_000));
        let active = [true];
        let (start, goal) = (pos(4_000, 12_000), pos(18_000, 12_000));
        let bodies = mover_body(start);
        for room in [0, 350] {
            let gate =
                Blockers::new(&index, &active, &bodies, EntityId::new(MOVER, 0)).with_room(room);
            let c = detour(&mesh, &gate, start, &[goal]).expect("a way round");
            assert_eq!(c.last(), Some(&goal));
            assert_walkable(&mesh, &gate, start, &c);
            // The nearer end of it.
            assert!(c.iter().all(|p| p.y_mm >= 12_000), "{c:?}");
        }
    }

    #[test]
    fn an_inactive_footprint_is_no_obstacle() {
        let mesh = room(12_000, 8_000);
        let mut index = BlockingIndex::new();
        index.add(crate_at(10, 5_000, 2_500, 7_000, 5_500));
        let active = [false];
        let start = pos(1_000, 4_000);
        let bodies = mover_body(start);
        let gate = Blockers::new(&index, &active, &bodies, EntityId::new(MOVER, 0));
        assert_eq!(detour(&mesh, &gate, start, &[pos(11_000, 4_000)]), None);
    }

    #[test]
    fn a_gap_between_two_crates_is_used() {
        // A wall of crates across the room with one 1.6 m gap near the top.
        let mesh = room(12_000, 8_000);
        let mut index = BlockingIndex::new();
        index.add(crate_at(10, 5_000, 0, 6_000, 5_600));
        index.add(crate_at(11, 5_000, 7_200, 6_000, 8_000));
        let active = [true, true];
        let start = pos(1_000, 2_000);
        let goal = pos(11_000, 2_000);
        let bodies = mover_body(start);
        let gate = Blockers::new(&index, &active, &bodies, EntityId::new(MOVER, 0));
        let c = detour(&mesh, &gate, start, &[goal]).expect("through the gap");
        assert_eq!(c.last(), Some(&goal));
        assert_walkable(&mesh, &gate, start, &c);
        assert!(
            c.iter().any(|p| p.y_mm > 5_600 && p.y_mm < 7_200),
            "passes the gap: {c:?}"
        );
    }

    #[test]
    fn a_goal_walled_in_keeps_the_walkmesh_path() {
        let mesh = room(12_000, 8_000);
        let mut index = BlockingIndex::new();
        index.add(crate_at(10, 5_000, 0, 6_000, 8_000));
        let active = [true];
        let start = pos(1_000, 4_000);
        let bodies = mover_body(start);
        let gate = Blockers::new(&index, &active, &bodies, EntityId::new(MOVER, 0));
        assert_eq!(detour(&mesh, &gate, start, &[pos(11_000, 4_000)]), None);
    }

    #[test]
    fn a_zone_on_the_straight_line_is_walked_round_adr0056() {
        let mesh = room(12_000, 8_000);
        let index = BlockingIndex::new();
        let active: [bool; 0] = [];
        let start = pos(1_000, 4_000);
        let goal = pos(11_000, 4_000);
        let bodies = mover_body(start);
        let gate = Blockers::new(&index, &active, &bodies, EntityId::new(MOVER, 0));
        let square = |x0: i64, y0: i64, x1: i64, y1: i64, margin: i64| {
            AvoidZone::new(vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]], margin).unwrap()
        };
        let zones = [square(5_000, 3_000, 7_000, 5_000, 500)];
        assert!(crosses_zones(&zones, start, &[goal]));
        assert_eq!(detour(&mesh, &gate, start, &[goal]), None, "no placeables");
        let c = detour_round(&mesh, &gate, &zones, start, &[goal]).expect("a way round");
        assert_eq!(c.last(), Some(&goal));
        assert!(!crosses_zones(&zones, start, &c), "{c:?}");
        assert_walkable(&mesh, &gate, start, &c);
        assert_eq!(detour_round(&mesh, &gate, &zones, start, &[goal]), Some(c));
        // A zone across the whole room leaves no way round.
        let wall = [square(5_000, 0, 6_000, 8_000, 0)];
        assert_eq!(detour_round(&mesh, &gate, &wall, start, &[goal]), None);
    }

    #[test]
    fn the_detour_is_the_same_every_time() {
        let mesh = room(12_000, 8_000);
        let mut index = BlockingIndex::new();
        index.add(crate_at(10, 5_000, 2_500, 7_000, 5_500));
        index.add(crate_at(11, 8_000, 1_000, 8_600, 3_000));
        let active = [true, true];
        let start = pos(1_000, 4_000);
        let goal = pos(11_000, 2_000);
        let bodies = mover_body(start);
        let gate = Blockers::new(&index, &active, &bodies, EntityId::new(MOVER, 0));
        let a = detour(&mesh, &gate, start, &[goal]);
        let b = detour(&mesh, &gate, start, &[goal]);
        assert!(a.is_some());
        assert_eq!(a, b);
        assert_walkable(&mesh, &gate, start, &a.unwrap());
    }

    /// The detour of a mover that keeps 0.35 m (ADR-0015 amendment 26) from
    /// `(1, y)` to `(11, y)` m past the crates, in a room 8 m wide.
    fn with_room_past(crates: &[(i32, i32)], y: i64) -> Option<Vec<Position>> {
        let mesh = room(12_000, 8_000);
        let mut index = BlockingIndex::new();
        for (i, &(y0, y1)) in crates.iter().enumerate() {
            index.add(crate_at(
                10 + u32::try_from(i).unwrap(),
                5_000,
                y0,
                6_000,
                y1,
            ));
        }
        let active = vec![true; crates.len()];
        let (start, goal) = (pos(1_000, y), pos(11_000, y));
        let bodies = mover_body(start);
        let gate = Blockers::new(&index, &active, &bodies, EntityId::new(MOVER, 0)).with_room(350);
        let c = detour(&mesh, &gate, start, &[goal])?;
        assert_eq!(c.last(), Some(&goal));
        assert_walkable(&mesh, &gate, start, &c);
        Some(c)
    }

    #[test]
    fn a_path_too_near_a_crate_is_moved_off_it() {
        // The straight line passes 0.2 m beside the crate.
        let c = with_room_past(&[(0, 3_800)], 4_000).expect("a way farther off");
        assert!(c.iter().any(|p| p.y_mm >= 4_150), "{c:?}");
        // At 0.4 m it keeps its room as it is.
        assert_eq!(with_room_past(&[(0, 3_600)], 4_000), None);
    }

    #[test]
    fn a_gap_too_narrow_for_the_body_is_passed_by_for_a_wider_one() {
        // Where the route crosses the line of crates (x = 5.5 m).
        let crossing = |y: i64, crates: &[(i32, i32)]| {
            let c = with_room_past(crates, y).expect("a way");
            let mut from = pos(1_000, y);
            for to in c {
                if from.x_mm <= 5_500 && to.x_mm >= 5_500 {
                    let run = (to.x_mm - from.x_mm).max(1);
                    return from.y_mm + (to.y_mm - from.y_mm) * (5_500 - from.x_mm) / run;
                }
                from = to;
            }
            panic!("never crosses");
        };
        // 0.6 m on the straight line, 1.2 m farther up.
        let y = crossing(4_000, &[(0, 3_500), (4_100, 6_000), (7_200, 8_000)]);
        assert!((6_350..=6_850).contains(&y), "{y}");
        // 0.5 m between a crate and the wall is too narrow as well.
        let y = crossing(1_000, &[(500, 3_500), (4_900, 8_000)]);
        assert!((3_850..=4_550).contains(&y), "{y}");
        // The narrow gap is taken when there is no other way.
        let y = crossing(2_000, &[(0, 3_500), (4_100, 8_000)]);
        assert!((3_500..4_100).contains(&y), "{y}");
        // The bars of a cage are no way out.
        assert_eq!(with_room_past(&[(0, 3_900), (4_100, 8_000)], 2_000), None);
    }

    /// Whether a mover sent from `start` to `goal` in a closed room of 6 by 6 m
    /// is shut in by a cage of thin bars, 1.2 m wide round (4, 4) m.
    fn shut_in_beside_a_cage(start: Position, goal: Position, target: Option<u32>) -> bool {
        let mesh = room(6_000, 6_000);
        let (a, b) = (3_400, 4_600);
        let mut t = Vec::new();
        for [x0, y0, x1, y1] in [
            [a, a, b, a + 50],
            [a, b - 50, b, b],
            [a, a, a + 50, b],
            [b - 50, a, b, b],
        ] {
            t.push([[x0, y0, 0], [x1, y0, 0], [x1, y1, 0]]);
            t.push([[x0, y0, 0], [x1, y1, 0], [x0, y1, 0]]);
        }
        let mut index = BlockingIndex::new();
        index.add(Footprint::new(EntityId::new(10, 0), BlockerKind::Placeable, &t).unwrap());
        let bodies = mover_body(start);
        let gate = Blockers::new(&index, &[true], &bodies, EntityId::new(MOVER, 0)).with_room(350);
        assert_eq!(detour(&mesh, &gate, start, &[goal]), None, "no way");
        let target = target.map(|id| EntityId::new(id, 0));
        shut_in(&mesh, &gate, start, &[goal], target, |_| false)
    }

    #[test]
    fn only_the_one_in_the_cage_is_shut_in() {
        let (caged, free) = (pos(4_000, 4_000), pos(3_000, 2_800));
        assert!(shut_in_beside_a_cage(caged, free, None));
        // Nowhere in the room is 5 m from here, and the goal is out of reach.
        assert!(!shut_in_beside_a_cage(free, caged, None));
    }

    #[test]
    fn the_cage_does_not_shut_in_the_one_who_goes_to_break_it() {
        let (caged, free) = (pos(4_000, 4_000), pos(3_000, 2_800));
        assert!(!shut_in_beside_a_cage(caged, free, Some(10)));
        assert!(shut_in_beside_a_cage(caged, free, Some(11)), "another one");
    }

    #[test]
    fn one_who_touches_a_slanted_side_is_not_shut_in_by_it() {
        let mesh = room(12_000, 8_000);
        // The side runs from (4, 2) to (7, 6) m; the mover stands less than a
        // millimetre off it and is sent to the other side.
        let t = vec![[[4_000, 2_000, 0], [7_000, 6_000, 0], [7_000, 2_000, 0]]];
        let mut index = BlockingIndex::new();
        index.add(Footprint::new(EntityId::new(10, 0), BlockerKind::Placeable, &t).unwrap());
        let start = pos(5_501, 4_002);
        let bodies = mover_body(start);
        let gate = Blockers::new(&index, &[true], &bodies, EntityId::new(MOVER, 0));
        let f = &index.footprints()[0];
        let p = [start.x_mm, start.y_mm];
        assert!(!f.contains(p) && f.gap(p, p) == 0);
        assert!(!shut_in(
            &mesh,
            &gate,
            start,
            &[pos(9_000, 4_000)],
            None,
            |_| false
        ));
    }

    #[test]
    fn a_corner_a_creature_stands_on_is_left_out() {
        let mesh = room(12_000, 8_000);
        let index = BlockingIndex::new();
        let mut at = pos(1_000, 4_000);
        let (corner, goal) = (pos(5_000, 4_000), pos(9_000, 4_100));
        let mut corners = vec![corner, goal];
        for _ in 0..400 {
            let mut bodies = mover_body(at);
            bodies.push(Body {
                id: EntityId::new(20, 0),
                at: [corner.x_mm, corner.y_mm],
                radius: 400,
            });
            let gate = Blockers::new(&index, &[], &bodies, EntityId::new(MOVER, 0));
            at = crate::locomotion::walk_path_gated(at, &mut corners, 75, &mesh, Some(&gate)).pos;
        }
        assert!(corners.is_empty(), "still to walk: {corners:?} from {at:?}");
        assert_eq!((at.x_mm, at.y_mm), (goal.x_mm, goal.y_mm));
    }

    /// The mover at `start` and creatures of 0.4 m at `others`.
    fn crowd(start: Position, others: &[(i64, i64)]) -> Vec<Body> {
        let mut bodies = mover_body(start);
        for (i, &(x, y)) in others.iter().enumerate() {
            bodies.push(Body {
                id: EntityId::new(MOVER + 1 + u32::try_from(i).unwrap(), 0),
                at: [x, y],
                radius: 400,
            });
        }
        bodies
    }

    /// [`round_bodies`] over open floor and walls, with a room of 0.35 m.
    fn round(
        mesh: &AreaWalkmesh,
        start: Position,
        corners: &[Position],
        others: &[(i64, i64)],
    ) -> Option<Vec<Position>> {
        let index = BlockingIndex::new();
        let bodies = crowd(start, others);
        let gate = Blockers::new(&index, &[], &bodies, EntityId::new(MOVER, 0)).with_room(350);
        round_bodies(mesh, &gate, &[], start, corners, BODY_CLEARANCE_MM)
    }

    fn nearest(start: Position, corners: &[Position], at: (i64, i64)) -> bool {
        let mut from = start;
        corners.iter().all(|&to| {
            let (p, q) = ([from.x_mm, from.y_mm], [to.x_mm, to.y_mm]);
            from = to;
            !point_near_segment([at.0, at.1], p, q, 810)
        })
    }

    #[test]
    fn a_path_is_led_round_the_creatures_on_it_and_no_others() {
        let mesh = room(16_000, 8_000);
        let (start, goal) = (pos(1_000, 4_000), pos(15_000, 4_000));
        // 0.81 m off the line: not in the way.
        assert_eq!(round(&mesh, start, &[goal], &[(6_000, 4_810)]), None);
        let others = [(6_000, 4_800), (6_000, 3_300), (6_000, 2_500)];
        let way = round(&mesh, start, &[goal], &others).expect("a way round");
        assert_eq!(way.last(), Some(&goal));
        assert!(others.iter().all(|&o| nearest(start, &way, o)), "{way:?}");
        // Only the stretch that meets them changes: the path comes back to
        // the line soon after.
        let back = way[way.len() - 2];
        assert!(back.y_mm == 4_000 && back.x_mm < 9_000, "{way:?}");
    }

    /// The largest creature that walks an ordinary room of either game (a
    /// body of 3.06 m): the way round it reaches farther out than the usual
    /// margin.
    #[test]
    fn a_path_is_led_round_a_very_large_creature() {
        let mesh = room(24_000, 16_000);
        let (start, goal) = (pos(2_000, 8_000), pos(22_000, 8_000));
        let index = BlockingIndex::new();
        let mut bodies = crowd(start, &[(12_000, 8_000)]);
        bodies[1].radius = 3_060;
        let gate = Blockers::new(&index, &[], &bodies, EntityId::new(MOVER, 0)).with_room(350);
        let way = round_bodies(&mesh, &gate, &[], start, &[goal], BODY_CLEARANCE_MM)
            .expect("a way round");
        assert_eq!(way.last(), Some(&goal));
        let mut from = start;
        for &to in &way {
            let (p, q) = ([from.x_mm, from.y_mm], [to.x_mm, to.y_mm]);
            assert!(!point_near_segment([12_000, 8_000], p, q, 3_470), "{way:?}");
            from = to;
        }
    }

    #[test]
    fn a_creature_that_fills_a_lane_leaves_the_path_as_it_was() {
        let mesh = room(12_000, 1_600);
        let (start, goal) = (pos(1_000, 800), pos(11_000, 800));
        assert_eq!(round(&mesh, start, &[goal], &[(6_000, 800)]), None);
    }

    #[test]
    fn one_that_stands_on_the_goal_is_not_gone_round() {
        let mesh = room(12_000, 8_000);
        let (start, goal) = (pos(1_000, 4_000), pos(11_000, 4_000));
        assert_eq!(round(&mesh, start, &[goal], &[(10_500, 4_000)]), None);
    }

    #[test]
    fn creatures_far_down_a_long_path_wait_for_the_next_look() {
        let mesh = room(40_000, 6_000);
        let (start, goal) = (pos(1_000, 3_000), pos(39_000, 3_000));
        let far = ROUND_AHEAD_MM + 3_000;
        assert_eq!(round(&mesh, start, &[goal], &[(far, 3_000)]), None);
        let nearer = pos(8_000, 3_000);
        assert!(round(&mesh, nearer, &[goal], &[(far, 3_000)]).is_some());
    }
}
