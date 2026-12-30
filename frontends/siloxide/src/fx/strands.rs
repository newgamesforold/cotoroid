// SPDX-License-Identifier: GPL-3.0-or-later
//! Lightning, beams and ribbons: whatever is drawn as a line.

use std::f32::consts::{PI, TAU};

use glam::Vec4;
use siloxide::asset::Transform;
use siloxide::prelude::*;
use siloxide::world::{Beam3d, BeamShape, Trail3d};

use super::bursts::any_way;
use super::kit::Shape;
use super::kit::{Paint, Values, line_values, sized};
use super::powers::Power;
use super::scene::{Scene, ease_out, put};

/// How near the camera someone else's power has to be for its screen pulse, in metres.
const NEAR_EYE: f32 = 4.0;

/// How a line looks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Strand {
    pub color: Vec3,
    pub alpha: f32,
    /// How white its middle is, how wide that is as a share, how much its ends fade, how fast light runs along it.
    pub white: [f32; 4],
    /// Of the whole, in metres.
    pub width: f32,
    /// How far it strays from the straight way, as a share of its length, and how often a second it jumps. `None` for a
    /// straight one.
    pub jagged: Option<[f32; 2]>,
    /// Ink, and not light.
    pub is_dark: bool,
}

impl Strand {
    #[must_use]
    pub fn lightning(color: Vec3, width: f32) -> Self {
        Self {
            color,
            alpha: 1.0,
            white: [0.85, 0.22, 0.06, 0.0],
            width,
            jagged: Some([0.16, 22.0]),
            is_dark: false,
        }
    }
}

/// Something that flies from one place to another.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Flight {
    pub color: Vec3,
    pub alpha: f32,
    /// Ink, and not light.
    pub is_dark: bool,
    pub width: f32,
    pub seconds: f32,
    /// How long it is, in seconds of its way.
    pub tail: f32,
    /// How much it goes out of its way, and how much it sways, in metres.
    pub bow: f32,
    pub sway: f32,
}

impl Default for Flight {
    fn default() -> Self {
        Self {
            color: Vec3::ONE,
            alpha: 0.9,
            is_dark: false,
            width: 0.07,
            seconds: 0.6,
            tail: 0.25,
            bow: 1.0,
            sway: 0.07,
        }
    }
}

/// A place on a curve that four points give.
#[must_use]
pub fn bend_at(t: f32, [a, b, c, d]: [Vec3; 4]) -> Vec3 {
    let s = 1.0 - t;
    a * s * s * s + b * 3.0 * s * s * t + c * 3.0 * s * t * t + d * t * t * t
}

