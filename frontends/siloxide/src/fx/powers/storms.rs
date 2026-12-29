// SPDX-License-Identifier: GPL-3.0-or-later
//! Lightning out of the hands: one bolt, a storm of them on one, or on all around.

use siloxide::prelude::*;

use super::Power;
use super::designs::Look;
use super::parts::{Spot, ink, specks};
use crate::fx::beams::{Style, Way};
use crate::fx::bursts::{Ring, Spray};
use crate::fx::kit::Paint;
use crate::fx::palette::{FORCE_RIM, SITH_BLOOM};
use crate::fx::scene::{Ends, Scene};
use crate::fx::strands::Strand;
use crate::fx::visuals::Life;

fn hands(look: Look) -> &'static [Spot] {
    if look == Look::Shock {
        &[Spot::Left]
    } else {
        &[Spot::Right, Spot::Left]
    }
}

/// Sparks play round the hands before it breaks out.
pub fn prepare(scene: &mut Scene<'_>, power: &Power) {
    let Some(caster) = power.caster else { return };
    for spot in hands(power.look) {
        let ends = [&power.released, &power.over];
        let is_dark = power.is_dark();
        scene.trickle(caster, *spot, 0.09, &ends, move |scene, at| {
            scene.arcs(at, SITH_BLOOM, 2, 0.09, [0.08, 0.22]);
            scene.star(at, 0.22, SITH_BLOOM, 0.9, 0.12);
            if is_dark {
                let smoke = Spray {
                    size: [0.05, 0.11],
                    seconds: 0.6,
                    ..ink(1)
                };
                scene.throw(&smoke, at);
            }
        });
    }
}

pub fn release(scene: &mut Scene<'_>, power: &Power) {
    if power.look == Look::Storm && !power.is_beam() && !power.is_alone {
        let at = power.middle(scene, true);
        let radius = power.radius();
        scene.ground(power, at, radius);
        let ring = Ring {
            color: SITH_BLOOM * 1.4,
            alpha: 0.8,
            radius: [0.3, radius],
            width: 0.14 + 0.01 * radius,
            grows: 0.3,
            seconds: 0.7,
            fades: 0.18,
            paint: Paint::LaidRing,
            ..Ring::default()
        };
        scene.ring(ring, at);
    }
}

/// Someone is hit for as long as the arms are out.
pub fn strike(
    scene: &mut Scene<'_>,
    power: &Power,
    index: usize,
    (weaker, is_first): (bool, bool),
) {
    let chest = scene.chest(index);
    scene.embers(power, chest, if weaker { 5 } else { 10 });
    if power.is_alone {
        let ends = Ends::default();
        let over = ends.clone();
        scene.after(1.5_f32.min(power.arm.max(0.5)), move |_| over.end());
        cling(scene, index, &ends);
        scene.flash_light(chest, SITH_BLOOM, 2.0, 5.0, 0.4);
        return;
    }
    let Some(caster) = power.caster.filter(|caster| *caster != index) else {
        return;
    };
    let ends = power.over.clone();
    for (n, spot) in hands(power.look).iter().enumerate() {
        let spot = *spot;
        // Those further back in a storm get one bolt each.
        if n > 0 && (weaker || !is_first && power.look == Look::Storm) {
            continue;
        }
        let way: Way = Box::new(move |scene| {
            let is_here = scene.is_here(caster) && scene.is_here(index);
            is_here.then(|| [scene.spot(caster, spot), scene.chest(index)])
        });
        let life = Life {
            seconds: Some(power.arm),
            ends: Some(ends.clone()),
        };
        scene.beam(Style::Lightning, way, life);
    }
    if !weaker {
        // Bolts splay out of the hands and miss.
        let mut next = 0.0;
        let arm = power.arm;
        scene.drive(None, move |scene, age| {
            if !scene.is_here(caster) || !scene.is_here(index) || ends.is_over() {
                return false;
            }
            if scene.seconds > 0.0 && age >= next {
                next = age + 0.1;
                let from = scene.spot(caster, Spot::Right);
                let to = scene.chest(index);
                let aside = super::super::bursts::any_way(scene, [-0.6, 0.6]);
                let far = from.distance(to);
                let end = from.lerp(to, scene.dice.between(0.4, 0.9)) + aside * far * 0.22;
                scene.arc(Strand::lightning(SITH_BLOOM, 0.07), from, end, 0.1);
                scene.arcs(to, SITH_BLOOM, 2, 0.1, [0.2, 0.55]);
            }
            age < arm
        });
    }
    if power.look == Look::Storm {
        let drawn = Spray {
            speed: [0.8, 1.6],
            lift: 0.0,
            seconds: 0.5,
            spread: 180.0,
            ..specks(8, FORCE_RIM)
        };
        scene.throw(&drawn, chest);
    }
}

/// Small bolts that crawl over someone.
pub fn cling(scene: &mut Scene<'_>, index: usize, ends: &Ends) {
    scene.trickle(index, Spot::Chest, 0.1, &[ends], move |scene, at| {
        let up = scene.dice.between(-0.6, 0.6);
        scene.arcs(at + Vec3::Y * up, SITH_BLOOM, 3, 0.11, [0.2, 0.5]);
    });
}
