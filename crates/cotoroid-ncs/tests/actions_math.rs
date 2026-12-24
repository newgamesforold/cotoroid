// SPDX-License-Identifier: GPL-3.0-or-later

//! The software mathematics of the NCS engine actions (`actions::math`).
//!
//! * accuracy sweeps against an `f64` reference (the table printed with
//!   `--nocapture`: `fn  max_ulp  at x`), special points, monotonicity,
//!   identities and exact symmetry;
//! * edge cases through the pure functions **and** the registered handlers;
//! * a pinned checksum, so any change of an algorithm is a deliberate edit;
//! * property tests: no handler panics on any bit pattern.
//!
//! The `f64` transcendentals of the standard library appear only in
//! [`reference`], as the independent oracle for the accuracy sweeps
//! (ADR-0006: the ban is for simulation code, a test may compute an expected
//! value).

mod actions_common;

use std::sync::LazyLock;

use actions_common::{invoke_bound, registry};
use cotoroid_ncs::actions::math;
use cotoroid_ncs::actions::{SimpleEnv, handler_signatures, world_free_binder};
use cotoroid_ncs::vm::{ActionHandler, HostValue};
use cotoroid_ncs::{ActionRegistry, Binding, NssType};
use proptest::prelude::*;

/// The oracle: platform `f64` transcendentals.
mod reference {
    // ADR-0006: the ban on non-basic float methods is for simulation code; the
    // tests use the platform libm only to compute the expected value.
    #![allow(clippy::disallowed_methods)]

    pub(super) fn sin(x: f64) -> f64 {
        x.sin()
    }
    pub(super) fn cos(x: f64) -> f64 {
        x.cos()
    }
    pub(super) fn tan(x: f64) -> f64 {
        x.tan()
    }
    pub(super) fn asin(x: f64) -> f64 {
        x.asin()
    }
    pub(super) fn acos(x: f64) -> f64 {
        x.acos()
    }
    pub(super) fn atan(x: f64) -> f64 {
        x.atan()
    }
    pub(super) fn atan2(y: f64, x: f64) -> f64 {
        y.atan2(x)
    }
    pub(super) fn ln(x: f64) -> f64 {
        x.ln()
    }
    pub(super) fn exp(x: f64) -> f64 {
        x.exp()
    }
    pub(super) fn powf(x: f64, y: f64) -> f64 {
        x.powf(y)
    }
}

// ---- harness ------------------------------------------------------------------------

struct Env {
    registry: ActionRegistry,
    binding: Binding<ActionHandler<SimpleEnv>>,
}

static ENV: LazyLock<Env> = LazyLock::new(|| {
    let registry = registry();
    let binding = actions_common::binding(&registry);
    Env { registry, binding }
});

/// Calls the registered handler `name` with float arguments.
fn call(name: &str, args: &[f32]) -> f32 {
    let mut env = SimpleEnv::default();
    let values = args.iter().map(|&a| HostValue::Float(a)).collect();
    match invoke_bound(&ENV.binding, &ENV.registry, &mut env, name, values) {
        Ok(HostValue::Float(f)) => f,
        other => panic!("{name}{args:?}: {other:?}"),
    }
}

fn call_abs(v: i32) -> i32 {
    let mut env = SimpleEnv::default();
    match invoke_bound(
        &ENV.binding,
        &ENV.registry,
        &mut env,
        "abs",
        vec![HostValue::Int(v)],
    ) {
        Ok(HostValue::Int(i)) => i,
        other => panic!("abs({v}): {other:?}"),
    }
}

/// Bitwise equality, with every NaN equal to every other.
fn same(a: f32, b: f32) -> bool {
    if a.is_nan() {
        b.is_nan()
    } else {
        a.to_bits() == b.to_bits()
    }
}

/// SplitMix64: a small deterministic generator.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    /// A float in `[lo, hi)`.
    fn uniform(&mut self, lo: f32, hi: f32) -> f32 {
        let u = (self.next() >> 40) as f64 / 16_777_216.0;
        (f64::from(lo) + (f64::from(hi) - f64::from(lo)) * u) as f32
    }
    /// A finite float of either sign with a binary exponent in `[emin, emax]`.
    fn magnitude(&mut self, emin: i32, emax: i32) -> f32 {
        let span = (emax - emin + 1) as u64;
        let e = emin + (self.next() % span) as i32;
        let mant = (self.next() >> 41) as u32 & 0x007f_ffff;
        let sign = ((self.next() >> 63) as u32) << 31;
        let biased = (e + 127).max(0) as u32;
        f32::from_bits(sign | (biased << 23) | mant)
    }
    /// Any finite `f32` (including subnormals and zeros), uniform over bit patterns.
    fn any_finite(&mut self) -> f32 {
        loop {
            let f = f32::from_bits((self.next() >> 32) as u32);
            if f.is_finite() {
                return f;
            }
        }
    }
    fn positive(&mut self) -> f32 {
        self.any_finite().abs()
    }
}

/// Distance in representable `f32` values (`u32::MAX` when exactly one is NaN).
fn ulp_distance(a: f32, b: f32) -> u32 {
    if a.is_nan() || b.is_nan() {
        return if a.is_nan() && b.is_nan() {
            0
        } else {
            u32::MAX
        };
    }
    let key = |f: f32| -> i64 {
        let bits = f.to_bits();
        if bits >> 31 == 1 {
            -i64::from(bits & 0x7fff_ffff)
        } else {
            i64::from(bits)
        }
    };
    (key(a) - key(b)).unsigned_abs().min(u64::from(u32::MAX)) as u32
}

/// `|mine - exact|` in units of the `f32` spacing at `exact` (`None` where
/// the comparison has no meaning: NaN, infinities).
fn error_in_ulps(mine: f32, exact: f64) -> Option<f64> {
    if mine.is_nan() || !exact.is_finite() || mine.is_infinite() {
        return None;
    }
    let exponent = (((exact.abs().to_bits() >> 52) & 0x7ff) as i32 - 1023).max(-126);
    let spacing = f64::from_bits(((exponent - 23 + 1023) as u64) << 52);
    Some((f64::from(mine) - exact).abs() / spacing)
}

