// SPDX-License-Identifier: GPL-3.0-or-later
//! How far something is from the skin of a head, for hair that has to stay off the face.
//!
//! The distances are worked out once for a grid around the head, when it is loaded. Finding one is then quick.

use std::collections::BTreeMap;

use glam::Vec3;

/// The size of a cell of the grid, and how far from the skin distances are known. In metres.
const CELL: f32 = 0.007;
const BAND: f32 = 0.035;
/// Points that are this near to each other are one, in metres.
const SAME: f32 = 1e-4;
/// A head that needs more cells than this is none.
const MOST_CELLS: usize = 400_000;

/// The skin of a head as it is at rest.
#[derive(Debug, Clone, PartialEq)]
pub struct Skin {
    low: Vec3,
    size: [usize; 3],
    /// Below 0 inside. Without a number where the skin is far away, or where it just ends, as at the neck.
    distances: Vec<f32>,
}

struct Triangle {
    corners: [Vec3; 3],
    normal: Vec3,
    /// Whether the edge from each corner to the next belongs to nothing else.
    ends: [bool; 3],
}

impl Skin {
    /// For triangles of three points each. `None` if there is nothing of it.
    #[must_use]
    pub fn new(points: &[[Vec3; 3]]) -> Option<Self> {
        let triangles = triangles(points);
        let all = || triangles.iter().flat_map(|one| one.corners);
        let low = all().reduce(Vec3::min)? - BAND - CELL;
        let high = all().reduce(Vec3::max)? + BAND + CELL;
        if !(low.is_finite() && high.is_finite()) {
            return None;
        }
        let size = ((high - low) / CELL).ceil();
        if size.x * size.y * size.z > MOST_CELLS as f32 {
            return None;
        }
        let size = size.to_array().map(|side| side as usize + 1);
        let count = size.iter().product();
        // For each cell: how far it is, the way out there, and whether the skin ends at the nearest place.
        let mut nearest = vec![(f32::INFINITY, 0.0_f32, false); count];
        for one in &triangles {
            let from = one.corners.iter().copied().fold(Vec3::INFINITY, Vec3::min) - BAND - low;
            let to = one
                .corners
                .iter()
                .copied()
                .fold(Vec3::NEG_INFINITY, Vec3::max)
                + BAND
                - low;
            let from = (from / CELL).ceil().max(Vec3::ZERO).as_uvec3().to_array();
            let to = (to / CELL).floor().max(Vec3::ZERO).as_uvec3().to_array();
            let range = |axis: usize| from[axis] as usize..=(to[axis] as usize).min(size[axis] - 1);
            for z in range(2) {
                for y in range(1) {
                    for x in range(0) {
                        let point = low + Vec3::new(x as f32, y as f32, z as f32) * CELL;
                        let own = &mut nearest[(z * size[1] + y) * size[0] + x];
                        // No place on it is nearer than its plane.
                        let plane = (point - one.corners[0]).dot(one.normal).abs();
                        if plane > own.0.min(BAND) + SAME {
                            continue;
                        }
                        let (place, is_end) = one.closest(point);
                        let way = point - place;
                        let far = way.length();
                        if far > BAND {
                            continue;
                        }
                        // At an edge several are equally near. The one that is seen most from the front says which side it is.
                        let side = way.dot(one.normal);
                        if far < own.0 - SAME * 0.1 {
                            *own = (far, side, is_end);
                        } else if far < own.0 + SAME * 0.1 && side.abs() > own.1.abs() {
                            *own = (own.0.min(far), side, own.2 || is_end);
                        }
                    }
                }
            }
        }
        let distances = nearest.into_iter().map(|(far, side, is_end)| {
            if is_end || far > BAND {
                f32::NAN
            } else {
                far.copysign(side)
            }
        });
        Some(Self {
            low,
            size,
            distances: distances.collect(),
        })
    }

    /// How far a point is outside, and the way out. Below 0 it is inside. `None` if that is not known.
    #[must_use]
    pub fn distance(&self, point: Vec3) -> Option<(f32, Vec3)> {
        let at = (point - self.low) / CELL;
        let cell = at.floor();
        let [x, y, z] = cell.to_array();
        let fits = |place: f32, side: usize| place >= 0.0 && place + 1.0 < side as f32;
        if !(fits(x, self.size[0]) && fits(y, self.size[1]) && fits(z, self.size[2])) {
            return None;
        }
        let (row, layer) = (self.size[0], self.size[0] * self.size[1]);
        let first = z as usize * layer + y as usize * row + x as usize;
        let own =
            |dx: usize, dy: usize, dz: usize| self.distances[first + dz * layer + dy * row + dx];
        let part = at - cell;
        let mix = |a: f32, b: f32, part: f32| a + (b - a) * part;
        let edges =
            [[0, 0], [1, 0], [0, 1], [1, 1]].map(|[dy, dz]| (own(0, dy, dz), own(1, dy, dz)));
        let along = edges.map(|(a, b)| mix(a, b, part.x));
        let (near, far) = (
            mix(along[0], along[1], part.y),
            mix(along[2], along[3], part.y),
        );
        let distance = mix(near, far, part.z);
        let slopes = edges.map(|(a, b)| b - a);
        let out = Vec3::new(
            mix(
                mix(slopes[0], slopes[1], part.y),
                mix(slopes[2], slopes[3], part.y),
                part.z,
            ),
            mix(along[1] - along[0], along[3] - along[2], part.z),
            far - near,
        );
        distance
            .is_finite()
            .then(|| (distance, out.normalize_or_zero()))
    }
}

