// SPDX-License-Identifier: GPL-3.0-or-later
//! What throws people about: a push, a wave round the caster, and a whirlwind that lifts someone up.

use siloxide::prelude::*;

use super::Power;
use super::designs::Look;
use super::parts::{Spot, dust, flakes, ink, round, specks};
use crate::fx::bursts::{Ring, Spray};
use crate::fx::kit::Paint;
use crate::fx::marks::{Mark, Stain};
use crate::fx::palette::{DARK_INK, DUST, FORCE_CORE, FORCE_RIM};
use crate::fx::scene::Ends;
use crate::fx::scene::Scene;
use crate::fx::skins::{Skin, SkinId};
use crate::fx::strands::Strand;

/// How long the push needs to its target, and the wave to its edge, in seconds.
const FLIES: f32 = 0.12;
const CROSSES: f32 = 0.35;
/// How wide the whirlwind is at the floor and at its top, and how high it goes.
const LOW: f32 = 1.0;
const TOP: f32 = 1.4;
const HIGH: f32 = 2.4;

/// The front of a push is on its way when the push takes effect.
pub fn prepare(scene: &mut Scene<'_>, power: &Power) {
    let (Look::Push, Some(caster)) = (power.look, power.caster) else {
        return;
    };
    let flies = FLIES.min(power.gather);
    let own = power.clone();
    scene.after(power.gather - flies, move |scene| {
        if own.over.is_over() || !scene.is_here(caster) {
            return;
        }
        let to = own.clone();
        scene.front([0.3, 0.8], flies, move |scene| {
            [scene.spot(caster, Spot::Left), to.goal(scene)]
        });
        let gust = Strand {
            alpha: 0.35,
            white: [0.2, 0.3, 0.1, 0.0],
            width: 0.3,
            ..Strand::lightning(FORCE_CORE, 0.3)
        };
        let gust = Strand {
            jagged: None,
            ..gust
        };
        let over = own.over.clone();
        scene.thread(gust, [flies, 0.05], &over, move |scene| {
            Some([scene.spot(caster, Spot::Left), own.goal(scene)])
        });
    });
}

fn flash(scene: &mut Scene<'_>, at: Vec3) {
    scene.flash_light(at, FORCE_RIM, 2.0, 4.0, 0.15);
    scene.throw(&specks(5, FORCE_RIM), at);
}

pub fn release(scene: &mut Scene<'_>, power: &Power) {
    let goal = power.goal(scene);
    match power.look {
        Look::Wave if !power.is_alone => {
            let at = power.middle(scene, true);
            let radius = power.radius().max(1.0);
            let seconds = (radius / 40.0).max(CROSSES);
            scene.ground(power, at, radius);
            scene.wall(at, radius, seconds, 1.1);
            scene.bend(at + Vec3::Y * 0.9, [0.3, radius.min(5.0)], seconds, 0.018);
            let skirt = Ring {
                color: DUST,
                alpha: 0.55,
                radius: [0.3, radius],
                width: 0.5,
                grows: seconds,
                seconds: seconds + 0.6,
                fades: 0.25,
                paint: Paint::LaidDustRing,
                fill: 0.1,
                broken: 0.7,
            };
            scene.ring(skirt, at);
            for share in [0.15, 0.4, 0.7, 1.0] {
                let spray = Spray {
                    speed: [1.6, 3.4],
                    lift: -4.5,
                    seconds: 1.1,
                    shape: round(radius * share),
                    ..dust(25)
                };
                scene.after(seconds * share, move |scene| {
                    scene.throw(&spray, at);
                });
            }
            if scene.is_ultra() {
                wave_extras(scene, power, at, radius, seconds);
            }
            flash(scene, at + Vec3::Y);
        }
        Look::Whirlwind => {
            // The column stands even if it takes hold of nobody.
            let at = power.target.map_or_else(
                || power.place.unwrap_or(goal - Vec3::Y),
                |index| scene.feet(index),
            );
            flash(scene, at + Vec3::Y * 1.2);
            let ends = Ends::default();
            let over = ends.clone();
            scene.after(0.6, move |_| over.end());
            column(scene, power, at, &ends, 0.6);
            if scene.is_ultra() {
                let burst = Spray {
                    spread: 40.0,
                    speed: [0.8, 1.8],
                    lift: -1.5,
                    seconds: 1.2,
                    size: [0.08, 0.18],
                    shape: round(LOW),
                    streams: 1.0,
                    ..dust(40)
                };
                scene.throw(&burst, at);
            }
        }
        _ => flash(scene, goal),
    }
}

