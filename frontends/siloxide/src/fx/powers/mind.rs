// SPDX-License-Identifier: GPL-3.0-or-later
//! What reaches into someone's head: fear in its three degrees, and the bending of a will.

use siloxide::asset::EmitterShape;
use siloxide::prelude::*;

use super::Power;
use super::designs::Look;
use super::parts::{Spot, ink, round, specks};
use crate::fx::bursts::{Ring, Spray, any_way};
use crate::fx::kit::Paint;
use crate::fx::palette::{DARK_CRIMSON, DARK_INK, FORCE_CORE, LIGHT_HEART, MIND_LIGHT, shown};
use crate::fx::scene::Scene;
use crate::fx::skins::Zone;
use crate::fx::strands::{Flight, Strand};

/// How long the thread needs, dark and light.
const LEAPS: f32 = 0.18;
const REACHES: f32 = 0.15;
/// How fast the fog of horror spreads, in metres a second.
const FOG: f32 = 6.0;

fn bends_wills(look: Look) -> bool {
    matches!(look, Look::AffectMind | Look::Dominate)
}

fn is_wide(power: &Power) -> bool {
    matches!(power.look, Look::Horror | Look::Insanity) && !power.is_alone
}

pub fn prepare(scene: &mut Scene<'_>, power: &Power) {
    let Some(caster) = power.caster.filter(|_| !is_wide(power)) else {
        return;
    };
    let light = bends_wills(power.look);
    let flies = if light { REACHES } else { LEAPS };
    let own = power.clone();
    scene.after((power.gather - flies).max(0.0), move |scene| {
        if own.over.is_over() || !scene.is_here(caster) {
            return;
        }
        leap(scene, &own, own.target, flies);
        if own.look == Look::Dominate {
            leap(scene, &own, own.target, flies * 1.3);
        }
    });
}

/// A thread from the caster to a head.
fn leap(scene: &mut Scene<'_>, power: &Power, target: Option<usize>, flies: f32) {
    let Some(caster) = power.caster else { return };
    let light = bends_wills(power.look);
    let from = if light { Spot::Head } else { Spot::Left };
    let color = if light { MIND_LIGHT } else { FORCE_CORE };
    let strand = Strand {
        alpha: 0.9,
        white: [if light { 0.6 } else { 0.2 }, 0.3, 0.1, 0.0],
        jagged: Some([if light { 0.015 } else { 0.05 }, 7.0]),
        ..Strand::lightning(color, if light { 0.03 } else { 0.07 })
    };
    let stays = if light { 0.1 } else { power.arm };
    let own = power.clone();
    scene.thread(strand, [flies, stays], &power.over, move |scene| {
        let to = match target {
            Some(target) => scene.spot(target, Spot::Head),
            None => own.goal(scene) + Vec3::Y * 0.6,
        };
        let is_here = scene.is_here(caster) && target.is_none_or(|own| scene.is_here(own));
        is_here.then(|| [scene.spot(caster, from), to])
    });
    if power.is_dark()
        && let Some(target) = target
    {
        for _ in 0..4 {
            let flight = Flight {
                color: DARK_INK,
                is_dark: true,
                width: 0.1,
                seconds: scene.dice.between(0.25, 0.5),
                ..Flight::default()
            };
            let hand = scene.spot(caster, from);
            scene.fly(flight, hand, move |scene| {
                Some(scene.spot(target, Spot::Head))
            });
        }
    }
}

pub fn release(scene: &mut Scene<'_>, power: &Power) {
    if !is_wide(power) {
        return;
    }
    let at = power.middle(scene, true);
    let radius = power.radius();
    let seconds = radius / FOG;
    scene.ground(power, at, radius);
    let ring = Ring {
        color: FORCE_CORE * 1.2,
        alpha: 0.55,
        radius: [0.5, radius],
        width: 0.35,
        grows: seconds,
        seconds: seconds + 0.4,
        fades: 0.25,
        paint: Paint::LaidRing,
        ..Ring::default()
    };
    scene.ring(ring, at);
    if !power.is_dark() {
        return;
    }
    let fog = Ring {
        color: DARK_INK,
        alpha: 0.5,
        width: 1.6,
        seconds: seconds + 1.2,
        fades: 0.4,
        paint: Paint::LaidDustRing,
        fill: 0.45,
        broken: 0.7,
        ..ring
    };
    scene.ring(fog, at);
    for n in 1_u8..=6 {
        let share = f32::from(n) / 6.0;
        // The ring slows down towards its edge.
        let when = seconds * (1.0 - (1.0 - share).cbrt());
        let puffs = Spray {
            spread: 40.0,
            seconds: 1.2,
            size: [0.35, 0.7],
            alpha: 0.6,
            shape: round(radius * share),
            ..ink(4 + u32::from(n) * 2)
        };
        scene.after(when, move |scene| {
            scene.throw(&puffs, at + Vec3::Y * 0.15);
        });
    }
}

