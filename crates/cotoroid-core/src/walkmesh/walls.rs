// SPDX-License-Identifier: GPL-3.0-or-later

//! The room a walking body keeps from the edges of the floor (ADR-0015
//! amendment 24).
//!
//! In the original saves of both games no creature that has moved stands
//! nearer to an edge of the walkable floor than its `appearance.2da`
//! `perspace`, and many stand at exactly that distance (`specs/movement.md`
//! section 12). So a step that ends nearer is pushed back out, and the corners
//! and the end of a planned path are moved out the same way before it is
//! walked.
//!
//! An edge counts when no walkable floor lies beyond it. The sides the mesh
//! leaves unlinked inside a floor (a gap of millimetres between two rooms) are
//! no edges to a body, or they would stand in the way as walls 0.7 m thick.

use super::*;

/// Beyond an edge, floor this near (on the ground) continues it.
const BEYOND_MM: i64 = 40;
/// And this near in height.
const BEYOND_Z_MM: i64 = 600;
/// An edge is looked at in pieces of about this length.
const PIECE_MM: i64 = 100;
/// An edge this far above or below a body is on another floor.
const LEVEL_MM: i64 = 1_500;
/// Pushes tried before a point counts as having no clear place near it: each
/// pushes it off the nearest edge, and a right-angled corner takes two.
const MAX_PUSHES: usize = 8;
/// How fast a body that stands too near an edge (a save of an earlier build, a
/// script's jump) comes off it: half its step, at least this much.
const COME_OFF_MM: i64 = 10;

/// A piece of the floor's edge; the floor lies left of `a -> b`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Wall {
    a: [i32; 3],
    b: [i32; 3],
}

/// The edges of the walkable floor, by the cells of the mesh's grid.
#[derive(Debug, Clone, Default)]
pub(super) struct Walls {
    walls: Vec<Wall>,
    cells: Vec<Vec<u32>>,
}

/// The nearest point of an edge to a body.
struct Near {
    dist2: i128,
    at: [i64; 2],
    wall: usize,
}

fn lerp(a: [i32; 3], b: [i32; 3], num: i64, den: i64) -> [i32; 3] {
    let c = |k: usize| {
        let (p, q) = (i64::from(a[k]), i64::from(b[k]));
        clamp_i32(p + (q - p) * num / den)
    };
    [c(0), c(1), c(2)]
}

/// `v * num / den`, rounded away from zero (`den > 0`).
fn scale_out(v: i128, num: i128, den: i128) -> i64 {
    let p = v * num;
    let q = (p.abs() + den - 1) / den;
    i64::try_from(q * p.signum()).unwrap_or(0)
}

impl AreaWalkmesh {
    /// Whether walkable floor lies just beyond `at` in the direction `out` of
    /// length `len`.
    fn floor_beyond(&self, at: [i32; 3], out: [i64; 2], len: i64) -> bool {
        let x = i64::from(at[0]) + out[0] * BEYOND_MM / len;
        let y = i64::from(at[1]) + out[1] * BEYOND_MM / len;
        self.faces_containing(clamp_i32(x), clamp_i32(y))
            .into_iter()
            .filter(|&f| self.pathable(f))
            .filter_map(|f| self.height(f, clamp_i32(x), clamp_i32(y)))
            .any(|h| (i64::from(h) - i64::from(at[2])).abs() <= BEYOND_Z_MM)
    }

    fn build_walls(&self) -> Walls {
        let mut walls = Vec::new();
        for (id, f) in self.faces.iter().enumerate() {
            let id = u32::try_from(id).unwrap_or(u32::MAX);
            if !self.pathable(id) {
                continue;
            }
            for side in (0..3).filter(|&s| f.neighbours[s].is_none()) {
                let (mut a, mut b) = self.side_points(id, side);
                if self.winding(id) < 0 {
                    std::mem::swap(&mut a, &mut b);
                }
                let d = [i64::from(b[0] - a[0]), i64::from(b[1] - a[1])];
                let len = (d[0] * d[0] + d[1] * d[1]).isqrt();
                if len == 0 {
                    continue;
                }
                // The floor is on the left, so the way out is on the right.
                let out = [d[1], -d[0]];
                let pieces = (len / PIECE_MM).max(1);
                let mut from: Option<i64> = None;
                for i in 0..=pieces {
                    let wall = i < pieces
                        && !self.floor_beyond(lerp(a, b, 2 * i + 1, 2 * pieces), out, len);
                    match (wall, from) {
                        (true, None) => from = Some(i),
                        (false, Some(start)) => {
                            walls.push(Wall {
                                a: lerp(a, b, start, pieces),
                                b: lerp(a, b, i, pieces),
                            });
                            from = None;
                        }
                        _ => {}
                    }
                }
            }
        }
        let g = &self.grid;
        let mut cells = vec![Vec::new(); g.cells.len()];
        for (i, w) in walls.iter().enumerate() {
            let range = |k: usize, min: i64, n: i64| {
                let (p, q) = (i64::from(w.a[k]), i64::from(w.b[k]));
                let c = |v: i64| (v - min).div_euclid(g.cell).clamp(0, n - 1);
                c(p.min(q))..=c(p.max(q))
            };
            if cells.is_empty() {
                break;
            }
            for cy in range(1, g.min_y, g.ny) {
                for cx in range(0, g.min_x, g.nx) {
                    if let Ok(c) = usize::try_from(cy * g.nx + cx) {
                        cells[c].push(u32::try_from(i).unwrap_or(u32::MAX));
                    }
                }
            }
        }
        Walls { walls, cells }
    }

