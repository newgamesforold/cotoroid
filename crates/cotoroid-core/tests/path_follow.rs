// SPDX-License-Identifier: GPL-3.0-or-later

//! The `MoveIntent` path follower never ends a step off the walkmesh
//! (`specs/movement.md` section 5a; ADR-0015 amendment 2). Synthetic meshes
//! only; no game content.
//!
//! Regression for the `end_m01aa` finding (40 of 3,168 path
//! steps ended on a point the walkmesh does not locate): a funnel path may
//! run exactly along a boundary edge, and interpolating between its corners
//! with truncated integer division put the end point a fraction of a
//! millimetre on the far side of the edge.

use cotoroid_core::AreaWalkmesh;
use cotoroid_core::locomotion::walk_path;
use cotoroid_core::walkmesh::RoomWalkmesh;
use cotoroid_formats::surfacemat::SurfaceTable;
use cotoroid_formats::walkmesh::{Walkmesh, WalkmeshKind};
use cotoroid_protocol::Position;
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

/// Pushes a vertex given in millimetres (exact in `f32` after the loader's
/// rounding to the nearest millimetre).
fn vertex(v: &mut Vec<[f32; 3]>, p: (i32, i32)) -> u32 {
    v.push([p.0 as f32 / 1000.0, p.1 as f32 / 1000.0, 0.0]);
    (v.len() - 1) as u32
}

fn p3(p: [i32; 3]) -> Position {
    Position::new(i64::from(p[0]), i64::from(p[1]), i64::from(p[2]))
}

fn at3(p: Position) -> [i32; 3] {
    [p.x_mm as i32, p.y_mm as i32, p.z_mm as i32]
}

/// Plans a path and walks it one tick at a time, asserting that every end
/// point is on a walkable face and no step is longer than the speed plus the
/// slide's nudge; returns the ticks used (fails past `limit`).
fn follow(mesh: &AreaWalkmesh, start: Position, goal: Position, limit: u32) -> u32 {
    let path = mesh.find_path(at3(start), at3(goal)).expect("path");
    let mut corners: Vec<Position> = path.corners.iter().copied().map(p3).collect();
    let goal = *corners.last().expect("a corner");
    let mut pos = start;
    for tick in 1..=limit {
        let to = walk_path(pos, &mut corners, SPEED, mesh);
        assert!(
            mesh.locate_walkable(at3(to)).is_some(),
            "tick {tick}: {pos:?} -> {to:?} is off the walkmesh"
        );
        let (dx, dy) = (to.x_mm - pos.x_mm, to.y_mm - pos.y_mm);
        assert!(
            dx * dx + dy * dy <= (SPEED + 3) * (SPEED + 3),
            "tick {tick}: step ({dx}, {dy}) is too long"
        );
        pos = to;
        if corners.is_empty() {
            assert_eq!(pos, goal);
            return tick;
        }
    }
    panic!("not at the goal after {limit} ticks: {pos:?}, {corners:?}");
}

/// A walkable triangle on one side of the oblique edge `a -> b` and a wall
/// triangle on the other; a second walkable face continues from `a`. The path
/// from `b` to `far` has a funnel corner at `a`, and its first segment runs
/// exactly along the boundary edge.
fn edge_mesh(walkable_left: bool) -> (AreaWalkmesh, Position, Position) {
    let (a, b) = ((0, 0), (1_020, -968));
    let (left, right) = ((-1_500, -500), (1_500, 500));
    let (walk, wall) = if walkable_left {
        (left, right)
    } else {
        (right, left)
    };
    let far = (walk.0, walk.1 + 2_000);
    let mut m = Walkmesh::new(WalkmeshKind::Area);
    let ia = vertex(&mut m.vertices, a);
    let ib = vertex(&mut m.vertices, b);
    let iw = vertex(&mut m.vertices, walk);
    let ix = vertex(&mut m.vertices, wall);
    let ifar = vertex(&mut m.vertices, far);
    m.push_face([ia, ib, iw], WALK);
    m.push_face([ib, ia, ix], WALL);
    m.push_face([ia, iw, ifar], WALK);
    (
        build(&m),
        Position::new(i64::from(b.0), i64::from(b.1), 0),
        Position::new(i64::from(far.0), i64::from(far.1), 0),
    )
}

