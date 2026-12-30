// SPDX-License-Identifier: GPL-3.0-or-later
//! What the looks of the powers are made of.

use std::f32::consts::TAU;

use siloxide::asset::{EmitterShape, Transform};
use siloxide::prelude::*;
use siloxide::world::Trail3d;

use super::Power;
use super::designs::Hands;
use crate::fx::bursts::{Ring, Spray};
use crate::fx::kit::{Paint, Shape, Values, line_values, sized};
use crate::fx::palette::{
    DARK_CRIMSON, DARK_INK, DUST, FORCE_CORE, FORCE_RIM, LIGHT_HEART, LIGHT_WHITE, Side, shown,
};
use crate::fx::scene::{Ends, Scene, ease_out, put, smooth};
use crate::fx::skins::{Skin, Zone};
use crate::fx::strands::{Flight, Strand};

/// A place on someone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spot {
    Left,
    Right,
    Chest,
    Head,
    Throat,
    Hips,
    Feet,
}

/// Specks of light.
#[must_use]
pub fn specks(count: u32, color: Vec3) -> Spray {
    Spray {
        count,
        spread: 40.0,
        speed: [0.3, 0.8],
        lift: 0.1,
        seconds: 0.9,
        size: [0.015, 0.035],
        color: color * 1.8,
        paint: Paint::Mote,
        shape: EmitterShape::Sphere { radius: 0.3 },
        ..Spray::default()
    }
}

/// Dust that is thrown up.
#[must_use]
pub fn dust(count: u32) -> Spray {
    Spray {
        count,
        spread: 60.0,
        speed: [1.0, 2.5],
        lift: -4.0,
        seconds: 0.7,
        size: [0.06, 0.14],
        grows: 1.6,
        color: DUST,
        alpha: 0.6,
        ..Spray::default()
    }
}

/// Black smoke.
#[must_use]
pub fn ink(count: u32) -> Spray {
    Spray {
        count,
        spread: 70.0,
        speed: [0.1, 0.4],
        lift: -0.2,
        seconds: 0.9,
        size: [0.08, 0.17],
        grows: 1.6,
        color: DARK_INK,
        alpha: 0.75,
        damping: 0.5,
        shape: EmitterShape::Sphere { radius: 0.15 },
        ..Spray::default()
    }
}

/// Dark splinters of the floor that are flung up and fall again.
#[must_use]
pub fn flakes(count: u32) -> Spray {
    Spray {
        count,
        spread: 120.0,
        speed: [2.0, 4.0],
        lift: -9.8,
        seconds: 1.0,
        size: [0.03, 0.06],
        color: shown(0.12, 0.11, 0.1),
        paint: Paint::Chip,
        ..Spray::default()
    }
}

/// A flat ring as the place where something begins.
#[must_use]
pub fn round(radius: f32) -> EmitterShape {
    EmitterShape::Ring {
        axis: Vec3::Y,
        height: 0.05,
        radius,
        inner_radius: radius * 0.85,
    }
}

