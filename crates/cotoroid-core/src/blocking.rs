// SPDX-License-Identifier: GPL-3.0-or-later

//! Door, placeable and creature blocking (ADR-0015 amendment 4,
//! `specs/movement.md` section 7).
//!
//! The area walkmesh says where the floor is. This module says what stands
//! on it:
//!
//! * a **closed door** blocks by the ground footprint of its closed walkmesh
//!   (`<model>0.dwk`, placed at the door's position and facing); an open door
//!   blocks nothing;
//! * a **placeable** blocks by the footprint of its walkmesh (`<model>.pwk`);
//! * a **creature** blocks other creatures by a disc whose radius comes from
//!   the content (`appearance.2da`, see [`body_radius_mm`]).
//!
//! A walkmesh face of a door or placeable is solid when its surface material
//! is not known to be walkable in `surfacemat.2da` (the same table that tells
//! the area walkmesh what can be walked on).
//!
//! # The rule for one step
//!
//! A step is a straight ground segment from `p` to `q`. It is **blocked**
//! by a footprint when `p` is not inside the footprint (closed) and the
//! segment touches it (closed). A mover that already stands inside a
//! footprint (a door closing on it, a spawn on a placeable) is therefore
//! never held by that footprint: it can walk out, and also through. It is
//! blocked by a creature disc of radius `R` ([`bodies_apart`]) when the
//! segment comes strictly within `R` of the other's centre and the mover
//! starts outside, or, when it starts inside, when the step ends nearer to
//! the centre than it started. Moving apart is always allowed.
//!
//! A closed door also blocks the slits beside it: where its footprint ends
//! within [`DOOR_SLIT_MM`] of the end of the floor, a segment from its corner
//! to the wall is part of it (ADR-0015 amendment 22). A mover with a room
//! ([`Blockers::with_room`]) is stopped by every gap there narrower than its
//! body, up to [`DOOR_GAP_MM`] (amendment 26).
//!
//! # Sliding
//!
//! A blocked steer or path step slides: the desired step is replaced by its
//! component along the blocker (a wall's edge, or the tangent of a disc),
//! rounded so that it never points toward the blocker, then resolved on the
//! walkmesh and tested again. If that fails too the step is **held** (the
//! mover stays). A path follower that makes no progress for
//! [`GIVE_UP_TICKS`] while blocked ends its path without arriving. One held
//! by a creature pushes it aside or goes round it, and ends its path after
//! more than [`MAX_BUMPS`] bumps (ADR-0015 amendment 32).
//!
//! # Exactness
//!
//! Everything is integer millimetres in `i128` (ADR-0006). Nothing here
//! iterates a hash container; footprints are kept in the order they were
//! added (the module's entity order) and creature bodies in handle order, and
//! ties between two hits go to the first.

use std::cmp::Ordering;

use cotoroid_formats::surfacemat::SurfaceTable;
use cotoroid_protocol::{EntityId, Position};

use crate::walkmesh::AreaWalkmesh;
use crate::world::{from_mm3, to_mm3};

/// Ticks a blocked path follower may go without getting nearer its next
/// corner before its path ends unreached: 180 ticks, three seconds.
pub const GIVE_UP_TICKS: u32 = 180;

/// Ticks the party leader's walk may be held by its own party members
/// before it walks through them (ADR-0015 amendment 7): 120 ticks, two
/// seconds. Under [`GIVE_UP_TICKS`].
pub const PARTY_YIELD_TICKS: u32 = 120;

/// Ticks a path follower may go without getting nearer its next corner,
/// blocked or not, before its path ends unreached: 300 ticks, five seconds.
/// Over [`GIVE_UP_TICKS`], so a follower that a blocker holds still gives up
/// at that one. It catches a follower that nothing reports as blocking but
/// that does not get on (it slides along a wall at the foot of a straight
/// path and jitters there): without it an attack on a target behind such
/// a wall never ended. A follower that does not move at all this tick (speed
/// 0: held, paralysed) does not count.
pub const NO_PROGRESS_TICKS: u32 = 300;

/// The same wait for a **steered** leader (direction keys): 30 ticks, half a
/// second. The player is holding the key toward the spot now, and a steered
/// walk had no wait at all to count, so it
/// never got through. Provisional.
pub const STEER_YIELD_TICKS: u32 = 30;

/// What two bodies keep between them beyond the sum of their radii (mm):
/// the 0.01 m of the original, in both games.
pub const BODY_GAP_MM: i64 = 10;

/// A walk held by a creature ends when it is bumped into more than this many
/// times without getting on, and one walk pushes others
/// at most this many times.
pub const MAX_BUMPS: u32 = 5;

/// Ticks between two bumps into creatures that gave no way on, and how long a
/// walker slides along one without getting on before that counts as a bump.
/// **Provisional**: the research gives the count, not how fast it runs.
pub const BUMP_TICKS: u32 = 15;

/// Where a creature is pushed to: this much beyond the least distance from
/// the walker (mm, with [`BODY_GAP_MM`] the 0.1 m of the original).
pub const PUSH_EXTRA_MM: i64 = 90;

/// How much nearer its next corner a blocked path follower must get to count
/// as having made progress (mm): two thirds of a walking step.
pub const PROGRESS_MARGIN_MM: i128 = 50;

/// How far beyond touching a follower needs room to pass a creature on a side
/// (mm): the point at the sum of the radii plus this from the creature's
/// centre, at a right angle to the step, must be free ground. A slide along
/// the tangent drifts outward a little each tick; a lane with less room than
/// this beside the creature is not a way round it (ADR-0015 amendment 5).
pub const SIDE_CLEARANCE_MM: i128 = 200;

/// The widest slit beside a closed door that nobody gets through (mm). A
/// door's closed walkmesh often ends a few millimetres short of the wall it
/// closes against; movers are points to a door, so without this they slipped
/// round its end (ADR-0015 amendment 22). Provisional: not yet checked
/// against the original game.
pub const DOOR_SLIT_MM: i64 = 200;

/// The widest gap beside a closed door that is looked for (mm): twice the
/// personal space of most bodies (ADR-0015 amendment 26).
pub const DOOR_GAP_MM: i64 = 700;

/// How far ahead a body at a closed door looks for it along its step, in
/// multiples of its room: 3 rooms are met at 20 degrees to the door or more.
const CONTACT_ROOMS: i128 = 3;

/// How much nearer than its way a path's step may end (mm): the step ends on
/// whole millimetres beside the line.
const LINE_SLACK_MM: i64 = 2;

/// Ticks a path follower may be held before it squeezes past placeables:
/// half a second, well under [`GIVE_UP_TICKS`]. **Provisional.**
pub const SQUEEZE_TICKS: u32 = 30;

/// How much nearer than its room to a placeable a body stands before it
/// counts as cramped (mm): less is rounding.
const CRAMPED_MM: i64 = 20;

/// How much farther than its room from an object's side a body may stand and
/// still be at it (mm): a step that would come too near is not taken, so the
/// body stands up to one running step short.
const SIDE_REACH_MM: i64 = 100;

/// How finely a slit is measured (mm).
const SLIT_STEP_MM: i64 = 10;

/// How far from a door's end a corner still belongs to that end (mm).
const DOOR_END_MM: i128 = 20;

/// A ground point in millimetres.
pub type P2 = [i64; 2];

type Tri2 = [P2; 3];

/// What blocks.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
pub enum BlockerKind {
    /// A closed door.
    Door,
    /// A placeable.
    Placeable,
    /// A creature.
    Creature,
}

impl BlockerKind {
    /// A short name for reports.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Door => "door",
            Self::Placeable => "placeable",
            Self::Creature => "creature",
        }
    }

    fn slot(self) -> usize {
        match self {
            Self::Door => 0,
            Self::Placeable => 1,
            Self::Creature => 2,
        }
    }
}

// ---- exact 2D helpers --------------------------------------------------------

fn sub(a: P2, b: P2) -> [i128; 2] {
    [
        i128::from(a[0]) - i128::from(b[0]),
        i128::from(a[1]) - i128::from(b[1]),
    ]
}

fn cross(u: [i128; 2], v: [i128; 2]) -> i128 {
    u[0] * v[1] - u[1] * v[0]
}

fn dot(u: [i128; 2], v: [i128; 2]) -> i128 {
    u[0] * v[0] + u[1] * v[1]
}

/// Twice the signed area of `a, b, c` (positive when `c` is left of `a -> b`).
fn orient(a: P2, b: P2, c: P2) -> i128 {
    cross(sub(b, a), sub(c, a))
}

fn dist2(a: P2, b: P2) -> i128 {
    let d = sub(a, b);
    dot(d, d)
}

fn in_box(a: P2, b: P2, p: P2) -> bool {
    p[0] >= a[0].min(b[0])
        && p[0] <= a[0].max(b[0])
        && p[1] >= a[1].min(b[1])
        && p[1] <= a[1].max(b[1])
}

pub(crate) fn on_segment(a: P2, b: P2, p: P2) -> bool {
    orient(a, b, p) == 0 && in_box(a, b, p)
}

/// Whether the closed segments `p..q` and `a..b` share a point.
pub(crate) fn segments_touch(p: P2, q: P2, a: P2, b: P2) -> bool {
    let o1 = orient(p, q, a).signum();
    let o2 = orient(p, q, b).signum();
    let o3 = orient(a, b, p).signum();
    let o4 = orient(a, b, q).signum();
    if o1 * o2 < 0 && o3 * o4 < 0 {
        return true;
    }
    (o1 == 0 && in_box(p, q, a))
        || (o2 == 0 && in_box(p, q, b))
        || (o3 == 0 && in_box(a, b, p))
        || (o4 == 0 && in_box(a, b, q))
}

fn tri_contains(t: &Tri2, p: P2) -> bool {
    let d = [
        orient(t[0], t[1], p).signum(),
        orient(t[1], t[2], p).signum(),
        orient(t[2], t[0], p).signum(),
    ];
    !(d.contains(&1) && d.contains(&-1))
}

/// A parameter `num / den` along a step, `den > 0`.
#[derive(Debug, Clone, Copy)]
struct Param {
    num: i128,
    den: i128,
}

impl Param {
    const ZERO: Self = Self { num: 0, den: 1 };
    const ONE: Self = Self { num: 1, den: 1 };

    fn new(num: i128, den: i128) -> Self {
        let (num, den) = if den < 0 { (-num, -den) } else { (num, den) };
        if den == 0 {
            return Self::ZERO;
        }
        if num <= 0 {
            return Self::ZERO;
        }
        if num >= den {
            return Self::ONE;
        }
        Self { num, den }
    }

    fn cmp(self, other: Self) -> Ordering {
        (self.num * other.den).cmp(&(other.num * self.den))
    }
}

/// Where along `p..q` it first touches the closed segment `a..b` (which it
/// does: see [`segments_touch`]).
fn wall_param(p: P2, q: P2, a: P2, b: P2) -> Param {
    let d = sub(q, p);
    let e = sub(b, a);
    let den = cross(d, e);
    if den != 0 {
        return Param::new(cross(sub(a, p), e), den);
    }
    // Parallel: collinear overlap, or a degenerate segment.
    let dd = dot(d, d);
    if dd == 0 || on_segment(a, b, p) {
        return Param::ZERO;
    }
    let mut best: Option<Param> = None;
    for x in [a, b] {
        if on_segment(p, q, x) {
            let t = Param::new(dot(sub(x, p), d), dd);
            if best.is_none_or(|c| t.cmp(c) == Ordering::Less) {
                best = Some(t);
            }
        }
    }
    best.unwrap_or(Param::ZERO)
}

/// Integer square root of a non-negative `i128`.
fn isqrt(v: i128) -> i128 {
    v.max(0).isqrt()
}

/// Whether `p` lies strictly nearer than `r` to the closed segment `a..b`
/// (exact, in `i128`).
pub(crate) fn point_near_segment(p: P2, a: P2, b: P2, r: i64) -> bool {
    let r2 = i128::from(r) * i128::from(r);
    let ab = sub(b, a);
    let ap = sub(p, a);
    let len2 = dot(ab, ab);
    if len2 == 0 {
        return dist2(p, a) < r2;
    }
    let t = dot(ap, ab);
    if t <= 0 {
        return dist2(p, a) < r2;
    }
    if t >= len2 {
        return dist2(p, b) < r2;
    }
    let c = cross(ab, ap);
    c * c < r2 * len2
}

/// The point of the closed segment `a..b` nearest to `p`, rounded to the
/// lattice, and whether it is one of the segment's ends.
fn nearest_on_segment(p: P2, a: P2, b: P2) -> (P2, bool) {
    let ab = sub(b, a);
    let len2 = dot(ab, ab);
    let t = dot(sub(p, a), ab);
    if len2 == 0 || t <= 0 {
        return (a, true);
    }
    if t >= len2 {
        return (b, true);
    }
    let at = |k: usize| a[k] + clamp_mm((ab[k] * t + len2 / 2).div_euclid(len2));
    ([at(0), at(1)], false)
}

