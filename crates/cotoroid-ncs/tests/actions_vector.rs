// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! The vector routines and the unit conversions of `actions::vector` and
//! `actions::units`. The trigonometric expectations are compared with a
//! tolerance because they go through the software `math` module.

mod actions_common;

use actions_common::{action, binding, cf, invoke, registry, run_script};
use cotoroid_ncs::vm::{HostValue, Outcome, Value, Vector};
use cotoroid_ncs::{ActionRegistry, NssType};
use proptest::prelude::*;
use proptest::test_runner::{Config, TestRunner};

type V3 = (f32, f32, f32);

// ---- helpers ------------------------------------------------------------------------

fn close(a: f32, b: f32, rel: f32, abs: f32) -> bool {
    (a - b).abs() <= abs + rel * b.abs()
}

fn assert_close(a: f32, b: f32, what: &str) {
    assert!(close(a, b, 1e-5, 1e-6), "{what}: {a} vs {b}");
}

fn assert_close_deg(a: f32, b: f32, what: &str) {
    assert!(close(a, b, 1e-5, 1e-3), "{what}: {a} vs {b}");
}

fn float_of(v: HostValue) -> f32 {
    match v {
        HostValue::Float(f) => f,
        other => panic!("expected a float, got {other:?}"),
    }
}

fn vector_of(v: HostValue) -> Vector {
    match v {
        HostValue::Vector(v) => v,
        other => panic!("expected a vector, got {other:?}"),
    }
}

fn call(reg: &ActionRegistry, name: &str, args: Vec<HostValue>) -> HostValue {
    invoke(reg, name, args).unwrap()
}

fn vec3(x: f32, y: f32, z: f32) -> HostValue {
    HostValue::Vector(Vector::new(x, y, z))
}

fn special_floats() -> Vec<f32> {
    vec![
        0.0,
        -0.0,
        1.0,
        -1.0,
        0.5,
        1e-30,
        -1e-30,
        1e30,
        -1e30,
        f32::MAX,
        f32::MIN,
        f32::MIN_POSITIVE,
        f32::from_bits(1),
        f32::from_bits(0x8000_0001),
        f32::EPSILON,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NAN,
        f32::from_bits(0xFFC0_0001),
    ]
}

fn any_float() -> impl Strategy<Value = f32> {
    prop_oneof![
        3 => any::<u32>().prop_map(f32::from_bits),
        2 => prop::sample::select(special_floats()),
        3 => -1000.0f32..1000.0,
    ]
}

// ---- Vector ---------------------------------------------------------------------------

#[test]
fn vector_builds_a_vector_and_keeps_every_bit() {
    let reg = registry();
    for (x, y, z) in [
        (1.0, 2.0, 3.0),
        (0.0, 0.0, 0.0),
        (-0.0, 0.0, -0.0),
        (f32::NAN, f32::INFINITY, f32::NEG_INFINITY),
        (f32::from_bits(1), f32::MAX, f32::MIN),
    ] {
        let got = vector_of(call(
            &reg,
            "Vector",
            vec![
                HostValue::Float(x),
                HostValue::Float(y),
                HostValue::Float(z),
            ],
        ));
        assert_eq!(got, Vector::new(x, y, z), "bit patterns are kept");
    }
}

// ---- VectorMagnitude --------------------------------------------------------------------

#[test]
fn magnitude_table() {
    let reg = registry();
    let cases: [((f32, f32, f32), f32); 8] = [
        ((0.0, 0.0, 0.0), 0.0),
        ((3.0, 4.0, 0.0), 5.0),
        ((0.0, 0.0, -7.0), 7.0),
        ((1.0, 2.0, 2.0), 3.0),
        ((1.0, 2.0, 3.0), 3.741_657_5),
        ((-1.0, -1.0, -1.0), 1.732_050_8),
        ((1e-3, 0.0, 0.0), 1e-3),
        ((1e15, 0.0, 0.0), 1e15),
    ];
    for ((x, y, z), want) in cases {
        let got = float_of(call(&reg, "VectorMagnitude", vec![vec3(x, y, z)]));
        assert_close(got, want, &format!("|({x},{y},{z})|"));
    }
}

#[test]
fn magnitude_propagates_non_finite_values_without_failing() {
    let reg = registry();
    let nan = float_of(call(
        &reg,
        "VectorMagnitude",
        vec![vec3(f32::NAN, 0.0, 0.0)],
    ));
    assert!(nan.is_nan());
    let inf = float_of(call(
        &reg,
        "VectorMagnitude",
        vec![vec3(f32::INFINITY, 1.0, 1.0)],
    ));
    assert!(inf.is_infinite() && inf > 0.0);
    // 1e30 squared overflows single precision, as in the original.
    let overflow = float_of(call(&reg, "VectorMagnitude", vec![vec3(1e30, 0.0, 0.0)]));
    assert!(overflow.is_infinite());
}

