// SPDX-License-Identifier: GPL-3.0-or-later

//! The core's area walkmesh: point location, height, adjacency and
//! pathfinding over integer millimetres (ADR-0006, ADR-0010).
//!
//! # Building
//!
//! One [`AreaWalkmesh`] is built from the room walkmeshes (WOK) of an area.
//! WOK vertices are already in area coordinates: the room models are placed
//! at their layout (LYT) offsets, but the walkmesh of a room is not moved
//! again (xoreos loads WOKs with an identity transform, KotOR.js adds only a
//! small `z` lift; on the owner's installs the LYT position of every room of
//! the first Endar Spire module lies inside its WOK's bounding box and the
//! origin inside none, `specs/module-loading.md`). Every vertex is quantised
//! once with [`quantise_mm`]; nothing below reads a float.
//!
//! * **Classes.** A face is *degenerate* when two of its vertex indices are
//!   equal or its quantised 3D cross product is zero; degenerate faces are
//!   kept (and counted) but never located or pathed through. Otherwise the
//!   face is *walkable* when the content's `surfacemat.2da` says so for its
//!   material and *non-walkable* otherwise (including materials the table
//!   does not know, counted). A non-degenerate face whose projection on the
//!   ground has zero area (a vertical face) is counted and not located.
//!   Faces naming a vertex that does not exist are dropped and counted.
//! * **Spatial index.** The file's AABB trees are ignored (leaves whose boxes miss their triangle and a tree that leaves faces
//!   uncovered). The core builds a uniform grid over the ground projection
//!   of the locatable faces; each cell lists, in face order, every face whose
//!   bounding box overlaps it.
//! * **Adjacency.** Two walkable faces are neighbours across a side when the
//!   side's two quantised 3D endpoints are equal (in either order). Sides
//!   still unmatched after that are matched **across rooms only** when both
//!   endpoints agree within [`SNAP_MM`] on every axis (the closest candidate
//!   wins, ties to the lowest face and side); this absorbs rooms whose shared
//!   border was authored with slightly different floats. An edge shared by
//!   more than two faces is non-manifold: it is counted and its faces are
//!   linked in pairs in face order. The WOK's own adjacency table is not
//!   used. Walkable sides without a neighbour are boundary edges; WOK edges
//!   that carry a room transition but end up without a neighbour in another
//!   room are counted as unmatched transition edges.
//!   A third pass links the sides that carry a WOK room transition and are
//!   still open to an open side of the room the transition names, within
//!   [`TRANSITION_SNAP_MM`] per axis (doorways whose frame is chamfered on one
//!   side only); a fourth pass links the ones still open to a side of that
//!   room that lies along the same line and overlaps by at least half of the
//!   shorter side (a T-junction: one room's border is one side, the other's
//!   is split or shifted). Unmatched transition edges are broken down by
//!   cause in [`WalkmeshStats`].
//!   Between the snap and the transition passes, a zero-area face of walkable
//!   material whose corners lie on one line joins the face that owns its long
//!   side to the face that owns a short side: that is how a room stitches a
//!   T-junction inside itself, and no WOK transition names it.
//!   After the transition passes, a vertical face of walkable material (a
//!   riser: no ground area, never located) joins the floor above it to the
//!   floor below when the two are otherwise separate pieces; see
//!   [`AreaWalkmesh::link_risers`].
//!   Last, a chain of two or more collinear faces of walkable material with
//!   no ground area (zero-area or upright) that share sides joins the open
//!   sides lying along it on the two sides of its line; see
//!   [`AreaWalkmesh::link_sliver_chains`].
//!
//! # Queries
//!
//! * **Point location** returns the locatable faces whose closed triangle
//!   contains `(x, y)` (exact [`Triangle::contains`]). A point on a shared
//!   edge or vertex is contained by every face that touches it. The tie rule
//!   of [`AreaWalkmesh::locate_walkable`] is: the walkable face whose height
//!   at the point is closest to the caller's height hint, then the lowest
//!   face index.
//! * **Height** on a face is the plane through its three integer vertices,
//!   evaluated with `i128` and rounded to the nearest millimetre (an exact
//!   half rounds the height down).
//! * **Pathfinding** is A* over walkable face adjacency with integer costs
//!   (ground distance between successive portal entry points, each the point
//!   of the portal closest to the previous one; `u64::isqrt`; straight-line
//!   heuristic; ties broken by the lowest face index), then
//!   string pulling through the corridor's portals (the "simple stupid
//!   funnel", the string-pulling algorithm described by Mikko Mononen in 2010,
//!   implemented here from that description) with exact
//!   [`orient2d`](crate::geometry::orient2d) signs; collinear points count as
//!   inside the funnel. Paths are shortest within their corridor, not
//!   globally. The same mesh and endpoints always give the same corners, bit
//!   for bit.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};

use cotoroid_formats::surfacemat::SurfaceTable;
use cotoroid_formats::walkmesh::Walkmesh;
use cotoroid_protocol::{FaceClass, FaceView, Position, WalkmeshView};

use crate::geometry::{Point2, Triangle, orient2d_wide, quantise_mm};
use crate::world::MAX_ABS_COORD_MM;

mod walls;

/// Tolerance, in millimetres per axis, for matching a side of one room's
/// walkmesh with a side of another room's walkmesh whose endpoints are not
/// bit-identical after quantisation. See the module docs.
pub const SNAP_MM: i32 = 10;

/// Tolerance, in millimetres per axis, for matching a side that carries a
/// room transition (a WOK edge entry naming the room across it) with an open
/// side of **that room**. Doorway frames in the Korriban tomb modules are
/// authored with a 75 mm chamfer on one room's side of the opening and not
/// on the other's, so the endpoints differ by up to 75 mm in x or y and 38 mm
/// in z; no other module has an unmatched transition edge between 0 and
/// 2,000 mm of its target room's open sides (ADR-0010 amendment 6).
pub const TRANSITION_SNAP_MM: i32 = 100;

/// How far off the walkable mesh, on the ground, a path may start: the
/// planner starts from the nearest walkable edge within this distance. The
/// content places `man26_litedrd04` in `manm26ae` 17 mm outside its room's
/// mesh and it should walk, not jump (ADR-0010 amendment 11). A goal gets no tolerance.
pub const PATH_START_TOLERANCE_MM: i32 = 50;

/// Smallest grid cell edge, in millimetres.
pub const MIN_GRID_CELL_MM: i64 = 2_000;

/// Largest number of grid cells along one axis; the cell grows when an area
/// is larger than `MIN_GRID_CELL_MM * MAX_GRID_DIM`.
pub const MAX_GRID_DIM: i64 = 1_024;

/// One room's walkmesh, with its index in the area layout.
#[derive(Debug, Clone, Copy)]
pub struct RoomWalkmesh<'a> {
    /// Layout (LYT) index of the room.
    pub room: u32,
    /// The parsed WOK.
    pub walkmesh: &'a Walkmesh,
}

/// Counts gathered while building an [`AreaWalkmesh`].
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WalkmeshStats {
    /// Room walkmeshes given to the builder.
    pub rooms: usize,
    /// Faces kept.
    pub faces: usize,
    /// Walkable faces (including vertical ones).
    pub walkable: usize,
    /// Non-walkable faces.
    pub non_walkable: usize,
    /// Degenerate faces.
    pub degenerate: usize,
    /// Non-degenerate faces with zero ground area (not located).
    pub vertical: usize,
    /// Faces whose material the surface table does not know (non-walkable).
    pub unknown_material: usize,
    /// Faces dropped because a vertex index is out of range.
    pub bad_vertex_index: usize,
    /// Vertex coordinates that were NaN (quantised to 0).
    pub nan_coordinates: usize,
    /// Vertex coordinates that saturated at the coordinate bound.
    pub saturated_coordinates: usize,
    /// Walkable face pairs linked by an exactly shared edge.
    pub edges_exact: usize,
    /// Walkable face pairs linked by [`SNAP_MM`] snapping (across rooms), by
    /// the transition passes, or through a zero-area face that stitches a
    /// T-junction (ADR-0010 amendment 8).
    pub edges_snapped: usize,
    /// Edges shared by more than two walkable faces.
    pub non_manifold_edges: usize,
    /// Sides of walkable, locatable faces with no walkable neighbour.
    pub boundary_edges: usize,
    /// WOK edge entries that name a room transition.
    pub transition_edges: usize,
    /// Transition edges that have no neighbour in another room.
    pub transition_edges_unmatched: usize,
    /// Transition edges linked by the wider [`TRANSITION_SNAP_MM`] pass
    /// (counted in `edges_snapped` too).
    #[serde(default)]
    pub transition_edges_wide: usize,
    /// Transition edges linked to a longer or shifted side of the target room
    /// by the overlap pass (a T-junction; counted in `edges_snapped` too).
    #[serde(default)]
    pub transition_edges_partial: usize,
    /// Unmatched transition edges on a face that is not a locatable walkable
    /// face (a zero-area sliver, a vertical face): nothing can be linked.
    #[serde(default)]
    pub transition_unmatched_unpathable: usize,
    /// Unmatched transition edges whose target room has no walkable,
    /// locatable face (no walkmesh, an empty one, or a room index outside the
    /// layout).
    #[serde(default)]
    pub transition_unmatched_no_target: usize,
    /// Grid cell edge in millimetres.
    pub grid_cell_mm: i64,
    /// Number of grid cells.
    pub grid_cells: usize,
    /// Largest number of faces in one cell.
    pub max_faces_per_cell: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Face {
    v: [u32; 3],
    material: u32,
    room: u32,
    class: FaceClass,
    locatable: bool,
    /// Walkable neighbour across side `s` (`v[s]..v[(s + 1) % 3]`).
    neighbours: [Option<u32>; 3],
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
struct Grid {
    min_x: i64,
    min_y: i64,
    cell: i64,
    nx: i64,
    ny: i64,
    cells: Vec<Vec<u32>>,
}

impl Grid {
    fn cell_of(&self, x: i64, y: i64) -> Option<usize> {
        if self.cells.is_empty() {
            return None;
        }
        let cx = (x - self.min_x).div_euclid(self.cell);
        let cy = (y - self.min_y).div_euclid(self.cell);
        if cx < 0 || cy < 0 || cx >= self.nx || cy >= self.ny {
            return None;
        }
        usize::try_from(cy * self.nx + cx).ok()
    }
}

/// Why no path was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathError {
    /// The start is not on a walkable face.
    StartOffMesh,
    /// The goal is not on a walkable face.
    GoalOffMesh,
    /// Start and goal are on walkable faces that are not connected.
    Unreachable,
}

/// A planned path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Path {
    /// Corners after the start, ending at the height-snapped goal. A start
    /// just off the mesh (ADR-0010 amendment 11) gets its entry point first.
    pub corners: Vec<[i32; 3]>,
    /// The walkable faces the path runs through, start face first.
    pub corridor: Vec<u32>,
    /// Ground length from the start through every corner, in millimetres
    /// (sum of floored segment lengths).
    pub length_mm: u64,
}

/// Where a point is, relative to the walkmesh.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointClass {
    /// On a walkable face (the one [`AreaWalkmesh::locate_walkable`] picks).
    Walkable(u32),
    /// Only on non-walkable faces.
    NonWalkable,
    /// On no locatable face.
    Outside,
}

/// The walkmesh of one area. See the module docs.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct AreaWalkmesh {
    vertices: Vec<[i32; 3]>,
    faces: Vec<Face>,
    grid: Grid,
    stats: WalkmeshStats,
    /// The edges of the floor a body keeps clear of: derived from the mesh
    /// when first asked for, and never saved.
    #[serde(skip)]
    walls: std::sync::OnceLock<walls::Walls>,
}

fn clamp_i32(v: i64) -> i32 {
    // MAX_ABS_COORD_MM fits an i32 (geometry.rs asserts it).
    i32::try_from(v.clamp(-MAX_ABS_COORD_MM, MAX_ABS_COORD_MM)).unwrap_or(0)
}

fn quantise_counted(v: f32, stats: &mut WalkmeshStats) -> i32 {
    if v.is_nan() {
        stats.nan_coordinates += 1;
    }
    let q = quantise_mm(v);
    if i64::from(q).abs() == MAX_ABS_COORD_MM {
        stats.saturated_coordinates += 1;
    }
    q
}

fn sub3(a: [i32; 3], b: [i32; 3]) -> [i128; 3] {
    [
        i128::from(a[0]) - i128::from(b[0]),
        i128::from(a[1]) - i128::from(b[1]),
        i128::from(a[2]) - i128::from(b[2]),
    ]
}

fn cross3(u: [i128; 3], v: [i128; 3]) -> [i128; 3] {
    [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ]
}

fn xy(p: [i32; 3]) -> Point2 {
    Point2::new(p[0], p[1])
}

/// Ground distance between two points, floored, in millimetres.
fn dist(a: Point2, b: Point2) -> u64 {
    let dx = (i64::from(a.x) - i64::from(b.x)).unsigned_abs();
    let dy = (i64::from(a.y) - i64::from(b.y)).unsigned_abs();
    // Each difference is below 2^32, so each square is below 2^64; the sum
    // is computed in u128 and is below 2^65, its root below 2^33.
    let sq = u128::from(dx) * u128::from(dx) + u128::from(dy) * u128::from(dy);
    u64::try_from(sq.isqrt()).unwrap_or(u64::MAX)
}

fn midpoint(a: Point2, b: Point2) -> Point2 {
    let m = |p: i32, q: i32| -> i32 {
        i32::try_from((i64::from(p) + i64::from(q)).div_euclid(2)).unwrap_or(0)
    };
    Point2::new(m(a.x, b.x), m(a.y, b.y))
}

/// The point of segment `a..b` closest to `p` (rounded to the millimetre).
fn closest_on_segment(p: Point2, a: Point2, b: Point2) -> Point2 {
    let (ax, ay) = (i128::from(a.x), i128::from(a.y));
    let (dx, dy) = (i128::from(b.x) - ax, i128::from(b.y) - ay);
    let len2 = dx * dx + dy * dy;
    let dot = (i128::from(p.x) - ax) * dx + (i128::from(p.y) - ay) * dy;
    if len2 == 0 || dot <= 0 {
        return a;
    }
    if dot >= len2 {
        return b;
    }
    let c = |v: i128| i32::try_from(v).unwrap_or(0);
    Point2::new(
        c(ax + round_div(dx * dot, len2)),
        c(ay + round_div(dy * dot, len2)),
    )
}

/// How far the side `r..s` overlaps the side `p..q` when the two lie along
/// one line within `tol` millimetres (a T-junction or a shifted border), or
/// `None`. The value is the overlap along `p..q` in dot-product units (the
/// overlap length times the length of `p..q`), so values for one `p..q`
/// compare. Rules: the endpoints of each side lie within `tol` of the other's
/// line on the ground; the sides overlap by at least half of the shorter
/// one; their heights at the middle of the overlap differ by at most `tol`.
fn side_overlap(p: [i32; 3], q: [i32; 3], r: [i32; 3], s: [i32; 3], tol: i64) -> Option<i128> {
    side_overlap_with(p, q, r, s, tol, Some(tol))
}