/// The squared distance of `p` from the closed segment `a..b`, rounded down.
fn point_segment_dist2(p: P2, a: P2, b: P2) -> i128 {
    let ab = sub(b, a);
    let len2 = dot(ab, ab);
    let t = dot(sub(p, a), ab);
    if len2 == 0 || t <= 0 {
        return dist2(p, a);
    }
    if t >= len2 {
        return dist2(p, b);
    }
    let c = cross(ab, sub(p, a));
    c * c / len2
}

/// The squared distance between the closed segments `p..q` and `a..b`,
/// rounded down; 0 when they touch.
fn segments_dist2(p: P2, q: P2, a: P2, b: P2) -> i128 {
    if segments_touch(p, q, a, b) {
        return 0;
    }
    point_segment_dist2(p, a, b)
        .min(point_segment_dist2(q, a, b))
        .min(point_segment_dist2(a, p, q))
        .min(point_segment_dist2(b, p, q))
}

/// `num / den` rounded up (`up`) or down, `den > 0`.
fn div_round(num: i128, den: i128, up: bool) -> i128 {
    if up {
        -((-num).div_euclid(den))
    } else {
        num.div_euclid(den)
    }
}

fn clamp_mm(v: i128) -> i64 {
    i64::try_from(v).unwrap_or(0)
}

// ---- footprints --------------------------------------------------------------

/// The ground footprint of a door or placeable: the projection of its solid
/// walkmesh faces onto the ground.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Footprint {
    /// The door or placeable.
    pub entity: EntityId,
    /// Door or placeable.
    pub kind: BlockerKind,
    tris: Vec<Tri2>,
    /// Faces that project to a segment or a point.
    thin: Vec<(P2, P2)>,
    edges: Vec<(P2, P2)>,
    lo: P2,
    hi: P2,
    /// The slits between a closed door's ends and the wall
    /// ([`Footprint::seal`]). Not serialized: they follow from the
    /// footprint and the floor, so a save's geometry digest (ADR-0031
    /// amendment 29) stays what it was.
    #[serde(skip)]
    seals: Vec<(P2, P2)>,
    /// A door one sees through while it is shut: a portcullis, a force field
    /// (`genericdoors.2da` `blocksight` 0). Not serialized, as `seals`.
    #[serde(skip)]
    see_through: bool,
}

impl Footprint {
    /// Builds the footprint of `entity` from world-space triangles
    /// (millimetres). `None` when there are none.
    #[must_use]
    pub fn new(entity: EntityId, kind: BlockerKind, triangles: &[[[i32; 3]; 3]]) -> Option<Self> {
        let mut tris = Vec::new();
        let mut thin = Vec::new();
        let mut edges: Vec<(P2, P2)> = Vec::new();
        let norm = |a: P2, b: P2| if a <= b { (a, b) } else { (b, a) };
        let mut lo = [i64::MAX; 2];
        let mut hi = [i64::MIN; 2];
        for t in triangles {
            let p: Tri2 = t.map(|v| [i64::from(v[0]), i64::from(v[1])]);
            for v in &p {
                for k in 0..2 {
                    lo[k] = lo[k].min(v[k]);
                    hi[k] = hi[k].max(v[k]);
                }
            }
            if orient(p[0], p[1], p[2]) == 0 {
                // Collinear: the segment between the two farthest points.
                let pairs = [(p[0], p[1]), (p[1], p[2]), (p[0], p[2])];
                let (a, b) = pairs
                    .iter()
                    .copied()
                    .max_by_key(|(a, b)| dist2(*a, *b))
                    .unwrap_or((p[0], p[0]));
                let seg = norm(a, b);
                thin.push(seg);
                edges.push(seg);
            } else {
                tris.push(p);
                for (a, b) in [(p[0], p[1]), (p[1], p[2]), (p[2], p[0])] {
                    edges.push(norm(a, b));
                }
            }
        }
        if tris.is_empty() && thin.is_empty() {
            return None;
        }
        edges.sort_unstable();
        edges.dedup();
        thin.sort_unstable();
        thin.dedup();
        Some(Self {
            entity,
            kind,
            tris,
            thin,
            edges,
            lo,
            hi,
            seals: Vec::new(),
            see_through: false,
        })
    }

    /// Finds the slits beside a door: from each corner at either end of its
    /// long side, when the floor ends within [`DOOR_GAP_MM`] beyond it, a
    /// segment from the corner to the first point off the floor. `z` is the
    /// height the door stands at. Returns the slits found.
    pub fn seal(&mut self, mesh: &AreaWalkmesh, z: i32) -> usize {
        self.seals.clear();
        let mut corners: Vec<P2> = self.edges.iter().flat_map(|&(a, b)| [a, b]).collect();
        corners.sort_unstable();
        corners.dedup();
        // The long side is the edge the corners lie closest to on both sides:
        // the one across which the footprint is thinnest.
        let mut long: Option<(P2, i128)> = None;
        for &(a, b) in &self.edges {
            let e = sub(b, a);
            let len = isqrt(dot(e, e));
            if len == 0 {
                continue;
            }
            let across = corners.iter().map(|&c| cross(e, sub(c, a)));
            let (lo, hi) = across.fold((0, 0), |(l, h): (i128, i128), v| (l.min(v), h.max(v)));
            let width = (hi - lo) / len;
            if long.is_none_or(|(_, w)| width < w) {
                long = Some(([b[0] - a[0], b[1] - a[1]], width));
            }
        }
        let Some((long, _)) = long else {
            return 0;
        };
        let on_floor = |p: P2| match (i32::try_from(p[0]), i32::try_from(p[1])) {
            (Ok(x), Ok(y)) => mesh.locate_walkable([x, y, z]).is_some(),
            _ => false,
        };
        for u in [long, [-long[0], -long[1]]] {
            let u = [i128::from(u[0]), i128::from(u[1])];
            let len = isqrt(dot(u, u)).max(1);
            let along = |c: P2| (i128::from(c[0]) * u[0] + i128::from(c[1]) * u[1]) / len;
            let Some(end) = corners.iter().map(|&c| along(c)).max() else {
                continue;
            };
            for &c in corners.iter().filter(|&&c| end - along(c) <= DOOR_END_MM) {
                if !on_floor(c) {
                    continue;
                }
                let beyond = |d: i64| {
                    [
                        c[0] + clamp_mm(div_round(u[0] * i128::from(d), len, u[0] > 0)),
                        c[1] + clamp_mm(div_round(u[1] * i128::from(d), len, u[1] > 0)),
                    ]
                };
                let wall = (1..=DOOR_GAP_MM / SLIT_STEP_MM)
                    .map(|n| beyond(n * SLIT_STEP_MM))
                    .find(|&p| !on_floor(p));
                if let Some(wall) = wall {
                    self.seals.push((c, wall));
                }
            }
        }
        self.seals.len()
    }

    /// Marks a door one sees through while it is shut.
    pub fn set_see_through(&mut self, see_through: bool) {
        self.see_through = see_through;
    }

    /// The slits closed by [`Footprint::seal`], corner first.
    #[must_use]
    pub fn seals(&self) -> &[(P2, P2)] {
        &self.seals
    }

    /// Whether `p` lies in the closed footprint.
    #[must_use]
    pub fn contains(&self, p: P2) -> bool {
        if p[0] < self.lo[0] || p[0] > self.hi[0] || p[1] < self.lo[1] || p[1] > self.hi[1] {
            return false;
        }
        self.tris.iter().any(|t| tri_contains(t, p))
            || self.thin.iter().any(|(a, b)| on_segment(*a, *b, p))
    }

    /// The bounding box `(lo, hi)`.
    #[must_use]
    pub fn bounds(&self) -> (P2, P2) {
        (self.lo, self.hi)
    }

    /// Whether the closed segment `p..q` comes strictly nearer than `r`
    /// millimetres to the footprint, or touches or enters it (`r` 0: whether
    /// it touches it at all). A point is the segment `p..p`. Used by the
    /// detour planner ([`crate::detour`]) to keep a margin from a crate's
    /// corners.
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
        if self.contains(p) || self.contains(q) {
            return true;
        }
        self.edges.iter().any(|&(a, b)| {
            segments_touch(p, q, a, b)
                || point_near_segment(p, a, b, r)
                || point_near_segment(q, a, b, r)
                || point_near_segment(a, p, q, r)
                || point_near_segment(b, p, q, r)
        })
    }

    /// Whether the box of the footprint, grown by `r`, misses the box of the
    /// segment `p..q`: then the footprint is at least `r` away from it.
    fn out_of_reach(&self, p: P2, q: P2, r: i64) -> bool {
        (0..2).any(|k| {
            p[k].max(q[k]) < self.lo[k].saturating_sub(r)
                || p[k].min(q[k]) > self.hi[k].saturating_add(r)
        })
    }

    /// Whether the segment `p..q` touches the footprint or comes nearer than
    /// `r` to it.
    pub(crate) fn in_way(&self, p: P2, q: P2, r: i64) -> bool {
        !self.out_of_reach(p, q, r.max(0)) && {
            let gap = self.gap(p, q);
            gap == 0 || gap < r
        }
    }

    /// How far the closed segment `p..q` is from the footprint on the ground,
    /// in whole millimetres rounded down; 0 when it touches or enters it.
    #[must_use]
    pub fn gap(&self, p: P2, q: P2) -> i64 {
        if self.contains(p) || self.contains(q) {
            return 0;
        }
        self.edges
            .iter()
            .map(|&(a, b)| segments_dist2(p, q, a, b))
            .min()
            .map_or(i64::MAX, |d| clamp_mm(isqrt(d)))
    }

    /// The point of the footprint's outline nearest to `p`.
    fn nearest(&self, p: P2) -> Option<P2> {
        self.edges
            .iter()
            .map(|&(a, b)| nearest_on_segment(p, a, b).0)
            .min_by_key(|c| dist2(p, *c))
    }

    /// What stops the step `p..q` of a body that keeps `r` from the footprint
    /// (ADR-0015 amendment 26): a step that ends or passes nearer than `r`,
    /// and nearer than it starts. `None` for a body inside the footprint.
    fn crowds(&self, p: P2, q: P2, r: i64) -> Option<(Param, Shape)> {
        if r <= 0 || self.out_of_reach(p, q, r) || self.contains(p) {
            return None;
        }
        let here = self.gap(p, p);
        let there = self.gap(p, q);
        if there >= r || there >= here {
            return None;
        }
        // The side the step ends nearest to, and its corner when the nearest
        // point is one: a body goes round a corner as round a creature.
        let &(a, b) = self
            .edges
            .iter()
            .min_by_key(|&&(a, b)| point_segment_dist2(q, a, b))?;
        let (c, end) = nearest_on_segment(q, a, b);
        if self.head_on(p, q, r) {
            return None;
        }
        let shape = if end || orient(a, b, p) == 0 {
            Shape::Disc {
                centre: c,
                radius: r,
            }
        } else {
            Shape::Wall(a, b)
        };
        let t = Param::new(i128::from(here - r), i128::from(here - there));
        Some((t, shape))
    }

    /// Whether the step `p..e` ends head-on toward a face of the footprint
    /// (ADR-0015 amendment 34): it comes at the face more than along it, its
    /// end is nearest to the inside of the face, at least `r` from both ends
    /// of the face (the rim), and no part of the step comes nearer to the
    /// footprint than its end. Such a step is judged by the rim, not by the
    /// distance to the plane of the face, so the plane distance does not
    /// block it. A step that touches the footprint is stopped as ever.
    fn head_on(&self, p: P2, e: P2, r: i64) -> bool {
        let Some(&(a, b)) = self
            .edges
            .iter()
            .min_by_key(|&&(a, b)| point_segment_dist2(e, a, b))
        else {
            return false;
        };
        let rim = i128::from(r) * i128::from(r);
        if nearest_on_segment(e, a, b).1
            || dist2(e, a) < rim
            || dist2(e, b) < rim
            || self.gap(p, e) < self.gap(e, e)
        {
            return false;
        }
        let (along, step) = (sub(b, a), sub(e, p));
        cross(along, step).abs() > dot(along, step).abs()
    }

    /// Whether the footprint stops the straight step `p..q`: it touches it,
    /// and `p` is not already inside (the rule of one step, see the module
    /// docs).
    #[must_use]
    pub fn stops(&self, p: P2, q: P2) -> bool {
        self.stops_body(p, q, 0)
    }

    /// [`Footprint::stops`] for a body that keeps `room` from things: a gap
    /// beside a closed door narrower than the body belongs to the door.
    pub(crate) fn stops_body(&self, p: P2, q: P2, room: i64) -> bool {
        self.first_touch(p, q, room).is_some()
    }

    /// The gaps beside the door that a body keeping `room` does not fit
    /// through, at least those of [`DOOR_SLIT_MM`].
    fn shut_gaps(&self, room: i64) -> impl Iterator<Item = &(P2, P2)> {
        let widest = DOOR_SLIT_MM.max(2 * room) + SLIT_STEP_MM;
        self.seals
            .iter()
            .filter(move |(a, b)| dist2(*a, *b) <= i128::from(widest) * i128::from(widest))
    }

    /// Distinct outline and inner edges (solid triangles and thin faces).
    #[must_use]
    pub fn edge_count(&self) -> usize {
        self.edges.len()
    }

    /// The first edge the step `p..q` touches, with the parameter of the
    /// touch; `None` when the footprint does not block the step (it is
    /// missed, or `p` is already inside).
    fn first_touch(&self, p: P2, q: P2, room: i64) -> Option<(Param, (P2, P2))> {
        let (slo, shi) = (
            [p[0].min(q[0]), p[1].min(q[1])],
            [p[0].max(q[0]), p[1].max(q[1])],
        );
        // The slits reach at most this far beyond the footprint's box.
        let m = if self.seals.is_empty() {
            0
        } else {
            DOOR_GAP_MM + SLIT_STEP_MM
        };
        if shi[0] < self.lo[0] - m
            || slo[0] > self.hi[0] + m
            || shi[1] < self.lo[1] - m
            || slo[1] > self.hi[1] + m
        {
            return None;
        }
        if self.contains(p) || self.shut_gaps(room).any(|&(a, b)| on_segment(a, b, p)) {
            return None;
        }
        let mut best: Option<(Param, (P2, P2))> = None;
        for &(a, b) in self.edges.iter().chain(self.shut_gaps(room)) {
            if segments_touch(p, q, a, b) {
                let t = wall_param(p, q, a, b);
                if best.is_none_or(|(c, _)| t.cmp(c) == Ordering::Less) {
                    best = Some((t, (a, b)));
                }
            }
        }
        if best.is_none() && self.contains(q) {
            // Unreachable for exact arithmetic (entering needs an edge);
            // kept so that no step can end inside.
            let e = self.edges.first().copied()?;
            return Some((Param::ONE, e));
        }
        best
    }
}

