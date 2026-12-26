// SPDX-License-Identifier: GPL-3.0-or-later
//! Where everything of a race or a turret game is drawn: between two ticks of the core, and the camera with it. The numbers are
//! those of `frontends/godot/scripts/minigame_view.gd`.

use std::collections::BTreeMap;

use cotoroid_protocol::CraftView;
use glam::{Affine3A, Mat3, Quat};
use siloxide::prelude::*;
use siloxide::world::Framing;

/// How far the camera of a race is behind and above the craft, and how far ahead of the craft it looks, in metres.
const BEHIND: f32 = 7.0;
const ABOVE: f32 = 2.6;
const AHEAD: f32 = 8.0;
/// How far above the craft one looks out of a turret whose camera model does not say it.
const TURRET_ABOVE: f32 = 1.4;
/// How far a racer leans into a turn, in degrees, and how fast it follows the steering.
const LEAN: f32 = 22.0;
const LEAN_RATE: f32 = 8.0;
/// By how many degrees speed widens the view at most, and how fast.
const RUSH: f32 = 12.0;
const RUSH_RATE: f32 = 4.0;
/// From the axes of a camera's node, as the converter leaves them, to those of a camera that looks along -Z.
const NODE_TURN: f32 = -std::f32::consts::FRAC_PI_2;

/// Someone or something that the core moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Mover {
    Follower(u16),
    Bullet(u32),
}

/// Where everything was at the last tick and at the one before.
#[derive(Debug, Default)]
pub struct Ways {
    tick: Option<u64>,
    places: BTreeMap<Mover, [Vec3; 2]>,
}

impl Ways {
    /// Begin to look at a tick.
    pub fn at_tick(&mut self, tick: u64) {
        if self.tick.replace(tick) != Some(tick) {
            for [before, now] in self.places.values_mut() {
                *before = *now;
            }
        }
    }

    /// Where something is at this tick. What is new was there before as well.
    pub fn note(&mut self, who: Mover, place: Vec3) {
        self.places.entry(who).or_insert([place, place])[1] = place;
    }

    pub fn forget(&mut self, who: Mover) {
        self.places.remove(&who);
    }

    /// Where something is a share of the way from the tick before to this one.
    #[must_use]
    pub fn place(&self, who: Mover, share: f32) -> Option<Vec3> {
        let [before, now] = self.places.get(&who)?;
        Some(before.lerp(*now, share))
    }

    /// Which way it went last, if it moved.
    #[must_use]
    pub fn way(&self, who: Mover) -> Option<Vec3> {
        let [before, now] = self.places.get(&who)?;
        let way = *now - *before;
        (way.length() >= 1e-4).then(|| way.normalize())
    }
}

/// A turn of the core, in shares of 2^30 and with +Z up, in the axes of the scene.
#[must_use]
pub fn turn(q30: [i32; 4]) -> Quat {
    let [x, y, z, w] = q30.map(|value| (f64::from(value) / f64::from(1 << 30)) as f32);
    let turn = Quat::from_xyzw(x, z, -y, w);
    if turn.length_squared() > 0.0 {
        turn.normalize()
    } else {
        Quat::IDENTITY
    }
}

/// Where the guns of a turret point, in the craft's own axes.
#[must_use]
pub fn aim(craft: &CraftView) -> Quat {
    let angle = |axis: usize| (craft.offset_micro[axis] as f64 / 1e6).to_radians() as f32;
    Quat::from_rotation_y(angle(2)) * Quat::from_rotation_x(angle(0))
}

/// The lean after some seconds, in radians to the right. `steer` is in thousandths.
#[must_use]
pub fn lean(now: f32, steer: i16, seconds: f32) -> f32 {
    let goal = LEAN.to_radians() * f32::from(steer) / 1000.0;
    let next = now + (goal - now) * (1.0 - (-LEAN_RATE * seconds).exp());
    if goal == 0.0 && next.abs() < 1e-4 {
        0.0
    } else {
        next
    }
}

/// How much the speed blurs the picture after some seconds, from 0 to 1.
#[must_use]
pub fn rush(now: f32, blur_milli: Option<u32>, seconds: f32) -> f32 {
    let goal = blur_milli.map_or(0.0, |blur| (blur as f32 / 1000.0).min(1.0));
    now + (goal - now) * (seconds * RUSH_RATE).clamp(0.0, 1.0)
}

/// The angle of view in radians, of what the scene says and how much speed widens it.
#[must_use]
pub fn fov(camera_view_angle_milli: i64, rush: f32) -> f32 {
    let own = (camera_view_angle_milli as f32 / 1000.0).max(20.0);
    (own + RUSH * rush).min(170.0).to_radians()
}

/// The camera behind a racer. Its horizon stays level.
#[must_use]
pub fn chase(place: Vec3, turn: Quat) -> Framing {
    let forward = turn * Vec3::NEG_Z;
    let eye = place - forward * BEHIND + Vec3::Y * ABOVE;
    Framing::looking_at(eye, place + forward * AHEAD)
}

/// Where one looks out of a turret.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Eye {
    /// In the frame of the guns, which it turns with.
    InMount(Affine3A),
    Above,
}

/// The camera of a turret, whose guns are turned by `aim` on the craft.
#[must_use]
pub fn turret(place: Vec3, turn: Quat, aim: Quat, eye: Eye) -> Framing {
    let rotation = turn * aim;
    match eye {
        Eye::InMount(eye) => {
            let (_, own, offset) = eye.to_scale_rotation_translation();
            Framing {
                place: place + rotation * offset,
                rotation: rotation * own,
                fov_y: None,
            }
        }
        Eye::Above => Framing {
            place: place + Vec3::Y * TURRET_ABOVE,
            rotation,
            fov_y: None,
        },
    }
}

