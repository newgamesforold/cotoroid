// SPDX-License-Identifier: GPL-3.0-or-later

//! Properties of line of sight and perception (ADR-0024): on random walkmesh
//! layouts line of sight is deterministic and symmetric, the grid gives the
//! same answer as testing every face, nothing panics even at the extreme
//! coordinates; on random creature layouts perception is deterministic and
//! its events are consistent. No game content.

use crate::perception_common;

use std::collections::{BTreeMap, BTreeSet};

use cotoroid_core::perception::{
    PERCEPTION_PERIOD_TICKS, SightIndex, SightReport, SightTable, face_blocks,
    segment_hits_triangle,
};
use cotoroid_protocol::{EntityId, FaceClass, FaceView, Position, WalkmeshView};
use proptest::prelude::*;

use perception_common::*;

type P3 = [i32; 3];

fn coord(limit: i32) -> impl Strategy<Value = i32> {
    prop_oneof![
        20 => -limit..=limit,
        1 => Just(1_000_000_000),
        1 => Just(-1_000_000_000),
        1 => Just(0),
    ]
}

fn point(limit: i32) -> impl Strategy<Value = P3> {
    (coord(limit), coord(limit), coord(limit)).prop_map(|(x, y, z)| [x, y, z])
}

fn triangle(limit: i32) -> impl Strategy<Value = [P3; 3]> {
    (point(limit), point(limit), point(limit)).prop_map(|(a, b, c)| [a, b, c])
}

fn view_of(tris: &[[P3; 3]], materials: &[u32]) -> WalkmeshView {
    let mut view = WalkmeshView::default();
    for (i, t) in tris.iter().enumerate() {
        let base = u32::try_from(view.vertices.len()).unwrap_or(0);
        for p in t {
            view.vertices.push(Position::new(
                i64::from(p[0]),
                i64::from(p[1]),
                i64::from(p[2]),
            ));
        }
        view.faces.push(FaceView {
            vertices: [base, base + 1, base + 2],
            class: FaceClass::NonWalkable,
            material: materials[i % materials.len()],
            room: 0,
        });
    }
    view
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 256, ..ProptestConfig::default() })]

    /// The segment-triangle test never panics and is symmetric.
    #[test]
    fn segment_triangle_is_symmetric(a in point(30_000), b in point(30_000), t in triangle(30_000)) {
        prop_assert_eq!(segment_hits_triangle(a, b, t), segment_hits_triangle(b, a, t));
        // The triangle's corner order does not matter either.
        prop_assert_eq!(
            segment_hits_triangle(a, b, t),
            segment_hits_triangle(a, b, [t[1], t[2], t[0]])
        );
        prop_assert_eq!(
            segment_hits_triangle(a, b, t),
            segment_hits_triangle(a, b, [t[0], t[2], t[1]])
        );
    }

    /// A face never blocks a segment that starts or ends on it, only clears
    /// lines the plain test blocks, and is symmetric.
    #[test]
    fn a_face_never_blocks_from_its_own_corner_and_only_clears(
        a in point(30_000), b in point(30_000), t in triangle(30_000),
    ) {
        prop_assert!(!face_blocks(t[0], b, t));
        prop_assert!(!face_blocks(a, t[1], t));
        prop_assert!(!face_blocks(a, b, t) || segment_hits_triangle(a, b, t));
        prop_assert_eq!(face_blocks(a, b, t), face_blocks(b, a, t));
    }

    /// A segment through a triangle's centroid, from above to below, hits.
    #[test]
    fn a_segment_through_a_triangle_interior_hits(
        a in (-5_000_i32..5_000, -5_000_i32..5_000),
        b in (-5_000_i32..5_000, -5_000_i32..5_000),
        c in (-5_000_i32..5_000, -5_000_i32..5_000),
    ) {
        let area2 = i64::from(b.0 - a.0) * i64::from(c.1 - a.1) - i64::from(b.1 - a.1) * i64::from(c.0 - a.0);
        prop_assume!(area2 != 0);
        // Corners scaled by 3, so the centroid is exact and strictly inside
        // any non-degenerate triangle (a rounded centroid can fall outside a
        // sliver).
        let t = [[3 * a.0, 3 * a.1, 0], [3 * b.0, 3 * b.1, 0], [3 * c.0, 3 * c.1, 0]];
        let g = [a.0 + b.0 + c.0, a.1 + b.1 + c.1];
        prop_assert!(segment_hits_triangle([g[0], g[1], 700], [g[0], g[1], -700], t));
        prop_assert!(!segment_hits_triangle([g[0], g[1], 700], [g[0], g[1], 100], t));
    }

    /// Random meshes and doors: sight is symmetric, the grid agrees with the
    /// exhaustive test, nothing panics.
    #[test]
    fn the_index_is_symmetric_and_agrees_with_the_exhaustive_test(
        tris in prop::collection::vec(triangle(12_000), 0..40),
        materials in prop::collection::vec(0_u32..4, 1..5),
        doors in prop::collection::vec(prop::collection::vec(triangle(12_000), 1..4), 0..3),
        open in prop::collection::vec(any::<bool>(), 3),
        segments in prop::collection::vec((point(12_000), point(12_000)), 1..24),
    ) {
        let table = SightTable::from_flags(vec![Some(true), Some(false), None, Some(true)]);
        let mut report = SightReport::default();
        let mut index = SightIndex::build(&view_of(&tris, &materials), &table, &mut report);
        for (i, d) in doors.iter().enumerate() {
            index.add_door(EntityId::new(100 + u32::try_from(i).unwrap_or(0), 0), d.clone());
        }
        let is_open = |e: EntityId| open.get(usize::try_from(e.index.saturating_sub(100)).unwrap_or(0)).copied().unwrap_or(false);
        for (a, b) in &segments {
            let fwd = index.blocked(*a, *b, &is_open, &[]);
            let rev = index.blocked(*b, *a, &is_open, &[]);
            prop_assert_eq!(fwd, rev);
            prop_assert_eq!(fwd, index.blocked_exhaustive(*a, *b, &is_open, &[]));
            // Ignoring every door can only clear a line.
            let ids: Vec<EntityId> = (0..3).map(|i| EntityId::new(100 + i, 0)).collect();
            let ignoring = index.blocked(*a, *b, &is_open, &ids);
            prop_assert!(!ignoring || fwd);
            // A zero-length segment never panics.
            let _ = index.blocked(*a, *a, &is_open, &[]);
        }
    }
}

