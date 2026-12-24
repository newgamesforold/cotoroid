// SPDX-License-Identifier: GPL-3.0-or-later

//! Deterministic software mathematics for the NCS engine actions: `abs`,
//! `fabs`, `sqrt`, `sin`, `cos`, `tan`, `asin`, `acos`, `atan`, `log` and
//! `pow`, plus `atan2` and `exp` for other callers (the vector routines use
//! `atan2`).
//!
//! # Why this exists
//!
//! ADR-0006 bans the platform `libm` in simulation code, because `sin`, `exp`,
//! `powf` and friends return different last bits on different operating
//! systems and library versions. Everything below is built from IEEE basic
//! operations only (`+ - * /`, unary minus, `sqrt`, comparisons, `abs`,
//! `copysign`, `floor`, `trunc`, `to_bits`/`from_bits`, conversions and integer
//! arithmetic). Those are exactly rounded on every conforming platform, Rust
//! never fuses `a * b + c` and never re-associates, so every function returns
//! the same bits on every platform for the same input. No code is ported:
//! the algorithms are textbook (Taylor series, Payne-Hanek reduction, Dekker
//! products, the `atan` halving identity, `2 atanh` for the logarithm), and
//! every constant is either derived by a `const fn` from a rational
//! (`1/n!`, `1/(2k+1)`) or checked by a unit test against an independent
//! big-integer computation of pi, ln 2 and 2/pi (`constants_*` tests).
//!
//! # Method
//!
//! Each `f32` function evaluates in `f64` and rounds once to `f32`. An `f64`
//! result carries a relative error of about 10^-15 or less, which is about
//! 10^-8 of an `f32` ulp, so the returned value is the correctly rounded
//! `f32` except when the exact result lies within that distance of the
//! midpoint between two `f32` values (about one input in 10^7), where it can
//! be the neighbouring value. The error is therefore **below 0.5 ulp plus
//! 10^-6 ulp, never more than 1 ulp**, for the whole finite input range
//! (including subnormal results).
//!
//! Measured (`tests/actions_math.rs`; `cargo test -p cotoroid-ncs --test
//! actions_math -- --nocapture` prints the table): over 2x10^7 stratified
//! inputs per function in a release build (3x10^6 in debug), plus 4x10^5
//! adversarial arguments near multiples of pi/2 for `sin`/`cos`/`tan`, **every
//! result was equal to the correctly rounded `f32` of the `f64` reference**
//! (`max_ulp = 0`) and the largest error was 0.5000000 ulp (7 digits) for
//! all of `sin cos tan asin acos atan atan2 log exp pow sqrt`. That is a
//! measurement, not a proof: the guaranteed bound is the 1 ulp above.
//!
//! * `sin`, `cos`, `tan`: the argument is reduced by an exact Payne-Hanek
//!   reduction for **every** `|x| >= pi/4` (no separate moderate-range
//!   method). The `f32` is an integer mantissa times a power of two, so
//!   `x * 2/pi` is computed in integer arithmetic from a 448-bit table of
//!   2/pi: the quadrant and 128 bits of the fraction are exact, and the
//!   reduced angle `r = f * pi/2` (`|r| <= pi/4`) is formed as a
//!   double-double (`rh + rl`, about 100 bits) with Dekker's exact product.
//!   Cancellation near multiples of pi/2 is thus harmless over the whole
//!   finite `f32` range (up to 3.4e38). The kernels are Taylor series of
//!   `sin`/`cos` on `[-pi/4, pi/4]` (truncation below 10^-20) and
//!   `tan = sin / cos` (or `-cos / sin` in odd quadrants). Odd/even symmetry
//!   is exact: the sign is stripped first and re-applied last.
//! * `atan`: `atan(x) = pi/2 - atan(1/x)` for `|x| > 1`, three applications of
//!   `atan(t) = 2 atan(t / (1 + sqrt(1 + t^2)))`, then a Taylor series on
//!   `|t| <= 0.0985`. `asin(x) = atan(x / sqrt(1 - x^2))` and `acos(x) =
//!   atan(sqrt(1 - x^2) / x)`, written as a ratio of non-negative numbers so
//!   neither loses accuracy near `|x| = 1`; `1 - x^2` is exact in `f64` for an
//!   `f32` `x`. `atan2` uses the same core on `|y|` and `|x|` with the
//!   quadrant restored from the signs.
//! * `log`: `x = 2^k m` with `m` in `[sqrt(1/2), sqrt(2))`, then
//!   `log m = 2 atanh((m-1)/(m+1))` as a series, plus `k ln 2` in two parts.
//! * `exp`: `x = k ln 2 + r` with `|r| <= 0.35`, a Taylor series for `e^r` and an
//!   exact scaling by `2^k`.
//! * `pow`: the C99 special cases are decided first on the `f32` operands.
//!   For an integer or half-integer exponent with `|y| <= 32`, the result is
//!   `|x|^y` (or `sqrt|x|` to the `2y`) by repeated squaring in `f64`, which
//!   is exact whenever the result is representable, so exact results and the
//!   exact ties among them (`pow(5413, 2)`, `pow(103041, 1.5)`) round
//!   correctly (to even); otherwise `exp(y * log |x|)` in `f64`. The `f64`
//!   product `y log x` is at most about 90 in magnitude before the result
//!   overflows, so its absolute error (3e-14 at worst) is a relative error of
//!   the same size in the result, which is the largest error of the module
//!   and still about 10^-6 of an `f32` ulp. For other exponents an exact
//!   result that is a tie between two `f32` values may round to either
//!   neighbour (still within 1 ulp).
//! * `sqrt`: the IEEE correctly rounded `sqrt`.
//!
//! # Edge cases (decision recorded here)
//!
//! The pure functions follow IEEE/C99 and return NaN or an infinity for domain
//! and pole errors; the registered handlers pass the result through unchanged
//! (no abort, no clamping, no `0` substitution). A non-finite value in a script
//! is the script's problem: it is quantised to `0` at the core boundary
//! (ADR-0006, decision 3). Every NaN these functions return, whether created
//! or propagated from an argument, is the canonical positive quiet NaN
//! (`0x7fc00000`), mapped by an integer test on the bits, so the bits depend
//! neither on the platform's default NaN (x86 makes a negative one) nor on
//! what the optimiser does with NaN payloads.
//!
//! | call | result |
//! |---|---|
//! | `sin`/`cos`/`tan` of `+-inf` or NaN | NaN |
//! | `sin(+-0)`, `tan(+-0)`, `asin(+-0)`, `atan(+-0)` | `+-0` (sign kept) |
//! | `cos(+-0) = 1`, `exp(0) = 1`, `log(1) = +0`, `acos(1) = +0` | exact |
//! | `asin(x)`, `acos(x)`, `\|x\| > 1` | NaN |
//! | `atan(+-inf)` | `+-pi/2` (rounded to `f32`) |
//! | `log(+-0)` | `-inf` |
//! | `log(x < 0)`, `log(-inf)` | NaN |
//! | `log(+inf)` | `+inf` |
//! | `exp(x >= 89)` | `+inf` (overflow); `exp(+inf) = +inf` |
//! | `exp(x)` very negative | subnormal then `+0`; `exp(-inf) = +0` |
//! | `sqrt(x < 0)` | NaN; `sqrt(-0) = -0`; `sqrt(+inf) = +inf` |
//! | `abs(i32::MIN)` | `i32::MIN` (two's complement wrap, as the C `abs`) |
//! | `fabs(x)` | `x` with the sign cleared (NaN stays NaN) |
//!
//! `pow(x, y)` (C99 Annex F):
//!
//! * `pow(x, +-0) = 1` for **every** `x`, including NaN and `+-inf`;
//!   `pow(1, y) = 1` for every `y`, including NaN and `+-inf`;
//!   `pow(-1, +-inf) = 1`. Any other NaN operand gives NaN.
//! * `y` is an *integer* when `y = trunc(y)` (every `f32` with `|y| >= 2^23`
//!   is one) and *odd* when it is an integer with `|y| < 2^24` and the low bit
//!   set (every `|y| >= 2^24` is even).
//! * `pow(+-0, y)`: `y < 0` odd integer gives `+-inf` (sign of the base),
//!   any other `y < 0` (including `-inf`) gives `+inf`; `y > 0` odd integer
//!   gives `+-0`, any other `y > 0` (including `+inf`) gives `+0`.
//! * `pow(+inf, y)`: `+0` for `y < 0`, `+inf` for `y > 0`.
//!   `pow(-inf, y)`: `y < 0` odd gives `-0`, other `y < 0` gives `+0`;
//!   `y > 0` odd gives `-inf`, other `y > 0` gives `+inf`.
//! * `pow(x, +-inf)`: `|x| < 1` gives `+0` for `+inf` and `+inf` for `-inf`;
//!   `|x| > 1` the opposite.
//! * Finite `x < 0`: `y` a non-integer gives NaN; `y` an integer gives
//!   `pow(|x|, y)` negated when `y` is odd. This holds for very large `y`
//!   too (`pow(-2, 2^24) = +inf`, `pow(-0.5, 2^30) = +0`, `pow(-2, 3) = -8`).
//! * `pow(0, 0) = 1`, `pow(+-inf, 0) = 1`, `pow(NaN, 0) = 1`.
//! * Overflow gives `+-inf`, underflow gives a subnormal or `+-0`.
//! * Results that are exactly representable (`pow(2, 10) = 1024`,
//!   `pow(3, 2) = 9`, `pow(x, 1) = x`) are exact, because the `f64` result is
//!   within 3e-14 of the value and the final rounding recovers it.
//!
//! `atan2(y, x)` (C99): the signs of the zeros select the half plane
//! (`atan2(+-0, +0) = +-0`, `atan2(+-0, -0) = +-pi`, `atan2(+-0, x < 0) =
//! +-pi`, `atan2(y != 0, +-0) = +-pi/2`); with infinities `atan2(+-inf, +inf)
//! = +-pi/4`, `atan2(+-inf, -inf) = +-3pi/4`, `atan2(+-y, +inf) = +-0` and
//! `atan2(+-y, -inf) = +-pi` for finite `y > 0`; NaN in gives NaN.

