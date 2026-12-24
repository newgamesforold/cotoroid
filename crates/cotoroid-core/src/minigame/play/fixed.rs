// SPDX-License-Identifier: GPL-3.0-or-later

//! Fixed-point arithmetic for the real minigames (ADR-0049 decisions 4, 5).
//!
//! Units: a `Micro` is an `i64` holding `10^-6` of a float quantity;
//! positions, radii and box bounds are millimetres (1 unit = 1000 mm); time
//! is microseconds; rotations are Q30 quaternions `[x, y, z, w]` with
//! `1.0 = 1 << 30`. Every division rounds half to even. Nothing here panics:
//! products run in `i128` and results saturate.
//!
//! The only floating-point code is the quantisation boundary:
//! [`micro_from_f32`], [`micro_to_f32`] and [`mm_from_unit_f32`].

use crate::angle::{UNIT_VECTOR_SCALE, unit_vector};
use crate::geometry::round_half_even_saturating;
use cotoroid_protocol::Facing;

/// One unit of a `Micro` value is `1 / MICRO` of the quantity.
pub const MICRO: i64 = 1_000_000;
/// `1.0` in a Q30 quaternion component.
pub const Q30_ONE: i32 = 1 << 30;

/// `num / den` rounded half to even; a zero `den` gives 0.
#[must_use]
pub fn div_round_half_even(num: i128, den: i128) -> i128 {
    if den == 0 {
        return 0;
    }
    let (num, den) = if den < 0 {
        (num.saturating_neg(), den.saturating_neg())
    } else {
        (num, den)
    };
    let q = num.div_euclid(den);
    let r = num.rem_euclid(den);
    // `r` is in [0, den); compare 2r with den without overflow.
    let up = match r.checked_mul(2) {
        Some(t) => t > den || (t == den && q % 2 != 0),
        None => true,
    };
    if up { q.saturating_add(1) } else { q }
}

fn sat(v: i128) -> i64 {
    i64::try_from(v).unwrap_or(if v < 0 { i64::MIN } else { i64::MAX })
}

/// `a * b / MICRO`, half to even, saturating.
#[must_use]
pub fn mul_micro(a: i64, b: i64) -> i64 {
    sat(div_round_half_even(
        i128::from(a) * i128::from(b),
        i128::from(MICRO),
    ))
}

/// `a * MICRO / b`, half to even, saturating; a zero `b` gives 0.
#[must_use]
pub fn div_micro(a: i64, b: i64) -> i64 {
    sat(div_round_half_even(
        i128::from(a) * i128::from(MICRO),
        i128::from(b),
    ))
}

/// Quantisation boundary: a float to a `Micro`, half to even (NaN is 0,
/// infinities saturate).
#[must_use]
pub fn micro_from_f32(x: f32) -> i64 {
    round_half_even_saturating(f64::from(x) * 1.0e6)
}

/// Quantisation boundary: a `Micro` to the nearest `f32`.
#[must_use]
pub fn micro_to_f32(m: i64) -> f32 {
    (m as f64 / 1.0e6) as f32
}

/// Quantisation boundary: a length in units to millimetres, half to even.
#[must_use]
pub fn mm_from_unit_f32(x: f32) -> i64 {
    round_half_even_saturating(f64::from(x) * 1000.0)
}

/// `v` limited to `[lo, hi]` (swapped bounds are normalised).
#[must_use]
pub fn clamp_i64(v: i64, lo: i64, hi: i64) -> i64 {
    let (lo, hi) = if lo <= hi { (lo, hi) } else { (hi, lo) };
    v.max(lo).min(hi)
}

/// An angle in micro-degrees wrapped into `[-180e6, 180e6)`.
#[must_use]
pub fn wrap_degrees_micro(v: i64) -> i64 {
    let full = i128::from(360 * MICRO);
    let half = i128::from(180 * MICRO);
    sat((i128::from(v) + half).rem_euclid(full) - half)
}

