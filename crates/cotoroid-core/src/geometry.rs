// SPDX-License-Identifier: GPL-3.0-or-later

//! Exact integer geometry and the float-to-millimetre quantiser (ADR-0006).
//!
//! Content stores positions as `f32` metres. The core's state is integer
//! millimetres: a content float is quantised **once**, at the load boundary,
//! by [`quantise_mm`], and the quantised value is the authority from then on.
//! Every geometric predicate in this module works on those integers with
//! widened intermediates, so its answer is exact and identical on every
//! platform. There is no floating-point arithmetic in the predicates and no
//! transcendental function anywhere in the module.

use crate::world::MAX_ABS_COORD_MM;

/// `MAX_ABS_COORD_MM` as an `i32`; the saturation bound of [`quantise_mm`].
const MAX_MM_I32: i32 = 1_000_000_000;
/// The same bound as an `f64` (exactly representable).
const MAX_MM_F64: f64 = 1.0e9;

// The `i32` constant must stay in step with the core's coordinate range.
const _: () = assert!(MAX_MM_I32 as i64 == MAX_ABS_COORD_MM);

/// Quantises a content coordinate in metres to integer millimetres.
///
/// The rule (ADR-0006 decision 3):
///
/// * `mm = value * 1000`, computed in `f64`. An `f32` has a 24-bit mantissa and
///   1000 < 2^10, so the exact product needs at most 34 bits and is exactly
///   representable in an `f64` (53-bit mantissa): the multiplication is exact,
///   not merely correctly rounded.
/// * The result is rounded to the nearest integer, **ties to even** (`0.5 -> 0`,
///   `1.5 -> 2`, `2.5 -> 2`, `-0.5 -> 0`, `-1.5 -> -2`). The rounding is written
///   out by hand with integer conversions and an exact subtraction; it does not
///   call `f64::round_ties_even`, which may lower to a platform `libm` call on
///   targets without a native instruction.
/// * The result saturates to `+/-MAX_ABS_COORD_MM` (1000 km). `+inf`/`-inf`
///   saturate to the bounds; **`NaN` maps to `0`**.
/// * The rule is symmetric (`quantise_mm(-x) == -quantise_mm(x)`) and monotonic
///   (non-decreasing in `x`).
#[must_use]
pub fn quantise_mm(value: f32) -> i32 {
    if value.is_nan() {
        return 0;
    }
    let mm = f64::from(value) * 1000.0; // exact, see above; +/-inf stays +/-inf
    if mm >= MAX_MM_F64 {
        return MAX_MM_I32;
    }
    if mm <= -MAX_MM_F64 {
        return -MAX_MM_I32;
    }
    // |mm| < 1e9 here, so the rounded value fits an i32 without clamping.
    i32::try_from(round_half_even(mm)).unwrap_or(0)
}

/// Rounds a finite `f64` with `|x| < 2^52` to the nearest integer, ties to
/// even, using only conversions, comparisons and an exact subtraction.
pub(crate) fn round_half_even(x: f64) -> i64 {
    let magnitude = x.abs();
    // Truncation toward zero (a saturating cast; exact for |x| < 2^52).
    let whole = magnitude as u64;
    // `whole as f64` is exact for these magnitudes, and `magnitude - whole`
    // (same binade or `whole == 0`) is exact.
    let fraction = magnitude - whole as f64;
    let rounded = if fraction > 0.5 || (fraction == 0.5 && whole % 2 == 1) {
        whole.saturating_add(1)
    } else {
        whole
    };
    let rounded = i64::try_from(rounded).unwrap_or(i64::MAX);
    if x.is_sign_negative() {
        -rounded
    } else {
        rounded
    }
}

/// Rounds a float to the nearest integer, ties to even, with the rule of
/// [`quantise_mm`] (ADR-0006 decision 3), for frontend input that arrives as
/// `f64` (for example metres times 1000). Saturates at the `i64` range; `NaN`
/// maps to 0. Frontends use it so that their rounding equals the core's.
#[must_use]
pub fn round_half_even_saturating(x: f64) -> i64 {
    if x.is_nan() {
        return 0;
    }
    if x >= 9.0e18 {
        return i64::MAX;
    }
    if x <= -9.0e18 {
        return i64::MIN;
    }
    // Floats of magnitude 2^52 and above are whole numbers, which
    // `round_half_even` returns unchanged.
    round_half_even(x)
}

