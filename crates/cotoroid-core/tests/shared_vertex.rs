// SPDX-License-Identifier: GPL-3.0-or-later

//! A step that starts on a vertex or an edge shared by several faces does
//! not depend on which face `locate_walkable` returns (ADR-0015 amendment
//! 3, `specs/movement.md` section 5, step 0). Synthetic meshes only; no game
//! content.
//!
//! The first trace starts from the face `locate_walkable` picks (the lowest
//! index at the height). When it is blocked, the step is retried from every
//! other walkable face that contains the start point at the same height, in
//! face order, and the result that goes furthest along the step is kept (the
//! first of equals).

use cotoroid_core::AreaWalkmesh;
use cotoroid_core::walkmesh::RoomWalkmesh;
use cotoroid_formats::surfacemat::SurfaceTable;
use cotoroid_formats::walkmesh::{Walkmesh, WalkmeshKind};
use proptest::prelude::*;

const WALK: u32 = 1;
const WALL: u32 = 7;
const SPEED: i64 = 75;

fn build(m: &Walkmesh) -> AreaWalkmesh {
    let mut flags = vec![Some(false); 31];
    flags[WALK as usize] = Some(true);
    AreaWalkmesh::build(
        &[RoomWalkmesh {
            room: 0,
            walkmesh: m,
        }],
        &SurfaceTable::from_flags(flags),
    )
}

/// Pushes a vertex given in millimetres, at height `z` mm.
fn vertex(m: &mut Walkmesh, x: i32, y: i32, z: i32) -> u32 {
    m.vertices
        .push([x as f32 / 1000.0, y as f32 / 1000.0, z as f32 / 1000.0]);
    (m.vertices.len() - 1) as u32
}

/// Three faces meet at the origin. Face 0 lies south-east and its side along
/// `y = 0` is a boundary facing north; face 1 lies south-west and shares the
/// side `v-s` with face 0; face 2 lies north-west, shares the side `a-v`
/// with face 1 and touches face 0 only at the vertex `v`.
fn fan() -> AreaWalkmesh {
    let mut m = Walkmesh::new(WalkmeshKind::Area);
    let v = vertex(&mut m, 0, 0, 0);
    let e = vertex(&mut m, 921, 0, 0);
    let s = vertex(&mut m, 921, -14_225, 0);
    let a = vertex(&mut m, -3_400, 0, 0);
    let b = vertex(&mut m, 1, 989, 0);
    m.push_face([s, e, v], WALK); // 0
    m.push_face([v, a, s], WALK); // 1
    m.push_face([a, v, b], WALK); // 2
    build(&m)
}

/// A step north from the shared vertex: the picked face (0) has a boundary
/// side facing the step, face 2 takes it.
#[test]
fn a_step_from_a_shared_vertex_is_free_from_another_face() {
    let mesh = fan();
    assert_eq!(mesh.locate_walkable([0, 0, 0]), Some(0));
    assert_eq!(mesh.faces_containing(0, 0), vec![0, 1, 2]);
    let r = mesh.resolve_step([0, 0, 0], 0, SPEED).expect("on the mesh");
    assert_eq!((r.end, r.face, r.blocks), ([0, 75, 0], 2, 0));
}

/// Other headings from the same vertex: where a face at the vertex lets the
/// step go on, the step goes on; where the picked face already does, nothing
/// changes; where no face does, the first face's result stands.
#[test]
fn a_step_from_a_shared_vertex_goes_the_furthest_of_the_faces() {
    let mesh = fan();
    // North-west (into face 2).
    let r = mesh.resolve_step([0, 0, 0], -50, 50).expect("on the mesh");
    assert_eq!((r.end, r.face, r.blocks), ([-50, 50, 0], 2, 0));
    // South (the picked face takes it): unchanged.
    let r = mesh
        .resolve_step([0, 0, 0], 0, -SPEED)
        .expect("on the mesh");
    assert_eq!((r.end, r.blocks), ([0, -75, 0], 0));
    // North-east: no face at the vertex lies there, so the step is blocked
    // whichever face starts it. Face 0 slides east along its boundary (40 mm
    // along the step's x); face 2 slides north-north-east along its side
    // `v-b`, which goes further along the step, and is kept.
    let r = mesh.resolve_step([0, 0, 0], 40, 60).expect("on the mesh");
    assert!(mesh.locate_walkable(r.end).is_some());
    assert_eq!((r.face, r.blocks), (2, 1));
    let along = i64::from(r.end[0]) * 40 + i64::from(r.end[1]) * 60;
    assert!(along > 40 * 40, "{:?}", r.end);
}

