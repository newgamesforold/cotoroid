// SPDX-License-Identifier: GPL-3.0-or-later

//! The get-up from the back (`specs/presentation.md` section 9c): a
//! clip Cotoroid composes from two of a humanoid supermodel's own clips,
//! because no KotOR humanoid has one.
//!
//! `prone` (`ANIMATION_LOOPING_PRONE`) holds a creature on its back, head
//! behind it. The models' authored rises (`getupdead`, `getupdead1`) start
//! face down, from the end of `die` and `die1`: blending `prone` into either
//! rolls the body over. A plain cross-fade from `prone` to a standing loop
//! lifts the body rigidly, like a board.
//!
//! The composed clip [`GETUP_BACK_CLIP`]:
//!
//! 1. starts on `prone`'s first frame,
//! 2. sits up over [`SIT_UP_SECONDS`] into the deepest crouch of
//!    `getfromgnd` (the pick-up-from-the-ground clip, at
//!    [`CROUCH_FRACTION`] of its length; 1.0 s of 2.17 s on `s_male02`),
//!    every channel interpolated between the two poses,
//! 3. then plays the rest of `getfromgnd` as authored, which rises from that
//!    crouch to standing.
//!
//! The asset converter writes the clip into a model's glTF when the model
//! (with its supermodels) has both sources; the core gives it the same length
//! ([`getup_back_length`]) so its timing stays the core's. Every number here
//! is Cotoroid's own (provisional, not from research).

/// The composed clip's name. Reserved: a model that names one of its own
/// animations so is refused by the converter.
pub const GETUP_BACK_CLIP: &str = "__cotoroid_getup_back";

/// The lying clip the rise starts from (its first frame).
pub const LYING_SOURCE: &str = "prone";

/// The clip whose crouch and rise end the get-up.
pub const CROUCH_SOURCE: &str = "getfromgnd";

/// Seconds from lying to the crouch.
pub const SIT_UP_SECONDS: f32 = 0.8;

/// Where the crouch is in [`CROUCH_SOURCE`], as a fraction of its length.
pub const CROUCH_FRACTION: f32 = 0.46;

/// The time in [`CROUCH_SOURCE`] (seconds) of the crouch, for a source of
/// `crouch_len` seconds.
#[must_use]
pub fn crouch_time(crouch_len: f32) -> f32 {
    crouch_len * CROUCH_FRACTION
}

/// The composed clip's length (seconds) for a [`CROUCH_SOURCE`] of
/// `crouch_len` seconds, or `None` when that length is not usable (not finite
/// or not positive).
#[must_use]
pub fn getup_back_length(crouch_len: f32) -> Option<f32> {
    (crouch_len.is_finite() && crouch_len > 0.0)
        .then(|| SIT_UP_SECONDS + (crouch_len - crouch_time(crouch_len)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn length_is_the_sit_up_and_the_rest_of_the_crouch_source() {
        let l = getup_back_length(2.0).unwrap();
        assert!((l - (SIT_UP_SECONDS + 2.0 * (1.0 - CROUCH_FRACTION))).abs() < 1e-6);
        assert!(getup_back_length(0.0).is_none());
        assert!(getup_back_length(-1.0).is_none());
        assert!(getup_back_length(f32::NAN).is_none());
        assert!(getup_back_length(f32::INFINITY).is_none());
    }

    #[test]
    fn the_crouch_is_inside_the_source() {
        let t = crouch_time(2.17);
        assert!(t > 0.0 && t < 2.17);
    }
}