/// A point on the XY plane in integer millimetres.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct Point2 {
    /// X in millimetres.
    pub x: i32,
    /// Y in millimetres.
    pub y: i32,
}

impl Point2 {
    /// Creates a point.
    #[must_use]
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }
}

/// Which way three points turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Orientation {
    /// Anticlockwise (positive cross product).
    CounterClockwise,
    /// Clockwise (negative cross product).
    Clockwise,
    /// On one line (zero cross product), including coincident points.
    Collinear,
}

/// Exact cross product `(b - a) x (c - a)`, as an `i128`.
///
/// For any `i32` inputs the coordinate differences are below 2^33 in
/// magnitude, each product below 2^66 and the difference of two products
/// below 2^67, so an `i128` never overflows. This is the exact, total
/// primitive every other predicate is built on.
#[must_use]
pub fn orient2d_wide(a: Point2, b: Point2, c: Point2) -> i128 {
    let abx = i128::from(b.x) - i128::from(a.x);
    let aby = i128::from(b.y) - i128::from(a.y);
    let acx = i128::from(c.x) - i128::from(a.x);
    let acy = i128::from(c.y) - i128::from(a.y);
    abx * acy - aby * acx
}

/// Cross product `(b - a) x (c - a)` as an `i64`; positive when `a, b, c` turn
/// anticlockwise (twice the signed area of the triangle).
///
/// The value is exact whenever all coordinates satisfy
/// `|coord| <= MAX_ABS_COORD_MM` (1e9): differences are at most 2e9, each
/// product at most 4e18, and the difference of two products at most 8e18
/// (the true maximum in range is 4e18, the area of the whole square),
/// which is below `i64::MAX` (about 9.22e18). Outside that range the value is
/// **saturated** to `i64::MIN..=i64::MAX` rather than wrapped, so its sign is
/// still correct for every `i32` input and nothing panics. Use
/// [`orient2d_wide`] when the exact magnitude beyond the core range matters.
#[must_use]
pub fn orient2d(a: Point2, b: Point2, c: Point2) -> i64 {
    let wide = orient2d_wide(a, b, c);
    i64::try_from(wide).unwrap_or(if wide < 0 { i64::MIN } else { i64::MAX })
}

/// The turn direction of `a -> b -> c`, exact for every `i32` input.
#[must_use]
pub fn orientation(a: Point2, b: Point2, c: Point2) -> Orientation {
    match orient2d_wide(a, b, c).cmp(&0) {
        core::cmp::Ordering::Greater => Orientation::CounterClockwise,
        core::cmp::Ordering::Less => Orientation::Clockwise,
        core::cmp::Ordering::Equal => Orientation::Collinear,
    }
}

/// True when `p` lies within the closed bounding box of `a` and `b`.
fn in_bounding_box(p: Point2, a: Point2, b: Point2) -> bool {
    p.x >= a.x.min(b.x) && p.x <= a.x.max(b.x) && p.y >= a.y.min(b.y) && p.y <= a.y.max(b.y)
}

/// True when `p` lies on the closed segment `a..=b` (a degenerate segment
/// `a == b` contains only that point).
fn on_segment(p: Point2, a: Point2, b: Point2) -> bool {
    orientation(a, b, p) == Orientation::Collinear && in_bounding_box(p, a, b)
}

/// A triangle in integer millimetres. Either winding is accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Triangle {
    /// First vertex.
    pub a: Point2,
    /// Second vertex.
    pub b: Point2,
    /// Third vertex.
    pub c: Point2,
}

impl Triangle {
    /// Creates a triangle from three vertices.
    #[must_use]
    pub const fn new(a: Point2, b: Point2, c: Point2) -> Self {
        Self { a, b, c }
    }

    /// Twice the signed area: positive for an anticlockwise triangle,
    /// negative for a clockwise one, zero when degenerate. Same range and
    /// saturation rules as [`orient2d`].
    #[must_use]
    pub fn signed_area2(&self) -> i64 {
        orient2d(self.a, self.b, self.c)
    }

    /// True when the three vertices are collinear (zero area).
    #[must_use]
    pub fn is_degenerate(&self) -> bool {
        orientation(self.a, self.b, self.c) == Orientation::Collinear
    }