/// [`side_overlap`] with its own height tolerance: `None` ignores the heights
/// (two floors a riser apart share a ground line, not a height).
fn side_overlap_with(
    p: [i32; 3],
    q: [i32; 3],
    r: [i32; 3],
    s: [i32; 3],
    tol: i64,
    height_tol: Option<i64>,
) -> Option<i128> {
    let v = |a: [i32; 3]| [i128::from(a[0]), i128::from(a[1]), i128::from(a[2])];
    let (p, q, r, s) = (v(p), v(q), v(r), v(s));
    let (dx, dy) = (q[0] - p[0], q[1] - p[1]);
    let (ex, ey) = (s[0] - r[0], s[1] - r[1]);
    let len2 = dx * dx + dy * dy;
    let len2_b = ex * ex + ey * ey;
    if len2 == 0 || len2_b == 0 {
        return None;
    }
    let tol2 = i128::from(tol) * i128::from(tol);
    let off_line = |origin: [i128; 3], ux: i128, uy: i128, l2: i128, a: [i128; 3]| {
        let cross = ux * (a[1] - origin[1]) - uy * (a[0] - origin[0]);
        cross * cross > tol2 * l2
    };
    if off_line(p, dx, dy, len2, r)
        || off_line(p, dx, dy, len2, s)
        || off_line(r, ex, ey, len2_b, p)
        || off_line(r, ex, ey, len2_b, q)
    {
        return None;
    }
    let tr = (r[0] - p[0]) * dx + (r[1] - p[1]) * dy;
    let ts = (s[0] - p[0]) * dx + (s[1] - p[1]) * dy;
    let (lo, hi) = (tr.min(ts), tr.max(ts));
    let from = lo.max(0);
    let to = hi.min(len2);
    let overlap = to - from;
    if overlap <= 0 || 2 * overlap < len2.min(hi - lo) {
        return None;
    }
    let mid = (from + to) / 2;
    let Some(height_tol) = height_tol else {
        return Some(overlap);
    };
    let z_a = p[2] + (q[2] - p[2]) * mid / len2;
    let z_b = r[2] + (s[2] - r[2]) * (mid - tr) / (ts - tr);
    ((z_a - z_b).abs() <= i128::from(height_tol)).then_some(overlap)
}
/// `round(n / d)` to the nearest integer, exact halves towards +infinity.
fn round_div(mut n: i128, mut d: i128) -> i128 {
    if d < 0 {
        n = -n;
        d = -d;
    }
    (2 * n + d).div_euclid(2 * d)
}

type EdgeKey = ([i32; 3], [i32; 3]);
/// A side of a face: the face and the side number.
type Side = (u32, usize);

