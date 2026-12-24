// SPDX-License-Identifier: GPL-3.0-or-later

//! Exact swept collision tests for the real minigames (ADR-0049 decision 5).
//!
//! All arithmetic is integer: squared distances and rational parameters run
//! in `i128`. Coordinates and radii are millimetres. To keep every product
//! inside `i128`, inputs are clamped to `+/-2^28` mm (268 km, far beyond any
//! course); clamping never panics and only matters for absurd inputs.

const LIMIT: i64 = 1 << 28;

fn clamp3(p: [i64; 3]) -> [i128; 3] {
    p.map(|c| i128::from(c.clamp(-LIMIT, LIMIT)))
}

fn radius(r: i64) -> i128 {
    i128::from(r.clamp(0, LIMIT))
}

fn dot(a: [i128; 3], b: [i128; 3]) -> i128 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// True when two spheres, each moving linearly from its start to its end over
/// the tick, come within `ra + rb` at any time in `[0, 1]`. Negative radii
/// count as 0. Works in the relative frame (`d0 = a0 - b0`,
/// `dv = (a1 - a0) - (b1 - b0)`) with the closest approach of the segment to
/// the origin compared exactly, so a fast craft cannot tunnel through a pad.
#[must_use]
pub fn sphere_sphere_swept(
    a0: [i64; 3],
    a1: [i64; 3],
    ra: i64,
    b0: [i64; 3],
    b1: [i64; 3],
    rb: i64,
) -> bool {
    let (a0, a1, b0, b1) = (clamp3(a0), clamp3(a1), clamp3(b0), clamp3(b1));
    let reach = radius(ra) + radius(rb);
    let r2 = reach * reach;
    let d0 = [a0[0] - b0[0], a0[1] - b0[1], a0[2] - b0[2]];
    let dv = [
        (a1[0] - a0[0]) - (b1[0] - b0[0]),
        (a1[1] - a0[1]) - (b1[1] - b0[1]),
        (a1[2] - a0[2]) - (b1[2] - b0[2]),
    ];
    let d0d0 = dot(d0, d0);
    let vv = dot(dv, dv);
    if d0d0 <= r2 || vv == 0 {
        return d0d0 <= r2;
    }
    let dv_d0 = dot(d0, dv);
    if dv_d0 >= 0 {
        // Moving away from the closest point: the start was the nearest.
        return false;
    }
    if -dv_d0 >= vv {
        // The closest point is at or past the end.
        let d1 = [d0[0] + dv[0], d0[1] + dv[1], d0[2] + dv[2]];
        return dot(d1, d1) <= r2;
    }
    // Interior minimum: |d0|^2 - (d0.dv)^2 / |dv|^2 <= r^2.
    d0d0 * vv - dv_d0 * dv_d0 <= r2 * vv
}

/// A fraction `n / d` with `d > 0`.
type Frac = (i128, i128);

fn frac_le(a: Frac, b: Frac) -> bool {
    a.0 * b.1 <= b.0 * a.1
}

/// True when a sphere of radius `r` whose centre moves `p0 -> p1` touches the
/// box `[bmin, bmax]` at any time. The segment is tested against the box
/// inflated by `r` on every axis (exact slab test with rational parameters),
/// so corners are treated as square: conservative by at most `r * (sqrt 3 - 1)`.
/// Swapped minimum and maximum are normalised; a negative `r` counts as 0.
#[must_use]
pub fn sphere_box_swept(
    p0: [i64; 3],
    p1: [i64; 3],
    r: i64,
    bmin: [i64; 3],
    bmax: [i64; 3],
) -> bool {
    let (p0, p1) = (clamp3(p0), clamp3(p1));
    let (b0, b1) = (clamp3(bmin), clamp3(bmax));
    let r = radius(r);
    let mut t_in: Frac = (0, 1);
    let mut t_out: Frac = (1, 1);
    for axis in 0..3 {
        let lo = b0[axis].min(b1[axis]) - r;
        let hi = b0[axis].max(b1[axis]) + r;
        let d = p1[axis] - p0[axis];
        if d == 0 {
            if p0[axis] < lo || p0[axis] > hi {
                return false;
            }
            continue;
        }
        let (mut a, mut b): (Frac, Frac) = if d > 0 {
            ((lo - p0[axis], d), (hi - p0[axis], d))
        } else {
            ((p0[axis] - hi, -d), (p0[axis] - lo, -d))
        };
        if !frac_le(a, b) {
            std::mem::swap(&mut a, &mut b);
        }
        if frac_le(t_in, a) {
            t_in = a;
        }
        if frac_le(b, t_out) {
            t_out = b;
        }
        if !frac_le(t_in, t_out) {
            return false;
        }
    }
    frac_le(t_in, t_out)
}