/// What reading the walkmeshes of an area's doors and placeables found
/// (counts only).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BlockingReport {
    /// Doors of the area.
    pub doors: usize,
    /// Doors whose closed walkmesh (`<model>0.dwk`) was read.
    pub doors_with_mesh: usize,
    /// Doors with no model, no walkmesh, or one that does not parse.
    pub doors_without_mesh: usize,
    /// Door walkmesh faces read.
    pub door_faces: usize,
    /// Of those, solid faces.
    pub door_faces_solid: usize,
    /// Doors with a footprint.
    pub door_footprints: usize,
    /// Doors with a slit beside them closed ([`Footprint::seal`]).
    pub doors_sealed: usize,
    /// Placeables of the area.
    pub placeables: usize,
    /// Placeables whose walkmesh (`<model>.pwk`) was read.
    pub placeables_with_mesh: usize,
    /// Placeables with no model, no walkmesh, or one that does not parse.
    pub placeables_without_mesh: usize,
    /// Placeable walkmesh faces read.
    pub placeable_faces: usize,
    /// Of those, solid faces.
    pub placeable_faces_solid: usize,
    /// Placeables with a footprint.
    pub placeable_footprints: usize,
    /// Faces whose material `surfacemat.2da` has no walk flag for (counted
    /// solid).
    pub unknown_material: usize,
    /// Faces that are walkable by their material (not solid).
    pub walkable_faces: usize,
    /// Distinct edges over all footprints.
    pub edges: usize,
}

impl BlockingReport {
    /// Picks the solid triangles of one placed walkmesh, counting. `faces`
    /// yields `(material, triangle)` in the object's world space.
    pub fn solid_triangles(
        &mut self,
        kind: BlockerKind,
        surface: &SurfaceTable,
        faces: impl Iterator<Item = (u32, [[i32; 3]; 3])>,
    ) -> Vec<[[i32; 3]; 3]> {
        let mut out = Vec::new();
        for (material, tri) in faces {
            match kind {
                BlockerKind::Door => self.door_faces += 1,
                _ => self.placeable_faces += 1,
            }
            match surface.walkable(material) {
                Some(true) => {
                    self.walkable_faces += 1;
                    continue;
                }
                Some(false) => {}
                None => self.unknown_material += 1,
            }
            match kind {
                BlockerKind::Door => self.door_faces_solid += 1,
                _ => self.placeable_faces_solid += 1,
            }
            out.push(tri);
        }
        out
    }
}

/// The footprints of an area's doors and placeables, built once at module
/// load and shared between clones of a world.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BlockingIndex {
    footprints: Vec<Footprint>,
}

impl BlockingIndex {
    /// An index with no footprints.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a footprint (in the order the module lists its objects).
    pub fn add(&mut self, footprint: Footprint) {
        self.footprints.push(footprint);
    }

    /// The footprints, in the order they were added.
    #[must_use]
    pub fn footprints(&self) -> &[Footprint] {
        &self.footprints
    }

    /// Number of footprints.
    #[must_use]
    pub fn len(&self) -> usize {
        self.footprints.len()
    }

    /// No footprints.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.footprints.is_empty()
    }

    /// Number of distinct edges over all footprints.
    #[must_use]
    pub fn edge_count(&self) -> usize {
        self.footprints.iter().map(Footprint::edge_count).sum()
    }
}

// ---- creature bodies ---------------------------------------------------------

/// A creature's disc on the ground.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Body {
    /// The creature.
    pub id: EntityId,
    /// Its centre.
    pub at: P2,
    /// Its radius (mm), above 0.
    pub radius: i64,
}

/// A creature's blocking radius from `appearance.2da`, in millimetres: the
/// creature personal space (`creperspace`), else the personal space
/// (`perspace`), else the hit radius (`hitradius`); the first column the row
/// has a positive value in, however large (ADR-0015 amendment 33). `0` (no
/// body) when the appearance has no row or none of the columns is set.
#[must_use]
pub fn body_radius_mm(rules: &cotoroid_rules::RulesTables, appearance: i32) -> i64 {
    let Some(row) = cotoroid_rules::AppearanceId::from_cell(appearance)
        .and_then(|id| rules.appearances.get(id))
    else {
        return 0;
    };
    [
        row.creature_per_space_x1000,
        row.per_space_x1000,
        row.hit_radius_x1000,
    ]
    .into_iter()
    .flatten()
    .find(|v| *v > 0)
    .map_or(0, i64::from)
}

// ---- hits and the gate -------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shape {
    Wall(P2, P2),
    Disc { centre: P2, radius: i64 },
}

/// How near the centres of two bodies may come (mm): the sum of their radii
/// and [`BODY_GAP_MM`] (observed in the original game).
#[must_use]
pub fn bodies_apart(a: i64, b: i64) -> i64 {
    a + b + BODY_GAP_MM
}

/// What stopped a step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hit {
    /// The blocking door, placeable or creature.
    pub by: EntityId,
    /// Its kind.
    pub kind: BlockerKind,
    /// The step leads into it: it touches it, or the body does and goes on to
    /// within [`CONTACT_ROOMS`] times its room. Walking into a closed door
    /// opens it; passing beside one does not.
    pub contact: bool,
    shape: Shape,
}

/// The blockers a mover sees for one step: the footprints that are active
/// (closed doors, placeables that exist) and the creature bodies. Cheap to
/// build; the movement phase makes one per moving entity.
#[derive(Debug, Clone, Copy)]
pub struct Blockers<'a> {
    index: &'a BlockingIndex,
    active: &'a [bool],
    bodies: &'a [Body],
    mover: EntityId,
    mover_radius: i64,
    /// What the mover keeps from the sides of placeables and closed doors
    /// (ADR-0015 amendment 26); 0: only its centre is stopped.
    room: i64,
    /// The mover squeezes past the placeables: only its centre is stopped.
    squeezes: bool,
    handed: i8,
    /// Party members the mover may walk through (ADR-0015 amendment 7):
    /// the leader's party and whether its walk is stalled.
    party: &'a [EntityId],
    stalled: bool,
}

impl<'a> Blockers<'a> {
    /// The blockers of `mover`. `active[i]` says whether footprint `i` of
    /// `index` blocks now; `bodies` are sorted by handle and may include the
    /// mover (its radius is read from there, and it never blocks itself).
    #[must_use]
    pub fn new(
        index: &'a BlockingIndex,
        active: &'a [bool],
        bodies: &'a [Body],
        mover: EntityId,
    ) -> Self {
        let mover_radius = bodies
            .binary_search_by_key(&mover, |b| b.id)
            .map_or(0, |i| bodies[i].radius);
        Self {
            index,
            active,
            bodies,
            mover,
            mover_radius,
            room: 0,
            squeezes: false,
            handed: 0,
            party: &[],
            stalled: false,
        }
    }

    /// The same blockers for a mover that keeps `room` from the sides of
    /// placeables and closed doors (ADR-0015 amendment 26).
    #[must_use]
    pub fn with_room(mut self, room: i64) -> Self {
        self.room = room.max(0);
        self
    }

    /// The same blockers for a step of a path to `next` from `from`, where the
    /// body may not fit (ADR-0015 amendment 26): its way leads into a
    /// placeable while it stands nearer than its room to one (put down in a
    /// nook, or in a gap it squeezes through), or it has not got on for
    /// [`SQUEEZE_TICKS`] (`stalled`). Placeables then stop its centre only, as
    /// before the amendment, so nothing that was reached is cut off.
    #[must_use]
    pub fn squeezing(mut self, from: Position, next: Option<Position>, stalled: u32) -> Self {
        let p = [from.x_mm, from.y_mm];
        let crates = || {
            self.active_footprints()
                .filter(|f| f.kind == BlockerKind::Placeable)
        };
        self.squeezes = self.room > 0
            && (stalled >= SQUEEZE_TICKS
                || crates().any(|f| f.in_way(p, p, self.room - CRAMPED_MM))
                    && next.is_some_and(|n| crates().any(|f| f.stops(p, [n.x_mm, n.y_mm]))));
        self
    }

    /// What the mover keeps from `f` (mm).
    fn room_from(&self, f: &Footprint) -> i64 {
        if self.squeezes && f.kind == BlockerKind::Placeable {
            0
        } else {
            self.room
        }
    }

    /// What the mover keeps from placeables and closed doors (mm).
    #[must_use]
    pub fn room(&self) -> i64 {
        self.room
    }

    /// The footprints that block now.
    fn active_footprints(&self) -> impl Iterator<Item = &'a Footprint> + '_ {
        self.index
            .footprints
            .iter()
            .enumerate()
            .filter(|(i, _)| self.is_active(*i))
            .map(|(_, f)| f)
    }

    /// The same blockers with the handedness the mover has committed to
    /// (see [`Blockers::slide_vector`]).
    #[must_use]
    pub fn with_handed(mut self, handed: i8) -> Self {
        self.handed = handed;
        self
    }

    /// The same blockers for the **party leader** (ADR-0015 amendments 7 and 9): the
    /// bodies of `party` (its party and every creature not hostile to it) do not hold it once its walk has been stalled for
    /// [`PARTY_YIELD_TICKS`] (`stalled`), nor while it overlaps one, so it
    /// walks through an idle follower that stands in its way instead of
    /// waiting for a spot that never opens.
    #[must_use]
    pub fn with_party_pass(mut self, party: &'a [EntityId], stalled: bool) -> Self {
        self.party = party;
        self.stalled = stalled;
        self
    }

    /// Whether `body` is a party member the mover walks through now when it
    /// stands at `p`.
    fn passes_through(&self, body: &Body, p: [i64; 2]) -> bool {
        if !self.party.contains(&body.id) {
            return false;
        }
        let radius = bodies_apart(self.mover_radius, body.radius);
        self.stalled || dist2(p, body.at) < i128::from(radius) * i128::from(radius)
    }

    /// Whether the mover walks through the creature `id` once its walk has
    /// been held long enough (ADR-0015 amendments 7, 9 and 28).
    pub(crate) fn will_pass(&self, id: EntityId) -> bool {
        self.party.contains(&id)
    }