    fn walls(&self) -> &Walls {
        self.walls.get_or_init(|| self.build_walls())
    }

    /// The edges nearer than `r` to `p`, in edge order.
    fn edges_within(&self, p: [i32; 3], r: i64) -> Vec<Near> {
        let walls = self.walls();
        let g = &self.grid;
        if r <= 0 || walls.cells.is_empty() {
            return Vec::new();
        }
        let (px, py) = (i64::from(p[0]), i64::from(p[1]));
        let span = |v: i64, min: i64, n: i64| {
            let c = |v: i64| (v - min).div_euclid(g.cell).clamp(0, n - 1);
            c(v - r)..=c(v + r)
        };
        let mut ids: Vec<u32> = Vec::new();
        for cy in span(py, g.min_y, g.ny) {
            for cx in span(px, g.min_x, g.nx) {
                if let Ok(c) = usize::try_from(cy * g.nx + cx) {
                    ids.extend(&walls.cells[c]);
                }
            }
        }
        ids.sort_unstable();
        ids.dedup();
        let here = Point2::new(p[0], p[1]);
        ids.into_iter()
            .filter_map(|i| {
                let w = &walls.walls[i as usize];
                let c = closest_on_segment(here, xy(w.a), xy(w.b));
                let at = [i64::from(c.x), i64::from(c.y)];
                let (dx, dy) = (i128::from(px - at[0]), i128::from(py - at[1]));
                let dist2 = dx * dx + dy * dy;
                if dist2 >= i128::from(r) * i128::from(r) {
                    return None;
                }
                let (lo, hi) = (w.a[2].min(w.b[2]), w.a[2].max(w.b[2]));
                let z = i64::from(p[2]);
                (z >= i64::from(lo) - LEVEL_MM && z <= i64::from(hi) + LEVEL_MM).then_some(Near {
                    dist2,
                    at,
                    wall: i as usize,
                })
            })
            .collect()
    }

    /// How far `p` is from the nearest edge of the floor, at most `r`.
    #[must_use]
    pub fn wall_gap(&self, p: [i32; 3], r: i64) -> i64 {
        self.edges_within(p, r)
            .iter()
            .map(|n| n.dist2)
            .min()
            .map_or(r.max(0), |d| i64::try_from(d.isqrt()).unwrap_or(r))
    }

    /// The point near `p` that is at least `r` from every edge of the floor:
    /// `p` itself when it is, else `p` pushed off the nearest edge, again for
    /// the next one. `None` when that does not end in a clear place (a gap
    /// narrower than the body) or leaves the floor.
    #[must_use]
    pub fn clear_of_walls(&self, p: [i32; 3], r: i64) -> Option<[i32; 3]> {
        let mut at = p;
        for _ in 0..=MAX_PUSHES {
            let near = self.edges_within(at, r);
            let Some(nearest) = near.iter().min_by_key(|n| (n.dist2, n.wall)) else {
                return Some(at);
            };
            let mut off = [
                i128::from(i64::from(at[0]) - nearest.at[0]),
                i128::from(i64::from(at[1]) - nearest.at[1]),
            ];
            if off == [0, 0] {
                // On the edge, or on a corner of two: off all of them.
                for n in near.iter().filter(|n| n.dist2 == 0) {
                    let w = &self.walls().walls[n.wall];
                    let (ex, ey) = (
                        i128::from(w.b[0]) - i128::from(w.a[0]),
                        i128::from(w.b[1]) - i128::from(w.a[1]),
                    );
                    let len = (ex * ex + ey * ey).isqrt().max(1);
                    off[0] -= ey * 1_000 / len;
                    off[1] += ex * 1_000 / len;
                }
            }
            let len = (off[0] * off[0] + off[1] * off[1]).isqrt();
            if len == 0 {
                return None;
            }
            let want = i128::from(r) + 1;
            let dx = nearest.at[0] + scale_out(off[0], want, len) - i64::from(at[0]);
            let dy = nearest.at[1] + scale_out(off[1], want, len) - i64::from(at[1]);
            at = self.resolve_step(at, dx, dy).filter(|s| s.blocks == 0)?.end;
        }
        None
    }