use crate::binding::BindError;
use crate::nss::NssType;
use crate::vm::{ActionCall, HostError, HostValue};

use super::{ActionBinder, ActionEnv, add, float_arg, int_arg};

/// The canonical NaN: positive, quiet, empty payload.
const CANONICAL_NAN: u32 = 0x7fc0_0000;

/// Maps every NaN to [`CANONICAL_NAN`] by an integer comparison on the bits,
/// so the optimiser cannot fold it away (it treats NaN payloads as
/// unspecified, and a NaN made by the hardware has a different sign and
/// payload on x86 and ARM).
fn canonical(x: f32) -> f32 {
    if x.to_bits() & 0x7fff_ffff > 0x7f80_0000 {
        f32::from_bits(CANONICAL_NAN)
    } else {
        x
    }
}

// ---------------------------------------------------------------------------
// Constants
// ---------------------------------------------------------------------------

/// The fraction 2/pi = 0.b1 b2 b3 ... in binary, 448 bits, most significant
/// word first (bit `j` has weight `2^-j`). Checked against an independent
/// big-integer computation by `constants_two_over_pi_table`.
const TWO_OVER_PI: [u32; 14] = [
    0xa2f9_836e,
    0x4e44_1529,
    0xfc27_57d1,
    0xf534_ddc0,
    0xdb62_9599,
    0x3c43_9041,
    0xfe51_63ab,
    0xdebb_c561,
    0xb724_6e3a,
    0x424d_d2e0,
    0x0649_2eea,
    0x09d1_921c,
    0xfe1d_eb1c,
    0xb129_a73e,
];

/// pi/2 as an unevaluated sum `PIO2_1 + PIO2_2` (each the next 53 bits,
/// truncated), good to about 2^-106 relative. `constants_pio2` checks it.
const PIO2_1: f64 = f64::from_bits(0x3ff9_21fb_5444_2d18); // 1.5707963267948966
const PIO2_2: f64 = f64::from_bits(0x3c91_a626_3314_5c06); // 6.123233995736765e-17

/// pi as `PI_1 + PI_2` (exact doublings of the pi/2 parts).
const PI_1: f64 = 2.0 * PIO2_1;
const PI_2: f64 = 2.0 * PIO2_2;

