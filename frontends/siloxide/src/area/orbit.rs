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
/// The angle of view, in degrees from top to bottom, of an area that names none: the usual one of `camerastyle.2da`.
pub const DEFAULT_FOV: f32 = 55.0;
/// An angle of view outside these is not one to look through.
const FOVS: (f32, f32) = (20.0, 120.0);
/// How far below the `pitch` of the camera style the player may look, in degrees: `fl_lookdown` of the usual style.
const LOOK_DOWN: f32 = 20.0;
/// The `pitch` of the usual camera style, in degrees. 90 is level, and less looks down.
const STYLE_PITCH: f32 = 83.0;
/// How far the player may go away, as a multiple of the area's own distance.
const ZOOM_OUT: f32 = 1.25;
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
    /// As far down as the player may look, in radians.
    lowest: f32,
    /// The angle of view from top to bottom, in radians.
    fov_y: f32,
}

impl Default for Orbit {
    fn default() -> Self {
        Self {
            yaw: 0.0,
            pitch: DEFAULT_PITCH,
            distance: DEFAULT_DISTANCE,
            default_pitch: DEFAULT_PITCH,
            default_distance: DEFAULT_DISTANCE,
            lowest: lowest(None, DEFAULT_PITCH),
            fov_y: DEFAULT_FOV.to_radians(),
        }
    }
}

/// As far down as the player may look, in radians, where the camera is usually at `usual`: never above that.
fn lowest(style: Option<&AreaCameraStyleView>, usual: f32) -> f32 {
    let pitch = style.map(|style| style.pitch_millideg as f32 / 1000.0);
    let pitch = pitch.filter(|pitch| *pitch > 0.0 && *pitch <= 90.0);
    (pitch.unwrap_or(STYLE_PITCH) - 90.0 - LOOK_DOWN)
        .to_radians()
        .clamp(PITCHES.0, usual)
}

impl Orbit {
    /// Take the camera that the area asks for as the usual one.
    pub fn set_style(&mut self, style: Option<&AreaCameraStyleView>) {
        (self.default_pitch, self.default_distance) = (DEFAULT_PITCH, DEFAULT_DISTANCE);
        let fov = style.map(|style| style.view_angle_millideg as f32 / 1000.0);
        let fov = fov.filter(|fov| (FOVS.0..=FOVS.1).contains(fov));
        self.fov_y = fov.unwrap_or(DEFAULT_FOV).to_radians();
        if let Some(style) = style {
            let back = style.distance_mm as f32 / 1000.0;
            let up = style.height_mm as f32 / 1000.0 + CREATURE_CAMERA_HEIGHT - TARGET_HEIGHT;
            if back >= 0.0 && up >= 0.0 {
                self.default_distance = back.hypot(up).clamp(NEAREST_DEFAULT, DISTANCES.1);
                self.default_pitch = (-up.atan2(back.max(1e-4))).clamp(PITCHES.0, PITCHES.1);
            }
        }
        self.lowest = lowest(style, self.default_pitch);
        (self.pitch, self.distance) = (self.default_pitch, self.default_distance);
    }

    /// Go behind someone who faces `yaw`.
    pub fn go_behind(&mut self, yaw: f32) {
        self.yaw = yaw;
        self.pitch = self.default_pitch;
        self.distance = self.distance.min(self.default_distance);
    }

    pub fn turn(&mut self, by: Vec2) {
        self.turn_below(by, HIGHEST, false);
    }

    /// Turn it, but no further up than this. `aims` is whether the middle of the picture points at things: then it may look at
    /// the floor before the leader's feet, and comes nearer for it, see [`Self::reach`]. Else it goes no lower than the area's
    /// limit, or than it is already.
    pub fn turn_below(&mut self, by: Vec2, highest: f32, aims: bool) {
        let lowest = if aims {
            PITCHES.0
        } else {
            self.lowest.min(self.pitch)
        };
        self.yaw = (self.yaw - by.x + PI).rem_euclid(TAU) - PI;
        self.pitch = (self.pitch - by.y).clamp(lowest, highest);
    }