    /// The end of a body's step from `from` to `to`, kept `r` from the edges of
    /// the floor. A body that already stood nearer comes off them little by
    /// little (`pace` is its step). `None` when no such place is near: the body
    /// does not fit there.
    #[must_use]
    pub fn keep_clear(&self, from: [i32; 3], to: [i32; 3], r: i64, pace: i64) -> Option<[i32; 3]> {
        let have = self.wall_gap(to, r);
        if have >= r {
            return Some(to);
        }
        let want = r.min(self.wall_gap(from, r) + (pace / 2).max(COME_OFF_MM));
        if have >= want {
            return Some(to);
        }
        self.clear_of_walls(to, want)
    }

    /// [`Self::keep_clear`] for one tick of a path: `next` is the corner the
    /// body walks to now (`None` once it stands on the last one). Near a
    /// corner that itself lies closer to an edge, the body comes as close as
    /// the corner does, so every corner can be reached; a body that does not
    /// fit walks on as it is, so no path ends at a gap.
    #[must_use]
    pub fn keep_path_clear(
        &self,
        from: [i32; 3],
        to: [i32; 3],
        next: Option<[i32; 3]>,
        r: i64,
        pace: i64,
    ) -> [i32; 3] {
        let Some(next) = next else {
            return to;
        };
        let near = i64::try_from(dist(xy(to), xy(next))).unwrap_or(i64::MAX);
        let r = if near < r.saturating_add(pace) {
            self.wall_gap(next, r)
        } else {
            r
        };
        self.keep_clear(from, to, r, pace).unwrap_or(to)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::walkmesh::tests::{grid_wok, table};

    /// A floor of unit squares (1 m) with holes, on one height.
    fn floor(w: u32, h: u32, hole: &dyn Fn(u32, u32) -> bool) -> AreaWalkmesh {
        AreaWalkmesh::build(
            &[RoomWalkmesh {
                room: 0,
                walkmesh: &grid_wok([0.0, 0.0], w, h, hole),
            }],
            &table(),
        )
    }

    #[test]
    fn a_point_is_pushed_off_an_edge_and_a_corner() {
        let mesh = floor(6, 6, &|_, _| false);
        assert_eq!(
            mesh.clear_of_walls([3_000, 3_000, 0], 350),
            Some([3_000, 3_000, 0])
        );
        assert_eq!(mesh.wall_gap([3_000, 100, 0], 350), 100);
        assert_eq!(
            mesh.clear_of_walls([3_000, 100, 0], 350),
            Some([3_000, 351, 0])
        );
        assert_eq!(
            mesh.clear_of_walls([3_000, 0, 0], 350),
            Some([3_000, 351, 0])
        );
        let corner = mesh.clear_of_walls([50, 80, 0], 350).unwrap();
        assert!(mesh.wall_gap(corner, 350) >= 350, "{corner:?}");
        assert!(corner[0] < 400 && corner[1] < 400, "{corner:?}");
    }

    #[test]
    fn a_gap_narrower_than_the_body_has_no_clear_place() {
        // A passage one metre wide.
        let mesh = floor(5, 3, &|x, y| x == 2 && y != 1);
        assert!(mesh.clear_of_walls([2_500, 1_100, 0], 350).is_some());
        assert_eq!(mesh.clear_of_walls([2_500, 1_100, 0], 600), None);
    }

    #[test]
    fn a_body_comes_off_an_edge_little_by_little() {
        let mesh = floor(6, 6, &|_, _| false);
        let to = mesh.keep_clear([3_000, 0, 0], [3_075, 0, 0], 350, 75);
        assert_eq!(to, Some([3_075, 38, 0]));
        let to = mesh.keep_clear([3_000, 400, 0], [3_050, 345, 0], 350, 75);
        assert_eq!(to, Some([3_050, 351, 0]));
    }
}
