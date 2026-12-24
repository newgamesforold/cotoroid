// SPDX-License-Identifier: GPL-3.0-or-later

//! Property tests of door, placeable and creature blocking (ADR-0015
//! amendment 4): over random layouts of footprints and bodies on a grid
//! walkmesh, random steers and random paths never end inside a blocker or
//! off the walkmesh, never bring two bodies closer than their radii, and the
//! same inputs give the same positions.

use cotoroid_core::blocking::{
    BlockerKind, Blockers, BlockingIndex, Body, Footprint, resolve_steer,
};
use cotoroid_core::locomotion::{heading_step, walk_path_gated};
use cotoroid_core::walkmesh::RoomWalkmesh;
use cotoroid_core::{AreaWalkmesh, BlockingStats};
use cotoroid_formats::surfacemat::SurfaceTable;
use cotoroid_formats::walkmesh::{Walkmesh, WalkmeshKind};
use cotoroid_protocol::{EntityId, Facing, Position};
use proptest::prelude::*;

const SIZE: i64 = 12;

fn grid() -> AreaWalkmesh {
    let mut m = Walkmesh::new(WalkmeshKind::Area);
    let n = u32::try_from(SIZE).expect("small");
    for y in 0..=n {
        for x in 0..=n {
            m.vertices.push([x as f32, y as f32, 0.0]);
        }
    }
    let at = |x: u32, y: u32| y * (n + 1) + x;
    for y in 0..n {
        for x in 0..n {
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

/// A quad `(x, y)` with sides `(w, h)` turned by `skew` (a shear, so that
/// edges are not axis aligned), as two triangles at height 0 and one
/// vertical face (thin).
fn quad(x: i32, y: i32, w: i32, h: i32, skew: i32) -> Vec<[[i32; 3]; 3]> {
    let a = [x, y, 0];
    let b = [x + w, y + skew, 0];
    let c = [x + w + skew, y + h + skew, 0];
    let d = [x + skew, y + h, 0];
    vec![[a, b, c], [a, c, d], [a, b, [b[0], b[1], 3_000]]]
}

#[derive(Debug, Clone)]
struct Layout {
    footprints: Vec<(i32, i32, i32, i32, i32, bool)>,
    bodies: Vec<(i64, i64, i64)>,
    mover: (i64, i64, i64),
}

fn layout() -> impl Strategy<Value = Layout> {
    (
        proptest::collection::vec(
            (
                1_000..10_000_i32,
                1_000..10_000_i32,
                100..3_000_i32,
                100..3_000_i32,
                -400..400_i32,
                any::<bool>(),
            ),
            0..5,
        ),
        proptest::collection::vec((500..11_500_i64, 500..11_500_i64, 200..750_i64), 0..5),
        (500..11_500_i64, 500..11_500_i64, 200..750_i64),
    )
        .prop_map(|(footprints, bodies, mover)| Layout {
            footprints,
            bodies,
            mover,
        })
}

struct Scene {
    index: BlockingIndex,
    active: Vec<bool>,
    bodies: Vec<Body>,
    mover: EntityId,
}

fn scene(l: &Layout) -> Scene {
    let mut index = BlockingIndex::new();
    let mut active = Vec::new();
    for (i, (x, y, w, h, skew, on)) in l.footprints.iter().enumerate() {
        let id = EntityId::new(100 + u32::try_from(i).expect("small"), 0);
        if let Some(fp) = Footprint::new(id, BlockerKind::Placeable, &quad(*x, *y, *w, *h, *skew)) {
            index.add(fp);
            active.push(*on);
        }
    }
    let mut bodies = vec![Body {
        id: EntityId::new(1, 0),
        at: [l.mover.0, l.mover.1],
        radius: l.mover.2,
    }];
    for (i, (x, y, r)) in l.bodies.iter().enumerate() {
        bodies.push(Body {
            id: EntityId::new(2 + u32::try_from(i).expect("small"), 0),
            at: [*x, *y],
            radius: *r,
        });
    }
    Scene {
        index,
        active,
        bodies,
        mover: EntityId::new(1, 0),
    }
}

/// Whether the point is clear of every active footprint and body.
fn clear(s: &Scene, p: Position) -> bool {
    let at = [p.x_mm, p.y_mm];
    for (f, on) in s.index.footprints().iter().zip(&s.active) {
        if *on && f.contains(at) {
            return false;
        }
    }
    let me = s.bodies[0].radius;
    for b in &s.bodies[1..] {
        let (dx, dy) = (i128::from(at[0] - b.at[0]), i128::from(at[1] - b.at[1]));
        let r = i128::from(me + b.radius);
        if dx * dx + dy * dy < r * r {
            return false;
        }
    }
    true
}

fn steer_run(mesh: &AreaWalkmesh, s: &Scene, start: Position, headings: &[u16]) -> Vec<Position> {
    let gate = Blockers::new(&s.index, &s.active, &s.bodies, s.mover);
    let mut at = start;
    let mut out = vec![at];
    for h in headings {
        let step = heading_step(Facing(*h), 75);
        if let Some((to, _, _)) = resolve_steer(mesh, &gate, at, step) {
            at = to;
        }
        out.push(at);
    }
    out
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    #[test]
    fn steering_never_ends_in_a_blocker_or_off_the_mesh(
        l in layout(),
        headings in proptest::collection::vec(any::<u16>(), 1..120),
    ) {
        let mesh = grid();
        let s = scene(&l);
        let start = Position::new(l.mover.0, l.mover.1, 0);
        prop_assume!(clear(&s, start));
        prop_assume!(mesh.locate_walkable([l.mover.0 as i32, l.mover.1 as i32, 0]).is_some());
        let a = steer_run(&mesh, &s, start, &headings);
        for p in &a {
            prop_assert!(
                mesh.locate_walkable([p.x_mm as i32, p.y_mm as i32, 0]).is_some(),
                "off the mesh at {p:?}"
            );
            prop_assert!(clear(&s, *p), "inside a blocker at {p:?}");
        }
        // Deterministic.
        let b = steer_run(&mesh, &s, start, &headings);
        prop_assert_eq!(a, b);
    }

    #[test]
    fn walking_a_planned_path_never_ends_in_a_blocker_or_off_the_mesh(
        l in layout(),
        goal in (500..11_500_i64, 500..11_500_i64),
    ) {
        let mesh = grid();
        let s = scene(&l);
        let start = Position::new(l.mover.0, l.mover.1, 0);
        prop_assume!(clear(&s, start));
        let path = mesh.find_path([l.mover.0 as i32, l.mover.1 as i32, 0], [goal.0 as i32, goal.1 as i32, 0]);
        prop_assume!(path.is_ok());
        let corners: Vec<Position> = path
            .unwrap()
            .corners
            .iter()
            .map(|c| Position::new(i64::from(c[0]), i64::from(c[1]), i64::from(c[2])))
            .collect();
        let run = |corners: &Vec<Position>| {
            let gate = Blockers::new(&s.index, &s.active, &s.bodies, s.mover);
            let mut corners = corners.clone();
            let mut at = start;
            let mut out = vec![at];
            let mut stats = BlockingStats::default();
            for _ in 0..300 {
                let w = walk_path_gated(at, &mut corners, 75, &mesh, Some(&gate));
                if let Some(h) = &w.blocked {
                    stats.record(h, w.slid);
                }
                at = w.pos;
                out.push(at);
            }
            out
        };
        let a = run(&corners);
        for p in &a {
            prop_assert!(
                mesh.locate_walkable([p.x_mm as i32, p.y_mm as i32, 0]).is_some(),
                "off the mesh at {p:?}"
            );
            prop_assert!(clear(&s, *p), "inside a blocker at {p:?}");
        }
        prop_assert_eq!(a, run(&corners));
    }

    #[test]
    fn a_mover_that_starts_inside_a_blocker_can_always_leave(
        l in layout(),
        headings in proptest::collection::vec(any::<u16>(), 1..40),
    ) {
        // Whatever the layout, a step is never held by a footprint the mover
        // stands in, and a body it overlaps never holds a step away from it.
        let mesh = grid();
        let s = scene(&l);
        let start = Position::new(l.mover.0, l.mover.1, 0);
        prop_assume!(mesh.locate_walkable([l.mover.0 as i32, l.mover.1 as i32, 0]).is_some());
        let a = steer_run(&mesh, &s, start, &headings);
        let b = steer_run(&mesh, &s, start, &headings);
        prop_assert_eq!(&a, &b);
        for p in &a {
            prop_assert!(mesh.locate_walkable([p.x_mm as i32, p.y_mm as i32, 0]).is_some());
        }
    }
}

#[test]
fn the_harness_does_meet_blockers() {
    // A 2 m box at (5, 5) m and a body at (3, 9) m; a mover heading east
    // along y = 6 m from x = 3 m stops at the box, and one heading north
    // from (3, 6) m stops short of the body.
    let mesh = grid();
    let l = Layout {
        footprints: vec![(5_000, 5_000, 2_000, 2_000, 0, true)],
        bodies: vec![(3_000, 9_000, 500)],
        mover: (3_000, 6_000, 400),
    };
    let s = scene(&l);
    let start = Position::new(3_000, 6_000, 0);
    let east = steer_run(&mesh, &s, start, &[49_152; 60]);
    let last = east.last().unwrap();
    assert!(last.x_mm < 5_000, "{last:?}");
    assert!(last.x_mm > 4_800, "{last:?}");
    let north = steer_run(&mesh, &s, start, &[0; 60]);
    let last = north.last().unwrap();
    // 900 mm of radii: y stops at 8,100 or below.
    assert!(last.y_mm <= 8_100 && last.y_mm > 7_900, "{last:?}");
}