    /// How far away the camera is, in metres. Where it looks further down than the area's limit it comes nearer, so that it is
    /// never higher than at that limit, and stays under most ceilings.
    #[must_use]
    pub fn reach(&self) -> f32 {
        if self.pitch < self.lowest {
            self.distance * self.lowest.sin() / self.pitch.sin()
        } else {
            self.distance
        }
    }

    /// Go nearer or further away. One step of a mouse wheel is 1.
    pub fn zoom(&mut self, steps: f32) {
        let nearest = DISTANCES.0.min(self.default_distance);
        let farthest = DISTANCES.1.min(self.default_distance * ZOOM_OUT);
        self.distance = (self.distance * 0.9_f32.powf(steps)).clamp(nearest, farthest);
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
    pub fn shot(&self, target: Vec3, stops: u32) -> Shot {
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
            fov_y: Some(self.fov_y),
            ..Shot::new(target, self.reach())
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
    fn the_area_says_how_wide_the_camera_sees() {
        let mut orbit = Orbit::default();
        let mut seen = |view_angle_millideg| {
            orbit.set_style(Some(&AreaCameraStyleView {
                distance_mm: 3000,
                view_angle_millideg,
                ..Default::default()
            }));
            orbit
                .shot(Vec3::ZERO, ROOM)
                .fov_y
                .unwrap_or(0.0)
                .to_degrees()
        };
        assert!((seen(60_000) - 60.0).abs() < 1e-3);
        // A table without the column says 0.
        assert!((seen(0) - DEFAULT_FOV).abs() < 1e-3);
        orbit.set_style(None);
        assert!((orbit.fov_y - DEFAULT_FOV.to_radians()).abs() < 1e-6);
    }

    #[test]
    fn the_player_stays_near_the_camera_of_the_area() {
        let mut orbit = Orbit::default();
        // The last one is usually further down than its pitch allows.
        for (distance_mm, height_mm, pitch, lowest) in [
            (1300, 150, 78, -32.0),
            (3200, 450, 0, -27.0),
            (3000, 2600, 80, -45.0_f32),
        ] {
            orbit.set_style(Some(&AreaCameraStyleView {
                distance_mm,
                height_mm,
                pitch_millideg: pitch * 1000,
                ..Default::default()
            }));
            let usual = orbit;
            orbit.zoom(-100.0);
            assert!((orbit.distance - usual.distance * ZOOM_OUT).abs() < 1e-3);
            orbit.zoom(100.0);
            assert!((orbit.distance - usual.distance.min(2.0)).abs() < 1e-3);
            orbit.turn(Vec2::new(0.0, 10.0));
            assert!((orbit.pitch - lowest.to_radians()).abs() < 1e-3);
            orbit.turn(Vec2::new(0.0, -10.0));
            assert!((orbit.pitch - HIGHEST).abs() < 1e-3);
        }
    }

    #[test]
    fn who_aims_looks_at_the_floor_without_going_higher() {
        let mut orbit = Orbit::default();
        orbit.set_style(None);
        let height = |orbit: &Orbit| orbit.direction().y * orbit.reach();
        orbit.turn(Vec2::new(0.0, 10.0));
        let (lowest, highest) = (orbit.pitch, height(&orbit));
        assert!((orbit.reach() - orbit.distance).abs() < 1e-6);
        for _ in 0..20 {
            orbit.turn_below(Vec2::new(0.0, 0.1), HIGHEST, true);
            assert!((height(&orbit) - highest).abs() < 1e-3);
        }
        assert!((orbit.pitch - PITCHES.0).abs() < 1e-6);
        // The mouse pointer is back: the camera does not jump, but only goes up from there.
        orbit.turn(Vec2::new(0.0, 0.1));
        assert!((orbit.pitch - PITCHES.0).abs() < 1e-6);
        orbit.turn(Vec2::new(0.0, -1.4));
        orbit.turn(Vec2::new(0.0, 10.0));
        assert!((orbit.pitch - lowest).abs() < 1e-6);
    }

    #[test]
    fn behind_someone_is_against_their_facing() {
        let mut orbit = Orbit::default();
        // Turned a quarter to the left, one looks along -X, so the camera is at +X.
        orbit.go_behind(PI / 2.0);
        assert!(orbit.direction().x > 0.9);
    }
}