/// A second, fainter wall of bent air behind the first, a ring of it from the caster, and splinters.
fn wave_extras(scene: &mut Scene<'_>, power: &Power, at: Vec3, radius: f32, seconds: f32) {
    scene.after(0.1, move |scene| {
        let across = [0.3, radius.min(5.0)];
        scene.bend_behind(at + Vec3::Y * 0.9, across, seconds, 0.012);
    });
    let chest = power
        .caster
        .map_or(at + Vec3::Y, |caster| scene.chest(caster));
    scene.screen_pulse(power, chest, 3.0, 0.2, 0.015);
    let splinters = Spray {
        shape: round(1.0),
        ..flakes(10)
    };
    scene.throw(&splinters, at + Vec3::Y * 0.3);
}

/// What a thrown body takes with it: dust at the feet while it flies, and splinters.
fn flight_extras(scene: &mut Scene<'_>, index: usize, away: Vec3) {
    let mut next = 0.0;
    scene.drive(None, move |scene, age| {
        if !scene.is_here(index) || age >= 0.5 {
            return false;
        }
        if scene.seconds > 0.0 && age >= next {
            next = age + 0.1;
            let puff = Spray {
                spread: 120.0,
                speed: [0.1, 0.4],
                lift: -0.5,
                seconds: 0.6,
                ..dust(3)
            };
            let at = scene.feet(index);
            scene.throw(&puff, at);
        }
        true
    });
    let splinters = Spray {
        way: away + Vec3::Y * 0.5,
        spread: 80.0,
        speed: [2.0, 4.5],
        ..flakes(6)
    };
    let chest = scene.chest(index);
    scene.throw(&splinters, chest);
}

/// A whirl of air, dust and, on the dark side, smoke.
fn column(scene: &mut Scene<'_>, power: &Power, at: Vec3, ends: &Ends, share: f32) {
    let over = ends.clone();
    let height = HIGH * share.max(0.6);
    scene.whirl(
        (4, FORCE_CORE.lerp(FORCE_RIM, 0.4), 0.22),
        (0.8, 0.45),
        height,
        move |_, age| {
            let grows = (age / 0.25).min(1.0);
            (!over.is_over()).then_some((at, [LOW * grows, TOP * grows]))
        },
    );
    let over = ends.clone();
    let mut next = 0.0;
    let is_dark = power.is_dark();
    scene.drive(None, move |scene, age| {
        if scene.seconds > 0.0 && age >= next {
            next = age + 0.2;
            let spray = Spray {
                spread: 25.0,
                speed: [1.0, 1.8],
                lift: 0.5,
                seconds: 1.2,
                shape: round(LOW * 0.8),
                around: 3.0,
                streams: 0.2,
                ..dust(5)
            };
            scene.throw(&spray, at);
            if is_dark {
                let smoke = Spray {
                    spread: 25.0,
                    speed: [0.8, 1.5],
                    lift: 0.2,
                    seconds: 1.4,
                    size: [0.05, 0.12],
                    alpha: 0.45,
                    color: DARK_INK,
                    shape: round(LOW * 0.7),
                    around: 2.0,
                    ..ink(2)
                };
                scene.throw(&smoke, at);
            }
        }
        !over.is_over()
    });
    let over = ends.clone();
    let ring = Ring {
        color: DUST * 0.55,
        alpha: 0.45,
        radius: [LOW, LOW],
        width: 0.3,
        grows: 0.01,
        seconds: 600.0,
        fades: 600.0,
        paint: Paint::LaidDustRing,
        fill: 0.15,
        broken: 0.6,
    };
    scene.ring_with(ring, move |_| (!over.is_over()).then_some(at));
}

