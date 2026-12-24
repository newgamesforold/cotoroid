// SPDX-License-Identifier: GPL-3.0-or-later

//! The turn law, turn clips and slope tilt of the drawn body .
//!
//! Presentation only: the core keeps its instant facing (the original
//! reports the target facing at once while the body lags) and moves an entity
//! along its heading without waiting for the turn. Nothing here
//! reaches the core, the protocol or a save.
//!
//! * **Turn law.** With `d` the dot product of the drawn and the target
//!   planar direction, the factor is `clamp(3 * (1 - d), 0.55, 1)` (the
//!   unclamped value is doubled while the entity runs), and a frame of
//!   `delta_ms` turns the body by at most `delta_ms * 0.004 * factor` radians,
//!   or onto the target when that is closer. A 180 degree turn takes about
//!   0.93 s, or 0.89 s running. This replaces the conversation-only
//!   exponential ease for every entity.
//! * **Turn clips (15 degree entry threshold).** An entity that
//!   stands still (no gait, no cue) and has more than
//!   [`TURN_ENTRY_RAD`] left to turn plays its `turnleft` or `turnright` clip
//!   until the turn ends. [`Stepper::entity_turn_clip_allowed`] says whether
//!   the entity may; the frontend decides from the angle left.
//! * **Slope tilt.** A non-humanoid creature (`modeltype` `S` or `L`)
//!   leans onto the walkmesh face under it. [`Stepper::entity_ground_normal_m`]
//!   reads that face's normal from the core's walkmesh (read only) and
//!   [`tilt_target`] and [`tilt_blend`] build the quaternion; the displayed
//!   tilt is the spherical interpolation halfway between the previous target
//!   and the new one, and the frontend keeps the new target, not the output.
//!
//! Where the original leaves something UNKNOWN (the clip names, which side a
//! clip turns toward, whether non-humanoid creatures play a turn clip, the
//! teleport distance) the choices are marked provisional and are not yet checked.

// Presentation-only float maths (cosine, sine, arccosine) on the drawn pose; nothing
// here reaches the core or a hash. See ADR-0006.
#![allow(clippy::disallowed_methods)]

use std::f32::consts::{PI, TAU};

use cotoroid_protocol::{EntityKind, Gait};

use super::Stepper;

/// Radians of turn per millisecond at full rate.
pub const TURN_RATE_PER_MS: f32 = 0.004;

/// Smallest and largest angular-rate factor.
pub const TURN_FACTOR_MIN: f32 = 0.55;
/// See [`TURN_FACTOR_MIN`].
pub const TURN_FACTOR_MAX: f32 = 1.0;

/// A turn of more than this many radians (15 degrees) from rest plays a turn
/// clip. It is the entry threshold of the clip, not a snap threshold.
pub const TURN_ENTRY_RAD: f32 = 0.261_799_4;

/// Distance in metres by which an entity must have moved between two frames,
/// beyond what a run could cover in that time, for the move to count as a
/// teleport (**provisional**): the drawn facing then snaps instead of turning.
pub const TELEPORT_SNAP_M: f32 = 1.0;

/// Wraps an angle to `(-pi, pi]`.
#[must_use]
pub fn wrap_angle(angle: f32) -> f32 {
    let wrapped = angle.rem_euclid(TAU);
    if wrapped > PI { wrapped - TAU } else { wrapped }
}

/// The signed shortest turn from `current` to `target`, in `(-pi, pi]`
/// (positive turns left, counter-clockwise seen from above).
#[must_use]
pub fn turn_remaining(current: f32, target: f32) -> f32 {
    wrap_angle(target - current)
}

/// One frame of the turn law: the yaw after `delta_ms` milliseconds of
/// turning from `current` toward `target`. `running` doubles the unclamped
/// factor. A non-finite input leaves the yaw where it is.
#[must_use]
pub fn turn_step(current: f32, target: f32, delta_ms: f32, running: bool) -> f32 {
    if !(current.is_finite() && target.is_finite() && delta_ms.is_finite()) || delta_ms <= 0.0 {
        return current;
    }
    let remaining = turn_remaining(current, target);
    let d = remaining.cos();
    let raw = 3.0 * (1.0 - d) * if running { 2.0 } else { 1.0 };
    let factor = raw.clamp(TURN_FACTOR_MIN, TURN_FACTOR_MAX);
    // The step is bounded to steps no greater than pi.
    let step = (delta_ms * TURN_RATE_PER_MS * factor).min(PI);
    if remaining.abs() <= step {
        target
    } else {
        wrap_angle(current + step.copysign(remaining))
    }
}