/// The triangles that have a size, and which of their edges are open.
fn triangles(points: &[[Vec3; 3]]) -> Vec<Triangle> {
    let name = |point: Vec3| (point / SAME).round().as_ivec3().to_array();
    let edge = |a: Vec3, b: Vec3| {
        let (a, b) = (name(a), name(b));
        (a.min(b), a.max(b))
    };
    let mut edges: BTreeMap<_, u32> = BTreeMap::new();
    let sized = points.iter().filter_map(|corners| {
        let [a, b, c] = *corners;
        Some((*corners, (b - a).cross(c - a).try_normalize()?))
    });
    let sized: Vec<([Vec3; 3], Vec3)> = sized.collect();
    for ([a, b, c], _) in &sized {
        for (from, to) in [(*a, *b), (*b, *c), (*c, *a)] {
            *edges.entry(edge(from, to)).or_default() += 1;
        }
    }
    let all = sized.into_iter().map(|(corners, normal)| {
        let [a, b, c] = corners;
        let ends = [(a, b), (b, c), (c, a)].map(|(from, to)| edges[&edge(from, to)] == 1);
        Triangle {
            corners,
            normal,
            ends,
        }
    });
    all.collect()
}

impl Triangle {
    /// The nearest place on it, and whether the skin ends there.
    fn closest(&self, point: Vec3) -> (Vec3, bool) {
        let [a, b, c] = self.corners;
        // Above its middle, each of these is on the inner side of an edge.
        let within = [(a, b), (b, c), (c, a)]
            .iter()
            .all(|(from, to)| (*to - *from).cross(point - *from).dot(self.normal) >= 0.0);
        if within {
            return (point - self.normal * (point - a).dot(self.normal), false);
        }
        let mut best = (f32::INFINITY, a, false);
        for (index, (from, to)) in [(a, b), (b, c), (c, a)].into_iter().enumerate() {
            let along = to - from;
            let share = (point - from).dot(along) / along.length_squared();
            let place = from + along * share.clamp(0.0, 1.0);
            let far = place.distance_squared(point);
            if far < best.0 {
                best = (far, place, self.ends[index]);
            }
        }
        (best.1, best.2)
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// A ball of triangles, open at the bottom.
    pub(in crate::area) fn ball(radius: f32) -> Vec<[Vec3; 3]> {
        let point = |ring: u32, turn: u32| {
            let (high, round) = (
                ring as f32 / 16.0 * 2.8,
                turn as f32 / 24.0 * std::f32::consts::TAU,
            );
            Vec3::new(
                high.sin() * round.cos(),
                high.cos(),
                high.sin() * round.sin(),
            ) * radius
        };
        let squares = (0..16).flat_map(|ring| (0..24).map(move |turn| (ring, turn)));
        squares
            .flat_map(|(ring, turn)| {
                let next = (turn + 1) % 24;
                let (a, b) = (point(ring, turn), point(ring, next));
                let (c, d) = (point(ring + 1, turn), point(ring + 1, next));
                [[a, b, c], [b, d, c]]
            })
            .collect()
    }

    #[test]
    fn the_skin_knows_how_far_and_which_way_out() {
        let skin = Skin::new(&ball(0.1)).expect("there is a ball");
        for way in [Vec3::X, Vec3::Y, Vec3::new(-0.6, 0.3, 0.7).normalize()] {
            for far in [-0.015_f32, -0.003, 0.004, 0.02] {
                let (found, out) = skin.distance(way * (0.1 + far)).expect("it is near");
                assert!((found - far).abs() < 0.002, "{way} {far}: {found}");
                assert!(out.dot(way) > 0.95, "{way} {far}: {out}");
            }
        }
        assert!(skin.distance(Vec3::X * 0.5).is_none(), "far away");
        assert!(skin.distance(Vec3::NAN).is_none());
    }

    #[test]
    fn the_skin_says_nothing_where_it_ends() {
        let skin = Skin::new(&ball(0.1)).expect("there is a ball");
        assert!(skin.distance(Vec3::new(0.0, -0.115, 0.0)).is_none());
    }

    #[test]
    fn what_has_no_size_has_no_skin() {
        assert!(Skin::new(&[]).is_none());
        assert!(Skin::new(&[[Vec3::ONE; 3]]).is_none());
        let huge = ball(50.0);
        assert!(Skin::new(&huge).is_none());
        assert!(Skin::new(&[[Vec3::NAN, Vec3::X, Vec3::Y]]).is_none());
    }
}