// ---- VectorNormalize --------------------------------------------------------------------

#[test]
fn normalize_table() {
    let reg = registry();
    let cases: [(V3, V3); 6] = [
        ((5.0, 0.0, 0.0), (1.0, 0.0, 0.0)),
        ((0.0, -2.0, 0.0), (0.0, -1.0, 0.0)),
        ((3.0, 4.0, 0.0), (0.6, 0.8, 0.0)),
        ((1.0, 2.0, 2.0), (1.0 / 3.0, 2.0 / 3.0, 2.0 / 3.0)),
        (
            (-1.0, 1.0, -1.0),
            (-0.577_350_26, 0.577_350_26, -0.577_350_26),
        ),
        ((0.0, 0.0, 1e-3), (0.0, 0.0, 1.0)),
    ];
    for ((x, y, z), (ex, ey, ez)) in cases {
        let got = vector_of(call(&reg, "VectorNormalize", vec![vec3(x, y, z)]));
        assert_close(got.x, ex, "x");
        assert_close(got.y, ey, "y");
        assert_close(got.z, ez, "z");
    }
}

#[test]
fn normalize_zero_and_non_finite_vectors_give_the_zero_vector() {
    let reg = registry();
    let zero = Vector::new(0.0, 0.0, 0.0);
    for v in [
        (0.0, 0.0, 0.0),
        (-0.0, -0.0, -0.0),
        (f32::NAN, 1.0, 1.0),
        (1.0, f32::INFINITY, 1.0),
        (1.0, 1.0, f32::NEG_INFINITY),
    ] {
        let got = vector_of(call(&reg, "VectorNormalize", vec![vec3(v.0, v.1, v.2)]));
        assert_eq!(got, zero, "normalize({v:?})");
    }
}

#[test]
fn normalize_survives_squares_that_underflow_or_overflow() {
    let reg = registry();
    for (x, y, z) in [
        (1e-30, 0.0, 0.0),
        (1e-30, 1e-30, 0.0),
        (f32::from_bits(1), 0.0, 0.0),
        (1e30, 0.0, 0.0),
        (-1e30, 1e30, 0.0),
        (f32::MAX, f32::MAX, f32::MAX),
        (f32::MIN, 0.0, 0.0),
    ] {
        let got = vector_of(call(&reg, "VectorNormalize", vec![vec3(x, y, z)]));
        let len = (got.x * got.x + got.y * got.y + got.z * got.z).sqrt();
        assert!(
            close(len, 1.0, 1e-4, 0.0),
            "normalize({x},{y},{z}) has length {len}"
        );
        // Direction is kept: the signs agree.
        for (a, b) in [(x, got.x), (y, got.y), (z, got.z)] {
            assert!(a == 0.0 || a.is_sign_negative() == b.is_sign_negative());
        }
    }
}

// ---- AngleToVector -----------------------------------------------------------------------

#[test]
fn angle_to_vector_degrees_zero_is_east_counter_clockwise() {
    let reg = registry();
    let h = std::f32::consts::FRAC_1_SQRT_2;
    let cases: [(f32, (f32, f32)); 14] = [
        (0.0, (1.0, 0.0)),
        (30.0, (0.866_025_4, 0.5)),
        (45.0, (h, h)),
        (90.0, (0.0, 1.0)),
        (135.0, (-h, h)),
        (180.0, (-1.0, 0.0)),
        (225.0, (-h, -h)),
        (270.0, (0.0, -1.0)),
        (315.0, (h, -h)),
        (360.0, (1.0, 0.0)),
        (-90.0, (0.0, -1.0)),
        (450.0, (0.0, 1.0)),
        (-270.0, (0.0, 1.0)),
        (720.0 + 30.0, (0.866_025_4, 0.5)),
    ];
    for (deg, (ex, ey)) in cases {
        let got = vector_of(call(&reg, "AngleToVector", vec![HostValue::Float(deg)]));
        assert!(close(got.x, ex, 1e-5, 2e-6), "cos({deg}): {}", got.x);
        assert!(close(got.y, ey, 1e-5, 2e-6), "sin({deg}): {}", got.y);
        assert_eq!(got.z, 0.0, "z is zero");
    }
}

