// SPDX-License-Identifier: GPL-3.0-or-later
//! The player's camera: behind the leader, turned and moved by the player, and never inside a wall.

use std::f32::consts::{PI, TAU};

use cotoroid_frontend::stepper::Stepper;
use cotoroid_protocol::AreaCameraStyleView;
use glam::{Vec2, Vec3};
use siloxide::asset::Ray;
use siloxide::prelude::*;
use siloxide::world::{KeepClear, Orbit as Shot};

/// Walls of rooms.
pub const ROOM: u32 = 1;
/// Closed doors.
pub const DOOR: u32 = 2;
/// Doors that swing open, which hide things but do not push the camera.
pub const SWINGING: u32 = 4;
/// What glows in rooms, and the glass of windows, which is drawn the same way. See [`stops`].
pub const GLOW: u32 = 8;

/// How high above the feet the camera looks, in metres.
pub const TARGET_HEIGHT: f32 = 1.2;
/// Where a creature's own camera sits above its feet. Provisional.
const CREATURE_CAMERA_HEIGHT: f32 = 1.6;
const DEFAULT_PITCH: f32 = -0.3;
const DEFAULT_DISTANCE: f32 = 3.0;
const PITCHES: (f32, f32) = (-1.5, HIGHEST);
/// How far up the camera usually looks, in radians.
pub const HIGHEST: f32 = -0.1;
const DISTANCES: (f32, f32) = (2.0, 80.0);
const NEAREST_DEFAULT: f32 = 1.2;
/// How far the camera stays from a wall, in metres.
const MARGIN: f32 = 0.2;
/// How long the camera takes to go out again when the way is free, in seconds.
const EASE_OUT: f32 = 0.3;

/// What stops the player's camera on its way between two places: walls and closed doors, and what glows too when a wall of the core
/// is between the leader's head and where the drawn ones would let it go. The wall then has a window there, and one of those is its
/// glass. `area` is a node of the world.
#[must_use]
pub fn stops(
    tree: &Tree,
    area: NodeId,
    stepper: &Stepper,
    head: Vec3,
    [from, to]: [Vec3; 2],
) -> u32 {
    let (ray, distance) = Ray::between(from, to);
    let met = tree.cast_ray(area, &ray, distance, ROOM | DOOR);
    let free = met.map_or(to, |met| met.point);
    if stepper.camera_leaves_room(head.as_dvec3().into(), free.as_dvec3().into()) {
        ROOM | DOOR | GLOW
    } else {
        ROOM | DOOR
    }
}

/// Where the camera is around its target.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Orbit {
    /// Radians about +Y. At 0 the camera looks along -Z.
    pub yaw: f32,
    /// Radians. Below 0 it looks down.
    pub pitch: f32,
    /// How far the player wants it to be, in metres.
    pub distance: f32,
    default_pitch: f32,
    default_distance: f32,
}

impl Default for Orbit {
    fn default() -> Self {
        Self {
            yaw: 0.0,
            pitch: DEFAULT_PITCH,
            distance: DEFAULT_DISTANCE,
            default_pitch: DEFAULT_PITCH,
            default_distance: DEFAULT_DISTANCE,
        }
    }
}

impl Orbit {
    /// Take the camera that the area asks for as the usual one.
    pub fn set_style(&mut self, style: Option<&AreaCameraStyleView>) {
        (self.default_pitch, self.default_distance) = (DEFAULT_PITCH, DEFAULT_DISTANCE);
        if let Some(style) = style {
            let back = style.distance_mm as f32 / 1000.0;
            let up = style.height_mm as f32 / 1000.0 + CREATURE_CAMERA_HEIGHT - TARGET_HEIGHT;
            if back >= 0.0 && up >= 0.0 {
                self.default_distance = back.hypot(up).clamp(NEAREST_DEFAULT, DISTANCES.1);
                self.default_pitch = (-up.atan2(back.max(1e-4))).clamp(PITCHES.0, PITCHES.1);
            }
        }
        (self.pitch, self.distance) = (self.default_pitch, self.default_distance);
    }

    /// Go behind someone who faces `yaw`.
    pub fn go_behind(&mut self, yaw: f32) {
        self.yaw = yaw;
        self.pitch = self.default_pitch;
        self.distance = self.distance.min(self.default_distance);
    }

    pub fn turn(&mut self, by: Vec2) {
        self.turn_below(by, HIGHEST);
    }

    /// Turn it, but no further up than this.
    pub fn turn_below(&mut self, by: Vec2, highest: f32) {
        self.yaw = (self.yaw - by.x + PI).rem_euclid(TAU) - PI;
        self.pitch = (self.pitch - by.y).clamp(PITCHES.0, highest);
    }

    /// Go nearer or further away. One step of a mouse wheel is 1.
    pub fn zoom(&mut self, steps: f32) {
        self.distance = (self.distance * 0.9_f32.powf(steps)).clamp(DISTANCES.0, DISTANCES.1);
    }

    /// From the target to the camera.
    #[must_use]
    pub fn direction(&self) -> Vec3 {
        let level = self.pitch.cos();
        Vec3::new(
            level * self.yaw.sin(),
            -self.pitch.sin(),
            level * self.yaw.cos(),
        )
    }

    /// The same for the engine, which brings the camera in at once if one of the things that [`stops`] says is in the way, and lets
    /// it out again slowly.
    #[must_use]
    pub fn shot(&self, target: Vec3, fov_y: f32, stops: u32) -> Shot {
        Shot {
            height: 0.0,
            yaw: self.yaw,
            pitch: -self.pitch,
            walls: Some(KeepClear {
                room: MARGIN,
                seconds: EASE_OUT,
                ..KeepClear::new(stops)
            }),
            seconds: 0.0,
            fov_y: Some(fov_y),
            ..Shot::new(target, self.distance)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_area_says_where_the_camera_usually_is() {
        let mut orbit = Orbit::default();
        let style = AreaCameraStyleView {
            distance_mm: 3000,
            height_mm: 600,
            ..Default::default()
        };
        orbit.set_style(Some(&style));
        assert!((orbit.distance - 3.0_f32.hypot(1.0)).abs() < 1e-4);
        let eye = orbit.direction() * orbit.distance;
        assert!((eye - Vec3::new(0.0, 1.0, 3.0)).length() < 1e-3, "{eye}");
    }

    #[test]
    fn behind_someone_is_against_their_facing() {
        let mut orbit = Orbit::default();
        // Turned a quarter to the left, one looks along -X, so the camera is at +X.
        orbit.go_behind(PI / 2.0);
        assert!(orbit.direction().x > 0.9);
    }
}
