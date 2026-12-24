// SPDX-License-Identifier: GPL-3.0-or-later

//! A path follower goes round a creature that stands on its line, on the
//! side that has room (ADR-0015 amendment 5, `specs/movement.md` section
//! 11.3). Synthetic meshes and bodies only; no game content.
//!
//! The harness is the movement phase's own loop for one mover: each tick
//! builds the gate with the handedness the follower has committed to, walks
//! the path with [`walk_path_gated`] and keeps the handedness it took. The
//! lane is a strip of walkable ground with walls (no ground) on both long
//! sides; the other creatures are standing discs.

use cotoroid_core::AreaWalkmesh;
use cotoroid_core::blocking::{BlockerKind, Blockers, BlockingIndex, Body, Footprint};
use cotoroid_core::locomotion::walk_path_gated;
use cotoroid_core::walkmesh::RoomWalkmesh;
use cotoroid_formats::surfacemat::SurfaceTable;
use cotoroid_formats::walkmesh::{Walkmesh, WalkmeshKind};
use cotoroid_protocol::{EntityId, Position};

const SPEED: i64 = 75;
/// Both bodies of the tests have this radius, so two keep 800 mm apart.
const RADIUS: i64 = 400;

/// A strip of ground `length` by `width` millimetres from the origin, in
/// square cells of 200 mm.
fn lane(length: i32, width: i32) -> AreaWalkmesh {
    let mut m = Walkmesh::new(WalkmeshKind::Area);
    let (nx, ny) = (length / 200, width / 200);
    for y in 0..=ny {
        for x in 0..=nx {
            m.vertices
                .push([(x * 200) as f32 / 1000.0, (y * 200) as f32 / 1000.0, 0.0]);
        }
    }
    let at = |x: i32, y: i32| u32::try_from(y * (nx + 1) + x).expect("small");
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

fn id(n: u32) -> EntityId {
    EntityId::new(n, 0)
}

fn body(n: u32, x: i64, y: i64) -> Body {
    Body {
        id: id(n),
        at: [x, y],
        radius: RADIUS,
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Walk {
    trace: Vec<Position>,
    reached: bool,
    /// The closest the follower came to any other body, squared (mm^2).
    closest_sq: i128,
}

/// Walks from `start` to `goal` for at most `limit` ticks among `others`
/// (the mover is body 1) and the footprints `walls`, with `handed` the
/// handedness the follower already holds.
fn walk(
    mesh: &AreaWalkmesh,
    others: &[Body],
    index: &BlockingIndex,
    start: Position,
    goal: Position,
    handed: i8,
    limit: u32,
) -> Walk {
    let mut bodies = vec![Body {
        id: id(1),
        at: [start.x_mm, start.y_mm],
        radius: RADIUS,
    }];
    bodies.extend_from_slice(others);
    let active = vec![true; index.len()];
    let path = mesh
        .find_path(
            [start.x_mm as i32, start.y_mm as i32, 0],
            [goal.x_mm as i32, goal.y_mm as i32, 0],
        )
        .expect("a path");
    let mut corners: Vec<Position> = path
        .corners
        .iter()
        .map(|c| Position::new(i64::from(c[0]), i64::from(c[1]), i64::from(c[2])))
        .collect();
    let goal = *corners.last().expect("a corner");
    let mut at = start;
    let mut handed = handed;
    let mut trace = vec![at];
    let mut closest_sq = i128::MAX;
    for _ in 0..limit {
        let gate = Blockers::new(index, &active, &bodies, id(1)).with_handed(handed);
        let w = walk_path_gated(at, &mut corners, SPEED, mesh, Some(&gate));
        if w.handed != 0 {
            handed = w.handed;
        }
        at = w.pos;
        bodies[0].at = [at.x_mm, at.y_mm];
        trace.push(at);
        for o in others {
            let (dx, dy) = (i128::from(at.x_mm - o.at[0]), i128::from(at.y_mm - o.at[1]));
            closest_sq = closest_sq.min(dx * dx + dy * dy);
        }
        if at == goal {
            return Walk {
                trace,
                reached: true,
                closest_sq,
            };
        }
    }
    Walk {
        trace,
        reached: false,
        closest_sq,
    }
}

fn p(x: i64, y: i64) -> Position {
    Position::new(x, y, 0)
}

fn no_footprints() -> BlockingIndex {
    BlockingIndex::new()
}

#[test]
fn a_follower_goes_round_a_creature_on_the_side_that_has_room() {
    // A lane 2.4 m wide, a creature on the line 0.5 m from the north wall:
    // the north side has 0.5 m, less than the 1.0 m (800 mm and 200 mm) the
    // follower needs, the south side 1.9 m. Before amendment 5 the follower
    // turned north (a head-on step leans to +1), slid into the wall and gave
    // up.
    let mesh = lane(8_000, 2_400);
    let others = [body(2, 4_000, 1_900)];
    let w = walk(
        &mesh,
        &others,
        &no_footprints(),
        p(7_200, 1_900),
        p(800, 1_900),
        0,
        600,
    );
    assert!(w.reached, "stopped at {:?}", w.trace.last());
    assert!(
        w.closest_sq >= 800 * 800,
        "closest {}",
        w.closest_sq.isqrt()
    );
    let south_of_it = w.trace.iter().any(|q| q.y_mm < 1_900 - 700);
    assert!(south_of_it, "the follower went round the south side");
}

#[test]
fn the_side_that_has_room_is_the_south_too_when_the_creature_is_on_the_other_wall() {
    // The mirror: the creature 0.5 m from the south wall.
    let mesh = lane(8_000, 2_400);
    let others = [body(2, 4_000, 500)];
    let w = walk(
        &mesh,
        &others,
        &no_footprints(),
        p(7_200, 500),
        p(800, 500),
        0,
        600,
    );
    assert!(w.reached, "stopped at {:?}", w.trace.last());
    assert!(w.closest_sq >= 800 * 800);
    assert!(w.trace.iter().any(|q| q.y_mm > 500 + 700));
}

#[test]
fn a_walk_the_other_way_along_the_lane_goes_round_on_the_free_side() {
    // East to west and west to east pass the same creature on its free
    // side: a head-on step to the east leans to +1 as well, which turns
    // south here, into the wall beside a creature that stands on the south.
    let mesh = lane(8_000, 2_400);
    for (y, free_side_is_south) in [(500, false), (1_900, true)] {
        let others = [body(2, 4_000, y)];
        let w = walk(
            &mesh,
            &others,
            &no_footprints(),
            p(800, y),
            p(7_200, y),
            0,
            600,
        );
        assert!(w.reached, "y {y}: stopped at {:?}", w.trace.last());
        assert!(w.closest_sq >= 800 * 800);
        let round = if free_side_is_south {
            w.trace.iter().any(|q| q.y_mm < y - 700)
        } else {
            w.trace.iter().any(|q| q.y_mm > y + 700)
        };
        assert!(round, "y {y}: went round the free side");
    }
}

#[test]
fn a_follower_that_has_committed_to_a_blocked_side_tries_the_other() {
    // An open floor with a row of three creatures 1.55 m apart on y = 5 m
    // and the follower between the first two, 0.23 m south of their line,
    // its handedness already +1 (a left turn, toward the second creature
    // that stands behind it): the way along the committed side is shut by
    // the creature it just passed, the other side is free. Before the
    // amendment the follower held still until it gave up.
    let mesh = lane(10_000, 10_000);
    let others = [
        body(2, 3_000, 5_000),
        body(3, 4_550, 5_000),
        body(4, 6_100, 5_000),
    ];
    let start = p(3_776, 4_774);
    let w = walk(
        &mesh,
        &others,
        &no_footprints(),
        start,
        p(1_000, 5_000),
        1,
        600,
    );
    assert!(w.reached, "stopped at {:?}", w.trace.last());
    assert!(w.closest_sq >= 800 * 800);
    // It moved on the first tick.
    assert_ne!(w.trace[1], start);
}

#[test]
fn a_follower_with_no_room_on_either_side_waits() {
    // A lane 1.2 m wide: 0.6 m beside a creature in the middle, never
    // enough. Nobody is pushed, nobody overlaps, and the walk is not
    // completed.
    let mesh = lane(8_000, 1_200);
    let others = [body(2, 4_000, 600)];
    let w = walk(
        &mesh,
        &others,
        &no_footprints(),
        p(7_200, 600),
        p(800, 600),
        0,
        900,
    );
    assert!(!w.reached);
    assert!(w.closest_sq >= 800 * 800);
}

#[test]
fn a_follower_goes_round_a_placeable_on_the_side_that_has_room() {
    // A wall footprint 0.4 m from the north wall of the lane: the nearer
    // end of the wall is on the north side, where the lane is shut. The
    // first slide is blocked by the lane edge, the follower takes the other
    // end.
    let mesh = lane(8_000, 2_400);
    let mut index = BlockingIndex::new();
    // A one-metre box at x 3.5..4.5 m, y 1.2..2.4 m: it fills the north
    // half of the lane.
    let tris = [
        [[3_500, 1_200, 0], [4_500, 1_200, 0], [4_500, 2_400, 0]],
        [[3_500, 1_200, 0], [4_500, 2_400, 0], [3_500, 2_400, 0]],
    ];
    index.add(Footprint::new(id(9), BlockerKind::Placeable, &tris).expect("footprint"));
    let w = walk(&mesh, &[], &index, p(7_200, 1_900), p(800, 1_900), 0, 900);
    assert!(w.reached, "stopped at {:?}", w.trace.last());
    assert!(w.trace.iter().any(|q| q.y_mm < 1_200));
}

#[test]
fn the_same_walk_gives_the_same_positions() {
    let mesh = lane(8_000, 2_400);
    let others = [body(2, 4_000, 1_900)];
    let run = || {
        walk(
            &mesh,
            &others,
            &no_footprints(),
            p(7_200, 1_900),
            p(800, 1_900),
            0,
            600,
        )
    };
    assert_eq!(run(), run());
}

#[test]
fn a_door_across_the_whole_lane_holds_the_follower_where_it_slides_to() {
    // A footprint that fills the lane from wall to wall has no end to go
    // round, on either side: the follower slides one way to the lane edge and
    // stays; it does not go back and forth along the door.
    let mesh = lane(8_000, 2_400);
    let mut index = BlockingIndex::new();
    let tris = [
        [[3_800, 0, 0], [4_200, 0, 0], [4_200, 2_400, 0]],
        [[3_800, 0, 0], [4_200, 2_400, 0], [3_800, 2_400, 0]],
    ];
    index.add(Footprint::new(id(9), BlockerKind::Door, &tris).expect("footprint"));
    let w = walk(&mesh, &[], &index, p(7_200, 1_900), p(800, 1_900), 0, 900);
    assert!(!w.reached);
    assert!(w.trace.iter().all(|q| q.x_mm > 4_200));
    let (lo, hi) = w.trace.iter().fold((i64::MAX, i64::MIN), |(lo, hi), q| {
        (lo.min(q.y_mm), hi.max(q.y_mm))
    });
    assert!(
        lo >= 1_900 || hi <= 1_900,
        "went along the door both ways: y {lo}..{hi}"
    );
}