/// ln 2 as `LN2_HI + LN2_LO`: `LN2_HI` has only 32 significant bits so that
/// `k * LN2_HI` is exact for `|k| < 2^21`. `constants_ln2` checks it.
const LN2_HI: f64 = f64::from_bits(0x3fe6_2e42_fee0_0000); // 0.693147180369123816...
const LN2_LO: f64 = f64::from_bits(0x3dea_39ef_3579_3c76); // 1.9082149292705877e-10

/// Below this (`pi/4`) the reduction is not needed.
const NO_REDUCTION_BELOW: f32 = std::f32::consts::FRAC_PI_4;

/// `1/n!` for `n <= 22` (exact factorials, one rounded division).
const fn inv_fact(n: u32) -> f64 {
    let mut f = 1.0;
    let mut i = 2;
    while i <= n {
        f *= i as f64;
        i += 1;
    }
    1.0 / f
}

/// Coefficients `c_i` such that `sin r = r + r^3 (c_0 + c_1 z + ...)`,
/// `z = r^2`: `-1/3!, +1/5!, -1/7!, ...` through `1/19!`.
const SIN_C: [f64; 9] = {
    let mut a = [0.0; 9];
    let mut i = 0;
    while i < 9 {
        let c = inv_fact(2 * i as u32 + 3);
        a[i] = if i % 2 == 0 { -c } else { c };
        i += 1;
    }
    a
};

/// `cos r = 1 - z/2 + z^2 (c_0 + c_1 z + ...)`: `+1/4!, -1/6!, ...` through
/// `1/20!`.
const COS_C: [f64; 9] = {
    let mut a = [0.0; 9];
    let mut i = 0;
    while i < 9 {
        let c = inv_fact(2 * i as u32 + 4);
        a[i] = if i % 2 == 0 { c } else { -c };
        i += 1;
    }
    a
};

/// `atan t = t + t z (c_0 + c_1 z + ...)`: `-1/3, +1/5, ..., +1/19`.
const ATAN_C: [f64; 9] = {
    let mut a = [0.0; 9];
    let mut i = 0;
    while i < 9 {
        let c = 1.0 / (2 * i as u32 + 3) as f64;
        a[i] = if i % 2 == 0 { -c } else { c };
        i += 1;
    }
    a
};

/// `log m = 2 s (1 + z (c_0 + c_1 z + ...))`, `s = (m-1)/(m+1)`, `z = s^2`:
/// `1/3, 1/5, ..., 1/25`.
const LOG_C: [f64; 12] = {
    let mut a = [0.0; 12];
    let mut i = 0;
    while i < 12 {
        a[i] = 1.0 / (2 * i as u32 + 3) as f64;
        i += 1;
    }
    a
};

/// `e^r = 1 + r + r^2 (c_0 + c_1 r + ...)`: `1/2!, 1/3!, ..., 1/16!`.
const EXP_C: [f64; 15] = {
    let mut a = [0.0; 15];
    let mut i = 0;
    while i < 15 {
        a[i] = inv_fact(i as u32 + 2);
        i += 1;
    }
    a
};

/// Horner evaluation `c[0] + z (c[1] + z (c[2] + ...))` with plain `*` and `+`
/// (never a fused multiply-add).
fn horner(c: &[f64], z: f64) -> f64 {
    let mut p = 0.0;
    for &k in c.iter().rev() {
        p = p * z + k;
    }
    p
}

/// `2^e` for `-1022 <= e <= 1023`, exactly.
fn pow2(e: i32) -> f64 {
    debug_assert!((-1022..=1023).contains(&e));
    f64::from_bits(((e + 1023) as u64) << 52)
}

// ---------------------------------------------------------------------------
// Double-double helpers
// ---------------------------------------------------------------------------

/// Veltkamp split of `a` into two 26-bit halves.
fn split(a: f64) -> (f64, f64) {
    let c = 134_217_729.0 * a; // 2^27 + 1
    let hi = c - (c - a);
    (hi, a - hi)
}

/// Dekker's exact product: `a * b == p + e` with `p = fl(a * b)`.
fn two_prod(a: f64, b: f64) -> (f64, f64) {
    let p = a * b;
    let (ah, al) = split(a);
    let (bh, bl) = split(b);
    let e = ((ah * bh - p) + ah * bl + al * bh) + al * bl;
    (p, e)
}

// ---------------------------------------------------------------------------
// Payne-Hanek reduction
// ---------------------------------------------------------------------------

/// The quadrant and fraction of `x * 2/pi` for a finite `f32` `x >= pi/4`:
/// `x * 2/pi = quadrant + (+-) magnitude / 2^128 (mod 4)`, the fraction
/// being the signed distance to the nearest integer, at most 1/2.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Reduced {
    quadrant: u32,
    negative: bool,
    magnitude: u128,
}

/// Exact reduction of `x * 2/pi` (see [`Reduced`]). `x` must be a positive
/// normal `f32`.
///
/// `x = m 2^e` with a 24-bit integer `m`. Writing 2/pi = sum of `b_j 2^-j`,
/// the bits with `j <= e - 2` contribute multiples of 4 and vanish modulo 4,
/// so only a 192-bit window of bits `j0 ..= j0 + 191` (`j0 = max(1, e - 1)`)
/// is needed; the bits beyond change the result by less than 2^-166.
fn reduce_frac(x: f32) -> Reduced {
    let bits = x.to_bits();
    let m = u64::from((bits & 0x007f_ffff) | 0x0080_0000);
    let e = (bits >> 23) as i32 - 150; // x = m * 2^e
    let j0 = (e - 1).max(1) as usize;

    // The window, least significant word first (word 0 holds bits
    // j0+160 ..= j0+191, word 5 holds j0 ..= j0+31).
    let first_bit = j0 - 1; // 0-based index of bit j0
    let word = first_bit / 32;
    let shift = (first_bit % 32) as u32;
    let mut window = [0u32; 6];
    for (i, w) in window.iter_mut().enumerate() {
        let pair = (u64::from(TWO_OVER_PI[word + i]) << 32) | u64::from(TWO_OVER_PI[word + i + 1]);
        *w = ((pair << shift) >> 32) as u32;
    }
    window.reverse();

    // P = m * window (216 bits) as a 256-bit number in two halves.
    let mut prod = [0u32; 8];
    let mut carry = 0u64;
    for (i, &w) in window.iter().enumerate() {
        let t = u64::from(w) * m + carry;
        prod[i] = t as u32;
        carry = t >> 32;
    }
    prod[6] = carry as u32;
    let lo = u128::from(prod[0])
        | (u128::from(prod[1]) << 32)
        | (u128::from(prod[2]) << 64)
        | (u128::from(prod[3]) << 96);
    let hi = u128::from(prod[4])
        | (u128::from(prod[5]) << 32)
        | (u128::from(prod[6]) << 64)
        | (u128::from(prod[7]) << 96);

    // x * 2/pi = P / 2^sh with sh in [190, 216].
    let sh = (j0 as i32 + 191 - e) as u32;
    let s = sh - 128; // 62 ..= 88
    let int_part = ((hi >> s) & 3) as u32;
    let frac = (lo >> s) | (hi << (128 - s)); // bits sh-128 .. sh-1, i.e. the fraction

    if frac >= 1u128 << 127 {
        Reduced {
            quadrant: (int_part + 1) & 3,
            negative: true,
            magnitude: frac.wrapping_neg(),
        }
    } else {
        Reduced {
            quadrant: int_part,
            negative: false,
            magnitude: frac,
        }
    }
}