#[cfg(test)]
mod tests {
    use super::super::fixed::{div_round_half_even, rotate_q30};
    use super::*;
    use proptest::prelude::*;

    /// A shot (no radius of its own) hits a fighter whose
    /// `Sphere_Radius` is 20 m when its swept segment passes within 20 m, and not
    /// beyond, however far the shot moves in one tick.
    #[test]
    fn a_shot_hits_within_the_target_s_sphere_radius_along_its_whole_step() {
        let (from, to) = ([0, 0, 0], [0, 300_000, 0]);
        let at = |x: i64| [x, 150_000, 0];
        assert!(sphere_sphere_swept(
            from,
            to,
            0,
            at(19_900),
            at(19_900),
            20_000
        ));
        assert!(!sphere_sphere_swept(
            from,
            to,
            0,
            at(20_100),
            at(20_100),
            20_000
        ));
        // The fighter is passed between the two ends of the step.
        assert!(sphere_sphere_swept(from, to, 0, at(0), at(0), 20_000));
    }

    #[test]
    fn spheres_basic_cases() {
        let o = [0, 0, 0];
        assert!(sphere_sphere_swept(o, o, 100, [150, 0, 0], [150, 0, 0], 50));
        assert!(!sphere_sphere_swept(
            o,
            o,
            100,
            [151, 0, 0],
            [151, 0, 0],
            50
        ));
        // Negative radii count as 0.
        assert!(sphere_sphere_swept(o, o, -5, o, o, -5));
        // Passing by at the exact reach touches; one mm further does not.
        assert!(sphere_sphere_swept(
            [-1000, 500, 0],
            [1000, 500, 0],
            300,
            o,
            o,
            200
        ));
        assert!(!sphere_sphere_swept(
            [-1000, 501, 0],
            [1000, 501, 0],
            300,
            o,
            o,
            200
        ));
        // Moving apart never hits.
        assert!(!sphere_sphere_swept(
            [1000, 0, 0],
            [5000, 0, 0],
            10,
            o,
            o,
            10
        ));
        // Both move, meeting mid-tick.
        assert!(sphere_sphere_swept(
            [-1000, 0, 0],
            [1000, 0, 0],
            10,
            [1000, 0, 0],
            [-1000, 0, 0],
            10
        ));
    }

    #[test]
    fn boxes_basic_cases() {
        let (bmin, bmax) = ([0, 0, 0], [1000, 1000, 1000]);
        assert!(sphere_box_swept(
            [-500, 500, 500],
            [-500, 500, 500],
            500,
            bmin,
            bmax
        ));
        assert!(!sphere_box_swept(
            [-501, 500, 500],
            [-501, 500, 500],
            500,
            bmin,
            bmax
        ));
        // Through the box without an endpoint inside.
        assert!(sphere_box_swept(
            [-5000, 500, 500],
            [6000, 500, 500],
            0,
            bmin,
            bmax
        ));
        assert!(!sphere_box_swept(
            [-5000, 1500, 500],
            [6000, 1500, 500],
            0,
            bmin,
            bmax
        ));
        // Swapped bounds.
        assert!(sphere_box_swept(
            [500, 500, 500],
            [500, 500, 500],
            0,
            bmax,
            bmin
        ));
        // Backwards motion.
        assert!(sphere_box_swept(
            [6000, 500, 500],
            [-5000, 500, 500],
            0,
            bmin,
            bmax
        ));
        // Corner treated as square.
        assert!(sphere_box_swept(
            [-100, -100, 500],
            [-100, -100, 500],
            100,
            bmin,
            bmax
        ));
    }