pub fn reach(scene: &mut Scene<'_>, power: &Power, index: usize, weaker: bool) {
    if power.caster == Some(index) && !power.is_alone {
        return;
    }
    let mut wait = 0.0;
    if power.target != Some(index) && !is_wide(power) && !power.is_alone {
        leap(scene, power, Some(index), LEAPS);
        wait = LEAPS;
    } else if is_wide(power) {
        wait = scene.dice.between(0.0, 0.25);
    }
    let own = power.clone();
    scene.after(wait, move |scene| {
        if !scene.is_here(index) {
            return;
        }
        if bends_wills(own.look) {
            bend(scene, &own, index);
        } else {
            crown(scene, &own, index, weaker);
        }
    });
}

/// Wisps from all around that go into someone's head.
fn into_head(
    scene: &mut Scene<'_>,
    index: usize,
    (count, seconds): (u32, f32),
    colors: [Vec3; 2],
    is_dark: bool,
) {
    for n in 0..count {
        let share = n as f32 / count as f32;
        let from = any_way(scene, [-0.4, 0.8]) * scene.dice.between(0.5, 0.8);
        let flight = Flight {
            color: colors[n as usize % 2],
            is_dark: is_dark && n % 2 == 0,
            width: 0.05,
            seconds: 0.3,
            tail: 0.2,
            bow: 0.9,
            ..Flight::default()
        };
        scene.after(share * (seconds - 0.25).max(0.0), move |scene| {
            if scene.is_here(index) {
                let head = scene.spot(index, Spot::Head);
                scene.fly(flight, head + from, move |scene| {
                    Some(scene.spot(index, Spot::Head))
                });
            }
        });
    }
}

fn crown(scene: &mut Scene<'_>, power: &Power, index: usize, weaker: bool) {
    let head = scene.spot(index, Spot::Head);
    let colors = [DARK_INK, DARK_CRIMSON];
    let is_dark = power.is_dark();
    if weaker {
        into_head(scene, index, (4, 0.2), colors, is_dark);
        let ash = Spray {
            speed: [0.5, 1.1],
            lift: 1.5,
            seconds: 0.3,
            paint: Paint::Puff,
            color: shown(0.54, 0.55, 0.57),
            shape: EmitterShape::Sphere { radius: 0.2 },
            ..specks(14, Vec3::ONE)
        };
        scene.throw(&ash, head);
        return;
    }
    let seconds = if power.look == Look::Insanity {
        1.0
    } else {
        0.6
    };
    into_head(scene, index, (8, seconds), colors, is_dark);
    let count = if power.look == Look::Fear { 20 } else { 12 };
    let puffs = Spray {
        way: Vec3::NEG_Y,
        lift: -0.7,
        shape: EmitterShape::Sphere { radius: 0.22 },
        ..ink(count)
    };
    scene.smoke(power, puffs, head);
    scene.embers(power, head, 8);
}

fn bend(scene: &mut Scene<'_>, power: &Power, index: usize) {
    let dominates = power.look == Look::Dominate;
    let seconds = if dominates { 1.3 } else { 0.7 };
    let count = if dominates { 14 } else { 8 };
    let warm = if power.is_light() {
        LIGHT_HEART
    } else {
        MIND_LIGHT
    };
    into_head(scene, index, (count, seconds), [MIND_LIGHT, warm], false);
    let head = scene.spot(index, Spot::Head);
    let glints = Spray {
        speed: [0.0, 0.05],
        seconds: 0.4,
        streams: 0.3,
        size: [0.012, 0.025],
        ..specks(12, MIND_LIGHT)
    };
    scene.throw(&glints, head);
    scene.star(head, 0.35, warm, 0.9, 0.12);
    if dominates {
        scene.bend(head, [0.2, 0.7], 0.5, 0.03);
    }
    scene.flash_light(head, MIND_LIGHT, 0.8, 2.5, 0.25);
    scene.touch(
        power,
        index,
        Zone::Head,
        if dominates { 1.0 } else { 0.8 },
        seconds,
    );
}
