// SPDX-License-Identifier: GPL-3.0-or-later
//! What each kind of grenade adds to an explosion, or shows in its place.

use std::f32::consts::TAU;

use siloxide::prelude::*;

use super::explosions::{Blast, Family, Flash, Mist, Thrown, ramp};
use super::kit::{Paint, Shape, Values, sized};
use super::palette::{SONIC, STASIS_ICE, shown};
use super::scene::{Scene, ease_out, smooth};
use super::strands::Strand;

/// A ball of light that swells. Lengths are shares of the explosion's radius.
#[derive(Debug, Clone, Copy)]
struct Orb {
    color: Vec3,
    radius: [f32; 2],
    seconds: f32,
    strength: f32,
    crackles: f32,
    bands: f32,
    /// How high its middle is.
    up: f32,
    paint: Paint,
}

impl Default for Orb {
    fn default() -> Self {
        Self {
            color: Vec3::ONE,
            radius: [0.2, 0.9],
            seconds: 0.3,
            strength: 1.0,
            crackles: 0.0,
            bands: 0.0,
            up: 0.6,
            paint: Paint::Orb,
        }
    }
}

/// Rings that run over the floor.
#[derive(Debug, Clone, Copy)]
struct Pulse {
    color: Vec3,
    /// The diameter that they get, for each metre of the explosion's radius.
    across: f32,
    begins: f32,
    seconds: f32,
    count: f32,
    gap: f32,
    width: f32,
    crackles: f32,
}

impl Default for Pulse {
    fn default() -> Self {
        Self {
            color: Vec3::ONE,
            across: 4.4,
            begins: 0.0,
            seconds: 0.6,
            count: 1.0,
            gap: 0.0,
            width: 0.06,
            crackles: 0.0,
        }
    }
}

fn puffs(count: u32, seconds: f32, r: f32, speed: [f32; 2], sizes: [f32; 2]) -> Thrown {
    Thrown {
        count,
        seconds,
        speed: speed.map(|speed| speed * r),
        sizes: sizes.map(|size| size * r),
        gravity: 0.3,
        damping: [r * 0.9, r * 1.5],
        scale: vec![(0.0, 0.5), (0.4, 1.0), (1.0, 1.35)],
        paint: Paint::Puff,
        from: r * 0.12,
        ..Thrown::default()
    }
}

