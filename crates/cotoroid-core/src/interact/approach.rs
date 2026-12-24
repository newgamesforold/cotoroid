// SPDX-License-Identifier: GPL-3.0-or-later

//! The approach point of an interaction (ADR-0020, `specs/interaction.md`
//! section 4): the target's own position when it stands on the walkable
//! mesh, else the nearest walkable lattice point to it.
//!
//! All integer: the closest point of each walkable face's ground triangle
//! to the target (`i128`), the smallest squared distance wins and ties go
//! to the lowest face index. The rounded closest point can lie a fraction
//! of a millimetre outside its face, so it is moved toward the face's
//! centroid in sixty-fourths until the walkmesh locates it. Nothing here
//! reads a clock or iterates a hash container.

use crate::walkmesh::AreaWalkmesh;
use cotoroid_protocol::FaceClass;

fn dist_sq(a: [i64; 2], b: [i64; 2]) -> i128 {
    let dx = i128::from(a[0]) - i128::from(b[0]);
    let dy = i128::from(a[1]) - i128::from(b[1]);
    dx * dx + dy * dy
}

/// Division rounded to the nearest integer, halves away from zero
/// (`den > 0`).
fn round_div(num: i128, den: i128) -> i128 {
    if num >= 0 {
        (num + den / 2) / den
    } else {
        -((-num + den / 2) / den)
    }
}

/// The closest point of segment `a..b` to `p` (rounded to the lattice).
fn closest_on_segment(p: [i64; 2], a: [i64; 2], b: [i64; 2]) -> [i64; 2] {
    let ab = [
        i128::from(b[0]) - i128::from(a[0]),
        i128::from(b[1]) - i128::from(a[1]),
    ];
    let ap = [
        i128::from(p[0]) - i128::from(a[0]),
        i128::from(p[1]) - i128::from(a[1]),
    ];
    let den = ab[0] * ab[0] + ab[1] * ab[1];
    let num = ap[0] * ab[0] + ap[1] * ab[1];
    if den == 0 || num <= 0 {
        return a;
    }
    if num >= den {
        return b;
    }
    let x = i128::from(a[0]) + round_div(ab[0] * num, den);
    let y = i128::from(a[1]) + round_div(ab[1] * num, den);
    [
        i64::try_from(x).unwrap_or(a[0]),
        i64::try_from(y).unwrap_or(a[1]),
    ]
}

fn orient(a: [i64; 2], b: [i64; 2], c: [i64; 2]) -> i128 {
    (i128::from(b[0]) - i128::from(a[0])) * (i128::from(c[1]) - i128::from(a[1]))
        - (i128::from(b[1]) - i128::from(a[1])) * (i128::from(c[0]) - i128::from(a[0]))
}

/// The closest point of the closed triangle `t` to `p`.
fn closest_on_triangle(p: [i64; 2], t: [[i64; 2]; 3]) -> [i64; 2] {
    let d = [
        orient(t[0], t[1], p),
        orient(t[1], t[2], p),
        orient(t[2], t[0], p),
    ];
    let inside = d.iter().all(|v| *v >= 0) || d.iter().all(|v| *v <= 0);
    if inside {
        return p;
    }
    let mut best = closest_on_segment(p, t[0], t[1]);
    for (a, b) in [(t[1], t[2]), (t[2], t[0])] {
        let q = closest_on_segment(p, a, b);
        if dist_sq(p, q) < dist_sq(p, best) {
            best = q;
        }
    }
    best
}

/// A face candidate: squared distance, face, closest point, ground triangle.
type Candidate = (i128, u32, [i64; 2], [[i64; 2]; 3]);

fn clamp_i32(v: i64) -> i32 {
    i32::try_from(v.clamp(i64::from(i32::MIN), i64::from(i32::MAX))).unwrap_or(0)
}