#[test]
fn angle_to_vector_non_finite_angle_is_angle_zero() {
    let reg = registry();
    for a in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let got = vector_of(call(&reg, "AngleToVector", vec![HostValue::Float(a)]));
        assert!(
            close(got.x, 1.0, 1e-6, 1e-6) && got.y.abs() < 1e-6,
            "{got:?}"
        );
    }
}

#[test]
fn large_angles_are_reduced_before_conversion() {
    let reg = registry();
    // 360 * 1000 + 90: unreduced, the radian value would have an error of
    // a few thousandths in single precision.
    let got = vector_of(call(
        &reg,
        "AngleToVector",
        vec![HostValue::Float(360_090.0)],
    ));
    assert!(got.x.abs() < 1e-5, "{got:?}");
    assert!(close(got.y, 1.0, 1e-5, 1e-6), "{got:?}");
}

// ---- VectorToAngle -----------------------------------------------------------------------

#[test]
fn vector_to_angle_degrees_in_zero_to_360() {
    let reg = registry();
    let cases: [((f32, f32, f32), f32); 14] = [
        ((1.0, 0.0, 0.0), 0.0),
        ((1.0, 1.0, 0.0), 45.0),
        ((0.0, 1.0, 0.0), 90.0),
        ((-1.0, 1.0, 0.0), 135.0),
        ((-1.0, 0.0, 0.0), 180.0),
        ((-1.0, -1.0, 0.0), 225.0),
        ((0.0, -1.0, 0.0), 270.0),
        ((1.0, -1.0, 0.0), 315.0),
        ((5.0, 5.0, 100.0), 45.0), // z is ignored
        ((0.0, 0.0, 1.0), 0.0),    // no horizontal extent
        ((0.0, 0.0, 0.0), 0.0),
        ((-0.0, -0.0, 0.0), 0.0),
        ((1000.0, 0.0, 0.0), 0.0),
        ((0.0, 0.001, 0.0), 90.0),
    ];
    for ((x, y, z), want) in cases {
        let got = float_of(call(&reg, "VectorToAngle", vec![vec3(x, y, z)]));
        assert_close_deg(got, want, &format!("angle({x},{y},{z})"));
        assert!((0.0..360.0).contains(&got), "{got} is outside [0, 360)");
    }
}

#[test]
fn vector_to_angle_never_returns_360() {
    let reg = registry();
    // A tiny negative angle plus 360 rounds to 360.0 in single precision.
    for y in [-1e-20, -1e-30, -f32::from_bits(1), -1e-10] {
        let got = float_of(call(&reg, "VectorToAngle", vec![vec3(1.0, y, 0.0)]));
        assert!((0.0..360.0).contains(&got), "angle(1,{y}) = {got}");
    }
    let got = float_of(call(&reg, "VectorToAngle", vec![vec3(-1.0, -0.0, 0.0)]));
    assert_close_deg(got, 180.0, "negative zero y on the negative x axis");
}

#[test]
fn vector_to_angle_nan_component_is_zero() {
    let reg = registry();
    for v in [(f32::NAN, 1.0), (1.0, f32::NAN), (f32::NAN, f32::NAN)] {
        let got = float_of(call(&reg, "VectorToAngle", vec![vec3(v.0, v.1, 0.0)]));
        assert_eq!(got, 0.0);
    }
}

#[test]
fn angle_round_trips_through_a_vector() {
    let reg = registry();
    let mut deg = 0.0f32;
    while deg < 360.0 {
        let v = call(&reg, "AngleToVector", vec![HostValue::Float(deg)]);
        let back = float_of(call(&reg, "VectorToAngle", vec![v]));
        let diff = (back - deg).abs();
        assert!(diff < 2e-3 || (360.0 - diff) < 2e-3, "{deg} -> {back}");
        deg += 7.5;
    }
}

// ---- units -------------------------------------------------------------------------------

#[test]
fn time_conversions_table() {
    let reg = registry();
    let rounds = [(0, 0.0), (1, 3.0), (10, 30.0), (-4, -12.0), (1000, 3000.0)];
    for (n, want) in rounds {
        let got = float_of(call(&reg, "RoundsToSeconds", vec![HostValue::Int(n)]));
        assert_eq!(got, want, "RoundsToSeconds({n})");
    }
    let turns = [(0, 0.0), (1, 30.0), (2, 60.0), (-1, -30.0)];
    for (n, want) in turns {
        let got = float_of(call(&reg, "TurnsToSeconds", vec![HostValue::Int(n)]));
        assert_eq!(got, want, "TurnsToSeconds({n})");
    }
    // Extreme ints convert to the nearest f32 and multiply; no overflow.
    let got = float_of(call(
        &reg,
        "RoundsToSeconds",
        vec![HostValue::Int(i32::MAX)],
    ));
    assert_eq!(got, 2_147_483_648.0f32 * 3.0);
    let got = float_of(call(
        &reg,
        "RoundsToSeconds",
        vec![HostValue::Int(i32::MIN)],
    ));
    assert_eq!(got, -2_147_483_648.0f32 * 3.0);
}