impl AreaWalkmesh {
    /// Builds the area walkmesh from its rooms (see the module docs).
    #[must_use]
    pub fn build(rooms: &[RoomWalkmesh<'_>], surface: &SurfaceTable) -> Self {
        let mut mesh = Self::default();
        mesh.stats.rooms = rooms.len();
        // (room, local face index) -> global face index, for transitions.
        let mut transitions: Vec<(u32, u32, u8, i32)> = Vec::new();
        for room in rooms {
            let wok = room.walkmesh;
            let base = mesh.vertices.len();
            for v in &wok.vertices {
                let q = [
                    quantise_counted(v[0], &mut mesh.stats),
                    quantise_counted(v[1], &mut mesh.stats),
                    quantise_counted(v[2], &mut mesh.stats),
                ];
                mesh.vertices.push(q);
            }
            let mut local: Vec<Option<u32>> = Vec::with_capacity(wok.faces.len());
            for (i, idx) in wok.faces.iter().enumerate() {
                let in_range = idx.iter().all(|&k| (k as usize) < wok.vertices.len());
                let global = |k: u32| u32::try_from(base + k as usize).ok();
                let (Some(a), Some(b), Some(c)) = (global(idx[0]), global(idx[1]), global(idx[2]))
                else {
                    mesh.stats.bad_vertex_index += 1;
                    local.push(None);
                    continue;
                };
                if !in_range {
                    mesh.stats.bad_vertex_index += 1;
                    local.push(None);
                    continue;
                }
                let material = wok.materials.get(i).copied().unwrap_or(u32::MAX);
                let id = u32::try_from(mesh.faces.len()).unwrap_or(u32::MAX);
                local.push(Some(id));
                let classified = mesh.classify([a, b, c], material, room.room, surface);
                mesh.faces.push(classified);
            }
            for edge in &wok.edges {
                if edge.transition < 0 || edge.index < 0 {
                    continue;
                }
                mesh.stats.transition_edges += 1;
                let face = usize::try_from(edge.index / 3).unwrap_or(usize::MAX);
                let side = u8::try_from(edge.index % 3).unwrap_or(0);
                if let Some(Some(global)) = local.get(face) {
                    transitions.push((room.room, *global, side, edge.transition));
                } else {
                    mesh.stats.transition_edges_unmatched += 1;
                }
            }
        }
        mesh.stats.faces = mesh.faces.len();
        mesh.link_exact();
        mesh.link_snapped();
        mesh.link_slivers(surface);
        mesh.link_transitions(&transitions);
        mesh.link_risers();
        mesh.link_sliver_chains(surface);
        mesh.stats.boundary_edges = mesh
            .faces
            .iter()
            .filter(|f| f.class == FaceClass::Walkable && f.locatable)
            .map(|f| f.neighbours.iter().filter(|n| n.is_none()).count())
            .sum();
        for (room, face, side, target) in transitions {
            let other_room = mesh.faces[face as usize].neighbours[usize::from(side)]
                .map(|n| mesh.faces[n as usize].room);
            if other_room.is_none_or(|r| r == room) {
                mesh.stats.transition_edges_unmatched += 1;
                if !mesh.pathable(face) {
                    mesh.stats.transition_unmatched_unpathable += 1;
                } else if !u32::try_from(target).is_ok_and(|t| {
                    mesh.faces
                        .iter()
                        .enumerate()
                        .any(|(i, f)| f.room == t && mesh.pathable(i as u32))
                }) {
                    mesh.stats.transition_unmatched_no_target += 1;
                }
            }
        }
        mesh.build_grid();
        mesh
    }

    fn classify(&mut self, v: [u32; 3], material: u32, room: u32, surface: &SurfaceTable) -> Face {
        let [a, b, c] = v.map(|i| self.vertices[i as usize]);
        let repeated = v[0] == v[1] || v[1] == v[2] || v[0] == v[2];
        let normal = cross3(sub3(b, a), sub3(c, a));
        let degenerate = repeated || normal == [0, 0, 0];
        let class = if degenerate {
            self.stats.degenerate += 1;
            FaceClass::Degenerate
        } else {
            match surface.walkable(material) {
                Some(true) => {
                    self.stats.walkable += 1;
                    FaceClass::Walkable
                }
                Some(false) => {
                    self.stats.non_walkable += 1;
                    FaceClass::NonWalkable
                }
                None => {
                    self.stats.unknown_material += 1;
                    self.stats.non_walkable += 1;
                    FaceClass::NonWalkable
                }
            }
        };
        let locatable = !degenerate && normal[2] != 0;
        if !degenerate && !locatable {
            self.stats.vertical += 1;
        }
        Face {
            v,
            material,
            room,
            class,
            locatable,
            neighbours: [None; 3],
        }
    }

    fn side_points(&self, face: u32, side: usize) -> ([i32; 3], [i32; 3]) {
        let f = &self.faces[face as usize];
        (
            self.vertices[f.v[side] as usize],
            self.vertices[f.v[(side + 1) % 3] as usize],
        )
    }

    /// The part of side `side` of face `u` that is open to its neighbour
    /// `v`: the side itself when `v`'s matching side is as long, else the
    /// overlap of the two (a T-junction or a shifted border links a short
    /// side to part of a longer one; the way through is only the overlap).
    /// The endpoints come back in the order of `side_points(u, side)`.
    fn open_side(&self, u: u32, side: usize, v: u32) -> (Point2, Point2) {
        let (a3, b3) = self.side_points(u, side);
        let (a, b) = (xy(a3), xy(b3));
        let Some(other) = (0..3).find(|&k| self.faces[v as usize].neighbours[k] == Some(u)) else {
            return (a, b);
        };
        let (c3, d3) = self.side_points(v, other);
        let (c, d) = (
            closest_on_segment(xy(c3), a, b),
            closest_on_segment(xy(d3), a, b),
        );
        let (dx, dy) = (
            i128::from(b.x) - i128::from(a.x),
            i128::from(b.y) - i128::from(a.y),
        );
        let along = |p: Point2| {
            (i128::from(p.x) - i128::from(a.x)) * dx + (i128::from(p.y) - i128::from(a.y)) * dy
        };
        let (lo, hi) = if along(c) <= along(d) { (c, d) } else { (d, c) };
        if lo == hi { (a, b) } else { (lo, hi) }
    }

    fn pathable(&self, face: u32) -> bool {
        let f = &self.faces[face as usize];
        f.class == FaceClass::Walkable && f.locatable
    }

    fn link(&mut self, a: (u32, usize), b: (u32, usize)) {
        self.faces[a.0 as usize].neighbours[a.1] = Some(b.0);
        self.faces[b.0 as usize].neighbours[b.1] = Some(a.0);
    }

    fn link_exact(&mut self) {
        let mut edges: BTreeMap<EdgeKey, Vec<(u32, usize)>> = BTreeMap::new();
        for face in 0..self.faces.len() {
            let face = u32::try_from(face).unwrap_or(u32::MAX);
            if !self.pathable(face) {
                continue;
            }
            for side in 0..3 {
                let (p, q) = self.side_points(face, side);
                let key = if p <= q { (p, q) } else { (q, p) };
                edges.entry(key).or_default().push((face, side));
            }
        }
        for sides in edges.values() {
            if sides.len() > 2 {
                self.stats.non_manifold_edges += 1;
            }
            for pair in sides.as_chunks::<2>().0 {
                if pair[0].0 != pair[1].0 {
                    self.link(pair[0], pair[1]);
                    self.stats.edges_exact += 1;
                }
            }
        }
    }

    fn link_snapped(&mut self) {
        let bucket = i64::from(SNAP_MM) * 4;
        let mut open: Vec<(u32, usize)> = Vec::new();
        for face in 0..self.faces.len() {
            let face = u32::try_from(face).unwrap_or(u32::MAX);
            if !self.pathable(face) {
                continue;
            }
            for (side, next) in self.faces[face as usize].neighbours.iter().enumerate() {
                if next.is_none() {
                    open.push((face, side));
                }
            }
        }
        let key_of = |p: [i32; 3], q: [i32; 3]| -> (i64, i64) {
            let mx = (i64::from(p[0]) + i64::from(q[0])).div_euclid(2);
            let my = (i64::from(p[1]) + i64::from(q[1])).div_euclid(2);
            (mx.div_euclid(bucket), my.div_euclid(bucket))
        };
        let mut buckets: BTreeMap<(i64, i64), Vec<(u32, usize)>> = BTreeMap::new();
        for &(face, side) in &open {
            let (p, q) = self.side_points(face, side);
            buckets.entry(key_of(p, q)).or_default().push((face, side));
        }
        let near = |a: [i32; 3], b: [i32; 3]| -> Option<i64> {
            let mut total = 0_i64;
            for k in 0..3 {
                let d = (i64::from(a[k]) - i64::from(b[k])).abs();
                if d > i64::from(SNAP_MM) {
                    return None;
                }
                total += d;
            }
            Some(total)
        };
        for &(face, side) in &open {
            if self.faces[face as usize].neighbours[side].is_some() {
                continue;
            }
            let (p, q) = self.side_points(face, side);
            if p == q {
                continue;
            }
            let room = self.faces[face as usize].room;
            let (kx, ky) = key_of(p, q);
            let mut best: Option<(i64, u32, usize)> = None;
            for dx in -1..=1 {
                for dy in -1..=1 {
                    let Some(list) = buckets.get(&(kx + dx, ky + dy)) else {
                        continue;
                    };
                    for &(other, other_side) in list {
                        let of = &self.faces[other as usize];
                        if other == face || of.room == room || of.neighbours[other_side].is_some() {
                            continue;
                        }
                        let (r, s) = self.side_points(other, other_side);
                        let reversed = near(p, s).zip(near(q, r)).map(|(x, y)| x + y);
                        let same = near(p, r).zip(near(q, s)).map(|(x, y)| x + y);
                        let Some(score) = [reversed, same].into_iter().flatten().min() else {
                            continue;
                        };
                        let candidate = (score, other, other_side);
                        if best.is_none_or(|b| candidate < b) {
                            best = Some(candidate);
                        }
                    }
                }
            }
            if let Some((_, other, other_side)) = best {
                self.link((face, side), (other, other_side));
                self.stats.edges_snapped += 1;
            }
        }
    }

    /// Joins the T-junctions that the content stitches with a zero-area face:
    /// a walkable-material triangle whose three corners lie on one line, whose
    /// long side is a side of one walkable face and whose short sides are sides
    /// of others. The long face gets the short face with the longer side (one
    /// neighbour per side, as in the overlap pass of [`Self::link_transitions`]);
    /// the walk across is held to the overlap as for any partly shared border.
    fn link_slivers(&mut self, surface: &SurfaceTable) {
        let key = |p: [i32; 3], q: [i32; 3]| if p <= q { (p, q) } else { (q, p) };
        let mut open: BTreeMap<EdgeKey, (u32, usize)> = BTreeMap::new();
        for face in 0..self.faces.len() {
            let id = u32::try_from(face).unwrap_or(u32::MAX);
            if !self.pathable(id) {
                continue;
            }
            for side in 0..3 {
                if self.faces[face].neighbours[side].is_none() {
                    let (p, q) = self.side_points(id, side);
                    open.entry(key(p, q)).or_insert((id, side));
                }
            }
        }
        for face in 0..self.faces.len() {
            let f = &self.faces[face];
            if f.class != FaceClass::Degenerate
                || f.v[0] == f.v[1]
                || f.v[1] == f.v[2]
                || f.v[0] == f.v[2]
                || surface.walkable(f.material) != Some(true)
            {
                continue;
            }
            let [a, b, c] = f.v.map(|i| self.vertices[i as usize]);
            let along = |p: [i32; 3], q: [i32; 3]| {
                (0..3)
                    .map(|k| (i64::from(p[k]) - i64::from(q[k])).abs())
                    .sum::<i64>()
            };
            // The long side is the one between the two outer corners.
            let mut sides = [
                (along(a, b), a, b, c),
                (along(b, c), b, c, a),
                (along(c, a), c, a, b),
            ];
            sides.sort_by_key(|s| Reverse(s.0));
            let (_, p, q, m) = sides[0];
            let Some(&long) = open.get(&key(p, q)) else {
                continue;
            };
            let mut shorts = [(along(p, m), key(p, m)), (along(m, q), key(m, q))];
            shorts.sort_by_key(|s| Reverse(s.0));
            let Some(&short) = shorts.iter().find_map(|s| open.get(&s.1)) else {
                continue;
            };
            if long.0 == short.0
                || self.faces[long.0 as usize].neighbours[long.1].is_some()
                || self.faces[short.0 as usize].neighbours[short.1].is_some()
            {
                continue;
            }
            self.link(long, short);
            self.stats.edges_snapped += 1;
        }
    }

    /// Joins the T-junctions that the content stitches with a **chain** of
    /// faces of walkable material with no ground area (zero-area or upright):
    /// two or more collinear ones that share sides, so that no single one has
    /// a walkable face on both its long side and a short side (the case
    /// [`Self::link_slivers`] takes) and the riser pass sees floors that
    /// already connect. Hrakert Station's east door (`manm28aa`, room 7) is
    /// two upright ones; the WOK adjacency table links the floors through
    /// them. Runs after [`Self::link_risers`]. The
    /// open walkable sides whose two corners are corners of the chain are
    /// split by the side of the line their face lies on; pairs across the
    /// line are linked by the largest overlap first, one neighbour per side,
    /// ties to the lowest face and side. A chain of one is left alone.
    fn link_sliver_chains(&mut self, surface: &SurfaceTable) {
        let key = |p: [i32; 3], q: [i32; 3]| if p <= q { (p, q) } else { (q, p) };
        let slivers: Vec<u32> = (0..self.faces.len())
            .filter_map(|face| {
                let f = &self.faces[face];
                let distinct = f.v[0] != f.v[1] && f.v[1] != f.v[2] && f.v[0] != f.v[2];
                ((f.class == FaceClass::Degenerate
                    || (f.class == FaceClass::Walkable && !f.locatable))
                    && distinct
                    && surface.walkable(f.material) == Some(true))
                .then(|| u32::try_from(face).unwrap_or(u32::MAX))
            })
            .collect();
        if slivers.len() < 2 {
            return;
        }
        // Group the slivers that share a side (union-find over list positions).
        let mut parent: Vec<usize> = (0..slivers.len()).collect();
        fn root(parent: &mut [usize], mut i: usize) -> usize {
            while parent[i] != i {
                parent[i] = parent[parent[i]];
                i = parent[i];
            }
            i
        }
        let mut by_edge: BTreeMap<EdgeKey, usize> = BTreeMap::new();
        for (i, &s) in slivers.iter().enumerate() {
            let [a, b, c] = self.faces[s as usize].v.map(|k| self.vertices[k as usize]);
            for (p, q) in [(a, b), (b, c), (c, a)] {
                match by_edge.get(&key(p, q)) {
                    Some(&j) => {
                        let (ri, rj) = (root(&mut parent, i), root(&mut parent, j));
                        if ri != rj {
                            parent[ri.max(rj)] = ri.min(rj);
                        }
                    }
                    None => {
                        by_edge.insert(key(p, q), i);
                    }
                }
            }
        }
        let mut groups: BTreeMap<usize, Vec<u32>> = BTreeMap::new();
        for (i, &s) in slivers.iter().enumerate() {
            let r = root(&mut parent, i);
            groups.entry(r).or_default().push(s);
        }
        for group in groups.values().filter(|g| g.len() >= 2) {
            let corners: std::collections::BTreeSet<[i32; 3]> = group
                .iter()
                .flat_map(|&s| self.faces[s as usize].v.map(|k| self.vertices[k as usize]))
                .collect();
            let (Some(&lo), Some(&hi)) = (corners.first(), corners.last()) else {
                continue;
            };
            let (dx, dy) = (
                i64::from(hi[0]) - i64::from(lo[0]),
                i64::from(hi[1]) - i64::from(lo[1]),
            );
            if dx == 0 && dy == 0 {
                continue;
            }
            // Position along the line and the side of the line (2D cross).
            let along = |p: [i32; 3]| {
                (i64::from(p[0]) - i64::from(lo[0])) * dx
                    + (i64::from(p[1]) - i64::from(lo[1])) * dy
            };
            let cross = |p: [i32; 3]| {
                dx * (i64::from(p[1]) - i64::from(lo[1]))
                    - dy * (i64::from(p[0]) - i64::from(lo[0]))
            };
            if corners.iter().any(|&p| cross(p) != 0) {
                continue;
            }
            let mut left: Vec<(Side, i64, i64)> = Vec::new();
            let mut right: Vec<(Side, i64, i64)> = Vec::new();
            for face in 0..self.faces.len() {
                let id = u32::try_from(face).unwrap_or(u32::MAX);
                if !self.pathable(id) {
                    continue;
                }
                for side in 0..3 {
                    if self.faces[face].neighbours[side].is_some() {
                        continue;
                    }
                    let (p, q) = self.side_points(id, side);
                    if !corners.contains(&p) || !corners.contains(&q) {
                        continue;
                    }
                    let third = self.vertices[self.faces[face].v[(side + 2) % 3] as usize];
                    let (a, b) = (along(p).min(along(q)), along(p).max(along(q)));
                    match cross(third).signum() {
                        1 => left.push(((id, side), a, b)),
                        -1 => right.push(((id, side), a, b)),
                        _ => {}
                    }
                }
            }
            let mut pairs: Vec<(Reverse<i64>, Side, Side)> = Vec::new();
            for &(l, la, lb) in &left {
                for &(r, ra, rb) in &right {
                    let overlap = lb.min(rb) - la.max(ra);
                    if overlap > 0 && l.0 != r.0 {
                        pairs.push((Reverse(overlap), l, r));
                    }
                }
            }
            pairs.sort();
            for (_, l, r) in pairs {
                if self.faces[l.0 as usize].neighbours[l.1].is_none()
                    && self.faces[r.0 as usize].neighbours[r.1].is_none()
                {
                    self.link(l, r);
                    self.stats.edges_snapped += 1;
                }
            }
        }
    }

    /// For each face, the lowest face number of the connected piece of
    /// pathable faces it belongs to under the links made so far (`u32::MAX`
    /// for a face that is not pathable).
    fn components(&self) -> Vec<u32> {
        let mut component = vec![u32::MAX; self.faces.len()];
        for start in 0..self.faces.len() {
            let id = u32::try_from(start).unwrap_or(u32::MAX);
            if !self.pathable(id) || component[start] != u32::MAX {
                continue;
            }
            component[start] = id;
            let mut stack = vec![id];
            while let Some(face) = stack.pop() {
                for next in self.faces[face as usize].neighbours.into_iter().flatten() {
                    if component[next as usize] == u32::MAX {
                        component[next as usize] = id;
                        stack.push(next);
                    }
                }
            }
        }
        component
    }

    /// Joins the floors that a vertical step of walkable material separates.
    ///
    /// A riser is a face of walkable material that stands upright (no ground
    /// area, so it is never located): the content lists it as the neighbour
    /// of the floor above and of the floor below, and the floors meet it
    /// along its top and bottom edges. Risers that share an edge are one
    /// cluster. A cluster is used only when the floors it touches are not
    /// already one connected piece (a cluster inside one piece is a wall, and
    /// adding a way across it would shortcut the content's own routes).
    /// Within such a cluster, an open side of a locatable walkable face that
    /// is exactly a side of the cluster joins the open side of another face
    /// of the cluster that lies along the same ground line and overlaps it
    /// (within [`SNAP_MM`], by at least half of the shorter side); the
    /// heights are not compared. The largest overlap goes first, then the
    /// lowest faces and sides, one neighbour per side. Movement and portals
    /// are held to the overlap, as for any partly shared border. Runs after
    /// the transition passes, on the sides they left open, with the pieces
    /// as they stand before it.
    fn link_risers(&mut self) {
        fn root(parent: &mut [usize], mut n: usize) -> usize {
            while parent[n] != n {
                parent[n] = parent[parent[n]];
                n = parent[n];
            }
            n
        }
        let key = |p: [i32; 3], q: [i32; 3]| if p <= q { (p, q) } else { (q, p) };
        let risers: Vec<u32> = (0..self.faces.len())
            .filter(|&i| {
                let f = &self.faces[i];
                f.class == FaceClass::Walkable && !f.locatable
            })
            .map(|i| u32::try_from(i).unwrap_or(u32::MAX))
            .collect();
        if risers.is_empty() {
            return;
        }
        let mut sides: BTreeMap<EdgeKey, Vec<usize>> = BTreeMap::new();
        for (n, &face) in risers.iter().enumerate() {
            for side in 0..3 {
                let (p, q) = self.side_points(face, side);
                sides.entry(key(p, q)).or_default().push(n);
            }
        }
        let mut parent: Vec<usize> = (0..risers.len()).collect();
        for members in sides.values() {
            for pair in members.windows(2) {
                let (a, b) = (root(&mut parent, pair[0]), root(&mut parent, pair[1]));
                parent[a.max(b)] = a.min(b);
            }
        }
        let mut clusters: BTreeMap<usize, Vec<(u32, usize)>> = BTreeMap::new();
        for face in 0..self.faces.len() {
            let id = u32::try_from(face).unwrap_or(u32::MAX);
            if !self.pathable(id) {
                continue;
            }
            for side in 0..3 {
                if self.faces[face].neighbours[side].is_some() {
                    continue;
                }
                let (p, q) = self.side_points(id, side);
                if let Some(members) = sides.get(&key(p, q)) {
                    let cluster = root(&mut parent, members[0]);
                    clusters.entry(cluster).or_default().push((id, side));
                }
            }
        }
        let component = self.components();
        let mut candidates: Vec<(Reverse<i128>, Side, Side)> = Vec::new();
        for touching in clusters.values() {
            // A cluster whose floors are already one connected piece is a
            // wall or a decoration, not the only way across: leave it.
            let first = component[touching[0].0 as usize];
            if touching
                .iter()
                .all(|&(face, _)| component[face as usize] == first)
            {
                continue;
            }
            for (i, &a) in touching.iter().enumerate() {
                for &b in &touching[i + 1..] {
                    if a.0 == b.0 {
                        continue;
                    }
                    let (p, q) = self.side_points(a.0, a.1);
                    let (r, s) = self.side_points(b.0, b.1);
                    if let Some(overlap) = side_overlap_with(p, q, r, s, i64::from(SNAP_MM), None) {
                        candidates.push((Reverse(overlap), a, b));
                    }
                }
            }
        }
        candidates.sort();
        for (_, a, b) in candidates {
            if self.faces[a.0 as usize].neighbours[a.1].is_none()
                && self.faces[b.0 as usize].neighbours[b.1].is_none()
            {
                self.link(a, b);
                self.stats.edges_snapped += 1;
            }
        }
    }

    /// Links the sides that carry a room transition and are still open to an
    /// open side of the room the transition names, within
    /// [`TRANSITION_SNAP_MM`] per axis (the closest candidate; ties to the
    /// lowest face and side). Transitions are taken in room, face and side
    /// order, so the result is deterministic. Sides on faces that cannot be
    /// walked, and rooms that have no walkable face, are left alone.
    fn link_transitions(&mut self, transitions: &[(u32, u32, u8, i32)]) {
        let near = |a: [i32; 3], b: [i32; 3]| -> Option<i64> {
            let mut total = 0_i64;
            for k in 0..3 {
                let d = (i64::from(a[k]) - i64::from(b[k])).abs();
                if d > i64::from(TRANSITION_SNAP_MM) {
                    return None;
                }
                total += d;
            }
            Some(total)
        };
        let mut open_by_room: BTreeMap<u32, Vec<(u32, usize)>> = BTreeMap::new();
        for face in 0..self.faces.len() {
            let id = u32::try_from(face).unwrap_or(u32::MAX);
            if !self.pathable(id) {
                continue;
            }
            for side in 0..3 {
                if self.faces[face].neighbours[side].is_none() {
                    open_by_room
                        .entry(self.faces[face].room)
                        .or_default()
                        .push((id, side));
                }
            }
        }
        for &(room, face, side, target) in transitions {
            let side = usize::from(side);
            let Ok(target) = u32::try_from(target) else {
                continue;
            };
            if target == room
                || !self.pathable(face)
                || self.faces[face as usize].neighbours[side].is_some()
            {
                continue;
            }
            let Some(candidates) = open_by_room.get(&target) else {
                continue;
            };
            let (p, q) = self.side_points(face, side);
            if p == q {
                continue;
            }
            let mut best: Option<(i64, u32, usize)> = None;
            for &(other, other_side) in candidates {
                if self.faces[other as usize].neighbours[other_side].is_some() {
                    continue;
                }
                let (r, s) = self.side_points(other, other_side);
                let reversed = near(p, s).zip(near(q, r)).map(|(x, y)| x + y);
                let same = near(p, r).zip(near(q, s)).map(|(x, y)| x + y);
                let Some(score) = [reversed, same].into_iter().flatten().min() else {
                    continue;
                };
                let candidate = (score, other, other_side);
                if best.is_none_or(|b| candidate < b) {
                    best = Some(candidate);
                }
            }
            if let Some((_, other, other_side)) = best {
                self.link((face, side), (other, other_side));
                self.stats.edges_snapped += 1;
                self.stats.transition_edges_wide += 1;
            }
        }
        // Second pass: a side whose counterpart is a longer or shifted side
        // of the target room (a T-junction: the endpoints do not meet, the
        // sides overlap along one line).
        for &(room, face, side, target) in transitions {
            let side = usize::from(side);
            let Ok(target) = u32::try_from(target) else {
                continue;
            };
            if target == room
                || !self.pathable(face)
                || self.faces[face as usize].neighbours[side].is_some()
            {
                continue;
            }
            let Some(candidates) = open_by_room.get(&target) else {
                continue;
            };
            let (p, q) = self.side_points(face, side);
            if p == q {
                continue;
            }
            let mut best: Option<(Reverse<i128>, u32, usize)> = None;
            for &(other, other_side) in candidates {
                if self.faces[other as usize].neighbours[other_side].is_some() {
                    continue;
                }
                let (r, s) = self.side_points(other, other_side);
                let Some(overlap) = side_overlap(p, q, r, s, i64::from(TRANSITION_SNAP_MM)) else {
                    continue;
                };
                let candidate = (Reverse(overlap), other, other_side);
                if best.is_none_or(|b| candidate < b) {
                    best = Some(candidate);
                }
            }
            if let Some((_, other, other_side)) = best {
                self.link((face, side), (other, other_side));
                self.stats.edges_snapped += 1;
                self.stats.transition_edges_partial += 1;
            }
        }
    }

    fn build_grid(&mut self) {
        let mut bounds: Option<(i64, i64, i64, i64)> = None;
        for f in self.faces.iter().filter(|f| f.locatable) {
            for &i in &f.v {
                let p = self.vertices[i as usize];
                let (x, y) = (i64::from(p[0]), i64::from(p[1]));
                bounds = Some(match bounds {
                    None => (x, y, x, y),
                    Some((a, b, c, d)) => (a.min(x), b.min(y), c.max(x), d.max(y)),
                });
            }
        }
        let Some((min_x, min_y, max_x, max_y)) = bounds else {
            return;
        };
        let extent = (max_x - min_x).max(max_y - min_y) + 1;
        let cell = MIN_GRID_CELL_MM.max((extent + MAX_GRID_DIM - 1) / MAX_GRID_DIM);
        let nx = (max_x - min_x) / cell + 1;
        let ny = (max_y - min_y) / cell + 1;
        let total = usize::try_from(nx * ny).unwrap_or(0);
        let mut grid = Grid {
            min_x,
            min_y,
            cell,
            nx,
            ny,
            cells: vec![Vec::new(); total],
        };
        for (id, f) in self.faces.iter().enumerate() {
            if !f.locatable {
                continue;
            }
            let pts = f.v.map(|i| self.vertices[i as usize]);
            let lo_x = pts.iter().map(|p| i64::from(p[0])).min().unwrap_or(0);
            let hi_x = pts.iter().map(|p| i64::from(p[0])).max().unwrap_or(0);
            let lo_y = pts.iter().map(|p| i64::from(p[1])).min().unwrap_or(0);
            let hi_y = pts.iter().map(|p| i64::from(p[1])).max().unwrap_or(0);
            let id = u32::try_from(id).unwrap_or(u32::MAX);
            for cy in (lo_y - min_y) / cell..=(hi_y - min_y) / cell {
                for cx in (lo_x - min_x) / cell..=(hi_x - min_x) / cell {
                    if let Ok(i) = usize::try_from(cy * nx + cx) {
                        grid.cells[i].push(id);
                    }
                }
            }
        }
        self.stats.grid_cell_mm = cell;
        self.stats.grid_cells = grid.cells.len();
        self.stats.max_faces_per_cell = grid.cells.iter().map(Vec::len).max().unwrap_or(0);
        self.grid = grid;
    }

    /// Build counts.
    #[must_use]
    pub fn stats(&self) -> &WalkmeshStats {
        &self.stats
    }

    /// Number of faces kept.
    #[must_use]
    pub fn face_count(&self) -> usize {
        self.faces.len()
    }

    /// Whether every index the mesh holds (face corners, neighbours, grid
    /// cells) is in range and the grid is shaped as the builder shapes it: a
    /// pure read, for the restore of a save (audit B4), where the mesh comes
    /// from a file. A built mesh always is.
    #[must_use]
    pub(crate) fn is_consistent(&self) -> bool {
        let (nv, nf) = (self.vertices.len(), self.faces.len());
        let face_ok = |f: &Face| {
            f.v.iter().all(|&i| (i as usize) < nv)
                && f.neighbours.iter().flatten().all(|&n| (n as usize) < nf)
        };
        let g = &self.grid;
        let grid_ok = g.cells.is_empty()
            || (g.cell >= 1
                && g.nx >= 1
                && g.ny >= 1
                && g.nx.checked_mul(g.ny).and_then(|n| usize::try_from(n).ok())
                    == Some(g.cells.len())
                && g.min_x.checked_add(g.nx.saturating_mul(g.cell)).is_some()
                && g.min_y.checked_add(g.ny.saturating_mul(g.cell)).is_some()
                && g.cells.iter().flatten().all(|&f| (f as usize) < nf));
        grid_ok
            && self.faces.iter().all(face_ok)
            && self.faces.iter().filter(|f| f.locatable).all(|f| {
                let [a, b, c] = f.v.map(|i| self.vertices[i as usize]);
                cross3(sub3(b, a), sub3(c, a))[2] != 0
            })
    }

    /// The class of a face.
    #[must_use]
    pub fn face_class(&self, face: u32) -> Option<FaceClass> {
        self.faces.get(face as usize).map(|f| f.class)
    }

    /// The walkable neighbours of a face, per side.
    #[must_use]
    pub fn neighbours(&self, face: u32) -> Option<[Option<u32>; 3]> {
        self.faces.get(face as usize).map(|f| f.neighbours)
    }

    /// The three quantised corners of a face.
    #[must_use]
    pub fn face_corners(&self, face: u32) -> Option<[[i32; 3]; 3]> {
        let f = self.faces.get(face as usize)?;
        Some(f.v.map(|i| self.vertices[i as usize]))
    }

    fn triangle(&self, face: u32) -> Triangle {
        let [a, b, c] = self.faces[face as usize]
            .v
            .map(|i| xy(self.vertices[i as usize]));
        Triangle::new(a, b, c)
    }

    /// Every locatable face whose closed triangle contains `(x, y)`, in face
    /// order.
    #[must_use]
    pub fn faces_containing(&self, x: i32, y: i32) -> Vec<u32> {
        let Some(cell) = self.grid.cell_of(i64::from(x), i64::from(y)) else {
            return Vec::new();
        };
        let p = Point2::new(x, y);
        self.grid.cells[cell]
            .iter()
            .copied()
            .filter(|&f| self.triangle(f).contains(p))
            .collect()
    }

    /// Height of the plane of `face` at `(x, y)`, in millimetres (see the
    /// module docs for the rounding). `None` for a face that is not
    /// locatable.
    #[must_use]
    pub fn height(&self, face: u32, x: i32, y: i32) -> Option<i32> {
        let f = self.faces.get(face as usize)?;
        if !f.locatable {
            return None;
        }
        let [a, b, c] = f.v.map(|i| self.vertices[i as usize]);
        let n = cross3(sub3(b, a), sub3(c, a));
        let num =
            n[0] * (i128::from(x) - i128::from(a[0])) + n[1] * (i128::from(y) - i128::from(a[1]));
        let z = i128::from(a[2]) - round_div(num, n[2]);
        let z = i64::try_from(z).unwrap_or(if z < 0 { i64::MIN } else { i64::MAX });
        Some(clamp_i32(z))
    }

    /// The walkable face under `(p[0], p[1])` whose height there is closest
    /// to `p[2]`; ties go to the lowest face index.
    #[must_use]
    pub fn locate_walkable(&self, p: [i32; 3]) -> Option<u32> {
        self.faces_containing(p[0], p[1])
            .into_iter()
            .filter(|&f| self.faces[f as usize].class == FaceClass::Walkable)
            .filter_map(|f| {
                let h = self.height(f, p[0], p[1])?;
                Some(((i64::from(h) - i64::from(p[2])).abs(), f))
            })
            .min()
            .map(|(_, f)| f)
    }

    /// The layout room (index into the area's `.lyt` rooms) of the walkable
    /// face under `p`: the room whose walkmesh holds it. `None` off the
    /// walkable mesh. Read-only; the room reverb picks its environment by it
    /// (audit B3).
    #[must_use]
    pub fn room_at(&self, p: [i32; 3]) -> Option<u32> {
        self.faces
            .get(self.locate_walkable(p)? as usize)
            .map(|f| f.room)
    }

    /// For each of the area's first `rooms` layout rooms, whether its walkmesh
    /// has a walkable face. Read-only; presentation (which rooms are drawn).
    #[must_use]
    pub fn rooms_with_floor(&self, rooms: usize) -> Vec<bool> {
        let mut out = vec![false; rooms];
        for (n, face) in (0u32..).zip(&self.faces) {
            if self.face_class(n) == Some(FaceClass::Walkable)
                && let Some(has) = out.get_mut(face.room as usize)
            {
                *has = true;
            }
        }
        out
    }

    /// Classifies a point (see [`PointClass`]).
    #[must_use]
    pub fn classify_point(&self, p: [i32; 3]) -> PointClass {
        if let Some(f) = self.locate_walkable(p) {
            return PointClass::Walkable(f);
        }
        if self.faces_containing(p[0], p[1]).is_empty() {
            PointClass::Outside
        } else {
            PointClass::NonWalkable
        }
    }

    /// `p` with its height replaced by the walkmesh height under it, if it is
    /// on a walkable face.
    #[must_use]
    pub fn snap(&self, p: [i32; 3]) -> Option<[i32; 3]> {
        let f = self.locate_walkable(p)?;
        Some([p[0], p[1], self.height(f, p[0], p[1])?])
    }

    /// The surface material (a `surfacemat.2da` row, as the WOK stored it) of
    /// face `face`. `None` for a face number past the mesh. Read-only; for
    /// presentation lookups such as footstep sounds.
    #[must_use]
    pub fn face_surface_material(&self, face: u32) -> Option<u32> {
        self.faces.get(face as usize).map(|f| f.material)
    }

    /// The surface material under `p`: that of the walkable face
    /// [`Self::locate_walkable`] finds. `None` off the walkable mesh.
    /// Read-only; the footstep sounds pick their sound set by it.
    #[must_use]
    pub fn surface_material_at(&self, p: [i32; 3]) -> Option<u32> {
        self.face_surface_material(self.locate_walkable(p)?)
    }

    /// Plans a path from `start` to `goal` (see the module docs).
    ///
    /// # Errors
    ///
    /// [`PathError`] when either end is off the walkable mesh or the two are
    /// not connected.
    pub fn find_path(&self, start: [i32; 3], goal: [i32; 3]) -> Result<Path, PathError> {
        self.find_path_avoiding(start, goal, &|_, _| false)
    }

    /// [`Self::find_path`] with ground segments the search may not walk
    /// (ADR-0015 amendment 20): `shut(p, q)` says whether the straight step
    /// from `p` to `q` is one. The search asks it for every leg from face to
    /// face; the corners pulled tight afterwards are the caller's to check.
    ///
    /// # Errors
    ///
    /// As [`Self::find_path`]; also [`PathError::Unreachable`] when every way
    /// runs over a shut segment.
    pub fn find_path_avoiding(
        &self,
        start: [i32; 3],
        goal: [i32; 3],
        shut: &dyn Fn([i64; 2], [i64; 2]) -> bool,
    ) -> Result<Path, PathError> {
        let (start_face, from) = self
            .locate_path_start(start)
            .ok_or(PathError::StartOffMesh)?;
        let mut path = self.find_path_on_mesh(start_face, from, goal, shut)?;
        if from != start {
            // Off the mesh: the first corner is the point the plan starts
            // from, so the first leg crosses only the gap (amendment 11).
            path.corners.insert(0, from);
            path.length_mm = path.length_mm.saturating_add(dist(xy(start), xy(from)));
        }
        Ok(path)
    }

    fn find_path_on_mesh(
        &self,
        start_face: u32,
        start: [i32; 3],
        goal: [i32; 3],
        shut: &dyn Fn([i64; 2], [i64; 2]) -> bool,
    ) -> Result<Path, PathError> {
        let goal_face = self.locate_walkable(goal).ok_or(PathError::GoalOffMesh)?;
        let goal_z = self.height(goal_face, goal[0], goal[1]).unwrap_or(goal[2]);
        let goal3 = [goal[0], goal[1], goal_z];
        let (s, g) = (xy(start), xy(goal3));
        if start_face == goal_face {
            return Ok(Path {
                corners: vec![goal3],
                corridor: vec![start_face],
                length_mm: dist(s, g),
            });
        }
        let corridor = self.astar(start_face, goal_face, s, g, shut)?;
        let portals = self.portals(&corridor, s, g);
        let points = funnel(&portals);
        let mut corners = Vec::with_capacity(points.len());
        let mut length = 0_u64;
        let mut previous = s;
        let mut hint = start[2];
        for (i, p) in points.iter().enumerate() {
            length = length.saturating_add(dist(previous, *p));
            previous = *p;
            let z = if i + 1 == points.len() {
                goal_z
            } else {
                corridor
                    .iter()
                    .copied()
                    .find(|&f| self.triangle(f).contains(*p))
                    .and_then(|f| self.height(f, p.x, p.y))
                    .unwrap_or(hint)
            };
            hint = z;
            corners.push([p.x, p.y, z]);
        }
        Ok(Path {
            corners,
            corridor,
            length_mm: length,
        })
    }

    /// The face a path from `p` starts on, and the point it is planned from.
    /// On the walkable mesh, that is the face under `p` and `p` itself. Off
    /// it, the walkable face whose edge is nearest on the ground within
    /// [`PATH_START_TOLERANCE_MM`] (ties: nearest in height, then lowest
    /// face), and the point of that edge nudged up to 10 mm into the face.
    /// [`Self::find_path`] makes that point the first corner (ADR-0010
    /// amendment 11).
    fn locate_path_start(&self, p: [i32; 3]) -> Option<(u32, [i32; 3])> {
        if let Some(f) = self.locate_walkable(p) {
            return Some((f, p));
        }
        let tol = i64::from(PATH_START_TOLERANCE_MM);
        let (x, y) = (i64::from(p[0]), i64::from(p[1]));
        let mut faces: Vec<u32> = [(-tol, -tol), (tol, -tol), (-tol, tol), (tol, tol)]
            .iter()
            .filter_map(|&(dx, dy)| self.grid.cell_of(x + dx, y + dy))
            .flat_map(|c| self.grid.cells[c].iter().copied())
            .filter(|&f| self.faces[f as usize].class == FaceClass::Walkable)
            .collect();
        faces.sort_unstable();
        faces.dedup();
        let pp = xy(p);
        let max2 = u64::try_from(tol * tol).unwrap_or(0);
        let mut best: Option<((u64, i64, u32), Point2)> = None;
        for f in faces {
            let t = self.triangle(f);
            for (a, b) in [(t.a, t.b), (t.b, t.c), (t.c, t.a)] {
                let q = closest_on_segment(pp, a, b);
                let d = dist(pp, q);
                if d.saturating_mul(d) > max2 {
                    continue;
                }
                let Some(h) = self.height(f, q.x, q.y) else {
                    continue;
                };
                let key = (d, (i64::from(h) - i64::from(p[2])).abs(), f);
                if best.is_none_or(|(k, _)| key < k) {
                    best = Some((key, q));
                }
            }
        }
        let ((_, _, f), q) = best?;
        let t = self.triangle(f);
        let centroid = [t.a, t.b, t.c]
            .iter()
            .fold([0_i64; 2], |s, v| {
                [s[0] + i64::from(v.x), s[1] + i64::from(v.y)]
            })
            .map(|v| v / 3);
        let (dx, dy) = (centroid[0] - i64::from(q.x), centroid[1] - i64::from(q.y));
        let len = i64::try_from(i128::from(dx * dx + dy * dy).isqrt()).unwrap_or(0);
        let step = |d: i64| if len > 10 { d * 10 / len } else { d };
        let nudged = Point2::new(
            i32::try_from(i64::from(q.x) + step(dx)).ok()?,
            i32::try_from(i64::from(q.y) + step(dy)).ok()?,
        );
        let at = if t.contains(nudged) { nudged } else { q };
        Some((f, [at.x, at.y, self.height(f, at.x, at.y)?]))
    }

    fn astar(
        &self,
        start: u32,
        goal: u32,
        s: Point2,
        g: Point2,
        shut: &dyn Fn([i64; 2], [i64; 2]) -> bool,
    ) -> Result<Vec<u32>, PathError> {
        let p2 = |p: Point2| [i64::from(p.x), i64::from(p.y)];
        let n = self.faces.len();
        let mut best = vec![u64::MAX; n];
        let mut point = vec![s; n];
        let mut came: Vec<Option<u32>> = vec![None; n];
        let mut closed = vec![false; n];
        let mut open = BinaryHeap::new();
        best[start as usize] = 0;
        open.push(Reverse((dist(s, g), 0_u64, start)));
        let mut found = false;
        while let Some(Reverse((_, cost, u))) = open.pop() {
            let ui = u as usize;
            if closed[ui] || cost > best[ui] {
                continue;
            }
            closed[ui] = true;
            if u == goal {
                found = true;
                break;
            }
            for side in 0..3 {
                let Some(v) = self.faces[ui].neighbours[side] else {
                    continue;
                };
                let vi = v as usize;
                if closed[vi] {
                    continue;
                }
                let (a, b) = self.open_side(u, side, v);
                let mid = closest_on_segment(point[ui], a, b);
                if shut(p2(point[ui]), p2(mid)) || (v == goal && shut(p2(mid), p2(g))) {
                    continue;
                }
                let mut next = cost.saturating_add(dist(point[ui], mid));
                let (at, heuristic) = if v == goal {
                    next = next.saturating_add(dist(mid, g));
                    (g, 0)
                } else {
                    (mid, dist(mid, g))
                };
                if next < best[vi] {
                    best[vi] = next;
                    point[vi] = at;
                    came[vi] = Some(u);
                    open.push(Reverse((next.saturating_add(heuristic), next, v)));
                }
            }
        }
        if !found {
            return Err(PathError::Unreachable);
        }
        let mut corridor = vec![goal];
        let mut at = goal;
        while let Some(prev) = came[at as usize] {
            corridor.push(prev);
            at = prev;
            if corridor.len() > n {
                return Err(PathError::Unreachable);
            }
        }
        corridor.reverse();
        Ok(corridor)
    }

    /// Portals `(left, right)` seen when walking the corridor, with the start
    /// and goal as zero-width portals at both ends.
    fn portals(&self, corridor: &[u32], s: Point2, g: Point2) -> Vec<(Point2, Point2)> {
        let mut portals = vec![(s, s)];
        for pair in corridor.windows(2) {
            let (u, v) = (pair[0], pair[1]);
            let f = &self.faces[u as usize];
            let Some(side) = (0..3).find(|&k| f.neighbours[k] == Some(v)) else {
                continue;
            };
            let (a, b) = self.open_side(u, side, v);
            let c = xy(self.vertices[f.v[(side + 2) % 3] as usize]);
            // Crossing side a-b out of the face: when the face is
            // anticlockwise its interior is left of a->b, so `b` is on the
            // walker's left.
            if orient2d_wide(a, b, c) > 0 {
                portals.push((b, a));
            } else {
                portals.push((a, b));
            }
        }
        portals.push((g, g));
        portals
    }

    /// The faces and vertices as a protocol view.
    #[must_use]
    pub fn view(&self) -> WalkmeshView {
        WalkmeshView {
            vertices: self
                .vertices
                .iter()
                .map(|v| Position::new(i64::from(v[0]), i64::from(v[1]), i64::from(v[2])))
                .collect(),
            faces: self
                .faces
                .iter()
                .map(|f| FaceView {
                    vertices: f.v,
                    class: f.class,
                    material: f.material,
                    room: f.room,
                })
                .collect(),
        }
    }

    /// Ground segments of every boundary edge (sides of walkable, locatable
    /// faces without a walkable neighbour). A path never properly crosses
    /// one.
    #[must_use]
    pub fn boundary_segments(&self) -> Vec<(Point2, Point2)> {
        let mut out = Vec::new();
        for (id, f) in self.faces.iter().enumerate() {
            let id = u32::try_from(id).unwrap_or(u32::MAX);
            if !self.pathable(id) {
                continue;
            }
            for (side, next) in f.neighbours.iter().enumerate() {
                if next.is_none() {
                    let (a, b) = self.side_points(id, side);
                    out.push((xy(a), xy(b)));
                }
            }
        }
        out
    }
}

/// How one free step ended on the walkmesh ([`AreaWalkmesh::resolve_step`],
/// ADR-0015 section 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StepResult {
    /// Where the step ended, its height on `face`.
    pub end: [i32; 3],
    /// The walkable face the end point lies on (closed containment).
    pub face: u32,
    /// Blocking edges met: 0 (free), 1 (clipped once and slid), 2 (a second
    /// block, or no way on, stopped the step).
    pub blocks: u8,
}