    /// The other bodies: where each stands and how near the mover may come.
    pub(crate) fn others(&self) -> impl Iterator<Item = (P2, i64)> + '_ {
        let radius = self.mover_radius;
        self.bodies
            .iter()
            .filter(move |b| radius > 0 && b.id != self.mover && b.radius > 0)
            .map(move |b| (b.at, bodies_apart(radius, b.radius)))
    }

    /// The handedness the mover has committed to, `0` for none.
    #[must_use]
    pub fn handed(&self) -> i8 {
        self.handed
    }

    /// The mover's body radius (mm), `0` for none.
    #[must_use]
    pub fn mover_radius(&self) -> i64 {
        self.mover_radius
    }

    fn is_active(&self, i: usize) -> bool {
        self.active.get(i).copied().unwrap_or(false)
    }

    /// Whether the segment `from..to` keeps at least `r` millimetres from
    /// every active **placeable** footprint. Closed doors are not looked at
    /// (walking into one opens it or runs its blocked script), nor are
    /// creatures. A point is the segment `from..from`.
    #[must_use]
    pub fn clear_of_placeables(&self, from: Position, to: Position, r: i64) -> bool {
        let (p, q) = ([from.x_mm, from.y_mm], [to.x_mm, to.y_mm]);
        !self.index.footprints.iter().enumerate().any(|(i, f)| {
            f.kind == BlockerKind::Placeable && self.is_active(i) && f.near_segment(p, q, r)
        })
    }

    /// The active footprints that stand in the way of a walk from `start` to
    /// `goal`, each with the room the whole walk can keep from it (ADR-0015
    /// amendment 26): the mover's, or less where the start or the goal itself
    /// lies nearer. Left out are a footprint that holds the start (the mover
    /// walks out of it) or the goal (it is what the walk leads to), and the
    /// closed doors `corners` leads into (they open, or the walk ends there).
    pub(crate) fn obstacles(
        &self,
        start: Position,
        corners: &[Position],
    ) -> Vec<(&'a Footprint, i64)> {
        let Some(goal) = corners.last() else {
            return Vec::new();
        };
        let (p, q) = ([start.x_mm, start.y_mm], [goal.x_mm, goal.y_mm]);
        self.active_footprints()
            .filter(|f| !f.contains(p) && !f.contains(q))
            .filter(|f| {
                let mut from = p;
                f.kind != BlockerKind::Door
                    || corners.iter().all(|c| {
                        let to = [c.x_mm, c.y_mm];
                        let free = !f.stops_body(from, to, self.room);
                        from = to;
                        free
                    })
            })
            .map(|f| (f, self.room.min(f.gap(p, p)).min(f.gap(q, q))))
            .collect()
    }

    /// The footprints that hold `start` or `goal`: left out of
    /// [`Blockers::obstacles`], and no ground for the walk in between.
    pub(crate) fn holding(&self, start: Position, goal: Position) -> Vec<&'a Footprint> {
        self.active_footprints()
            .filter(|f| [start, goal].iter().any(|p| f.contains([p.x_mm, p.y_mm])))
            .collect()
    }

    /// Whether the straight way `from..to` touches no placeable, leaving out
    /// one that holds either end.
    pub(crate) fn open_way(&self, from: Position, to: Position) -> bool {
        let (p, q) = ([from.x_mm, from.y_mm], [to.x_mm, to.y_mm]);
        self.active_footprints()
            .filter(|f| f.kind == BlockerKind::Placeable && !f.contains(p) && !f.contains(q))
            .all(|f| !f.in_way(p, q, 0))
    }

    /// Whether any placeable footprint is active.
    #[must_use]
    pub fn has_active_placeables(&self) -> bool {
        self.index
            .footprints
            .iter()
            .enumerate()
            .any(|(i, f)| f.kind == BlockerKind::Placeable && self.is_active(i))
    }

    /// The blocker that stops the step `from -> to`, the first met along it
    /// (footprints before bodies on ties, then by their order).
    #[must_use]
    pub fn hit(&self, from: Position, to: Position) -> Option<Hit> {
        self.hit_toward(from, to, None)
    }

    /// [`Blockers::hit`] for a step of a path whose next corner is `next`.
    /// The body keeps its room from a footprint, or as much as the straight
    /// way to the corner does when that leads past it through a narrower gap:
    /// a path goes on where the body does not fit. A footprint the way leads
    /// into keeps the whole room.
    #[must_use]
    pub fn hit_toward(&self, from: Position, to: Position, next: Option<Position>) -> Option<Hit> {
        let (p, q) = ([from.x_mm, from.y_mm], [to.x_mm, to.y_mm]);
        let next = next.map(|n| [n.x_mm, n.y_mm]);
        let mut best: Option<(Param, Hit)> = None;
        let mut consider = |t: Param, hit: Hit| {
            if best.is_none_or(|(c, _)| t.cmp(c) == Ordering::Less) {
                best = Some((t, hit));
            }
        };
        for (i, f) in self.index.footprints.iter().enumerate() {
            if !self.is_active(i) {
                continue;
            }
            if let Some((t, (a, b))) = f.first_touch(p, q, self.room) {
                consider(
                    t,
                    Hit {
                        by: f.entity,
                        kind: f.kind,
                        contact: true,
                        shape: Shape::Wall(a, b),
                    },
                );
            } else if let Some((t, shape)) = f.crowds(p, q, self.room_from(f))
                && next.is_none_or(|n| {
                    f.stops_body(p, n, self.room)
                        || f.crowds(p, q, f.gap(p, n) - LINE_SLACK_MM).is_some()
                })
            {
                consider(
                    t,
                    Hit {
                        by: f.entity,
                        kind: f.kind,
                        contact: self.leads_into(f, p, next.unwrap_or(q)),
                        shape,
                    },
                );
            }
        }
        if self.mover_radius > 0 {
            for body in self.bodies {
                if body.id == self.mover || body.radius <= 0 {
                    continue;
                }
                if self.passes_through(body, p) {
                    continue;
                }
                let radius = bodies_apart(self.mover_radius, body.radius);
                if let Some(t) = disc_touch(p, q, body.at, radius) {
                    consider(
                        t,
                        Hit {
                            by: body.id,
                            kind: BlockerKind::Creature,
                            contact: true,
                            shape: Shape::Disc {
                                centre: body.at,
                                radius,
                            },
                        },
                    );
                }
            }
        }
        best.map(|(_, h)| h)
    }

    /// Whether the way from `p` through `q` runs into `f` within
    /// [`CONTACT_ROOMS`] times the mover's room.
    fn leads_into(&self, f: &Footprint, p: P2, q: P2) -> bool {
        let d = sub(q, p);
        let len = isqrt(dot(d, d));
        if len == 0 {
            return false;
        }
        let reach = i128::from(self.room) * CONTACT_ROOMS;
        let at = |k: usize| p[k] + clamp_mm((d[k] * reach).div_euclid(len));
        f.stops_body(p, [at(0), at(1)], self.room)
    }

    /// The point near `at` that keeps the mover's room from the edges of the
    /// floor, the placeables and the closed doors: `at` itself when it does,
    /// else `at` pushed off them one after the other. `None` when that does
    /// not end in a clear place, or when `at` lies in a footprint. A door
    /// within `door` of `at` is the place walked to and does not count.
    #[must_use]
    pub fn clear_point(
        &self,
        mesh: &AreaWalkmesh,
        at: Position,
        room: i64,
        door: i64,
    ) -> Option<Position> {
        let start = [at.x_mm, at.y_mm];
        let near: Vec<&Footprint> = self
            .active_footprints()
            .filter(|f| !f.out_of_reach(start, start, room.saturating_mul(3)))
            .filter(|f| f.kind != BlockerKind::Door || f.gap(start, start) >= door)
            .collect();
        let mut at = at;
        for _ in 0..8 {
            let p = mesh.clear_of_walls(to_mm3(at), room).map(from_mm3)?;
            let c = [p.x_mm, p.y_mm];
            let Some((gap, f)) = near
                .iter()
                .map(|f| (f.gap(c, c), f))
                .filter(|(g, _)| *g < room)
                .min_by_key(|(g, _)| *g)
            else {
                return near.iter().all(|f| !f.stops(start, c)).then_some(p);
            };
            let n = f.nearest(c)?;
            let off = sub(c, n);
            let len = isqrt(dot(off, off));
            if gap == 0 || len == 0 {
                return None;
            }
            let push = |k: usize| {
                let d = off[k] * i128::from(room + 2);
                n[k] + clamp_mm(div_round(d, len, d > 0)) - c[k]
            };
            let r = mesh.resolve_step(to_mm3(p), push(0), push(1))?;
            if r.blocks != 0 {
                return None;
            }
            at = from_mm3(r.end);
        }
        None
    }

    /// Whether the mover can stand at `at` with its room from the edges of the
    /// floor, the placeables and the closed doors.
    pub(crate) fn stands_clear(&self, mesh: &AreaWalkmesh, at: Position) -> bool {
        let p = [at.x_mm, at.y_mm];
        self.active_footprints().all(|f| !f.in_way(p, p, self.room))
            && (self.room == 0 || mesh.wall_gap(to_mm3(at), self.room) >= self.room)
    }

    /// The blocker a mover standing at `at` would be inside, if any: used
    /// to choose a goal that can be reached (a follower's standing point).
    #[must_use]
    pub fn blocker_at(&self, at: Position) -> Option<Hit> {
        let p = [at.x_mm, at.y_mm];
        for (i, f) in self.index.footprints.iter().enumerate() {
            if self.is_active(i) && f.contains(p) {
                return Some(Hit {
                    by: f.entity,
                    kind: f.kind,
                    contact: true,
                    shape: Shape::Wall(p, p),
                });
            }
        }
        if self.mover_radius > 0 {
            for body in self.bodies {
                if body.id == self.mover || body.radius <= 0 {
                    continue;
                }
                let radius = bodies_apart(self.mover_radius, body.radius);
                if dist2(p, body.at) < i128::from(radius) * i128::from(radius) {
                    return Some(Hit {
                        by: body.id,
                        kind: BlockerKind::Creature,
                        contact: true,
                        shape: Shape::Disc {
                            centre: body.at,
                            radius,
                        },
                    });
                }
            }
        }
        None
    }

    /// Whether `hit` is a creature that keeps the mover off the point `at`.
    pub(crate) fn stands_on(&self, hit: &Hit, at: Position) -> bool {
        let Shape::Disc { centre, radius } = hit.shape else {
            return false;
        };
        hit.kind == BlockerKind::Creature
            && dist2(centre, [at.x_mm, at.y_mm]) < i128::from(radius) * i128::from(radius)
    }

    /// The slide of the `desired` step `(dx, dy)` along the blocker `hit`:
    /// its component along a wall's edge, or along the tangent of a disc.
    /// Rounded so the result never moves toward the blocker. `None` when
    /// there is no way along it (the mover stands on the wall's line, or the
    /// component is zero).
    ///
    /// With `around` (a path follower, which has somewhere to go) the slide
    /// is never shorter than half the desired step, and it keeps a
    /// **handedness**: `+1` keeps the blocker on the mover's left (a
    /// counter-clockwise turn about a disc), `-1` on its right. A slide of
    /// at least half the step goes the way it leans and sets the
    /// handedness; a shorter one (a step nearly or exactly at the blocker)
    /// keeps the handedness the follower already has, else the one it leans
    /// to, else `+1`. Keeping it is what stops a follower from turning back
    /// and forth in front of a box. A steer (`around` false) pushed straight
    /// at a blocker stops, as it does at a wall of the walkmesh.
    #[must_use]
    pub fn slide_vector(
        &self,
        hit: &Hit,
        from: Position,
        desired: (i64, i64),
        around: bool,
    ) -> Option<Slide> {
        self.slide_vector_on(hit, from, desired, around, None)
    }

    /// [`Blockers::slide_vector`] with the side of a follower's slide
    /// fixed: `Some(h)` (`+1` or `-1`) slides with that handedness even when
    /// the step leans the other way, by half the step at least; `None` is
    /// the follower's own choice. Ignored without `around`.
    #[must_use]
    pub fn slide_vector_on(
        &self,
        hit: &Hit,
        from: Position,
        (dx, dy): (i64, i64),
        around: bool,
        side: Option<i8>,
    ) -> Option<Slide> {
        let side_forced = side.filter(|_| around);
        let p = [from.x_mm, from.y_mm];
        let d = [i128::from(dx), i128::from(dy)];
        let half = (isqrt(dot(d, d)) + 1) / 2;
        match hit.shape {
            Shape::Wall(a, b) => {
                let e = sub(b, a);
                let ee = dot(e, e);
                if ee == 0 {
                    return None;
                }
                let side = orient(a, b, p).signum();
                if side == 0 {
                    return None;
                }
                let en = isqrt(ee).max(1);
                let k = dot(d, e);
                // Each component is rounded so that side * cross(e, s) >= 0
                // (away from, or along, the wall).
                let sy_up = side * e[0] > 0;
                let sx_up = -side * e[1] > 0;
                // Travelling along +e with the mover on side `side` keeps the
                // wall on the mover's left when `side` is -1.
                let lean = if k > 0 {
                    -side
                } else if k < 0 {
                    side
                } else {
                    0
                };
                let against = side_forced.is_some_and(|s| i128::from(s) != lean);
                let (sx, sy, handed) = if around && (k.abs() / en < half || against) {
                    let h = side_forced.unwrap_or(match (self.handed, lean) {
                        (0, 0) => 1,
                        (0, l) => i8::try_from(l).unwrap_or(1),
                        (h, _) => h,
                    });
                    let toward = -i128::from(h) * side;
                    (
                        div_round(e[0] * toward * half, en, sx_up),
                        div_round(e[1] * toward * half, en, sy_up),
                        h,
                    )
                } else {
                    (
                        div_round(e[0] * k, ee, sx_up),
                        div_round(e[1] * k, ee, sy_up),
                        if around {
                            i8::try_from(lean).unwrap_or(0)
                        } else {
                            0
                        },
                    )
                };
                let vector = (clamp_mm(sx), clamp_mm(sy));
                (vector != (0, 0)).then_some(Slide { vector, handed })
            }
            Shape::Disc { centre, .. } => {
                let r = sub(p, centre);
                let tangent = [-r[1], r[0]];
                let tn = isqrt(dot(tangent, tangent));
                if tn == 0 {
                    return None;
                }
                let along = dot(d, tangent);
                let mut length = along.abs() / tn;
                let mut sign: i8 = if along >= 0 { 1 } else { -1 };
                let mut handed = 0;
                if around {
                    if let Some(s) = side_forced {
                        if sign != s || length < half {
                            length = if sign == s { length.max(half) } else { half };
                            sign = s;
                        }
                    } else if length < half {
                        length = half;
                        sign = match (self.handed, along.signum()) {
                            (0, 0) => 1,
                            (0, l) => i8::try_from(l).unwrap_or(1),
                            (h, _) => h,
                        };
                    }
                    handed = sign;
                }
                let t = if sign >= 0 {
                    tangent
                } else {
                    [-tangent[0], -tangent[1]]
                };
                // Round each component toward growing `r . s`.
                let sx = div_round(t[0] * length, tn, r[0] > 0);
                let sy = div_round(t[1] * length, tn, r[1] > 0);
                let vector = (clamp_mm(sx), clamp_mm(sy));
                (vector != (0, 0)).then_some(Slide { vector, handed })
            }
        }
    }

    /// The position after sliding the `desired` step along `hit`: the slide
    /// vector resolved on the walkmesh and tested against every blocker, with
    /// the handedness it used (`0` for a steer). `None` when the slide does
    /// not move the mover or is itself blocked.
    ///
    /// A path follower (`around`) goes round the blocker on the side that
    /// has room (ADR-0015 amendment 5): it starts on the side it leans or
    /// has committed to unless only the other side has room to pass
    /// ([`Blockers::side_has_room`]), and if the slide on that side gives no
    /// step it tries the other side in the same tick, provided that side has
    /// room. A blocker with no room on either side (a door across a lane, a
    /// creature in a lane too narrow to pass) holds the follower as before.
    #[must_use]
    pub fn slide(
        &self,
        mesh: &AreaWalkmesh,
        from: Position,
        hit: &Hit,
        desired: (i64, i64),
        around: bool,
    ) -> Option<(Position, i8)> {
        if !around {
            let slide = self.slide_vector(hit, from, desired, false)?;
            return self.slide_along(mesh, from, slide);
        }
        // The side the follower would take.
        let own = self.slide_vector(hit, from, desired, true);
        let first = own.map_or(
            match self.handed {
                0 => 1,
                h => h,
            },
            |s| s.handed,
        );
        let room = |side: i8| self.side_has_room(mesh, hit, from, desired, side);
        let first = if first != 0 && !room(first) && room(-first) {
            -first
        } else {
            first
        };
        for (n, side) in [first, -first].into_iter().enumerate() {
            if n == 1 && !room(side) {
                break;
            }
            let slide = if own.is_some_and(|s| s.handed == side) {
                own
            } else {
                self.slide_vector_on(hit, from, desired, true, Some(side))
            };
            if let Some(found) = slide.and_then(|s| self.slide_along(mesh, from, s)) {
                return Some(found);
            }
        }
        None
    }

    /// One slide vector resolved on the walkmesh and tested again.
    fn slide_along(
        &self,
        mesh: &AreaWalkmesh,
        from: Position,
        slide: Slide,
    ) -> Option<(Position, i8)> {
        let r = mesh.resolve_step(to_mm3(from), slide.vector.0, slide.vector.1)?;
        let to = from_mm3(r.end);
        if to.x_mm == from.x_mm && to.y_mm == from.y_mm {
            return None;
        }
        self.hit(from, to).is_none().then_some((to, slide.handed))
    }

    /// Whether a follower can go round the blocker `hit` on the side `side`
    /// (`+1`: the blocker stays on its left, as a counter-clockwise turn
    /// about a creature).
    ///
    /// * *A creature* (disc): the point at `R + SIDE_CLEARANCE_MM` from the
    ///   creature's centre, at a right angle to the step on that side, is
    ///   reached from the centre by a free step on the walkmesh and lies
    ///   clear of every blocker.
    /// * *A wall* (a door or placeable edge): the follower, sliding along it
    ///   on that side from where it stands, can pass the wall's end and go
    ///   `SIDE_CLEARANCE_MM` beyond it: a free step on the walkmesh, ending
    ///   clear of every blocker.
    ///
    /// `true` where nothing is known (a step or wall of no length, a mover
    /// on the wall's line, a creature's centre off the walkmesh), so the
    /// follower's own choice stands.
    #[must_use]
    pub fn side_has_room(
        &self,
        mesh: &AreaWalkmesh,
        hit: &Hit,
        from: Position,
        (dx, dy): (i64, i64),
        side: i8,
    ) -> bool {
        let s = i128::from(side.signum());
        match hit.shape {
            Shape::Disc { centre, radius } => {
                let len = isqrt(i128::from(dx) * i128::from(dx) + i128::from(dy) * i128::from(dy));
                if len == 0 {
                    return true;
                }
                // The step turned a quarter clockwise points to the side the
                // creature is passed on when it is on the follower's left.
                let reach = i128::from(radius) + SIDE_CLEARANCE_MM;
                let v = (
                    clamp_mm(div_round(i128::from(dy) * s * reach, len, false)),
                    clamp_mm(div_round(-i128::from(dx) * s * reach, len, false)),
                );
                let start = Position::new(centre[0], centre[1], from.z_mm);
                self.free_run(mesh, start, v).unwrap_or(true)
            }
            Shape::Wall(a, b) => {
                let p = [from.x_mm, from.y_mm];
                let e = sub(b, a);
                let en = isqrt(dot(e, e));
                let wall_side = orient(a, b, p).signum();
                if en == 0 || wall_side == 0 {
                    return true;
                }
                // The slide runs along `+e` when the wall is on the left of
                // the follower on the `+e` side of it (`slide_vector`).
                let toward = -s * wall_side;
                let (end, u) = if toward > 0 {
                    (b, e)
                } else {
                    (a, [-e[0], -e[1]])
                };
                let to_end = dot(sub(end, p), u).div_euclid(en).max(0);
                let travel = to_end + SIDE_CLEARANCE_MM;
                let v = (
                    clamp_mm(div_round(u[0] * travel, en, false)),
                    clamp_mm(div_round(u[1] * travel, en, false)),
                );
                self.free_run(mesh, from, v).unwrap_or(true)
            }
        }
    }

    /// Whether the straight step `v` from `start` is free on the walkmesh,
    /// ends exactly at `start + v` and ends clear of every blocker; `None`
    /// when `start` is off the walkmesh.
    fn free_run(&self, mesh: &AreaWalkmesh, start: Position, v: (i64, i64)) -> Option<bool> {
        let r = mesh.resolve_step(to_mm3(start), v.0, v.1)?;
        let end = from_mm3(r.end);
        let want = Position::new(start.x_mm + v.0, start.y_mm + v.1, end.z_mm);
        Some(r.blocks == 0 && end == want && self.blocker_at(want).is_none())
    }
}