/// Moves `value` toward `target` by at most `step` (negative counts as 0),
/// never passing it.
#[must_use]
pub fn advance_toward(value: i64, target: i64, step: i64) -> i64 {
    let step = step.max(0);
    if value < target {
        value.saturating_add(step).min(target)
    } else {
        value.saturating_sub(step).max(target)
    }
}

/// A position keyframe: time in microseconds, position in mm.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PositionKey {
    /// Key time in microseconds.
    pub time_us: i64,
    /// Position in millimetres.
    pub mm: [i32; 3],
}

/// A rotation keyframe: time in microseconds, a Q30 quaternion `[x, y, z, w]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RotationKey {
    /// Key time in microseconds.
    pub time_us: i64,
    /// Q30 quaternion, `1.0 = 1 << 30`.
    pub q30: [i32; 4],
}

/// Linear interpolation of position keys at `time_us`, in `i128`, half to
/// even. Before the first key it is the first, after the last the last; no
/// keys give zeros. Keys are scanned in order: the segment ends at the first
/// key whose time is at or after `time_us`, so unsorted or duplicate times
/// never panic and the result stays within the keys' per-axis bounds.
#[must_use]
pub fn sample_position(keys: &[PositionKey], time_us: i64) -> [i64; 3] {
    let widen = |k: &PositionKey| k.mm.map(i64::from);
    let Some(last) = keys.last() else {
        return [0; 3];
    };
    let Some(i) = keys.iter().position(|k| k.time_us >= time_us) else {
        return widen(last);
    };
    let next = &keys[i];
    if i == 0 || next.time_us == time_us {
        return widen(next);
    }
    let prev = &keys[i - 1];
    let span = i128::from(next.time_us) - i128::from(prev.time_us);
    let along = i128::from(time_us) - i128::from(prev.time_us);
    if span <= 0 {
        return widen(next);
    }
    let mut out = [0_i64; 3];
    for (axis, o) in out.iter_mut().enumerate() {
        let a = i128::from(prev.mm[axis]);
        let b = i128::from(next.mm[axis]);
        *o = sat(a + div_round_half_even((b - a) * along, span));
    }
    out
}

/// The rotation of the lower key (no interpolation): the last key whose time
/// is at or before `time_us`; before the first, the first; no keys give the
/// identity.
#[must_use]
pub fn sample_rotation(keys: &[RotationKey], time_us: i64) -> [i32; 4] {
    match keys.iter().rposition(|k| k.time_us <= time_us) {
        Some(i) => keys[i].q30,
        None => keys.first().map_or([0, 0, 0, Q30_ONE], |k| k.q30),
    }
}