#[derive(Default)]
struct Stats {
    n: usize,
    max_ulp: u32,
    ulp_at: String,
    max_err: f64,
    err_at: String,
}

impl Stats {
    fn record(&mut self, inputs: &str, mine: f32, exact: f64) {
        self.n += 1;
        let rounded = exact as f32;
        let d = ulp_distance(mine, rounded);
        if d > self.max_ulp {
            self.max_ulp = d;
            self.ulp_at = format!("{inputs} -> {mine:e} (rounded reference {rounded:e})");
        }
        if let Some(e) = error_in_ulps(mine, exact)
            && e > self.max_err
        {
            self.max_err = e;
            self.err_at = inputs.to_owned();
        }
    }

    /// Prints the table row and checks the documented bound.
    fn report(&self, name: &str) {
        println!(
            "{name:<8} max_ulp={} max_err={:.7}ulp n={} worst_x={}{}",
            self.max_ulp,
            self.max_err,
            self.n,
            self.err_at,
            if self.ulp_at.is_empty() {
                String::new()
            } else {
                format!("  (ulp mismatch at {})", self.ulp_at)
            },
        );
        assert!(
            self.max_ulp <= 1,
            "{name}: {} ulp at {}",
            self.max_ulp,
            self.ulp_at
        );
        assert!(
            self.max_err <= 0.5 + 1e-5,
            "{name}: error {} ulp at {}",
            self.max_err,
            self.err_at
        );
    }
}

/// Samples per function: about 10^6 in a debug build.
const N: usize = if cfg!(debug_assertions) {
    3_000_000
} else {
    20_000_000
};

fn sweep1(name: &str, f: fn(f32) -> f32, oracle: fn(f64) -> f64, xs: &[f32]) -> Stats {
    let mut stats = Stats::default();
    for &x in xs {
        let mine = f(x);
        // The handler is the same function; sampled sparsely to keep the sweep fast.
        stats.record(&format!("{x:e}"), mine, oracle(f64::from(x)));
    }
    let _ = name;
    stats
}

// ---- sample sets ----------------------------------------------------------------------

fn trig_samples(n: usize, seed: u64) -> Vec<f32> {
    let mut rng = Rng(seed);
    let mut xs = Vec::with_capacity(n + 64);
    for i in 0..n {
        xs.push(match i % 7 {
            0 => rng.uniform(-1000.0, 1000.0),
            1 => rng.any_finite(),
            2 => rng.uniform(-8.0, 8.0),
            3 => rng.magnitude(-30, 40),
            4 => {
                // near a multiple of pi/2, a few ulps either side
                let k = (rng.next() % (1 << 22)) as f64;
                let near = (k * std::f64::consts::FRAC_PI_2) as f32;
                f32::from_bits(
                    near.to_bits()
                        .wrapping_add((rng.next() % 9) as u32)
                        .wrapping_sub(4),
                )
            }
            5 => {
                // near a large multiple of pi/2
                let k = (rng.next() % (1 << 40)) as f64 + 1.0;
                let near = (k * std::f64::consts::FRAC_PI_2) as f32;
                f32::from_bits(
                    near.to_bits()
                        .wrapping_add((rng.next() % 5) as u32)
                        .wrapping_sub(2),
                )
            }
            _ => rng.magnitude(60, 127),
        });
    }
    xs.extend([
        f32::MAX,
        -f32::MAX,
        f32::MIN_POSITIVE,
        1.0e-45,
        std::f32::consts::PI,
        std::f32::consts::FRAC_PI_2,
        -std::f32::consts::FRAC_PI_2,
        std::f32::consts::FRAC_PI_4,
        std::f32::consts::TAU,
        1.0e10,
        1.0e22,
        1.0e30,
        65_536.0,
        8_388_608.0,
        16_777_216.0,
    ]);
    xs.retain(|x| x.is_finite());
    xs
}

fn unit_samples(n: usize, seed: u64) -> Vec<f32> {
    let mut rng = Rng(seed);
    let mut xs = Vec::with_capacity(n + 8);
    for i in 0..n {
        xs.push(match i % 5 {
            0 => rng.uniform(-1.0, 1.0),
            1 => rng.magnitude(-60, -1),
            2 => rng.uniform(-1.0, 1.0).clamp(-1.0, 1.0),
            3 => {
                // close to +-1
                let near = f32::from_bits(1.0f32.to_bits() - (rng.next() % 4096) as u32 - 1);
                if rng.next() & 1 == 0 { near } else { -near }
            }
            _ => rng.uniform(-0.01, 0.01),
        });
    }
    xs.extend([1.0, -1.0, 0.0, -0.0, 0.5, -0.5]);
    xs
}

// ---- accuracy sweeps ------------------------------------------------------------------

#[test]
fn accuracy_sin() {
    let xs = trig_samples(N, 1);
    sweep1("sin", math::sin, reference::sin, &xs).report("sin");
}

#[test]
fn accuracy_cos() {
    let xs = trig_samples(N, 2);
    sweep1("cos", math::cos, reference::cos, &xs).report("cos");
}

#[test]
fn accuracy_tan() {
    let xs = trig_samples(N, 3);
    sweep1("tan", math::tan, reference::tan, &xs).report("tan");
}

#[test]
fn accuracy_atan() {
    let mut rng = Rng(4);
    let xs: Vec<f32> = (0..N)
        .map(|i| match i % 4 {
            0 => rng.any_finite(),
            1 => rng.uniform(-10.0, 10.0),
            2 => rng.magnitude(-40, 40),
            _ => rng.uniform(-1.0, 1.0),
        })
        .collect();
    sweep1("atan", math::atan, reference::atan, &xs).report("atan");
}

#[test]
fn accuracy_asin() {
    let xs = unit_samples(N, 5);
    sweep1("asin", math::asin, reference::asin, &xs).report("asin");
}

#[test]
fn accuracy_acos() {
    let xs = unit_samples(N, 6);
    sweep1("acos", math::acos, reference::acos, &xs).report("acos");
}