    /// True when `p` is inside the triangle or on its boundary (edges and
    /// vertices are inclusive). The answer does not depend on the winding.
    ///
    /// A degenerate (zero-area) triangle contains exactly the points of the
    /// segments between its vertices.
    #[must_use]
    pub fn contains(&self, p: Point2) -> bool {
        if self.is_degenerate() {
            return on_segment(p, self.a, self.b)
                || on_segment(p, self.b, self.c)
                || on_segment(p, self.c, self.a);
        }
        let d1 = orient2d_wide(self.a, self.b, p).signum();
        let d2 = orient2d_wide(self.b, self.c, p).signum();
        let d3 = orient2d_wide(self.c, self.a, p).signum();
        let has_negative = d1 < 0 || d2 < 0 || d3 < 0;
        let has_positive = d1 > 0 || d2 > 0 || d3 > 0;
        !(has_negative && has_positive)
    }
}

/// True when the closed segments `p1..p2` and `q1..q2` **properly cross**: they
/// meet at a single point interior to both. Touching at an endpoint, an
/// endpoint lying on the other segment, and collinear overlap are all `false`
/// (see [`segments_intersect`]). Exact for every `i32` input.
#[must_use]
pub fn segments_cross(p1: Point2, p2: Point2, q1: Point2, q2: Point2) -> bool {
    let o1 = orientation(p1, p2, q1);
    let o2 = orientation(p1, p2, q2);
    let o3 = orientation(q1, q2, p1);
    let o4 = orientation(q1, q2, p2);
    o1 != Orientation::Collinear
        && o2 != Orientation::Collinear
        && o3 != Orientation::Collinear
        && o4 != Orientation::Collinear
        && o1 != o2
        && o3 != o4
}

/// True when the closed segments `p1..p2` and `q1..q2` share at least one point:
/// a proper crossing, a touch at an endpoint, an endpoint on the other
/// segment, or collinear overlap. Degenerate (single-point) segments are
/// handled. Exact for every `i32` input.
#[must_use]
pub fn segments_intersect(p1: Point2, p2: Point2, q1: Point2, q2: Point2) -> bool {
    if segments_cross(p1, p2, q1, q2) {
        return true;
    }
    on_segment(q1, p1, p2)
        || on_segment(q2, p1, p2)
        || on_segment(p1, q1, q2)
        || on_segment(p2, q1, q2)
}