/// Largest number of faces one trace may cross; more stops the step
/// (a 75 mm step crosses a handful).
const MAX_TRACE_FACES: usize = 256;

/// A segment parameter `num / den` with `den > 0`. Every `num` and `den` is
/// an `orient2d` value (or a difference of two) of points within
/// [`MAX_ABS_COORD_MM`], below `2^64` in magnitude, so a cross product of two
/// parameters fits `i128`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Param {
    num: i128,
    den: i128,
}

impl Param {
    const ZERO: Self = Self { num: 0, den: 1 };

    fn new(num: i128, den: i128) -> Self {
        if den < 0 {
            Self {
                num: -num,
                den: -den,
            }
        } else {
            Self { num, den }
        }
    }

    fn cmp(self, other: Self) -> std::cmp::Ordering {
        (self.num * other.den).cmp(&(other.num * self.den))
    }
}

/// How one trace across faces ended.
#[derive(Debug, Clone, Copy)]
enum TraceEnd {
    /// The segment's end lies in `face`.
    Free { face: u32 },
    /// The segment leaves `face` at `at` through `side`, which has no
    /// walkable neighbour (or whose neighbour the segment does not enter).
    Blocked { at: Param, face: u32, side: usize },
    /// The trace cannot go on (a face would be crossed twice, or too many
    /// faces): stop at `at` in `face`, without a slide.
    Stuck { at: Param, face: u32 },
}