#[test]
fn length_conversions_table() {
    let reg = registry();
    let feet: [(f32, f32); 5] = [
        (0.0, 0.0),
        (1.0, 0.3048),
        (10.0, 3.048),
        (-5.0, -1.524),
        (3.0, 0.9144),
    ];
    for (f, want) in feet {
        let got = float_of(call(&reg, "FeetToMeters", vec![HostValue::Float(f)]));
        assert_close(got, want, &format!("FeetToMeters({f})"));
    }
    let yards: [(f32, f32); 4] = [(0.0, 0.0), (1.0, 0.9144), (100.0, 91.44), (-2.0, -1.8288)];
    for (y, want) in yards {
        let got = float_of(call(&reg, "YardsToMeters", vec![HostValue::Float(y)]));
        assert_close(got, want, &format!("YardsToMeters({y})"));
    }
    // Exactly the product of the argument and the pinned constant.
    for x in special_floats() {
        let got = float_of(call(&reg, "FeetToMeters", vec![HostValue::Float(x)]));
        let want = x * cotoroid_ncs::actions::units::METERS_PER_FOOT;
        assert!(
            got.to_bits() == want.to_bits() || (got.is_nan() && want.is_nan()),
            "FeetToMeters({x}) = {got}, want {want}"
        );
    }
}

// ---- binding -----------------------------------------------------------------------------

#[test]
fn vector_and_unit_handlers_bind_exactly() {
    let reg = registry();
    let b = binding(&reg);
    let report = b.report();
    assert!(report.mismatched.is_empty(), "{:?}", report.mismatched);
    assert!(report.extra.is_empty(), "{:?}", report.extra);
    for name in [
        "Vector",
        "VectorMagnitude",
        "VectorNormalize",
        "AngleToVector",
        "VectorToAngle",
        "RoundsToSeconds",
        "TurnsToSeconds",
        "FeetToMeters",
        "YardsToMeters",
    ] {
        let id = reg.routine_by_name(name).unwrap().id;
        assert!(b.handler(id).is_some(), "{name} is bound");
    }
    assert_eq!(reg.routine_by_name("Vector").unwrap().ret, NssType::Vector);
}

// ---- property tests: never panic, defined results ---------------------------------------------

fn runner() -> TestRunner {
    TestRunner::new(Config {
        cases: 512,
        ..Config::default()
    })
}

#[test]
fn proptest_vector_routines_never_fail_and_stay_in_range() {
    let reg = registry();
    let strategy = (any_float(), any_float(), any_float());
    runner()
        .run(&strategy, |(x, y, z)| {
            let v = vec3(x, y, z);
            let m = float_of(invoke(&reg, "VectorMagnitude", vec![v.clone()]).unwrap());
            prop_assert!(m.is_nan() || m >= 0.0);

            let n = vector_of(invoke(&reg, "VectorNormalize", vec![v.clone()]).unwrap());
            prop_assert!(
                n.x.is_finite() && n.y.is_finite() && n.z.is_finite(),
                "{n:?}"
            );
            let len = (n.x * n.x + n.y * n.y + n.z * n.z).sqrt();
            prop_assert!(len == 0.0 || close(len, 1.0, 1e-3, 0.0), "{len}");

            let a = float_of(invoke(&reg, "VectorToAngle", vec![v.clone()]).unwrap());
            prop_assert!((0.0..360.0).contains(&a), "{a}");

            let w = vector_of(invoke(&reg, "AngleToVector", vec![HostValue::Float(x)]).unwrap());
            prop_assert!(w.x.is_finite() && w.y.is_finite());
            prop_assert!(w.x.abs() <= 1.001 && w.y.abs() <= 1.001, "{w:?}");
            prop_assert_eq!(w.z, 0.0);

            let built = vector_of(
                invoke(
                    &reg,
                    "Vector",
                    vec![
                        HostValue::Float(x),
                        HostValue::Float(y),
                        HostValue::Float(z),
                    ],
                )
                .unwrap(),
            );
            prop_assert_eq!(built, Vector::new(x, y, z));
            Ok(())
        })
        .unwrap();
}