/// `x` (positive, finite) as `(quadrant, rh, rl)` with
/// `x = quadrant * pi/2 + rh + rl` modulo `2 pi`, `|rh| <= pi/4`,
/// `|rl| <= 2^-53 |rh|`.
fn reduce(x: f32) -> (u32, f64, f64) {
    if x < NO_REDUCTION_BELOW {
        return (0, f64::from(x), 0.0);
    }
    let red = reduce_frac(x);
    if red.magnitude == 0 {
        return (red.quadrant, 0.0, 0.0);
    }
    // magnitude / 2^128 as two 53-bit pieces fh + fl.
    let lz = red.magnitude.leading_zeros();
    let norm = red.magnitude << lz;
    let fh = ((norm >> 75) as u64) as f64 * pow2(-53 - lz as i32);
    let fl = (((norm >> 22) & ((1u128 << 53) - 1)) as u64) as f64 * pow2(-106 - lz as i32);
    // (fh + fl) * (PIO2_1 + PIO2_2) as a double-double.
    let (ph, pl) = two_prod(fh, PIO2_1);
    let rest = pl + (fh * PIO2_2 + fl * PIO2_1);
    let rh = ph + rest;
    let rl = rest - (rh - ph);
    if red.negative {
        (red.quadrant, -rh, -rl)
    } else {
        (red.quadrant, rh, rl)
    }
}

// ---------------------------------------------------------------------------
// sin / cos / tan
// ---------------------------------------------------------------------------

/// `sin r` for `|r| <= 0.8` in `f64`.
fn sin_kernel(r: f64) -> f64 {
    let z = r * r;
    r + r * z * horner(&SIN_C, z)
}

/// `cos r` for `|r| <= 0.8` in `f64`.
fn cos_kernel(r: f64) -> f64 {
    let z = r * r;
    (1.0 - 0.5 * z) + z * z * horner(&COS_C, z)
}

/// `sin` and `cos` of the sign-stripped `x` in `f64`, as `(sin, cos)`.
fn sin_cos_f64(ax: f32) -> (f64, f64) {
    let (q, rh, rl) = reduce(ax);
    let s = sin_kernel(rh);
    let c = cos_kernel(rh);
    // sin(rh + rl) = sin rh + rl cos rh, cos(rh + rl) = cos rh - rl sin rh.
    let sr = s + rl * c;
    let cr = c - rl * s;
    match q & 3 {
        0 => (sr, cr),
        1 => (cr, -sr),
        2 => (-sr, -cr),
        _ => (-cr, sr),
    }
}

/// Sine of `x` radians.
///
/// Exact at `+-0` (sign kept), odd (`sin(-x) == -sin(x)` bit for bit), NaN for
/// NaN and `+-inf`. Below 0.5 ulp + 1e-6 ulp over the whole finite range.
#[must_use]
pub fn sin(x: f32) -> f32 {
    canonical(sin_raw(x))
}

fn sin_raw(x: f32) -> f32 {
    if !x.is_finite() {
        return f32::NAN;
    }
    if x == 0.0 {
        return x;
    }
    let (s, _) = sin_cos_f64(x.abs());
    (if x < 0.0 { -s } else { s }) as f32
}

/// Cosine of `x` radians.
///
/// `cos(+-0) = 1`, even (`cos(-x) == cos(x)` bit for bit), NaN for NaN and
/// `+-inf`.
#[must_use]
pub fn cos(x: f32) -> f32 {
    canonical(cos_raw(x))
}

fn cos_raw(x: f32) -> f32 {
    if !x.is_finite() {
        return f32::NAN;
    }
    let (_, c) = sin_cos_f64(x.abs());
    c as f32
}

/// Tangent of `x` radians.
///
/// Exact at `+-0` (sign kept), odd, NaN for NaN and `+-inf`. The nearest
/// `f32` to a pole of `tan` gives a large finite value (`tan(FRAC_PI_2)` is
/// about `-2.3e7`; no `f32` above pi/4 is closer than about 2.5e-9 rad to a
/// multiple of pi/2, so the magnitude never exceeds about `4e8`, and it is
/// never infinite).
#[must_use]
pub fn tan(x: f32) -> f32 {
    canonical(tan_raw(x))
}

fn tan_raw(x: f32) -> f32 {
    if !x.is_finite() {
        return f32::NAN;
    }
    if x == 0.0 {
        return x;
    }
    let (s, c) = sin_cos_f64(x.abs());
    let t = s / c;
    (if x < 0.0 { -t } else { t }) as f32
}

// ---------------------------------------------------------------------------
// atan / asin / acos / atan2
// ---------------------------------------------------------------------------

/// `atan t` for `0 <= t <= 1` in `f64`.
fn atan_unit(t: f64) -> f64 {
    let mut t = t;
    for _ in 0..3 {
        t /= 1.0 + (1.0 + t * t).sqrt();
    }
    let z = t * t;
    8.0 * (t + t * z * horner(&ATAN_C, z))
}