/// A slide along a blocker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slide {
    /// The step.
    pub vector: (i64, i64),
    /// The handedness used (`+1` blocker on the left, `-1` on the right, `0`
    /// for a steer); see [`Blockers::slide_vector`].
    pub handed: i8,
}

/// Whether the step `p..q` is stopped by the disc of `radius` around `c`,
/// and where (see the module docs).
fn disc_touch(p: P2, q: P2, c: P2, radius: i64) -> Option<Param> {
    let r2 = i128::from(radius) * i128::from(radius);
    let dp = dist2(p, c);
    if dp < r2 {
        // Starting inside: only a step that gets nearer the centre is held.
        return (dist2(q, c) < dp).then_some(Param::ZERO);
    }
    let v = sub(q, p);
    let vv = dot(v, v);
    if vv == 0 {
        return None;
    }
    let w = sub(c, p);
    let k = dot(w, v);
    if k <= 0 {
        return None;
    }
    if k >= vv {
        return (dist2(q, c) < r2).then_some(Param::ONE);
    }
    let cr = cross(w, v);
    (cr * cr < r2 * vv).then(|| Param::new(k, vv))
}

// ---- one steer step ----------------------------------------------------------

/// How a blocked step ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepFate {
    /// Nothing blocked the step.
    Free,
    /// The step slid along the blocker.
    Slid(Hit),
    /// The step could not move; the mover stays.
    Held(Hit),
}

/// Resolves one steering step on the walkmesh and against the blockers: the
/// walkmesh rule first (ADR-0015 decision 4), then, if a blocker stops the
/// result, a slide along it, else the mover stays. Returns the end position,
/// the walkmesh's own block count of a free step, and the fate. `None` when
/// `from` is off the walkable mesh.
#[must_use]
pub fn resolve_steer(
    mesh: &AreaWalkmesh,
    gate: &Blockers<'_>,
    from: Position,
    step: (i64, i64),
) -> Option<(Position, u8, StepFate)> {
    let r = mesh.resolve_step(to_mm3(from), step.0, step.1)?;
    let end = from_mm3(r.end);
    let Some(hit) = gate.hit(from, end) else {
        return Some((end, r.blocks, StepFate::Free));
    };
    match gate.slide(mesh, from, &hit, step, false) {
        Some((to, _)) => Some((to, 0, StepFate::Slid(hit))),
        None => Some((from, 2, StepFate::Held(hit))),
    }
}

// ---- counters ----------------------------------------------------------------

/// Blocking counters of a world (not hashed).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BlockingStats {
    /// Steps tested against blockers.
    pub steps_tested: u64,
    /// Steps stopped, by blocker kind (door, placeable, creature).
    pub blocked: [u64; 3],
    /// Of those, steps that slid along the blocker.
    pub slid: [u64; 3],
    /// Of those, steps that could not move.
    pub held: [u64; 3],
    /// Path followers whose path ended unreached after [`GIVE_UP_TICKS`].
    pub path_give_ups: u64,
    /// Closed doors opened because a mover walked into them (ADR-0015
    /// amendment 4).
    pub auto_opens: u64,
    /// Ticks a blocked path follower made no progress.
    pub path_wait_ticks: u64,
    /// Steer steps that ended with the mover held.
    pub steer_held: u64,
    /// Most creature bodies in play at once.
    pub max_bodies: usize,
    /// Steps a path-following leader took through a party member (ADR-0015
    /// amendment 7). A counter only; not saved.
    #[serde(skip)]
    pub party_passes: u64,
    /// Ticks a path-following leader's pass was on for a creature outside its
    /// party that is not hostile to it (ADR-0015 amendment 9). A counter
    /// only; not saved.
    #[serde(skip)]
    pub npc_passes: u64,
    /// Ticks the pass of a companion that follows was on (ADR-0015
    /// amendment 28). A counter only; not saved.
    #[serde(skip)]
    pub follower_passes: u64,
    /// Followers that rejoined the leader after their walk gave up against a
    /// door (ADR-0015 amendment 8). A counter only; not saved.
    #[serde(skip)]
    pub party_rejoins: u64,
    /// Plans that lead round creatures, when the walk starts and when one
    /// holds it (ADR-0015 amendment 32). Counters only, as the next two; not
    /// saved.
    #[serde(skip)]
    pub body_detours: u64,
    /// Standing creatures pushed aside.
    #[serde(skip)]
    pub pushes: u64,
    /// Walks that ended because creatures held them.
    #[serde(skip)]
    pub bumped_out: u64,
}

impl BlockingStats {
    /// Counts a blocked step.
    pub fn record(&mut self, hit: &Hit, slid: bool) {
        let k = hit.kind.slot();
        self.blocked[k] += 1;
        if slid {
            self.slid[k] += 1;
        } else {
            self.held[k] += 1;
        }
    }

    /// Total blocked steps.
    #[must_use]
    pub fn blocked_total(&self) -> u64 {
        self.blocked.iter().sum()
    }
}

/// The world's blocking state: the shared footprints and the counters.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct BlockingState {
    /// Built from the module's geometry at load and again on restore
    /// (ADR-0031 amendment 29), so not saved.
    #[serde(skip)]
    pub(crate) index: Option<std::sync::Arc<BlockingIndex>>,
    pub(crate) stats: BlockingStats,
    /// The last closed door that stopped a mover (`GetBlockingDoor`), by
    /// mover. Left out of a save while empty.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub(crate) last_door: std::collections::BTreeMap<EntityId, EntityId>,
    /// The last creature that stopped a mover (`GetBlockingCreature`), by
    /// mover. Left out of a save while empty.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub(crate) last_creature: std::collections::BTreeMap<EntityId, EntityId>,
    /// The creatures the party leader is walking through now (ADR-0015
    /// amendment 10): presentation only, not read by any rule. A pass goes on
    /// while the bodies overlap, so it cannot be told from the places alone,
    /// and the snapshot shows it: it is saved (amendment 29), left out while
    /// empty.
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub(crate) passing: std::collections::BTreeSet<EntityId>,
}

impl BlockingState {
    /// Remembers what stopped `mover` (doors and creatures; a placeable is
    /// no routine's answer).
    pub(crate) fn note(&mut self, mover: EntityId, hit: &Hit) {
        match hit.kind {
            BlockerKind::Door => {
                self.last_door.insert(mover, hit.by);
            }
            BlockerKind::Creature => {
                self.last_creature.insert(mover, hit.by);
            }
            BlockerKind::Placeable => {}
        }
    }
}

