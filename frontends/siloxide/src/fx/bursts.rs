// SPDX-License-Identifier: GPL-3.0-or-later
//! The small things that most effects are made of: flashes, sparks, smoke, dust, motes and rings.

use std::f32::consts::{PI, TAU};

use glam::Vec4;
use siloxide::asset::{Curve, Emitter, EmitterShape, Flow, Gradient, Param, Transform};
use siloxide::prelude::*;

use super::kit::{Paint, Shape, Values, sized};
use super::scene::{Scene, ease_out};

/// A spray of sparks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sparks {
    count: u32,
    seconds: f32,
    speed: [f32; 2],
    spread: f32,
    gravity: f32,
    length: f32,
}

const fn sparks(
    count: u32,
    seconds: f32,
    speed: [f32; 2],
    spread: f32,
    gravity: f32,
    length: f32,
) -> Sparks {
    Sparks {
        count,
        seconds,
        speed,
        spread,
        gravity,
        length,
    }
}

impl Sparks {
    pub const HIT: Self = sparks(12, 0.4, [2.0, 5.0], 75.0, -7.0, 0.14);
    pub const CRITICAL: Self = sparks(26, 0.5, [2.5, 7.0], 85.0, -7.0, 0.17);
    pub const MISS: Self = sparks(6, 0.3, [1.5, 3.5], 60.0, -6.0, 0.1);
    pub const DEFLECT: Self = sparks(16, 0.35, [4.0, 9.0], 16.0, -4.0, 0.2);
    pub const WALL: Self = sparks(10, 0.4, [1.5, 4.5], 55.0, -8.0, 0.12);

    #[must_use]
    pub fn count(self, count: u32) -> Self {
        Self { count, ..self }
    }
}

/// Small things that fly apart, such as dust, embers, motes or chips.
#[derive(Debug, Clone, PartialEq)]
pub struct Spray {
    pub count: u32,
    /// The middle of the way they go, and how far from it, in degrees.
    pub way: Vec3,
    pub spread: f32,
    /// In metres a second.
    pub speed: [f32; 2],
    /// In metres a second squared, upwards.
    pub lift: f32,
    pub seconds: f32,
    /// In metres.
    pub size: [f32; 2],
    /// How large they are at the end, as a share of how they begin.
    pub grows: f32,
    pub color: Vec3,
    pub alpha: f32,
    pub paint: Paint,
    /// How long new ones come. 0 for all at once.
    pub streams: f32,
    pub shape: EmitterShape,
    pub damping: f32,
    /// How fast they are drawn to the middle, in metres a second squared.
    pub inward: f32,
    /// Metres a second round the middle's upright.
    pub around: f32,
}

impl Default for Spray {
    fn default() -> Self {
        Self {
            count: 8,
            way: Vec3::Y,
            spread: 180.0,
            speed: [1.0, 3.0],
            lift: 0.0,
            seconds: 0.8,
            size: [0.03, 0.08],
            grows: 1.0,
            color: Vec3::ONE,
            alpha: 1.0,
            paint: Paint::Puff,
            streams: 0.0,
            shape: EmitterShape::Sphere { radius: 0.03 },
            damping: 0.0,
            inward: 0.0,
            around: 0.0,
        }
    }
}

impl Spray {
    #[must_use]
    pub fn emitter(&self) -> Emitter {
        let color = |alpha: f32| self.color.extend(alpha * self.alpha);
        let ramp = [
            (0.0, color(0.0)),
            (0.08, color(1.0)),
            (0.45, color(0.8)),
            (1.0, color(0.0)),
        ];
        let flow = if self.streams > 0.0 {
            // As many as were asked for come while it streams.
            let steps = (self.streams * 20.0).ceil().max(1.0) as u32;
            let bursts = (0..steps).map(|n| {
                let part = |n: u32| (self.count * n).div_euclid(steps);
                (n as f32 / 20.0, part(n + 1) - part(n))
            });
            Flow::Bursts {
                bursts: bursts.filter(|(_, count)| *count > 0).collect(),
                again: None,
            }
        } else {
            Flow::Bursts {
                bursts: vec![(0.0, self.count)],
                again: None,
            }
        };
        Emitter {
            amount: self.count.max(1),
            flow,
            lifetime: self.seconds,
            lifetime_randomness: 0.35,
            shape: self.shape,
            direction: self.way.normalize_or(Vec3::Y),
            spread: self.spread,
            velocity: self.speed[0]..=self.speed[1],
            gravity: Vec3::Y * self.lift,
            damping: Param::new(self.damping * 0.7, self.damping),
            radial_acceleration: Param::new(-self.inward, -self.inward * 0.8),
            tangential_acceleration: Param::new(self.around * 0.7, self.around),
            angle: Param::new(0.0, 360.0),
            scale: Param::new(self.size[0], self.size[1])
                .over_life(Curve::linear([(0.0, 1.0), (1.0, self.grows)])),
            color_ramp: Some(Gradient::new(ramp)),
            ..Emitter::default()
        }
    }
}