/// The interval of a segment inside one closed face.
struct FaceSpan {
    lo: Param,
    hi: Param,
    /// The sides the segment leaves through at `hi` (`q` outside them).
    exits: Vec<usize>,
    empty: bool,
}

fn clamp_point(x: i64, y: i64) -> Point2 {
    Point2::new(clamp_i32(x), clamp_i32(y))
}

impl AreaWalkmesh {
    /// The orientation sign of a locatable face's ground triangle (`1` for
    /// anticlockwise vertex order, `-1` for clockwise).
    fn winding(&self, face: u32) -> i128 {
        let t = self.triangle(face);
        orient2d_wide(t.a, t.b, t.c).signum()
    }

    fn side_2d(&self, face: u32, side: usize) -> (Point2, Point2) {
        let (a, b) = self.side_points(face, side);
        (xy(a), xy(b))
    }

    /// The part of the segment `p -> q` inside the closed ground triangle of
    /// `face` (Cyrus-Beck clipping with exact `orient2d` values).
    fn span(&self, face: u32, p: Point2, q: Point2) -> FaceSpan {
        let w = self.winding(face);
        let mut span = FaceSpan {
            lo: Param::ZERO,
            hi: Param { num: 1, den: 1 },
            exits: Vec::new(),
            empty: false,
        };
        let mut exit_at: Option<Param> = None;
        for side in 0..3 {
            let (a, b) = self.side_2d(face, side);
            let op = w * orient2d_wide(a, b, p);
            let oq = w * orient2d_wide(a, b, q);
            if op == oq {
                if op < 0 {
                    span.empty = true;
                }
                continue;
            }
            let t = Param::new(op, op - oq);
            if oq < op {
                // Leaving this side's half-plane as t grows.
                if oq < 0 {
                    match exit_at.map(|e| t.cmp(e)) {
                        None | Some(std::cmp::Ordering::Less) => {
                            exit_at = Some(t);
                            span.exits.clear();
                            span.exits.push(side);
                        }
                        Some(std::cmp::Ordering::Equal) => span.exits.push(side),
                        Some(std::cmp::Ordering::Greater) => {}
                    }
                }
                if t.cmp(span.hi).is_lt() {
                    span.hi = t;
                }
            } else if t.cmp(span.lo).is_gt() {
                span.lo = t;
            }
        }
        if span.lo.cmp(span.hi).is_gt() {
            span.empty = true;
        }
        span
    }

    /// Traces the ground segment `p -> q` from `start` (a walkable face
    /// containing `p`) across walkable faces by adjacency (ADR-0015 section
    /// 4, step 1). Exits through a vertex prefer a side whose neighbour has
    /// not been crossed, then the lowest side index.
    fn trace(&self, start: u32, p: Point2, q: Point2) -> TraceEnd {
        let mut face = start;
        let mut t_cur = Param::ZERO;
        let mut came_from: Option<(u32, usize)> = None;
        let mut visited: Vec<u32> = vec![start];
        for _ in 0..MAX_TRACE_FACES {
            let span = self.span(face, p, q);
            let inside_now =
                !span.empty && !span.lo.cmp(t_cur).is_gt() && !span.hi.cmp(t_cur).is_lt();
            if !inside_now {
                // The segment does not continue into this neighbour where it
                // left the previous face (a gap between snapped edges): the
                // edge it crossed blocks.
                return match came_from {
                    Some((prev, side)) => TraceEnd::Blocked {
                        at: t_cur,
                        face: prev,
                        side,
                    },
                    None => TraceEnd::Stuck {
                        at: Param::ZERO,
                        face: start,
                    },
                };
            }
            if span.exits.is_empty() {
                return TraceEnd::Free { face };
            }
            let neighbours = self.faces[face as usize].neighbours;
            let side = span
                .exits
                .iter()
                .copied()
                .find(|s| neighbours[*s].is_some_and(|n| !visited.contains(&n)))
                .unwrap_or(span.exits[0]);
            match neighbours[side] {
                None => {
                    return TraceEnd::Blocked {
                        at: span.hi,
                        face,
                        side,
                    };
                }
                Some(n) if visited.contains(&n) => {
                    return TraceEnd::Stuck { at: span.hi, face };
                }
                Some(n) => {
                    came_from = Some((face, side));
                    face = n;
                    t_cur = span.hi;
                    visited.push(n);
                }
            }
        }
        TraceEnd::Stuck {
            at: t_cur,
            face: came_from.map_or(start, |c| c.0),
        }
    }

    /// The lattice point at parameter `t` of `p -> p + d` that lies in the
    /// closed ground triangle of `face`: each component truncated toward `p`
    /// (toward zero), else the other roundings in a fixed order (x away,
    /// y away, both away). `None` when none of the four lies in the face.
    fn clip_point(&self, face: u32, p: Point2, d: (i128, i128), t: Param) -> Option<Point2> {
        let axis = |origin: i32, delta: i128| -> (i64, i64) {
            let v = delta * t.num;
            let toward = v / t.den;
            let away = if toward * t.den == v {
                toward
            } else {
                toward + v.signum()
            };
            let at = |o: i128| i64::try_from(i128::from(origin) + o).unwrap_or(0);
            (at(toward), at(away))
        };
        let (tx, ax) = axis(p.x, d.0);
        let (ty, ay) = axis(p.y, d.1);
        let tri = self.triangle(face);
        [(tx, ty), (ax, ty), (tx, ay), (ax, ay)]
            .into_iter()
            .map(|(x, y)| clamp_point(x, y))
            .find(|c| tri.contains(*c))
    }

    /// The rest `r` of a step projected onto the direction of the blocking
    /// side `side` of `face`: `e * (r . e) / (e . e)` per component in
    /// `i128`, truncated toward zero. If truncation left it pointing out of
    /// the face across that side, it is moved inward one millimetre at a
    /// time along the dominant axis of the inward normal until it does not
    /// (at most three times; two always suffice), so a slide never leaves
    /// through the edge it follows.
    fn project_on_side(&self, face: u32, side: usize, r: (i128, i128)) -> (i128, i128) {
        let (a, b) = self.side_2d(face, side);
        let e = (
            i128::from(b.x) - i128::from(a.x),
            i128::from(b.y) - i128::from(a.y),
        );
        let len2 = e.0 * e.0 + e.1 * e.1;
        if len2 == 0 {
            return (0, 0);
        }
        let dot = r.0 * e.0 + r.1 * e.1;
        let mut v = (e.0 * dot / len2, e.1 * dot / len2);
        let w = self.winding(face);
        let inward = |v: (i128, i128)| w * (e.0 * v.1 - e.1 * v.0);
        let normal = (-w * e.1, w * e.0);
        for _ in 0..3 {
            if inward(v) >= 0 {
                break;
            }
            if normal.0.abs() >= normal.1.abs() {
                v.0 += normal.0.signum();
            } else {
                v.1 += normal.1.signum();
            }
        }
        v
    }

    fn finish(&self, point: Point2, face: u32, fallback_z: i32, blocks: u8) -> StepResult {
        let z = self.height(face, point.x, point.y).unwrap_or(fallback_z);
        StepResult {
            end: [point.x, point.y, z],
            face,
            blocks,
        }
    }

    /// Resolves one free step of `(dx, dy)` millimetres from `from` on the
    /// walkmesh (ADR-0015 section 4 and amendment 3; `specs/movement.md`):
    ///
    /// 0. start from the walkable face [`Self::locate_walkable`] picks; if
    ///    the step is blocked, retry it from every other walkable face that
    ///    contains `from` at the same height, in face order, and keep the
    ///    result that goes furthest along the step (the first of equals), so
    ///    the result does not depend on which face index is picked at a
    ///    shared vertex or edge;
    /// 1. trace the ground segment across walkable faces by adjacency;
    /// 2. at the first blocking edge (no walkable neighbour), clip, project
    ///    the rest of the step onto the edge direction and trace once more;
    /// 3. a second block stops the step there;
    /// 4. edges are closed (they belong to the faces on both sides);
    /// 5. the height is that of the face the step ends on.
    ///
    /// `None` when `from` is not on a walkable face. Every intermediate value
    /// is an integer (`i128`); the result is a pure function of the mesh and
    /// the arguments, and always lies on a walkable face.
    #[must_use]
    pub fn resolve_step(&self, from: [i32; 3], dx: i64, dy: i64) -> Option<StepResult> {
        let start = self.locate_walkable(from)?;
        let first = self.resolve_from(start, from, dx, dy);
        if first.blocks == 0 {
            return Some(first);
        }
        // A blocked step from a point on a shared edge or vertex: the face
        // `locate_walkable` picked may have a boundary side facing the step
        // while another face containing the point continues that way. Try
        // every other walkable face that contains the point at the same
        // height, in face order, and keep the result that goes furthest
        // along the step (the first of equals).
        let p = xy(from);
        let Some(h) = self.height(start, p.x, p.y) else {
            return Some(first);
        };
        let along = |r: &StepResult| {
            i128::from(r.end[0] - from[0]) * i128::from(dx)
                + i128::from(r.end[1] - from[1]) * i128::from(dy)
        };
        let mut best = (along(&first), first);
        for f in self.faces_containing(p.x, p.y) {
            if f == start
                || self.faces[f as usize].class != FaceClass::Walkable
                || self.height(f, p.x, p.y) != Some(h)
            {
                continue;
            }
            let other = self.resolve_from(f, from, dx, dy);
            let a = along(&other);
            if a > best.0 {
                best = (a, other);
            }
        }
        Some(best.1)
    }

