// SPDX-License-Identifier: GPL-3.0-or-later
//! What stops people where they are: a stun, and the stasis of one or of all round a place.

use siloxide::asset::EmitterShape;
use siloxide::prelude::*;

use super::Power;
use super::designs::{Family, Look};
use super::parts::{Spot, round, specks};
use crate::fx::bursts::{Ring, Spray};
use crate::fx::kit::Paint;
use crate::fx::marks::{Mark, Stain};
use crate::fx::palette::{COLD, FORCE_CORE, FORCE_RIM, STASIS_ICE};
use crate::fx::scene::Scene;
use crate::fx::skins::{Motif, Skin};
use crate::fx::strands::Strand;

/// How long the thread needs to its target.
const THREAD: f32 = 0.1;

/// A thread shoots out of the hand just before it takes effect.
pub fn prepare(scene: &mut Scene<'_>, power: &Power) {
    let Some(caster) = power.caster.filter(|_| power.look != Look::StasisField) else {
        return;
    };
    let own = power.clone();
    scene.after((power.gather - THREAD).max(0.0), move |scene| {
        if own.over.is_over() || !scene.is_here(caster) {
            return;
        }
        // Against machines the thread is only a jolt.
        let stays = if own.look.family() == Family::Droid {
            0.05
        } else {
            own.arm
        };
        let strand = Strand {
            alpha: 0.8,
            white: [0.5, 0.3, 0.1, 0.0],
            jagged: Some([0.02, 8.0]),
            ..Strand::lightning(FORCE_CORE, 0.05)
        };
        let over = own.over.clone();
        scene.thread(strand, [THREAD, stays], &over, move |scene| {
            let to = match own.target {
                Some(target) if own.look == Look::Stun => scene.spot(target, Spot::Head),
                _ => own.goal(scene),
            };
            scene
                .is_here(caster)
                .then(|| [scene.spot(caster, Spot::Left), to])
        });
    });
}

pub fn release(scene: &mut Scene<'_>, power: &Power) {
    if power.look != Look::StasisField || power.is_alone {
        let at = power.goal(scene);
        scene.flash_light(at, FORCE_RIM, 1.5, 4.0, 0.15);
        return;
    }
    let at = power.middle(scene, false);
    let radius = power.radius();
    let seconds = (radius / 12.0).min(0.5);
    scene.ground(power, at, radius);
    scene.bend(at, [0.1, radius], seconds + 0.15, 0.03);
    let ring = Ring {
        color: FORCE_CORE * 1.3,
        alpha: 0.7,
        radius: [0.2, radius],
        width: 0.12,
        grows: seconds,
        seconds: seconds + 0.5,
        fades: 0.2,
        paint: Paint::LaidRing,
        ..Ring::default()
    };
    scene.ring(ring, at);
    let frost = Mark {
        stain: Stain::Frost,
        color: COLD,
        alpha: 0.4,
        size: Vec3::new(radius * 2.0, 0.6, radius * 2.0),
        seconds: 2.0,
        fades: 1.0,
        // It creeps in where all is shown.
        comes: if scene.is_ultra() { 0.5 } else { 0.2 },
    };
    scene.mark(frost, at, Vec3::Y);
    for share in [0.2, 0.5, 0.8, 1.0] {
        let glitter = Spray {
            spread: 40.0,
            speed: [0.4, 1.2],
            lift: -0.6,
            seconds: 0.8,
            shape: round(radius * share),
            ..specks(14, STASIS_ICE)
        };
        scene.after(seconds * share, move |scene| {
            scene.throw(&glitter, at + Vec3::Y * 0.1);
        });
    }
    scene.flash_light(at + Vec3::Y * 0.5, FORCE_RIM, 1.5, 5.0, 0.15);
}

pub fn reach(scene: &mut Scene<'_>, power: &Power, index: usize, weaker: bool) {
    let wait = if power.look == Look::StasisField && !power.is_alone {
        let radius = power.radius();
        let far = scene.feet(index).distance(power.middle(scene, false));
        (far / (radius / (radius / 12.0).min(0.5))).min(0.6)
    } else {
        0.0
    };
    let own = power.clone();
    scene.after(wait, move |scene| {
        if scene.is_here(index) {
            shut(scene, &own, index, weaker);
        }
    });
}

fn shut(scene: &mut Scene<'_>, power: &Power, index: usize, weaker: bool) {
    let feet = scene.feet(index).y;
    let s = scene.height(index) / 1.8;
    if power.look == Look::Stun {
        let heights = [Spot::Throat, Spot::Head].map(|spot| scene.spot(index, spot).y - feet);
        let (to, alpha, seconds) = if weaker {
            (0.3, 0.6, 0.3)
        } else {
            (0.2, 0.8, 0.45)
        };
        scene.clamp(index, &heights, [0.4, to], alpha, seconds);
        let at = scene.spot(index, Spot::Head) - Vec3::Y * 0.1;
        let count = if weaker { 14 } else { 6 };
        let sparks = Spray {
            shape: round(0.25),
            ..specks(count, FORCE_RIM)
        };
        scene.throw(&sparks, at);
        return;
    }
    let (alpha, seconds) = if weaker { (0.5, 0.3) } else { (0.8, 0.45) };
    let heights = [0.45 * s, s, 1.45 * s];
    scene.clamp(index, &heights, [0.7, 0.35], alpha, seconds);
    let ice = Skin {
        tint: STASIS_ICE,
        high: STASIS_ICE,
        motif: Motif::Facets,
        strength: 0.7,
        fill: 0.25,
        level: 0.55,
        torn: 0.45,
        stands_off: 0.02,
        ..Skin::of(power.side)
    };
    let chest = scene.chest(index);
    let shape = EmitterShape::Sphere { radius: 0.38 };
    if weaker {
        scene.wear(index, ice, [0.1, 0.08], Some(0.12));
        // The ice breaks off again.
        let chips = Spray {
            way: Vec3::NEG_Y,
            spread: 60.0,
            speed: [0.6, 1.6],
            lift: -6.0,
            seconds: 0.6,
            size: [0.03, 0.07],
            paint: Paint::Chip,
            shape,
            ..specks(14, STASIS_ICE)
        };
        scene.after(0.1, move |scene| {
            scene.throw(&chips, chest);
        });
        return;
    }
    // What lasts is the look of someone who cannot move.
    scene.wear(index, ice, [0.4, 0.4], Some(0.7));
    let glitter = Spray {
        streams: 0.5,
        shape,
        speed: [0.1, 0.3],
        ..specks(8, STASIS_ICE)
    };
    scene.throw(&glitter, chest);
}
