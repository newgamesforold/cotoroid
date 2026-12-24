// SPDX-License-Identifier: GPL-3.0-or-later

//! Property tests of the shape queries (ADR-0012 amendment 5): the pure
//! containment function over random shapes and points, and the script
//! routines against a brute-force expectation on random creature layouts.
//! Nothing here comes from game content.

use crate::perception_common;
use crate::scripts_common;

use cotoroid_core::script::{Shape, in_shape};
use cotoroid_protocol::{EntityId, EntityKind, Position};
use perception_common::{add_creature, load, module, run};
use proptest::prelude::*;
use scripts_common::{E, St, call, d};

fn pos(x: i64, y: i64, z: i64) -> Position {
    Position::new(x, y, z)
}

fn coord() -> impl Strategy<Value = i64> {
    -2_000_000_000_i64..2_000_000_000
}

fn small() -> impl Strategy<Value = i64> {
    -20_000_i64..20_000
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// No shape query panics for any coordinates, and an oversized or
    /// negative size is just a result.
    #[test]
    fn containment_never_panics(
        size in -3_000_000_000_i64..3_000_000_000,
        tx in coord(), ty in coord(), tz in coord(),
        ox in coord(), oy in coord(), oz in coord(),
        px in coord(), py in coord(), pz in coord(),
    ) {
        for shape in [Shape::Sphere, Shape::Cube, Shape::Cylinder, Shape::Cone] {
            let _ = in_shape(shape, size, pos(tx, ty, tz), pos(ox, oy, oz), pos(px, py, pz));
        }
    }

    /// A bigger size never loses a point.
    #[test]
    fn growing_a_shape_keeps_its_points(
        r in 0_i64..30_000, extra in 0_i64..30_000,
        tx in small(), ty in small(), tz in small(),
        ox in small(), oy in small(),
        px in small(), py in small(), pz in small(),
    ) {
        let (t, o, p) = (pos(tx, ty, tz), pos(ox, oy, tz), pos(px, py, pz));
        for shape in [Shape::Sphere, Shape::Cube, Shape::Cylinder, Shape::Cone] {
            if in_shape(shape, r, t, o, p) {
                prop_assert!(in_shape(shape, r + extra, t, o, p), "{shape:?}");
            }
        }
    }

    /// The sphere of radius r is inside the cube of half side r, which is
    /// inside the sphere of radius r times the square root of 3.
    #[test]
    fn sphere_in_cube_in_bigger_sphere(
        r in 0_i64..30_000,
        tx in small(), ty in small(), tz in small(),
        px in small(), py in small(), pz in small(),
    ) {
        let (t, p) = (pos(tx, ty, tz), pos(px, py, pz));
        if in_shape(Shape::Sphere, r, t, t, p) {
            prop_assert!(in_shape(Shape::Cube, r, t, t, p));
        }
        if in_shape(Shape::Cube, r, t, t, p) {
            // 1.7321 > sqrt(3), plus a millimetre of rounding.
            let big = r * 17_321 / 10_000 + 1;
            prop_assert!(in_shape(Shape::Sphere, big, t, t, p));
        }
    }

    /// A cone is inside the cylinder of the same size on the same axis.
    #[test]
    fn a_cone_is_inside_its_cylinder(
        r in 0_i64..30_000,
        tx in small(), ty in small(),
        ox in small(), oy in small(),
        px in small(), py in small(), pz in small(),
    ) {
        let (t, o, p) = (pos(tx, ty, 0), pos(ox, oy, 0), pos(px, py, pz));
        if in_shape(Shape::Cone, r, t, o, p) {
            prop_assert!(in_shape(Shape::Cylinder, r, t, o, p));
        }
    }
}

fn mark(object: E, k: i32) -> St {
    d("SetLocalNumber", vec![object, E::I(0), E::I(k)])
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    /// The routines answer exactly the creatures `in_shape` selects, nearest
    /// first, then by handle; the same layout gives the same answer twice.
    #[test]
    fn the_routines_agree_with_a_brute_force_expectation(
        spots in proptest::collection::vec((0_i32..20, 0_i32..14), 1..=5),
        cx in 0_i32..20, cy in 0_i32..14,
        radius in 1_i32..40,
        shape in prop_oneof![Just(4_i32), Just(2_i32)],
    ) {
        // Quarter metres: exact in f32 and in millimetres.
        let q = |v: i32| f64::from(v) / 4.0;
        let build = || {
            let mut m = module();
            for (i, (x, y)) in spots.iter().enumerate() {
                add_creature(
                    &mut m,
                    &format!("t_{i}"),
                    &format!("T_{i}"),
                    (q(*x) as f32, q(*y) as f32, 0.0),
                    1,
                    Some(0),
                );
            }
            let centre = || call("Location", vec![E::V(q(cx) as f32, q(cy) as f32, 0.0), E::F(0.0)]);
            let size = q(radius) as f32;
            let mut body = vec![mark(
                call("GetFirstObjectInShape", vec![E::I(shape), E::F(size), centre()]),
                1,
            )];
            for k in 2..=9 {
                body.push(mark(
                    call("GetNextObjectInShape", vec![E::I(shape), E::F(size), centre()]),
                    k,
                ));
            }
            m.script("t_shape", body);
            m.on_module_load("t_shape");
            let mut loaded = load(&m);
            run(&mut loaded.world, 2);
            loaded
        };
        let a = build();
        let w = &a.world;
        let marks = |w: &cotoroid_core::World| -> Vec<(EntityId, i8)> {
            let mut v: Vec<_> = w
                .scripts()
                .unwrap()
                .objects
                .iter()
                .filter_map(|(id, o)| o.locals.numbers.get(&0).map(|k| (*id, *k)))
                .collect();
            v.sort_by_key(|(_, k)| *k);
            v
        };
        // Brute force over the creatures and the player.
        let t = pos(
            (f64::from(cx) * 250.0) as i64,
            (f64::from(cy) * 250.0) as i64,
            0,
        );
        let size = (f64::from(radius) * 250.0) as i64;
        let which = if shape == 4 { Shape::Sphere } else { Shape::Cube };
        let mut expected: Vec<(i128, EntityId)> = w
            .snapshot()
            .entities
            .iter()
            .filter(|e| matches!(e.kind, EntityKind::Creature | EntityKind::Player))
            .filter(|e| in_shape(which, size, t, t, e.position))
            .map(|e| {
                let dx = i128::from(e.position.x_mm - t.x_mm);
                let dy = i128::from(e.position.y_mm - t.y_mm);
                let dz = i128::from(e.position.z_mm - t.z_mm);
                (dx * dx + dy * dy + dz * dz, e.id)
            })
            .collect();
        expected.sort_unstable();
        let got = marks(w);
        prop_assert_eq!(
            got.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
            expected.iter().map(|(_, id)| *id).collect::<Vec<_>>()
        );
        prop_assert!(got.iter().enumerate().all(|(i, (_, k))| usize::try_from(*k).unwrap() == i + 1));
        // Twice gives the same answer.
        let b = build();
        prop_assert_eq!(marks(&b.world), got);
    }
}