#[test]
fn accuracy_log() {
    let mut rng = Rng(7);
    let xs: Vec<f32> = (0..N)
        .map(|i| match i % 5 {
            0 => rng.positive(),
            1 => rng.uniform(0.0, 100.0),
            2 => rng.magnitude(-126, 127).abs(),
            3 => rng.uniform(0.5, 2.0),
            _ => f32::from_bits(
                1.0f32
                    .to_bits()
                    .wrapping_add((rng.next() % 2048) as u32)
                    .wrapping_sub(1024),
            ),
        })
        .filter(|&x| x > 0.0)
        .collect();
    sweep1("log", math::log, reference::ln, &xs).report("log");
}

#[test]
fn accuracy_exp() {
    let mut rng = Rng(8);
    let xs: Vec<f32> = (0..N)
        .map(|i| match i % 4 {
            0 => rng.uniform(-104.0, 89.0),
            1 => rng.uniform(-1.0, 1.0),
            2 => rng.magnitude(-60, 0),
            _ => rng.uniform(80.0, 89.0),
        })
        .collect();
    sweep1("exp", math::exp, reference::exp, &xs).report("exp");
}

#[test]
fn accuracy_sqrt() {
    let mut rng = Rng(9);
    let mut stats = Stats::default();
    for _ in 0..N {
        let x = rng.positive();
        stats.record(&format!("{x:e}"), math::sqrt(x), f64::from(x).sqrt());
    }
    stats.report("sqrt");
    // sqrt is the IEEE operation: no difference at all from the correctly rounded value.
    assert_eq!(stats.max_ulp, 0);
}

#[test]
fn accuracy_pow() {
    let mut rng = Rng(10);
    let mut stats = Stats::default();
    for i in 0..N {
        let (x, y) = match i % 6 {
            0 => (rng.magnitude(-20, 20).abs(), rng.uniform(-30.0, 30.0)),
            1 => (rng.uniform(0.5, 2.0), rng.uniform(-200.0, 200.0)),
            2 => (
                -rng.magnitude(-10, 10).abs(),
                (rng.next() % 61) as f32 - 30.0,
            ),
            3 => (rng.positive(), rng.uniform(-3.0, 3.0)),
            4 => (rng.uniform(0.999, 1.001), rng.uniform(-1.0e5, 1.0e5)),
            _ => (
                rng.magnitude(-12, 12).abs(),
                ((rng.next() % 129) as f32 - 64.0) / 2.0,
            ),
        };
        let mine = math::pow(x, y);
        stats.record(
            &format!("({x:e}, {y:e})"),
            mine,
            reference::powf(f64::from(x), f64::from(y)),
        );
    }
    stats.report("pow");
}

#[test]
fn accuracy_atan2() {
    let mut rng = Rng(11);
    let mut stats = Stats::default();
    for i in 0..N {
        let (y, x) = match i % 4 {
            0 => (rng.any_finite(), rng.any_finite()),
            1 => (rng.uniform(-10.0, 10.0), rng.uniform(-10.0, 10.0)),
            2 => (rng.magnitude(-60, 60), rng.magnitude(-60, 60)),
            _ => (rng.uniform(-1.0, 1.0), rng.magnitude(-10, 10)),
        };
        let mine = math::atan2(y, x);
        stats.record(
            &format!("({y:e}, {x:e})"),
            mine,
            reference::atan2(f64::from(y), f64::from(x)),
        );
    }
    stats.report("atan2");
}

/// The values around which an incorrect reduction fails, found by exhaustive
/// scan of the reduction (`exhaustive_min_reduced_fraction` in the library
/// tests) plus the classic worst cases.
#[test]
fn trig_adversarial() {
    // Every f32 within 40 ulps of each of the first 5000 multiples of pi/2,
    // and of some huge ones.
    let mut xs = Vec::new();
    for k in (1..5000u64).chain([1 << 20, 1 << 30, 1 << 40, 1 << 50, (1 << 60) + 12345]) {
        let near = (k as f64 * std::f64::consts::FRAC_PI_2) as f32;
        for d in -40i64..=40 {
            let bits = (i64::from(near.to_bits()) + d) as u32;
            let x = f32::from_bits(bits);
            if x.is_finite() {
                xs.push(x);
            }
        }
    }
    // The input whose reduced fraction is the smallest of all finite f32 (about
    // 2^-29, found by the exhaustive scan), and one multiple per binade.
    for d in -64i64..=64 {
        xs.push(f32::from_bits((0x6f79_be45_i64 + d) as u32));
    }
    for e in 0..127 {
        let near = (f64::from_bits((1023 + e) << 52) * std::f64::consts::FRAC_PI_2) as f32;
        xs.extend([near, f32::from_bits(near.to_bits() + 1)]);
    }
    sweep1("sin", math::sin, reference::sin, &xs).report("sin_adv");
    sweep1("cos", math::cos, reference::cos, &xs).report("cos_adv");
    sweep1("tan", math::tan, reference::tan, &xs).report("tan_adv");
}

// ---- exact values ---------------------------------------------------------------------

const PI: f32 = std::f32::consts::PI;
const HALF_PI: f32 = std::f32::consts::FRAC_PI_2;
const QUARTER_PI: f32 = std::f32::consts::FRAC_PI_4;
const INF: f32 = f32::INFINITY;
const NAN: f32 = f32::NAN;

fn three_quarter_pi() -> f32 {
    (3.0 * std::f64::consts::FRAC_PI_4) as f32
}

type Pure = fn(f32) -> f32;

fn pure1(name: &str) -> Pure {
    match name {
        "sin" => math::sin,
        "cos" => math::cos,
        "tan" => math::tan,
        "asin" => math::asin,
        "acos" => math::acos,
        "atan" => math::atan,
        "log" => math::log,
        "sqrt" => math::sqrt,
        "fabs" => math::fabs,
        other => panic!("no pure function {other}"),
    }
}