/// Two faces meet at a point of an edge that one of them does not share
/// with the other (a T-junction: face 0's side is the whole line `y = 0`
/// from -1,000 to 3,000, face 1's side is the part from 0 to 2,000; the
/// sides do not have the same endpoints, so the faces are not neighbours).
fn t_junction() -> AreaWalkmesh {
    let mut m = Walkmesh::new(WalkmeshKind::Area);
    let a0 = vertex(&mut m, -1_000, 0, 0);
    let a1 = vertex(&mut m, 3_000, 0, 0);
    let a2 = vertex(&mut m, 1_000, -2_000, 0);
    let b0 = vertex(&mut m, 0, 0, 0);
    let b1 = vertex(&mut m, 2_000, 0, 0);
    let b2 = vertex(&mut m, 1_000, 1_500, 0);
    m.push_face([a0, a2, a1], WALK); // 0, south of the line
    m.push_face([b0, b1, b2], WALK); // 1, north of the line
    build(&m)
}

#[test]
fn a_step_from_a_shared_edge_is_free_from_another_face() {
    let mesh = t_junction();
    assert_eq!(mesh.faces_containing(1_000, 0), vec![0, 1]);
    assert_eq!(mesh.locate_walkable([1_000, 0, 0]), Some(0));
    let r = mesh
        .resolve_step([1_000, 0, 0], 0, SPEED)
        .expect("on the mesh");
    assert_eq!((r.end, r.face, r.blocks), ([1_000, 75, 0], 1, 0));
    // North-east too, wherever the point is along the shared stretch.
    for x in [200, 500, 1_000, 1_800] {
        let r = mesh.resolve_step([x, 0, 0], 30, 60).expect("on the mesh");
        assert_eq!((r.end, r.face, r.blocks), ([x + 30, 60, 0], 1, 0), "x={x}");
    }
    // Along the line, and south, face 0 takes the step as before.
    let r = mesh
        .resolve_step([1_000, 0, 0], 70, 0)
        .expect("on the mesh");
    assert_eq!((r.end, r.face, r.blocks), ([1_070, 0, 0], 0, 0));
    let r = mesh
        .resolve_step([1_000, 0, 0], 0, -SPEED)
        .expect("on the mesh");
    assert_eq!((r.end, r.face, r.blocks), ([1_000, -75, 0], 0, 0));
}

/// A point inside a single face: the retry has no other face to try, and a
/// blocked step is exactly the single-face result (a slide along the
/// boundary `a-b`).
#[test]
fn a_step_from_an_interior_point_is_unchanged() {
    let mesh = fan();
    assert_eq!(mesh.faces_containing(-1_000, 650), vec![2]);
    let r = mesh
        .resolve_step([-1_000, 650, 0], 0, SPEED)
        .expect("on the mesh");
    assert_eq!(r.face, 2);
    assert_eq!(r.blocks, 1);
    assert!(r.end[1] > 650 && r.end[0] > -1_000, "{:?}", r.end);
    assert!(mesh.locate_walkable(r.end).is_some());
    // A free step from an interior point.
    let r = mesh
        .resolve_step([-2_000, 100, 0], 0, 50)
        .expect("on the mesh");
    assert_eq!((r.end, r.face, r.blocks), ([-2_000, 150, 0], 2, 0));
    // Not on the mesh.
    assert_eq!(mesh.resolve_step([0, 5_000, 0], 0, 50), None);
}

/// A face that contains the point at another height (a floor above) is not
/// a start: it is not the surface the entity stands on.
#[test]
fn the_retry_ignores_faces_at_another_height() {
    let mut m = Walkmesh::new(WalkmeshKind::Area);
    let a = vertex(&mut m, -1_000, 0, 0);
    let b = vertex(&mut m, 1_000, 0, 0);
    let c = vertex(&mut m, 0, -2_000, 0);
    let d = vertex(&mut m, -1_000, 0, 3_000);
    let e = vertex(&mut m, 1_000, 0, 3_000);
    let f = vertex(&mut m, 0, 2_000, 3_000);
    m.push_face([a, c, b], WALK); // 0, at height 0, boundary on y = 0
    m.push_face([d, e, f], WALK); // 1, at height 3,000, north of it
    let mesh = build(&m);
    assert_eq!(mesh.faces_containing(0, 0), vec![0, 1]);
    assert_eq!(mesh.locate_walkable([0, 0, 0]), Some(0));
    assert_eq!(mesh.locate_walkable([0, 0, 3_000]), Some(1));
    let r = mesh.resolve_step([0, 0, 0], 0, SPEED).expect("on the mesh");
    assert_eq!((r.end, r.face, r.blocks), ([0, 0, 0], 0, 1));
    // From the upper floor the same step is free.
    let r = mesh
        .resolve_step([0, 0, 3_000], 0, SPEED)
        .expect("on the mesh");
    assert_eq!((r.end, r.face, r.blocks), ([0, 75, 3_000], 1, 0));
}

