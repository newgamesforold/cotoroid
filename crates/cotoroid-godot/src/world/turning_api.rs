// SPDX-License-Identifier: GPL-3.0-or-later

//! The turning, turn-clip, slope-tilt and stride-cycle part of the
//! `CotoroidWorld` node: a
//! second `#[godot_api]` block, as `party_api.rs`, so these stay out of the
//! main one. The maths lives in [`crate::stepper::turning`]; the per-entity
//! state (the drawn yaw, the previous tilt target) is the scene's, in
//! `module.gd`. Presentation only.

use godot::prelude::*;

use super::CotoroidWorld;
use crate::stepper::turning::{
    TELEPORT_SNAP_M, TURN_ENTRY_RAD, tilt_blend, tilt_target, turn_duration_seconds,
    turn_remaining, turn_step,
};

#[godot_api(secondary)]
impl CotoroidWorld {
    /// One frame of the turn law: the yaw after `delta` seconds of
    /// turning from `current` toward `target` (both radians about +Y).
    /// `running` doubles the angular-rate factor.
    #[func]
    fn turn_step_yaw(&self, current: f32, target: f32, delta: f32, running: bool) -> f32 {
        turn_step(current, target, delta * 1000.0, running)
    }

    /// The signed shortest turn from `current` to `target` in radians
    /// (positive turns left).
    #[func]
    fn turn_remaining(&self, current: f32, target: f32) -> f32 {
        turn_remaining(current, target)
    }

    /// How long a turn of `angle` radians takes at `fps` frames per second,
    /// in seconds (documentation and smoke checks).
    #[func]
    fn turn_duration(&self, angle: f32, running: bool, fps: f32) -> f32 {
        if fps.is_finite() && fps > 0.0 {
            turn_duration_seconds(angle, running, 1000.0 / fps)
        } else {
            0.0
        }
    }

    /// The angle left to turn above which a standing entity plays its turn
    /// clip, in radians (15 degrees).
    #[func]
    fn turn_entry_threshold(&self) -> f32 {
        TURN_ENTRY_RAD
    }

    /// The distance in metres an entity must have jumped between two frames,
    /// beyond what running covers in that time, to count as a teleport: its
    /// drawn facing then snaps.
    #[func]
    fn turn_snap_distance(&self) -> f32 {
        TELEPORT_SNAP_M
    }

    /// The yaw entity `i` is turning toward, in radians about +Y: the core's
    /// facing in the latest snapshot, not interpolated (`entity_yaw` blends
    /// from the previous snapshot, which after a teleport is the old facing).
    #[func]
    fn entity_target_yaw(&self, i: i64) -> f32 {
        Self::index(i)
            .and_then(|i| self.stepper.as_ref()?.interpolated_yaw(i, 1.0))
            .unwrap_or(0.0) as f32
    }

    /// Whether entity `i` runs (the turn law doubles its factor).
    #[func]
    fn entity_turn_running(&self, i: i64) -> bool {
        Self::index(i)
            .and_then(|i| Some(self.stepper.as_ref()?.entity_turn_running(i)))
            .unwrap_or(false)
    }

    /// Whether entity `i` may play a turn clip: a living creature or the
    /// player that stands still with no gait loop and no cue.
    #[func]
    fn entity_turn_clip_allowed(&self, i: i64) -> bool {
        Self::index(i)
            .and_then(|i| Some(self.stepper.as_ref()?.entity_turn_clip_allowed(i)))
            .unwrap_or(false)
    }

    /// Whether the drawn body of entity `i` leans onto the walkmesh under it
    /// (a non-humanoid creature; humanoids stay upright).
    #[func]
    fn entity_tilts(&self, i: i64) -> bool {
        Self::index(i)
            .and_then(|i| Some(self.stepper.as_ref()?.entity_tilts(i)))
            .unwrap_or(false)
    }

    /// The unit normal of the walkable face under entity `i` in Godot axes,
    /// or the zero vector when there is none.
    #[func]
    fn entity_ground_normal(&self, i: i64) -> Vector3 {
        Self::index(i)
            .and_then(|i| self.stepper.as_ref()?.entity_ground_normal_m(i))
            .map_or(Vector3::ZERO, |n| Vector3::new(n[0], n[1], n[2]))
    }

    /// The tilt target for a surface normal: the rotation that takes
    /// +Y onto it. The zero vector gives the identity.
    #[func]
    fn tilt_target(&self, normal: Vector3) -> Quaternion {
        let q = tilt_target([normal.x, normal.y, normal.z]);
        Quaternion::new(q[0], q[1], q[2], q[3])
    }

    /// The displayed tilt: halfway between the `previous` target and
    /// the new `target`, spherically. The caller keeps `target`, not the
    /// result, for the next update.
    #[func]
    fn tilt_blend(&self, previous: Quaternion, target: Quaternion) -> Quaternion {
        let q = tilt_blend(
            [previous.x, previous.y, previous.z, previous.w],
            [target.x, target.y, target.z, target.w],
        );
        Quaternion::new(q[0], q[1], q[2], q[3])
    }

    /// The measured ground speed of entity `i` in metres per second (x) and
    /// the ground distance of one cycle of its walk or run clip in metres (y,
    /// 0 when `appearance.2da` gives none): the stride rate is
    /// `x * clip length / y`. `(0, 0)` without a gait.
    #[func]
    fn entity_stride_cycle(&self, i: i64) -> Vector2 {
        Self::index(i)
            .and_then(|i| self.stepper.as_ref()?.entity_stride_cycle(i))
            .map_or(Vector2::ZERO, |c| {
                Vector2::new(c.measured_mps as f32, c.cycle_m.unwrap_or(0.0) as f32)
            })
    }
}
