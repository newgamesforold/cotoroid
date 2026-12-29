// SPDX-License-Identifier: GPL-3.0-or-later
//! Explosions: a flash, fire that turns to smoke, dust along the floor, sparks and pieces, and what is left on the floor.

use std::f32::consts::TAU;

use glam::Vec4;
use siloxide::asset::{Curve, Emitter, EmitterShape, Gradient, Param, Transform};
use siloxide::prelude::*;
use siloxide::world::Light3d;

use super::kit::{Paint, Shape, Values, sized};
use super::marks::Mark;
use super::palette::shown;
use super::scene::{Scene, smooth};

/// How wide the mark is that an explosion leaves, for each metre of its radius.
const SCORCH: f32 = 1.8;
/// How long the mark takes to come, in seconds: the fire hides the beginning.
const REVEAL: f32 = 0.5;

/// What kind of grenade it was.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Family {
    /// Fire and pieces, as from any explosion.
    #[default]
    Plain,
    Thermal,
    Plasma,
    Cryo,
    Ion,
    Stun,
    Sonic,
    Gas,
    Adhesive,
}

impl Family {
    /// The kind of grenade that a visual effect is named after.
    #[must_use]
    pub fn named(effect: &str) -> Option<Self> {
        let name = effect.to_uppercase();
        let families = [
            ("FRAGMENTATION", Self::Plain),
            ("STUN", Self::Stun),
            ("THERMAL", Self::Thermal),
            ("POISON", Self::Gas),
            ("SONIC", Self::Sonic),
            ("ADHESIVE", Self::Adhesive),
            ("CRYOBAN", Self::Cryo),
            ("PLASMA", Self::Plasma),
            // Last, as another one has it in its name.
            ("ION", Self::Ion),
        ];
        let known = families.iter().find(|(part, _)| name.contains(part));
        known
            .filter(|_| name.contains("GRENADE_"))
            .map(|known| known.1)
    }

    /// Whether it burns. The others leave no mark.
    #[must_use]
    pub fn burns(self) -> bool {
        matches!(self, Self::Plain | Self::Thermal | Self::Plasma)
    }
}

/// An explosion.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Blast {
    pub family: Family,
    /// Of the fire, in metres.
    pub radius: f32,
    /// How long it is seen, in seconds.
    pub life: f32,
    /// Of the smoke, as light.
    pub smoke: Vec3,
    /// How bright its flash is.
    pub energy: f32,
    /// Whether there is fire, and not only smoke.
    pub hot: bool,
    /// Whether things fly out of it.
    pub scatters: bool,
    pub leaves_mark: bool,
}

impl Default for Blast {
    fn default() -> Self {
        Self {
            family: Family::Plain,
            radius: 2.0,
            life: 2.6,
            smoke: smoke_of(shown(0.22, 0.21, 0.2)),
            energy: 6.0,
            hot: true,
            scatters: true,
            leaves_mark: true,
        }
    }
}

/// How the smoke of an explosion looks whose content gives it this colour.
#[must_use]
pub fn smoke_of(color: Vec3) -> Vec3 {
    shown(0.13, 0.12, 0.11).lerp(color * 0.4, 0.4)
}

/// The numbers of the fire and the smoke at an age: [`Paint::Fire`] says what they mean.
fn cloud(blast: &Blast, t: f32, seed: f32) -> (Values, f32, f32) {
    let r = blast.radius;
    let thins = if blast.family == Family::Plasma {
        0.2
    } else {
        1.0
    };
    let swell = 1.0 - (1.0 - (t / 0.7).clamp(0.0, 1.0)).powf(2.6);
    let fire_radius = r * (0.3 + 0.65 * swell + 0.1 * smooth(0.7, 1.8, t));
    let fire_up = r * (0.55 + 0.3 * smooth(0.0, 1.5, t));
    let hot = if blast.hot { 1.0 } else { 0.0 };
    let fire = (1.0 - smooth(0.8, 1.35, t)) * hot;
    let core = (1.0 - smooth(0.1, 0.38, t)) * hot;
    let grows = 1.0 - (1.0 - ((t - 0.12) / 2.0).clamp(0.0, 1.0)).powi(2);
    let smoke_radius = r * (0.45 + 0.95 * grows);
    let life = blast.life;
    let rises = 1.0 - (1.0 - (t / life.max(0.5)).clamp(0.0, 1.0)).powf(1.7);
    let smoke_up = r * (0.6 + 1.1 * rises);
    let smoke = thins * smooth(0.2, 0.6, t) * (1.0 - smooth(0.6 * life, life, t));
    // The ball that has both in it.
    let mut ends = [f32::INFINITY, f32::NEG_INFINITY];
    for (up, radius, amount) in [
        (fire_up, fire_radius, fire),
        (smoke_up, smoke_radius, smoke),
    ] {
        if amount > 0.001 {
            ends = [ends[0].min(up - radius), ends[1].max(up + radius)];
        }
    }
    let [low, high] = if ends[0] < ends[1] { ends } else { [0.0, 0.0] };
    let (middle, radius) = ((low + high) / 2.0, (high - low) / 2.0);
    let values = Values {
        color: Vec4::new(0.0, fire_up, 0.0, fire_radius),
        other: Vec4::new(0.0, smoke_up, 0.0, smoke_radius),
        a: [fire, smoke, core, fire_radius * 0.55],
        b: blast.smoke.extend(seed).to_array(),
        c: [t, smooth(0.35 * life, life, t), middle, 0.0],
    };
    (values, middle, radius * 1.12)
}