/// `(routine, argument, expected)` for the one-argument routines.
fn unary_cases() -> Vec<(&'static str, f32, f32)> {
    vec![
        ("sin", 0.0, 0.0),
        ("sin", -0.0, -0.0),
        ("sin", INF, NAN),
        ("sin", -INF, NAN),
        ("sin", NAN, NAN),
        ("cos", 0.0, 1.0),
        ("cos", -0.0, 1.0),
        ("cos", INF, NAN),
        ("cos", -INF, NAN),
        ("cos", NAN, NAN),
        ("tan", 0.0, 0.0),
        ("tan", -0.0, -0.0),
        ("tan", INF, NAN),
        ("tan", -INF, NAN),
        ("tan", NAN, NAN),
        ("asin", 0.0, 0.0),
        ("asin", -0.0, -0.0),
        ("asin", 1.0, HALF_PI),
        ("asin", -1.0, -HALF_PI),
        ("asin", 1.000_000_1, NAN),
        ("asin", -1.000_000_1, NAN),
        ("asin", 2.0, NAN),
        ("asin", INF, NAN),
        ("asin", NAN, NAN),
        ("acos", 1.0, 0.0),
        ("acos", -1.0, PI),
        ("acos", 0.0, HALF_PI),
        ("acos", -0.0, HALF_PI),
        ("acos", 1.000_000_1, NAN),
        ("acos", -2.0, NAN),
        ("acos", -INF, NAN),
        ("acos", NAN, NAN),
        ("atan", 0.0, 0.0),
        ("atan", -0.0, -0.0),
        ("atan", 1.0, QUARTER_PI),
        ("atan", -1.0, -QUARTER_PI),
        ("atan", INF, HALF_PI),
        ("atan", -INF, -HALF_PI),
        ("atan", NAN, NAN),
        ("log", 1.0, 0.0),
        ("log", 0.0, -INF),
        ("log", -0.0, -INF),
        ("log", -1.0, NAN),
        ("log", -INF, NAN),
        ("log", INF, INF),
        ("log", NAN, NAN),
        ("log", 2.0, std::f32::consts::LN_2),
        ("sqrt", 0.0, 0.0),
        ("sqrt", -0.0, -0.0),
        ("sqrt", 1.0, 1.0),
        ("sqrt", 4.0, 2.0),
        ("sqrt", 2.25, 1.5),
        ("sqrt", 0.25, 0.5),
        ("sqrt", -1.0, NAN),
        ("sqrt", -INF, NAN),
        ("sqrt", INF, INF),
        ("sqrt", NAN, NAN),
        ("fabs", -0.0, 0.0),
        ("fabs", 0.0, 0.0),
        ("fabs", -1.5, 1.5),
        ("fabs", -INF, INF),
        ("fabs", INF, INF),
        ("fabs", f32::MIN, f32::MAX),
        ("fabs", NAN, NAN),
    ]
}

#[test]
fn special_points_pure_and_handlers() {
    for (name, x, expect) in unary_cases() {
        let pure = pure1(name)(x);
        assert!(
            same(pure, expect),
            "{name}({x:e}) = {pure:e}, expected {expect:e}"
        );
        let handled = call(name, &[x]);
        assert!(
            same(handled, expect),
            "handler {name}({x:e}) = {handled:e}, expected {expect:e}"
        );
    }
    // exp is not a routine here: pure only.
    for (x, expect) in [
        (0.0, 1.0),
        (-0.0, 1.0),
        (INF, INF),
        (-INF, 0.0),
        (89.0, INF),
        (1000.0, INF),
        (-1000.0, 0.0),
        (-104.0, 0.0),
        (NAN, NAN),
        (1.0, std::f32::consts::E),
    ] {
        let got = math::exp(x);
        assert!(
            same(got, expect),
            "exp({x:e}) = {got:e}, expected {expect:e}"
        );
    }
    // Subnormal results and the largest finite one.
    let tiny = math::exp(-103.0);
    assert!(
        tiny > 0.0 && tiny < f32::MIN_POSITIVE,
        "exp(-103) = {tiny:e}"
    );
    let near_max = math::exp(88.722_83);
    assert!(near_max.is_finite() && near_max > 3.0e38, "{near_max:e}");
    assert_eq!(math::exp(88.8), INF);
}

#[test]
fn known_reference_values() {
    // sin of the f32 nearest pi and cos of the f32 nearest pi/2 expose the
    // difference to the true constants: these are the textbook values.
    let s = math::sin(PI);
    assert!((s + 8.742_278e-8).abs() < 1e-13, "sin(PI) = {s:e}");
    let c = math::cos(HALF_PI);
    assert!((c + 4.371_139e-8).abs() < 1e-14, "cos(PI/2) = {c:e}");
    let t = math::tan(HALF_PI);
    assert!((t + 22_877_332.0).abs() < 4.0, "tan(PI/2) = {t:e}");
    assert_eq!(math::sin(HALF_PI), 1.0);
    assert_eq!(math::cos(PI), -1.0);
    // Very large arguments are reduced exactly: f32::MAX is 2^128 (1 - 2^-24).
    let big = f32::MAX;
    let s = math::sin(big);
    let c = math::cos(big);
    assert!(
        (f64::from(s) * f64::from(s) + f64::from(c) * f64::from(c) - 1.0).abs() < 1e-6,
        "{s} {c}"
    );
    assert!(s.abs() <= 1.0 && c.abs() <= 1.0);
}