impl Scene<'_> {
    /// A line between two places. Whoever asks for it moves its ends with [`Scene::stretch`].
    pub fn strand(&mut self, strand: Strand, from: Vec3, to: Vec3) -> Option<NodeId> {
        let color = strand.color.extend(strand.alpha);
        let white = Vec4::from(strand.white);
        let paint = if strand.is_dark {
            Paint::Ink
        } else {
            Paint::Arc
        };
        let material = self.kit.line(self.tree, paint)?;
        let node = self.tree.spawn_3d(self.root, "strand", Transform::IDENTITY);
        let mut beam = Beam3d::new(material, from, to, strand.width);
        beam.values = line_values(color, white);
        if let Some([spread, changes]) = strand.jagged {
            beam = beam.with_shape(BeamShape::Lightning { spread, changes });
        }
        self.tree.insert(node, beam);
        Some(node)
    }

    pub fn stretch(&mut self, node: NodeId, from: Vec3, to: Vec3, width: f32) {
        if let Some(beam) = self.tree.get_mut::<Beam3d>(node) {
            (beam.from, beam.to, beam.width) = (from.into(), to.into(), width);
        }
    }

    /// Lightning that crackles between two places for a moment.
    pub fn arc(&mut self, strand: Strand, from: Vec3, to: Vec3, seconds: f32) {
        let Some(node) = self.strand(strand, from, to) else {
            return;
        };
        self.drive(node, move |scene, age| {
            let left = 1.0 - age / seconds;
            scene.stretch(node, from, to, strand.width * left.max(0.0).sqrt());
            left > 0.0
        });
    }

    /// Short lightning that jumps out of a place.
    pub fn arcs(&mut self, at: Vec3, color: Vec3, count: u32, seconds: f32, reach: [f32; 2]) {
        for _ in 0..count {
            let way = any_way(self, [-0.6, 0.9]);
            let to = at + way * self.dice.between(reach[0], reach[1]);
            self.arc(Strand::lightning(color, 0.05), at, to, seconds);
        }
    }

    /// Dark threads that are thrown out, curl and fall.
    pub fn ink(&mut self, at: Vec3, count: u32, reach: f32) {
        let color = super::palette::DARK_INK.extend(0.9);
        let white = Vec4::new(0.0, 0.7, 0.3, 0.0);
        let Some(material) = self.kit.line(self.tree, Paint::Ink) else {
            return;
        };
        for _ in 0..count {
            let way = any_way(self, [0.0, 0.5]);
            let side = way.cross(Vec3::Y).normalize_or(Vec3::X);
            let speed = self.dice.between(1.2, 1.9) * reach;
            let curl = self.dice.between(-1.0, 1.0) * reach;
            let node = self.tree.spawn_3d(self.root, "ink", Transform::at(at));
            let edge = [Vec3::Y * 0.02 * reach, Vec3::NEG_Y * 0.02 * reach];
            let mut trail = Trail3d::new(material, edge, 0.18);
            trail.values = line_values(color, white);
            self.tree.insert(node, trail);
            self.drive(node, move |scene, age| {
                let t = age.min(0.4);
                let place = at + way * speed * t * (1.0 - 0.5 * t) + side * curl * 0.5 * t * t
                    - Vec3::Y * 2.6 * t * t * reach;
                put(scene.tree, node, Transform::at(place));
                if age >= 0.4
                    && let Some(trail) = scene.tree.get_mut::<Trail3d>(node)
                {
                    trail.emitting = false;
                }
                age < 0.6
            });
        }
    }

    /// A streak of light or a thread of ink that flies to a place in a bow. It is over when `to` says nothing.
    pub fn fly(
        &mut self,
        flight: Flight,
        from: Vec3,
        mut to: impl FnMut(&mut Scene<'_>) -> Option<Vec3> + 'static,
    ) {
        let Some(first) = to(self) else { return };
        let color = flight.color.extend(flight.alpha);
        let (paint, white) = if flight.is_dark {
            (Paint::Ink, Vec4::new(0.0, 0.7, 0.3, 0.0))
        } else {
            (Paint::Arc, Vec4::new(0.35, 0.25, 0.3, 0.0))
        };
        let Some(material) = self.kit.line(self.tree, paint) else {
            return;
        };
        let way = first - from;
        let long = way.length();
        let mut aside = |share: f32| {
            let way = any_way(self, [-0.6, 0.9]);
            way * self.dice.between(0.3, 1.0) * flight.bow * (0.3 + share * long)
        };
        let bows = [aside(0.12), aside(0.1)];
        let sway = self.dice.between(0.0, TAU);
        let across = way.cross(self.to_eye(from)).normalize_or(Vec3::Y) * flight.width * 0.5;
        let node = self.tree.spawn_3d(self.root, "flight", Transform::at(from));
        let mut trail = Trail3d::new(material, [across, -across], flight.tail);
        trail.values = line_values(color, white);
        self.tree.insert(node, trail);
        let mut last = first;
        self.drive(node, move |scene, age| {
            last = to(scene).unwrap_or(last);
            let t = (age / flight.seconds).min(1.0).powf(1.25);
            let place = bend_at(
                t,
                [
                    from,
                    from.lerp(last, 0.3) + bows[0],
                    from.lerp(last, 0.7) + bows[1],
                    last,
                ],
            );
            let swing = Vec3::new((t * 13.0 + sway).sin(), (t * 10.0 + sway * 1.7).cos(), 0.0);
            let place = place + swing * flight.sway * (t * PI).sin();
            put(scene.tree, node, Transform::at(place));
            if t >= 1.0
                && let Some(trail) = scene.tree.get_mut::<Trail3d>(node)
            {
                trail.emitting = false;
            }
            age < flight.seconds + flight.tail
        });
    }

    /// A large ring of bent air, only for a player who wants all there is: of their own power, or close to the camera.
    pub fn screen_pulse(
        &mut self,
        power: &Power,
        at: Vec3,
        radius: f32,
        seconds: f32,
        strength: f32,
    ) {
        let own = power.caster.is_some() && power.caster == self.play.stepper.player_index();
        if self.is_ultra() && (own || self.eye.distance(at) <= NEAR_EYE) {
            self.bend_behind(at, [radius * 0.1, radius], seconds, strength);
        }
    }

    /// A ball that bends what is behind it while it swells.
    pub fn bend(&mut self, at: Vec3, across: [f32; 2], seconds: f32, strength: f32) {
        self.bend_as(at, across, seconds, (strength, false));
    }

    /// The same for one that is large: what stands in front of what it bends stays where it is.
    pub fn bend_behind(&mut self, at: Vec3, across: [f32; 2], seconds: f32, strength: f32) {
        self.bend_as(at, across, seconds, (strength, true));
    }

    fn bend_as(
        &mut self,
        at: Vec3,
        [from, to]: [f32; 2],
        seconds: f32,
        (strength, is_behind): (f32, bool),
    ) {
        let place = sized(at, from * 2.0);
        let guard = f32::from(u8::from(is_behind));
        self.shown(Shape::Ball, Paint::Bend, place, move |_, age, own| {
            let gone = age / seconds;
            let radius = from + (to - from) * ease_out(gone, 2.0);
            own.scale = Vec3::splat(radius * 2.0);
            let alpha = 1.0 - super::scene::smooth(0.4, 1.0, gone);
            (gone < 1.0).then(|| Values {
                color: Vec3::ONE.extend(alpha),
                b: [guard, 0.0, 0.0, 0.0],
                ..Values::new(Vec3::ONE, [strength, 0.0, 0.0, 0.0])
            })
        });
    }
}
