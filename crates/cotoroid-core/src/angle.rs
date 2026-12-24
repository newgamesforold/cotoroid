// SPDX-License-Identifier: GPL-3.0-or-later

//! Integer angles (ADR-0006 amendment in ADR-0010).
//!
//! An angle in core state is a [`Facing`]: a binary angle with 65,536 units
//! per turn. Angles are derived from content without any platform `libm`
//! call:
//!
//! * a `Bearing` (radians, doors and placeables) is scaled with one IEEE
//!   multiplication and rounded half to even ([`bearing_to_facing`]);
//! * a direction vector (creatures, waypoints, the module entry) and a
//!   movement delta go through an integer CORDIC `atan2`
//!   ([`atan2_turn32`]) whose 31 constants are below, with a test checking
//!   them against an independent float evaluation.

use cotoroid_protocol::Facing;

use crate::geometry::round_half_even;

/// `atan(2^-i)` as a fraction of a turn in units of `2^-32` turn, rounded to
/// the nearest unit, for `i = 0..31`. Checked by
/// `tests::cordic_table_matches_float_reference`.
const ATAN_TABLE: [u32; 31] = [
    536_870_912,
    316_933_406,
    167_458_907,
    85_004_756,
    42_667_331,
    21_354_465,
    10_679_838,
    5_340_245,
    2_670_163,
    1_335_087,
    667_544,
    333_772,
    166_886,
    83_443,
    41_722,
    20_861,
    10_430,
    5_215,
    2_608,
    1_304,
    652,
    326,
    163,
    81,
    41,
    20,
    10,
    5,
    3,
    1,
    1,
];

/// Facing units per radian, `65536 / (2 pi)`, as the nearest `f64`.
const UNITS_PER_RADIAN: f64 = 10_430.378_350_470_453;

/// The angle of the vector `(x, y)`, counter-clockwise from +X, in units of
/// `2^-32` turn (`0..2^32`). `None` for the zero vector.
///
/// Integer CORDIC in vectoring mode over `i128`: the vector is first turned
/// into the right half-plane (a half-turn when `x < 0`), scaled so its larger
/// component has 62 significant bits, then rotated by `+/-atan(2^-i)` for
/// `i = 0..31` until `y` is driven to zero, accumulating the angle. Every step
/// is an integer shift and add, so the result is the same on every platform.
/// The error is a few units of `2^-32` turn.
#[must_use]
pub fn atan2_turn32(y: i64, x: i64) -> Option<u32> {
    if x == 0 && y == 0 {
        return None;
    }
    let (mut x, mut y) = (i128::from(x), i128::from(y));
    let mut angle: u32 = 0;
    if x < 0 {
        x = -x;
        y = -y;
        angle = 1 << 31;
    }
    let magnitude = x.max(y.abs());
    // `magnitude` is at most 2^63; bring it to 2^61..2^62 so the shifts keep
    // precision. The CORDIC gain (about 1.65) keeps values below 2^64.
    let bits = 128 - magnitude.leading_zeros();
    if bits < 62 {
        let shift = 62 - bits;
        x <<= shift;
        y <<= shift;
    }
    for (i, step) in ATAN_TABLE.iter().enumerate() {
        let (dx, dy) = (y >> i, x >> i);
        if y > 0 {
            x += dx;
            y -= dy;
            angle = angle.wrapping_add(*step);
        } else {
            x -= dx;
            y += dy;
            angle = angle.wrapping_sub(*step);
        }
    }
    Some(angle)
}

/// The scale of [`unit_vector`]: a unit vector has length `2^30`.
pub const UNIT_VECTOR_SCALE: i64 = 1 << 30;

/// `2^62 / K`, where `K = prod(sqrt(1 + 2^-2i))` for `i = 0..31` is the
/// gain of the 31 CORDIC rotations below, rounded to the nearest integer.
/// Checked by `tests::cordic_gain_matches_float_reference`.
const CORDIC_INV_GAIN_2P62: i128 = 2_800_459_870_029_452_954;