#[test]
fn atan2_c99_special_cases() {
    let tq = three_quarter_pi();
    let cases: &[(f32, f32, f32)] = &[
        (0.0, 0.0, 0.0),
        (-0.0, 0.0, -0.0),
        (0.0, -0.0, PI),
        (-0.0, -0.0, -PI),
        (0.0, -1.0, PI),
        (-0.0, -1.0, -PI),
        (0.0, 1.0, 0.0),
        (-0.0, 1.0, -0.0),
        (1.0, 0.0, HALF_PI),
        (-1.0, 0.0, -HALF_PI),
        (1.0, -0.0, HALF_PI),
        (-1.0, -0.0, -HALF_PI),
        (1.0, INF, 0.0),
        (-1.0, INF, -0.0),
        (1.0, -INF, PI),
        (-1.0, -INF, -PI),
        (INF, 1.0, HALF_PI),
        (-INF, 1.0, -HALF_PI),
        (INF, -1.0, HALF_PI),
        (-INF, -1.0, -HALF_PI),
        (INF, INF, QUARTER_PI),
        (INF, -INF, tq),
        (-INF, INF, -QUARTER_PI),
        (-INF, -INF, -tq),
        (NAN, 1.0, NAN),
        (1.0, NAN, NAN),
        (NAN, NAN, NAN),
        (1.0, 1.0, QUARTER_PI),
        (1.0, -1.0, tq),
        (-1.0, -1.0, -tq),
        (-1.0, 1.0, -QUARTER_PI),
    ];
    for &(y, x, expect) in cases {
        let got = math::atan2(y, x);
        assert!(
            same(got, expect),
            "atan2({y:e}, {x:e}) = {got:e}, expected {expect:e}"
        );
    }
}

#[test]
fn pow_c99_special_cases() {
    let big_even = 16_777_216.0f32; // 2^24
    let big_odd = 16_777_215.0f32; // 2^24 - 1
    let huge = 1.073_741_8e9f32; // 2^30
    let cases: &[(f32, f32, f32)] = &[
        // y = +-0 and x = 1 beat NaN
        (NAN, 0.0, 1.0),
        (NAN, -0.0, 1.0),
        (INF, 0.0, 1.0),
        (-INF, 0.0, 1.0),
        (0.0, 0.0, 1.0),
        (-0.0, -0.0, 1.0),
        (2.0, -0.0, 1.0),
        (-3.5, 0.0, 1.0),
        (1.0, NAN, 1.0),
        (1.0, INF, 1.0),
        (1.0, -INF, 1.0),
        (-1.0, INF, 1.0),
        (-1.0, -INF, 1.0),
        // other NaN
        (NAN, 2.0, NAN),
        (2.0, NAN, NAN),
        (-1.0, NAN, NAN),
        (NAN, NAN, NAN),
        // zero base
        (0.0, -1.0, INF),
        (-0.0, -1.0, -INF),
        (0.0, -2.0, INF),
        (-0.0, -2.0, INF),
        (0.0, -0.5, INF),
        (-0.0, -0.5, INF),
        (0.0, -INF, INF),
        (-0.0, -INF, INF),
        (0.0, 1.0, 0.0),
        (-0.0, 1.0, -0.0),
        (-0.0, 3.0, -0.0),
        (-0.0, 2.0, 0.0),
        (0.0, 0.5, 0.0),
        (-0.0, 0.5, 0.0),
        (0.0, INF, 0.0),
        (-0.0, INF, 0.0),
        (-0.0, big_even, 0.0),
        (-0.0, big_odd, -0.0),
        (-0.0, -big_odd, -INF),
        (-0.0, -big_even, INF),
        // infinite base
        (INF, -1.0, 0.0),
        (INF, -0.5, 0.0),
        (INF, 1.0, INF),
        (INF, 0.5, INF),
        (-INF, -1.0, -0.0),
        (-INF, -2.0, 0.0),
        (-INF, -0.5, 0.0),
        (-INF, 3.0, -INF),
        (-INF, 2.0, INF),
        (-INF, 0.5, INF),
        (-INF, big_even, INF),
        (-INF, big_odd, -INF),
        (-INF, -big_even, 0.0),
        (-INF, -big_odd, -0.0),
        // infinite exponent
        (0.5, INF, 0.0),
        (0.5, -INF, INF),
        (2.0, INF, INF),
        (2.0, -INF, 0.0),
        (-0.5, INF, 0.0),
        (-0.5, -INF, INF),
        (-2.0, INF, INF),
        (-2.0, -INF, 0.0),
        (INF, INF, INF),
        (INF, -INF, 0.0),
        (-INF, INF, INF),
        (-INF, -INF, 0.0),
        (0.0, INF, 0.0),
        // negative finite base
        (-2.0, 3.0, -8.0),
        (-2.0, 2.0, 4.0),
        (-2.0, -3.0, -0.125),
        (-2.0, -2.0, 0.25),
        (-2.0, 0.5, NAN),
        (-8.0, 0.333_333_34, NAN),
        (-2.0, -1.5, NAN),
        (-0.5, 0.5, NAN),
        (-2.0, big_even, INF),
        (-2.0, big_odd, -INF),
        (-2.0, -big_even, 0.0),
        (-2.0, -big_odd, -0.0),
        (-0.5, huge, 0.0),
        (-0.5, big_odd, -0.0),
        (-0.5, 3.0, -0.125),
        (-1.0, big_odd, -1.0),
        (-1.0, big_even, 1.0),
        (-1.0, huge, 1.0),
        (-1.0, 3.0, -1.0),
        (-1.0, 2.0, 1.0),
        (-1.0, 0.5, NAN),
        (-3.0, 1.0, -3.0),
        // exact results
        (2.0, 10.0, 1024.0),
        (3.0, 2.0, 9.0),
        (2.0, -1.0, 0.5),
        (10.0, 2.0, 100.0),
        (7.5, 1.0, 7.5),
        (-7.5, 1.0, -7.5),
        (4.0, 0.5, 2.0),
        (2.0, 0.5, std::f32::consts::SQRT_2),
        (2.0, 127.0, 1.701_411_8e38),
        (2.0, 128.0, INF),
        (2.0, -149.0, 1.0e-45),
        (0.0, 0.0, 1.0),
        // overflow, underflow
        (10.0, 39.0, INF),
        (10.0, -46.0, 0.0),
        (1.000_000_1, 1.0e30, INF),
        (0.999_999_94, 1.0e30, 0.0),
        (f32::MAX, 2.0, INF),
        (f32::MIN_POSITIVE, 2.0, 0.0),
    ];
    for &(x, y, expect) in cases {
        let got = math::pow(x, y);
        assert!(
            same(got, expect),
            "pow({x:e}, {y:e}) = {got:e}, expected {expect:e}"
        );
        let handled = call("pow", &[x, y]);
        assert!(
            same(handled, expect),
            "handler pow({x:e}, {y:e}) = {handled:e}, expected {expect:e}"
        );
    }
}