#[test]
fn a_path_along_an_oblique_boundary_edge_stays_on_the_mesh() {
    for walkable_left in [true, false] {
        let (mesh, start, goal) = edge_mesh(walkable_left);
        let ticks = follow(&mesh, start, goal, 400);
        assert!(ticks > 10, "{ticks}");
    }
}

/// The edge itself as the whole route, in both directions.
#[test]
fn walking_the_whole_edge_end_to_end_stays_on_the_mesh() {
    for walkable_left in [true, false] {
        let (mesh, ..) = edge_mesh(walkable_left);
        let (a, b) = (Position::new(0, 0, 0), Position::new(1_020, -968, 0));
        assert!(follow(&mesh, b, a, 100) > 10);
        assert!(follow(&mesh, a, b, 100) > 10);
    }
}

/// A `w` x `h` grid of 1 m squares, every vertex moved by `jitter`
/// millimetres (oblique edges), squares where `blocked` are walls.
fn grid(w: u32, h: u32, blocked: &[bool], jitter: &[(i32, i32)]) -> AreaWalkmesh {
    let mut m = Walkmesh::new(WalkmeshKind::Area);
    for y in 0..=h {
        for x in 0..=w {
            let (jx, jy) = jitter[(y * (w + 1) + x) as usize];
            m.vertices.push([
                x as f32 + jx as f32 / 1000.0,
                y as f32 + jy as f32 / 1000.0,
                0.0,
            ]);
        }
    }
    let at = |x: u32, y: u32| y * (w + 1) + x;
    for y in 0..h {
        for x in 0..w {
            let mat = if blocked[(y * w + x) as usize] {
                WALL
            } else {
                WALK
            };
            m.push_face([at(x, y), at(x + 1, y), at(x + 1, y + 1)], mat);
            m.push_face([at(x, y), at(x + 1, y + 1), at(x, y + 1)], mat);
        }
    }
    build(&m)
}

/// A step from a vertex shared by several faces. The lowest-index face at
/// the vertex has a boundary side facing the step; another face touching
/// the vertex takes it. (Seen on `end_m01aa`: with the truncated step
/// resolved by the steering rule alone, the follower stood still for the
/// rest of a run at such a vertex.)
#[test]
fn a_path_step_from_a_shared_vertex_goes_on() {
    let mut m = Walkmesh::new(WalkmeshKind::Area);
    let v = vertex(&mut m.vertices, (0, 0));
    let e = vertex(&mut m.vertices, (921, 0));
    let s = vertex(&mut m.vertices, (921, -14_225));
    let a = vertex(&mut m.vertices, (-3_400, 0));
    let b = vertex(&mut m.vertices, (1, 989));
    m.push_face([s, e, v], WALK); // 0: its side e-v is a boundary facing north
    m.push_face([v, a, s], WALK); // 1
    m.push_face([a, v, b], WALK); // 2: west of the oblique boundary v-b
    let mesh = build(&m);
    assert_eq!(mesh.locate_walkable([0, 0, 0]), Some(0));
    let mut corners = vec![Position::new(1, 989, 0)];
    let to = walk_path(Position::new(0, 0, 0), &mut corners, SPEED, &mesh);
    assert_eq!(to, Position::new(0, 74, 0));
    follow(&mesh, Position::new(0, 0, 0), Position::new(1, 989, 0), 30);
}

/// Found by the proptest: the first segment runs along a boundary edge of a
/// jittered mesh. Sliding along whichever edge blocked the truncated step
/// led the follower away from its line, into a pocket of the mesh, where it
/// crawled and then stood still. It now stays within a millimetre of the
/// line and arrives.
#[test]
fn a_path_along_a_boundary_edge_does_not_drift_into_a_pocket() {
    let blocked = [
        false, false, false, false, true, false, false, false, false, false, true, false, false,
        false, true, false, false, false,
    ];
    let mut jitter = vec![(0, 0); 28];
    jitter[18] = (-163, -41);
    jitter[19] = (225, -112);
    jitter[20] = (223, -153);
    let mesh = grid(6, 3, &blocked, &jitter);
    let ticks = follow(
        &mesh,
        Position::new(6_223, 1_847, 0),
        Position::new(1_000, 3_000, 0),
        200,
    );
    assert!(ticks > 40, "{ticks}");
}