impl Scene<'_> {
    /// Some grenades are larger than what their model says, and each lasts as long as it needs.
    pub(super) fn prepared(&self, blast: Blast) -> Blast {
        let mut own = blast;
        match own.family {
            Family::Thermal => {
                own.radius = (own.radius * 1.3).min(4.0);
                own.energy = 9.0;
                own.life = own.life.max(3.0);
            }
            Family::Plasma => {
                own.energy = 8.0;
                own.smoke = shown(0.06, 0.05, 0.12);
                own.life = 2.4;
            }
            _ => {}
        }
        own
    }

    pub(super) fn show_family(&mut self, blast: &Blast, at: Vec3) {
        let r = blast.radius;
        match blast.family {
            Family::Plain => {}
            Family::Thermal => {
                let orb = Orb {
                    color: shown(1.0, 0.95, 0.8),
                    radius: [0.25, 0.85],
                    seconds: 0.35,
                    strength: 1.5,
                    ..Orb::default()
                };
                self.orb(orb, r, at);
                self.pulse(
                    Pulse {
                        color: Vec3::new(1.6, 1.05, 0.55),
                        across: 5.0,
                        begins: 0.02,
                        seconds: 0.7,
                        width: 0.07,
                        ..Pulse::default()
                    },
                    r,
                    at,
                );
            }
            Family::Plasma => self.plasma(r, at),
            Family::Cryo => self.cryo(r, at),
            Family::Ion => self.ion(r, at),
            Family::Stun => self.stun(r, at),
            Family::Sonic => self.sonic(r, at),
            Family::Gas => self.gas(r, at),
            Family::Adhesive => self.adhesive(r, at),
        }
    }

    fn orb(&mut self, orb: Orb, r: f32, at: Vec3) {
        let seed = self.dice.between(0.0, 13.0);
        let at = at + Vec3::Y * r * orb.up;
        self.shown(
            Shape::Ball,
            orb.paint,
            sized(at, 0.01),
            move |_, t, place| {
                let gone = t / orb.seconds;
                let [from, to] = orb.radius;
                place.scale = Vec3::splat((from + (to - from) * ease_out(gone, 2.5)) * r * 2.0);
                let there = (1.0 - gone).max(0.0).powf(1.4) * smooth(0.0, 0.06, gone + 0.03);
                (gone < 1.0).then(|| Values {
                    b: [seed, 0.0, 0.0, 0.0],
                    ..Values::new(
                        orb.color,
                        [orb.strength * there, orb.crackles, orb.bands, t],
                    )
                })
            },
        );
    }

    fn pulse(&mut self, pulse: Pulse, r: f32, at: Vec3) {
        let seed = self.dice.between(0.0, 17.0);
        let place = sized(at + Vec3::Y * 0.05, pulse.across * r);
        self.after(pulse.begins, move |scene| {
            scene.shown(Shape::Floor, Paint::Pulse, place, move |_, t, _| {
                let gone = t / pulse.seconds;
                (gone < 1.0).then(|| Values {
                    b: [pulse.crackles, seed, 0.0, 0.0],
                    ..Values::new(pulse.color, [gone, pulse.count, pulse.gap, pulse.width])
                })
            });
        });
    }

    fn plasma(&mut self, r: f32, at: Vec3) {
        let middle = at + Vec3::Y * r * 0.6;
        let orb = Orb {
            color: shown(0.55, 0.5, 1.0) * Vec3::new(1.0, 1.0, 1.5),
            radius: [0.3, 1.0],
            seconds: 0.7,
            strength: 1.2,
            crackles: 1.0,
            ..Orb::default()
        };
        self.orb(orb, r, at);
        let ring = Pulse {
            color: Vec3::new(0.5, 0.55, 1.6),
            begins: 0.02,
            crackles: 0.5,
            ..Pulse::default()
        };
        self.pulse(ring, r, at);
        let sparks = Thrown {
            count: 52,
            seconds: 0.9,
            speed: [r * 1.5, r * 9.0],
            spread: 110.0,
            gravity: -6.0,
            size: Vec2::new(0.07, 0.68),
            colors: ramp(&[
                (0.0, [4.0, 4.4, 6.0, 1.0]),
                (0.18, [1.2, 1.0, 4.0, 1.0]),
                (0.55, [0.5, 0.3, 2.2, 0.85]),
                (1.0, [0.15, 0.05, 0.6, 0.0]),
            ]),
            from: r * 0.12,
            ..Thrown::default()
        };
        self.fling(&sparks, middle);
        self.bolts(4, Vec3::new(0.55, 0.6, 1.6), 0.7, r * 1.5, middle);
        let smoke = Thrown {
            colors: ramp(&[
                (0.0, [0.12, 0.08, 0.25, 0.0]),
                (0.5, [0.16, 0.1, 0.32, 0.3]),
                (1.0, [0.08, 0.06, 0.16, 0.0]),
            ]),
            spread: 180.0,
            ..puffs(10, 1.6, r, [0.3, 1.0], [0.5, 0.9])
        };
        self.fling(&smoke, middle);
    }

    fn cryo(&mut self, r: f32, at: Vec3) {
        let middle = at + Vec3::Y * r * 0.6;
        let flash = Flash {
            color: shown(0.65, 0.88, 1.0),
            energy: 6.0,
            range: r * 5.0,
            decay: 9.0,
            tail: [0.5, 1.0],
            flicker: 0.0,
            strobes: false,
        };
        self.flash(flash, middle);
        self.glare(middle, r * 5.0, shown(0.8, 0.93, 1.0), [1.3, 24.0], false);
        let orb = Orb {
            color: Vec3::new(0.52, 0.83, 1.5),
            radius: [0.2, 0.95],
            strength: 1.1,
            ..Orb::default()
        };
        self.orb(orb, r, at);
        let shell = Orb {
            color: STASIS_ICE,
            radius: [0.22, 1.05],
            seconds: 0.7,
            paint: Paint::Ice,
            ..Orb::default()
        };
        self.orb(shell, r, at);
        let ring = Pulse {
            color: Vec3::new(0.7, 0.9, 1.4),
            across: 4.0,
            ..Pulse::default()
        };
        self.pulse(ring, r, at);
        let shards = Thrown {
            count: 34,
            seconds: 1.3,
            speed: [r * 1.25, r * 6.5],
            spread: 85.0,
            damping: [0.1, 1.2],
            size: Vec2::new(0.06, 0.2),
            sizes: [0.4, 3.0],
            scale: vec![(0.0, 1.0), (0.85, 1.0), (1.0, 0.0)],
            spin: 720.0,
            colors: ramp(&[
                (0.0, [1.3, 1.5, 1.7, 1.0]),
                (0.5, [0.7, 0.9, 1.2, 0.95]),
                (1.0, [0.5, 0.75, 1.0, 0.0]),
            ]),
            paint: Paint::Chip,
            from: r * 0.15,
            ..Thrown::default()
        };
        self.fling(&shards, middle);
        // Crystals that glint twice.
        let glints = Thrown {
            count: 24,
            seconds: 1.7,
            speed: [r * 0.2, r * 1.2],
            spread: 180.0,
            gravity: 0.0,
            damping: [0.8, 1.6],
            size: Vec2::splat(0.12),
            sizes: [0.6, 1.3],
            scale: vec![(0.0, 1.0), (1.0, 1.0)],
            colors: ramp(&[
                (0.0, [0.0, 0.0, 0.0, 0.0]),
                (0.2, [2.0, 2.6, 3.2, 1.0]),
                (0.35, [0.5, 0.8, 1.2, 0.3]),
                (0.55, [2.0, 2.6, 3.2, 1.0]),
                (0.75, [0.6, 0.85, 1.2, 0.3]),
                (1.0, [0.0, 0.0, 0.0, 0.0]),
            ]),
            paint: Paint::Mote,
            from: r * 0.9,
            explosiveness: 0.5,
            ..Thrown::default()
        };
        self.fling(&glints, middle);
        let mist = Mist {
            color: Vec3::new(0.55, 0.74, 0.92),
            radius: [0.3, 1.2],
            grows: 1.9,
            width: [0.3, 0.12],
            height: 0.3,
            comes: [0.05, 0.35],
            goes: [1.9, 3.2],
            most: 0.85,
            glow: 0.0,
        };
        self.mist(mist, r, at);
        let cold = Thrown {
            spread: 80.0,
            explosiveness: 0.6,
            colors: ramp(&[
                (0.0, [0.65, 0.82, 0.95, 0.0]),
                (0.5, [0.7, 0.86, 0.98, 0.28]),
                (1.0, [0.62, 0.8, 0.95, 0.0]),
            ]),
            ..puffs(12, 2.4, r, [0.2, 0.7], [0.5, 0.9])
        };
        self.fling(&cold, middle);
    }

    fn ion(&mut self, r: f32, at: Vec3) {
        let middle = at + Vec3::Y * r * 0.6;
        let color = shown(0.3, 0.95, 0.9);
        let flash = Flash {
            color,
            energy: 5.0,
            range: r * 5.0,
            decay: 6.0,
            tail: [0.6, 1.2],
            flicker: 0.2,
            strobes: false,
        };
        self.flash(flash, middle);
        self.glare(middle, r * 3.5, shown(0.6, 1.0, 0.97), [0.7, 18.0], false);
        for orb in [
            Orb {
                color,
                radius: [0.15, 1.15],
                seconds: 0.8,
                bands: 9.0,
                up: 0.0,
                ..Orb::default()
            },
            Orb {
                color: Vec3::new(0.8, 1.6, 1.5),
                radius: [0.1, 0.5],
                seconds: 0.22,
                strength: 1.1,
                up: 0.5,
                ..Orb::default()
            },
        ] {
            self.orb(orb, r, at);
        }
        let ring = Pulse {
            color: Vec3::new(0.3, 1.5, 1.4),
            seconds: 0.8,
            count: 2.0,
            gap: 0.22,
            width: 0.045,
            crackles: 0.2,
            ..Pulse::default()
        };
        self.pulse(ring, r, at);
        self.crawl(at, color, 22, r, 1.5);
        let sparks = Thrown {
            count: 30,
            seconds: 0.8,
            speed: [r * 0.75, r * 6.0],
            spread: 150.0,
            gravity: -6.0,
            size: Vec2::new(0.07, 0.43),
            colors: ramp(&[
                (0.0, [1.5, 5.0, 4.8, 1.0]),
                (0.18, [0.3, 1.8, 1.7, 1.0]),
                (0.55, [0.1, 0.7, 0.65, 0.7]),
                (1.0, [0.02, 0.2, 0.2, 0.0]),
            ]),
            from: r * 0.12,
            ..Thrown::default()
        };
        self.fling(&sparks, middle);
    }

    fn stun(&mut self, r: f32, at: Vec3) {
        let middle = at + Vec3::Y * r * 0.6;
        // The settings can keep lights from flashing. The picture as a whole goes by them, and so does this.
        let strobes = !self.is_calm();
        let flash = Flash {
            color: Vec3::ONE,
            energy: 14.0,
            range: r * 6.0,
            decay: 7.0,
            tail: [0.6, 0.9],
            flicker: 0.0,
            strobes,
        };
        self.flash(flash, middle);
        self.glare(middle, r * 7.0, Vec3::ONE, [2.4, 12.0], strobes);
        let orb = Orb {
            color: Vec3::new(1.6, 1.6, 1.7),
            seconds: 0.2,
            strength: 1.8,
            ..Orb::default()
        };
        self.orb(orb, r, at);
        for ring in [
            Pulse {
                color: Vec3::new(1.5, 1.55, 1.7),
                across: 5.4,
                seconds: 0.55,
                width: 0.07,
                ..Pulse::default()
            },
            Pulse {
                color: Vec3::new(1.0, 1.0, 1.1),
                across: 3.0,
                begins: 0.12,
                seconds: 0.5,
                width: 0.05,
                ..Pulse::default()
            },
        ] {
            self.pulse(ring, r, at);
        }
        let mist = Mist {
            color: Vec3::new(0.62, 0.58, 0.52),
            radius: [0.25, 1.25],
            grows: 0.9,
            width: [0.25, 0.15],
            height: 0.4,
            comes: [0.03, 0.2],
            goes: [0.9, 1.5],
            most: 0.8,
            glow: 0.0,
        };
        self.mist(mist, r, at);
        let smoke = Thrown {
            spread: 180.0,
            colors: ramp(&[
                (0.0, [0.7, 0.68, 0.64, 0.0]),
                (0.5, [0.66, 0.64, 0.6, 0.22]),
                (1.0, [0.55, 0.54, 0.5, 0.0]),
            ]),
            ..puffs(9, 1.4, r, [0.4, 1.3], [0.5, 0.9])
        };
        self.fling(&smoke, middle);
    }

    fn sonic(&mut self, r: f32, at: Vec3) {
        let middle = at + Vec3::Y * r * 0.6;
        let flash = Flash {
            color: SONIC,
            energy: 2.2,
            range: r * 4.0,
            decay: 4.0,
            tail: [0.5, 1.2],
            flicker: 0.5,
            strobes: false,
        };
        self.flash(flash, middle);
        let ring = Pulse {
            color: SONIC * 0.8,
            across: 6.0,
            seconds: 1.3,
            count: 4.0,
            gap: 0.13,
            width: 0.05,
            ..Pulse::default()
        };
        self.pulse(ring, r, at);
        // The air bends with it, once for all of its waves.
        self.bend(at + Vec3::Y * 0.06, [0.2, r * 2.9], 0.8, 0.02);
        let orb = Orb {
            color: SONIC * 0.75,
            radius: [0.3, 1.5],
            seconds: 0.9,
            strength: 0.55,
            bands: 14.0,
            ..Orb::default()
        };
        self.orb(orb, r, at);
        let mist = Mist {
            color: Vec3::new(0.55, 0.5, 0.44),
            radius: [0.35, 1.55],
            grows: 0.95,
            width: [0.22, 0.16],
            height: 0.4,
            comes: [0.03, 0.2],
            goes: [0.5, 1.8],
            most: 0.75,
            glow: 0.0,
        };
        self.mist(mist, r, at);
        let dust = Thrown {
            spread: 60.0,
            colors: ramp(&[
                (0.0, [0.55, 0.5, 0.44, 0.0]),
                (0.5, [0.58, 0.53, 0.47, 0.3]),
                (1.0, [0.5, 0.46, 0.4, 0.0]),
            ]),
            ..puffs(14, 1.5, r, [0.8, 2.2], [0.4, 0.8])
        };
        self.fling(&dust, middle);
    }

    fn gas(&mut self, r: f32, at: Vec3) {
        let middle = at + Vec3::Y * r * 0.5;
        let flash = Flash {
            color: shown(0.55, 0.75, 0.2),
            energy: 1.8,
            range: r * 3.5,
            decay: 8.0,
            tail: [0.25, 3.5],
            flicker: 0.0,
            strobes: false,
        };
        self.flash(flash, middle);
        self.glare(middle, r * 2.2, shown(0.6, 0.75, 0.3), [0.35, 22.0], false);
        let orb = Orb {
            color: shown(0.4, 0.55, 0.1),
            radius: [0.15, 0.6],
            strength: 0.5,
            ..Orb::default()
        };
        self.orb(orb, r, at);
        for (count, speed, sizes, colors) in [
            (
                18,
                [0.35, 1.1],
                [0.9, 1.5],
                [
                    (0.0, [0.34, 0.36, 0.06, 0.0]),
                    (0.33, [0.4, 0.42, 0.07, 0.34]),
                    (0.67, [0.34, 0.35, 0.06, 0.3]),
                    (1.0, [0.22, 0.24, 0.04, 0.0]),
                ],
            ),
            (
                14,
                [0.2, 0.8],
                [0.7, 1.2],
                [
                    (0.0, [0.05, 0.07, 0.01, 0.0]),
                    (0.33, [0.07, 0.09, 0.015, 0.5]),
                    (0.67, [0.05, 0.065, 0.01, 0.45]),
                    (1.0, [0.03, 0.04, 0.005, 0.0]),
                ],
            ),
        ] {
            let cloud = Thrown {
                spread: 120.0,
                gravity: 0.1,
                explosiveness: 0.3,
                colors: ramp(&colors),
                ..puffs(count, 5.2, r, speed, sizes)
            };
            self.fling(&cloud, middle);
        }
        let mist = Mist {
            color: Vec3::new(0.2, 0.23, 0.04),
            radius: [0.3, 1.1],
            grows: 2.5,
            width: [0.3, 0.12],
            height: 0.45,
            comes: [0.05, 0.5],
            goes: [4.2, 5.6],
            most: 0.65,
            glow: 0.0,
        };
        self.mist(mist, r, at);
    }

    fn adhesive(&mut self, r: f32, at: Vec3) {
        let middle = at + Vec3::Y * r * 0.6;
        let flash = Flash {
            color: shown(1.0, 0.7, 0.2),
            energy: 3.5,
            range: r * 4.0,
            decay: 8.0,
            tail: [0.4, 2.0],
            flicker: 0.0,
            strobes: false,
        };
        self.flash(flash, middle);
        self.glare(middle, r * 3.0, shown(1.0, 0.85, 0.5), [0.8, 22.0], false);
        let orb = Orb {
            color: Vec3::new(1.2, 0.45, 0.02),
            radius: [0.15, 0.55],
            seconds: 0.25,
            up: 0.5,
            ..Orb::default()
        };
        self.orb(orb, r, at);
        let blobs = Thrown {
            count: 30,
            seconds: 1.1,
            speed: [r, r * 5.5],
            spread: 85.0,
            gravity: -11.0,
            damping: [0.1, 1.2],
            size: Vec2::splat(0.16),
            sizes: [0.3, 3.0],
            scale: vec![(0.0, 1.0), (0.9, 1.0), (1.0, 0.0)],
            colors: ramp(&[
                (0.0, [1.1, 0.62, 0.1, 1.0]),
                (0.5, [0.85, 0.46, 0.06, 1.0]),
                (1.0, [0.6, 0.32, 0.04, 0.0]),
            ]),
            paint: Paint::Puff,
            from: r * 0.15,
            ..Thrown::default()
        };
        self.fling(&blobs, middle);
        let threads = Thrown {
            count: 22,
            seconds: 0.9,
            speed: [r, r * 5.0],
            spread: 80.0,
            gravity: -9.0,
            size: Vec2::new(0.04, 0.76),
            colors: ramp(&[
                (0.0, [1.4, 0.8, 0.15, 1.0]),
                (0.18, [1.0, 0.55, 0.08, 0.9]),
                (0.55, [0.7, 0.35, 0.04, 0.5]),
                (1.0, [0.4, 0.2, 0.02, 0.0]),
            ]),
            from: r * 0.12,
            ..Thrown::default()
        };
        self.fling(&threads, middle);
        let seed = self.dice.between(0.0, 20.0);
        let place = sized(at + Vec3::Y * 0.04, r * 2.6);
        let life = 3.6;
        self.shown(Shape::Floor, Paint::Puddle, place, move |_, t, _| {
            let spread = ((t - 0.12) / 0.7).clamp(0.0, 1.0);
            let left = 1.0 - smooth(life * 0.45, life * 0.95, t);
            let color = shown(0.85, 0.5, 0.06);
            (t < life).then(|| Values::new(color, [spread, left, seed, 0.0]))
        });
    }

    /// Lightning that jumps out of the middle all the time.
    fn bolts(&mut self, count: u32, color: Vec3, seconds: f32, reach: f32, at: Vec3) {
        for _ in 0..count {
            let turn = self.dice.between(0.0, TAU);
            let up = self.dice.between(-0.5, 1.0);
            let way = Vec3::new(turn.cos(), up, turn.sin()).normalize_or(Vec3::Y);
            let to = at + way * reach * self.dice.between(0.7, 1.1);
            self.arc(Strand::lightning(color, 0.1), at, to, seconds);
        }
    }
}