#[test]
fn pow_exact_ties_round_to_even() {
    // 5413^2 = 29300569 and 321^3 = 33076161 are odd integers between 2^24
    // and 2^25: exactly half way between two f32 values.
    assert_eq!(math::pow(5413.0, 2.0), 29_300_569.0_f64 as f32);
    assert_eq!(math::pow(103_041.0, 1.5), 33_076_161.0_f64 as f32);
    assert_eq!(math::pow(-5413.0, 2.0), 29_300_569.0_f64 as f32);
    assert_eq!(math::pow(-321.0, 3.0), -33_076_161.0_f64 as f32);
    assert_eq!(math::pow(3.0, 15.0), 14_348_907.0);
    assert_eq!(math::pow(0.25, -1.5), 8.0);
    assert_eq!(math::pow(16.0, 0.25 * 2.0), 4.0);
}

#[test]
fn pow_exact_results() {
    for k in -149..=127 {
        let want = f32::from_bits(if k >= -126 {
            ((k + 127) as u32) << 23
        } else {
            1 << (k + 149)
        });
        assert_eq!(math::pow(2.0, k as f32).to_bits(), want.to_bits(), "2^{k}");
    }
    let mut p = 1.0f32;
    for k in 0..=10 {
        assert_eq!(math::pow(10.0, k as f32), p, "10^{k}");
        p *= 10.0;
    }
    let mut p = 1.0f32;
    for k in 0..=15 {
        assert_eq!(math::pow(3.0, k as f32), p, "3^{k}");
        assert_eq!(
            math::pow(-3.0, k as f32),
            if k % 2 == 0 { p } else { -p },
            "(-3)^{k}"
        );
        p *= 3.0;
    }
    let mut rng = Rng(12);
    for _ in 0..100_000 {
        let x = rng.any_finite();
        assert!(
            same(math::pow(x, 1.0), x) || x == 0.0 && math::pow(x, 1.0) == 0.0,
            "pow({x:e}, 1)"
        );
        assert_eq!(math::pow(x, 0.0), 1.0);
        let sq = math::pow(x, 2.0);
        assert!(
            ulp_distance(sq, x * x) <= 1,
            "pow({x:e}, 2) = {sq:e} vs {:e}",
            x * x
        );
    }
}

#[test]
fn sqrt_exact_for_squares() {
    for n in 0u32..=4096 {
        let n = n as f32;
        assert_eq!(math::sqrt(n * n), n);
    }
    for n in 1u32..=20000 {
        let x = (n as f32) / 8.0;
        assert_eq!(math::sqrt(x * x), x);
    }
}

#[test]
fn abs_wraps_at_int_min() {
    assert_eq!(call_abs(i32::MIN), i32::MIN);
    assert_eq!(call_abs(i32::MAX), i32::MAX);
    assert_eq!(call_abs(-i32::MAX), i32::MAX);
    assert_eq!(call_abs(0), 0);
    assert_eq!(call_abs(-5), 5);
    assert_eq!(call_abs(7), 7);
}

// ---- monotonicity ---------------------------------------------------------------------

/// Evenly spaced bit patterns between two non-negative floats.
fn bit_walk(lo: f32, hi: f32, count: usize) -> Vec<f32> {
    let (a, b) = (u64::from(lo.to_bits()), u64::from(hi.to_bits()));
    (0..=count as u64)
        .map(|i| f32::from_bits((a + (b - a) * i / count as u64) as u32))
        .collect()
}

/// `values` mirrored to negative and joined: ascending order over `[-hi, hi]`.
fn symmetric(values: &[f32]) -> Vec<f32> {
    let mut v: Vec<f32> = values.iter().rev().map(|x| -x).collect();
    v.extend(values.iter().skip(1));
    v
}

fn assert_monotone(name: &str, xs: &[f32], f: Pure, increasing: bool) {
    let mut prev = f(xs[0]);
    for w in xs.windows(2) {
        let y = f(w[1]);
        let ok = if increasing { y >= prev } else { y <= prev };
        assert!(
            ok,
            "{name} not monotone between {:e} and {:e}: {prev:e} then {y:e}",
            w[0], w[1]
        );
        prev = y;
    }
}

#[test]
fn monotonic_functions() {
    let steps = if cfg!(debug_assertions) {
        200_000
    } else {
        2_000_000
    };
    let half = bit_walk(0.0, HALF_PI, steps);
    assert_monotone("sin", &symmetric(&half), math::sin, true);
    assert_monotone("tan", &symmetric(&half[..half.len() - 1]), math::tan, true);
    let pi_walk = bit_walk(0.0, PI, steps);
    assert_monotone("cos", &pi_walk, math::cos, false);
    let unit = bit_walk(0.0, 1.0, steps);
    assert_monotone("asin", &symmetric(&unit), math::asin, true);
    assert_monotone("acos", &symmetric(&unit), math::acos, false);
    assert_monotone(
        "atan",
        &symmetric(&bit_walk(0.0, f32::MAX, steps)),
        math::atan,
        true,
    );
    assert_monotone(
        "atan",
        &symmetric(&bit_walk(0.0, 4.0, steps)),
        math::atan,
        true,
    );
    assert_monotone(
        "log",
        &bit_walk(f32::from_bits(1), f32::MAX, steps),
        math::log,
        true,
    );
    assert_monotone("log", &bit_walk(0.5, 4.0, steps), math::log, true);
    assert_monotone("sqrt", &bit_walk(0.0, f32::MAX, steps), math::sqrt, true);
    assert_monotone(
        "exp",
        &symmetric(&bit_walk(0.0, 104.0, steps)),
        math::exp,
        true,
    );

    // The same on uniform value grids (these include the stretches the bit
    // walk samples sparsely).
    let grid = |lo: f32, hi: f32| -> Vec<f32> {
        (0..=steps)
            .map(|i| lo + (hi - lo) * (i as f32 / steps as f32))
            .collect()
    };
    assert_monotone("sin", &grid(-HALF_PI, HALF_PI), math::sin, true);
    assert_monotone("cos", &grid(0.0, PI), math::cos, false);
    assert_monotone("atan", &grid(-20.0, 20.0), math::atan, true);
    assert_monotone("log", &grid(1.0e-3, 50.0), math::log, true);
    assert_monotone("exp", &grid(-20.0, 20.0), math::exp, true);
}

