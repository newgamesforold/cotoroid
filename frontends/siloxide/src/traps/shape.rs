// SPDX-License-Identifier: GPL-3.0-or-later
//! The area of a trap as something flat that lies on the floor, wherever the floor bends.

use siloxide::asset::MeshData;
use siloxide::prelude::*;

/// Off the floor, in metres, so that nothing flickers.
const FILL_LIFT: f32 = 0.05;
const LINE_LIFT: f32 = 0.065;
/// The edge is cut into pieces of at most this length, but not into more than so many.
const STEP: f32 = 1.0;
const MOST_POINTS: f32 = 96.0;
/// How wide the outline is.
const LINE_WIDTH: f32 = 0.1;
/// Who is so near to the middle of a trap means it, whatever its area.
const NEAR: f32 = 1.5;

fn flat(place: Vec3) -> Vec2 {
    Vec2::new(place.x, place.z)
}

/// The edge in short pieces.
fn edge(corners: &[Vec3]) -> Vec<Vec3> {
    let next = |place: usize| corners[(place + 1) % corners.len()];
    let sides = || {
        corners
            .iter()
            .enumerate()
            .map(|(place, corner)| (*corner, next(place)))
    };
    let length = |(from, to): (Vec3, Vec3)| flat(to - from).length();
    let around: f32 = sides().map(length).sum();
    let step = STEP.max(around / MOST_POINTS);
    sides()
        .flat_map(|(from, to)| {
            let pieces = (length((from, to)) / step).ceil().max(1.0);
            (0..pieces as usize).map(move |piece| from.lerp(to, piece as f32 / pieces))
        })
        .collect()
}

/// The fill and the outline of an area. `floor` tells how high the floor is below a place.
pub fn meshes(
    corners: &[Vec3],
    middle: Vec3,
    floor: impl Fn(Vec3) -> f32,
) -> Option<[MeshData; 2]> {
    if corners.len() < 3 {
        return None;
    }
    let on_floor = |place: Vec3, lift: f32| Vec3::new(place.x, floor(place) + lift, place.z);
    let edge = edge(corners);
    let count = edge.len() as u32;
    // The edge, then a ring halfway to the middle, and the middle.
    let outer: Vec<Vec3> = edge
        .iter()
        .map(|place| on_floor(*place, FILL_LIFT))
        .collect();
    let mut fill = outer.clone();
    let half = edge.iter().map(|place| middle.lerp(*place, 0.5));
    fill.extend(half.map(|place| on_floor(place, FILL_LIFT)));
    fill.push(on_floor(middle, FILL_LIFT));
    // The outline is a ribbon from the edge a little way towards the middle.
    let higher = Vec3::Y * (LINE_LIFT - FILL_LIFT);
    let mut line: Vec<Vec3> = outer.iter().map(|place| *place + higher).collect();
    line.extend(outer.iter().map(|place| {
        let way = flat(middle - *place);
        let inside = way.normalize_or_zero() * LINE_WIDTH.min(way.length() * 0.5);
        on_floor(*place + Vec3::new(inside.x, 0.0, inside.y), LINE_LIFT)
    }));

    let ring = |place: u32| {
        let next = (place + 1) % count;
        [
            place,
            next,
            count + next,
            place,
            count + next,
            count + place,
        ]
    };
    let hub = |place: u32| [count + place, count + (place + 1) % count, 2 * count];
    let of_fill = (0..count).flat_map(|place| ring(place).into_iter().chain(hub(place)));
    let of_line = (0..count).flat_map(ring);
    Some([
        mesh(&fill, of_fill.collect()),
        mesh(&line, of_line.collect()),
    ])
}

fn mesh(places: &[Vec3], indices: Vec<u32>) -> MeshData {
    MeshData {
        positions: places.iter().map(|place| place.to_array()).collect(),
        normals: vec![[0.0, 1.0, 0.0]; places.len()],
        indices,
        ..MeshData::default()
    }
}

/// How far a place on the floor is from the middle of a trap, if whoever points there means the trap.
#[must_use]
pub fn is_meant(place: Vec3, middle: Vec3, corners: &[Vec3]) -> Option<f32> {
    let far = flat(place - middle).length();
    (far <= NEAR || is_inside(flat(place), corners)).then_some(far)
}

fn is_inside(place: Vec2, corners: &[Vec3]) -> bool {
    let sides = corners.iter().enumerate();
    let crossed = sides.filter(|(number, one)| {
        let (one, other) = (flat(**one), flat(corners[(number + 1) % corners.len()]));
        (one.y > place.y) != (other.y > place.y)
            && place.x < (other.x - one.x) * (place.y - one.y) / (other.y - one.y) + one.x
    });
    crossed.count() % 2 == 1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square() -> [Vec3; 4] {
        [(0.0, 0.0), (4.0, 0.0), (4.0, 4.0), (0.0, 4.0)].map(|(x, z)| Vec3::new(x, 1.0, z))
    }

    #[test]
    fn it_follows_the_floor() -> Result<(), BoxError> {
        let middle = Vec3::new(2.0, 1.0, 2.0);
        // The floor rises to the right.
        let [fill, line] = meshes(&square(), middle, |place| place.x * 0.5).ok_or("no mesh")?;
        assert_eq!(fill.positions.len(), 33);
        assert_eq!(fill.indices.len(), 16 * 9);
        assert_eq!(line.positions.len(), 32);
        for (mesh, lift) in [(&fill, FILL_LIFT), (&line, LINE_LIFT)] {
            for [x, y, _] in &mesh.positions {
                assert!((y - x * 0.5 - lift).abs() < 1e-4);
            }
        }
        assert!(meshes(&square()[..2], middle, |_| 0.0).is_none());
        Ok(())
    }

    #[test]
    fn a_long_edge_is_not_cut_too_finely() {
        let large = square().map(|corner| corner * 100.0);
        assert!(edge(&large).len() <= 96 + 4);
    }

    #[test]
    fn one_means_a_trap_inside_its_area_or_near_its_middle() {
        let middle = Vec3::new(2.0, 1.0, 2.0);
        let meant = |x: f32, z: f32| is_meant(Vec3::new(x, 0.0, z), middle, &square());
        assert!(meant(3.9, 3.9).is_some());
        assert!(meant(4.1, 3.9).is_none());
        let small = square().map(|corner| corner * 0.1);
        let near = is_meant(Vec3::new(1.0, 0.0, 0.0), Vec3::splat(0.2), &small);
        assert!(near.is_some());
        assert!(is_meant(Vec3::new(3.0, 0.0, 0.0), Vec3::splat(0.2), &small).is_none());
    }
}
