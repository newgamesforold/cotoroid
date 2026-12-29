// SPDX-License-Identifier: GPL-3.0-or-later
//! Small effects whose model says only how large they are and which colour they have: a flash, a glow round someone, and bands
//! that wind up someone.

use std::f32::consts::{PI, TAU};

use glam::Vec4;
use siloxide::asset::{EmitterShape, Transform};
use siloxide::prelude::*;
use siloxide::world::Trail3d;

use super::bursts::{Ring, Sparks, Spray};
use super::content::{Small, SmallKind};
use super::kit::{Paint, Shape, Values, line_values};
use super::scene::{Scene, lighter, put, smooth};
use super::visuals::Life;

/// How high the glow and the bands go.
const BODY: f32 = 1.9;

/// The place of something in the world, or nothing once it is gone.
pub type Place = Box<dyn FnMut(&mut Scene<'_>) -> Option<Vec3>>;

impl Scene<'_> {
    /// Show one. `place` is its middle for a flash, and the feet for the others.
    pub fn small(&mut self, small: Small, mut place: Place, life: Life) {
        let Some(at) = place(self) else { return };
        if small.kind == SmallKind::Burst {
            self.flash_of(small, at);
            return;
        }
        let r = (small.radius * 1.4).clamp(0.5, 0.85);
        let lamp = small.has_light.then(|| {
            let range = (small.radius * 5.0).max(2.5);
            self.lamp(self.root, at, lighter(small.color, 0.2), 0.0, range)
        });
        let shell = (small.kind == SmallKind::Aura).then(|| {
            let values = Values::default();
            self.mesh(Shape::Ball, Paint::Shell, Transform::at(at), &values)
        });
        let shell = shell.flatten();
        let bands = if small.kind == SmallKind::Spiral {
            self.bands(small.color, r, at)
        } else {
            Vec::new()
        };
        let mut next = 0.0;
        let mut there = 0.0;
        let mut going = None;
        self.drive(None, move |scene, age| {
            let feet = place(scene);
            let is_over = life.is_over(age + 0.6) || feet.is_none();
            if is_over && going.is_none() {
                going = Some(age);
            }
            let left = going.map_or(1.0, |since: f32| 1.0 - (age - since) / 0.6);
            let (Some(at), true) = (feet, left > 0.0) else {
                let nodes = bands.iter().copied().chain(shell).chain(lamp);
                for node in nodes {
                    scene.tree.free(node);
                }
                return false;
            };
            let level = smooth(0.0, 0.5, age) * left;
            let breath = 0.5 + 0.5 * (age * TAU / 3.2 - 1.2).sin();
            if let Some(node) = shell {
                let wide = r * (1.0 + 0.05 * breath);
                let tall = BODY * 0.55 * (1.0 + 0.02 * breath);
                let own = Transform {
                    scale: Vec3::new(wide, tall, wide) * 2.0,
                    ..Transform::at(at + Vec3::Y * BODY * 0.5)
                };
                put(scene.tree, node, own);
                let values = Values {
                    color: small.color.extend(level),
                    ..Values::new(small.color, [age, breath, 0.0, 0.0])
                };
                values.put(scene.tree, node);
            }
            for (n, node) in bands.iter().enumerate() {
                let turn = there + n as f32 * PI;
                let up = (age / 0.9 + n as f32 * 0.5).fract();
                let out = Vec3::new(turn.cos(), 0.0, turn.sin()) * r * 0.95;
                let own = Transform::at(at + out + Vec3::Y * (0.1 + up * (BODY - 0.1)));
                put(scene.tree, *node, own);
                if let Some(trail) = scene.tree.get_mut::<Trail3d>(*node) {
                    // From the head it begins again at the feet, without a line between the two.
                    trail.emitting = level > 0.05 && up < 0.96;
                }
            }
            there += scene.seconds * 9.0;
            if let Some(lamp) = lamp {
                let beat = if small.kind == SmallKind::Aura {
                    0.85 + 0.15 * (age * TAU / 3.2).sin()
                } else {
                    0.75 + 0.25 * (age * 5.0).sin()
                };
                put(scene.tree, lamp, Transform::at(at + Vec3::Y * BODY * 0.5));
                scene.shine(lamp, lighter(small.color, 0.2), 1.2 * beat * level);
            }
            if scene.seconds > 0.0 && age >= next && going.is_none() {
                next = age + 0.5;
                scene.rise_round(small, r, at);
            }
            true
        });
    }

    fn flash_of(&mut self, small: Small, at: Vec3) {
        let r = small.radius;
        let color = small.color;
        self.star(at, r * 3.2, color, 2.4, 0.35);
        let ring = Ring {
            color: color * 1.5,
            alpha: 0.7,
            radius: [r * 0.3, r * 1.05],
            width: r * 0.12,
            grows: 0.6,
            seconds: 0.6,
            fades: 0.0,
            ..Ring::default()
        };
        self.ring(ring, at - Vec3::Y * r * 0.5);
        if small.has_light {
            let range = (r * 5.0).max(2.5);
            self.flash_light(at, lighter(color, 0.2), 3.0, range, 0.5);
        }
        let count = small.count.clamp(6, 28);
        let puffs = Spray {
            count,
            speed: [r * 0.4, r * 1.8],
            seconds: 0.7,
            size: [r * 0.3, r * 0.6],
            grows: 1.8,
            color: color * 2.0,
            alpha: 0.7,
            paint: Paint::Glow,
            damping: r * 2.0,
            ..Spray::default()
        };
        self.throw(&puffs, at);
        let sparks = Sparks::HIT.count(count.clamp(8, 20));
        self.sparks(sparks, at, Vec3::Y, lighter(color, 0.3) * 2.0);
    }

    fn bands(&mut self, color: Vec3, r: f32, at: Vec3) -> Vec<NodeId> {
        let white = Vec4::new(0.3, 0.3, 0.2, 0.0);
        let Some(material) = self.kit.line(self.tree, Paint::Arc) else {
            return Vec::new();
        };
        (0..2)
            .map(|_| {
                let place = Transform::at(at + Vec3::X * r);
                let node = self.tree.spawn_3d(self.root, "band", place);
                let edge = [Vec3::Y * 0.06, Vec3::NEG_Y * 0.06];
                let mut trail = Trail3d::new(material, edge, 0.55);
                trail.values = line_values(color.extend(0.8), white);
                self.tree.insert(node, trail);
                node
            })
            .collect()
    }

    /// Specks that go up round someone, for half a second.
    fn rise_round(&mut self, small: Small, r: f32, at: Vec3) {
        let is_aura = small.kind == SmallKind::Aura;
        let (count, seconds, speed, size) = if is_aura {
            let count = (small.count / 2).clamp(5, 10).div_ceil(6);
            (count, 3.0, [0.2, 0.45], [r * 0.55, r * 0.8])
        } else {
            let count = (small.count + 12).clamp(16, 30) / 3;
            (count, 1.3, [1.3, 1.53], [0.09, 0.13])
        };
        let shape = EmitterShape::Ring {
            axis: Vec3::Y,
            height: 0.1,
            radius: r * 0.9,
            inner_radius: r * if is_aura { 0.2 } else { 0.85 },
        };
        let spray = Spray {
            count,
            spread: if is_aura { 6.0 } else { 2.0 },
            speed,
            seconds,
            size,
            color: small.color * if is_aura { 1.1 } else { 3.6 },
            alpha: if is_aura { 0.22 } else { 0.9 },
            paint: Paint::Glow,
            streams: 0.5,
            shape,
            around: if is_aura { 0.0 } else { 2.0 },
            ..Spray::default()
        };
        self.throw(&spray, at + Vec3::Y * 0.1);
        if small.kind == SmallKind::Spiral {
            let ring = Ring {
                color: small.color * 1.5,
                alpha: 0.5,
                radius: [r * 0.35, r * 0.6],
                width: 0.05,
                grows: 1.1,
                seconds: 1.1,
                fades: 0.0,
                paint: Paint::LaidRing,
                ..Ring::default()
            };
            self.ring(ring, at);
        }
    }
}