/// A path follower's progress toward its next corner (not hashed; reset
/// when the path changes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Progress {
    pub(crate) handed: i8,
    goal: Option<Position>,
    corners: usize,
    distance: i128,
    stalled: u32,
    /// Ticks since the last progress, blocked or not ([`NO_PROGRESS_TICKS`]).
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    idle: u32,
    /// Bumps into creatures since the last progress ([`MAX_BUMPS`]).
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    bumps: u32,
    /// Ticks until the next bump counts ([`BUMP_TICKS`]).
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    bump_wait: u32,
    /// Bumps this walk has answered with a push or a way round
    /// ([`Progress::may_answer`]).
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    answers: u32,
    /// The next tick measures from its own place ([`Progress::keep_stall`]);
    /// never set between two ticks, so not saved.
    #[serde(skip)]
    rebase: bool,
}

fn is_zero_u32(v: &u32) -> bool {
    *v == 0
}

impl Default for Progress {
    fn default() -> Self {
        Self {
            handed: 0,
            goal: None,
            corners: usize::MAX,
            distance: i128::MAX,
            stalled: 0,
            idle: 0,
            bumps: 0,
            bump_wait: 0,
            answers: 0,
            rebase: false,
        }
    }
}

impl Progress {
    /// Records one tick of a path follower walking to `goal`: `corners` still
    /// to reach, `distance_sq` (squared mm) to the first, `blocked` whether a
    /// blocker stopped or bent a step this tick. Progress is a corner reached
    /// or the first corner at least [`PROGRESS_MARGIN_MM`] nearer than ever
    /// before, so a follower that circles in front of a blocker, or
    /// jitters between a blocked and a free step, makes none. Returns the
    /// number of blocked ticks since the last progress.
    /// Blocked ticks since the last progress (see [`Progress::tick`]).
    pub(crate) fn stalled_ticks(&self) -> u32 {
        self.stalled
    }

    /// Ticks since the last progress, blocked or not.
    pub(crate) fn idle_ticks(&self) -> u32 {
        self.idle
    }

    /// Forgets the ticks without progress: the follower did not move this
    /// tick for a reason of its own (its speed is 0).
    pub(crate) fn rest(&mut self) {
        self.idle = 0;
    }

    /// The walk goes on to another `goal` as the same order: a companion that
    /// follows plans anew every half second, to where the leader stands by
    /// then, or an attacker whose target moves on. The ticks it has been held
    /// and its bumps still count, and the next corner is measured from where it
    /// is now (ADR-0015 amendments 28 and 37).
    pub(crate) fn keep_stall(&mut self, goal: Position) {
        if self.goal.is_some_and(|g| g != goal) && self.stalled > 0 {
            self.goal = Some(goal);
            self.rebase = true;
        }
    }

    /// Records whether a creature stopped the walker's step this tick
    /// (`slid`: it went on along it); call it after [`Progress::tick`]. `true`
    /// when that is a **bump**: the walker stands, or has slid for
    /// [`BUMP_TICKS`] without getting on, and the last bump is as long ago. A
    /// walk that has begun to push or go round goes on with it at once.
    pub(crate) fn bump(&mut self, by_creature: bool, slid: bool) -> bool {
        if self.bump_wait > 0 {
            self.bump_wait -= 1;
            return false;
        }
        if !by_creature || (slid && self.answers == 0 && self.stalled < BUMP_TICKS) {
            return false;
        }
        self.bumps += 1;
        self.bump_wait = BUMP_TICKS;
        true
    }

    /// More bumps than a walk takes ([`MAX_BUMPS`]).
    pub(crate) fn bumped_out(&self) -> bool {
        self.bumps > MAX_BUMPS
    }

    /// Whether this walk may still push a creature aside or go round one that
    /// holds it: [`MAX_BUMPS`] times in all, however it gets on in between. A
    /// way round is measured afresh, so without this a walker could circle one
    /// that keeps it off for ever.
    pub(crate) fn may_answer(&self) -> bool {
        self.answers < MAX_BUMPS
    }

    /// The creature in the way was pushed: the walk goes on at once.
    pub(crate) fn pushed(&mut self) {
        self.answers += 1;
        self.bump_wait = 0;
    }

    /// The walk goes on round what held it, over `corners` corners, the first
    /// `distance_sq` (squared mm) away. Progress is measured on the new way;
    /// the bumps still count until it makes some.
    pub(crate) fn rerouted(&mut self, corners: usize, distance_sq: i128) {
        self.corners = corners;
        self.distance = isqrt(distance_sq);
        self.handed = 0;
    }

    /// Records one tick of a steered walk: `held` when a creature kept the
    /// step from going forward. A steered walk has no corner to measure
    /// against, so any step not held ends the stall.
    pub(crate) fn steer_tick(&mut self, held: bool) {
        self.stalled = if held {
            self.stalled.saturating_add(1)
        } else {
            0
        };
    }

    pub(crate) fn tick(
        &mut self,
        goal: Position,
        corners: usize,
        distance_sq: i128,
        blocked: bool,
    ) -> u32 {
        if self.goal != Some(goal) {
            *self = Self {
                goal: Some(goal),
                ..Self::default()
            };
        }
        let distance = isqrt(distance_sq);
        if std::mem::take(&mut self.rebase) {
            self.corners = corners;
            self.distance = distance;
        }
        let better = if corners < self.corners {
            true
        } else {
            corners == self.corners && distance + PROGRESS_MARGIN_MM <= self.distance
        };
        if better {
            self.corners = corners;
            self.distance = distance;
        }
        if better {
            self.stalled = 0;
            self.idle = 0;
            self.bumps = 0;
        } else {
            self.idle = self.idle.saturating_add(1);
            if blocked {
                self.stalled += 1;
            }
        }
        self.stalled
    }
}

// ---- the world's side ---------------------------------------------------------

use crate::world::World;

impl World {
    /// Installs the blocking footprints of the loaded area (module loading).
    pub(crate) fn set_blocking_index(&mut self, index: BlockingIndex) {
        self.blocking.index = Some(std::sync::Arc::new(index));
    }

    /// The footprints of the loaded area's doors and placeables.
    #[must_use]
    pub fn blocking_index(&self) -> Option<&BlockingIndex> {
        self.blocking.index.as_deref()
    }

    /// Blocking counters (not hashed).
    #[must_use]
    pub fn blocking_stats(&self) -> &BlockingStats {
        &self.blocking.stats
    }

    /// The radius of the creature's blocking disc in millimetres, from the
    /// content ([`body_radius_mm`]); `None` for an entity that is not a live
    /// creature or has no radius (no rules tables, no appearance row).
    #[must_use]
    pub fn body_radius_mm(&self, id: EntityId) -> Option<i64> {
        let e = self.entities.get(&id)?;
        let radius = self.body_of(id, e)?.radius;
        Some(radius)
    }

    /// The creature's body, if it has one: a live player or creature whose
    /// appearance has a radius.
    fn body_of(&self, id: EntityId, e: &crate::world::Entity) -> Option<Body> {
        use cotoroid_protocol::EntityKind;
        if !matches!(e.kind, EntityKind::Player | EntityKind::Creature) {
            return None;
        }
        let sheet = e.sheet.as_ref()?;
        if sheet.is_dead() {
            return None;
        }
        let radius = body_radius_mm(self.rules()?, sheet.appearance);
        (radius > 0).then_some(Body {
            id,
            at: [e.position.x_mm, e.position.y_mm],
            radius,
        })
    }

    /// Whether a footprint blocks now: a closed door, or a placeable.
    pub(crate) fn footprint_active(&self, f: &Footprint) -> bool {
        match self.entities.get(&f.entity) {
            None => false,
            Some(e) => match f.kind {
                BlockerKind::Door => !e.interact.as_deref().is_some_and(|i| i.open),
                _ => true,
            },
        }
    }

    /// Whether `walker` may push the creature `other` aside (observed in the
    /// original game). It must stand, and not be at an attack, a power, an item or
    /// anything else it was told to do; for a walker that is not the party
    /// leader it must not be in a fight either. Ours: nobody pushes the
    /// leader, who the player placed, nor anybody during a conversation.
    fn pushable(&self, walker: EntityId, other: EntityId) -> bool {
        use crate::script::Action;
        let leader = self.control.leader();
        let Some(e) = self.entities.get(&other) else {
            return false;
        };
        let object = cotoroid_protocol::ScriptObject::Entity(other);
        let busy = self
            .script
            .as_deref()
            .and_then(|s| s.objects.get(&other)?.actions.front())
            .is_some_and(|q| !matches!(q.action, Action::Wait { .. } | Action::RandomWalk(_)));
        leader != Some(other)
            && matches!(
                self.control.context(),
                cotoroid_protocol::PlayContext::World
            )
            && !self.in_conversation(object)
            && matches!(e.locomotion, crate::locomotion::Locomotion::Idle)
            && e.sheet.as_ref().is_some_and(|s| {
                !s.is_dead() && !self.objects.immobile.contains(&i64::from(s.appearance))
            })
            && !self.effects.holds(other)
            && !self.rise.is_rising(other)
            && !busy
            && (leader == Some(walker) || !self.in_combat(other))
    }

    /// Where `walker` pushes `other` to: away from itself, or a little to
    /// either side, to [`PUSH_EXTRA_MM`] beyond the least distance, where
    /// `other` can step to and stands clear of everything. `None`: it stays.
    fn push_place(&self, walker: EntityId, other: EntityId) -> Option<Position> {
        let mesh = self.walkmesh()?;
        let (from, at) = (
            self.entities.get(&walker)?.position,
            self.entities.get(&other)?.position,
        );
        let away = sub([at.x_mm, at.y_mm], [from.x_mm, from.y_mm]);
        if away == [0, 0] {
            return None;
        }
        let index = self.blocking.index.as_deref()?;
        let (active, bodies) = self.blocking_context(index);
        let room = self.walking_room_of(other);
        let gate = Blockers::new(index, &active, &bodies, other).with_room(room);
        let reach = i128::from(
            bodies_apart(self.body_radius_mm(walker)?, gate.mover_radius()) + PUSH_EXTRA_MM,
        );
        let room = room.min(mesh.wall_gap(to_mm3(at), room));
        // Quarters of the sideways direction added to "away": about 14 and 27
        // degrees to either side.
        [0, 1, -1, 2, -2].into_iter().find_map(|k| {
            let v = [away[0] * 4 - away[1] * k, away[1] * 4 + away[0] * k];
            let len = isqrt(dot(v, v)).max(1);
            let step = (
                from.x_mm + clamp_mm(div_round(v[0] * reach, len, v[0] > 0)) - at.x_mm,
                from.y_mm + clamp_mm(div_round(v[1] * reach, len, v[1] > 0)) - at.y_mm,
            );
            let r = mesh.resolve_step(to_mm3(at), step.0, step.1)?;
            let to = from_mm3(r.end);
            let free = r.blocks == 0
                && (to.x_mm, to.y_mm) == (at.x_mm + step.0, at.y_mm + step.1)
                && mesh.wall_gap(r.end, room) >= room
                && gate.hit(at, to).is_none()
                && gate.blocker_at(to).is_none();
            free.then_some(to)
        })
    }

    /// What `walker` does about the creature `other` that holds its walk
    /// (ADR-0015 amendment 32): it pushes it aside,
    /// else it goes round, else it stands and bumps into it again. One it will
    /// walk through (`waits`) keeps its place, as ADR-0015
    /// amendment 9 decided.
    pub(crate) fn answer_bump(&mut self, walker: EntityId, other: EntityId, waits: bool) {
        if !self
            .entities
            .get(&walker)
            .is_some_and(|e| e.progress.may_answer())
        {
            return;
        }
        if !waits
            && self.pushable(walker, other)
            && let Some(to) = self.push_place(walker, other)
            && let Some(e) = self.entities.get_mut(&other)
        {
            let from = std::mem::replace(&mut e.position, to);
            if let Some(w) = self.entities.get_mut(&walker) {
                w.progress.pushed();
            }
            self.blocking.stats.pushes += 1;
            self.out.push(cotoroid_protocol::CoreEvent::EntityMoved {
                tick: self.tick,
                entity: other,
                from,
                to,
            });
            return;
        }
        if self.go_round(walker, crate::detour::SIDESTEP_MM)
            && let Some(w) = self.entities.get_mut(&walker)
        {
            w.progress.answers += 1;
        }
    }

    /// Leads the rest of `walker`'s path round the creatures on it, where they
    /// stand now, with `extra` to spare where there is room. `false`, and
    /// nothing changes, when none is on it or there is no way.
    pub(crate) fn go_round(&mut self, walker: EntityId, extra: i64) -> bool {
        let way = || {
            let mesh = self.walkmesh()?;
            let e = self.entities.get(&walker)?;
            let crate::locomotion::Locomotion::Path { corners, .. } = &e.locomotion else {
                return None;
            };
            let index = self.blocking.index.as_deref()?;
            let (active, bodies) = self.blocking_context(index);
            let gate = Blockers::new(index, &active, &bodies, walker)
                .with_room(self.walking_room_of(walker));
            // Nor over a mine the party has found (ADR-0056 phase 4).
            let errand = self.errand_of(walker);
            let mines =
                crate::ai::safety::mines_on_the_way(self, walker, e.position, corners, errand);
            crate::detour::round_bodies(mesh, &gate, &mines, e.position, corners, extra)
        };
        if let Some(way) = way()
            && let Some(e) = self.entities.get_mut(&walker)
            && let crate::locomotion::Locomotion::Path { corners, .. } = &mut e.locomotion
            && let Some(first) = way.first()
        {
            let distance = dist2([first.x_mm, first.y_mm], [e.position.x_mm, e.position.y_mm]);
            e.progress.rerouted(way.len(), distance);
            *corners = way;
            self.blocking.stats.body_detours += 1;
            return true;
        }
        false
    }