/// How long a turn of `angle` radians takes when updated every `frame_ms`
/// milliseconds, in seconds (a test and documentation helper: the frontend
/// steps the law frame by frame).
#[must_use]
pub fn turn_duration_seconds(angle: f32, running: bool, frame_ms: f32) -> f32 {
    let target = wrap_angle(angle);
    let mut current = 0.0;
    let mut frames = 0_u32;
    while current != target && frames < 100_000 {
        current = turn_step(current, target, frame_ms, running);
        frames += 1;
    }
    frames as f32 * frame_ms / 1000.0
}

/// The unit normal of a walkmesh face, in frontend axes (x, up, -y), from its
/// three corners in core millimetres. Points up whatever the winding. `None`
/// for a face with no area.
#[must_use]
pub fn face_normal_frontend(corners: [[i32; 3]; 3]) -> Option<[f32; 3]> {
    let [a, b, c] = corners.map(|p| p.map(f64::from));
    let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    let mut n = [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ];
    if n[2] < 0.0 {
        n = n.map(|x| -x);
    }
    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    if len < 1e-9 {
        return None;
    }
    Some([
        (n[0] / len) as f32,
        (n[2] / len) as f32,
        (-n[1] / len) as f32,
    ])
}

/// The tilt target for a surface normal: the quaternion `(x, y, z, w)`
/// of the shortest rotation that takes +Y onto `normal`. A zero, non-finite or
/// downward normal gives the identity.
#[must_use]
pub fn tilt_target(normal: [f32; 3]) -> [f32; 4] {
    const IDENTITY: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
    if !normal.iter().all(|c| c.is_finite()) {
        return IDENTITY;
    }
    let len = (normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2]).sqrt();
    if len < 1e-6 {
        return IDENTITY;
    }
    let n = normal.map(|c| c / len);
    // axis = Y x n, w = 1 + Y . n, then normalised.
    let q = [n[2], 0.0, -n[0], 1.0 + n[1]];
    let q_len = (q[0] * q[0] + q[2] * q[2] + q[3] * q[3]).sqrt();
    if q_len < 1e-6 {
        return IDENTITY;
    }
    q.map(|c| c / q_len)
}

/// The displayed tilt: the spherical interpolation halfway between the
/// previous target and the new one, using the equivalent sign of the second
/// quaternion when the dot product is negative.
#[must_use]
pub fn tilt_blend(previous: [f32; 4], target: [f32; 4]) -> [f32; 4] {
    let mut b = target;
    let mut dot: f32 = previous.iter().zip(b).map(|(x, y)| x * y).sum();
    if dot < 0.0 {
        b = b.map(|c| -c);
        dot = -dot;
    }
    let (wa, wb) = if dot > 0.9995 {
        (0.5, 0.5)
    } else {
        let theta = dot.clamp(-1.0, 1.0).acos();
        let sin = theta.sin();
        (((1.0 - 0.5) * theta).sin() / sin, (0.5 * theta).sin() / sin)
    };
    let q: [f32; 4] = std::array::from_fn(|i| previous[i] * wa + b[i] * wb);
    let len = q.iter().map(|c| c * c).sum::<f32>().sqrt();
    if len < 1e-6 {
        previous
    } else {
        q.map(|c| c / len)
    }
}

impl Stepper {
    /// Whether entity `index` runs (the turn law doubles its factor).
    #[must_use]
    pub fn entity_turn_running(&self, index: usize) -> bool {
        self.entity_view(index)
            .is_some_and(|v| v.gait == Some(Gait::Run))
    }

    /// Whether entity `index` may play a turn clip: a living creature or the
    /// player that stands still, with no gait loop and no cue (a scripted
    /// animation, an attack or a death) in progress.
    #[must_use]
    pub fn entity_turn_clip_allowed(&self, index: usize) -> bool {
        let Some(view) = self.entity_view(index) else {
            return false;
        };
        if view.dead || !matches!(view.kind, EntityKind::Creature | EntityKind::Player) {
            return false;
        }
        self.entity_animation_state(index)
            .is_some_and(|s| s.serial == 0 && !s.locomotion)
    }

