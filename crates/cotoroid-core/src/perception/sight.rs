// SPDX-License-Identifier: GPL-3.0-or-later

//! Line of sight (ADR-0024 decision 2, `specs/perception.md` section 2).
//!
//! # The rule
//!
//! Sight between two points is a straight segment in three dimensions. It
//! is **blocked** when it touches a face that blocks sight:
//!
//! * a face of the area walkmesh whose surface material has `lineofsight`
//!   set in the profile's `surfacemat.2da` (every wall, floor and obstruction
//!   material of the shipped tables; the "transparent" and "door"
//!   materials clear it), vertical faces included;
//! * a face of the walkmesh of a **closed** door (`<model>0.dwk`, placed at
//!   the door's position and facing) whose material has the same flag.
//!   An open door blocks nothing, nor does a destroyed one (destroyed by
//!   damage, or its entity removed): the index keeps every door from load
//!   and the query decides. The door at either end of the segment never
//!   blocks its own sight.
//!
//! What is not modelled: placeables and creatures as occluders, the field
//! of view (sight is all around), lighting, stealth and invisibility.
//!
//! # Exactness
//!
//! Everything is integer millimetres (ADR-0006). The segment-triangle test
//! uses the signs of exact tetrahedron volumes in `i128` (coordinates are
//! below 10^9 mm in magnitude, so a volume is below 2^100). A face is
//! **closed**: touching an edge or a corner blocks, and a segment that lies
//! in a face's plane does not (it grazes). A face that contains an **end** of
//! the segment does not block it either ([`face_blocks`]): a creature
//! held against a wall stands on the wall's plane and is not behind it. Both
//! rules are symmetric under
//! swapping the endpoints, so sight is symmetric. The candidate faces of a
//! segment come from a uniform grid over the ground projection (the cells
//! the segment crosses, by the separating-axis test), which only prunes:
//! the answer is the same as testing every face.

use std::cmp::Ordering;

use cotoroid_protocol::{EntityId, FaceClass, WalkmeshView};

use crate::geometry::{Point2, orient2d_wide};
use crate::world::MAX_ABS_COORD_MM;

/// Smallest grid cell edge (mm).
const MIN_CELL_MM: i64 = 2_000;
/// Largest number of cells along one axis.
const MAX_GRID_DIM: i64 = 1_024;

/// A point in integer millimetres.
pub type P3 = [i32; 3];

/// Which surface materials block sight, from the `lineofsight` column of
/// `surfacemat.2da`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SightTable {
    blocks: Vec<Option<bool>>,
}

impl SightTable {
    /// Reads the column (`1` blocks, `0` does not, anything else is
    /// unknown). A table without the column knows nothing.
    #[must_use]
    pub fn from_twoda(table: &cotoroid_formats::twoda::TwoDa) -> Self {
        let col = table.column_index("lineofsight");
        let blocks = (0..table.row_count())
            .map(|row| match col.and_then(|c| table.cell(row, c)) {
                Some(v) => match v.trim() {
                    "1" => Some(true),
                    "0" => Some(false),
                    _ => None,
                },
                None => None,
            })
            .collect();
        Self { blocks }
    }

    /// A table from explicit flags (tests).
    #[must_use]
    pub fn from_flags(blocks: Vec<Option<bool>>) -> Self {
        Self { blocks }
    }

    /// Whether the material blocks sight; `None` when unknown.
    #[must_use]
    pub fn blocks(&self, material: u32) -> Option<bool> {
        self.blocks
            .get(usize::try_from(material).ok()?)
            .copied()
            .flatten()
    }

    /// Number of rows.
    #[must_use]
    pub fn len(&self) -> usize {
        self.blocks.len()
    }

    /// No rows.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }
}

