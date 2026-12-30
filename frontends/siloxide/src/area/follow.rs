// SPDX-License-Identifier: GPL-3.0-or-later
//! After a scene the core may still turn the leader back for a moment. A camera that has just been put behind them stays there
//! meanwhile: the rules of `_follow_behind` in `module.gd`.

use std::f32::consts::{PI, TAU};

use cotoroid_core::dialogue::FACING_HANDOVER_TICKS;
use siloxide::prelude::Vec3;

use crate::fx::scene::TICKS;

/// The leader has walked off if they are this far from where they were, in metres.
const WALKED: f32 = 0.1;
/// The camera has been turned by someone else from this on, in radians.
const TURNED: f32 = 1e-3;

/// The camera that stays behind the leader.
#[derive(Debug, Clone, Copy)]
pub struct Follow {
    left: f32,
    /// Where this turned the camera last.
    yaw: f32,
    at: Vec3,
}

impl Follow {
    /// The camera has been put behind someone who stands `at` and faces `yaw`.
    #[must_use]
    pub fn behind(yaw: f32, at: Vec3) -> Self {
        Self {
            left: (FACING_HANDOVER_TICKS as f64 / TICKS) as f32,
            yaw,
            at,
        }
    }

    /// Where the camera is to be, which now is at `camera`, while the leader stands `at` and faces `facing`. `None` if it is over:
    /// the time has passed, the camera was turned or the leader walks.
    pub fn step(&mut self, delta: f32, camera: f32, at: Vec3, facing: f32) -> Option<f32> {
        self.left -= delta;
        let turned = (camera - self.yaw + PI).rem_euclid(TAU) - PI;
        if self.left <= 0.0 || turned.abs() > TURNED || at.distance(self.at) > WALKED {
            return None;
        }
        self.yaw = facing;
        Some(facing)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_camera_follows_until_someone_else_moves_it_or_the_leader() {
        let mut follow = Follow::behind(1.0, Vec3::ZERO);
        assert_eq!(follow.step(0.1, 1.0, Vec3::ZERO, 2.0), Some(2.0));
        assert_eq!(follow.step(0.1, 2.0 - TAU, Vec3::ZERO, 2.5), Some(2.5));
        assert_eq!(follow.step(0.1, 0.0, Vec3::ZERO, 3.0), None, "turned");
        let mut follow = Follow::behind(1.0, Vec3::ZERO);
        assert_eq!(follow.step(0.1, 1.0, Vec3::X, 2.0), None, "walked");
        let mut follow = Follow::behind(1.0, Vec3::ZERO);
        assert_eq!(follow.step(1.6, 1.0, Vec3::ZERO, 2.0), None, "late");
    }
}