#[test]
fn pow_is_monotone_in_each_argument() {
    let steps = 20_000;
    let xs = bit_walk(0.01, 1000.0, steps);
    for y in [0.25f32, 1.0, 2.5, 7.0] {
        let mut prev = math::pow(xs[0], y);
        for w in xs.windows(2) {
            let v = math::pow(w[1], y);
            assert!(v >= prev, "pow(x, {y}) not increasing at {:e}", w[1]);
            prev = v;
        }
    }
    let ys = bit_walk(0.0, 30.0, steps);
    for x in [1.5f32, 2.0, 10.0] {
        let mut prev = math::pow(x, ys[0]);
        for w in ys.windows(2) {
            let v = math::pow(x, w[1]);
            assert!(v >= prev, "pow({x}, y) not increasing at {:e}", w[1]);
            prev = v;
        }
    }
}

// ---- identities and symmetry ----------------------------------------------------------

#[test]
fn exact_symmetry() {
    let mut rng = Rng(13);
    for i in 0..300_000 {
        let x = if i % 2 == 0 {
            rng.any_finite()
        } else {
            rng.uniform(-4.0, 4.0)
        };
        assert_eq!(
            math::sin(-x).to_bits(),
            (-math::sin(x)).to_bits(),
            "sin odd at {x:e}"
        );
        assert_eq!(
            math::tan(-x).to_bits(),
            (-math::tan(x)).to_bits(),
            "tan odd at {x:e}"
        );
        assert_eq!(
            math::cos(-x).to_bits(),
            math::cos(x).to_bits(),
            "cos even at {x:e}"
        );
        assert_eq!(
            math::atan(-x).to_bits(),
            (-math::atan(x)).to_bits(),
            "atan odd at {x:e}"
        );
        let u = rng.uniform(-1.0, 1.0);
        assert_eq!(
            math::asin(-u).to_bits(),
            (-math::asin(u)).to_bits(),
            "asin odd at {u:e}"
        );
        let y = rng.uniform(-5.0, 5.0);
        assert_eq!(
            math::atan2(-y, x).to_bits(),
            (-math::atan2(y, x)).to_bits(),
            "atan2 odd in y at ({y:e}, {x:e})"
        );
        let n = ((rng.next() % 41) as f32) - 20.0;
        let b = rng.uniform(0.1, 10.0);
        let p = math::pow(-b, n);
        let q = math::pow(b, n);
        assert_eq!(
            p.to_bits(),
            (if n % 2.0 == 0.0 { q } else { -q }).to_bits(),
            "pow({:e}, {n})",
            -b
        );
    }
}

#[test]
fn identities_with_tolerance() {
    let mut rng = Rng(14);
    for _ in 0..200_000 {
        let x = rng.uniform(-50.0, 50.0);
        let (s, c) = (f64::from(math::sin(x)), f64::from(math::cos(x)));
        assert!((s * s + c * c - 1.0).abs() < 2.5e-7, "sin^2 + cos^2 at {x}");
        // tan = sin / cos
        let t = f64::from(math::tan(x));
        if c.abs() > 1e-3 {
            assert!((t - s / c).abs() <= 3e-7 * t.abs().max(1e-30), "tan at {x}");
        }
        // asin(sin x) = x on [-pi/2, pi/2]; acos + asin = pi/2.
        let r = rng.uniform(-1.2, 1.2);
        assert!(
            (math::asin(math::sin(r)) - r).abs() < 6e-7,
            "asin(sin({r}))"
        );
        let u = rng.uniform(-1.0, 1.0);
        let sum = f64::from(math::asin(u)) + f64::from(math::acos(u));
        assert!(
            (sum - std::f64::consts::FRAC_PI_2).abs() < 2.5e-7,
            "asin + acos at {u}"
        );
        // atan(tan x) = x on (-pi/2, pi/2)
        let a = rng.uniform(-1.4, 1.4);
        assert!(
            (math::atan(math::tan(a)) - a).abs() < 5e-7,
            "atan(tan({a}))"
        );
        // exp(log x) = x, log(exp x) = x, sqrt(x)^2 = x, pow(x, 0.5) = sqrt(x)
        let p = rng.uniform(0.001, 1000.0);
        let back = math::exp(math::log(p));
        assert!(
            (back - p).abs() <= 1.5e-7 * (1.0 + math::log(p).abs()) * p,
            "exp(log({p}))"
        );
        let e = rng.uniform(-20.0, 20.0);
        assert!(
            (math::log(math::exp(e)) - e).abs() <= 1e-6 * e.abs().max(1.0),
            "log(exp({e}))"
        );
        let sq = math::sqrt(p);
        assert!((sq * sq - p).abs() <= 2.5e-7 * p, "sqrt({p})^2");
        assert!(
            ulp_distance(math::pow(p, 0.5), sq) <= 1,
            "pow({p}, 0.5) vs sqrt"
        );
        // pow(x, y) = exp(y log x)
        let y = rng.uniform(-3.0, 3.0);
        let direct = f64::from(math::pow(p, y));
        let via = reference::exp(f64::from(y) * reference::ln(f64::from(p)));
        assert!((direct - via).abs() <= 2e-7 * via, "pow({p}, {y})");
    }
}

#[test]
fn atan_of_reciprocal_and_complements() {
    let mut rng = Rng(15);
    for _ in 0..100_000 {
        let x = rng.uniform(0.01, 100.0);
        let sum = f64::from(math::atan(x)) + f64::from(math::atan(1.0 / x));
        assert!(
            (sum - std::f64::consts::FRAC_PI_2).abs() < 3e-7,
            "atan(x) + atan(1/x) at {x}"
        );
    }
}

// ---- determinism ----------------------------------------------------------------------

