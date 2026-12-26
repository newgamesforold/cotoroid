// SPDX-License-Identifier: GPL-3.0-or-later
//! What runs from one person to another for a while: lightning, a jet of fire or cold, ion pulses, a stunning tube, a drain.

use siloxide::asset::Transform;
use siloxide::prelude::*;

use super::bursts::{Ring, Sparks, Spray};
use super::kit::{Paint, Shape, Values};
use super::marks::{Mark, Stain};
use super::palette::{COLD, DARK_CRIMSON, DARK_INK, ION, STUN_WHITE, shown};
use super::scene::{Scene, along, put};
use super::strands::{Flight, Strand};
use super::visuals::Life;

/// How it looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    Lightning,
    Flame,
    Cold,
    Ion,
    Stun,
    Drain,
}

impl Style {
    /// By the name of the visual effect.
    #[must_use]
    pub fn named(effect: &str) -> Self {
        let name = format!("_{}", effect.to_uppercase());
        let styles: [(&[&str], Self); 5] = [
            (&["FLAME"], Self::Flame),
            (&["COLD"], Self::Cold),
            (&["_ION"], Self::Ion),
            (&["STUN"], Self::Stun),
            (&["DRAIN", "DEATH"], Self::Drain),
        ];
        let known = styles
            .iter()
            .find(|(parts, _)| parts.iter().any(|part| name.contains(part)));
        known.map_or(Self::Lightning, |known| known.1)
    }

    /// The colour of its light.
    fn color(self) -> Vec3 {
        match self {
            Self::Lightning => super::palette::SITH_BLOOM,
            Self::Flame => shown(1.0, 0.55, 0.2),
            Self::Cold => COLD,
            Self::Ion => ION,
            Self::Stun => STUN_WHITE,
            Self::Drain => DARK_CRIMSON,
        }
    }

    /// How bright its lamp is, how far that reaches, and where on the way it is.
    fn lamp(self) -> Option<[f32; 3]> {
        match self {
            Self::Lightning => Some([1.6, 5.0, 0.6]),
            Self::Flame => Some([1.6, 5.0, 0.08]),
            Self::Cold => Some([0.8, 3.5, 0.5]),
            Self::Ion => Some([1.0, 3.5, 0.5]),
            Self::Stun => Some([1.0, 3.5, 0.9]),
            Self::Drain => None,
        }
    }

    /// The paint of the whole, and its width in metres.
    fn body(self) -> Option<(Paint, f32)> {
        match self {
            Self::Lightning => None,
            Self::Flame => Some((Paint::Jet, 0.6)),
            Self::Cold => Some((Paint::Frost, 0.5)),
            Self::Ion => Some((Paint::Pulses, 0.5)),
            Self::Stun => Some((Paint::Rings, 0.36)),
            Self::Drain => Some((Paint::Haze, 0.4)),
        }
    }
}

/// Where someone is held or hit: by the numbers of the scripts.
#[must_use]
pub fn hooks(part: i32) -> &'static [&'static str] {
    match part {
        0 | 4 => &["rhand"],
        2 => &["headhook", "head"],
        3 => &["lhand"],
        _ => &["impact", "chest"],
    }
}

/// Where a beam that misses goes: past the target.
#[must_use]
pub fn beside(from: Vec3, to: Vec3, flips: bool) -> Vec3 {
    let way = (to - from).with_y(0.0);
    let side = way.cross(Vec3::Y).normalize_or(Vec3::X);
    to + side * if flips { -0.7 } else { 0.7 } + Vec3::Y * 0.15
}