    /// One step from `from` on the walkable face `start`, which contains it
    /// ([`Self::resolve_step`] without the choice of the start face).
    fn resolve_from(&self, start: u32, from: [i32; 3], dx: i64, dy: i64) -> StepResult {
        let p = xy(from);
        let q = clamp_point(
            i64::from(p.x).saturating_add(dx),
            i64::from(p.y).saturating_add(dy),
        );
        if q == p {
            return self.finish(p, start, from[2], 0);
        }
        let delta = |a: Point2, b: Point2| {
            (
                i128::from(b.x) - i128::from(a.x),
                i128::from(b.y) - i128::from(a.y),
            )
        };
        let d = delta(p, q);
        let (clip, clip_face, side) = match self.trace(start, p, q) {
            TraceEnd::Free { face } => return self.finish(q, face, from[2], 0),
            TraceEnd::Stuck { at, face } => {
                let (c, f) = self
                    .clip_point(face, p, d, at)
                    .map_or((p, start), |c| (c, face));
                return self.finish(c, f, from[2], 2);
            }
            TraceEnd::Blocked { at, face, side } => {
                let (c, f) = self
                    .clip_point(face, p, d, at)
                    .map_or((p, start), |c| (c, face));
                (c, f, (face, side))
            }
        };
        let rest = delta(clip, q);
        let slide = self.project_on_side(side.0, side.1, rest);
        if slide == (0, 0) {
            return self.finish(clip, clip_face, from[2], 1);
        }
        let to = |o: i32, v: i128| i64::from(o).saturating_add(i64::try_from(v).unwrap_or(0));
        let q2 = clamp_point(to(clip.x, slide.0), to(clip.y, slide.1));
        let d2 = delta(clip, q2);
        match self.trace(clip_face, clip, q2) {
            TraceEnd::Free { face } => self.finish(q2, face, from[2], 1),
            TraceEnd::Blocked { at, face, .. } | TraceEnd::Stuck { at, face } => {
                let (c, f) = self
                    .clip_point(face, clip, d2, at)
                    .map_or((clip, clip_face), |c| (c, face));
                self.finish(c, f, from[2], 2)
            }
        }
    }
}

/// `orient2d` sign as an `i32`: positive when `c` is left of `a -> b`.
fn turn(a: Point2, b: Point2, c: Point2) -> i32 {
    orient2d_wide(a, b, c).signum() as i32
}