/// A ring of dust or mist that creeps over the floor. All lengths are shares of the explosion's radius.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mist {
    pub color: Vec3,
    /// How far out it begins and how much further it goes, and in how many seconds.
    pub radius: [f32; 2],
    pub grows: f32,
    /// Half its width at the beginning, and how much is added.
    pub width: [f32; 2],
    pub height: f32,
    /// When it begins and is all there, and when it begins to go and is gone.
    pub comes: [f32; 2],
    pub goes: [f32; 2],
    pub most: f32,
    /// How much light of the fire falls on it at first.
    pub glow: f32,
}

/// The dust of an explosion.
const DUST: Mist = Mist {
    color: Vec3::new(0.25, 0.23, 0.21),
    radius: [0.35, 1.25],
    grows: 1.0,
    width: [0.2, 0.14],
    height: 0.42,
    comes: [0.04, 0.2],
    goes: [0.5, 1.7],
    most: 0.7,
    glow: 1.0,
};

/// A light that goes out: at first quickly, then what is left of it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Flash {
    pub color: Vec3,
    pub energy: f32,
    pub range: f32,
    pub decay: f32,
    /// What is left, and until when.
    pub tail: [f32; 2],
    pub flicker: f32,
    /// It goes on and off, as that of a flash grenade.
    pub strobes: bool,
}

/// How bright something is that goes on and off.
#[must_use]
pub fn strobe(t: f32) -> f32 {
    if t < 0.07 || (0.13..0.2).contains(&t) || (0.27..0.42).contains(&t) {
        1.0
    } else if t < 0.5 {
        0.12
    } else {
        0.3
    }
}

/// Colours that are brighter than white, over the life of something hot.
pub fn ramp(steps: &[(f32, [f32; 4])]) -> Option<Gradient> {
    let steps = steps.iter().map(|(at, color)| (*at, Vec4::from(*color)));
    Some(Gradient::new(steps))
}

/// Things that are thrown out of an explosion.
#[derive(Debug, Clone)]
pub struct Thrown {
    pub count: u32,
    pub seconds: f32,
    pub speed: [f32; 2],
    pub spread: f32,
    pub flatness: f32,
    pub gravity: f32,
    pub damping: [f32; 2],
    /// Wide and long, in metres, and how much that differs.
    pub size: Vec2,
    pub sizes: [f32; 2],
    /// Over its life.
    pub scale: Vec<(f32, f32)>,
    /// Degrees in a second.
    pub spin: f32,
    pub colors: Option<Gradient>,
    pub paint: Paint,
    pub from: f32,
    pub explosiveness: f32,
}

impl Default for Thrown {
    fn default() -> Self {
        Self {
            count: 16,
            seconds: 1.0,
            speed: [1.0, 5.0],
            spread: 100.0,
            flatness: 0.0,
            gravity: -9.8,
            damping: [0.2, 1.8],
            size: Vec2::ONE,
            sizes: [0.3, 1.7],
            scale: vec![(0.0, 1.0), (0.7, 0.85), (1.0, 0.0)],
            spin: 0.0,
            colors: None,
            paint: Paint::Spark,
            from: 0.2,
            explosiveness: 1.0,
        }
    }
}