/// The angle of the point `(den, num)` for `num, den >= 0` (not both zero
/// unless the answer is 0), in `[0, pi/2]`, in `f64`.
fn atan_ratio(num: f64, den: f64) -> f64 {
    if num <= den {
        if den == 0.0 {
            return 0.0; // num == den == 0
        }
        atan_unit(num / den)
    } else {
        (PIO2_1 - atan_unit(den / num)) + PIO2_2
    }
}

/// `pi - a` in `f64` for `a` in `[0, pi/2]`.
fn pi_minus(a: f64) -> f64 {
    (PI_1 - a) + PI_2
}

/// Arc tangent, radians, in `[-pi/2, pi/2]`. Exact at `+-0`, odd,
/// `atan(+-inf) = +-pi/2` (rounded), NaN for NaN.
#[must_use]
pub fn atan(x: f32) -> f32 {
    canonical(atan_raw(x))
}

fn atan_raw(x: f32) -> f32 {
    if x.is_nan() {
        return f32::NAN;
    }
    atan_ratio(f64::from(x.abs()), 1.0).copysign(f64::from(x)) as f32
}

/// `sqrt(1 - ax^2)` for `0 <= ax <= 1`, with `1 - ax^2` exact.
fn complement(ax: f64) -> f64 {
    ((1.0 - ax) * (1.0 + ax)).sqrt()
}

/// Arc sine, radians, in `[-pi/2, pi/2]`; NaN for `|x| > 1` or NaN. Exact at
/// `+-0`, odd, `asin(+-1) = +-pi/2` (rounded).
#[must_use]
pub fn asin(x: f32) -> f32 {
    canonical(asin_raw(x))
}

fn asin_raw(x: f32) -> f32 {
    if x.is_nan() || x.abs() > 1.0 {
        return f32::NAN;
    }
    let ax = f64::from(x.abs());
    atan_ratio(ax, complement(ax)).copysign(f64::from(x)) as f32
}

/// Arc cosine, radians, in `[0, pi]`; NaN for `|x| > 1` or NaN.
/// `acos(1) = +0`, `acos(-1) = pi` (rounded), `acos(+-0) = pi/2` (rounded).
#[must_use]
pub fn acos(x: f32) -> f32 {
    canonical(acos_raw(x))
}

fn acos_raw(x: f32) -> f32 {
    if x.is_nan() || x.abs() > 1.0 {
        return f32::NAN;
    }
    let ax = f64::from(x.abs());
    let a = atan_ratio(complement(ax), ax);
    (if x < 0.0 { pi_minus(a) } else { a }) as f32
}

/// Four-quadrant arc tangent of `y / x`, radians, in `[-pi, pi]`
/// (C99 `atan2`, special cases in the module documentation). NaN if either
/// operand is NaN.
#[must_use]
pub fn atan2(y: f32, x: f32) -> f32 {
    canonical(atan2_raw(y, x))
}

fn atan2_raw(y: f32, x: f32) -> f32 {
    if x.is_nan() || y.is_nan() {
        return f32::NAN;
    }
    let ay = f64::from(y.abs());
    let ax = f64::from(x.abs());
    let a = if ay.is_infinite() && ax.is_infinite() {
        0.25 * PI_1 + 0.25 * PI_2
    } else {
        atan_ratio(ay, ax)
    };
    let r = if x.is_sign_negative() { pi_minus(a) } else { a };
    r.copysign(f64::from(y)) as f32
}

// ---------------------------------------------------------------------------
// exp / log / pow
// ---------------------------------------------------------------------------

/// `e^x` in `f64` for `|x| <= 700` (larger magnitudes give `inf` / `0`, which
/// is also what the `f32` result is). Relative error about 3e-16.
fn exp_f64(x: f64) -> f64 {
    if x > 700.0 {
        return f64::INFINITY;
    }
    if x < -700.0 {
        return 0.0;
    }
    let k = (x * std::f64::consts::LOG2_E + 0.5).floor();
    let r = (x - k * LN2_HI) - k * LN2_LO;
    let p = 1.0 + r + r * r * horner(&EXP_C, r);
    p * pow2(k as i32)
}

/// `ln x` in `f64` for a positive finite normal `x`. Relative error about
/// 3e-16 (absolute near `x = 1` too, since `m - 1` is exact for `f32`-derived
/// arguments).
fn log_f64(x: f64) -> f64 {
    let bits = x.to_bits();
    let mut k = ((bits >> 52) & 0x7ff) as i32 - 1023;
    let mut m = f64::from_bits((bits & 0x000f_ffff_ffff_ffff) | 0x3ff0_0000_0000_0000);
    if m > std::f64::consts::SQRT_2 {
        m *= 0.5;
        k += 1;
    }
    let s = (m - 1.0) / (m + 1.0);
    let z = s * s;
    let log_m = 2.0 * s + 2.0 * s * z * horner(&LOG_C, z);
    let kf = f64::from(k);
    kf * LN2_HI + (kf * LN2_LO + log_m)
}

/// `e` to the power `x`. `exp(0) = 1`; `+inf` for `x >= 89`; subnormal then
/// `+0` for very negative `x`; `exp(+inf) = +inf`, `exp(-inf) = +0`; NaN for
/// NaN.
#[must_use]
pub fn exp(x: f32) -> f32 {
    canonical(exp_raw(x))
}

fn exp_raw(x: f32) -> f32 {
    if x.is_nan() {
        return f32::NAN;
    }
    exp_f64(f64::from(x)) as f32
}

/// Natural logarithm. `log(1) = +0`, `log(+-0) = -inf`, NaN for `x < 0`,
/// `log(+inf) = +inf`.
#[must_use]
pub fn log(x: f32) -> f32 {
    canonical(log_raw(x))
}

fn log_raw(x: f32) -> f32 {
    if x.is_nan() || x < 0.0 {
        return f32::NAN;
    }
    if x == 0.0 {
        return f32::NEG_INFINITY;
    }
    if x.is_infinite() {
        return x;
    }
    log_f64(f64::from(x)) as f32
}

/// Whether `y` (finite) is an integer, and whether it is an odd one.
fn integer_parity(y: f32) -> (bool, bool) {
    if y.abs() >= 16_777_216.0 {
        return (true, false); // every f32 >= 2^24 is an even integer
    }
    if y.trunc() != y {
        return (false, false);
    }
    (true, (y.abs() as i32) & 1 == 1)
}