/// What building the index found (counts only).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SightReport {
    /// `surfacemat.2da` rows read for the `lineofsight` flag.
    pub table_rows: usize,
    /// Area walkmesh faces seen.
    pub faces: usize,
    /// Of those, faces that block sight and are indexed.
    pub blocking: usize,
    /// Faces whose material the table has no flag for (not blocking).
    pub unknown_material: usize,
    /// Degenerate faces (skipped).
    pub degenerate: usize,
    /// Grid cell edge (mm) and cells.
    pub grid_cell_mm: i64,
    /// Cells in the grid.
    pub grid_cells: usize,
    /// Doors given to the index.
    pub doors: usize,
    /// Doors whose closed walkmesh (`<model>0.dwk`) was found.
    pub doors_with_mesh: usize,
    /// Doors with no model, or whose walkmesh is not in the stack or does
    /// not parse (they never block).
    pub doors_without_mesh: usize,
    /// Door walkmesh faces read.
    pub door_faces: usize,
    /// Of those, faces that block sight.
    pub door_faces_blocking: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Tri {
    p: [P3; 3],
}

impl Tri {
    fn bbox(&self) -> (P3, P3) {
        let mut lo = self.p[0];
        let mut hi = self.p[0];
        for q in &self.p[1..] {
            for k in 0..3 {
                lo[k] = lo[k].min(q[k]);
                hi[k] = hi[k].max(q[k]);
            }
        }
        (lo, hi)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct DoorMesh {
    entity: EntityId,
    lo: P3,
    hi: P3,
    tris: Vec<Tri>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Grid {
    min_x: i64,
    min_y: i64,
    cell: i64,
    nx: i64,
    ny: i64,
    cells: Vec<Vec<u32>>,
}

/// The sight blockers of an area: indexed faces of the walkmesh and the
/// closed-door meshes. Built once at module load, shared between clones of
/// a world.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SightIndex {
    tris: Vec<Tri>,
    grid: Grid,
    doors: Vec<DoorMesh>,
}

fn clamp_i32(v: i64) -> i32 {
    i32::try_from(v.clamp(-MAX_ABS_COORD_MM, MAX_ABS_COORD_MM)).unwrap_or(0)
}

fn sub(a: P3, b: P3) -> [i128; 3] {
    [
        i128::from(a[0]) - i128::from(b[0]),
        i128::from(a[1]) - i128::from(b[1]),
        i128::from(a[2]) - i128::from(b[2]),
    ]
}

/// The sign of the volume of the tetrahedron `a, b, c, d` (the triple
/// product of `b - a`, `c - a`, `d - a`), exact.
fn orient3d(a: P3, b: P3, c: P3, d: P3) -> Ordering {
    let u = sub(b, a);
    let v = sub(c, a);
    let w = sub(d, a);
    let det = u[0] * (v[1] * w[2] - v[2] * w[1]) - u[1] * (v[0] * w[2] - v[2] * w[0])
        + u[2] * (v[0] * w[1] - v[1] * w[0]);
    det.cmp(&0)
}

/// Whether the closed segment `p0..p1` touches the closed triangle (see the
/// module docs for the grazing rule). Symmetric in `p0` and `p1`.
#[must_use]
pub fn segment_hits_triangle(p0: P3, p1: P3, tri: [P3; 3]) -> bool {
    let [a, b, c] = tri;
    let s0 = orient3d(a, b, c, p0);
    let s1 = orient3d(a, b, c, p1);
    if s0 == Ordering::Equal && s1 == Ordering::Equal {
        return false;
    }
    if (s0 == Ordering::Greater && s1 == Ordering::Greater)
        || (s0 == Ordering::Less && s1 == Ordering::Less)
    {
        return false;
    }
    let e = [
        orient3d(p0, p1, a, b),
        orient3d(p0, p1, b, c),
        orient3d(p0, p1, c, a),
    ];
    let positive = e.contains(&Ordering::Greater);
    let negative = e.contains(&Ordering::Less);
    !(positive && negative)
}

/// Whether `p` lies on the closed triangle `tri` (in its plane, inside it or
/// on its edges). Exact; the 2D side tests use the projection along the axis
/// in which the triangle's normal is largest, so no product leaves `i128`.
#[must_use]
pub fn point_on_triangle(p: P3, tri: [P3; 3]) -> bool {
    let [a, b, c] = tri;
    if orient3d(a, b, c, p) != Ordering::Equal {
        return false;
    }
    let (u, v) = (sub(b, a), sub(c, a));
    let n = [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ];
    if n == [0, 0, 0] {
        // A degenerate face is never indexed; it holds nothing.
        return false;
    }
    let k = (0..3).max_by_key(|&i| n[i].abs()).unwrap_or(2);
    let (i, j) = match k {
        0 => (1, 2),
        1 => (2, 0),
        _ => (0, 1),
    };
    let side = |s: P3, e: P3| -> i128 {
        let (d, w) = (sub(e, s), sub(p, s));
        d[i] * w[j] - d[j] * w[i]
    };
    // The projected triangle has the orientation of `n[k]`.
    let sign = n[k].signum();
    [side(a, b), side(b, c), side(c, a)]
        .iter()
        .all(|s| s * sign >= 0)
}

/// Whether the face `tri` blocks the segment `p0..p1`: the closed segment
/// touches it ([`segment_hits_triangle`]) and neither end lies on it
/// ([`point_on_triangle`]). Symmetric in `p0` and `p1`.
///
/// An observer or a target standing exactly on a wall's plane (the walkmesh
/// edge that a held creature ends on coincides with the wall) is touching the
/// wall, not behind it. With the plain test it was blind in every
/// direction. A segment that crosses the face elsewhere still blocks.
#[must_use]
pub fn face_blocks(p0: P3, p1: P3, tri: [P3; 3]) -> bool {
    segment_hits_triangle(p0, p1, tri) && !point_on_triangle(p0, tri) && !point_on_triangle(p1, tri)
}

/// Whether the closed segment `a..b` meets the closed axis-aligned
/// rectangle `[x0, x1] x [y0, y1]` on the ground (separating axes: the
/// rectangle's two, the segment's bounding box, the segment's normal).
fn segment_meets_rect(a: Point2, b: Point2, (x0, y0): (i64, i64), (x1, y1): (i64, i64)) -> bool {
    let (ax, ay, bx, by) = (
        i64::from(a.x),
        i64::from(a.y),
        i64::from(b.x),
        i64::from(b.y),
    );
    if ax.max(bx) < x0 || ax.min(bx) > x1 || ay.max(by) < y0 || ay.min(by) > y1 {
        return false;
    }
    let c = |x: i64, y: i64| {
        orient2d_wide(
            a,
            b,
            Point2::new(i32::try_from(x).unwrap_or(0), i32::try_from(y).unwrap_or(0)),
        )
        .cmp(&0)
    };
    let signs = [c(x0, y0), c(x1, y0), c(x1, y1), c(x0, y1)];
    !(signs.iter().all(|s| *s == Ordering::Greater) || signs.iter().all(|s| *s == Ordering::Less))
}

impl SightIndex {
    /// Indexes the faces of `view` that block sight by `table`.
    #[must_use]
    pub fn build(view: &WalkmeshView, table: &SightTable, report: &mut SightReport) -> Self {
        report.table_rows = table.len();
        let mut tris = Vec::new();
        for f in &view.faces {
            report.faces += 1;
            if f.class == FaceClass::Degenerate {
                report.degenerate += 1;
                continue;
            }
            match table.blocks(f.material) {
                Some(true) => {}
                Some(false) => continue,
                None => {
                    report.unknown_material += 1;
                    continue;
                }
            }
            let corner = |i: u32| {
                let p = view
                    .vertices
                    .get(usize::try_from(i).unwrap_or(usize::MAX))?;
                Some([clamp_i32(p.x_mm), clamp_i32(p.y_mm), clamp_i32(p.z_mm)])
            };
            let (Some(a), Some(b), Some(c)) = (
                corner(f.vertices[0]),
                corner(f.vertices[1]),
                corner(f.vertices[2]),
            ) else {
                continue;
            };
            tris.push(Tri { p: [a, b, c] });
        }
        report.blocking = tris.len();
        let grid = build_grid(&tris);
        report.grid_cell_mm = grid.cell;
        report.grid_cells = grid.cells.len();
        Self {
            tris,
            grid,
            doors: Vec::new(),
        }
    }

    /// Adds the closed walkmesh of a door: `tris` are world-space triangles
    /// that already passed the material test. Doors are kept in the order
    /// they are added.
    pub fn add_door(&mut self, entity: EntityId, tris: Vec<[P3; 3]>) {
        let tris: Vec<Tri> = tris.into_iter().map(|p| Tri { p }).collect();
        let Some(first) = tris.first() else {
            return;
        };
        let (mut lo, mut hi) = first.bbox();
        for t in &tris[1..] {
            let (l, h) = t.bbox();
            for k in 0..3 {
                lo[k] = lo[k].min(l[k]);
                hi[k] = hi[k].max(h[k]);
            }
        }
        self.doors.push(DoorMesh {
            entity,
            lo,
            hi,
            tris,
        });
    }

    /// Indexed walkmesh faces.
    #[must_use]
    pub fn face_count(&self) -> usize {
        self.tris.len()
    }

    /// Doors with a blocking mesh.
    #[must_use]
    pub fn door_count(&self) -> usize {
        self.doors.len()
    }

    /// Whether the segment `a..b` is blocked. `door_open` says whether a
    /// door is open now; `ignore` names doors that never block this
    /// segment (its endpoints).
    pub fn blocked(
        &self,
        a: P3,
        b: P3,
        door_open: &dyn Fn(EntityId) -> bool,
        ignore: &[EntityId],
    ) -> bool {
        if self.walkmesh_blocks(a, b) {
            return true;
        }
        let (slo, shi) = (
            [a[0].min(b[0]), a[1].min(b[1]), a[2].min(b[2])],
            [a[0].max(b[0]), a[1].max(b[1]), a[2].max(b[2])],
        );
        self.doors.iter().any(|d| {
            !ignore.contains(&d.entity)
                && !door_open(d.entity)
                && (0..3).all(|k| slo[k] <= d.hi[k] && shi[k] >= d.lo[k])
                && d.tris.iter().any(|t| face_blocks(a, b, t.p))
        })
    }

    fn walkmesh_blocks(&self, a: P3, b: P3) -> bool {
        let g = &self.grid;
        if g.cells.is_empty() {
            return false;
        }
        let (pa, pb) = (Point2::new(a[0], a[1]), Point2::new(b[0], b[1]));
        let cell_range = |lo: i64, hi: i64, min: i64, n: i64| {
            let c0 = ((lo - min).div_euclid(g.cell)).clamp(0, n - 1);
            let c1 = ((hi - min).div_euclid(g.cell)).clamp(0, n - 1);
            (c0, c1)
        };
        let (cx0, cx1) = cell_range(
            i64::from(a[0].min(b[0])),
            i64::from(a[0].max(b[0])),
            g.min_x,
            g.nx,
        );
        let (cy0, cy1) = cell_range(
            i64::from(a[1].min(b[1])),
            i64::from(a[1].max(b[1])),
            g.min_y,
            g.ny,
        );
        let mut candidates: Vec<u32> = Vec::new();
        for cy in cy0..=cy1 {
            for cx in cx0..=cx1 {
                let x0 = g.min_x + cx * g.cell;
                let y0 = g.min_y + cy * g.cell;
                if !segment_meets_rect(pa, pb, (x0, y0), (x0 + g.cell, y0 + g.cell)) {
                    continue;
                }
                if let Some(cell) = usize::try_from(cy * g.nx + cx)
                    .ok()
                    .and_then(|i| g.cells.get(i))
                {
                    candidates.extend_from_slice(cell);
                }
            }
        }
        candidates.sort_unstable();
        candidates.dedup();
        candidates.iter().any(|&i| {
            self.tris
                .get(i as usize)
                .is_some_and(|t| face_blocks(a, b, t.p))
        })
    }

    /// Whether the segment `a..b` is blocked by testing every face (the
    /// reference the grid must agree with; tests).
    #[doc(hidden)]
    pub fn blocked_exhaustive(
        &self,
        a: P3,
        b: P3,
        door_open: &dyn Fn(EntityId) -> bool,
        ignore: &[EntityId],
    ) -> bool {
        self.tris.iter().any(|t| face_blocks(a, b, t.p))
            || self.doors.iter().any(|d| {
                !ignore.contains(&d.entity)
                    && !door_open(d.entity)
                    && d.tris.iter().any(|t| face_blocks(a, b, t.p))
            })
    }
}

fn build_grid(tris: &[Tri]) -> Grid {
    if tris.is_empty() {
        return Grid::default();
    }
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (i64::MAX, i64::MAX, i64::MIN, i64::MIN);
    let boxes: Vec<(P3, P3)> = tris.iter().map(Tri::bbox).collect();
    for (lo, hi) in &boxes {
        min_x = min_x.min(i64::from(lo[0]));
        min_y = min_y.min(i64::from(lo[1]));
        max_x = max_x.max(i64::from(hi[0]));
        max_y = max_y.max(i64::from(hi[1]));
    }
    let extent = (max_x - min_x).max(max_y - min_y).max(1);
    let cell = MIN_CELL_MM.max((extent + MAX_GRID_DIM - 1) / MAX_GRID_DIM);
    let nx = (max_x - min_x) / cell + 1;
    let ny = (max_y - min_y) / cell + 1;
    let mut cells: Vec<Vec<u32>> = vec![Vec::new(); usize::try_from(nx * ny).unwrap_or(0)];
    for (i, (lo, hi)) in boxes.iter().enumerate() {
        let id = u32::try_from(i).unwrap_or(u32::MAX);
        let c = |v: i32, min: i64| (i64::from(v) - min) / cell;
        for cy in c(lo[1], min_y)..=c(hi[1], min_y) {
            for cx in c(lo[0], min_x)..=c(hi[0], min_x) {
                if let Some(slot) = usize::try_from(cy * nx + cx)
                    .ok()
                    .and_then(|k| cells.get_mut(k))
                {
                    slot.push(id);
                }
            }
        }
    }
    Grid {
        min_x,
        min_y,
        cell,
        nx,
        ny,
        cells,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TRI: [P3; 3] = [[0, 0, 0], [4000, 0, 0], [0, 4000, 0]];

    #[test]
    fn a_segment_through_a_triangle_hits_and_one_beside_it_does_not() {
        assert!(segment_hits_triangle(
            [1000, 1000, -500],
            [1000, 1000, 500],
            TRI
        ));
        assert!(!segment_hits_triangle(
            [3000, 3000, -500],
            [3000, 3000, 500],
            TRI
        ));
        // Entirely above.
        assert!(!segment_hits_triangle(
            [1000, 1000, 100],
            [1000, 1000, 500],
            TRI
        ));
    }

    #[test]
    fn touching_an_edge_or_a_corner_hits_and_a_coplanar_segment_grazes() {
        // On the hypotenuse, a corner, an end exactly in the plane.
        assert!(segment_hits_triangle(
            [2000, 2000, -1],
            [2000, 2000, 1],
            TRI
        ));
        assert!(segment_hits_triangle([0, 0, -1], [0, 0, 1], TRI));
        assert!(segment_hits_triangle(
            [1000, 1000, 0],
            [1000, 1000, 500],
            TRI
        ));
        // In the plane: no block.
        assert!(!segment_hits_triangle(
            [-500, 1000, 0],
            [5000, 1000, 0],
            TRI
        ));
    }

    #[test]
    fn a_point_on_a_face_is_found_inside_on_an_edge_and_on_a_corner_only() {
        assert!(point_on_triangle([1000, 1000, 0], TRI), "inside");
        assert!(point_on_triangle([2000, 2000, 0], TRI), "on the hypotenuse");
        assert!(point_on_triangle([0, 0, 0], TRI), "corner");
        assert!(
            !point_on_triangle([3000, 3000, 0], TRI),
            "outside, in plane"
        );
        assert!(!point_on_triangle([1000, 1000, 1], TRI), "off the plane");
        assert!(!point_on_triangle([-1, 1000, 0], TRI), "beyond an edge");
        // A vertical face, whose normal is along x, and the other winding.
        let wall = [[500, 0, 0], [500, 3000, 0], [500, 3000, 3000]];
        let flipped = [wall[0], wall[2], wall[1]];
        for w in [wall, flipped] {
            assert!(point_on_triangle([500, 2000, 1000], w));
            assert!(
                !point_on_triangle([500, 500, 2000], w),
                "above the diagonal"
            );
            assert!(!point_on_triangle([501, 2000, 1000], w));
        }
        // A degenerate triangle holds nothing.
        assert!(!point_on_triangle(
            [1, 1, 1],
            [[0, 0, 0], [1, 1, 1], [2, 2, 2]]
        ));
    }

    #[test]
    fn a_face_does_not_block_a_segment_that_starts_or_ends_on_it() {
        let wall = [[500, 0, 0], [500, 3000, 0], [500, 3000, 3000]];
        // Across the wall: blocks.
        assert!(face_blocks([0, 2000, 1000], [1000, 2000, 1000], wall));
        // From a point on the wall to the open side, either way round: clear.
        assert!(!face_blocks([500, 2000, 1000], [0, 2000, 1000], wall));
        assert!(!face_blocks([0, 2000, 1000], [500, 2000, 1000], wall));
        assert!(!face_blocks([500, 2000, 1000], [1000, 2000, 1000], wall));
        // The plain test still calls these touching.
        assert!(segment_hits_triangle(
            [500, 2000, 1000],
            [0, 2000, 1000],
            wall
        ));
        // An end on the wall's plane but outside the face does not matter:
        // the segment passes beside the face either way.
        assert!(!face_blocks([500, 3500, 1000], [0, 3500, 1000], wall));
        // A segment that passes through the face while its end is on another
        // face of the same plane still blocks on the first.
        assert!(face_blocks([0, 2000, 1000], [1000, 2000, 1000], wall));
    }

    #[test]
    fn the_face_rule_is_symmetric_and_does_not_overflow() {
        let wall = [[500, 0, 0], [500, 3000, 0], [500, 3000, 3000]];
        for (a, b) in [
            ([500, 2000, 1000], [0, 2000, 1000]),
            ([0, 2000, 1000], [1000, 2000, 1000]),
            ([500, 2000, 1000], [500, 100, 100]),
            ([-9, -9, -9], [4100, 100, 77]),
        ] {
            assert_eq!(
                face_blocks(a, b, wall),
                face_blocks(b, a, wall),
                "{a:?} {b:?}"
            );
        }
        let m = 1_000_000_000;
        let t = [[-m, -m, -m], [m, -m, m], [-m, m, m]];
        let _ = face_blocks([m, m, -m], [-m, -m, m], t);
        let _ = point_on_triangle([0, 0, 0], t);
        let _ = point_on_triangle([m, -m, m], t);
    }

    #[test]
    fn the_test_is_symmetric() {
        let cases = [
            ([1000, 1000, -500], [1000, 1000, 500]),
            ([3000, 3000, -500], [3000, 3000, 500]),
            ([2000, 2000, -1], [2000, 2000, 1]),
            ([-500, 1000, 0], [5000, 1000, 0]),
            ([1000, 1000, 0], [1000, 1000, 500]),
            ([-9, -9, -9], [4100, 100, 77]),
        ];
        for (a, b) in cases {
            assert_eq!(
                segment_hits_triangle(a, b, TRI),
                segment_hits_triangle(b, a, TRI),
                "{a:?} {b:?}"
            );
        }
    }

    #[test]
    fn extreme_coordinates_do_not_overflow() {
        let m = 1_000_000_000;
        let t = [[-m, -m, -m], [m, -m, m], [-m, m, m]];
        let _ = segment_hits_triangle([m, m, -m], [-m, -m, m], t);
        let _ = segment_hits_triangle([m, m, m], [-m, -m, -m], t);
    }

    #[test]
    fn rect_test_matches_the_geometry() {
        let a = Point2::new(0, 0);
        let b = Point2::new(10_000, 10_000);
        assert!(segment_meets_rect(a, b, (4_000, 4_000), (6_000, 6_000)));
        assert!(
            segment_meets_rect(a, b, (4_000, 0), (6_000, 4_000)),
            "corner touch"
        );
        assert!(!segment_meets_rect(a, b, (6_000, 0), (10_000, 4_000)));
        assert!(!segment_meets_rect(a, b, (-5_000, -5_000), (-1, -1)));
    }

    #[test]
    fn sight_table_reads_the_column() {
        let mut t = cotoroid_formats::twoda::TwoDa::new(vec!["label".into(), "lineofsight".into()]);
        t.push_row(vec![Some("a".into()), Some("1".into())]);
        t.push_row(vec![Some("b".into()), Some("0".into())]);
        t.push_row(vec![Some("c".into()), None]);
        let s = SightTable::from_twoda(&t);
        assert_eq!(s.blocks(0), Some(true));
        assert_eq!(s.blocks(1), Some(false));
        assert_eq!(s.blocks(2), None);
        assert_eq!(s.blocks(99), None);
        let none = SightTable::from_twoda(&cotoroid_formats::twoda::TwoDa::new(vec!["x".into()]));
        assert!(none.is_empty());
    }
}