    /// Updates the set of creatures the party leader walks through
    /// (ADR-0015 amendment 10). A pass starts when the leader's walk has been
    /// held for [`PARTY_YIELD_TICKS`] (`leader_stalled`) and a creature that
    /// neither side is hostile to overlaps it; it lasts while they overlap.
    pub(crate) fn update_passing(&mut self, leader_stalled: bool, bodies: Option<&[Body]>) {
        use crate::faction::{Hostility, hostility};
        if self.blocking.passing.is_empty() && !leader_stalled {
            return;
        }
        let owned;
        let bodies = match (bodies, self.blocking.index.clone()) {
            (Some(b), _) => b,
            (None, Some(index)) => {
                owned = self.blocking_context(&index).1;
                &owned[..]
            }
            _ => &[],
        };
        let leader = self.control.leader();
        let lead = leader.and_then(|l| bodies.iter().find(|b| b.id == l));
        let mut next = std::collections::BTreeSet::new();
        if let (Some(l), Some(lead)) = (leader, lead) {
            for b in bodies {
                if b.id == l || !(leader_stalled || self.blocking.passing.contains(&b.id)) {
                    continue;
                }
                let r = i128::from(bodies_apart(lead.radius, b.radius));
                if dist2(lead.at, b.at) < r * r
                    && hostility(self, l, b.id) != Hostility::Hostile
                    && hostility(self, b.id, l) != Hostility::Hostile
                {
                    next.insert(b.id);
                }
            }
        }
        self.blocking.passing = next;
    }

    /// Which footprints are active and where the bodies are, for one
    /// movement phase (bodies in handle order).
    pub(crate) fn blocking_context(&self, index: &BlockingIndex) -> (Vec<bool>, Vec<Body>) {
        let active = index
            .footprints()
            .iter()
            .map(|f| self.footprint_active(f))
            .collect();
        let bodies = self
            .entities
            .iter()
            .filter_map(|(id, e)| self.body_of(*id, e))
            .collect();
        (active, bodies)
    }

    /// `range`, but for an `actor` and a creature `target` at least as far as
    /// two melee fighters of their size stand
    /// ([`crate::combat::MELEE_GAP_MM`] between the bodies; ADR-0015 amendment
    /// 33), in millimetres. No range is that short for two people.
    /// **Provisional**: the research gives no rule for it.
    #[must_use]
    pub fn past_bodies_mm(&self, actor: EntityId, target: EntityId, range: i64) -> i64 {
        match (self.body_radius_mm(actor), self.body_radius_mm(target)) {
            (Some(a), Some(t)) if actor != target => range.max(a + t + crate::combat::MELEE_GAP_MM),
            _ => range,
        }
    }

    /// Whether `actor` is within `range` of the door or placeable `target` as
    /// an act counts it (ADR-0015 amendment 26): its centre is, or the actor
    /// stands at the side of it (or of what it stands on, as a console on a
    /// table), as near as its body goes, with its centre
    /// within `range` and twice that room. A body used to walk up to the side with
    /// its centre, so what was in range then still is. On the ground.
    /// A large creature is in range from where its body stops the actor
    /// ([`Self::past_bodies_mm`]).
    #[must_use]
    pub fn in_reach_of(&self, actor: EntityId, target: EntityId, range: i64) -> bool {
        self.entities
            .get(&actor)
            .is_some_and(|a| self.in_reach_from(a.position, actor, target, range))
    }

    /// [`World::in_reach_of`] for an `actor` that stood at `here`.
    pub(crate) fn in_reach_from(
        &self,
        here: Position,
        actor: EntityId,
        target: EntityId,
        range: i64,
    ) -> bool {
        let Some(t) = self.entities.get(&target) else {
            return false;
        };
        let range = self.past_bodies_mm(actor, target, range);
        if crate::interact::within(here, t.position, range) {
            return true;
        }
        let room = self.walking_room_of(actor);
        if room == 0 {
            return false;
        }
        let side = room + SIDE_REACH_MM;
        let at = [here.x_mm, here.y_mm];
        crate::interact::within(here, t.position, range.saturating_add(2 * side))
            && self.blocking.index.as_deref().is_some_and(|index| {
                let there = [t.position.x_mm, t.position.y_mm];
                index.footprints().iter().any(|f| {
                    (f.entity == target || f.contains(there))
                        && self.footprint_active(f)
                        && f.in_way(at, at, side)
                })
            })
    }

    /// What would stop `mover` walking in a straight line from `from` to
    /// `to` on the ground, if anything: the closed door, placeable or
    /// creature (ADR-0015 amendment 4). For callers that plan their own
    /// movement (a follower choosing where to stand, the AI).
    #[must_use]
    pub fn step_blocked_by(
        &self,
        mover: EntityId,
        from: Position,
        to: Position,
    ) -> Option<(EntityId, BlockerKind)> {
        let index = self.blocking.index.as_deref()?;
        let (active, bodies) = self.blocking_context(index);
        let gate = Blockers::new(index, &active, &bodies, mover);
        gate.hit(from, to).map(|h| (h.by, h.kind))
    }

    /// The shut door between `from` and `to`, other than `target`, if any:
    /// nobody talks or reaches across it (ADR-0020 amendment 5). With
    /// `by_voice` a door one sees through (a portcullis, a force field) does
    /// not count; a hand does not reach through it (amendment 6).
    pub(crate) fn shut_door_between(
        &self,
        from: Position,
        to: Position,
        target: EntityId,
        by_voice: bool,
    ) -> Option<EntityId> {
        let (p, q) = ([from.x_mm, from.y_mm], [to.x_mm, to.y_mm]);
        self.blocking
            .index
            .as_deref()?
            .footprints()
            .iter()
            .filter(|f| {
                f.kind == BlockerKind::Door && f.entity != target && !(by_voice && f.see_through)
            })
            .find(|f| f.stops(p, q) && self.footprint_active(f))
            .map(|f| f.entity)
    }

    /// [`Self::shut_door_between`] with no target (tests only).
    #[doc(hidden)]
    #[must_use]
    pub fn test_shut_door_between(
        &self,
        from: Position,
        to: Position,
        by_voice: bool,
    ) -> Option<EntityId> {
        self.shut_door_between(from, to, EntityId::new(u32::MAX, 0), by_voice)
    }

