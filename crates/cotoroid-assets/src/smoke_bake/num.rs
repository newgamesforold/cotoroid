// SPDX-License-Identifier: GPL-3.0-or-later

//! Deterministic numerics for the smoke baker: a hash, seeded value noise and
//! an exponential built from basic IEEE operations only (ADR-0006 bans the
//! platform `exp`, whose last bit may differ between builds).

/// The SplitMix64 finaliser: a well-mixed 64-bit hash of `x`.
#[must_use]
pub(crate) fn mix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// A hash of a lattice point under a seed.
#[inline]
fn hash3(seed: u64, x: i32, y: i32, z: i32) -> u64 {
    // `as u32 as u64` keeps the sign bits of negative coordinates distinct.
    let mut h = mix64(seed ^ u64::from(x as u32));
    h = mix64(h ^ (u64::from(y as u32) << 21));
    mix64(h ^ (u64::from(z as u32) << 42))
}

/// A lattice value in [-1, 1].
#[inline]
fn lattice(seed: u64, x: i32, y: i32, z: i32) -> f32 {
    let h = hash3(seed, x, y, z) >> 40; // 24 bits
    (h as f32) * (2.0 / 16_777_215.0) - 1.0
}

/// The quintic fade 6t^5 - 15t^4 + 10t^3.
#[inline]
fn fade(t: f32) -> f32 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

/// Smooth value noise in about [-1, 1] at point `p` (one lattice cell per
/// unit).
#[must_use]
pub(crate) fn value_noise(seed: u64, p: [f32; 3]) -> f32 {
    let fl = [p[0].floor(), p[1].floor(), p[2].floor()];
    let i = [fl[0] as i32, fl[1] as i32, fl[2] as i32];
    let f = [p[0] - fl[0], p[1] - fl[1], p[2] - fl[2]];
    let w = [fade(f[0]), fade(f[1]), fade(f[2])];
    let mut acc = [0.0_f32; 4];
    for (k, a) in acc.iter_mut().enumerate() {
        let dy = (k & 1) as i32;
        let dz = (k >> 1) as i32;
        let v0 = lattice(seed, i[0], i[1] + dy, i[2] + dz);
        let v1 = lattice(seed, i[0] + 1, i[1] + dy, i[2] + dz);
        *a = v0 + (v1 - v0) * w[0];
    }
    let y0 = acc[0] + (acc[1] - acc[0]) * w[1];
    let y1 = acc[2] + (acc[3] - acc[2]) * w[1];
    y0 + (y1 - y0) * w[2]
}

/// Fractal sum of `octaves` value-noise octaves (gain 0.5, lacunarity 2),
/// normalised to about [-1, 1].
#[must_use]
pub(crate) fn fbm(seed: u64, p: [f32; 3], octaves: u32) -> f32 {
    let mut sum = 0.0;
    let mut amp = 1.0;
    let mut norm = 0.0;
    let mut freq = 1.0;
    for o in 0..octaves {
        let s = mix64(seed.wrapping_add(u64::from(o)));
        sum += amp * value_noise(s, [p[0] * freq, p[1] * freq, p[2] * freq]);
        norm += amp;
        amp *= 0.5;
        freq *= 2.0;
    }
    if norm > 0.0 { sum / norm } else { 0.0 }
}

/// `e^x` from basic operations: Cody-Waite range reduction and a degree-10
/// Taylor polynomial in `f64` (relative error far below one `f32` ulp).
/// Results are identical on every IEEE-754 platform.
#[must_use]
pub fn exp_det(x: f32) -> f32 {
    const LOG2_E: f64 = std::f64::consts::LOG2_E;
    const LN_2: f64 = std::f64::consts::LN_2;
    if x.is_nan() {
        return f32::NAN;
    }
    if x < -103.0 {
        return 0.0;
    }
    if x > 88.7 {
        return f32::INFINITY;
    }
    let x = f64::from(x);
    let n = (x * LOG2_E).round();
    let r = x - n * LN_2;
    let mut p = 1.0_f64;
    for k in (1..=10).rev() {
        p = 1.0 + p * r / f64::from(k);
    }
    // 2^n as an f64 (n is in [-149, 128], inside f64's normal range).
    let scale = f64::from_bits(((n as i64 + 1023) as u64) << 52);
    (p * scale) as f32
}

/// Hermite smoothstep of `x` between `e0` and `e1` (either order).
#[must_use]
pub(crate) fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[allow(clippy::disallowed_methods)] // the platform exp is the reference here
    fn exp_det_matches_the_platform_exp() {
        for i in -2000..=800 {
            let x = i as f32 * 0.05;
            let a = exp_det(x);
            let b = x.exp();
            let rel = ((a - b) / b.max(f32::MIN_POSITIVE)).abs();
            assert!(rel < 2e-6 || (a - b).abs() < 1e-37, "x={x} {a} {b}");
        }
        assert_eq!(exp_det(0.0), 1.0);
        assert_eq!(exp_det(-200.0), 0.0);
    }

    #[test]
    fn noise_is_bounded_and_seeded() {
        let mut differs = false;
        for i in 0..500 {
            let p = [i as f32 * 0.37, i as f32 * 0.11 - 3.0, i as f32 * 0.07];
            let a = fbm(1, p, 4);
            assert!((-1.0..=1.0).contains(&a));
            differs |= (a - fbm(2, p, 4)).abs() > 1e-3;
            assert_eq!(a.to_bits(), fbm(1, p, 4).to_bits());
        }
        assert!(differs);
    }
}