/// The way of a beam at a moment. Nothing once one of its ends is gone.
pub type Way = Box<dyn FnMut(&mut Scene<'_>) -> Option<[Vec3; 2]>>;

impl Scene<'_> {
    /// A place on someone, or near where it would be.
    pub fn part(&mut self, index: usize, part: i32) -> Vec3 {
        if let Some(at) = self.hook(index, hooks(part)) {
            return at;
        }
        match part {
            1 => self.chest(index),
            2 => self.feet(index) + Vec3::Y * self.height(index) * 0.9,
            _ => self.hand(index, &[]),
        }
    }

    /// Let something run between two places as long as `life` says.
    pub fn beam(&mut self, style: Style, mut way: Way, life: Life) {
        let Some([from, to]) = way(self) else { return };
        let color = style.color();
        let mut strands = Vec::new();
        if style == Style::Lightning {
            for (width, spread) in [(0.16, 0.07), (0.1, 0.11)] {
                let strand = Strand {
                    jagged: Some([spread, 22.0]),
                    ..Strand::lightning(color, width)
                };
                strands.extend(self.strand(strand, from, to).map(|node| (node, width)));
            }
        }
        let body = style.body().and_then(|(paint, width)| {
            let shape = if style == Style::Stun {
                Shape::Tube
            } else {
                Shape::Floor
            };
            let node = self.mesh(shape, paint, Transform::at(from), &Values::default())?;
            Some((node, width))
        });
        let lamp = style
            .lamp()
            .map(|[_, range, _]| self.lamp(self.root, to, color, 0.0, range));
        let mut next = 0.0;
        let mut next_mark = 0.0;
        self.drive(None, move |scene, age| {
            let ends = way(scene).filter(|_| !life.is_over(age));
            let Some([from, to]) = ends else {
                let nodes = strands.iter().map(|(node, _)| *node);
                for node in nodes.chain(body.map(|body| body.0)).chain(lamp) {
                    scene.tree.free(node);
                }
                return false;
            };
            let there = (age / 0.08).min(1.0);
            let long = (to - from).length().max(0.05);
            for (node, width) in &strands {
                scene.stretch(*node, from, to, width * there);
            }
            if let Some((node, width)) = body {
                let width = if style == Style::Flame {
                    (long * 0.22).clamp(width, 1.7)
                } else {
                    width
                };
                place(scene, node, style, [from, to], width);
                let values = Values {
                    color: color_of(style).extend(there),
                    ..Values::new(Vec3::ONE, [age, long, width, 0.0])
                };
                values.put(scene.tree, node);
            }
            if let (Some(lamp), Some([energy, _, share])) = (lamp, style.lamp()) {
                let flicker = match style {
                    Style::Lightning => 0.6 + 0.4 * scene.dice.share(),
                    Style::Flame => 0.8 + 0.2 * (age * 41.0).sin() + 0.1 * (age * 17.0 + 1.0).sin(),
                    _ => 0.85 + 0.15 * (age * 19.0).sin(),
                };
                put(scene.tree, lamp, Transform::at(from.lerp(to, share)));
                scene.shine(lamp, color, energy * flicker * there);
            }
            if scene.seconds > 0.0 && age >= next {
                next = age + PUFFS;
                scene.along_the_way(style, [from, to]);
            }
            if scene.seconds > 0.0 && age >= next_mark {
                next_mark = age + 1.6;
                scene.on_the_floor(style, to);
            }
            true
        });
    }

    /// What comes out of it all the time, for [`PUFFS`] seconds.
    fn along_the_way(&mut self, style: Style, [from, to]: [Vec3; 2]) {
        let way = to - from;
        let long = way.length();
        let speed =
            |low: f32, high: f32, seconds: f32| [long / seconds * low, long / seconds * high];
        match style {
            Style::Lightning => {
                let color = style.color();
                self.star(to, 0.5, color, 1.4, PUFFS);
                self.arcs(to, color, 1, 0.14, [0.25, 0.5]);
            }
            Style::Flame => {
                let fire = Spray {
                    count: 9,
                    way,
                    spread: 11.0,
                    speed: speed(0.85, 1.1, 0.55),
                    lift: 0.5,
                    seconds: 0.55,
                    size: [0.18, 0.28],
                    grows: 3.0,
                    color: Vec3::new(2.0, 0.65, 0.1),
                    alpha: 0.6,
                    paint: Paint::Glow,
                    streams: PUFFS,
                    ..Spray::default()
                };
                self.throw(&fire, from);
                let smoke = Spray {
                    count: 2,
                    spread: 18.0,
                    speed: speed(0.5, 0.8, 0.8),
                    lift: 0.9,
                    seconds: 0.8,
                    size: [0.3, 0.45],
                    color: Vec3::new(0.35, 0.06, 0.03),
                    alpha: 0.35,
                    ..fire
                };
                self.throw(&smoke, from);
                self.sparks(
                    Sparks::HIT.count(2),
                    from + way * 0.15,
                    way,
                    Vec3::new(3.0, 1.4, 0.4),
                );
                self.star(to, 0.9, shown(1.0, 0.55, 0.15), 1.0, PUFFS);
            }
            Style::Cold => {
                let half = Vec3::new(way.x.abs(), way.y.abs(), way.z.abs()) * 0.5 + 0.1;
                let shape = siloxide::asset::EmitterShape::Box { extents: half };
                let mist = Spray {
                    count: 4,
                    speed: [0.1, 0.4],
                    lift: -0.25,
                    seconds: 0.9,
                    size: [0.25, 0.45],
                    grows: 1.5,
                    color: Vec3::new(0.6, 0.85, 1.1),
                    alpha: 0.16,
                    shape,
                    ..Spray::default()
                };
                self.throw(&mist, from + way * 0.5);
                let crystals = Spray {
                    count: 3,
                    lift: -0.6,
                    size: [0.03, 0.07],
                    grows: 1.0,
                    color: Vec3::new(1.6, 2.0, 2.4),
                    alpha: 1.0,
                    paint: Paint::Mote,
                    ..mist
                };
                self.throw(&crystals, from + way * 0.5);
                self.star(to, 0.5, COLD, 0.9, PUFFS);
            }
            Style::Ion => {
                self.arcs(to, ION, 2, 0.15, [0.28, 0.5]);
                let ring = Ring {
                    color: ION * 1.5,
                    alpha: 0.5,
                    radius: [0.08, 1.0],
                    width: 0.09,
                    grows: 0.9,
                    seconds: 0.9,
                    fades: 0.0,
                    paint: Paint::RingFacing,
                    broken: 0.7,
                    ..Ring::default()
                };
                self.ring(ring, to);
                self.star(to, 0.6, ION, 0.9, PUFFS);
            }
            Style::Stun => {
                let sparks = Sparks::HIT.count(5);
                self.sparks(sparks, to, from - to, STUN_WHITE * 1.6);
                self.star(to, 0.7, STUN_WHITE, 1.0, PUFFS);
            }
            Style::Drain => {
                for n in 0..3 {
                    let start = to + super::bursts::any_way(self, [-0.8, 0.8]) * 0.3;
                    let flight = Flight {
                        color: if n == 2 { DARK_INK } else { DARK_CRIMSON * 1.1 },
                        is_dark: n == 2,
                        width: 0.09,
                        seconds: self.dice.between(0.8, 1.2),
                        ..Flight::default()
                    };
                    self.fly(flight, start, move |_| Some(from));
                }
            }
        }
    }

    fn on_the_floor(&mut self, style: Style, to: Vec3) {
        let mark = match style {
            Style::Flame => Mark {
                alpha: 0.45,
                seconds: 2.0,
                ..Mark::scorch(1.3, 0.2)
            },
            Style::Cold => Mark {
                stain: Stain::Frost,
                color: COLD,
                alpha: 0.3,
                seconds: 2.0,
                ..Mark::scorch(1.1, 0.2)
            },
            _ => return,
        };
        self.mark(mark, to - Vec3::Y, Vec3::Y);
    }
}

