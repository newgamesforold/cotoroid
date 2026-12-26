// SPDX-License-Identifier: GPL-3.0-or-later
//! The player's camera: behind the leader, turned and moved by the player, and never inside a wall.

use std::f32::consts::{PI, TAU};

use cotoroid_protocol::AreaCameraStyleView;
use glam::{Vec2, Vec3};
use siloxide::asset::{Ray, RayScene};

/// Walls of rooms.
pub const ROOM: u32 = 1;
/// Closed doors.
pub const DOOR: u32 = 2;
/// Doors that swing open, which hide things but do not push the camera.
pub const SWINGING: u32 = 4;

/// How high above the feet the camera looks, in metres.
pub const TARGET_HEIGHT: f32 = 1.2;
/// Where a creature's own camera sits above its feet. Provisional.
const CREATURE_CAMERA_HEIGHT: f32 = 1.6;
const DEFAULT_PITCH: f32 = -0.3;
const DEFAULT_DISTANCE: f32 = 3.0;
const PITCHES: (f32, f32) = (-1.5, -0.1);
const DISTANCES: (f32, f32) = (2.0, 80.0);
const NEAREST_DEFAULT: f32 = 1.2;
/// How far the camera stays from a wall, in metres.
const MARGIN: f32 = 0.2;
const MIN_DISTANCE: f32 = 0.4;
/// How long the camera takes to go out again when the way is free, in seconds.
const EASE_OUT: f32 = 0.3;
/// Rays beside the middle one, so that the corner of a wall does not come into view.
const BESIDE: [Vec2; 5] = [
    Vec2::ZERO,
    Vec2::new(0.2, 0.0),
    Vec2::new(-0.2, 0.0),
    Vec2::new(0.0, 0.2),
    Vec2::new(0.0, -0.2),
];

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
    /// How far walls let it be.
    limit: f32,
}

impl Default for Orbit {
    fn default() -> Self {
        Self {
            yaw: 0.0,
            pitch: DEFAULT_PITCH,
            distance: DEFAULT_DISTANCE,
            default_pitch: DEFAULT_PITCH,
            default_distance: DEFAULT_DISTANCE,
            limit: f32::INFINITY,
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
        self.limit = f32::INFINITY;
    }

    /// Go behind someone who faces `yaw`.
    pub fn go_behind(&mut self, yaw: f32) {
        self.yaw = yaw;
        self.pitch = self.default_pitch;
        self.distance = self.distance.min(self.default_distance);
    }

    /// Forget how near walls had brought it.
    pub fn forget_walls(&mut self) {
        self.limit = f32::INFINITY;
    }

    pub fn turn(&mut self, by: Vec2) {
        self.yaw = (self.yaw - by.x + PI).rem_euclid(TAU) - PI;
        self.pitch = (self.pitch - by.y).clamp(PITCHES.0, PITCHES.1);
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

    /// Where the camera is when it looks at `target`. It comes in at once if a wall is in the way, and goes out again
    /// little by little.
    pub fn eye(&mut self, target: Vec3, walls: &RayScene, delta: f32) -> Vec3 {
        let way = self.direction();
        let right = (-way).cross(Vec3::Y).normalize_or(Vec3::X);
        let up = right.cross(-way);
        let end = target + way * self.distance;
        let blocked = BESIDE.iter().filter_map(|side| {
            let (ray, length) = Ray::between(target, end + right * side.x + up * side.y);
            let hit = walls.cast(&ray, length, ROOM | DOOR)?;
            Some((hit.point - target).dot(way))
        });
        let free = blocked.reduce(f32::min).map_or(f32::INFINITY, |distance| {
            (distance - MARGIN).max(MIN_DISTANCE.min(self.distance))
        });
        self.limit = if free <= self.limit {
            free
        } else {
            free.min(self.limit + self.distance / EASE_OUT * delta)
        };
        target + way * self.distance.min(self.limit)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use glam::Affine3A;
    use siloxide::asset::{MeshData, RayMesh};

    use super::*;

    #[test]
    fn a_wall_brings_the_camera_in_at_once_and_lets_it_out_slowly() {
        let mut walls = RayScene::new();
        let wall = Arc::new(RayMesh::new(Arc::new(MeshData::cuboid(Vec3::new(
            10.0, 10.0, 0.1,
        )))));
        let id = walls.insert(wall, Affine3A::from_translation(Vec3::Z * 2.0), ROOM);
        let mut orbit = Orbit {
            pitch: 0.0,
            ..Orbit::default()
        };
        let eye = orbit.eye(Vec3::ZERO, &walls, 0.016);
        assert!((eye.z - 1.75).abs() < 0.01, "{eye}");
        walls.remove(id);
        let eye = orbit.eye(Vec3::ZERO, &walls, 0.05);
        assert!((eye.z - 2.25).abs() < 0.01, "{eye}");
        assert!((orbit.eye(Vec3::ZERO, &walls, 1.0).z - 3.0).abs() < 0.01);
    }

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
        let eye = orbit.eye(Vec3::ZERO, &RayScene::new(), 0.0);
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