/// Found by the proptest: the first segment passes within 0.01 mm of a
/// vertex and then runs along a boundary edge, and every lattice point on the
/// mesh near the line lies slightly beyond the step length (rounding away
/// from the start). Within-budget candidates were preferred and the follower
/// left the line; it now takes the point on the mesh even if it is a
/// millimetre longer (never more than two).
#[test]
fn a_step_may_round_outward_to_stay_on_the_mesh() {
    let mut blocked = vec![false; 18];
    blocked[10] = true;
    let jitter = [
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, -5),
        (-191, 147),
        (0, 0),
        (0, 0),
        (-232, -1),
        (-240, -46),
        (-50, -100),
        (0, 0),
        (0, 0),
        (0, -70),
        (0, 0),
        (82, -188),
        (12, -153),
        (33, 66),
        (-14, 88),
        (-226, 182),
        (-211, -100),
        (-19, -67),
        (-108, -239),
        (-4, 226),
    ];
    let mesh = grid(3, 6, &blocked, &jitter);
    let ticks = follow(
        &mesh,
        Position::new(-232, 2_999, 0),
        Position::new(3_082, 3_812, 0),
        200,
    );
    assert!(ticks > 40, "{ticks}");
}

type GridCase = (u32, u32, Vec<bool>, Vec<(i32, i32)>);

fn arb_grid() -> impl Strategy<Value = GridCase> {
    (2_u32..7, 2_u32..7).prop_flat_map(|(w, h)| {
        (
            Just(w),
            Just(h),
            proptest::collection::vec(proptest::bool::weighted(0.25), (w * h) as usize),
            proptest::collection::vec(
                (-250_i32..=250, -250_i32..=250),
                ((w + 1) * (h + 1)) as usize,
            ),
        )
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Following planned paths on random jittered meshes: every step ends
    /// on a walkable face, is no longer than the speed plus the slide's
    /// nudge, and the follower arrives at the goal.
    #[test]
    fn path_following_never_leaves_the_walkable_mesh(
        (w, h, blocked, jitter) in arb_grid(),
        sx in 0_i32..7_000, sy in 0_i32..7_000,
        gx in 0_i32..7_000, gy in 0_i32..7_000,
        s_on_vertex in any::<bool>(), g_on_vertex in any::<bool>(),
    ) {
        let mesh = grid(w, h, &blocked, &jitter);
        // Half the time an end is a grid vertex: paths then bend at, and run
        // along, boundary edges.
        let vertex_of = |x: i32, y: i32| {
            let (cx, cy) = ((x / 1_000).clamp(0, w as i32), (y / 1_000).clamp(0, h as i32));
            let (jx, jy) = jitter[(cy as u32 * (w + 1) + cx as u32) as usize];
            (cx * 1_000 + jx, cy * 1_000 + jy)
        };
        let (sx, sy) = if s_on_vertex { vertex_of(sx, sy) } else { (sx, sy) };
        let (gx, gy) = if g_on_vertex { vertex_of(gx, gy) } else { (gx, gy) };
        let Ok(path) = mesh.find_path([sx, sy, 0], [gx, gy, 0]) else {
            return Ok(());
        };
        let mut corners: Vec<Position> = path.corners.iter().copied().map(p3).collect();
        let goal = *corners.last().expect("a corner");
        // A start just off the mesh (ADR-0010 amendment 11) enters the mesh
        // at the first corner; follow from there.
        let mut pos = match mesh.snap([sx, sy, 0]) {
            Some(p) => p3(p),
            None => corners.remove(0),
        };
        if corners.is_empty() {
            return Ok(());
        }
        let limit = path.length_mm / 70 + 20 + 4 * path.corners.len() as u64;
        let mut ticks = 0;
        while !corners.is_empty() {
            ticks += 1;
            prop_assert!(ticks <= limit, "{ticks} ticks, at {pos:?}, goal {goal:?}, {corners:?}");
            let to = walk_path(pos, &mut corners, SPEED, &mesh);
            prop_assert!(mesh.locate_walkable(at3(to)).is_some(), "{pos:?} -> {to:?} off mesh");
            let (dx, dy) = (to.x_mm - pos.x_mm, to.y_mm - pos.y_mm);
            prop_assert!(dx * dx + dy * dy <= (SPEED + 3) * (SPEED + 3), "step {dx},{dy}");
            pos = to;
        }
        prop_assert_eq!(pos, goal);
    }
}