#[test]
fn proptest_unit_routines_never_fail() {
    let reg = registry();
    let strategy = (any::<i32>(), any_float());
    runner()
        .run(&strategy, |(n, f)| {
            for name in ["RoundsToSeconds", "TurnsToSeconds"] {
                let got = float_of(invoke(&reg, name, vec![HostValue::Int(n)]).unwrap());
                prop_assert!(!got.is_nan(), "{name}({n})");
            }
            for name in ["FeetToMeters", "YardsToMeters"] {
                let got = float_of(invoke(&reg, name, vec![HostValue::Float(f)]).unwrap());
                prop_assert_eq!(got.is_nan(), f.is_nan());
            }
            Ok(())
        })
        .unwrap();
}

#[test]
fn proptest_normalize_keeps_direction_for_finite_vectors() {
    let reg = registry();
    let comp = prop_oneof![
        -1e6f32..1e6,
        prop::sample::select(vec![0.0f32, 1e-30, -1e-30, 1e30, -1e30, 1e-38]),
    ];
    runner()
        .run(&(comp.clone(), comp.clone(), comp), |(x, y, z)| {
            let n = vector_of(invoke(&reg, "VectorNormalize", vec![vec3(x, y, z)]).unwrap());
            let len = (n.x * n.x + n.y * n.y + n.z * n.z).sqrt();
            if x == 0.0 && y == 0.0 && z == 0.0 {
                prop_assert_eq!(len, 0.0);
            } else {
                prop_assert!(close(len, 1.0, 1e-4, 0.0), "({x},{y},{z}) -> {len}");
                for (a, b) in [(x, n.x), (y, n.y), (z, n.z)] {
                    prop_assert!(a == 0.0 || a.is_sign_negative() == b.is_sign_negative());
                }
            }
            Ok(())
        })
        .unwrap();
}

// ---- VM level ----------------------------------------------------------------------------

fn completed_value(report: &cotoroid_ncs::vm::RunReport) -> Option<Value> {
    match &report.outcome {
        Outcome::Completed { return_value } => return_value.clone(),
        other => panic!("expected completion, got {other:?}"),
    }
}

#[test]
fn vm_vector_then_magnitude() {
    let reg = registry();
    // Arguments are pushed last-first: z, y, x.
    let (report, env) = run_script(
        &reg,
        vec![
            cf(3.0),
            cf(2.0),
            cf(1.0),
            action(&reg, "Vector", 3),
            action(&reg, "VectorMagnitude", 1),
        ],
    );
    match completed_value(&report) {
        Some(Value::Float(m)) => assert_close(m, 3.741_657_5, "sqrt(14)"),
        other => panic!("unexpected result {other:?}"),
    }
    assert_eq!(report.stack.len(), 1);
    assert!(env.logs.is_empty());
}

#[test]
fn vm_vector_leaves_three_cells_x_deepest() {
    let reg = registry();
    let (report, _) = run_script(
        &reg,
        vec![cf(9.0), cf(8.0), cf(7.0), action(&reg, "Vector", 3)],
    );
    assert_eq!(
        report.stack,
        vec![Value::Float(7.0), Value::Float(8.0), Value::Float(9.0)]
    );
}

#[test]
fn vm_omitted_vector_arguments_are_zero() {
    let reg = registry();
    let (report, _) = run_script(&reg, vec![cf(5.0), action(&reg, "Vector", 1)]);
    // Only x was supplied (the synthetic prototype has no defaults, so the
    // rest are the type's zero value).
    assert_eq!(
        report.stack,
        vec![Value::Float(5.0), Value::Float(0.0), Value::Float(0.0)]
    );
}

#[test]
fn vm_angle_to_vector_then_back() {
    let reg = registry();
    let (report, _) = run_script(
        &reg,
        vec![
            cf(60.0),
            action(&reg, "AngleToVector", 1),
            action(&reg, "VectorToAngle", 1),
        ],
    );
    match completed_value(&report) {
        Some(Value::Float(a)) => assert_close_deg(a, 60.0, "angle round trip"),
        other => panic!("unexpected result {other:?}"),
    }
}

#[test]
fn vm_normalize_zero_vector_does_not_abort() {
    let reg = registry();
    let (report, _) = run_script(
        &reg,
        vec![
            cf(0.0),
            cf(0.0),
            cf(0.0),
            action(&reg, "VectorNormalize", 1),
        ],
    );
    assert!(matches!(report.outcome, Outcome::Completed { .. }));
    assert_eq!(report.stack, vec![Value::Float(0.0); 3]);
}