/// A fan around `centre`: spoke `i` ends at `centre + spokes[i]`; slice `i`
/// joins spokes `i` and `i + 1`; `kind[i]` is 0 walkable, 1 wall, 2 missing.
fn fan_mesh(centre: (i32, i32), spokes: &[(i32, i32)], kind: &[u8]) -> AreaWalkmesh {
    let mut m = Walkmesh::new(WalkmeshKind::Area);
    let c = vertex(&mut m, centre.0, centre.1, 0);
    let ends: Vec<u32> = spokes
        .iter()
        .map(|&(x, y)| vertex(&mut m, centre.0 + x, centre.1 + y, 0))
        .collect();
    for i in 0..spokes.len() {
        let mat = match kind[i] {
            0 => WALK,
            1 => WALL,
            _ => continue,
        };
        m.push_face([c, ends[i], ends[(i + 1) % spokes.len()]], mat);
    }
    build(&m)
}

type FanCase = (Vec<(i32, i32)>, Vec<u8>);

/// Unit directions (thousandths) at 45 degree steps, counter-clockwise: no
/// float and no trigonometry in the generator.
const DIRS: [(i32, i32); 8] = [
    (1_000, 0),
    (707, 707),
    (0, 1_000),
    (-707, 707),
    (-1_000, 0),
    (-707, -707),
    (0, -1_000),
    (707, -707),
];

/// 8 spokes (45 degree slices) or 4 (90 degree slices), each moved by up
/// to 300 mm in x and y, with lengths of 2 to 5 m; each slice walkable, a
/// wall or missing.
fn arb_fan() -> impl Strategy<Value = FanCase> {
    (
        any::<bool>(),
        proptest::collection::vec((-300_i32..=300, -300_i32..=300, 2_000_i32..=5_000), 8),
        proptest::collection::vec(0_u8..3, 8),
    )
        .prop_map(|(coarse, jr, kind)| {
            let step = if coarse { 2 } else { 1 };
            let n = 8 / step;
            let spokes = (0..n)
                .map(|i| {
                    let (dx, dy) = DIRS[i * step];
                    let (jx, jy, r) = jr[i];
                    (dx * r / 1_000 + jx, dy * r / 1_000 + jy)
                })
                .collect();
            (spokes, kind[..n].to_vec())
        })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// From the centre, from points on the spokes and from points inside the
    /// slices of a fan with walls and holes, in every direction: a step ends
    /// on a walkable face, deterministically (a second call and a rebuilt
    /// mesh give the same result), and is at most a speed long.
    #[test]
    fn steps_from_a_fan_never_leave_the_mesh_and_are_deterministic(
        (spokes, kind) in arb_fan(),
        centre in (-3_000_i32..=3_000, -3_000_i32..=3_000),
        pick in 0_usize..32, frac in 0_i32..=1_000,
        dx in -SPEED..=SPEED, dy in -SPEED..=SPEED,
    ) {
        let mesh = fan_mesh(centre, &spokes, &kind);
        let again = fan_mesh(centre, &spokes, &kind);
        let n = spokes.len();
        // The centre, a point on a spoke, a point on a slice.
        let (sx, sy) = spokes[pick % n];
        let (nx, ny) = spokes[(pick + 1) % n];
        let from = match pick % 3 {
            0 => (centre.0, centre.1),
            1 => (centre.0 + sx * frac / 1_000, centre.1 + sy * frac / 1_000),
            _ => (
                centre.0 + (sx + nx) * frac / 2_000,
                centre.1 + (sy + ny) * frac / 2_000,
            ),
        };
        let from = [from.0, from.1, 0];
        let r = mesh.resolve_step(from, dx, dy);
        prop_assert_eq!(r, again.resolve_step(from, dx, dy));
        prop_assert_eq!(r, mesh.resolve_step(from, dx, dy));
        match (mesh.locate_walkable(from), r) {
            (None, r) => prop_assert!(r.is_none()),
            (Some(_), None) => prop_assert!(false, "a step from the mesh returned None"),
            (Some(_), Some(r)) => {
                prop_assert!(r.blocks <= 2);
                prop_assert!(
                    mesh.locate_walkable(r.end).is_some(),
                    "{from:?} + ({dx},{dy}) -> {:?} off the mesh", r.end
                );
                prop_assert!(mesh.faces_containing(r.end[0], r.end[1]).contains(&r.face));
                let (mx, my) = (
                    i64::from(r.end[0] - from[0]),
                    i64::from(r.end[1] - from[1]),
                );
                prop_assert!(mx * mx + my * my <= (SPEED * SPEED) * 2 + 16, "moved {mx},{my}");
            }
        }
    }
}