    proptest! {
        #[test]
        fn a_fast_craft_does_not_tunnel_through_a_small_sphere(
            speed in 5_000_i64..40_000,
            ra in 0_i64..2_000,
            rb in 3_000_i64..5_000,
            off in -7_000_i64..7_000,
            dir in 0_usize..3,
        ) {
            // A pad straight on the craft's path: the craft starts before it
            // and ends beyond it within one tick.
            let pad = [0_i64; 3];
            let mut start = [0_i64; 3];
            let mut end = [0_i64; 3];
            start[dir] = -speed / 2;
            end[dir] = speed - speed / 2;
            // Lateral offset kept within the combined radius.
            let lat = (dir + 1) % 3;
            let off = off.clamp(-(ra + rb), ra + rb);
            start[lat] = off;
            end[lat] = off;
            prop_assert!(sphere_sphere_swept(start, end, ra, pad, pad, rb));
            // The reverse frame (pad moving through a still craft) agrees.
            let neg = |p: [i64; 3]| p.map(|c| -c);
            prop_assert!(sphere_sphere_swept(pad, pad, rb, neg(start), neg(end), ra));
        }

        #[test]
        fn swept_box_agrees_with_dense_sampling(
            p0 in proptest::array::uniform3(-6_000_i64..6_000),
            p1 in proptest::array::uniform3(-6_000_i64..6_000),
            r in 2_i64..2_000,
            c in proptest::array::uniform3(-3_000_i64..3_000),
            e in proptest::array::uniform3(1_i64..2_000),
        ) {
            const N: i128 = 128;
            let bmin = [c[0] - e[0], c[1] - e[1], c[2] - e[2]];
            let bmax = [c[0] + e[0], c[1] + e[1], c[2] + e[2]];
            let hit = sphere_box_swept(p0, p1, r, bmin, bmax);
            let mut euclid_touch = false;
            let mut near_inflated = false;
            for k in 0..=N {
                let mut d2 = 0_i128;
                let mut within = true;
                for a in 0..3 {
                    let d = i128::from(p1[a] - p0[a]);
                    let s = i128::from(p0[a]) + div_round_half_even(d * k, N);
                    // Slack: the true hit parameter is within 1/N of a sample
                    // (|d|/N per axis), plus 1 mm of sample rounding.
                    let slack = i128::from(r) + (d.abs() + N - 1) / N + 1;
                    let gap = (i128::from(bmin[a]) - s).max(s - i128::from(bmax[a])).max(0);
                    d2 += gap * gap;
                    within &= gap <= slack;
                }
                // The sample's Euclidean distance to the box, with 1 mm spare.
                if d2 <= i128::from(r - 1) * i128::from(r - 1) {
                    euclid_touch = true;
                }
                near_inflated |= within;
            }
            // A sample that truly touches the sphere (rounded by at most 1 mm
            // per axis, hence the spare) lies within reach of the segment, and
            // the square-inflated test over-approximates the Euclidean touch,
            // so the exact test must report a hit.
            if euclid_touch {
                prop_assert!(hit);
            }
            // A hit means the segment enters the square-inflated box, and some
            // sample is within 1/N of that point, i.e. inside the box inflated
            // by the slack above.
            if hit {
                prop_assert!(near_inflated);
            }
        }

        #[test]
        fn extreme_coordinates_do_not_overflow(
            a in proptest::array::uniform3(any::<i64>()),
            b in proptest::array::uniform3(-(i64::MAX / 4)..i64::MAX / 4),
            c in proptest::array::uniform3(any::<i32>()),
            r in any::<i64>(),
        ) {
            let widen = c.map(i64::from);
            let _ = sphere_sphere_swept(a, b, r, widen, a, r);
            let _ = sphere_sphere_swept(
                [i64::MAX; 3], [i64::MIN; 3], i64::MAX, [i64::MIN; 3], [i64::MAX; 3], i64::MAX,
            );
            let _ = sphere_box_swept(a, b, r, widen, b);
            let _ = sphere_box_swept([i64::MIN; 3], [i64::MAX; 3], i64::MIN, [i64::MAX; 3], [i64::MIN; 3]);
            let _ = rotate_q30([i32::MAX, i32::MIN, i32::MAX, i32::MIN], a);
        }
    }
}