/// `x` to the power `y` with the C99 special cases (module documentation).
#[must_use]
pub fn pow(x: f32, y: f32) -> f32 {
    canonical(pow_raw(x, y))
}

fn pow_raw(x: f32, y: f32) -> f32 {
    if y == 0.0 || x == 1.0 {
        return 1.0;
    }
    if x.is_nan() || y.is_nan() {
        return f32::NAN;
    }
    let ax = x.abs();
    if y.is_infinite() {
        if ax == 1.0 {
            return 1.0;
        }
        return if (ax < 1.0) == (y > 0.0) {
            0.0
        } else {
            f32::INFINITY
        };
    }
    let (is_int, odd) = integer_parity(y);
    let negative = x.is_sign_negative() && odd;
    if x == 0.0 || x.is_infinite() {
        // Zero or infinite base: the result is 0 or inf, never NaN.
        let zero_result = (x == 0.0) == (y > 0.0);
        let magnitude = if zero_result { 0.0 } else { f32::INFINITY };
        return if negative { -magnitude } else { magnitude };
    }
    if x < 0.0 && !is_int {
        return f32::NAN;
    }
    let r = if y.abs() <= SMALL_POWER_LIMIT && (2.0 * y).trunc() == 2.0 * y {
        // An integer or half-integer exponent: repeated squaring is exact
        // whenever the result is representable, so exact results (and the
        // exact ties among them) are rounded correctly.
        let (base, n) = if is_int {
            (f64::from(ax), y.abs() as u32)
        } else {
            (f64::from(ax).sqrt(), (2.0 * y.abs()) as u32)
        };
        let p = power_u32(base, n);
        (if y < 0.0 { 1.0 / p } else { p }) as f32
    } else {
        exp_f64(f64::from(y) * log_f64(f64::from(ax))) as f32
    };
    if negative { -r } else { r }
}

/// Integer and half-integer exponents up to this magnitude use repeated
/// squaring in `pow`.
const SMALL_POWER_LIMIT: f32 = 32.0;

/// `base^n` by square-and-multiply in `f64`.
fn power_u32(base: f64, mut n: u32) -> f64 {
    let mut acc = 1.0;
    let mut square = base;
    while n > 0 {
        if n & 1 == 1 {
            acc *= square;
        }
        n >>= 1;
        if n > 0 {
            square *= square;
        }
    }
    acc
}

/// Square root, correctly rounded (IEEE). NaN for `x < 0` or NaN;
/// `sqrt(-0) = -0`.
#[must_use]
pub fn sqrt(x: f32) -> f32 {
    canonical(sqrt_raw(x))
}

fn sqrt_raw(x: f32) -> f32 {
    if x.is_nan() || x < 0.0 {
        return f32::NAN;
    }
    x.sqrt()
}

/// Absolute value (the sign bit cleared; a NaN becomes the canonical NaN).
#[must_use]
pub fn fabs(x: f32) -> f32 {
    canonical(x.abs())
}

// ---------------------------------------------------------------------------
// Handlers
// ---------------------------------------------------------------------------

macro_rules! unary_float {
    ($handler:ident, $function:ident) => {
        fn $handler<S: ActionEnv>(_: &mut S, call: ActionCall<'_>) -> Result<HostValue, HostError> {
            Ok(HostValue::Float($function(float_arg(&call, 0)?)))
        }
    };
}

unary_float!(h_fabs, fabs);
unary_float!(h_cos, cos);
unary_float!(h_sin, sin);
unary_float!(h_tan, tan);
unary_float!(h_acos, acos);
unary_float!(h_asin, asin);
unary_float!(h_atan, atan);
unary_float!(h_log, log);
unary_float!(h_sqrt, sqrt);

fn h_pow<S: ActionEnv>(_: &mut S, call: ActionCall<'_>) -> Result<HostValue, HostError> {
    Ok(HostValue::Float(pow(
        float_arg(&call, 0)?,
        float_arg(&call, 1)?,
    )))
}

/// `abs(i32::MIN)` wraps to `i32::MIN` (two's complement), as the C `abs` the
/// original used does in practice.
fn h_abs<S: ActionEnv>(_: &mut S, call: ActionCall<'_>) -> Result<HostValue, HostError> {
    Ok(HostValue::Int(int_arg(&call, 0)?.wrapping_abs()))
}

