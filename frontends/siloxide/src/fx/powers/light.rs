// SPDX-License-Identifier: GPL-3.0-or-later
//! What heals someone, and what strips the powers off someone.

use std::f32::consts::TAU;

use siloxide::asset::EmitterShape;
use siloxide::prelude::*;

use super::Power;
use super::designs::Look;
use super::parts::{Spot, dust, ink, round, specks};
use crate::fx::bursts::Spray;
use crate::fx::kit::Paint;
use crate::fx::palette::{FORCE_CORE, FORCE_RIM, LIGHT_HEART, LIGHT_WHITE};
use crate::fx::scene::Scene;
use crate::fx::skins::{Motif, Skin};
use crate::fx::strands::{Flight, Strand};

pub fn release(scene: &mut Scene<'_>, power: &Power) {
    let radius = power.radius();
    if radius > 0.0 && !power.is_alone {
        let at = power.middle(scene, true);
        scene.ground(power, at, radius);
    }
}

/// A golden shower over someone, who glows for a moment.
pub fn bless(scene: &mut Scene<'_>, power: &Power, index: usize) {
    let cures = power.look == Look::Cure;
    let share = if cures { 0.55 } else { 1.0 };
    let [gold, white, low, high] = if power.is_light() {
        [LIGHT_HEART, LIGHT_WHITE, LIGHT_HEART, LIGHT_WHITE]
    } else {
        [
            FORCE_RIM,
            FORCE_RIM.lerp(Vec3::ONE, 0.4),
            FORCE_CORE,
            FORCE_RIM,
        ]
    };
    let height = scene.height(index);
    let s = height / 1.8;
    let skin = Skin {
        tint: low,
        high,
        edge: white.extend(0.8),
        accent: gold.extend(0.8),
        level: if cures { 0.75 } else { 0.95 },
        fill: 0.16,
        sharp: 1.7,
        torn: 0.3,
        flow: 0.35,
        stands_off: 0.02,
        ..Skin::default()
    };
    scene.wear(index, skin, [0.55, 1.0], Some(0.6));
    let radius = if cures { 0.3 } else { 0.42 } * s;
    let top = height + 0.45 * s;
    let shares = if cures {
        [(2, gold), (1, white), (1, FORCE_RIM)]
    } else {
        [(4, gold), (2, white), (1, FORCE_RIM)]
    };
    let ends = super::Ends::default();
    let over = ends.clone();
    scene.after(0.9, move |_| over.end());
    scene.trickle(index, Spot::Feet, 0.18, &[&ends], move |scene, at| {
        for (count, color) in shares {
            let falling = Spray {
                way: Vec3::NEG_Y,
                spread: 10.0,
                speed: [0.4, 0.8],
                lift: -0.5,
                seconds: 1.8,
                size: [0.022, 0.055],
                shape: EmitterShape::Sphere { radius },
                ..specks(count, color)
            };
            scene.throw(&falling, at + Vec3::Y * top);
        }
    });
    let chest = scene.chest(index);
    scene.star(chest, 0.95 * share * s, white, 0.7, 0.55);
    scene.flash_light(chest, gold, 0.9 * share, 3.5, 1.6);
    let sparkles = Spray {
        speed: [0.35, 0.8],
        lift: 0.2,
        seconds: 1.3,
        streams: 0.8,
        shape: EmitterShape::Sphere { radius: 0.24 * s },
        ..specks(if cures { 4 } else { 8 }, white)
    };
    scene.throw(&sparkles, chest);
    if cures {
        // What made them ill leaves them.
        let wisps = Spray {
            spread: 35.0,
            speed: [0.15, 0.4],
            lift: 0.12,
            seconds: 1.2,
            alpha: 0.55,
            streams: 0.5,
            ..ink(5)
        };
        scene.throw(&wisps, chest);
    }
}

/// Fingers close round someone and pull what protects them off, from the head down.
pub fn strip(scene: &mut Scene<'_>, power: &Power) {
    let Some(index) = power.target else { return };
    let breaks = power.look == Look::Breach;
    let (wait, takes) = if breaks { (0.72, 0.28) } else { (0.32, 0.7) };
    let height = scene.height(index);
    let s = height / 1.8;
    let chest = scene.chest(index);
    scene.flash_light(chest, FORCE_RIM, 1.2, 3.5, 0.4);
    if let Some(caster) = power.caster.filter(|_| !power.is_alone) {
        let tether = Strand {
            alpha: 0.6,
            white: [0.4, 0.3, 0.1, 0.0],
            jagged: Some([0.03, 6.0]),
            ..Strand::lightning(FORCE_RIM, 0.05)
        };
        scene.thread(tether, [0.05, power.arm], &power.over, move |scene| {
            let is_here = scene.is_here(caster) && scene.is_here(index);
            is_here.then(|| [scene.spot(caster, Spot::Left), scene.chest(index)])
        });
    }
    let fingers = if breaks { 5 } else { 4 };
    for n in 0..fingers {
        let turn = n as f32 * TAU / fingers as f32 + 0.3;
        let way = Vec3::new(turn.cos(), 0.0, turn.sin());
        let feet = scene.feet(index);
        let from = feet + way * 0.95 * s + Vec3::Y * (height + 0.9 * s);
        let finger = Flight {
            color: FORCE_RIM,
            alpha: if breaks { 0.8 } else { 0.65 },
            width: if breaks { 0.12 } else { 0.09 },
            seconds: 0.28,
            tail: wait + takes * 0.5,
            bow: 0.15,
            sway: 0.0,
            is_dark: false,
        };
        scene.fly(finger, from, move |scene| {
            let own = scene.is_here(index).then(|| scene.feet(index))?;
            Some(own + way * 0.32 * s + Vec3::Y * height * 0.38)
        });
    }
    // The shell that is pulled off.
    let shell = Skin {
        tint: FORCE_CORE,
        high: FORCE_RIM,
        level: if breaks { 1.15 } else { 0.9 },
        motif: if breaks { Motif::Facets } else { Motif::None },
        strength: 0.8,
        fill: 0.2,
        torn: 0.2,
        stands_off: 0.035,
        rises: false,
        ..Skin::of(power.side)
    };
    let over = power.over.clone();
    scene.wear(index, shell, [0.12, takes], Some(wait));
    scene.after(wait, move |scene| {
        if over.is_over() || !scene.is_here(index) {
            return;
        }
        let steps = 4_u8;
        for step in 0..steps {
            let share = f32::from(step) / f32::from(steps);
            let shards = Spray {
                way: Vec3::NEG_Y,
                spread: 90.0,
                speed: [0.3, 1.0],
                lift: -6.0,
                seconds: 0.75,
                size: if breaks { [0.06, 0.1] } else { [0.04, 0.08] },
                paint: Paint::Chip,
                shape: round(0.28 * s),
                ..specks(if breaks { 9 } else { 6 }, FORCE_RIM.lerp(Vec3::ONE, 0.25))
            };
            scene.after(takes * share, move |scene| {
                if scene.is_here(index) {
                    let at = scene.feet(index) + Vec3::Y * height * (1.0 - share);
                    scene.throw(&shards, at);
                }
            });
        }
        if breaks {
            let feet = scene.feet(index);
            scene.throw(
                &Spray {
                    shape: round(0.35),
                    ..dust(10)
                },
                feet,
            );
            let at = scene.chest(index);
            scene.flash_light(at, Vec3::ONE.lerp(FORCE_RIM, 0.5), 1.4, 3.5, 0.35);
        }
    });
}