/// A ring that grows, in the air, on the ground or facing the camera. One of a [laid](Paint::LaidRing) paint follows the
/// ground over steps and slopes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ring {
    pub color: Vec3,
    pub alpha: f32,
    /// In metres, at the beginning and the end.
    pub radius: [f32; 2],
    pub width: f32,
    /// How long it grows, and how long it is there.
    pub grows: f32,
    pub seconds: f32,
    /// How quickly it fades once it has grown, in seconds to a third. 0 for evenly over its whole time.
    pub fades: f32,
    pub paint: Paint,
    /// How much of its inside is filled, and how much noise breaks it up.
    pub fill: f32,
    pub broken: f32,
}

impl Default for Ring {
    fn default() -> Self {
        Self {
            color: Vec3::ONE,
            alpha: 1.0,
            radius: [0.0, 1.0],
            width: 0.06,
            grows: 0.3,
            seconds: 1.0,
            fades: 0.25,
            paint: Paint::Ring,
            fill: 0.0,
            broken: 0.0,
        }
    }
}

impl Ring {
    /// Its radius and its alpha at an age.
    #[must_use]
    pub fn at(&self, age: f32) -> Option<(f32, f32)> {
        if age >= self.seconds {
            return None;
        }
        let [from, to] = self.radius;
        let radius = from + (to - from) * ease_out(age / self.grows.max(1e-3), 3.0);
        let left = if self.fades > 0.0 {
            (-(age - self.grows).max(0.0) / self.fades).exp()
        } else {
            1.0 - age / self.seconds
        };
        Some((radius, self.alpha * left))
    }
}

