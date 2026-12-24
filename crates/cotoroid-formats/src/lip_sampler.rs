// SPDX-License-Identifier: GPL-3.0-or-later

//! Engine-free sampling of KotOR LIP lip-sync tracks.
//!
//! Evaluates a sequence of mouth shape keyframes at an arbitrary time `t`,
//! producing a left shape, a right shape, and an interpolation blend factor
//! in `[0.0, 1.0]`.

use crate::lip::LipKeyframe;

/// The sampled mouth shape pair and blend factor at a given point in time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LipSample {
    /// Mouth shape of the left bracket keyframe (or held shape).
    pub left_shape: u8,
    /// Mouth shape of the right bracket keyframe (or held shape).
    pub right_shape: u8,
    /// Interpolation blend factor in `0.0..=1.0` representing the weight of `right_shape`.
    pub blend: f32,
}

impl LipSample {
    /// Create a sample with explicit left/right shapes and blend factor.
    #[must_use]
    pub const fn new(left_shape: u8, right_shape: u8, blend: f32) -> Self {
        Self {
            left_shape,
            right_shape,
            blend,
        }
    }

    /// Create a sample holding a single shape (`left == right`, `blend == 0.0`).
    #[must_use]
    pub const fn hold(shape: u8) -> Self {
        Self {
            left_shape: shape,
            right_shape: shape,
            blend: 0.0,
        }
    }

    /// Neutral rest pose: shape 0, blend 0.0.
    pub const REST: Self = Self::hold(0);

    /// Unpack into `(left_shape, right_shape, blend)`.
    #[must_use]
    pub const fn tuple(self) -> (u8, u8, f32) {
        (self.left_shape, self.right_shape, self.blend)
    }
}

impl Default for LipSample {
    fn default() -> Self {
        Self::REST
    }
}

impl From<(u8, u8, f32)> for LipSample {
    fn from((left, right, blend): (u8, u8, f32)) -> Self {
        Self::new(left, right, blend)
    }
}

impl From<LipSample> for (u8, u8, f32) {
    fn from(s: LipSample) -> Self {
        s.tuple()
    }
}

/// Shared scan over `n` keys given by accessors.
fn scan(
    n: usize,
    time: impl Fn(usize) -> f32,
    shape: impl Fn(usize) -> u8,
    p: f32,
) -> Option<LipSample> {
    if n == 0 || p.is_nan() {
        return None;
    }
    // First key `i` with `t[i] >= p`.
    let Some(i) = (0..n).find(|&i| time(i) >= p) else {
        return Some(LipSample::hold(shape(n - 1)));
    };
    if time(i) == p || i == 0 {
        return Some(LipSample::hold(shape(i)));
    }
    let (t0, t1) = (time(i - 1), time(i));
    let span = t1 - t0;
    let blend = if span > 0.0 {
        ((p - t0) / span).clamp(0.0, 1.0)
    } else {
        0.0
    };
    Some(LipSample::new(shape(i - 1), shape(i), blend))
}

/// Sample a sequence of LIP keyframes at phase `t` (seconds), by the
/// original game's rule.
///
/// Linear scan for the first key `i` with `time[i] >= t`:
///
/// * Returns `None` if `keyframes` is empty or `t` is NaN.
/// * No such key: holds the last key's shape.
/// * `time[i] == t`: shows key `i` exactly (`blend = 0.0`); at a group of
///   equal times that is the group's FIRST key.
/// * `i == 0`: holds key 0.
/// * Otherwise interpolates from key `i - 1` to key `i` with
///   `blend = (t - time[i-1]) / (time[i] - time[i-1])`.
///
/// Shapes are returned raw (16 and above are clamped by the frontend). Times
/// are expected to have passed `Lip::admit`; the scan itself accepts any
/// order and never panics.
#[must_use]
pub fn sample_lip(keyframes: &[LipKeyframe], t: f32) -> Option<LipSample> {
    scan(
        keyframes.len(),
        |i| keyframes[i].time,
        |i| keyframes[i].shape,
        t,
    )
}

/// Convenience function to sample from parallel `times` and `shapes` slices
/// `None` if empty, of different lengths, or `t` is NaN.
#[must_use]
pub fn sample_lip_slices(times: &[f32], shapes: &[u8], t: f32) -> Option<LipSample> {
    if times.len() != shapes.len() {
        return None;
    }
    scan(times.len(), |i| times[i], |i| shapes[i], t)
}

/// Convenience function to sample from raw `(time, shape)` tuples.
#[must_use]
pub fn sample_lip_raw(keyframes: &[(f32, u8)], t: f32) -> Option<LipSample> {
    scan(keyframes.len(), |i| keyframes[i].0, |i| keyframes[i].1, t)
}