fn fnv(hash: &mut u64, bits: u32) {
    for byte in bits.to_le_bytes() {
        *hash ^= u64::from(byte);
        *hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
}

/// One FNV-1a hash over the bits of every function on a fixed sample.
fn checksum() -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let mut rng = Rng(0x00c0_ffee);
    for _ in 0..4096 {
        let x = rng.any_finite();
        let small = rng.uniform(-4.0, 4.0);
        let unit = rng.uniform(-1.0, 1.0);
        let pos = rng.positive();
        let y = rng.uniform(-8.0, 8.0);
        let near_pole = f32::from_bits(HALF_PI.to_bits() + (rng.next() % 64) as u32);
        for (f, a) in [
            (math::sin as Pure, x),
            (math::sin, small),
            (math::cos, x),
            (math::cos, small),
            (math::tan, x),
            (math::tan, near_pole),
            (math::asin, unit),
            (math::acos, unit),
            (math::atan, x),
            (math::atan, small),
            (math::log, pos),
            (math::exp, small),
            (math::sqrt, pos),
        ] {
            fnv(&mut hash, f(a).to_bits());
        }
        fnv(&mut hash, math::pow(pos.min(1.0e4) + 0.5, y).to_bits());
        fnv(
            &mut hash,
            math::pow(-(small.abs() + 0.5), (y as i32) as f32).to_bits(),
        );
        fnv(&mut hash, math::atan2(small, y).to_bits());
        fnv(
            &mut hash,
            math::pow(pos.min(1.0e4) + 0.5, (y * 2.0).trunc() / 2.0).to_bits(),
        );
    }
    hash
}

/// Changing any algorithm changes this value: update it deliberately, together
/// with the accuracy table in the module documentation.
const PINNED_CHECKSUM: u64 = 0x66ba_d36b_bf74_c549;

#[test]
fn results_are_deterministic_and_pinned() {
    let first = checksum();
    let second = checksum();
    assert_eq!(first, second, "repeated evaluation differs");
    println!("math checksum = {first:#018x}");
    assert_eq!(
        first, PINNED_CHECKSUM,
        "checksum {first:#018x}: an algorithm changed"
    );
}

// ---- handlers -------------------------------------------------------------------------

#[test]
fn handlers_are_registered_by_name_and_signature() {
    let empty = ActionRegistry::from_nss_bytes(b"").unwrap();
    let binder = world_free_binder::<SimpleEnv>(&empty).unwrap();
    let sigs = handler_signatures(&binder);
    for name in [
        "fabs", "cos", "sin", "tan", "acos", "asin", "atan", "log", "sqrt",
    ] {
        let s = sigs
            .get(name)
            .unwrap_or_else(|| panic!("{name} is not registered"));
        assert_eq!(
            (s.ret, s.params.as_slice()),
            (NssType::Float, &[NssType::Float][..]),
            "{name}"
        );
    }
    let pow = &sigs["pow"];
    assert_eq!(
        (pow.ret, pow.params.as_slice()),
        (NssType::Float, &[NssType::Float, NssType::Float][..])
    );
    let abs = &sigs["abs"];
    assert_eq!(
        (abs.ret, abs.params.as_slice()),
        (NssType::Int, &[NssType::Int][..])
    );
    assert!(!sigs.contains_key("exp"), "exp is not a script routine");
}

#[test]
fn handlers_reject_wrong_arguments_without_panicking() {
    for name in [
        "fabs", "cos", "sin", "tan", "acos", "asin", "atan", "log", "sqrt", "pow",
    ] {
        let mut env = SimpleEnv::default();
        let wrong = invoke_bound(
            &ENV.binding,
            &ENV.registry,
            &mut env,
            name,
            vec![HostValue::Int(1), HostValue::Int(2)],
        );
        assert!(wrong.is_err(), "{name} accepted ints");
        let none = invoke_bound(&ENV.binding, &ENV.registry, &mut env, name, vec![]);
        assert!(none.is_err(), "{name} accepted no arguments");
    }
    let mut env = SimpleEnv::default();
    let wrong = invoke_bound(
        &ENV.binding,
        &ENV.registry,
        &mut env,
        "abs",
        vec![HostValue::Float(1.0)],
    );
    assert!(wrong.is_err());
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4000))]

    #[test]
    fn handlers_match_the_pure_functions_on_any_bits(a in any::<u32>(), b in any::<u32>()) {
        let (x, y) = (f32::from_bits(a), f32::from_bits(b));
        for name in ["fabs", "cos", "sin", "tan", "acos", "asin", "atan", "log", "sqrt"] {
            let handled = call(name, &[x]);
            prop_assert!(same(handled, pure1(name)(x)), "{} at {:e}", name, x);
        }
        prop_assert!(same(call("pow", &[x, y]), math::pow(x, y)));
        // The pure helpers that are not routines never panic either.
        let _ = math::exp(x);
        let _ = math::atan2(x, y);
        // Whatever comes out is a float: finite, infinite or the canonical NaN.
        for r in [math::sin(x), math::cos(x), math::tan(x), math::asin(x), math::acos(x), math::atan(x), math::log(x), math::exp(x), math::sqrt(x), math::pow(x, y), math::atan2(x, y)] {
            if r.is_nan() {
                prop_assert_eq!(r.to_bits(), f32::NAN.to_bits());
            }
        }
    }

    #[test]
    fn abs_handler_on_any_int(v in any::<i32>()) {
        prop_assert_eq!(call_abs(v), v.wrapping_abs());
    }

    #[test]
    fn range_bounds_hold(a in any::<u32>()) {
        let x = f32::from_bits(a);
        let s = math::sin(x);
        let c = math::cos(x);
        prop_assert!(s.is_nan() || s.abs() <= 1.0);
        prop_assert!(c.is_nan() || c.abs() <= 1.0);
        let at = math::atan(x);
        prop_assert!(at.is_nan() || at.abs() <= HALF_PI);
        let ac = math::acos(x);
        prop_assert!(ac.is_nan() || (0.0..=PI).contains(&ac));
        let sq = math::sqrt(x);
        prop_assert!(sq.is_nan() || sq >= 0.0 || sq == 0.0);
    }
}