/// How often a beam gives off something new, in seconds.
const PUFFS: f32 = 0.25;

/// The strip has the colours of fire and cold itself.
fn color_of(style: Style) -> Vec3 {
    match style {
        Style::Flame | Style::Cold | Style::Lightning => Vec3::ONE,
        Style::Ion => ION * 1.2,
        Style::Stun => STUN_WHITE,
        Style::Drain => DARK_CRIMSON,
    }
}

fn place(scene: &mut Scene<'_>, node: NodeId, style: Style, [from, to]: [Vec3; 2], width: f32) {
    let way = to - from;
    let long = way.length().max(0.05);
    let middle = (from + to) * 0.5;
    let own = if style == Style::Stun {
        // The tube has a radius of one metre and stands upright.
        Transform {
            rotation: Quat::from_rotation_arc(Vec3::Y, way.normalize_or(Vec3::Y)),
            scale: Vec3::new(width * 0.5, long, width * 0.5),
            ..Transform::at(middle)
        }
    } else {
        Transform {
            scale: Vec3::new(1.0, 1.0, long),
            ..along(middle, way)
        }
    };
    put(scene.tree, node, own);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_beam_looks_like_its_name() {
        assert_eq!(Style::named("VFX_BEAM_FLAME_SPRAY"), Style::Flame);
        assert_eq!(Style::named("VFX_BEAM_ION_RAY_01"), Style::Ion);
        assert_eq!(Style::named("VFX_BEAM_DROID_STUN"), Style::Stun);
        assert_eq!(Style::named("VFX_BEAM_DEATH_FIELD_TENTACLE"), Style::Drain);
        // Not everything with those three letters is ion.
        assert_eq!(Style::named("VFX_BEAM_VISION"), Style::Lightning);
    }

    #[test]
    fn a_miss_goes_past() {
        let to = beside(Vec3::ZERO, Vec3::Z * 5.0, false);
        assert!((to.x.abs() - 0.7).abs() < 1e-5 && to.z == 5.0);
        assert_eq!(beside(Vec3::ZERO, Vec3::Z * 5.0, true).x, -to.x);
    }
}