/// String pulling through `(left, right)` portals ("simple stupid funnel").
/// Returns the corners after the start, ending with the goal. Falls back to
/// the portal midpoints if the scan does not finish within a generous bound
/// (it always does for a valid corridor; the bound only guards against
/// malformed input).
fn funnel(portals: &[(Point2, Point2)]) -> Vec<Point2> {
    let Some(&(start, _)) = portals.first() else {
        return Vec::new();
    };
    let goal = portals.last().map_or(start, |p| p.0);
    let mut out = Vec::new();
    let (mut apex, mut left, mut right) = (start, start, start);
    let (mut left_i, mut right_i) = (0_usize, 0_usize);
    let mut i = 1;
    let limit = portals
        .len()
        .saturating_mul(portals.len())
        .saturating_add(16);
    let mut steps = 0_usize;
    while i < portals.len() {
        steps += 1;
        if steps > limit {
            return portals[1..].iter().map(|&(l, r)| midpoint(l, r)).collect();
        }
        let (pl, pr) = portals[i];
        // Tighten the right side: the new right point must not be right of
        // apex->right.
        if turn(apex, right, pr) >= 0 {
            if apex == right || turn(apex, left, pr) <= 0 {
                right = pr;
                right_i = i;
            } else {
                // Right crosses over left: left becomes a corner.
                out.push(left);
                apex = left;
                right = apex;
                right_i = left_i;
                i = left_i + 1;
                continue;
            }
        }
        // Tighten the left side.
        if turn(apex, left, pl) <= 0 {
            if apex == left || turn(apex, right, pl) >= 0 {
                left = pl;
                left_i = i;
            } else {
                out.push(right);
                apex = right;
                left = apex;
                left_i = right_i;
                i = right_i + 1;
                continue;
            }
        }
        i += 1;
    }
    if out.last() != Some(&goal) {
        out.push(goal);
    }
    // A corner equal to the previous one adds nothing.
    out.dedup();
    if out.first() == Some(&start) && out.len() > 1 {
        out.remove(0);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::segments_cross;
    use cotoroid_formats::walkmesh::WalkmeshKind;
    use proptest::prelude::*;

    const WALK: u32 = 1;
    const WALL: u32 = 7;

    pub(super) fn table() -> SurfaceTable {
        let mut flags = vec![Some(false); 31];
        flags[1] = Some(true);
        SurfaceTable::from_flags(flags)
    }

    /// A WOK made of a `w` x `h` grid of 1 m squares (two faces each) at
    /// `origin` (metres); `blocked(x, y)` squares get the wall material.
    pub(super) fn grid_wok(
        origin: [f32; 2],
        w: u32,
        h: u32,
        blocked: &dyn Fn(u32, u32) -> bool,
    ) -> Walkmesh {
        let mut m = Walkmesh::new(WalkmeshKind::Area);
        for y in 0..=h {
            for x in 0..=w {
                m.vertices
                    .push([origin[0] + x as f32, origin[1] + y as f32, 0.0]);
            }
        }
        let at = |x: u32, y: u32| y * (w + 1) + x;
        for y in 0..h {
            for x in 0..w {
                let mat = if blocked(x, y) { WALL } else { WALK };
                m.push_face([at(x, y), at(x + 1, y), at(x + 1, y + 1)], mat);
                m.push_face([at(x, y), at(x + 1, y + 1), at(x, y + 1)], mat);
            }
        }
        m
    }

    fn build(rooms: &[&Walkmesh]) -> AreaWalkmesh {
        let rooms: Vec<RoomWalkmesh<'_>> = rooms
            .iter()
            .enumerate()
            .map(|(i, w)| RoomWalkmesh {
                room: i as u32,
                walkmesh: w,
            })
            .collect();
        AreaWalkmesh::build(&rooms, &table())
    }

    fn mm(x: i32, y: i32) -> [i32; 3] {
        [x, y, 0]
    }

    #[test]
    fn single_room_adjacency_and_location() {
        let wok = grid_wok([0.0, 0.0], 3, 2, &|_, _| false);
        let mesh = build(&[&wok]);
        let s = mesh.stats();
        assert_eq!(s.faces, 12);
        assert_eq!(s.walkable, 12);
        // Interior edges of a 3x2 grid: 3*2 diagonals + 2*2 vertical + 3*1 horizontal.
        assert_eq!(s.edges_exact, 6 + 4 + 3);
        assert_eq!(s.boundary_edges, 2 * (3 + 2));
        assert_eq!(mesh.locate_walkable(mm(500, 200)), Some(0));
        assert_eq!(mesh.locate_walkable(mm(200, 500)), Some(1));
        assert_eq!(mesh.locate_walkable(mm(3_001, 0)), None);
        assert_eq!(mesh.classify_point(mm(-1, -1)), PointClass::Outside);
    }

    #[test]
    fn shared_edge_and_vertex_tie_goes_to_lowest_face() {
        let wok = grid_wok([0.0, 0.0], 2, 1, &|_, _| false);
        let mesh = build(&[&wok]);
        // (500, 500) is on the diagonal shared by faces 0 and 1.
        assert_eq!(mesh.faces_containing(500, 500), vec![0, 1]);
        assert_eq!(mesh.locate_walkable(mm(500, 500)), Some(0));
        // (1000, 500) is on the vertical edge between faces 0 and 3.
        assert_eq!(mesh.locate_walkable(mm(1_000, 500)), Some(0));
        // (1000, 1000) is a vertex touched by faces 0, 1, 2 and 3.
        assert_eq!(mesh.faces_containing(1_000, 1_000), vec![0, 1, 3]);
        assert_eq!(mesh.locate_walkable(mm(1_000, 1_000)), Some(0));
    }

    #[test]
    fn height_is_exact_on_sloped_faces() {
        let mut m = Walkmesh::new(WalkmeshKind::Area);
        m.vertices = vec![[0.0, 0.0, 0.0], [2.0, 0.0, 1.0], [0.0, 2.0, 0.0]];
        m.push_face([0, 1, 2], WALK);
        let mesh = build(&[&m]);
        assert_eq!(mesh.height(0, 0, 0), Some(0));
        assert_eq!(mesh.height(0, 1_000, 0), Some(500));
        assert_eq!(mesh.height(0, 1_000, 500), Some(500));
        // 1 mm along x rises 0.5 mm: exact half rounds down (z = -(-0.5)).
        assert_eq!(mesh.height(0, 1, 0), Some(0));
        assert_eq!(mesh.height(0, 3, 0), Some(1));
        assert_eq!(mesh.snap([1_000, 0, 99]), Some([1_000, 0, 500]));
    }

    #[test]
    fn the_room_under_a_point_is_that_of_its_walkable_face() {
        // Two 2 m x 1 m grids side by side: room 0 at x 0..2, room 1 at x 2..4.
        let a = grid_wok([0.0, 0.0], 2, 1, &|_, _| false);
        let b = grid_wok([2.0, 0.0], 2, 1, &|_, _| false);
        let mesh = build(&[&a, &b]);
        assert_eq!(mesh.room_at(mm(500, 500)), Some(0));
        assert_eq!(mesh.room_at(mm(3_500, 500)), Some(1));
        // Off the mesh: no room.
        assert_eq!(mesh.room_at(mm(9_000, 500)), None);
    }

    #[test]
    fn the_surface_material_under_a_point_is_that_of_its_walkable_face() {
        let mut m = Walkmesh::new(WalkmeshKind::Area);
        m.vertices = vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [2.0, 0.0, 0.0],
            [2.0, 1.0, 0.0],
        ];
        m.push_face([0, 1, 2], WALK);
        m.push_face([1, 3, 4], 3);
        let mut flags = vec![Some(false); 31];
        flags[1] = Some(true);
        flags[3] = Some(true);
        let mesh = AreaWalkmesh::build(
            &[RoomWalkmesh {
                room: 0,
                walkmesh: &m,
            }],
            &SurfaceTable::from_flags(flags),
        );
        assert_eq!(mesh.surface_material_at(mm(200, 200)), Some(WALK));
        assert_eq!(mesh.surface_material_at(mm(1_800, 100)), Some(3));
        assert_eq!(mesh.face_surface_material(1), Some(3));
        // Off the mesh and past the face list.
        assert_eq!(mesh.surface_material_at(mm(5_000, 5_000)), None);
        assert_eq!(mesh.face_surface_material(99), None);
    }

    #[test]
    fn degenerate_vertical_and_unknown_faces_are_classified() {
        let mut m = Walkmesh::new(WalkmeshKind::Area);
        m.vertices = vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
        ];
        m.push_face([0, 1, 2], WALK); // collinear: degenerate
        m.push_face([0, 0, 3], WALK); // repeated index: degenerate
        m.push_face([0, 1, 4], WALK); // vertical: walkable but not located
        m.push_face([0, 1, 3], 99); // unknown material
        m.push_face([0, 1, 9], WALK); // bad vertex index: dropped
        let mesh = build(&[&m]);
        let s = mesh.stats();
        assert_eq!(s.faces, 4);
        assert_eq!(s.degenerate, 2);
        assert_eq!(s.vertical, 1);
        assert_eq!(s.unknown_material, 1);
        assert_eq!(s.bad_vertex_index, 1);
        assert_eq!(mesh.face_class(0), Some(FaceClass::Degenerate));
        assert_eq!(mesh.face_class(3), Some(FaceClass::NonWalkable));
        assert_eq!(mesh.classify_point(mm(100, 100)), PointClass::NonWalkable);
    }

    #[test]
    fn rooms_link_exactly_and_by_snapping() {
        let a = grid_wok([0.0, 0.0], 2, 2, &|_, _| false);
        let b = grid_wok([2.0, 0.0], 2, 2, &|_, _| false);
        // Room c is offset by 4 mm in y: only the snap pass can join it.
        let c = grid_wok([4.0, 0.004], 2, 2, &|_, _| false);
        let mesh = build(&[&a, &b, &c]);
        let s = mesh.stats();
        assert_eq!(s.edges_snapped, 2);
        assert!(mesh.find_path(mm(100, 100), mm(5_900, 1_900)).is_ok());
        // Far beyond the tolerance: no link.
        let d = grid_wok([4.0, 0.5], 2, 2, &|_, _| false);
        let mesh = build(&[&a, &b, &d]);
        assert_eq!(mesh.stats().edges_snapped, 0);
        assert_eq!(
            mesh.find_path(mm(100, 100), mm(5_900, 2_400)),
            Err(PathError::Unreachable)
        );
    }

    /// Marks the right-hand boundary sides (x = w - 1, side 1) of a
    /// `grid_wok` room as transitions to `target`.
    fn flag_right_edge(m: &mut Walkmesh, w: u32, h: u32, target: i32) {
        for y in 0..h {
            let face = 2 * (y * w + (w - 1));
            m.edges.push(cotoroid_formats::walkmesh::WalkmeshEdge {
                index: i32::try_from(face * 3 + 1).unwrap(),
                transition: target,
            });
        }
    }

    #[test]
    fn a_transition_side_links_across_a_chamfered_doorway() {
        // Room 1 sits 75 mm off room 0 along the shared line: too far for the
        // 10 mm snap, inside the transition tolerance.
        let mut a = grid_wok([0.0, 0.0], 2, 2, &|_, _| false);
        let c = grid_wok([2.0, 0.075], 2, 2, &|_, _| false);
        // Without a transition entry nothing links the rooms.
        let mesh = build(&[&a, &c]);
        assert_eq!(mesh.stats().edges_snapped, 0);
        assert_eq!(
            mesh.find_path(mm(100, 100), mm(3_900, 1_900)),
            Err(PathError::Unreachable)
        );
        flag_right_edge(&mut a, 2, 2, 1);
        let mesh = build(&[&a, &c]);
        let s = mesh.stats();
        assert_eq!(s.transition_edges, 2);
        assert_eq!(s.transition_edges_wide, 2);
        assert_eq!(s.transition_edges_unmatched, 0);
        assert_eq!(s.edges_snapped, 2);
        assert!(mesh.find_path(mm(100, 100), mm(3_900, 1_900)).is_ok());
        // Rebuilding gives the same links.
        assert_eq!(mesh.view(), build(&[&a, &c]).view());
    }

    #[test]
    fn a_transition_side_only_links_to_the_room_it_names() {
        // Room 1 is the neighbour; the transition names room 2, which is far
        // away, so the pass leaves the side open.
        let mut a = grid_wok([0.0, 0.0], 2, 2, &|_, _| false);
        let c = grid_wok([2.0, 0.075], 2, 2, &|_, _| false);
        let d = grid_wok([20.0, 0.0], 2, 2, &|_, _| false);
        flag_right_edge(&mut a, 2, 2, 2);
        let mesh = build(&[&a, &c, &d]);
        let s = mesh.stats();
        assert_eq!(s.transition_edges_wide, 0);
        assert_eq!(s.transition_edges_unmatched, 2);
        assert_eq!(s.transition_unmatched_unpathable, 0);
        assert_eq!(s.transition_unmatched_no_target, 0);
        // A room index outside the layout is counted as a missing target.
        let mut a = grid_wok([0.0, 0.0], 2, 2, &|_, _| false);
        flag_right_edge(&mut a, 2, 2, 9);
        let mesh = build(&[&a, &c]);
        assert_eq!(mesh.stats().transition_unmatched_no_target, 2);
        // The same for a target room whose walkmesh has no faces.
        let mut a = grid_wok([0.0, 0.0], 2, 2, &|_, _| false);
        flag_right_edge(&mut a, 2, 2, 1);
        let empty = Walkmesh::new(WalkmeshKind::Area);
        let mesh = build(&[&a, &empty]);
        assert_eq!(mesh.stats().transition_unmatched_no_target, 2);
    }

    #[test]
    fn a_transition_gap_beyond_the_tolerance_stays_open() {
        let mut a = grid_wok([0.0, 0.0], 2, 2, &|_, _| false);
        // 150 mm of air between the rooms, across the border.
        let c = grid_wok([2.15, 0.0], 2, 2, &|_, _| false);
        flag_right_edge(&mut a, 2, 2, 1);
        let mesh = build(&[&a, &c]);
        let s = mesh.stats();
        assert_eq!(s.transition_edges_wide, 0);
        assert_eq!(s.transition_edges_unmatched, 2);
        assert_eq!(
            mesh.find_path(mm(100, 100), mm(3_900, 1_900)),
            Err(PathError::Unreachable)
        );
    }

    #[test]
    fn a_transition_on_a_degenerate_side_is_counted_not_linked() {
        // Room 0 is a lone sliver (two equal vertices) carrying a transition.
        let mut a = Walkmesh::new(WalkmeshKind::Area);
        a.vertices = vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]];
        a.push_face([0, 0, 1], WALK);
        a.edges.push(cotoroid_formats::walkmesh::WalkmeshEdge {
            index: 0,
            transition: 1,
        });
        let c = grid_wok([0.0, 0.0], 1, 1, &|_, _| false);
        let mesh = build(&[&a, &c]);
        let s = mesh.stats();
        assert_eq!(s.transition_edges, 1);
        assert_eq!(s.transition_edges_unmatched, 1);
        assert_eq!(s.transition_unmatched_unpathable, 1);
        assert_eq!(s.transition_edges_wide, 0);
    }

    /// A one-triangle room whose left side runs `(x, y1) -> (x, y0)` with
    /// the right corner at `(x + 2, y0)`.
    fn wedge(x: f32, y0: f32, y1: f32) -> Walkmesh {
        let mut m = Walkmesh::new(WalkmeshKind::Area);
        m.vertices = vec![[x, y0, 0.0], [x + 2.0, y0, 0.0], [x, y1, 0.0]];
        m.push_face([0, 1, 2], WALK);
        m
    }

    #[test]
    fn a_transition_side_links_to_a_longer_side_of_the_target_room() {
        // Room 0's right border is two 1 m sides; room 1's left border is one
        // 2 m side. The endpoints never meet, the sides overlap.
        let mut a = grid_wok([0.0, 0.0], 2, 2, &|_, _| false);
        let c = wedge(2.0, 0.0, 2.0);
        flag_right_edge(&mut a, 2, 2, 1);
        let mesh = build(&[&a, &c]);
        let s = mesh.stats();
        assert_eq!(s.transition_edges_wide, 0);
        // One side of the long edge: the first of room 0's two sides takes it.
        assert_eq!(s.transition_edges_partial, 1);
        assert_eq!(s.transition_edges_unmatched, 1);
        assert!(mesh.find_path(mm(100, 100), mm(2_500, 500)).is_ok());
        assert_eq!(
            mesh.find_path(mm(100, 100), mm(2_500, 500)),
            mesh.find_path(mm(100, 100), mm(2_500, 500))
        );
    }

    #[test]
    fn a_path_through_a_t_junction_bends_at_the_end_of_the_open_part() {
        // Room 0 is one triangle whose right border is 1 m long; room 1's left
        // border is 3 m long and overlaps it only along its first metre. The
        // goal is room 0's far corner. A walker from the top of the long border
        // must pass through the shared metre: the straight line would cut the
        // corner at (2000, 1000) and leave the mesh (a leader
        // stuck on the long side of a doorway in `tar_m08aa`).
        let mut a = Walkmesh::new(WalkmeshKind::Area);
        a.vertices = vec![[0.0, 1.0, 0.0], [2.0, 0.0, 0.0], [2.0, 1.0, 0.0]];
        a.push_face([0, 1, 2], WALK);
        a.edges.push(cotoroid_formats::walkmesh::WalkmeshEdge {
            index: 1,
            transition: 1,
        });
        let c = wedge(2.0, 0.0, 3.0);
        let mesh = build(&[&a, &c]);
        assert_eq!(mesh.stats().transition_edges_partial, 1);
        let corners = |from: [i32; 3], to: [i32; 3]| -> Vec<(i32, i32)> {
            mesh.find_path(from, to)
                .unwrap()
                .corners
                .iter()
                .map(|c| (c[0], c[1]))
                .collect()
        };
        assert_eq!(
            corners(mm(2_050, 2_800), mm(0, 1_000)),
            vec![(2_000, 1_000), (0, 1_000)]
        );
        // The same walk the other way round.
        assert_eq!(
            corners(mm(0, 1_000), mm(2_050, 2_800)),
            vec![(2_000, 1_000), (2_050, 2_800)]
        );
        // A start whose line of sight crosses the shared metre needs no corner.
        assert_eq!(corners(mm(2_500, 400), mm(0, 1_000)), vec![(0, 1_000)]);
    }

    /// Two triangles in one room meeting at a T-junction on `x = 2`: the left
    /// face's side runs y 0 to 3, the right face's y 2 to 3, and a zero-area
    /// face of material `sliver` has corners (2,0), (2,2), (2,3).
    fn sliver_wok(sliver: u32) -> Walkmesh {
        let mut m = Walkmesh::new(WalkmeshKind::Area);
        m.vertices = vec![
            [0.0, 3.0, 0.0],
            [2.0, 0.0, 0.0],
            [2.0, 3.0, 0.0],
            [2.0, 2.0, 0.0],
            [4.0, 3.0, 0.0],
        ];
        m.push_face([0, 1, 2], WALK);
        m.push_face([3, 4, 2], WALK);
        m.push_face([1, 3, 2], sliver);
        m
    }

    #[test]
    fn a_zero_area_face_joins_the_t_junction_it_stitches() {
        let wok = sliver_wok(WALK);
        let mesh = build(&[&wok]);
        let s = mesh.stats();
        assert_eq!(s.degenerate, 1);
        assert_eq!(s.edges_snapped, 1);
        // The way is only the shared metre: the path bends at its lower end.
        let path = mesh.find_path(mm(500, 2_900), mm(3_500, 2_900)).unwrap();
        assert_eq!(
            path.corners.last().map(|c| (c[0], c[1])),
            Some((3_500, 2_900))
        );
        let low = mesh.find_path(mm(1_900, 300), mm(3_000, 2_700)).unwrap();
        assert_eq!(
            low.corners.iter().map(|c| (c[0], c[1])).collect::<Vec<_>>(),
            vec![(2_000, 2_000), (3_000, 2_700)]
        );
        // A step across the wall part of the long side still blocks.
        let step = mesh.resolve_step(mm(1_950, 1_000), 200, 0).unwrap();
        assert!(step.end[0] <= 2_000);
    }

    #[test]
    fn a_zero_area_face_of_wall_material_joins_nothing() {
        let wok = sliver_wok(WALL);
        let mesh = build(&[&wok]);
        assert_eq!(mesh.stats().edges_snapped, 0);
        assert!(mesh.find_path(mm(500, 2_900), mm(3_500, 2_900)).is_err());
    }

    /// A floor on each side of `x = 2` that meet only through a chain of two
    /// collinear zero-area faces of material `sliver`: (2,0), (2,1), (2,3) and
    /// (2,0), (2,3), (2,4). The left floor's side runs y 0 to 4, the right
    /// floor's y 1 to 3. With `rise` the chain's corners above y 0 are 50 mm
    /// up, so its faces are upright (no ground area) and not zero-area; the
    /// right floor then reaches y 4 and the two also meet round the top end
    /// of the line (y 4 to 6), as
    /// at Hrakert Station's east door, so the riser pass leaves them alone.
    fn sliver_chain_wok(sliver: u32, rise: bool) -> Walkmesh {
        let up = if rise { 0.05 } else { 0.0 };
        let mut m = Walkmesh::new(WalkmeshKind::Area);
        m.vertices = vec![
            [0.0, 2.0, 0.0], // 0 L
            [2.0, 0.0, 0.0], // 1 A
            [2.0, 4.0, up],  // 2 D
            [2.0, 1.0, up],  // 3 B
            [2.0, 3.0, up],  // 4 C
            [4.0, 2.0, up],  // 5 R
            [0.0, 6.0, up],  // 6 F
            [4.0, 6.0, up],  // 7 E
        ];
        m.push_face([0, 1, 2], WALK);
        m.push_face([3, 5, 4], WALK);
        if rise {
            m.push_face([4, 5, 2], WALK);
            m.push_face([0, 2, 6], WALK);
            m.push_face([2, 7, 6], WALK);
            m.push_face([2, 5, 7], WALK);
        }
        m.push_face([1, 3, 4], sliver);
        m.push_face([1, 4, 2], sliver);
        m
    }

    #[test]
    fn a_chain_of_zero_area_faces_joins_the_t_junction_it_stitches() {
        let mesh = build(&[&sliver_chain_wok(WALK, false)]);
        assert_eq!(mesh.stats().degenerate, 2);
        assert_eq!(mesh.stats().edges_snapped, 1);
        let path = mesh.find_path(mm(1_000, 2_000), mm(3_000, 2_000)).unwrap();
        assert_eq!(path.length_mm, 2_000);
    }

    #[test]
    fn a_chain_of_upright_faces_joins_floors_that_also_meet_elsewhere() {
        let mesh = build(&[&sliver_chain_wok(WALK, true)]);
        let path = mesh
            .find_path([1_000, 2_000, 25], [3_000, 2_000, 50])
            .unwrap();
        assert_eq!(path.length_mm, 2_000);
    }

    #[test]
    fn a_chain_of_wall_material_joins_nothing() {
        let mesh = build(&[&sliver_chain_wok(WALL, false)]);
        assert_eq!(mesh.stats().edges_snapped, 0);
        assert!(mesh.find_path(mm(1_000, 2_000), mm(3_000, 2_000)).is_err());
        let mesh = build(&[&sliver_chain_wok(WALL, true)]);
        let path = mesh
            .find_path([1_000, 2_000, 25], [3_000, 2_000, 50])
            .unwrap();
        assert!(path.length_mm > 4_000);
    }

    /// A floor at 0 on `x` in 0..2 and a floor 100 mm higher on `x` in 2..4,
    /// both `y` in 0..2, and a riser of material `riser` between them on
    /// `x = 2`: two upright triangles whose bottom edge is a side of the low
    /// floor and whose top edge is a side of the high one.
    fn riser_wok(riser: u32) -> Walkmesh {
        let mut m = Walkmesh::new(WalkmeshKind::Area);
        m.vertices = vec![
            [0.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [2.0, 2.0, 0.0],
            [0.0, 2.0, 0.0],
            [2.0, 0.0, 0.1],
            [4.0, 0.0, 0.1],
            [4.0, 2.0, 0.1],
            [2.0, 2.0, 0.1],
        ];
        m.push_face([0, 1, 2], WALK);
        m.push_face([0, 2, 3], WALK);
        m.push_face([4, 5, 6], WALK);
        m.push_face([4, 6, 7], WALK);
        m.push_face([1, 2, 7], riser);
        m.push_face([1, 7, 4], riser);
        m
    }

    #[test]
    fn a_riser_joins_the_floors_it_separates() {
        let mesh = build(&[&riser_wok(WALK)]);
        let s = mesh.stats();
        assert_eq!(s.vertical, 2);
        assert_eq!(s.edges_snapped, 1);
        let path = mesh
            .find_path([1_000, 1_000, 0], [3_000, 1_000, 100])
            .unwrap();
        assert_eq!(path.corners.last(), Some(&[3_000, 1_000, 100]));
        // Across the whole length of the step, not at one spot.
        let step = mesh.resolve_step([1_900, 300, 0], 400, 0).unwrap();
        assert_eq!(step.end[0], 2_300);
        let step = mesh.resolve_step([1_900, 1_700, 0], 400, 0).unwrap();
        assert_eq!(step.end[0], 2_300);
    }

    #[test]
    fn a_riser_of_wall_material_joins_nothing() {
        let mesh = build(&[&riser_wok(WALL)]);
        assert_eq!(mesh.stats().edges_snapped, 0);
        assert!(
            mesh.find_path([1_000, 1_000, 0], [3_000, 1_000, 100])
                .is_err()
        );
    }

    #[test]
    fn a_riser_between_floors_that_already_connect_is_a_wall() {
        // The same step on the south half only: the north half of the two
        // floors meets at one height, exactly, so they are one piece and the
        // riser adds no way across.
        let mut m = Walkmesh::new(WalkmeshKind::Area);
        m.vertices = vec![
            [0.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [2.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 2.0, 0.0],
            [2.0, 2.0, 0.0],
            [2.0, 0.0, 0.1],
            [4.0, 0.0, 0.1],
            [4.0, 2.0, 0.0],
        ];
        m.push_face([0, 1, 2], WALK);
        m.push_face([0, 2, 3], WALK);
        m.push_face([3, 2, 5], WALK);
        m.push_face([3, 5, 4], WALK);
        m.push_face([6, 7, 2], WALK);
        m.push_face([7, 8, 2], WALK);
        m.push_face([2, 8, 5], WALK);
        // The riser: bottom edge 1-2 (the low floor), top edge 6-2.
        m.push_face([1, 2, 6], WALK);
        let mesh = build(&[&m]);
        let s = mesh.stats();
        assert_eq!(s.vertical, 1);
        // Only the exact links: the riser adds none.
        assert_eq!(s.edges_snapped, 0);
        // A step over the riser's line blocks; the way round goes by the
        // north half.
        let step = mesh.resolve_step([1_900, 500, 0], 400, 0).unwrap();
        assert!(step.end[0] <= 2_000);
        let path = mesh.find_path([1_000, 500, 0], [3_000, 500, 100]).unwrap();
        assert!(path.corners.len() >= 2);
    }

    #[test]
    fn side_overlap_can_ignore_heights() {
        let (p, q) = ([0, 0, 0], [1_000, 0, 0]);
        assert!(side_overlap(p, q, [0, 0, 300], [1_000, 0, 300], 100).is_none());
        assert!(side_overlap_with(p, q, [0, 0, 300], [1_000, 0, 300], 100, None).is_some());
        assert!(side_overlap_with(p, q, [0, 150, 0], [1_000, 150, 0], 100, None).is_none());
    }

    #[test]
    fn a_transition_overlap_needs_a_shared_line_and_enough_overlap() {
        // Shifted off the line by 200 mm: no link.
        let mut a = grid_wok([0.0, 0.0], 2, 2, &|_, _| false);
        flag_right_edge(&mut a, 2, 2, 1);
        let far = wedge(2.2, 0.0, 2.0);
        assert_eq!(build(&[&a, &far]).stats().transition_edges_partial, 0);
        // On the line but touching only 50 mm of a 1 m side and 1.1 m long:
        // under half of the shorter side.
        let slight = wedge(2.0, 0.95, 2.05);
        let mut one = grid_wok([0.0, 0.0], 2, 1, &|_, _| false);
        flag_right_edge(&mut one, 2, 1, 1);
        assert_eq!(build(&[&one, &slight]).stats().transition_edges_partial, 0);
        // Without the transition entry the overlap pass does not run.
        let long = wedge(2.0, 0.0, 2.0);
        let plain = grid_wok([0.0, 0.0], 2, 2, &|_, _| false);
        assert_eq!(build(&[&plain, &long]).stats().edges_snapped, 0);
        // A transition naming another room is not matched to this one.
        let mut wrong = grid_wok([0.0, 0.0], 2, 2, &|_, _| false);
        flag_right_edge(&mut wrong, 2, 2, 2);
        let mesh = build(&[&wrong, &long, &far]);
        assert_eq!(mesh.stats().transition_edges_partial, 0);
    }

    #[test]
    fn side_overlap_rules() {
        let p = [0, 0, 0];
        let q = [1_000, 0, 0];
        // Identical, contained, shifted-by-half, disjoint and off the line.
        assert!(side_overlap(p, q, [0, 0, 0], [1_000, 0, 0], 100).is_some());
        assert!(side_overlap(p, q, [-500, 0, 0], [1_500, 0, 0], 100).is_some());
        assert!(side_overlap(p, q, [500, 0, 0], [1_500, 0, 0], 100).is_some());
        assert!(side_overlap(p, q, [1_500, 0, 0], [2_500, 0, 0], 100).is_none());
        assert!(side_overlap(p, q, [0, 150, 0], [1_000, 150, 0], 100).is_none());
        // A step in height beyond the tolerance.
        assert!(side_overlap(p, q, [0, 0, 300], [1_000, 0, 300], 100).is_none());
        // Degenerate sides never match.
        assert!(side_overlap(p, p, [0, 0, 0], [1_000, 0, 0], 100).is_none());
        // The more overlapping candidate scores higher.
        let wide = side_overlap(p, q, [0, 0, 0], [1_000, 0, 0], 100).unwrap();
        let half = side_overlap(p, q, [500, 0, 0], [1_500, 0, 0], 100).unwrap();
        assert!(wide > half);
    }
    #[test]
    fn path_goes_around_a_wall() {
        // 5 x 5 grid with a wall in column 2, rows 0..4 (a gap at row 4).
        let wok = grid_wok([0.0, 0.0], 5, 5, &|x, y| x == 2 && y < 4);
        let mesh = build(&[&wok]);
        let path = mesh.find_path(mm(500, 500), mm(4_500, 500)).unwrap();
        assert_eq!(path.corners.last(), Some(&[4_500, 500, 0]));
        // It turns at the wall's top corners. The corridor found by A* runs
        // down the column next to the wall, so the funnel adds one corner
        // where the corridor bends (paths are shortest within their
        // corridor, not globally; ADR-0010).
        assert_eq!(
            path.corners,
            vec![
                [2_000, 4_000, 0],
                [3_000, 4_000, 0],
                [4_000, 1_000, 0],
                [4_500, 500, 0]
            ]
        );
        // Globally shortest: 3808 + 1000 + 3808 mm; within 1 % of it.
        assert_eq!(path.length_mm, 3_807 + 1_000 + 3_162 + 707);
        assert!(path.length_mm * 100 <= 8_615 * 101);
        for corner in &path.corners {
            assert!(mesh.locate_walkable(*corner).is_some());
        }
        assert!(path_respects_boundaries(&mesh, [500, 500], &path));
        // Straight line inside one region: a single corner.
        let direct = mesh.find_path(mm(500, 500), mm(1_500, 3_500)).unwrap();
        assert_eq!(direct.corners, vec![[1_500, 3_500, 0]]);
        assert_eq!(direct.length_mm, 3_162);
    }

    #[test]
    fn a_path_may_start_just_off_the_mesh() {
        let wok = grid_wok([0.0, 0.0], 5, 1, &|x, _| x == 2);
        let mesh = build(&[&wok]);
        // 17 mm outside the western edge, as `man26_litedrd04` stands.
        let path = mesh.find_path(mm(-17, 500), mm(1_500, 500)).unwrap();
        assert_eq!(path.corners.last(), Some(&[1_500, 500, 0]));
        assert_eq!(path.length_mm, 1_517);
        for corner in &path.corners {
            assert!(mesh.locate_walkable(*corner).is_some());
        }
        // Off a corner (24 mm), and at the tolerance itself.
        assert!(mesh.find_path(mm(-17, -17), mm(500, 500)).is_ok());
        assert!(mesh.find_path(mm(-50, 500), mm(500, 500)).is_ok());
        // On a non-walkable face 10 mm from walkable floor: starts on the
        // floor; in the middle of that face: still off.
        let path = mesh.find_path(mm(2_010, 500), mm(500, 500)).unwrap();
        assert_eq!(path.corners.last(), Some(&[500, 500, 0]));
        assert_eq!(
            mesh.find_path(mm(2_500, 500), mm(500, 500)),
            Err(PathError::StartOffMesh)
        );
        // The goal gets no tolerance.
        assert_eq!(
            mesh.find_path(mm(500, 500), mm(-17, 500)),
            Err(PathError::GoalOffMesh)
        );
    }

    #[test]
    fn off_mesh_and_unreachable_are_reported() {
        let wok = grid_wok([0.0, 0.0], 5, 1, &|x, _| x == 2);
        let mesh = build(&[&wok]);
        assert_eq!(
            mesh.find_path(mm(-51, 500), mm(500, 500)),
            Err(PathError::StartOffMesh)
        );
        assert_eq!(
            mesh.find_path(mm(500, 500), mm(2_500, 500)),
            Err(PathError::GoalOffMesh)
        );
        assert_eq!(
            mesh.find_path(mm(500, 500), mm(4_500, 500)),
            Err(PathError::Unreachable)
        );
    }

    #[test]
    fn paths_are_deterministic_across_rebuilds() {
        let wok = grid_wok([0.0, 0.0], 8, 8, &|x, y| (x + 2 * y) % 5 == 0 && x > 0);
        let a = build(&[&wok]).find_path(mm(300, 7_700), mm(7_700, 300));
        let b = build(&[&wok]).find_path(mm(300, 7_700), mm(7_700, 300));
        assert_eq!(a, b);
        assert!(a.is_ok());
    }

    fn path_respects_boundaries(mesh: &AreaWalkmesh, start: [i32; 2], path: &Path) -> bool {
        let boundary = mesh.boundary_segments();
        let mut previous = Point2::new(start[0], start[1]);
        for corner in &path.corners {
            let p = xy(*corner);
            if boundary
                .iter()
                .any(|&(a, b)| segments_cross(previous, p, a, b))
            {
                return false;
            }
            previous = p;
        }
        true
    }

    fn arb_mesh() -> impl Strategy<Value = (u32, u32, Vec<bool>)> {
        (2_u32..8, 2_u32..8).prop_flat_map(|(w, h)| {
            (
                Just(w),
                Just(h),
                proptest::collection::vec(proptest::bool::weighted(0.25), (w * h) as usize),
            )
        })
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        #[test]
        fn location_and_pathing_never_panic(
            (w, h, blocked) in arb_mesh(),
            sx in -2_000_i32..10_000, sy in -2_000_i32..10_000,
            gx in -2_000_i32..10_000, gy in -2_000_i32..10_000,
        ) {
            let wok = grid_wok([0.0, 0.0], w, h, &|x, y| blocked[(y * w + x) as usize]);
            let mesh = build(&[&wok]);
            let _ = mesh.classify_point([sx, sy, 0]);
            let _ = mesh.find_path([sx, sy, 0], [gx, gy, 0]);
        }

        #[test]
        fn paths_stay_on_walkable_faces_and_are_nearly_symmetric(
            (w, h, blocked) in arb_mesh(),
            sx in 0_i32..8_000, sy in 0_i32..8_000,
            gx in 0_i32..8_000, gy in 0_i32..8_000,
        ) {
            let wok = grid_wok([0.0, 0.0], w, h, &|x, y| blocked[(y * w + x) as usize]);
            let mesh = build(&[&wok]);
            let (s, g) = ([sx, sy, 0], [gx, gy, 0]);
            if let Ok(path) = mesh.find_path(s, g) {
                for c in &path.corners {
                    prop_assert!(mesh.locate_walkable(*c).is_some(), "corner {c:?} off mesh");
                }
                // A start just off the mesh (amendment 11) enters at the
                // first corner; the gap to it is at most the tolerance.
                let mut path = path;
                let from = if mesh.locate_walkable(s).is_some() {
                    [sx, sy]
                } else {
                    let entry = path.corners.remove(0);
                    let gap = dist(xy(s), xy(entry));
                    prop_assert!(gap <= PATH_START_TOLERANCE_MM as u64 + 10, "gap {gap}");
                    path.length_mm -= gap;
                    if path.corners.is_empty() {
                        return Ok(());
                    }
                    [entry[0], entry[1]]
                };
                prop_assert!(path_respects_boundaries(&mesh, from, &path));
                if from != [sx, sy] {
                    return Ok(());
                }
                let back = mesh.find_path(g, s);
                prop_assert!(back.is_ok(), "reverse path missing");
                let back = back.unwrap_or_else(|_| path.clone());
                // Documented bound (ADR-0010): the two directions may pick
                // different corridors, but neither is more than 1.5 times the
                // other plus 2 mm of rounding per corner.
                let (a, b) = (path.length_mm, back.length_mm);
                let slack = 2 * (path.corners.len() + back.corners.len()) as u64;
                prop_assert!(a * 2 <= b * 3 + slack * 2 && b * 2 <= a * 3 + slack * 2,
                    "asymmetric lengths {a} vs {b}");
            }
        }
    }

    /// A fan of `n` slices around `centre` (mm); spoke `i` ends at
    /// `centre + spokes[i]`; `kind[i]` is 0 walkable, 1 wall, 2 missing.
    fn fan(centre: (i32, i32), spokes: &[(i32, i32)], kind: &[u8]) -> AreaWalkmesh {
        let mm = |v: i32| v as f32 / 1000.0;
        let mut m = Walkmesh::new(WalkmeshKind::Area);
        m.vertices.push([mm(centre.0), mm(centre.1), 0.0]);
        for &(x, y) in spokes {
            m.vertices.push([mm(centre.0 + x), mm(centre.1 + y), 0.0]);
        }
        let n = spokes.len();
        for (i, k) in kind.iter().enumerate() {
            let mat = match k {
                0 => WALK,
                1 => WALL,
                _ => continue,
            };
            m.push_face([0, 1 + i as u32, 1 + ((i + 1) % n) as u32], mat);
        }
        build(&[&m])
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]

        /// `resolve_step` is never shorter along the step than the
        /// single-face result from the face `locate_walkable` picks, and it
        /// equals that result when the single-face step was free
        /// (ADR-0015 amendment 3).
        #[test]
        fn the_retry_is_never_shorter_along_the_step_than_one_face(
            coarse in any::<bool>(),
            jr in proptest::collection::vec((-300_i32..=300, -300_i32..=300, 2_000_i32..=5_000), 8),
            kind in proptest::collection::vec(0_u8..3, 8),
            centre in (-3_000_i32..=3_000, -3_000_i32..=3_000),
            pick in 0_usize..32, frac in 0_i32..=1_000,
            dx in -75_i64..=75, dy in -75_i64..=75,
        ) {
            // 8 spokes (45 degree slices) or 4 (90 degrees), integer
            // directions in thousandths, each moved by up to 300 mm.
            const DIRS: [(i32, i32); 8] = [
                (1_000, 0), (707, 707), (0, 1_000), (-707, 707),
                (-1_000, 0), (-707, -707), (0, -1_000), (707, -707),
            ];
            let step = if coarse { 2 } else { 1 };
            let n = 8 / step;
            let spokes: Vec<(i32, i32)> = (0..n)
                .map(|i| {
                    let (ux, uy) = DIRS[i * step];
                    let (jx, jy, r) = jr[i];
                    (ux * r / 1_000 + jx, uy * r / 1_000 + jy)
                })
                .collect();
            let mesh = fan(centre, &spokes, &kind[..n]);
            let (sx, sy) = spokes[pick % n];
            let from = if pick % 2 == 0 {
                [centre.0, centre.1, 0]
            } else {
                [centre.0 + sx * frac / 1_000, centre.1 + sy * frac / 1_000, 0]
            };
            if let Some(start) = mesh.locate_walkable(from) {
                let single = mesh.resolve_from(start, from, dx, dy);
                let both = mesh.resolve_step(from, dx, dy);
                prop_assert!(both.is_some());
                let both = both.unwrap_or(single);
                let along = |r: &StepResult| {
                    i128::from(r.end[0] - from[0]) * i128::from(dx)
                        + i128::from(r.end[1] - from[1]) * i128::from(dy)
                };
                prop_assert!(along(&both) >= along(&single), "{from:?} ({dx},{dy})");
                if single.blocks == 0 {
                    prop_assert_eq!(both, single);
                }
                prop_assert!(mesh.locate_walkable(both.end).is_some());
            }
        }
    }
}