impl Scene<'_> {
    /// Let something explode at a place on the floor.
    pub fn explode(&mut self, blast: Blast, at: Vec3) {
        let blast = self.prepared(blast);
        if blast.family.burns() {
            self.burn(&blast, at);
            if blast.leaves_mark {
                self.scorch(at, blast.radius * SCORCH);
            }
        }
        self.show_family(&blast, at);
    }

    /// Burn a mark into whatever is below.
    pub fn scorch(&mut self, at: Vec3, across: f32) {
        self.mark(Mark::scorch(across, REVEAL), at, Vec3::Y);
    }

    fn burn(&mut self, blast: &Blast, at: Vec3) {
        let own = *blast;
        let r = own.radius;
        let middle = at + Vec3::Y * r * 0.6;
        let is_plasma = own.family == Family::Plasma;
        // With all there is, a wave runs out that bends what is behind it.
        if own.hot && self.is_ultra() {
            // Weaker than a thin ring would be: the whole ball bends.
            let strength = (0.01 + 0.004 * r).clamp(0.01, 0.022);
            self.bend_behind(middle, [r * 0.4, r * 3.0], 0.9, strength);
        }
        if own.hot {
            let (lights, glares, strength) = colors(own.family);
            let node = self.lamp(self.root, middle, lights[0], 0.0, r * 5.0);
            self.drive(node, move |scene, t| {
                let burst = (t / 0.02).clamp(0.0, 1.0) * (-t * 11.0).exp();
                let glow = 0.3 * (1.0 - smooth(0.1, 1.2, t));
                let color = lights[0].lerp(lights[1], smooth(0.05, 0.6, t));
                let color = color.lerp(lights[2], smooth(0.6, 1.3, t));
                scene.shine(node, color, own.energy * (burst + glow));
                t < 1.3
            });
            let seconds = 0.35;
            self.shown(
                Shape::Square,
                Paint::Glare,
                sized(middle, r * 5.0),
                move |_, t, _| {
                    let light = 1.4 * (-t * 26.0).exp() + 0.05 * (1.0 - smooth(0.0, 0.3, t));
                    let color = glares[0].lerp(glares[1], smooth(0.0, 0.3, t));
                    (t < seconds).then(|| Values::new(color, [strength * light, r * 1.2, 0.0, 0.0]))
                },
            );
        }
        let seed = self.dice.between(1.3, 51.3);
        let paint = if is_plasma {
            Paint::Plasma
        } else {
            Paint::Fire
        };
        self.shown(Shape::Ball, paint, Transform::at(at), move |_, t, place| {
            let (values, up, radius) = cloud(&own, t, seed);
            place.translation = at + Vec3::Y * up;
            place.scale = Vec3::splat((radius * 2.0).max(0.01));
            (t < own.life).then_some(values)
        });
        if is_plasma {
            return;
        }
        let glow = if own.hot { 1.0 } else { 0.0 };
        self.mist(Mist { glow, ..DUST }, r, at);
        if own.scatters {
            self.scatter(r, middle);
        }
    }

    /// Glowing sparks and pieces of whatever it was.
    fn scatter(&mut self, r: f32, at: Vec3) {
        let sparks = Thrown {
            count: 56,
            speed: [r * 1.5, r * 11.0],
            size: Vec2::new(0.07, 0.85),
            colors: ramp(&[
                (0.0, [6.0, 4.8, 2.4, 1.0]),
                (0.18, [4.2, 1.6, 0.25, 1.0]),
                (0.55, [2.2, 0.4, 0.04, 0.85]),
                (1.0, [0.6, 0.06, 0.0, 0.0]),
            ]),
            from: r * 0.12,
            ..Thrown::default()
        };
        self.fling(&sparks, at);
        let low = Thrown {
            count: 14,
            seconds: 0.8,
            spread: 90.0,
            flatness: 0.9,
            ..sparks
        };
        self.fling(&low, at);
        let pieces = Thrown {
            count: 30,
            seconds: 1.3,
            speed: [r * 1.2, r * 5.2],
            spread: 90.0,
            damping: [0.5, 1.8],
            size: Vec2::new(0.09, 0.16),
            sizes: [0.3, 1.4],
            scale: vec![(0.0, 1.0), (0.85, 1.0), (1.0, 0.0)],
            spin: 900.0,
            colors: ramp(&[
                (0.0, [2.2, 0.55, 0.08, 1.0]),
                (0.2, [0.9, 0.12, 0.02, 1.0]),
                (0.45, [0.12, 0.015, 0.0, 1.0]),
                (1.0, [0.0, 0.0, 0.0, 1.0]),
            ]),
            paint: Paint::Chip,
            from: r * 0.2,
            ..Thrown::default()
        };
        self.fling(&pieces, at);
        let large = Thrown {
            count: 5,
            seconds: 1.2,
            speed: [r * 0.6, r * 2.0],
            spread: 75.0,
            gravity: -17.0,
            damping: [0.1, 0.4],
            sizes: [2.0, 3.4],
            spin: 300.0,
            ..pieces.clone()
        };
        self.fling(&large, at);
        let flat = Thrown {
            count: 8,
            seconds: 1.0,
            speed: [r * 2.0, r * 6.0],
            flatness: 0.9,
            spin: 600.0,
            ..pieces
        };
        self.fling(&flat, at);
    }

    /// Throw things, all at once or over their time.
    pub fn fling(&mut self, thrown: &Thrown, at: Vec3) {
        let still = |value: f32| Curve::linear([(0.0, value), (1.0, value)]);
        let emitter = Emitter {
            amount: thrown.count.max(1),
            lifetime: thrown.seconds,
            lifetime_randomness: 0.2,
            one_shot: true,
            explosiveness: thrown.explosiveness,
            randomness: 0.5,
            shape: EmitterShape::Sphere {
                radius: thrown.from,
            },
            direction: Vec3::Y,
            spread: thrown.spread.min(180.0),
            flatness: thrown.flatness,
            velocity: thrown.speed[0]..=thrown.speed[1],
            gravity: Vec3::Y * thrown.gravity,
            damping: Param::new(thrown.damping[0], thrown.damping[1]),
            angle: Param::new(-180.0, 180.0),
            angular_velocity: Param::new(-thrown.spin, thrown.spin),
            align_y: thrown.paint == Paint::Spark,
            scale: Param::new(thrown.sizes[0], thrown.sizes[1])
                .over_life(Curve::linear(thrown.scale.iter().copied())),
            scale_axes: Some([still(thrown.size.x), still(thrown.size.y), still(1.0)]),
            color_ramp: thrown.colors.clone(),
            ..Emitter::default()
        };
        self.spray(emitter, thrown.paint, at);
    }

    /// Dust or mist along the floor, for an explosion with a radius.
    pub fn mist(&mut self, mist: Mist, r: f32, at: Vec3) {
        let seed = self.dice.between(0.0, 35.0);
        self.shown(
            Shape::Ball,
            Paint::Dust,
            Transform::at(at),
            move |_, t, place| {
                let share = (t / mist.grows).clamp(0.0, 1.5);
                let far = 1.0 - (1.0 - share.min(1.0)).powf(2.2);
                let radius = r * (mist.radius[0] + mist.radius[1] * far);
                let width = r * (mist.width[0] + mist.width[1] * share);
                let height = r * mist.height;
                let there = smooth(mist.comes[0], mist.comes[1], t);
                let there = there * (1.0 - smooth(mist.goes[0], mist.goes[1], t)) * mist.most;
                let bound = radius + width * 1.8;
                let half = Vec3::new(bound, height * 1.6, bound);
                place.scale = half * 2.0;
                let glow = mist.glow * (1.0 - t * 1.4).max(0.0);
                (t < mist.goes[1]).then(|| Values {
                    color: mist.color.extend(glow),
                    other: Vec4::ZERO,
                    a: [radius, width, height, there],
                    b: half.extend(seed).to_array(),
                    c: [t, 0.0, 0.0, 0.0],
                })
            },
        );
    }

    /// A light that goes out by itself.
    pub fn flash(&mut self, flash: Flash, at: Vec3) {
        let node = self.lamp(self.root, at, flash.color, 0.0, flash.range);
        self.drive(node, move |scene, t| {
            let [tail, until] = flash.tail;
            let mut energy = flash.energy * (-t * flash.decay).exp();
            energy += tail * (1.0 - smooth(0.05, until, t));
            energy *= 1.0 + flash.flicker * (t * 83.0 + flash.energy).sin() * (t * 37.0).sin();
            if flash.strobes {
                energy *= strobe(t);
            }
            scene.shine(node, flash.color, energy.max(0.0));
            t < until || flash.energy * (-t * flash.decay).exp() > 0.01
        });
    }

    /// A glare that goes out by itself.
    pub fn glare(
        &mut self,
        at: Vec3,
        size: f32,
        color: Vec3,
        [strength, decay]: [f32; 2],
        strobes: bool,
    ) {
        self.shown(
            Shape::Square,
            Paint::Glare,
            sized(at, size),
            move |_, t, _| {
                let left = strength * (-t * decay).exp();
                let light = if strobes { left * strobe(t) } else { left };
                (left > 0.01).then(|| Values::new(color, [light, size * 0.24, 0.0, 0.0]))
            },
        );
    }

    /// Set how a lamp shines.
    pub fn shine(&mut self, node: NodeId, color: Vec3, energy: f32) {
        self.tree.set_visible(node, energy > 0.01);
        if let Some(Light3d(light)) = self.tree.get_mut::<Light3d>(node) {
            (light.color, light.energy) = (color, energy);
        }
    }

    /// Lightning that hops over the floor round a place.
    pub fn crawl(&mut self, at: Vec3, color: Vec3, count: u32, reach: f32, window: f32) {
        for _ in 0..count {
            let begins = self.dice.between(0.0, window);
            let seconds = self.dice.between(0.18, 0.4);
            let (turn, bend) = (self.dice.between(0.0, TAU), self.dice.between(-1.4, 1.4));
            let start = self.dice.between(0.0, 0.5) * reach;
            let long = self.dice.between(0.7, 1.5) * reach;
            let flat = |angle: f32| Vec3::new(angle.cos(), 0.0, angle.sin());
            let from = at + flat(turn) * start + Vec3::Y * 0.06;
            let to = from + flat(turn + bend) * long;
            self.after(begins, move |scene| {
                let strand = super::strands::Strand::lightning(color, 0.05 + reach * 0.02);
                scene.arc(strand, from, to, seconds);
            });
        }
    }
}

