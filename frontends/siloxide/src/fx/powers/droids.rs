// SPDX-License-Identifier: GPL-3.0-or-later
//! What harms machines: a jolt for one, or a front that runs over all round a place.

use siloxide::prelude::*;

use super::Power;
use super::designs::Look;
use super::parts::{Spot, round, specks};
use crate::fx::bursts::{Ring, Sparks, Spray};
use crate::fx::kit::Paint;
use crate::fx::palette::{FORCE_CORE, FORCE_RIM, ION, shown};
use crate::fx::scene::Scene;

/// How fast the front is, in metres a second.
const FRONT: f32 = 14.0;

fn is_wide(power: &Power) -> bool {
    power.look != Look::DroidStun && !power.is_alone
}

fn speed(radius: f32) -> f32 {
    FRONT.max(radius / 0.6)
}

pub fn release(scene: &mut Scene<'_>, power: &Power) {
    if !is_wide(power) {
        if let Some(caster) = power.caster {
            let hand = scene.spot(caster, Spot::Left);
            scene.flash_light(hand, FORCE_RIM, 1.5, 4.0, 0.15);
            scene.throw(&specks(6, FORCE_RIM), hand);
        }
        return;
    }
    let at = power.middle(scene, false);
    let radius = power.radius().max(1.0);
    let seconds = radius / speed(radius);
    scene.ground(power, at, radius);
    let front = Ring {
        color: FORCE_CORE * 1.4,
        alpha: 0.7,
        radius: [0.5, radius],
        width: 0.16,
        grows: seconds,
        seconds: seconds + 0.4,
        fades: 0.15,
        paint: Paint::LaidRing,
        ..Ring::default()
    };
    scene.ring(front, at);
    scene.wall(at, radius, seconds, 0.6);
    let glints = Spray {
        shape: round(radius * 0.5),
        ..specks(10, ION)
    };
    scene.throw(&glints, at + Vec3::Y * 0.6);
    let energy = if power.look == Look::DroidDestroy {
        2.0
    } else {
        1.5
    };
    scene.flash_light(at + Vec3::Y * 0.8, FORCE_RIM, energy, 5.0, 0.15);
}

pub fn reach(scene: &mut Scene<'_>, power: &Power, index: usize, weaker: bool) {
    let wide = is_wide(power);
    let wait = if wide {
        let far = scene.feet(index).distance(power.middle(scene, false));
        (far / speed(power.radius())).min(0.7)
    } else {
        0.0
    };
    let destroys = power.look == Look::DroidDestroy;
    scene.after(wait, move |scene| {
        if !scene.is_here(index) {
            return;
        }
        let chest = scene.chest(index);
        let ring = Ring {
            color: ION * 1.4,
            alpha: 0.85,
            radius: [0.15, 0.6],
            width: 0.07,
            grows: 0.12,
            seconds: 0.5,
            fades: 0.12,
            paint: Paint::RingFacing,
            ..Ring::default()
        };
        scene.ring(ring, chest);
        if !weaker {
            let seconds = if wide { 0.3 } else { 0.5 };
            scene.crawl(chest, ION, 6, 0.45, seconds);
        }
        let mut count = if destroys { 28 } else { 14 };
        if weaker {
            count /= 2;
        }
        scene.sparks(Sparks::HIT.count(count), chest, Vec3::Y, ION * 1.8);
        if destroys && !weaker {
            scene.flash_light(chest, shown(0.85, 1.0, 1.0), 1.2, 3.0, 0.1);
        }
    });
}