    /// Whether the drawn body of entity `index` leans onto the walkmesh under
    /// it: a non-humanoid creature (`modeltype` `S` or `L`). Humanoids (body
    /// and head models) stay upright, which is our design (`TN-`).
    #[must_use]
    pub fn entity_tilts(&self, index: usize) -> bool {
        self.entity_view(index)
            .is_some_and(|v| v.kind == EntityKind::Creature && self.world.is_simple_creature(v.id))
    }

    /// The unit normal of the walkable face under entity `index`, in frontend
    /// axes, read from the core's walkmesh. `None` without a walkmesh or off
    /// the walkable mesh.
    #[must_use]
    pub fn entity_ground_normal_m(&self, index: usize) -> Option<[f32; 3]> {
        let view = self.entity_view(index)?;
        let mesh = self.world.walkmesh()?;
        let at = |v: i64| i32::try_from(v).unwrap_or(if v < 0 { i32::MIN } else { i32::MAX });
        let face = mesh.locate_walkable([
            at(view.position.x_mm),
            at(view.position.y_mm),
            at(view.position.z_mm),
        ])?;
        face_normal_frontend(mesh.face_corners(face)?)
    }
}

#[cfg(test)]
mod tests {
    use super::super::StepperConfig;
    use super::*;

    /// Runs the law at a fixed frame length until it arrives.
    fn seconds_for(angle_deg: f32, running: bool, frame_ms: f32) -> f32 {
        turn_duration_seconds(angle_deg.to_radians(), running, frame_ms)
    }

    #[test]
    fn a_half_turn_takes_about_0_93_s_and_0_89_s_running() {
        // Small-update estimates, at 60 and 144 frames per second.
        for frame_ms in [1000.0 / 60.0, 1000.0 / 144.0] {
            let walk = seconds_for(180.0, false, frame_ms);
            let run = seconds_for(180.0, true, frame_ms);
            assert!((0.90..=0.97).contains(&walk), "walk {walk} at {frame_ms}");
            assert!((0.86..=0.93).contains(&run), "run {run} at {frame_ms}");
            assert!(run < walk, "running turns faster");
        }
    }

    #[test]
    fn the_law_has_the_spec_factor_and_floor() {
        // A quarter turn is d = 0, so the factor is 1: 4 rad/s.
        let t = turn_step(0.0, PI / 2.0, 10.0, false);
        assert!((t - 0.04).abs() < 1e-6, "{t}");
        // A small angle sits on the floor of 0.55: 2.2 rad/s.
        let t = turn_step(0.0, 0.2, 10.0, false);
        assert!((t - 0.022).abs() < 1e-6, "{t}");
        // Reaches the target when the rest is no more than the step.
        assert_eq!(turn_step(0.0, 0.01, 10.0, false), 0.01);
        // The step is never above pi, and it takes the short way round.
        let t = turn_step(0.1, TAU - 0.1, 1.0, false);
        assert!(t < 0.1 && t > -0.2, "{t}");
    }

    #[test]
    fn bad_input_changes_nothing() {
        assert_eq!(turn_step(0.5, 1.0, 0.0, false), 0.5);
        assert_eq!(turn_step(0.5, 1.0, -3.0, false), 0.5);
        assert_eq!(turn_step(0.5, f32::NAN, 10.0, false), 0.5);
        assert_eq!(turn_step(0.5, 1.0, f32::INFINITY, false), 0.5);
    }

    #[test]
    fn remaining_angle_is_signed_and_short() {
        assert!((turn_remaining(0.0, 0.5) - 0.5).abs() < 1e-6);
        assert!((turn_remaining(0.1, TAU - 0.1) + 0.2).abs() < 1e-5);
        assert!((turn_remaining(0.0, PI).abs() - PI).abs() < 1e-6);
        assert!(TURN_ENTRY_RAD > 14.99_f32.to_radians() && TURN_ENTRY_RAD < 15.01_f32.to_radians());
    }