/// The colours of the light at the beginning, in the middle and at the end, those of the glare, and how strong that is.
fn colors(family: Family) -> ([Vec3; 3], [Vec3; 2], f32) {
    match family {
        Family::Thermal => (
            [
                shown(1.0, 0.97, 0.88),
                shown(1.0, 0.5, 0.12),
                shown(0.8, 0.14, 0.02),
            ],
            [shown(1.0, 0.98, 0.9), shown(1.0, 0.8, 0.4)],
            1.5,
        ),
        Family::Plasma => (
            [
                shown(0.8, 0.85, 1.0),
                shown(0.45, 0.35, 1.0),
                shown(0.2, 0.1, 0.6),
            ],
            [shown(0.85, 0.9, 1.0), shown(0.5, 0.45, 1.0)],
            1.2,
        ),
        _ => (
            [
                shown(1.0, 0.92, 0.75),
                shown(1.0, 0.42, 0.1),
                shown(0.8, 0.12, 0.02),
            ],
            [shown(1.0, 0.95, 0.8), shown(1.0, 0.75, 0.35)],
            1.0,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_grenade_is_known_by_its_effect() {
        let family = |name: &str| Family::named(name);
        assert_eq!(family("VFX_FNF_GRENADE_FRAGMENTATION"), Some(Family::Plain));
        assert_eq!(family("vfx_fnf_grenade_ion"), Some(Family::Ion));
        assert_eq!(family("VFX_FNF_GRENADE_CRYOBAN"), Some(Family::Cryo));
        assert_eq!(family("VFX_IMP_STUN"), None);
        assert_eq!(family("VFX_FNF_GRENADE_OTHER"), None);
    }

    #[test]
    fn fire_turns_to_smoke_that_goes() {
        let blast = Blast::default();
        let at = |t: f32| cloud(&blast, t, 0.0).0.a;
        assert!(at(0.1)[0] > 0.99 && at(0.1)[1] < 0.01);
        assert!(at(1.4)[0] < 0.01 && at(1.4)[1] > 0.9);
        assert!(at(2.6)[1] < 0.01);
        // The ball has the whole of both in it.
        let (values, middle, radius) = cloud(&blast, 0.7, 0.0);
        for ball in [values.color, values.other] {
            assert!(ball.y + ball.w <= middle + radius && ball.y - ball.w >= middle - radius);
        }
    }

    #[test]
    fn a_flash_goes_on_and_off() {
        assert_eq!(strobe(0.0), 1.0);
        assert!(strobe(0.1) < 0.2 && strobe(0.15) > 0.9);
    }
}