    /// What `mover` would be standing inside at `at`, if anything: a point
    /// a path to which can never be completed. A follower picks its
    /// standing point so that this is `None`.
    #[must_use]
    pub fn blocker_at(&self, mover: EntityId, at: Position) -> Option<(EntityId, BlockerKind)> {
        let index = self.blocking.index.as_deref()?;
        let (active, bodies) = self.blocking_context(index);
        let gate = Blockers::new(index, &active, &bodies, mover);
        gate.blocker_at(at).map(|h| (h.by, h.kind))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(n: u32) -> EntityId {
        EntityId::new(n, 0)
    }

    fn quad(x0: i32, y0: i32, x1: i32, y1: i32) -> Vec<[[i32; 3]; 3]> {
        vec![
            [[x0, y0, 0], [x1, y0, 0], [x1, y1, 0]],
            [[x0, y0, 0], [x1, y1, 0], [x0, y1, 0]],
        ]
    }

    fn wall(x0: i32, y0: i32, x1: i32, y1: i32) -> Vec<[[i32; 3]; 3]> {
        // A vertical face: its projection is a segment.
        vec![[[x0, y0, 0], [x1, y1, 0], [x1, y1, 3_000]]]
    }

    fn pos(x: i64, y: i64) -> Position {
        Position::new(x, y, 0)
    }

    fn index_of(fp: Footprint) -> BlockingIndex {
        let mut i = BlockingIndex::new();
        i.add(fp);
        i
    }

    #[test]
    fn a_step_across_a_wall_is_blocked_and_one_beside_it_is_not() {
        let fp = Footprint::new(id(1), BlockerKind::Door, &wall(1_000, -500, 1_000, 500)).unwrap();
        let index = index_of(fp);
        let g = Blockers::new(&index, &[true], &[], id(9));
        assert!(g.hit(pos(900, 0), pos(1_100, 0)).is_some());
        // Ending on the wall's line blocks (closed).
        assert!(g.hit(pos(900, 0), pos(1_000, 0)).is_some());
        // Beside the end of the wall, and short of it.
        assert!(g.hit(pos(900, 600), pos(1_100, 600)).is_none());
        assert!(g.hit(pos(900, 0), pos(990, 0)).is_none());
        // Inactive: nothing blocks.
        let off = Blockers::new(&index, &[false], &[], id(9));
        assert!(off.hit(pos(900, 0), pos(1_100, 0)).is_none());
    }

    /// ADR-0015 amendment 34: a step that ends head-on toward the inside of
    /// a face is not blocked by the distance to its plane; one that ends
    /// near the rim, or runs along the face, is.
    #[test]
    fn a_step_ending_head_on_toward_a_face_is_judged_by_the_rim_adr15_a34() {
        let fp =
            Footprint::new(id(1), BlockerKind::Door, &wall(1_000, -2_000, 1_000, 2_000)).unwrap();
        let index = index_of(fp);
        let g = Blockers::new(&index, &[true], &[], id(9)).with_room(400);
        // 0.2 m off the face, 2 m from its ends: free, however near.
        assert!(g.hit(pos(700, 0), pos(800, 0)).is_none());
        assert!(g.hit(pos(800, 0), pos(900, 0)).is_none());
        // Ending 0.2 m from the plane but 0.36 m from the rim: blocked.
        assert!(g.hit(pos(700, 1_700), pos(800, 1_700)).is_some());
        // A step along the face, ending nearer: blocked.
        assert!(g.hit(pos(600, -1_000), pos(700, -700)).is_some());
        // Touching the face is stopped as ever.
        assert!(g.hit(pos(900, 0), pos(1_100, 0)).is_some());
    }

    #[test]
    fn a_mover_inside_a_footprint_is_not_held_by_it() {
        let fp = Footprint::new(id(1), BlockerKind::Placeable, &quad(0, 0, 1_000, 1_000)).unwrap();
        let index = index_of(fp);
        let g = Blockers::new(&index, &[true], &[], id(9));
        assert!(g.hit(pos(500, 500), pos(1_500, 500)).is_none());
        assert!(g.hit(pos(-500, 500), pos(500, 500)).is_some());
        assert!(g.hit(pos(-500, 500), pos(1_500, 500)).is_some());
    }

    #[test]
    fn the_first_edge_met_gives_the_slide_direction() {
        let fp =
            Footprint::new(id(1), BlockerKind::Door, &wall(1_000, -2_000, 1_000, 2_000)).unwrap();
        let index = index_of(fp);
        let g = Blockers::new(&index, &[true], &[], id(9));
        let from = pos(900, 0);
        let hit = g.hit(from, pos(1_000, 100)).unwrap();
        // A push east and north along a north-south wall slides north only.
        let s = g.slide_vector(&hit, from, (50, 40), false).unwrap().vector;
        assert_eq!(s.0, 0);
        assert_eq!(s.1, 40);
        // Straight at the wall: nothing along it.
        assert_eq!(g.slide_vector(&hit, from, (50, 0), false), None);
        // The rounding never points at the wall: the x component is <= 0
        // for a wall to the east.
        for dy in -60..=60 {
            for dx in 1..=60 {
                if let Some(Slide {
                    vector: (sx, _), ..
                }) = g.slide_vector(&hit, from, (dx, dy), false)
                {
                    assert!(sx <= 0, "({dx}, {dy}) slid to x {sx}");
                }
            }
        }
    }

    #[test]
    fn two_bodies_keep_their_distance_and_may_move_apart() {
        let bodies = [
            Body {
                id: id(1),
                at: [0, 0],
                radius: 400,
            },
            Body {
                id: id(2),
                at: [1_000, 0],
                radius: 400,
            },
        ];
        let index = BlockingIndex::new();
        let g = Blockers::new(&index, &[], &bodies, id(1));
        assert_eq!(g.mover_radius(), 400);
        // 800 mm apart is the limit: a step to 900 away is free, to 799 not.
        assert!(g.hit(pos(0, 0), pos(100, 0)).is_none());
        assert!(g.hit(pos(0, 0), pos(201, 0)).is_some());
        // Passing through the other is blocked even when the end is clear.
        assert!(g.hit(pos(-600, 0), pos(1_700, 0)).is_some());
        // Starting overlapped, moving apart is fine, moving closer is not.
        assert!(g.hit(pos(500, 0), pos(400, 0)).is_none());
        assert!(g.hit(pos(500, 0), pos(600, 0)).is_some());
        // A body of radius zero is not a body.
        let none = [
            Body {
                id: id(1),
                at: [0, 0],
                radius: 400,
            },
            Body {
                id: id(2),
                at: [1_000, 0],
                radius: 0,
            },
        ];
        let g = Blockers::new(&index, &[], &none, id(1));
        assert!(g.hit(pos(0, 0), pos(1_000, 0)).is_none());
    }

    #[test]
    fn a_slide_around_a_body_never_gets_nearer_to_it() {
        let bodies = [
            Body {
                id: id(1),
                at: [0, 0],
                radius: 300,
            },
            Body {
                id: id(2),
                at: [0, 800],
                radius: 300,
            },
        ];
        let index = BlockingIndex::new();
        let g = Blockers::new(&index, &[], &bodies, id(1));
        let c = [0_i64, 800];
        for fx in (-400..=400).step_by(40) {
            let from = pos(fx, 200);
            for (dx, dy) in [(0, 60), (10, 60), (-10, 60), (30, 30), (-30, 30), (0, 1)] {
                let to = pos(from.x_mm + dx, from.y_mm + dy);
                let Some(hit) = g.hit(from, to) else { continue };
                if let Some(Slide { vector: s, .. }) = g.slide_vector(&hit, from, (dx, dy), true) {
                    let before = dist2([from.x_mm, from.y_mm], c);
                    let after = dist2([from.x_mm + s.0, from.y_mm + s.1], c);
                    assert!(after >= before, "from {fx}: ({dx}, {dy}) -> {s:?}");
                }
            }
        }
    }

    #[test]
    fn a_follower_head_on_slides_by_its_handedness() {
        let fp =
            Footprint::new(id(1), BlockerKind::Door, &wall(1_000, -2_000, 1_000, 2_000)).unwrap();
        let index = index_of(fp);
        let from = pos(900, 300);
        let g = Blockers::new(&index, &[true], &[], id(9));
        let hit = g.hit(from, pos(1_050, 300)).unwrap();
        // No handedness yet: +1 (the wall on the left), so the follower, with
        // the wall to its east, goes south; it commits to that.
        let s = g.slide_vector(&hit, from, (50, 0), true).unwrap();
        assert_eq!((s.vector, s.handed), ((0, -25), 1));
        // Committed to -1 it goes the other way, whatever the step leans to.
        let g = g.with_handed(-1);
        let s = g.slide_vector(&hit, from, (50, 0), true).unwrap();
        assert_eq!((s.vector, s.handed), ((0, 25), -1));
        let s = g.slide_vector(&hit, from, (50, -3), true).unwrap();
        assert_eq!(
            (s.vector.1, s.handed),
            (25, -1),
            "a slight lean does not undo it"
        );
        // A step with a real component along the wall goes that way and sets
        // the handedness, committed or not.
        let s = g.slide_vector(&hit, from, (10, -60), true).unwrap();
        assert_eq!((s.vector, s.handed), ((0, -60), 1));
        // A steer straight at it stops.
        assert_eq!(g.slide_vector(&hit, from, (50, 0), false), None);
    }

    #[test]
    fn a_follower_head_on_goes_round_a_body_by_its_handedness() {
        let bodies = [
            Body {
                id: id(1),
                at: [0, 0],
                radius: 300,
            },
            Body {
                id: id(2),
                at: [1_000, 0],
                radius: 300,
            },
        ];
        let index = BlockingIndex::new();
        let g = Blockers::new(&index, &[], &bodies, id(1));
        let from = pos(450, 0);
        let hit = g.hit(from, pos(520, 0)).unwrap();
        // Counter-clockwise about the other body, which lies east: the
        // follower goes south of it... with the centre on its left it turns
        // north, so the tangent at (-550, 0) from the centre is (0, -550):
        // south.
        let s = g.slide_vector(&hit, from, (70, 0), true).unwrap();
        assert_eq!(s.handed, 1);
        assert!(s.vector.1 < 0 && s.vector.0.abs() <= 1, "{s:?}");
        let s = g
            .with_handed(-1)
            .slide_vector(&hit, from, (70, 0), true)
            .unwrap();
        assert_eq!(s.handed, -1);
        assert!(s.vector.1 > 0, "{s:?}");
    }

    #[test]
    fn the_body_radius_comes_from_the_first_set_column() {
        // Synthetic rows: creperspace 0.25, 0.5 and 0.5 m (perspace and
        // hitradius are larger and are not used while creperspace is set).
        let rules = cotoroid_rules::RulesTables::load(&cotoroid_rules::testing::synthetic_source())
            .expect("synthetic tables");
        assert_eq!(body_radius_mm(&rules, 0), 250);
        assert_eq!(body_radius_mm(&rules, 1), 500);
        assert_eq!(body_radius_mm(&rules, 2), 500);
        assert_eq!(body_radius_mm(&rules, 3), 0, "no such row");
        assert_eq!(body_radius_mm(&rules, -1), 0, "no appearance");
    }

    #[test]
    fn progress_counts_stalled_blocked_ticks_only() {
        let sq = |d: i128| d * d;
        let mut p = Progress::default();
        let g = pos(9_000, 0);
        assert_eq!(p.tick(g, 3, sq(500), false), 0);
        assert_eq!(p.tick(g, 3, sq(450), true), 0, "nearer by 50 mm: progress");
        assert_eq!(p.tick(g, 3, sq(450), true), 1);
        assert_eq!(p.tick(g, 3, sq(470), true), 2, "further is no progress");
        assert_eq!(
            p.tick(g, 3, sq(420), true),
            3,
            "nearer by less than 50 mm is none"
        );
        assert_eq!(
            p.tick(g, 3, sq(470), false),
            3,
            "a free tick neither counts nor resets"
        );
        assert_eq!(
            p.tick(g, 2, sq(900), true),
            0,
            "a corner reached is progress"
        );
        assert_eq!(p.tick(g, 2, sq(900), true), 1);
        // A new goal starts again.
        assert_eq!(p.tick(pos(1, 1), 5, sq(900), true), 0);
    }

    #[test]
    fn a_follower_that_gets_no_nearer_is_idle_blocked_or_not_and_a_slow_one_is_not() {
        let sq = |d: i128| d * d;
        let g = pos(9_000, 0);
        let mut p = Progress::default();
        // Never blocked, never nearer: the stalled count stays 0 but the idle
        // count runs to the bound.
        p.tick(g, 1, sq(5_000), false);
        for _ in 0..NO_PROGRESS_TICKS {
            assert_eq!(p.tick(g, 1, sq(5_000), false), 0);
        }
        assert_eq!(p.idle_ticks(), NO_PROGRESS_TICKS);
        p.rest();
        assert_eq!(p.idle_ticks(), 0);
        // A slow follower that gains the margin every other tick is never
        // idle for long, however far it walks.
        let mut p = Progress::default();
        let mut d = 1_000_000_i128;
        for t in 0..10_000 {
            if t % 2 == 0 {
                d -= PROGRESS_MARGIN_MM;
            }
            p.tick(g, 1, sq(d), false);
            assert!(p.idle_ticks() <= 1, "tick {t}");
        }
        // A new goal starts again.
        p.tick(pos(1, 1), 5, sq(900), false);
        assert_eq!(p.idle_ticks(), 0);
    }

    #[test]
    fn a_footprint_of_collinear_faces_is_a_segment() {
        let tris = vec![[[0, 0, 0], [1_000, 0, 0], [500, 0, 2_000]]];
        let fp = Footprint::new(id(1), BlockerKind::Door, &tris).unwrap();
        assert!(fp.contains([500, 0]));
        assert!(!fp.contains([500, 1]));
        assert_eq!(fp.edge_count(), 1);
        assert!(Footprint::new(id(1), BlockerKind::Door, &[]).is_none());
    }

    /// A flat strip of ground `length` by `width` millimetres from the
    /// origin, in cells of 200 mm.
    fn strip(length: i32, width: i32) -> AreaWalkmesh {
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

    fn bodies_at(others: &[(u32, i64, i64)], mover: (i64, i64)) -> Vec<Body> {
        let mut v = vec![Body {
            id: id(1),
            at: [mover.0, mover.1],
            radius: 400,
        }];
        for &(n, x, y) in others {
            v.push(Body {
                id: id(n),
                at: [x, y],
                radius: 400,
            });
        }
        v
    }

    #[test]
    fn a_follower_told_the_side_slides_that_way_and_never_toward_the_body() {
        let bodies = bodies_at(&[(2, 0, 0)], (860, 100));
        let index = BlockingIndex::new();
        let g = Blockers::new(&index, &[], &bodies, id(1));
        let from = pos(860, 100);
        let hit = g.hit(from, pos(785, 100)).unwrap();
        let r = [860_i128, 100];
        let free = g.slide_vector(&hit, from, (-75, 0), true).unwrap();
        for side in [1_i8, -1] {
            let s = g
                .slide_vector_on(&hit, from, (-75, 0), true, Some(side))
                .unwrap();
            assert_eq!(s.handed, side);
            assert!(s.vector.1 * i64::from(side) > 0, "{side}: {s:?}");
            assert!(
                r[0] * i128::from(s.vector.0) + r[1] * i128::from(s.vector.1) >= 0,
                "{side}: {s:?} points at the body"
            );
            // Half a step at least.
            let len2 = i128::from(s.vector.0).pow(2) + i128::from(s.vector.1).pow(2);
            assert!(len2 >= 37 * 37, "{side}: {s:?}");
        }
        // The follower's own choice is one of the two, unchanged by the
        // forced variant with the same side.
        let own = g
            .slide_vector_on(&hit, from, (-75, 0), true, Some(free.handed))
            .unwrap();
        assert_eq!(own, free);
        // A steer ignores the side.
        assert_eq!(
            g.slide_vector_on(&hit, from, (-75, 0), false, Some(-free.handed)),
            g.slide_vector(&hit, from, (-75, 0), false)
        );
    }

    #[test]
    fn a_side_has_room_where_the_ground_reaches_the_pass_point() {
        // A lane 2.4 m wide, a creature on y = 1.9 m: 0.5 m of ground north
        // of its centre, 1.9 m south. Walking west (-x), +1 is the north
        // side.
        let mesh = strip(8_000, 2_400);
        let bodies = bodies_at(&[(2, 4_000, 1_900)], (4_900, 1_900));
        let index = BlockingIndex::new();
        let g = Blockers::new(&index, &[], &bodies, id(1));
        let from = pos(4_900, 1_900);
        let hit = g.hit(from, pos(4_500, 1_900)).unwrap();
        assert!(!g.side_has_room(&mesh, &hit, from, (-75, 0), 1), "north");
        assert!(g.side_has_room(&mesh, &hit, from, (-75, 0), -1), "south");
        // Walking east the sides swap.
        assert!(g.side_has_room(&mesh, &hit, from, (75, 0), 1), "south");
        assert!(!g.side_has_room(&mesh, &hit, from, (75, 0), -1), "north");
        // A wall: the lane here ends at y = 0, so a slide south along a wall
        // that stands on x = 1 m leaves the ground, and one north does not.
        let wall =
            Footprint::new(id(5), BlockerKind::Door, &wall(1_000, -500, 1_000, 500)).unwrap();
        let index = index_of(wall);
        let g = Blockers::new(&index, &[true], &[], id(1));
        let hit = g.hit(pos(900, 0), pos(1_100, 0)).unwrap();
        assert!(
            !g.side_has_room(&mesh, &hit, pos(900, 0), (75, 0), 1),
            "south"
        );
        assert!(
            g.side_has_room(&mesh, &hit, pos(900, 0), (75, 0), -1),
            "north"
        );
        // A creature beside the pass point takes the room away.
        let bodies = bodies_at(&[(2, 4_000, 1_900), (3, 4_000, 800)], (4_900, 1_900));
        let index = BlockingIndex::new();
        let g = Blockers::new(&index, &[], &bodies, id(1));
        let hit = g.hit(from, pos(4_500, 1_900)).unwrap();
        assert!(!g.side_has_room(&mesh, &hit, from, (-75, 0), -1));
    }

    #[test]
    fn the_slide_takes_the_other_side_when_the_first_has_no_way() {
        // The mover stands between two creatures 1.55 m apart on a line, a
        // little south of it, committed to +1 (north, toward the one it just
        // passed): the north slide runs into that creature, so the south
        // one is taken.
        let mesh = strip(10_000, 10_000);
        let from = pos(3_776, 4_774);
        let bodies = bodies_at(&[(2, 3_000, 5_000), (3, 4_550, 5_000)], (3_776, 4_774));
        let index = BlockingIndex::new();
        let g = Blockers::new(&index, &[], &bodies, id(1)).with_handed(1);
        let to = pos(3_701, 4_773);
        let hit = g.hit(from, to).unwrap();
        assert_eq!(hit.by, id(2));
        let (end, taken) = g.slide(&mesh, from, &hit, (-75, -1), true).unwrap();
        assert_eq!(taken, -1);
        assert!(end.y_mm < from.y_mm, "{end:?}");
        // A steer has no handedness.
        assert_eq!(
            g.slide(&mesh, from, &hit, (-75, -1), false).map(|(_, h)| h),
            Some(0)
        );
    }
}