/// The frame of a camera that is where a camera's node of a model is.
#[must_use]
pub fn of_node(node: Affine3A) -> Affine3A {
    let turn = node.to_scale_rotation_translation().1;
    Affine3A::from_rotation_translation(
        turn * Quat::from_rotation_x(NODE_TURN),
        node.translation.into(),
    )
}

/// How a bolt that flies along `way` is turned: it is drawn along its -Z, with its broad side, +X, to the camera.
#[must_use]
pub fn bolt(way: Vec3, to_camera: Vec3) -> Quat {
    let beside = to_camera - way * way.dot(to_camera);
    let x = beside.try_normalize().unwrap_or_else(|| {
        let up = if way.dot(Vec3::Y).abs() < 0.99 {
            Vec3::Y
        } else {
            Vec3::Z
        };
        way.cross(up).normalize()
    });
    let z = -way;
    Quat::from_mat3(&Mat3::from_cols(x, z.cross(x), z)).normalize()
}

/// Whether something at a place in front of the camera would be seen in the narrow picture of the original, or nearly. What the
/// content keeps ready just beside that must not be seen in a wider one.
#[must_use]
pub fn is_in_old_picture(place: Vec3, fov_y: f32) -> bool {
    let ahead = -place.z;
    let high = (fov_y / 2.0).tan() * 1.1;
    let wide = high * 4.0 / 3.0;
    ahead > 0.01 && place.x.abs() <= wide * ahead && place.y.abs() <= high * ahead
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: Vec3, b: Vec3) -> bool {
        a.distance(b) < 1e-3
    }

    #[test]
    fn things_are_drawn_between_two_ticks() {
        let mut ways = Ways::default();
        let bolt = Mover::Bullet(3);
        ways.at_tick(1);
        ways.note(bolt, Vec3::ZERO);
        assert_eq!(ways.place(bolt, 0.5), Some(Vec3::ZERO));
        assert_eq!(ways.way(bolt), None);
        ways.at_tick(2);
        ways.note(bolt, Vec3::X * 4.0);
        // Several frames can show the same tick.
        ways.at_tick(2);
        ways.note(bolt, Vec3::X * 4.0);
        assert_eq!(ways.place(bolt, 0.25), Some(Vec3::X));
        assert_eq!(ways.way(bolt), Some(Vec3::X));
        ways.forget(bolt);
        assert_eq!(ways.place(bolt, 0.0), None);
    }

    #[test]
    fn a_racer_leans_into_the_turn_and_comes_back() {
        let mut now = 0.0;
        for _ in 0..60 {
            now = lean(now, 1000, 1.0 / 60.0);
        }
        assert!((now - 22.0_f32.to_radians()).abs() < 0.01);
        for _ in 0..180 {
            now = lean(now, 0, 1.0 / 60.0);
        }
        assert_eq!(now, 0.0);
        assert_eq!(rush(0.0, Some(2000), 0.25), 1.0);
        assert_eq!(rush(1.0, None, 0.125), 0.5);
        assert_eq!(fov(1000, 0.0), 20.0_f32.to_radians());
        assert_eq!(fov(65_000, 0.5), 71.0_f32.to_radians());
    }

    #[test]
    fn the_camera_is_behind_a_racer_and_in_a_turret() {
        // A quarter to the left about the core's +Z, so ahead is -X here.
        let half = std::f64::consts::FRAC_1_SQRT_2;
        let q = (half * f64::from(1 << 30)) as i32;
        let turned = turn([0, 0, q, q]);
        assert!(near(turned * Vec3::NEG_Z, Vec3::NEG_X));
        let framing = chase(Vec3::new(10.0, 1.0, 0.0), turned);
        assert!(near(framing.place, Vec3::new(17.0, 3.6, 0.0)));
        let ahead = framing.rotation * Vec3::NEG_Z;
        assert!(near(ahead, Vec3::new(-15.0, -2.6, 0.0).normalize()));

        let eye = Affine3A::from_translation(Vec3::new(0.0, 0.5, 0.6));
        let up = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
        let framing = turret(Vec3::ZERO, Quat::IDENTITY, up, Eye::InMount(eye));
        assert!(near(framing.place, Vec3::new(0.0, -0.6, 0.5)));
        assert!(near(framing.rotation * Vec3::NEG_Z, Vec3::Y));
        let framing = turret(Vec3::ZERO, Quat::IDENTITY, up, Eye::Above);
        assert!(near(framing.place, Vec3::Y * 1.4));
    }

    #[test]
    fn a_bolt_turns_its_broad_side_to_the_camera() {
        let turned = bolt(Vec3::NEG_Z, Vec3::new(0.0, 2.0, 5.0));
        assert!(near(turned * Vec3::NEG_Z, Vec3::NEG_Z));
        assert!(near(turned * Vec3::X, Vec3::Y));
        // Along the line of sight any side will do.
        let turned = bolt(Vec3::NEG_Z, Vec3::Z);
        assert!(near(turned * Vec3::NEG_Z, Vec3::NEG_Z));
    }

    #[test]
    fn what_was_beside_the_old_picture_is_not_seen() {
        let fov = 90.0_f32.to_radians();
        assert!(is_in_old_picture(Vec3::new(1.4, 0.0, -1.0), fov));
        assert!(!is_in_old_picture(Vec3::new(1.5, 0.0, -1.0), fov));
        assert!(!is_in_old_picture(Vec3::new(0.0, 1.2, -1.0), fov));
        assert!(!is_in_old_picture(Vec3::Z, fov));
    }
}