/// True when `p` lies inside the closed polygon `poly` (vertices in order,
/// either winding, last edge back to the first vertex) or on its boundary.
///
/// Even-odd rule with a ray towards +X and the half-open rule on Y (an edge
/// counts when exactly one endpoint lies above `p`); the side of each edge is
/// the exact sign of [`orient2d_wide`], so the answer is exact for every
/// `i32` input. A polygon with fewer than three vertices contains only the
/// points of its segments.
#[must_use]
pub fn polygon_contains(poly: &[Point2], p: Point2) -> bool {
    let n = poly.len();
    let mut inside = false;
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        if on_segment(p, a, b) {
            return true;
        }
        if (a.y > p.y) != (b.y > p.y) {
            let o = orient2d_wide(a, b, p);
            if (b.y > a.y && o > 0) || (b.y < a.y && o < 0) {
                inside = !inside;
            }
        }
    }
    inside
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn polygon_contains_interior_boundary_and_concave_notch() {
        let sq = [p(0, 0), p(10, 0), p(10, 10), p(0, 10)];
        assert!(polygon_contains(&sq, p(5, 5)));
        assert!(polygon_contains(&sq, p(0, 5)), "edge is inside");
        assert!(polygon_contains(&sq, p(10, 10)), "corner is inside");
        assert!(!polygon_contains(&sq, p(11, 5)));
        assert!(!polygon_contains(&sq, p(5, -1)));
        let mut rev = sq;
        rev.reverse();
        assert!(polygon_contains(&rev, p(5, 5)), "winding does not matter");
        // A U shape: the notch between the arms is outside.
        let u = [
            p(0, 0),
            p(30, 0),
            p(30, 30),
            p(20, 30),
            p(20, 10),
            p(10, 10),
            p(10, 30),
            p(0, 30),
        ];
        assert!(polygon_contains(&u, p(5, 20)));
        assert!(polygon_contains(&u, p(25, 20)));
        assert!(!polygon_contains(&u, p(15, 20)));
        assert!(polygon_contains(&u, p(15, 5)));
        assert!(!polygon_contains(&[], p(0, 0)));
        assert!(polygon_contains(&[p(1, 1)], p(1, 1)));
    }

    fn p(x: i32, y: i32) -> Point2 {
        Point2::new(x, y)
    }

    #[test]
    fn half_even_ties_on_f64() {
        let cases = [
            (0.0, 0),
            (0.5, 0),
            (1.5, 2),
            (2.5, 2),
            (3.5, 4),
            (-0.5, 0),
            (-1.5, -2),
            (-2.5, -2),
            (-3.5, -4),
            (0.499_999_999_999_999_9, 0),
            (0.500_000_000_000_000_1, 1),
            (2.4, 2),
            (2.6, 3),
            (-2.6, -3),
            (999_999_999.5, 1_000_000_000),
            (999_999_998.5, 999_999_998),
        ];
        for (input, expected) in cases {
            assert_eq!(round_half_even(input), expected, "round_half_even({input})");
        }
    }

    #[test]
    fn exactly_representable_metres() {
        assert_eq!(quantise_mm(0.0), 0);
        assert_eq!(quantise_mm(-0.0), 0);
        assert_eq!(quantise_mm(1.0), 1000);
        assert_eq!(quantise_mm(0.125), 125);
        assert_eq!(quantise_mm(-0.125), -125);
        assert_eq!(quantise_mm(1.5), 1500);
        // 1/1024 m = 0.9765625 mm rounds up to 1.
        assert_eq!(quantise_mm(1.0 / 1024.0), 1);
        // 1/2048 m = 0.48828125 mm rounds down to 0.
        assert_eq!(quantise_mm(1.0 / 2048.0), 0);
        // 3/1024 m = 2.9296875 mm rounds to 3.
        assert_eq!(quantise_mm(3.0 / 1024.0), 3);
    }

    #[test]
    fn exact_ties_through_the_public_function() {
        // Multiples of 1/16 m are exact in f32 and 1/16 m = 62.5 mm, so an odd
        // multiple lands exactly on a half millimetre. Ties go to even.
        assert_eq!(quantise_mm(0.0625), 62); // 62.5  -> 62
        assert_eq!(quantise_mm(0.1875), 188); // 187.5 -> 188
        assert_eq!(quantise_mm(0.3125), 312); // 312.5 -> 312
        assert_eq!(quantise_mm(0.4375), 438); // 437.5 -> 438
        assert_eq!(quantise_mm(-0.0625), -62);
        assert_eq!(quantise_mm(-0.1875), -188);
        assert_eq!(quantise_mm(-0.3125), -312);
        // A sixteenth-metre multiple that is not a tie rounds as usual.
        assert_eq!(quantise_mm(0.125), 125);
    }

    #[test]
    fn nan_inf_and_saturation() {
        assert_eq!(quantise_mm(f32::NAN), 0);
        assert_eq!(quantise_mm(-f32::NAN), 0);
        assert_eq!(quantise_mm(f32::INFINITY), MAX_MM_I32);
        assert_eq!(quantise_mm(f32::NEG_INFINITY), -MAX_MM_I32);
        assert_eq!(quantise_mm(f32::MAX), MAX_MM_I32);
        assert_eq!(quantise_mm(f32::MIN), -MAX_MM_I32);
        assert_eq!(quantise_mm(1.0e6), MAX_MM_I32); // exactly 1000 km
        assert_eq!(quantise_mm(2.0e6), MAX_MM_I32);
        assert_eq!(quantise_mm(-2.0e6), -MAX_MM_I32);
        assert_eq!(quantise_mm(f32::MIN_POSITIVE), 0);
        assert_eq!(quantise_mm(f32::from_bits(1)), 0); // smallest subnormal
        assert_eq!(i64::from(MAX_MM_I32), MAX_ABS_COORD_MM);
    }

    #[test]
    fn orient_basic_and_extremes() {
        let o = p(0, 0);
        assert_eq!(orient2d(o, p(10, 0), p(0, 10)), 100);
        assert_eq!(orient2d(o, p(0, 10), p(10, 0)), -100);
        assert_eq!(orientation(o, p(1, 1), p(2, 2)), Orientation::Collinear);
        // Within the core range the i64 value is exact at the corners.
        let m = MAX_MM_I32;
        let exact = orient2d_wide(p(-m, -m), p(m, -m), p(-m, m));
        assert_eq!(exact, 4_000_000_000_000_000_000);
        assert_eq!(
            orient2d(p(-m, -m), p(m, -m), p(-m, m)),
            4_000_000_000_000_000_000
        );
        // Full i32 range: no panic, saturated i64, exact i128, correct sign.
        let (lo, hi) = (i32::MIN, i32::MAX);
        let big = orient2d(p(lo, lo), p(hi, lo), p(lo, hi));
        assert_eq!(big, i64::MAX);
        assert!(orient2d_wide(p(lo, lo), p(hi, lo), p(lo, hi)) > i128::from(i64::MAX));
        assert_eq!(orient2d(p(lo, lo), p(lo, hi), p(hi, lo)), i64::MIN);
        assert_eq!(
            orientation(p(lo, lo), p(hi, hi), p(hi, lo)),
            Orientation::Clockwise
        );
    }

    #[test]
    fn triangle_contains_cases() {
        let t = Triangle::new(p(0, 0), p(100, 0), p(0, 100));
        assert_eq!(t.signed_area2(), 10_000);
        assert!(t.contains(p(10, 10)));
        assert!(t.contains(p(0, 0)));
        assert!(t.contains(p(100, 0)));
        assert!(t.contains(p(50, 50))); // on the hypotenuse
        assert!(t.contains(p(50, 0))); // on an edge
        assert!(!t.contains(p(51, 50)));
        assert!(!t.contains(p(-1, 0)));
        assert!(!t.contains(p(0, 101)));
        let cw = Triangle::new(t.a, t.c, t.b);
        assert_eq!(cw.signed_area2(), -10_000);
        assert!(cw.contains(p(10, 10)));
        assert!(!cw.contains(p(51, 50)));
    }

    #[test]
    fn degenerate_triangle_contains_only_its_segments() {
        let t = Triangle::new(p(0, 0), p(10, 10), p(20, 20));
        assert!(t.is_degenerate());
        assert_eq!(t.signed_area2(), 0);
        assert!(t.contains(p(5, 5)));
        assert!(t.contains(p(20, 20)));
        assert!(!t.contains(p(21, 21)));
        assert!(!t.contains(p(5, 6)));
        let point = Triangle::new(p(3, 3), p(3, 3), p(3, 3));
        assert!(point.contains(p(3, 3)));
        assert!(!point.contains(p(3, 4)));
    }

    #[test]
    fn extreme_coordinates_do_not_panic() {
        let (lo, hi) = (i32::MIN, i32::MAX);
        let corners = [p(lo, lo), p(lo, hi), p(hi, lo), p(hi, hi), p(0, 0)];
        for &a in &corners {
            for &b in &corners {
                for &c in &corners {
                    let t = Triangle::new(a, b, c);
                    let _ = t.signed_area2();
                    for &q in &corners {
                        let _ = t.contains(q);
                        let _ = segments_cross(a, b, c, q);
                        let _ = segments_intersect(a, b, c, q);
                    }
                }
            }
        }
        let t = Triangle::new(p(lo, lo), p(hi, lo), p(lo, hi));
        assert!(t.contains(p(-1, -1)));
        assert!(!t.contains(p(hi, hi)));
    }

    #[test]
    fn segment_cases() {
        // Proper crossing (an X).
        assert!(segments_cross(p(0, 0), p(10, 10), p(0, 10), p(10, 0)));
        assert!(segments_intersect(p(0, 0), p(10, 10), p(0, 10), p(10, 0)));
        // Touch at a shared endpoint: intersect but not a proper crossing.
        assert!(!segments_cross(p(0, 0), p(10, 0), p(10, 0), p(10, 10)));
        assert!(segments_intersect(p(0, 0), p(10, 0), p(10, 0), p(10, 10)));
        // T junction: endpoint on the interior of the other segment.
        assert!(!segments_cross(p(0, 0), p(10, 0), p(5, 0), p(5, 5)));
        assert!(segments_intersect(p(0, 0), p(10, 0), p(5, 0), p(5, 5)));
        // Collinear overlap.
        assert!(!segments_cross(p(0, 0), p(10, 0), p(5, 0), p(15, 0)));
        assert!(segments_intersect(p(0, 0), p(10, 0), p(5, 0), p(15, 0)));
        // Collinear but disjoint.
        assert!(!segments_intersect(p(0, 0), p(10, 0), p(11, 0), p(20, 0)));
        // Disjoint parallel.
        assert!(!segments_cross(p(0, 0), p(10, 0), p(0, 1), p(10, 1)));
        assert!(!segments_intersect(p(0, 0), p(10, 0), p(0, 1), p(10, 1)));
        // Lines would meet, segments do not.
        assert!(!segments_intersect(p(0, 0), p(1, 1), p(5, 0), p(0, 5)));
        // Degenerate (point) segments.
        assert!(segments_intersect(p(5, 5), p(5, 5), p(0, 0), p(10, 10)));
        assert!(!segments_intersect(p(5, 6), p(5, 6), p(0, 0), p(10, 10)));
        assert!(segments_intersect(p(5, 5), p(5, 5), p(5, 5), p(5, 5)));
    }

    fn any_point() -> impl Strategy<Value = Point2> {
        (any::<i32>(), any::<i32>()).prop_map(|(x, y)| Point2::new(x, y))
    }

    fn small_point() -> impl Strategy<Value = Point2> {
        (-50i32..50, -50i32..50).prop_map(|(x, y)| Point2::new(x, y))
    }

    proptest! {
        #[test]
        fn quantise_is_symmetric(v in prop_oneof![
            any::<f32>(),
            Just(f32::NAN),
            Just(f32::INFINITY),
            Just(f32::NEG_INFINITY),
        ]) {
            prop_assert_eq!(quantise_mm(-v), -quantise_mm(v));
        }

        #[test]
        fn quantise_is_monotonic(a in -2.0e6f32..2.0e6, b in -2.0e6f32..2.0e6) {
            let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
            prop_assert!(quantise_mm(lo) <= quantise_mm(hi));
        }

        #[test]
        fn quantise_stays_within_range_and_near_value(v in any::<f32>()) {
            let q = quantise_mm(v);
            prop_assert!(q.abs() <= MAX_MM_I32);
            if v.abs() < 1.0e6 {
                let err = (f64::from(q) - f64::from(v) * 1000.0).abs();
                prop_assert!(err <= 0.5);
            }
        }

        #[test]
        fn half_even_matches_reference(whole in 0u32..1_000_000, half in any::<bool>()) {
            let x = f64::from(whole) + if half { 0.5 } else { 0.0 };
            let expected = if half && whole % 2 == 1 {
                i64::from(whole) + 1
            } else {
                i64::from(whole)
            };
            prop_assert_eq!(round_half_even(x), expected);
            prop_assert_eq!(round_half_even(-x), -expected);
        }

        #[test]
        fn orient_antisymmetry_and_cyclic(a in any_point(), b in any_point(), c in any_point()) {
            let o = orient2d_wide(a, b, c);
            prop_assert_eq!(o, -orient2d_wide(a, c, b));
            prop_assert_eq!(o, orient2d_wide(b, c, a));
            prop_assert_eq!(o, orient2d_wide(c, a, b));
            prop_assert_eq!(o.signum(), i128::from(orient2d(a, b, c).signum()));
        }

        #[test]
        fn contains_agrees_for_both_windings(
            a in small_point(), b in small_point(), c in small_point(), q in small_point()
        ) {
            let t = Triangle::new(a, b, c);
            let r = Triangle::new(a, c, b);
            prop_assert_eq!(t.contains(q), r.contains(q));
            prop_assert!(t.contains(a) && t.contains(b) && t.contains(c));
        }

        #[test]
        fn contains_implies_inside_bounding_box(
            a in small_point(), b in small_point(), c in small_point(), q in small_point()
        ) {
            let t = Triangle::new(a, b, c);
            if t.contains(q) {
                prop_assert!(q.x >= a.x.min(b.x).min(c.x) && q.x <= a.x.max(b.x).max(c.x));
                prop_assert!(q.y >= a.y.min(b.y).min(c.y) && q.y <= a.y.max(b.y).max(c.y));
            }
        }

        #[test]
        fn segment_predicates_are_symmetric(
            p1 in small_point(), p2 in small_point(), q1 in small_point(), q2 in small_point()
        ) {
            prop_assert_eq!(segments_cross(p1, p2, q1, q2), segments_cross(q1, q2, p1, p2));
            prop_assert_eq!(segments_cross(p1, p2, q1, q2), segments_cross(p2, p1, q1, q2));
            prop_assert_eq!(segments_intersect(p1, p2, q1, q2), segments_intersect(q1, q2, p1, p2));
            prop_assert_eq!(segments_intersect(p1, p2, q1, q2), segments_intersect(p2, p1, q2, q1));
            if segments_cross(p1, p2, q1, q2) {
                prop_assert!(segments_intersect(p1, p2, q1, q2));
            }
        }

        #[test]
        fn extreme_inputs_never_panic(
            a in any_point(), b in any_point(), c in any_point(), q in any_point()
        ) {
            let t = Triangle::new(a, b, c);
            let _ = (t.signed_area2(), t.contains(q), orient2d(a, b, c));
            let _ = (segments_cross(a, b, c, q), segments_intersect(a, b, c, q));
        }
    }
}