/// The direction a model with `facing` looks along, as an integer vector of
/// length [`UNIT_VECTOR_SCALE`] (`2^30`): `(-sin f, cos f) * 2^30`, so facing
/// 0 gives `(0, 2^30)` (+Y) and a quarter turn gives `(-2^30, 0)` (-X), the
/// inverse of [`facing_from_direction`] (ADR-0015 decision 3, ADR-0006
/// amendment).
///
/// Integer CORDIC in rotation mode with the [`ATAN_TABLE`] constants: the
/// direction angle (`facing + QUARTER_TURN`, in `2^-32` turn) is split into
/// the nearest quarter turn and a rest within `+/-1/8` turn; the rest is
/// rotated from `(2^62 / K, 0)` by `+/-atan(2^-i)` for `i = 0..31` in `i128`
/// (shifts and adds only), each component is rounded to `2^30` (half up),
/// clamped to `+/-2^30`, and the quarter turns are applied exactly (swaps and
/// negations). Cardinal facings are exact, `unit_vector(f + HALF_TURN)` is
/// exactly `-unit_vector(f)`, and the error against a float evaluation is
/// at most about 8 units of `2^-30` (under `10^-8` of the length; it comes
/// from the rounding of the `ATAN_TABLE` constants; tested within 10).
/// The same on every platform.
#[must_use]
pub fn unit_vector(facing: Facing) -> (i64, i64) {
    let theta = (u32::from(facing.0.wrapping_add(Facing::QUARTER_TURN))) << 16;
    let quadrant = (theta.wrapping_add(1 << 29) >> 30) & 3;
    // The rest lies in [-2^29, 2^29): within +/-45 degrees.
    let rest = theta.wrapping_sub(quadrant << 30) as i32;
    let (c, s) = if rest == 0 {
        (UNIT_VECTOR_SCALE, 0)
    } else {
        let (mut x, mut y) = (CORDIC_INV_GAIN_2P62, 0_i128);
        let mut z = i64::from(rest);
        for (i, step) in ATAN_TABLE.iter().enumerate() {
            let (dx, dy) = (y >> i, x >> i);
            if z >= 0 {
                x -= dx;
                y += dy;
                z -= i64::from(*step);
            } else {
                x += dx;
                y -= dy;
                z += i64::from(*step);
            }
        }
        let round = |v: i128| -> i64 {
            let r = (v + (1_i128 << 31)) >> 32;
            i64::try_from(r)
                .unwrap_or(0)
                .clamp(-UNIT_VECTOR_SCALE, UNIT_VECTOR_SCALE)
        };
        (round(x), round(y))
    };
    match quadrant {
        0 => (c, s),
        1 => (-s, c),
        2 => (-c, -s),
        _ => (s, -c),
    }
}

/// Rounds a `2^-32`-turn angle to a [`Facing`] (`2^-16` turn), ties to even.
#[must_use]
pub fn turn32_to_facing(angle: u32) -> Facing {
    let whole = angle >> 16;
    let rest = angle & 0xFFFF;
    let rounded = if rest > 0x8000 || (rest == 0x8000 && whole % 2 == 1) {
        whole + 1
    } else {
        whole
    };
    // `whole + 1` can reach 65536, which is a full turn: wrap to 0.
    Facing((rounded & 0xFFFF) as u16)
}

/// The direction of the vector `(x, y)` as a binary angle counter-clockwise
/// from +X, or `None` for the zero vector.
#[must_use]
pub fn direction_angle(x: i64, y: i64) -> Option<Facing> {
    atan2_turn32(y, x).map(turn32_to_facing)
}

/// The facing of a model that looks along the direction `(x, y)`: the
/// direction's angle minus a quarter turn (models look along +Y at facing 0).
#[must_use]
pub fn facing_from_direction(x: i64, y: i64) -> Option<Facing> {
    direction_angle(x, y).map(|a| Facing(a.0.wrapping_sub(Facing::QUARTER_TURN)))
}

/// [`facing_from_direction`] for a content direction vector stored as `f32`
/// (GIT `XOrientation`/`YOrientation`, IFO `Mod_Entry_Dir_X/Y`).
///
/// Each component is scaled by `2^24` (exact: a power of two) and rounded half
/// to even to an integer, so only the direction matters, not the length.
/// `None` when a component is not finite or the vector rounds to zero.
#[must_use]
pub fn facing_from_direction_f32(x: f32, y: f32) -> Option<Facing> {
    let scale = |v: f32| -> Option<i64> {
        if !v.is_finite() {
            return None;
        }
        // |v| <= f32::MAX ~ 2^128: clamp so the integer fits (floats this large
        // are whole numbers, which `round_half_even` handles exactly).
        let scaled = (f64::from(v) * 16_777_216.0).clamp(-1.0e18, 1.0e18);
        Some(round_half_even(scaled))
    };
    let (xi, yi) = (scale(x)?, scale(y)?);
    facing_from_direction(xi, yi)
}