    #[test]
    fn a_face_normal_points_up_and_follows_the_slope() {
        // Flat.
        let n = face_normal_frontend([[0, 0, 0], [1000, 0, 0], [0, 1000, 0]]).unwrap();
        assert!((n[1] - 1.0).abs() < 1e-6 && n[0].abs() < 1e-6 && n[2].abs() < 1e-6);
        // Rising by 500 mm over 1000 mm along +x (core): the normal leans to
        // -x, in either winding.
        for corners in [
            [[0, 0, 0], [1000, 0, 500], [0, 1000, 0]],
            [[0, 0, 0], [0, 1000, 0], [1000, 0, 500]],
        ] {
            let n = face_normal_frontend(corners).unwrap();
            assert!((n[0] + 0.447_21).abs() < 1e-4, "{n:?}");
            assert!((n[1] - 0.894_43).abs() < 1e-4, "{n:?}");
            assert!(n[2].abs() < 1e-6, "{n:?}");
        }
        // Rising along core +y leans to frontend +z (core y is frontend -z).
        let n = face_normal_frontend([[0, 0, 0], [1000, 0, 0], [0, 1000, 500]]).unwrap();
        assert!(n[2] > 0.4 && n[0].abs() < 1e-6, "{n:?}");
        // No area.
        assert_eq!(
            face_normal_frontend([[0, 0, 0], [1000, 0, 0], [2000, 0, 0]]),
            None
        );
    }

    #[test]
    fn the_tilt_target_takes_up_onto_the_normal() {
        assert_eq!(tilt_target([0.0, 1.0, 0.0]), [0.0, 0.0, 0.0, 1.0]);
        assert_eq!(tilt_target([0.0, 0.0, 0.0]), [0.0, 0.0, 0.0, 1.0]);
        assert_eq!(tilt_target([f32::NAN, 1.0, 0.0]), [0.0, 0.0, 0.0, 1.0]);
        // A 30 degree lean toward +x: a rotation of 30 degrees about -z.
        let a = 30.0_f32.to_radians();
        let q = tilt_target([a.sin(), a.cos(), 0.0]);
        let half = a / 2.0;
        assert!((q[2] + half.sin()).abs() < 1e-5, "{q:?}");
        assert!((q[3] - half.cos()).abs() < 1e-5, "{q:?}");
        assert!(q[0].abs() < 1e-6 && q[1].abs() < 1e-6);
    }

    #[test]
    fn the_displayed_tilt_is_halfway_and_the_next_update_arrives() {
        let flat = tilt_target([0.0, 1.0, 0.0]);
        let a = 30.0_f32.to_radians();
        let slope = tilt_target([a.sin(), a.cos(), 0.0]);
        // The target steps from flat to 30 degrees: the shown tilt is 15.
        let shown = tilt_blend(flat, slope);
        let angle = |q: [f32; 4]| 2.0 * q[3].clamp(-1.0, 1.0).acos().to_degrees();
        assert!((angle(shown) - 15.0).abs() < 0.01, "{}", angle(shown));
        // The retained value is the target, so an unchanged target reaches it.
        let shown = tilt_blend(slope, slope);
        assert!((angle(shown) - 30.0).abs() < 0.01, "{}", angle(shown));
        // Equivalent quaternion signs give the same blend.
        let negated = slope.map(|c| -c);
        let a = tilt_blend(flat, slope);
        let b = tilt_blend(flat, negated);
        assert!(a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-5));
    }

    fn module_stepper() -> Stepper {
        let manager = cotoroid_core::synthetic::manager().unwrap();
        let loaded =
            cotoroid_core::load_module(&manager, cotoroid_core::synthetic::SYNTHETIC_MODULE, 0)
                .unwrap();
        Stepper::with_world(loaded.world, StepperConfig::new(0))
    }

    #[test]
    fn the_ground_normal_comes_from_the_walkmesh_under_the_entity() {
        let s = module_stepper();
        let player = s.player_index().unwrap();
        let n = s
            .entity_ground_normal_m(player)
            .expect("the player stands on the walkmesh");
        let len = n.iter().map(|c| c * c).sum::<f32>().sqrt();
        assert!((len - 1.0).abs() < 1e-5 && n[1] > 0.0, "{n:?}");
        assert_eq!(s.entity_ground_normal_m(9999), None);
    }

    #[test]
    fn the_player_stands_still_and_may_turn_but_does_not_tilt() {
        let s = module_stepper();
        let player = s.player_index().unwrap();
        assert!(s.entity_turn_clip_allowed(player));
        assert!(!s.entity_turn_running(player));
        assert!(!s.entity_tilts(player), "a humanoid stays upright");
        assert!(!s.entity_turn_clip_allowed(9999));
    }
}