// ---- worlds -----------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct Layout {
    /// `(x, y, faction, range row)` of up to four creatures.
    creatures: Vec<(i32, i32, u16, u8)>,
    door_open: bool,
}

fn layout() -> impl Strategy<Value = Layout> {
    (
        prop::collection::vec((-2_i32..26, -2_i32..12, 0_u16..5, 0_u8..5), 0..5),
        any::<bool>(),
    )
        .prop_map(|(creatures, door_open)| Layout {
            creatures,
            door_open,
        })
}

fn world_for(l: &Layout) -> cotoroid_core::World {
    let mut m = module();
    for (i, (x, y, faction, row)) in l.creatures.iter().enumerate() {
        add_creature(
            &mut m,
            &format!("syn_p{i}"),
            &format!("SYN_P{i}"),
            (*x as f32 * 0.5, *y as f32 * 0.5, 0.0),
            *faction,
            Some(*row),
        );
    }
    m.set(
        "syn_d.utd",
        "OpenState",
        cotoroid_formats::gff::Value::Byte(u8::from(l.door_open)),
    );
    load(&m).world
}

type Run = (
    Vec<cotoroid_protocol::CoreEvent>,
    Vec<(u64, EntityId, EntityId, &'static str)>,
);

fn run_layout(l: &Layout, ticks: u64) -> (Run, cotoroid_core::World) {
    let mut world = world_for(l);
    let events = run(&mut world, ticks);
    let t = trace(&world);
    ((events, t), world)
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 24, ..ProptestConfig::default() })]

    /// Random creature layouts: perception is deterministic, events fall on
    /// pass ticks in observer-then-other order, no creature perceives
    /// itself, the sets are the replay of the events, and sight between any
    /// two entities is symmetric.
    #[test]
    fn random_layouts_are_deterministic_consistent_and_symmetric(l in layout()) {
        let ticks = 4 * PERCEPTION_PERIOD_TICKS;
        let (first, world) = run_layout(&l, ticks);
        let (second, _) = run_layout(&l, ticks);
        prop_assert_eq!(&first, &second);
        let trace = &first.1;
        let mut by_tick: BTreeMap<u64, Vec<(EntityId, EntityId)>> = BTreeMap::new();
        for (tick, observer, other, _) in trace {
            prop_assert_eq!(tick % PERCEPTION_PERIOD_TICKS, 0);
            prop_assert_ne!(observer, other);
            by_tick.entry(*tick).or_default().push((*observer, *other));
        }
        for pairs in by_tick.values() {
            let mut sorted = pairs.clone();
            sorted.sort();
            prop_assert_eq!(pairs, &sorted, "observer, then other");
        }
        // Replaying the events gives the final sets.
        let mut seen: BTreeMap<EntityId, BTreeSet<EntityId>> = BTreeMap::new();
        let mut heard: BTreeMap<EntityId, BTreeSet<EntityId>> = BTreeMap::new();
        for (_, observer, other, kind) in trace {
            match *kind {
                "seen" => { prop_assert!(seen.entry(*observer).or_default().insert(*other)); }
                "vanished" => { prop_assert!(seen.entry(*observer).or_default().remove(other)); }
                "heard" => { prop_assert!(heard.entry(*observer).or_default().insert(*other)); }
                _ => { prop_assert!(heard.entry(*observer).or_default().remove(other)); }
            }
        }
        let none = BTreeSet::new();
        for (id, p) in world.perceivers() {
            prop_assert_eq!(&p.seen, seen.get(&id).unwrap_or(&none));
            prop_assert_eq!(&p.heard, heard.get(&id).unwrap_or(&none));
        }
        // Symmetric sight between every pair of creatures.
        let ids: Vec<EntityId> = world.perceivers().into_iter().map(|(id, _)| id).collect();
        for a in &ids {
            for b in &ids {
                prop_assert_eq!(world.line_of_sight(*a, *b), world.line_of_sight(*b, *a));
            }
        }
        // The nearest-creature search and the affordances never panic.
        let _ = world.affordances(PLAYER);
    }
}