/// A `Bearing` in radians (rotation of a door or placeable model about +Z)
/// as a [`Facing`]: `bearing * 65536 / (2 pi)` with one IEEE multiplication,
/// reduced into one turn with `floor`, rounded half to even. `None` when the
/// bearing is not finite.
#[must_use]
pub fn bearing_to_facing(bearing: f32) -> Option<Facing> {
    if !bearing.is_finite() {
        return None;
    }
    let units = f64::from(bearing) * UNITS_PER_RADIAN;
    let turns = (units / 65_536.0).floor();
    let mut reduced = units - turns * 65_536.0;
    if !(0.0..65_536.0).contains(&reduced) {
        // Only possible for enormous bearings whose reduction lost all
        // precision; such content has no meaningful facing.
        reduced = 0.0;
    }
    let rounded = round_half_even(reduced);
    Some(Facing((rounded.rem_euclid(65_536)) as u16))
}

#[cfg(test)]
mod tests {
    // Float transcendental functions are used here only to compute expected
    // values independently (ADR-0006, Enforcement).
    #![allow(clippy::disallowed_methods)]

    use super::*;
    use proptest::prelude::*;

    #[test]
    fn cordic_table_matches_float_reference() {
        for (i, &value) in ATAN_TABLE.iter().enumerate() {
            let exact = (2f64).powi(-(i as i32)).atan() / std::f64::consts::TAU * 4_294_967_296.0;
            assert!(
                (f64::from(value) - exact).abs() <= 0.5,
                "entry {i}: {value} vs {exact}"
            );
        }
    }

    #[test]
    fn cardinal_and_diagonal_directions_are_exact() {
        let cases = [
            ((1, 0), 0),
            ((1, 1), 8_192),
            ((0, 1), 16_384),
            ((-1, 1), 24_576),
            ((-1, 0), 32_768),
            ((-1, -1), 40_960),
            ((0, -1), 49_152),
            ((1, -1), 57_344),
        ];
        for ((x, y), expected) in cases {
            for scale in [1_i64, 7, 1_000, 123_456_789, 2_000_000_000] {
                assert_eq!(
                    direction_angle(x * scale, y * scale),
                    Some(Facing(expected)),
                    "({x}, {y}) x {scale}"
                );
            }
        }
        assert_eq!(direction_angle(0, 0), None);
    }

    #[test]
    fn facing_subtracts_a_quarter_turn() {
        // Looking along +Y is facing 0; along +X is a quarter turn clockwise.
        assert_eq!(facing_from_direction(0, 5), Some(Facing(0)));
        assert_eq!(facing_from_direction(5, 0), Some(Facing(49_152)));
        assert_eq!(facing_from_direction(-5, 0), Some(Facing(16_384)));
        assert_eq!(facing_from_direction_f32(0.0, 1.0), Some(Facing(0)));
        assert_eq!(facing_from_direction_f32(f32::NAN, 1.0), None);
        assert_eq!(facing_from_direction_f32(0.0, 0.0), None);
        assert_eq!(facing_from_direction_f32(1e-30, 0.0), None);
        assert!(facing_from_direction_f32(f32::MAX, f32::MIN).is_some());
    }

    #[test]
    fn bearing_conversion() {
        assert_eq!(bearing_to_facing(0.0), Some(Facing(0)));
        assert_eq!(bearing_to_facing(-0.0), Some(Facing(0)));
        assert_eq!(
            bearing_to_facing(std::f32::consts::FRAC_PI_2),
            Some(Facing(16_384))
        );
        assert_eq!(
            bearing_to_facing(std::f32::consts::PI),
            Some(Facing(32_768))
        );
        assert_eq!(
            bearing_to_facing(-std::f32::consts::FRAC_PI_2),
            Some(Facing(49_152))
        );
        assert_eq!(bearing_to_facing(std::f32::consts::TAU), Some(Facing(0)));
        assert_eq!(bearing_to_facing(f32::INFINITY), None);
        assert_eq!(bearing_to_facing(f32::NAN), None);
        assert!(bearing_to_facing(f32::MAX).is_some());
    }

    #[test]
    fn turn32_rounding_ties_to_even_and_wraps() {
        assert_eq!(turn32_to_facing(0x0000_8000), Facing(0));
        assert_eq!(turn32_to_facing(0x0001_8000), Facing(2));
        assert_eq!(turn32_to_facing(0x0000_8001), Facing(1));
        assert_eq!(turn32_to_facing(0xFFFF_8001), Facing(0));
        assert_eq!(turn32_to_facing(0xFFFF_7FFF), Facing(65_535));
    }