/// Rotates the vector `v` by the Q30 quaternion `q` (`v + 2w(u x v) +
/// 2 u x (u x v)`, `u = (x, y, z)`) in `i128`. The quaternion is not
/// normalised; the identity returns `v` exactly, and a half turn about an
/// axis is exact. Results saturate to `i64`.
#[must_use]
pub fn rotate_q30(q: [i32; 4], v: [i64; 3]) -> [i64; 3] {
    let s = i128::from(Q30_ONE);
    let u = [i128::from(q[0]), i128::from(q[1]), i128::from(q[2])];
    let w = i128::from(q[3]);
    let v128 = v.map(i128::from);
    let cross = |a: [i128; 3], b: [i128; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    // u x v is Q30; bring it back to plain units so the second cross fits.
    let t = cross(u, v128).map(|c| div_round_half_even(c, s));
    let ut = cross(u, t);
    let mut out = [0_i64; 3];
    for i in 0..3 {
        let add = div_round_half_even(2 * (w * t[i] + ut[i]), s);
        out[i] = sat(v128[i] + add);
    }
    out
}

/// `(cos, sin)` of an angle in micro-degrees as Q30, interpolating the
/// integer CORDIC of [`unit_vector`] between neighbouring `2^-16`-turn
/// facings (interpolation error under `1e-9`).
fn cos_sin_q30(deg_micro: i64) -> (i64, i64) {
    let full = i128::from(360 * MICRO);
    let t = i128::from(deg_micro).rem_euclid(full) * 65536;
    let whole = t.div_euclid(full);
    let rem = t.rem_euclid(full);
    let f0 = Facing((whole & 0xFFFF) as u16);
    let f1 = Facing(((whole + 1) & 0xFFFF) as u16);
    let (a, b) = (unit_vector(f0), unit_vector(f1));
    let lerp = |p: i64, q: i64| {
        sat(div_round_half_even(
            i128::from(p) * (full - rem) + i128::from(q) * rem,
            full,
        ))
    };
    // `unit_vector` is `(-sin f, cos f)`.
    (lerp(a.1, b.1), -lerp(a.0, b.0))
}

/// `v` turned as the turret's aim turns its forward: pitched about +X (a
/// positive pitch lifts +Y toward +Z), then yawed about +Z (a positive yaw
/// turns +Y toward -X), so `[0, 1, 0]` goes where
/// [`direction_from_degrees_micro`] points. Integer only.
#[must_use]
pub fn rotate_by_aim(yaw_micro_deg: i64, pitch_micro_deg: i64, v: [i64; 3]) -> [i64; 3] {
    let (cy, sy) = cos_sin_q30(yaw_micro_deg);
    let (cp, sp) = cos_sin_q30(pitch_micro_deg);
    let s = i128::from(Q30_ONE);
    let [x, y, z] = v.map(i128::from);
    let (cy, sy, cp, sp) = (
        i128::from(cy),
        i128::from(sy),
        i128::from(cp),
        i128::from(sp),
    );
    let y1 = div_round_half_even(y * cp - z * sp, s);
    let z1 = div_round_half_even(y * sp + z * cp, s);
    let x2 = div_round_half_even(x * cy - y1 * sy, s);
    let y2 = div_round_half_even(x * sy + y1 * cy, s);
    [sat(x2), sat(y2), sat(z1)]
}

/// The unit direction for a yaw and a pitch in micro-degrees, as a Q30
/// vector `[x, y, z]`. Yaw 0 looks along +Y and a positive yaw turns
/// counter-clockwise (yaw 90 is -X, as for facings); positive pitch looks up
/// (+Z). Integer only; within about `1e-8` of the exact value.
#[must_use]
pub fn direction_from_degrees_micro(yaw_micro_deg: i64, pitch_micro_deg: i64) -> [i32; 3] {
    let (cy, sy) = cos_sin_q30(yaw_micro_deg);
    let (cp, sp) = cos_sin_q30(pitch_micro_deg);
    let one = i128::from(UNIT_VECTOR_SCALE);
    let flat = |c: i64| sat(div_round_half_even(i128::from(c) * i128::from(cp), one));
    let lim = |v: i64| i32::try_from(v.clamp(-UNIT_VECTOR_SCALE, UNIT_VECTOR_SCALE)).unwrap_or(0);
    [lim(-flat(sy)), lim(flat(cy)), lim(sp)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn the_aim_turns_a_vector_as_it_turns_the_forward() {
        let deg = |d: i64| d * MICRO;
        // Yaw 90: +y goes to -x, +x to +y; z stays.
        assert_eq!(rotate_by_aim(deg(90), 0, [0, 1000, 7]), [-1000, 0, 7]);
        assert_eq!(rotate_by_aim(deg(90), 0, [1000, 0, 0]), [0, 1000, 0]);
        // Pitch 90: +y goes to +z.
        assert_eq!(rotate_by_aim(0, deg(90), [0, 1000, 0]), [0, 0, 1000]);
        // The forward agrees with direction_from_degrees_micro.
        for (yaw, pitch) in [(deg(30), deg(10)), (deg(-120), deg(-5)), (0, 0)] {
            let f = rotate_by_aim(yaw, pitch, [0, i64::from(Q30_ONE), 0]);
            let d = direction_from_degrees_micro(yaw, pitch);
            for k in 0..3 {
                assert!(
                    (f[k] - i64::from(d[k])).abs() < 64,
                    "{yaw} {pitch}: {f:?} {d:?}"
                );
            }
        }
    }

    #[test]
    fn half_even_rounds_ties_to_even() {
        assert_eq!(div_round_half_even(5, 2), 2);
        assert_eq!(div_round_half_even(7, 2), 4);
        assert_eq!(div_round_half_even(-5, 2), -2);
        assert_eq!(div_round_half_even(-7, 2), -4);
        assert_eq!(div_round_half_even(5, -2), -2);
        assert_eq!(div_round_half_even(1, 0), 0);
        assert_eq!(mul_micro(2_500_000, 500_000), 1_250_000);
        assert_eq!(mul_micro(1, 500_000), 0);
        assert_eq!(mul_micro(3, 500_000), 2);
        assert_eq!(div_micro(1, 0), 0);
        assert_eq!(div_micro(1_000_000, 3_000_000), 333_333);
        assert_eq!(mul_micro(i64::MAX, i64::MAX), i64::MAX);
        let _ = div_round_half_even(i128::MAX, 2);
        let _ = div_round_half_even(i128::MIN, -1);
    }

    #[test]
    fn helpers_behave() {
        assert_eq!(advance_toward(0, 10, 3), 3);
        assert_eq!(advance_toward(9, 10, 3), 10);
        assert_eq!(advance_toward(10, 0, 4), 6);
        assert_eq!(advance_toward(2, 0, 4), 0);
        assert_eq!(advance_toward(5, 10, -3), 5);
        assert_eq!(advance_toward(i64::MAX, i64::MIN, i64::MAX), 0);
        assert_eq!(wrap_degrees_micro(180 * MICRO), -180 * MICRO);
        assert_eq!(wrap_degrees_micro(-181 * MICRO), 179 * MICRO);
        assert_eq!(clamp_i64(5, 10, 0), 5);
        assert_eq!(mm_from_unit_f32(0.0625), 62);
        assert_eq!(mm_from_unit_f32(0.1875), 188);
        assert_eq!(micro_from_f32(f32::NAN), 0);
    }

    #[test]
    fn identity_rotation_is_exact_and_half_turn_is_exact() {
        let v = [123_456_789, -987_654_321, 5];
        assert_eq!(rotate_q30([0, 0, 0, Q30_ONE], v), v);
        assert_eq!(rotate_q30([0, 0, Q30_ONE, 0], v), [-v[0], -v[1], v[2]]);
        assert_eq!(rotate_q30([Q30_ONE, 0, 0, 0], v), [v[0], -v[1], -v[2]]);
        // 90 degrees about Z: (1, 0, 0) -> (0, 1, 0) within rounding.
        let s = 759_250_125; // 2^30 / sqrt 2
        let r = rotate_q30([0, 0, s, s], [1_000_000, 0, 0]);
        assert!(r[0].abs() <= 2 && (r[1] - 1_000_000).abs() <= 2 && r[2] == 0);
    }

    #[test]
    fn direction_accuracy() {
        let one = f64::from(Q30_ONE);
        let near = |d: [i32; 3], e: [f64; 3]| {
            d.iter()
                .zip(e)
                .all(|(a, b)| ((f64::from(*a) / one) - b).abs() < 1.0e-4)
        };
        assert_eq!(direction_from_degrees_micro(0, 0), [0, Q30_ONE, 0]);
        assert!(near(
            direction_from_degrees_micro(90 * MICRO, 0),
            [-1.0, 0.0, 0.0]
        ));
        assert!(near(
            direction_from_degrees_micro(180 * MICRO, 0),
            [0.0, -1.0, 0.0]
        ));
        let h = std::f64::consts::FRAC_1_SQRT_2;
        assert!(near(
            direction_from_degrees_micro(45 * MICRO, 0),
            [-h, h, 0.0]
        ));
        assert!(near(
            direction_from_degrees_micro(0, 45 * MICRO),
            [0.0, h, h]
        ));
        assert!(near(
            direction_from_degrees_micro(-90 * MICRO, 90 * MICRO),
            [0.0, 0.0, 1.0]
        ));
        let d = direction_from_degrees_micro(37_123_456, -12_345_678);
        let len: f64 = d
            .iter()
            .map(|c| {
                let x = f64::from(*c) / one;
                x * x
            })
            .sum();
        assert!((len - 1.0).abs() < 1.0e-6);
    }

    #[test]
    fn sampling_examples() {
        let k = |t, x| PositionKey {
            time_us: t,
            mm: [x, 0, 0],
        };
        let keys = [k(0, 0), k(1000, 100), k(3000, 300)];
        assert_eq!(sample_position(&keys, -5), [0; 3]);
        assert_eq!(sample_position(&keys, 500), [50, 0, 0]);
        assert_eq!(sample_position(&keys, 2000), [200, 0, 0]);
        assert_eq!(sample_position(&keys, 9999), [300, 0, 0]);
        assert_eq!(sample_position(&[], 5), [0; 3]);
        // Half-even: 1/2 and 3/2 of a millimetre.
        assert_eq!(sample_position(&[k(0, 0), k(2, 1)], 1), [0, 0, 0]);
        assert_eq!(sample_position(&[k(0, 0), k(2, 3)], 1), [2, 0, 0]);
        let r = |t, w| RotationKey {
            time_us: t,
            q30: [0, 0, 0, w],
        };
        assert_eq!(sample_rotation(&[], 0), [0, 0, 0, Q30_ONE]);
        assert_eq!(sample_rotation(&[r(10, 1), r(20, 2)], 5), [0, 0, 0, 1]);
        assert_eq!(sample_rotation(&[r(10, 1), r(20, 2)], 15), [0, 0, 0, 1]);
        assert_eq!(sample_rotation(&[r(10, 1), r(20, 2)], 20), [0, 0, 0, 2]);
    }

    proptest! {
        #[test]
        fn sampling_never_panics_and_stays_within_key_bounds(
            raw in proptest::collection::vec((any::<i64>(), any::<[i32; 3]>()), 0..8),
            t in any::<i64>(),
        ) {
            let keys: Vec<PositionKey> = raw
                .iter()
                .map(|(time_us, mm)| PositionKey { time_us: *time_us, mm: *mm })
                .collect();
            let p = sample_position(&keys, t);
            for (axis, pa) in p.iter().enumerate() {
                if keys.is_empty() {
                    prop_assert_eq!(*pa, 0);
                } else {
                    let lo = keys.iter().map(|k| i64::from(k.mm[axis])).min().unwrap();
                    let hi = keys.iter().map(|k| i64::from(k.mm[axis])).max().unwrap();
                    prop_assert!(*pa >= lo && *pa <= hi);
                }
            }
            let rk: Vec<RotationKey> = raw
                .iter()
                .map(|(time_us, mm)| RotationKey { time_us: *time_us, q30: [mm[0], mm[1], mm[2], 1] })
                .collect();
            let _ = sample_rotation(&rk, t);
            let _ = rotate_q30([t as i32, 7, i32::MIN, i32::MAX], [t, i64::MIN, i64::MAX]);
            let _ = direction_from_degrees_micro(t, t.wrapping_mul(3));
        }

        #[test]
        fn micro_round_trip_of_f32_is_stable(
            x in -1.0e6_f32..1.0e6_f32,
            m in -4_000_000_i64..4_000_000,
        ) {
            let once = micro_from_f32(x);
            let back = micro_to_f32(once);
            prop_assert_eq!(micro_from_f32(back), once);
            prop_assert_eq!(micro_to_f32(micro_from_f32(back)), back);
            // Values with at most six decimals and magnitude below 4 are exact.
            prop_assert_eq!(micro_from_f32(micro_to_f32(m)), m);
        }
    }
}