pub(super) fn register<S: ActionEnv>(binder: &mut ActionBinder<S>) -> Result<(), BindError> {
    let f = NssType::Float;
    add(binder, "fabs", f, &[f], h_fabs::<S>)?;
    add(binder, "cos", f, &[f], h_cos::<S>)?;
    add(binder, "sin", f, &[f], h_sin::<S>)?;
    add(binder, "tan", f, &[f], h_tan::<S>)?;
    add(binder, "acos", f, &[f], h_acos::<S>)?;
    add(binder, "asin", f, &[f], h_asin::<S>)?;
    add(binder, "atan", f, &[f], h_atan::<S>)?;
    add(binder, "log", f, &[f], h_log::<S>)?;
    add(binder, "pow", f, &[f, f], h_pow::<S>)?;
    add(binder, "sqrt", f, &[f], h_sqrt::<S>)?;
    add(binder, "abs", NssType::Int, &[NssType::Int], h_abs::<S>)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    //! Constants are proven against an independent big-integer computation of
    //! pi, ln 2 and 2/pi (Machin's formula, `2 atanh(1/3)` and long division),
    //! and the Payne-Hanek reduction against a plain big-integer product.

    use super::*;
    use std::cmp::Ordering;

    const LIMBS: usize = 48; // 1536 bits
    const M: usize = 640; // fraction bits of the fixed-point numbers

    #[derive(Clone, Copy, PartialEq, Eq)]
    struct Big([u32; LIMBS]);

    impl Big {
        fn zero() -> Self {
            Self([0; LIMBS])
        }
        fn pow2(bit: usize) -> Self {
            let mut b = Self::zero();
            b.0[bit / 32] = 1 << (bit % 32);
            b
        }
        fn add(&mut self, o: &Self) {
            let mut c = 0u64;
            for i in 0..LIMBS {
                let s = u64::from(self.0[i]) + u64::from(o.0[i]) + c;
                self.0[i] = s as u32;
                c = s >> 32;
            }
            assert_eq!(c, 0, "overflow");
        }
        fn sub(&mut self, o: &Self) {
            let mut borrow = 0i64;
            for i in 0..LIMBS {
                let d = i64::from(self.0[i]) - i64::from(o.0[i]) - borrow;
                if d < 0 {
                    self.0[i] = (d + (1i64 << 32)) as u32;
                    borrow = 1;
                } else {
                    self.0[i] = d as u32;
                    borrow = 0;
                }
            }
            assert_eq!(borrow, 0, "underflow");
        }
        fn div_small(&mut self, d: u32) {
            let mut r = 0u64;
            for i in (0..LIMBS).rev() {
                let cur = (r << 32) | u64::from(self.0[i]);
                self.0[i] = (cur / u64::from(d)) as u32;
                r = cur % u64::from(d);
            }
        }
        fn mul_small(&mut self, m: u64) {
            // m up to 2^32
            let mut c = 0u128;
            for i in 0..LIMBS {
                let p = u128::from(self.0[i]) * u128::from(m) + c;
                self.0[i] = p as u32;
                c = p >> 32;
            }
            assert_eq!(c, 0, "overflow");
        }
        fn is_zero(&self) -> bool {
            self.0.iter().all(|&x| x == 0)
        }
        fn cmp(&self, o: &Self) -> Ordering {
            for i in (0..LIMBS).rev() {
                if self.0[i] != o.0[i] {
                    return self.0[i].cmp(&o.0[i]);
                }
            }
            Ordering::Equal
        }
        fn shl1(&mut self) {
            let mut c = 0u32;
            for w in &mut self.0 {
                let n = *w >> 31;
                *w = (*w << 1) | c;
                c = n;
            }
            assert_eq!(c, 0, "overflow");
        }
        fn shr(&self, n: usize) -> Self {
            let mut out = Self::zero();
            for i in 0..LIMBS * 32 - n {
                if self.bit(i + n) {
                    out.0[i / 32] |= 1 << (i % 32);
                }
            }
            out
        }
        fn bit(&self, i: usize) -> bool {
            (self.0[i / 32] >> (i % 32)) & 1 == 1
        }
        fn msb(&self) -> usize {
            for i in (0..LIMBS).rev() {
                if self.0[i] != 0 {
                    return i * 32 + 31 - self.0[i].leading_zeros() as usize;
                }
            }
            panic!("zero has no msb");
        }
        /// The bits `hi, hi-1, ..., hi-count+1` as an integer (`count <= 128`).
        fn bits_at(&self, hi: usize, count: usize) -> u128 {
            let mut v = 0u128;
            for k in 0..count {
                v = (v << 1) | u128::from(self.bit(hi - k));
            }
            v
        }
        /// The exact value of a positive normal `f64`, as a fixed-point number.
        fn from_f64(f: f64) -> Self {
            assert!(f.is_finite() && f > 0.0);
            let bits = f.to_bits();
            let exp = ((bits >> 52) & 0x7ff) as i32;
            assert!(exp != 0, "no subnormals here");
            let mant = (bits & ((1 << 52) - 1)) | (1 << 52);
            let shift = exp - 1075 + M as i32; // value = mant * 2^(exp-1075), scaled by 2^M
            assert!(shift >= 0);
            let mut out = Self::zero();
            for k in 0..53 {
                if (mant >> k) & 1 == 1 {
                    let pos = k + shift as usize;
                    out.0[pos / 32] |= 1 << (pos % 32);
                }
            }
            out
        }
    }

    fn atan_inv(n: u32) -> Big {
        let mut sum = Big::zero();
        let mut term = Big::pow2(M);
        term.div_small(n);
        let mut k = 0u32;
        while !term.is_zero() {
            let mut t = term;
            t.div_small(2 * k + 1);
            if k.is_multiple_of(2) {
                sum.add(&t);
            } else {
                sum.sub(&t);
            }
            term.div_small(n * n);
            k += 1;
        }
        sum
    }

    /// pi scaled by 2^M (Machin: 16 atan(1/5) - 4 atan(1/239)).
    fn pi_big() -> Big {
        let mut a = atan_inv(5);
        a.mul_small(16);
        let mut b = atan_inv(239);
        b.mul_small(4);
        a.sub(&b);
        a
    }

    /// ln 2 scaled by 2^M (2 atanh(1/3)).
    fn ln2_big() -> Big {
        let mut sum = Big::zero();
        let mut term = Big::pow2(M);
        term.div_small(3);
        let mut k = 0u32;
        while !term.is_zero() {
            let mut t = term;
            t.div_small(2 * k + 1);
            sum.add(&t);
            term.div_small(9);
            k += 1;
        }
        sum.mul_small(2);
        sum
    }

    /// `floor(2^nbits * 2 / pi)` by binary long division.
    fn two_over_pi_big(nbits: usize) -> Big {
        let d = pi_big();
        let top = nbits + 1 + M; // numerator is 2^top
        let mut r = Big::zero();
        let mut q = Big::zero();
        for i in (0..=top).rev() {
            r.shl1();
            if i == top {
                r.0[0] |= 1;
            }
            if r.cmp(&d) != Ordering::Less {
                r.sub(&d);
                q.0[i / 32] |= 1 << (i % 32);
            }
        }
        q
    }

    #[test]
    fn constants_two_over_pi_table() {
        let q = two_over_pi_big(448);
        assert_eq!(
            q.msb(),
            447,
            "2/pi >= 1/2, so the 448-bit integer has bit 447"
        );
        for (w, &word) in TWO_OVER_PI.iter().enumerate() {
            let expect = q.bits_at(447 - 32 * w, 32) as u32;
            assert_eq!(word, expect, "TWO_OVER_PI[{w}]");
        }
    }

    #[test]
    fn constants_pio2() {
        let half_pi = pi_big().shr(1);
        let p1 = Big::from_f64(PIO2_1);
        let p2 = Big::from_f64(PIO2_2);
        // PIO2_1 is the top 53 bits (truncated).
        let mut d1 = half_pi;
        d1.sub(&p1);
        assert!(
            d1.cmp(&Big::pow2(M - 52)) == Ordering::Less,
            "PIO2_1 is not within an ulp"
        );
        // PIO2_1 + PIO2_2 is within 2^-105 of pi/2.
        let mut sum = p1;
        sum.add(&p2);
        let mut d = half_pi;
        d.sub(&sum);
        assert!(
            d.cmp(&Big::pow2(M - 105)) == Ordering::Less,
            "PIO2_1 + PIO2_2 off"
        );
        // PI_1 + PI_2 are exact doublings.
        assert_eq!(PI_1, 2.0 * PIO2_1);
        assert_eq!(PI_2, 2.0 * PIO2_2);
    }

    #[test]
    fn constants_ln2() {
        let ln2 = ln2_big();
        let hi = Big::from_f64(LN2_HI);
        let lo = Big::from_f64(LN2_LO);
        assert_eq!(
            LN2_HI.to_bits() & ((1 << 21) - 1),
            0,
            "LN2_HI has more than 32 bits"
        );
        let mut sum = hi;
        sum.add(&lo);
        let mut d = ln2;
        d.sub(&sum);
        assert!(
            d.cmp(&Big::pow2(M - 85)) == Ordering::Less,
            "LN2_HI + LN2_LO off"
        );
    }

    /// The reduction equals a plain product `m * floor(2^640 * 2/pi)`.
    #[test]
    fn reduce_frac_matches_bigint() {
        let t = two_over_pi_big(M);
        let mut xs: Vec<f32> = vec![
            std::f32::consts::FRAC_PI_4,
            0.8,
            1.0,
            std::f32::consts::FRAC_PI_2,
            std::f32::consts::PI,
            100.0,
            1.0e10,
            1.0e22,
            1.0e30,
            f32::MAX,
            f32::from_bits(0x7f00_0000),
            f32::from_bits(0x7e80_0001),
        ];
        // A deterministic stride through the whole positive normal range.
        let mut bits = 0x3f49_0fdb_u32;
        while bits < 0x7f7f_ffff {
            xs.push(f32::from_bits(bits));
            bits += 2_751_319;
        }
        for x in xs {
            let r = reduce_frac(x);
            let bits = x.to_bits();
            let m = u64::from((bits & 0x007f_ffff) | 0x0080_0000);
            let e = (bits >> 23) as i32 - 150;
            let mut v = t;
            v.mul_small(m);
            // x * 2/pi = v / 2^(M - e)
            let sh = (M as i32 - e) as usize;
            let q = u32::from(v.bit(sh)) | (u32::from(v.bit(sh + 1)) << 1);
            let frac = v.bits_at(sh - 1, 128);
            let (eq, eneg, emag) = if frac >= 1u128 << 127 {
                ((q + 1) & 3, true, frac.wrapping_neg())
            } else {
                (q, false, frac)
            };
            assert_eq!((r.quadrant, r.negative), (eq, eneg), "x = {x:e}");
            let diff = r.magnitude.abs_diff(emag);
            assert!(diff <= 2, "x = {x:e}: magnitude differs by {diff}");
            // The fraction is never tiny enough to endanger the double-double.
            assert!(
                r.magnitude.leading_zeros() < 40,
                "x = {x:e}: fraction too small"
            );
        }
    }

    /// The smallest `|f|` over every finite `f32 >= pi/4` (1.5e9 inputs; about
    /// a second per core in release, minutes in debug). Run with `cargo test -p
    /// cotoroid-ncs --release --lib -- --ignored --nocapture exhaustive`.
    /// Result: x = 7.729179e28 (bits 0x6f79be45), 29 leading zero bits, so
    /// the reduced angle keeps at least 99 significant bits.
    #[test]
    #[ignore = "exhaustive scan of 1.5e9 inputs"]
    fn exhaustive_min_reduced_fraction() {
        let first = std::f32::consts::FRAC_PI_4.to_bits();
        let last = f32::MAX.to_bits();
        let threads = std::thread::available_parallelism().map_or(4, std::num::NonZero::get) as u32;
        let span = (last - first + 1).div_ceil(threads);
        let mut best = (u128::MAX, 0u32);
        std::thread::scope(|s| {
            let handles: Vec<_> = (0..threads)
                .map(|t| {
                    s.spawn(move || {
                        let lo = first + t * span;
                        let hi = (lo + span - 1).min(last);
                        let mut best = (u128::MAX, 0u32);
                        for bits in lo..=hi {
                            let mag = reduce_frac(f32::from_bits(bits)).magnitude;
                            if mag < best.0 {
                                best = (mag, bits);
                            }
                        }
                        best
                    })
                })
                .collect();
            for h in handles {
                let b = h.join().unwrap();
                if b.0 < best.0 {
                    best = b;
                }
            }
        });
        println!(
            "min |f| = {:#x} / 2^128 at x = {:e} (bits {:#010x}); leading zeros of the 128-bit fraction: {}",
            best.0,
            f32::from_bits(best.1),
            best.1,
            best.0.leading_zeros()
        );
        assert_eq!((best.1, best.0.leading_zeros()), (0x6f79_be45, 29));
    }

    #[test]
    fn coefficients_and_horner() {
        assert_eq!(sin_kernel(0.0), 0.0);
        assert_eq!(cos_kernel(0.0), 1.0);
        assert_eq!(horner(&[1.0, 2.0, 3.0], 2.0), 17.0);
        assert_eq!(inv_fact(5), 1.0 / 120.0);
        assert_eq!(SIN_C[0], -1.0 / 6.0);
        assert_eq!(COS_C[0], 1.0 / 24.0);
        assert_eq!(EXP_C[0], 0.5);
        assert_eq!(ATAN_C[0], -1.0 / 3.0);
        assert_eq!(LOG_C[0], 1.0 / 3.0);
    }

    /// `p + e` equals the exact product, checked in 128-bit integers: the
    /// operands are integers scaled by 2^-60.
    #[test]
    fn dekker_product_is_exact() {
        let scale = pow2(-60);
        let back = pow2(120);
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        for _ in 0..2000 {
            let mut next = || {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                state >> 11 // 53 bits
            };
            let (ia, ib) = (next(), next());
            let (a, b) = (ia as f64 * scale, ib as f64 * scale);
            let (p, e) = two_prod(a, b);
            assert_eq!(p, a * b);
            let exact = u128::from(ia) * u128::from(ib);
            let sum = (p * back) as u128 as i128 + (e * back) as i128;
            assert_eq!(sum, exact as i128, "a = {a}, b = {b}");
        }
    }
}