    #[test]
    fn cordic_gain_matches_float_reference() {
        let gain: f64 = (0..31).map(|i| (1.0 + (4f64).powi(-i)).sqrt()).product();
        let reference = 2f64.powi(62) / gain;
        let got = CORDIC_INV_GAIN_2P62 as f64;
        assert!(
            ((got - reference) / reference).abs() < 1e-14,
            "{got} vs {reference}"
        );
    }

    #[test]
    fn unit_vector_matches_float_reference() {
        let scale = UNIT_VECTOR_SCALE as f64;
        let mut worst = 0.0_f64;
        for f in 0..=u16::MAX {
            let (x, y) = unit_vector(Facing(f));
            let angle = f64::from(f) / 65_536.0 * std::f64::consts::TAU;
            let (rx, ry) = (-angle.sin() * scale, angle.cos() * scale);
            let err = (x as f64 - rx).abs().max((y as f64 - ry).abs());
            worst = worst.max(err);
            assert!(err <= 10.0, "facing {f}: ({x}, {y}) vs ({rx}, {ry})");
            assert!(x.abs() <= UNIT_VECTOR_SCALE && y.abs() <= UNIT_VECTOR_SCALE);
            // Exactly antipodal for the opposite facing.
            let (ox, oy) = unit_vector(Facing(f.wrapping_add(Facing::HALF_TURN)));
            assert_eq!((ox, oy), (-x, -y), "facing {f}");
        }
        assert!(worst <= 10.0, "worst error {worst}");
        println!("unit_vector worst error: {worst:.3} units of 2^-30");
        assert_eq!(unit_vector(Facing(0)), (0, UNIT_VECTOR_SCALE));
        assert_eq!(
            unit_vector(Facing(Facing::QUARTER_TURN)),
            (-UNIT_VECTOR_SCALE, 0)
        );
        assert_eq!(
            unit_vector(Facing(Facing::HALF_TURN)),
            (0, -UNIT_VECTOR_SCALE)
        );
        assert_eq!(unit_vector(Facing(49_152)), (UNIT_VECTOR_SCALE, 0));
        // The inverse of `facing_from_direction` on every facing.
        for f in (0..=u16::MAX).step_by(7) {
            let (x, y) = unit_vector(Facing(f));
            assert_eq!(facing_from_direction(x, y), Some(Facing(f)), "facing {f}");
        }
    }

    #[test]
    fn unit_vector_checksum_is_pinned() {
        // FNV-1a over the little-endian components of all 65,536 vectors.
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for f in 0..=u16::MAX {
            let (x, y) = unit_vector(Facing(f));
            for b in x.to_le_bytes().into_iter().chain(y.to_le_bytes()) {
                h ^= u64::from(b);
                h = h.wrapping_mul(0x0000_0100_0000_01b3);
            }
        }
        assert_eq!(h, 0xe69b_2a1a_24bb_8421, "checksum {h:#018x}");
    }

    proptest! {
        #[test]
        fn cordic_agrees_with_float_atan2_within_one_unit(
            x in -2_000_000_000_i64..2_000_000_000,
            y in -2_000_000_000_i64..2_000_000_000,
        ) {
            prop_assume!(x != 0 || y != 0);
            let got = direction_angle(x, y).unwrap().0;
            let reference = (y as f64).atan2(x as f64) / std::f64::consts::TAU * 65_536.0;
            let reference = reference.rem_euclid(65_536.0);
            let diff = (f64::from(got) - reference).abs();
            let diff = diff.min(65_536.0 - diff);
            prop_assert!(diff <= 0.5 + 1e-3, "({x}, {y}): {got} vs {reference}");
        }

        #[test]
        fn cordic_never_panics(x in any::<i64>(), y in any::<i64>()) {
            let _ = atan2_turn32(y, x);
        }

        #[test]
        fn bearing_agrees_with_float_reference(b in -100.0_f32..100.0) {
            let got = bearing_to_facing(b).unwrap().0;
            let reference = (f64::from(b) / std::f64::consts::TAU * 65_536.0).rem_euclid(65_536.0);
            let diff = (f64::from(got) - reference).abs();
            let diff = diff.min(65_536.0 - diff);
            prop_assert!(diff <= 0.5 + 1e-6, "{b}: {got} vs {reference}");
        }
    }
}