impl Scene<'_> {
    pub fn spot(&mut self, index: usize, spot: Spot) -> Vec3 {
        match spot {
            Spot::Left => self.hand(index, &["lhand"]),
            Spot::Right => self.hand(index, &["rhand"]),
            Spot::Chest => self.chest(index),
            Spot::Head => self.part(index, 2),
            Spot::Throat => {
                let neck = self.hook(index, &["neck_g", "necklwr_g"]);
                neck.unwrap_or_else(|| self.part(index, 2) + Vec3::Y * 0.04)
            }
            Spot::Hips => self.feet(index) + Vec3::Y * 0.95,
            Spot::Feet => self.feet(index),
        }
    }

    /// Air that bends round the hands, and specks that are drawn into it, until the power is let go.
    pub fn gather(&mut self, power: &Power) {
        let (Some(caster), (hands, size, count)) = (power.caster, power.look.gathers()) else {
            return;
        };
        let spots: &[Spot] = match hands {
            Hands::Left => &[Spot::Left],
            Hands::Both => &[Spot::Left, Spot::Right],
            Hands::Chest => &[Spot::Chest],
            Hands::None => &[],
        };
        let mote = match power.side {
            Side::Light => LIGHT_HEART,
            Side::Dark => DARK_CRIMSON,
            Side::Universal => FORCE_RIM,
        };
        let glint = match power.side {
            Side::Light => LIGHT_WHITE,
            Side::Dark => DARK_CRIMSON,
            Side::Universal => FORCE_RIM,
        };
        for spot in spots {
            let spot = *spot;
            let (seconds, over) = (power.gather, power.released.clone());
            let gone = power.over.clone();
            self.shown(
                Shape::Ball,
                Paint::Bend,
                Transform::IDENTITY,
                move |scene, age, own| {
                    let at = scene.spot(caster, spot);
                    let t = (age / seconds).min(1.0);
                    if over.is_over() || gone.is_over() || !scene.is_here(caster) {
                        return None;
                    }
                    *own = sized(at, size * (0.6 + 0.4 * t) * 2.0);
                    let strength = 0.03 * smooth(0.0, 0.2, t);
                    Some(Values::new(FORCE_CORE, [strength, 0.4, 0.0, 0.0]))
                },
            );
            let count = if spots.len() > 1 { 6 } else { count };
            let ends = power.released.clone();
            let is_dark = power.side == Side::Dark;
            let seconds = power.gather.max(0.15);
            let times = (seconds / 0.15).ceil().max(1.0);
            let each = (count as f32 / times).ceil() as u32;
            self.trickle(
                caster,
                spot,
                0.15,
                &[&ends, &power.over],
                move |scene, at| {
                    for n in 0..each {
                        let from = at + super::super::bursts::any_way(scene, [-0.7, 1.0]) * 0.55;
                        let flight = Flight {
                            color: mote * 1.6,
                            is_dark: is_dark && n % 2 == 1,
                            width: 0.03,
                            seconds: 0.3,
                            tail: 0.12,
                            bow: 0.4,
                            sway: 0.0,
                            ..Flight::default()
                        };
                        scene.fly(flight, from, move |scene| Some(scene.spot(caster, spot)));
                    }
                },
            );
            let gone = power.over.clone();
            self.after((seconds - 0.1).max(0.0), move |scene| {
                if !gone.is_over() && scene.is_here(caster) {
                    let at = scene.spot(caster, spot);
                    scene.star(at, 0.35, glint, 1.4, 0.2);
                }
            });
        }
    }

    /// Do something at a place on someone again and again, until one of `ends` is over.
    pub fn trickle(
        &mut self,
        index: usize,
        spot: Spot,
        every: f32,
        ends: &[&Ends],
        mut act: impl FnMut(&mut Scene<'_>, Vec3) + 'static,
    ) {
        let ends: Vec<Ends> = ends.iter().map(|ends| (*ends).clone()).collect();
        let mut next = 0.0;
        self.drive(None, move |scene, age| {
            if ends.iter().any(Ends::is_over) || !scene.is_here(index) {
                return false;
            }
            if scene.seconds > 0.0 && age >= next {
                next = age + every;
                let at = scene.spot(index, spot);
                act(scene, at);
            }
            true
        });
    }

    /// A thread between two places that shoots out, stays for a while and fades.
    pub fn thread(
        &mut self,
        strand: Strand,
        [travels, stays]: [f32; 2],
        over: &Ends,
        mut way: impl FnMut(&mut Scene<'_>) -> Option<[Vec3; 2]> + 'static,
    ) {
        let Some([from, to]) = way(self) else { return };
        let Some(node) = self.strand(strand, from, from.lerp(to, 0.02)) else {
            return;
        };
        let over = over.clone();
        self.drive(node, move |scene, age| {
            let left = 1.0 - (age - travels - stays) / 0.15;
            let Some([from, to]) = way(scene) else {
                return false;
            };
            let tip = from.lerp(to, (age / travels.max(1e-3)).clamp(0.02, 1.0));
            scene.stretch(node, from, tip, strand.width * left.clamp(0.0, 1.0));
            left > 0.0 && !over.is_over()
        });
    }

    /// The floor that a power reaches, shown while the arm is out.
    pub fn ground(&mut self, power: &Power, at: Vec3, radius: f32) {
        let color = match power.side {
            Side::Light => FORCE_CORE.lerp(LIGHT_HEART, 0.5),
            Side::Dark => FORCE_CORE.lerp(DARK_CRIMSON, 0.7),
            Side::Universal => FORCE_CORE,
        };
        let stays = power.arm + 0.63;
        let disc = Ring {
            color: color * 1.2,
            alpha: 0.35,
            radius: [radius * 0.85, radius * 0.92],
            width: 0.1,
            grows: 0.18,
            seconds: stays,
            fades: (stays - 0.4).max(0.3),
            fill: 0.35,
            broken: 0.35,
            paint: Paint::LaidRing,
        };
        self.ring(disc, at);
        let rim = Ring {
            color: FORCE_RIM * 1.4,
            alpha: 0.8,
            radius: [0.2, radius],
            width: 0.1,
            grows: 0.45,
            seconds: 0.7,
            fades: 0.12,
            paint: Paint::LaidRing,
            ..Ring::default()
        };
        self.ring(rim, at);
        if power.side == Side::Dark {
            let black = Ring {
                color: DARK_INK,
                alpha: 0.5,
                fill: 0.8,
                broken: 0.8,
                paint: Paint::LaidDustRing,
                ..disc
            };
            self.ring(black, at);
        }
    }

    /// Rings that snap shut round someone.
    pub fn clamp(
        &mut self,
        index: usize,
        heights: &[f32],
        [from, to]: [f32; 2],
        alpha: f32,
        seconds: f32,
    ) {
        for height in heights {
            let height = *height;
            let ring = Ring {
                color: FORCE_CORE * 1.4,
                alpha,
                radius: [from, to],
                width: 0.05,
                grows: 0.12,
                seconds,
                fades: 0.2,
                ..Ring::default()
            };
            self.ring_with(ring, move |scene| {
                let own = scene.is_here(index).then(|| scene.feet(index))?;
                Some(own + Vec3::Y * height)
            });
        }
    }

    /// Lay the hold of the Force over someone who is thrown, until they lie still.
    pub fn throw_skin(&mut self, power: &Power, index: usize) {
        let skin = Skin {
            level: 0.9,
            flow: 0.35,
            ..Skin::of(power.side)
        };
        let Some(id) = self.wear(index, skin, [0.06, 0.35], None) else {
            return;
        };
        let mut last = self.feet(index);
        let (mut moved, mut still) = (0.0, 0.0);
        self.drive(None, move |scene, age| {
            let at = scene.feet(index);
            let step = at.distance(last);
            last = at;
            moved += step;
            let is_slow = scene.seconds > 0.0 && step / scene.seconds < 0.3;
            still = if is_slow { still + scene.seconds } else { 0.0 };
            let lies = age > 0.25 && moved > 0.2 && still > 0.12;
            let is_over = lies || (moved < 0.2 && age > 0.6) || age > 1.6;
            if is_over {
                scene.take_off(id, 0.35);
            }
            !is_over
        });
    }

    /// The hold of the Force for a moment.
    pub fn touch(&mut self, power: &Power, index: usize, zone: Zone, level: f32, seconds: f32) {
        let skin = Skin {
            zone,
            level,
            ..Skin::of(power.side)
        };
        self.wear(index, skin, [0.08, 0.3], Some(seconds));
    }

    /// Embers of the dark side.
    pub fn embers(&mut self, power: &Power, at: Vec3, count: u32) {
        if power.side == Side::Dark {
            let embers = Spray {
                shape: EmitterShape::Sphere { radius: 0.25 },
                lift: 0.5,
                ..specks(count, DARK_CRIMSON)
            };
            self.throw(&embers, at);
        }
    }

    /// Black smoke, if the power is of the dark side.
    pub fn smoke(&mut self, power: &Power, spray: Spray, at: Vec3) {
        if power.side == Side::Dark {
            self.throw(&spray, at);
        }
    }

    /// Streaks that circle round a place. `at` gives the place, how wide it is and how much is there.
    pub fn whirl(
        &mut self,
        (count, color, width): (usize, Vec3, f32),
        (turns, climb): (f32, f32),
        height: f32,
        mut at: impl FnMut(&mut Scene<'_>, f32) -> Option<(Vec3, [f32; 2])> + Clone + 'static,
    ) {
        for n in 0..count {
            let white = glam::Vec4::new(0.25, 0.2, 0.2, 0.0);
            let material = self.kit.line(self.tree, Paint::Arc);
            let (Some(material), Some((first, _))) = (material, at(self, 0.0)) else {
                return;
            };
            let node = self.tree.spawn_3d(self.root, "whirl", Transform::at(first));
            let edge = [Vec3::Y * width * 0.5, Vec3::NEG_Y * width * 0.5];
            let mut trail = Trail3d::new(material, edge, 0.3);
            trail.values = line_values(color.extend(0.7), white);
            self.tree.insert(node, trail);
            let share = n as f32 / count as f32;
            let mut at = at.clone();
            let mut going = None;
            self.drive(node, move |scene, age| {
                let Some((middle, [low, high])) = at(scene, age) else {
                    // What it has drawn already still goes out.
                    let since = *going.get_or_insert(age);
                    if let Some(trail) = scene.tree.get_mut::<Trail3d>(node) {
                        trail.emitting = false;
                    }
                    return age - since < 0.3;
                };
                let up = (age * climb + share * 1.7).fract();
                let turn = (age * turns + share) * TAU;
                let radius = low + (high - low) * up;
                let out = Vec3::new(turn.cos(), 0.0, turn.sin()) * radius;
                let place = Transform::at(middle + out + Vec3::Y * (0.05 + up * height));
                put(scene.tree, node, place);
                if let Some(trail) = scene.tree.get_mut::<Trail3d>(node) {
                    trail.emitting = up < 0.95;
                }
                true
            });
        }
    }

    /// A wall of driven air that runs over the floor.
    pub fn wall(&mut self, at: Vec3, radius: f32, seconds: f32, height: f32) {
        let own = self.dice.between(0.0, 50.0);
        let place = Transform::IDENTITY;
        self.shown(Shape::Tube, Paint::Wall, place, move |_, age, place| {
            let t = age / seconds;
            let left = 1.0 - (age - seconds) / 0.15;
            if left <= 0.0 {
                return None;
            }
            let r = (radius * t.min(1.0)).max(0.2);
            *place = Transform {
                scale: Vec3::new(r, height, r),
                ..Transform::at(at + Vec3::Y * height * 0.5)
            };
            let there = (1.0 - 0.4 * smooth(0.7, 1.0, t)) * left.min(1.0) * smooth(0.0, 0.05, age);
            Some(Values {
                color: FORCE_CORE.extend(there),
                ..Values::new(FORCE_CORE, [age, own, 1.0, 0.0])
            })
        });
    }

    /// A trail that a place on someone draws while they move.
    pub fn after_image(
        &mut self,
        (index, spot): (usize, Spot),
        (color, width, seconds): (Vec3, f32, f32),
        ends: &Ends,
    ) {
        let white = glam::Vec4::new(0.1, 0.1, 0.2, 0.0);
        let color = color.extend(0.28);
        let Some(material) = self.kit.line(self.tree, Paint::Arc) else {
            return;
        };
        let at = self.spot(index, spot);
        let node = self
            .tree
            .spawn_3d(self.root, "after image", Transform::at(at));
        let edge = [Vec3::Y * width, Vec3::NEG_Y * width];
        let mut trail = Trail3d::new(material, edge, seconds);
        trail.values = line_values(color, white);
        self.tree.insert(node, trail);
        let ends = ends.clone();
        let mut last = self.feet(index);
        let mut speed = 0.0;
        let mut going = None;
        self.drive(node, move |scene, age| {
            let is_over = ends.is_over() || !scene.is_here(index);
            if is_over {
                going.get_or_insert(age);
            } else {
                let at = scene.spot(index, spot);
                put(scene.tree, node, Transform::at(at));
            }
            let feet = scene.feet(index);
            if scene.seconds > 0.0 {
                let now = feet.distance(last) / scene.seconds;
                speed += (now - speed) * (1.0 - (-scene.seconds / 0.1).exp());
            }
            last = feet;
            if let Some(trail) = scene.tree.get_mut::<Trail3d>(node) {
                trail.emitting = !is_over && speed > 1.0;
            }
            going.is_none_or(|since| age - since < seconds)
        });
    }

    /// Bent air that flies to a place and grows.
    pub fn front(
        &mut self,
        [from, to]: [f32; 2],
        seconds: f32,
        mut way: impl FnMut(&mut Scene<'_>) -> [Vec3; 2] + 'static,
    ) {
        self.shown(
            Shape::Ball,
            Paint::Bend,
            Transform::IDENTITY,
            move |scene, age, place| {
                let t = age / seconds;
                let [a, b] = way(scene);
                *place = sized(a.lerp(b, t), (from + (to - from) * ease_out(t, 1.0)) * 2.0);
                (t < 1.0).then(|| Values::new(FORCE_CORE, [0.05, 0.5, 0.0, 0.0]))
            },
        );
    }
}