pub fn reach(scene: &mut Scene<'_>, power: &Power, index: usize, weaker: bool) {
    let from = match (power.look, power.caster) {
        (Look::Push, Some(caster)) => scene.spot(caster, Spot::Left),
        (_, _) if power.is_alone => scene.chest(index) + scene.ahead(index),
        _ => power.middle(scene, true),
    };
    let wave = power.look == Look::Wave && !power.is_alone;
    let wait = if wave {
        // The front has to get there, but not so late that they are in the air already.
        let far = scene.feet(index).distance(power.middle(scene, true));
        (far / (power.radius().max(1.0) / CROSSES)).min(0.2)
    } else {
        0.0
    };
    if power.look == Look::Whirlwind {
        if weaker {
            scene.touch(power, index, Default::default(), 0.5, 0.25);
        }
        return;
    }
    let own = power.clone();
    scene.after(wait, move |scene| {
        if !scene.is_here(index) {
            return;
        }
        let chest = scene.chest(index);
        let away = (chest - from).with_y(0.0).normalize_or(Vec3::X);
        if weaker {
            scene.touch(&own, index, Default::default(), 0.5, 0.25);
            scene.bend(chest - away * 0.2, [0.1, 0.7], 0.3, 0.04);
            let low = Spray {
                lift: -9.0,
                seconds: 0.6,
                shape: round(0.3),
                ..dust(12)
            };
            let feet = scene.feet(index);
            scene.throw(&low, feet);
            return;
        }
        scene.throw_skin(&own, index);
        scene.bend(chest - away * 0.2, [0.1, 1.2], 0.35, 0.05);
        let thrown = Spray {
            way: away + Vec3::Y * 0.25,
            spread: 35.0,
            speed: [3.0, 6.0],
            lift: -6.0,
            seconds: 0.8,
            size: [0.04, 0.1],
            ..dust(30)
        };
        scene.throw(&thrown, chest);
        let sweep = Mark {
            stain: Stain::Sweep,
            color: DUST,
            alpha: 0.35,
            size: Vec3::new(1.0, 1.0, 2.0),
            seconds: 1.5,
            fades: 0.7,
            comes: 0.1,
        };
        let feet = scene.feet(index);
        scene.mark_turned(sweep, feet + away, Vec3::Y, away.x.atan2(away.z));
        if scene.is_ultra() {
            flight_extras(scene, index, away);
        }
    });
}

/// The whirlwind stays for as long as it holds someone.
pub fn hold(scene: &mut Scene<'_>, power: &Power, index: usize, ends: &Ends) -> Vec<SkinId> {
    if power.look != Look::Whirlwind {
        return Vec::new();
    }
    let at = scene.feet(index);
    column(scene, power, at, ends, 1.0);
    let skin = Skin {
        level: 0.85,
        flow: 0.5,
        torn: 0.85,
        ..Skin::of(power.side)
    };
    let skin = scene.wear(index, skin, [0.2, 0.4], None);
    skin.into_iter().collect()
}

/// Dust and a puff of air where someone jumps off or lands.
pub fn jump(scene: &mut Scene<'_>, at: Vec3) {
    let ring = Ring {
        color: DUST,
        alpha: 0.55,
        radius: [0.3, 1.5],
        width: 0.35,
        grows: 0.35,
        seconds: 0.9,
        fades: 0.3,
        paint: Paint::LaidDustRing,
        fill: 0.2,
        broken: 0.7,
    };
    scene.ring(ring, at);
    scene.bend(at + Vec3::Y * 0.15, [0.3, 1.2], 0.2, 0.03);
    let spray = Spray {
        spread: 80.0,
        lift: -5.0,
        shape: round(0.4),
        ..dust(30)
    };
    scene.throw(&spray, at + Vec3::Y * 0.05);
    let mark = Mark {
        stain: Stain::Blot,
        color: DUST * 0.5,
        alpha: 0.4,
        size: Vec3::new(1.2, 0.6, 1.2),
        seconds: 2.0,
        fades: 1.0,
        comes: 0.05,
    };
    scene.mark(mark, at, Vec3::Y);
}