/// The approach point for a target at `target` (millimetres): the target
/// itself, snapped, when the walkmesh locates it; else the walkable point
/// nearest to it on the ground (see the module docs). `None` when the mesh
/// has no walkable face.
#[must_use]
pub fn approach_point(mesh: &AreaWalkmesh, target: [i32; 3]) -> Option<[i32; 3]> {
    if let Some(p) = mesh.snap(target) {
        return Some(p);
    }
    let p = [i64::from(target[0]), i64::from(target[1])];
    let mut best: Option<Candidate> = None;
    let count = u32::try_from(mesh.face_count()).unwrap_or(u32::MAX);
    for face in 0..count {
        if mesh.face_class(face) != Some(FaceClass::Walkable) {
            continue;
        }
        let Some(c) = mesh.face_corners(face) else {
            continue;
        };
        let t = c.map(|v| [i64::from(v[0]), i64::from(v[1])]);
        let q = closest_on_triangle(p, t);
        let d = dist_sq(p, q);
        if best.as_ref().is_none_or(|b| d < b.0) {
            best = Some((d, face, q, t));
        }
    }
    let (_, face, q, t) = best?;
    settle(mesh, face, q, t, target[2])
}

/// The reachable walkable point nearest to `target` on the ground: flood from the
/// face under `from` over the walkable neighbours and take the closest point
/// of any reached face (ties to the lowest face). For a target on a walkable
/// island the actor cannot enter (a shopkeeper behind a counter). `None` when
/// `from` is off the walkable mesh.
#[must_use]
pub fn nearest_reachable_point(
    mesh: &AreaWalkmesh,
    from: [i32; 3],
    target: [i32; 3],
) -> Option<[i32; 3]> {
    let start = mesh.locate_walkable(from)?;
    let p = [i64::from(target[0]), i64::from(target[1])];
    let mut seen = std::collections::BTreeSet::new();
    let mut queue = std::collections::VecDeque::new();
    seen.insert(start);
    queue.push_back(start);
    let mut best: Option<Candidate> = None;
    while let Some(face) = queue.pop_front() {
        if let Some(c) = mesh.face_corners(face) {
            let t = c.map(|v| [i64::from(v[0]), i64::from(v[1])]);
            let q = closest_on_triangle(p, t);
            let d = dist_sq(p, q);
            if best
                .as_ref()
                .is_none_or(|b| d < b.0 || (d == b.0 && face < b.1))
            {
                best = Some((d, face, q, t));
            }
        }
        for n in mesh.neighbours(face).into_iter().flatten().flatten() {
            if seen.insert(n) {
                queue.push_back(n);
            }
        }
    }
    let (_, face, q, t) = best?;
    settle(mesh, face, q, t, target[2])
}

/// A walkable lattice point at or near `q` inside `face` (see the module docs:
/// moved toward the centroid in sixty-fourths until the walkmesh locates it).
fn settle(
    mesh: &AreaWalkmesh,
    face: u32,
    q: [i64; 2],
    t: [[i64; 2]; 3],
    z: i32,
) -> Option<[i32; 3]> {
    let centroid = [
        (t[0][0] + t[1][0] + t[2][0]) / 3,
        (t[0][1] + t[1][1] + t[2][1]) / 3,
    ];
    for k in 0..=64_i64 {
        let x = q[0] + (centroid[0] - q[0]) * k / 64;
        let y = q[1] + (centroid[1] - q[1]) * k / 64;
        let candidate = [clamp_i32(x), clamp_i32(y), z];
        if mesh.locate_walkable(candidate) == Some(face)
            && let Some(s) = mesh.snap(candidate)
        {
            return Some(s);
        }
    }
    // Every candidate fell outside the face (a sliver): any walkable point
    // of the walk toward the centroid will do.
    (0..=64_i64).find_map(|k| {
        let x = q[0] + (centroid[0] - q[0]) * k / 64;
        let y = q[1] + (centroid[1] - q[1]) * k / 64;
        mesh.snap([clamp_i32(x), clamp_i32(y), z])
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closest_points_on_a_triangle() {
        let t = [[0, 0], [1000, 0], [0, 1000]];
        assert_eq!(closest_on_triangle([100, 100], t), [100, 100]);
        assert_eq!(closest_on_triangle([500, -300], t), [500, 0]);
        assert_eq!(closest_on_triangle([-50, -50], t), [0, 0]);
        assert_eq!(closest_on_triangle([1000, 1000], t), [500, 500]);
        assert_eq!(closest_on_segment([5, 5], [0, 0], [0, 0]), [0, 0]);
        assert_eq!(round_div(-3, 2), -2);
        assert_eq!(round_div(3, 2), 2);
    }
}