impl Scene<'_> {
    /// A star of light that faces the camera.
    pub fn star(&mut self, at: Vec3, size: f32, color: Vec3, energy: f32, seconds: f32) {
        let angle = self.dice.between(0.0, TAU);
        let rays = self.dice.between(4.0, 6.99).floor();
        self.shown(
            Shape::Square,
            Paint::Star,
            sized(at, size),
            move |_, age, _| {
                let gone = age / seconds;
                (gone < 1.0).then(|| Values::new(color, [gone, angle, rays, energy]))
            },
        );
    }

    pub fn sparks(&mut self, kind: Sparks, at: Vec3, way: Vec3, color: Vec3) {
        let flat = |value: f32| Curve::linear([(0.0, value), (1.0, value)]);
        let light = |alpha: f32| color.extend(alpha);
        let emitter = Emitter {
            amount: kind.count,
            lifetime: kind.seconds,
            one_shot: true,
            explosiveness: 0.95,
            shape: EmitterShape::Sphere { radius: 0.03 },
            direction: way.normalize_or(Vec3::Y),
            spread: kind.spread,
            velocity: kind.speed[0]..=kind.speed[1],
            gravity: Vec3::Y * kind.gravity,
            damping: Param::new(1.0, 2.5),
            align_y: true,
            scale: Param::new(0.6, 1.2),
            scale_axes: Some([flat(0.018), flat(kind.length), flat(1.0)]),
            color_ramp: Some(Gradient::new([
                (0.0, light(1.0)),
                (0.5, light(0.7)),
                (1.0, light(0.0)),
            ])),
            ..Emitter::default()
        };
        self.spray(emitter, Paint::Spark, at);
    }

    /// A little smoke that a shot or a hit leaves.
    pub fn wisps(&mut self, at: Vec3, way: Vec3) {
        let grey = |shade: f32, alpha: f32| Vec3::splat(shade).extend(alpha);
        let emitter = Emitter {
            amount: 3,
            lifetime: 0.55,
            one_shot: true,
            explosiveness: 0.9,
            direction: way.normalize_or(Vec3::Y),
            spread: 25.0,
            velocity: 0.25..=0.9,
            gravity: Vec3::Y * 0.35,
            damping: Param::new(0.4, 1.0),
            angle: Param::new(0.0, 360.0),
            scale: Param::new(0.08, 0.14).over_life(Curve::linear([
                (0.0, 0.4),
                (0.5, 1.4),
                (1.0, 2.2),
            ])),
            color_ramp: Some(Gradient::new([
                (0.0, grey(0.5, 0.0)),
                (0.15, grey(0.45, 0.4)),
                (1.0, grey(0.3, 0.0)),
            ])),
            ..Emitter::default()
        };
        self.spray(emitter, Paint::Puff, at);
    }

    pub fn throw(&mut self, spray: &Spray, at: Vec3) -> Option<NodeId> {
        self.spray(spray.emitter(), spray.paint, at)
    }

    /// A ring that stays where it is.
    pub fn ring(&mut self, ring: Ring, at: Vec3) {
        self.ring_with(ring, move |_| Some(at));
    }

    /// A ring that is where `place` says, until that says nothing.
    pub fn ring_with(
        &mut self,
        ring: Ring,
        mut place: impl FnMut(&mut Scene<'_>) -> Option<Vec3> + 'static,
    ) {
        let half = ring.radius[0].max(ring.radius[1]) + ring.width * 2.0 + 0.05;
        let seed = self.dice.between(0.0, 10.0);
        let numbers = move |age: f32| {
            let (radius, alpha) = ring.at(age)?;
            let a = [radius / half, ring.width / half, ring.fill, ring.broken];
            Some(Values {
                color: ring.color.extend(alpha),
                b: [seed, 0.0, 0.0, 0.0],
                ..Values::new(ring.color, a)
            })
        };
        if ring.paint.is_on_ground() {
            self.laid_where(ring.paint, half * 2.0, move |scene, age| {
                let values = numbers(age)?;
                Some((place(scene)?, values))
            });
            return;
        }
        let is_facing = ring.paint == Paint::RingFacing;
        let shape = if is_facing {
            Shape::Square
        } else {
            Shape::Floor
        };
        let lift = if is_facing { 0.0 } else { 0.02 };
        self.shown(
            shape,
            ring.paint,
            sized(Vec3::ZERO, half * 2.0),
            move |scene, age, own| {
                let values = numbers(age)?;
                own.translation = place(scene)? + Vec3::Y * lift;
                Some(values)
            },
        );
    }

    /// A hit, a glance or a flash, a little before the body so that it is not buried in it.
    pub fn burst(
        &mut self,
        at: Vec3,
        back: Vec3,
        (color, size, ticks): (Vec3, f32, f32),
        kind: Option<(Sparks, Option<Vec3>)>,
    ) {
        let to_eye = self.to_eye(at);
        let at = at + to_eye * 0.3;
        let warm = super::palette::shown(1.0, 0.95, 0.85);
        // The flash is over long before what is left of the burst.
        let seconds = FLASH_TICKS.min(ticks) / super::scene::TICKS as f32;
        self.star(at, size * 2.2, color.lerp(warm, 0.4), 2.6, seconds);
        let Some((sparks, way)) = kind else { return };
        let way = way.unwrap_or(back * 0.8 + Vec3::Y * 0.3 + to_eye * 0.4);
        self.sparks(sparks, at, way, super::scene::lighter(color, 0.2));
        if sparks == Sparks::HIT || sparks == Sparks::CRITICAL {
            self.wisps(at, way);
        }
    }
}

/// How long the flash of a hit is there.
const FLASH_TICKS: f32 = 8.0;

/// Lies on the floor and is turned round.
#[must_use]
pub fn on_floor(at: Vec3, size: f32, turn: f32) -> Transform {
    Transform {
        rotation: Quat::from_rotation_y(turn),
        ..sized(at, size)
    }
}

/// A way in any direction, more or less upwards.
pub fn any_way(scene: &mut Scene<'_>, up: [f32; 2]) -> Vec3 {
    let turn = scene.dice.between(-PI, PI);
    let up = scene.dice.between(up[0], up[1]);
    Vec3::new(turn.cos(), up, turn.sin()).normalize_or(Vec3::Y)
}

/// A colour with an alpha.
#[must_use]
pub fn with_alpha(color: Vec3, alpha: f32) -> Vec4 {
    color.extend(alpha)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stream_brings_as_many_as_were_asked_for() {
        for (count, streams) in [(40, 0.7), (3, 1.0), (90, 0.1)] {
            let spray = Spray {
                count,
                streams,
                ..Spray::default()
            };
            let Flow::Bursts { bursts, again } = spray.emitter().flow else {
                panic!("it goes on for ever");
            };
            assert_eq!(bursts.iter().map(|(_, count)| count).sum::<u32>(), count);
            assert!(bursts.iter().all(|(at, _)| *at <= streams) && again.is_none());
        }
    }

    #[test]
    fn a_ring_grows_and_fades() {
        let ring = Ring::default();
        let (small, bright) = ring.at(0.05).unwrap();
        let (large, dim) = ring.at(0.8).unwrap();
        assert!(small < large && bright > dim && dim > 0.0);
        assert_eq!(ring.at(1.0), None);
    }
}
