// SPDX-License-Identifier: GPL-3.0-or-later
//! The dark side's grip on a body: sickness, a choking hand, and life that is drawn out.

use glam::Vec4;
use siloxide::asset::EmitterShape;
use siloxide::prelude::*;

use super::Power;
use super::designs::Look;
use super::parts::{Spot, dust, ink, round, specks};
use crate::fx::bursts::{Ring, Spray};
use crate::fx::kit::{Paint, Shape, Values, sized};
use crate::fx::palette::{
    DARK_BLOOD, DARK_CRIMSON, DARK_INK, FORCE_CORE, FORCE_DEEP, FORCE_RIM, POISON_BILE, SLOW_SLATE,
    WEAK_RED, shown,
};
use crate::fx::scene::{Ends, Scene, put, smooth};
use crate::fx::skins::{Motif, Skin, SkinId, Zone};
use crate::fx::strands::{Flight, Strand};

/// Black in the colour of bile.
const BILE: Vec3 = Vec3::new(0.02, 0.025, 0.005);

/// A tendril from the hand to someone, for as long as the arm is out.
fn tendril(scene: &mut Scene<'_>, power: &Power, index: usize, spot: Spot, width: f32) {
    let Some(caster) = power.caster.filter(|caster| *caster != index) else {
        return;
    };
    let flies = 0.18;
    let strand = Strand {
        alpha: 0.7,
        white: [0.1, 0.3, 0.1, 0.0],
        jagged: Some([0.06, 6.0]),
        ..Strand::lightning(
            if power.is_dark() {
                FORCE_DEEP
            } else {
                FORCE_CORE
            },
            width,
        )
    };
    let stays = (power.arm - flies).max(0.05);
    scene.thread(strand, [flies, stays], &power.over, move |scene| {
        let is_here = scene.is_here(caster) && scene.is_here(index);
        is_here.then(|| [scene.spot(caster, Spot::Left), scene.spot(index, spot)])
    });
    if !power.is_dark() {
        return;
    }
    let mut next = 0.0;
    scene.drive(None, move |scene, age| {
        if !scene.is_here(caster) || !scene.is_here(index) {
            return false;
        }
        if scene.seconds > 0.0 && age >= next {
            next = age + 0.12;
            let flight = Flight {
                color: DARK_INK,
                is_dark: true,
                width: width * 2.0,
                seconds: scene.dice.between(0.3, 0.45),
                bow: 0.5,
                ..Flight::default()
            };
            let from = scene.spot(caster, Spot::Left);
            scene.fly(flight, from, move |scene| Some(scene.spot(index, spot)));
        }
        age < stays
    });
}

pub fn sicken(scene: &mut Scene<'_>, power: &Power, index: usize, weaker: bool) {
    let slows = power.look == Look::Slow;
    let spot = if slows { Spot::Head } else { Spot::Chest };
    let width = match power.look {
        Look::Slow => 0.04,
        Look::Affliction => 0.08,
        _ => 0.12,
    };
    if !power.is_alone {
        tendril(scene, power, index, spot, width);
    }
    let radius = power.radius();
    if radius > 0.0 && power.target == Some(index) && !power.is_alone {
        let at = power.middle(scene, false);
        scene.ground(power, at, radius);
    }
    let at = scene.spot(index, spot);
    let puffs = Spray {
        way: Vec3::NEG_Y,
        speed: if weaker { [0.6, 1.2] } else { [0.0, 0.3] },
        spread: if weaker { 90.0 } else { 60.0 },
        lift: if slows { 0.0 } else { -2.5 },
        seconds: 0.45,
        color: if slows { DARK_INK } else { BILE },
        ..ink(14)
    };
    scene.smoke(power, puffs, at);
}

/// What stays on someone who is slowed or ill.
pub fn linger(
    scene: &mut Scene<'_>,
    power: &Power,
    index: usize,
    (ends, seconds): (&Ends, Option<f32>),
) -> Vec<SkinId> {
    let is_dark = power.is_dark();
    if power.look == Look::Slow {
        let skin = Skin {
            tint: FORCE_DEEP.lerp(SLOW_SLATE, 0.5),
            high: FORCE_DEEP.lerp(SLOW_SLATE, 0.35),
            edge: FORCE_RIM.lerp(SLOW_SLATE, 0.4).extend(0.8),
            ink: DARK_INK.extend(if is_dark { 0.55 } else { 0.0 }),
            level: 0.8,
            fill: 0.1,
            sharp: 1.8,
            torn: 0.5,
            flow: -0.06,
            motif: Motif::Rings,
            strength: 0.4,
            jumps: 2.0,
            ..Skin::of(power.side)
        };
        let skin = scene.wear(index, skin, [0.4, 0.5], None);
        heavy(scene, index, ends);
        clock(scene, index, ends, seconds);
        scene.trickle(index, Spot::Chest, 0.25, &[ends], move |scene, at| {
            let falling = Spray {
                way: Vec3::NEG_Y,
                spread: 50.0,
                speed: [0.02, 0.12],
                lift: -0.12,
                seconds: 2.0,
                shape: EmitterShape::Sphere { radius: 0.32 },
                ..specks(2, FORCE_RIM)
            };
            scene.throw(&falling, at + Vec3::Y * 0.25);
        });
        return skin.into_iter().collect();
    }
    let is_plague = power.look == Look::Plague;
    let skin = Skin {
        tint: DARK_CRIMSON,
        high: DARK_BLOOD,
        edge: DARK_CRIMSON.extend(0.6),
        ink: DARK_INK.extend(0.6),
        threads: true,
        motif: Motif::Veins,
        strength: if is_plague { 1.4 } else { 0.9 },
        creep: 0.12,
        level: if is_plague { 0.95 } else { 0.75 },
        rim: 0.4,
        torn: 0.4,
        flow: 0.05,
        breath: 0.3,
        beats: 0.6,
        // From the chest, where it went in.
        zone: if is_plague {
            Zone::Whole
        } else {
            Zone::HeadAndChest
        },
        ..Skin::of(power.side)
    };
    let creeps = if is_plague { 1.4 } else { 1.8 };
    let skin = scene.wear(index, skin, [creeps, 0.7], None);
    // The core calls it a weakness, but one sees that it poisons.
    let poisoned = (power.look == Look::Affliction).then(|| poisoned(scene, index, ends));
    let count = if is_plague { 4 } else { 2 };
    let own = power.clone();
    scene.trickle(index, Spot::Chest, 0.3, &[ends], move |scene, at| {
        let wisps = Spray {
            spread: 70.0,
            speed: [0.05, 0.2],
            lift: 0.06,
            seconds: 1.3,
            size: [0.05, 0.12],
            alpha: 0.5,
            shape: EmitterShape::Sphere { radius: 0.24 },
            ..ink(count)
        };
        scene.smoke(&own, wisps, at);
        if is_plague {
            let spores = Spray {
                speed: [0.05, 0.25],
                lift: 0.04,
                seconds: 2.4,
                color: if is_dark {
                    DARK_CRIMSON
                } else {
                    FORCE_RIM * 1.5
                },
                shape: EmitterShape::Sphere { radius: 0.4 },
                ..specks(2, Vec3::ONE)
            };
            scene.throw(&spores, at);
        }
    });
    skin.into_iter().chain(poisoned.flatten()).collect()
}

/// The look of poison, as that of the condition in `conditions.rs`: green veins from the chest down, and drops that fall.
fn poisoned(scene: &mut Scene<'_>, index: usize, ends: &Ends) -> Option<SkinId> {
    let skin = Skin {
        tint: POISON_BILE,
        high: POISON_BILE,
        edge: Vec4::ZERO,
        accent: Vec4::ZERO,
        ink: shown(0.05, 0.09, 0.02).extend(0.55),
        threads: true,
        motif: Motif::Veins,
        strength: 0.7,
        creep: -0.18,
        level: 1.3,
        breath: 0.25,
        beats: 0.6,
        rim: 1.7,
        torn: 0.0,
        stands_off: 0.016,
        rises: false,
        zone: Zone::ChestAndBelow,
        ..Skin::default()
    };
    scene.trickle(index, Spot::Chest, 0.5, &[ends], move |scene, at| {
        let drops = Spray {
            way: Vec3::NEG_Y,
            spread: 180.0,
            speed: [0.0, 0.04],
            lift: -1.6,
            seconds: 1.0,
            shape: EmitterShape::Sphere { radius: 0.2 },
            ..specks(4, POISON_BILE)
        };
        scene.throw(&drops, at);
    });
    scene.wear(index, skin, [0.3, 0.4], None)
}

/// Rings that sink slowly at someone who can hardly move.
fn heavy(scene: &mut Scene<'_>, index: usize, ends: &Ends) {
    scene.trickle(index, Spot::Feet, 1.6, &[ends], move |scene, _| {
        let height = scene.height(index);
        let begun = scene.now;
        let ring = Ring {
            color: FORCE_DEEP.lerp(FORCE_RIM, 0.4),
            alpha: 0.45,
            radius: [0.42, 0.42],
            width: 0.05,
            grows: 0.01,
            seconds: 1.5,
            fades: 0.0,
            broken: 0.4,
            ..Ring::default()
        };
        scene.ring_with(ring, move |scene| {
            let t = ((scene.now - begun) / super::TICKS / 1.5) as f32;
            let own = scene.is_here(index).then(|| scene.feet(index))?;
            Some(own + Vec3::Y * height * 0.9 * (1.0 - t.clamp(0.0, 1.0)))
        });
    });
}

/// A ring at the feet that closes as the time of a slowness runs out.
fn clock(scene: &mut Scene<'_>, index: usize, ends: &Ends, seconds: Option<f32>) {
    let ends = ends.clone();
    let half = 0.75;
    scene.laid_where(Paint::LaidRing, half * 2.0, move |scene, age| {
        if ends.is_over() || !scene.is_here(index) {
            return None;
        }
        let left = seconds.map_or(1.0, |all| (1.0 - age / all.max(0.1)).clamp(0.0, 1.0));
        let radius = 0.2 + 0.4 * left;
        let alpha = 0.35 * smooth(0.0, 0.4, age);
        let values = Values {
            color: FORCE_RIM.lerp(SLOW_SLATE, 0.4).extend(alpha),
            ..Values::new(FORCE_RIM, [radius / half, 0.035 / half, 0.08, 0.2])
        };
        Some((scene.feet(index), values))
    });
}

/// The sickness does harm.
pub fn hurt(scene: &mut Scene<'_>, power: &Power, index: usize) {
    if power.look != Look::Slow {
        let at = scene.chest(index);
        let puffs = Spray {
            seconds: 0.5,
            size: [0.06, 0.12],
            ..ink(5)
        };
        scene.smoke(power, puffs, at);
        scene.embers(power, at, 4);
    }
}

fn anchor(look: Look) -> Spot {
    if look == Look::Wound {
        Spot::Chest
    } else {
        Spot::Throat
    }
}

/// Fingers in the air close round someone's throat or chest.
pub fn grip(scene: &mut Scene<'_>, power: &Power, index: usize, weaker: bool) {
    let spot = anchor(power.look);
    let at = scene.spot(index, spot);
    if let Some(caster) = power.caster.filter(|_| !power.is_alone) {
        pinch(scene, power, caster);
    }
    if scene.is_ultra() {
        let kicked = Spray {
            spread: 120.0,
            speed: [0.5, 1.2],
            seconds: 0.6,
            size: [0.03, 0.06],
            shape: round(0.3),
            ..dust(10)
        };
        let feet = scene.feet(index);
        scene.throw(&kicked, feet + Vec3::Y * 0.05);
        if power.look == Look::Kill {
            scene.screen_pulse(power, at, 1.2, 0.1, 0.02);
        }
    }
    if weaker {
        // It slips off again.
        let ring = Ring {
            color: FORCE_CORE * 1.4,
            alpha: 0.8,
            radius: [0.13, 0.5],
            width: 0.04,
            grows: 0.3,
            seconds: 0.35,
            fades: 0.0,
            ..Ring::default()
        };
        scene.ring(ring, at);
        let color = if power.is_dark() {
            DARK_CRIMSON
        } else {
            FORCE_CORE
        };
        scene.flash_light(at, color, 0.5, 2.0, 0.25);
        return;
    }
    scene.embers(power, at, 8);
    if power.look == Look::Kill {
        scene.bend(at, [0.1, 0.5], 0.15, 0.05);
        let sweep = Skin {
            tint: DARK_CRIMSON,
            high: DARK_CRIMSON,
            edge: DARK_CRIMSON.extend(1.0),
            level: 1.1,
            fill: 0.3,
            flow: -0.6,
            rises: false,
            ..Skin::of(power.side)
        };
        scene.wear(index, sweep, [0.4, 0.15], Some(0.45));
    }
    // Without anything that holds them it lets go by itself.
    let ends = Ends::default();
    let over = ends.clone();
    scene.after(1.0, move |_| over.end());
    collar(scene, power, index, &ends);
}

/// A glint between the fingers of the hand that chokes.
fn pinch(scene: &mut Scene<'_>, power: &Power, caster: usize) {
    let color = if power.is_dark() {
        DARK_CRIMSON
    } else {
        FORCE_RIM
    };
    let ends = Ends::default();
    let over = ends.clone();
    scene.after(power.arm, move |_| over.end());
    scene.trickle(
        caster,
        Spot::Left,
        0.3,
        &[&ends, &power.over],
        move |scene, at| scene.star(at, 0.22, color, 0.9, 0.35),
    );
}

/// A rope of dark light that closes and pulls tighter now and then.
fn collar(scene: &mut Scene<'_>, power: &Power, index: usize, ends: &Ends) {
    let look = power.look;
    let spot = anchor(look);
    let [open, shut, width, bright] = match look {
        Look::Wound => [0.46, 0.27, 0.06, 0.6],
        Look::Kill => [0.22, 0.115, 0.045, 0.9],
        _ => [0.22, 0.12, 0.04, 0.7],
    };
    let closes = if look == Look::Kill { 0.08 } else { 0.25 };
    for (turn, color) in [
        (0.0, FORCE_CORE * 1.4),
        (
            1.0,
            if power.is_dark() {
                DARK_CRIMSON * 1.6
            } else {
                FORCE_RIM
            },
        ),
    ] {
        let ends = ends.clone();
        let half = open + width * 2.0;
        scene.shown(
            Shape::Floor,
            Paint::Ring,
            sized(Vec3::ZERO, half * 2.0),
            move |scene, age, place| {
                if ends.is_over() || !scene.is_here(index) {
                    return None;
                }
                let own = 1.0 - (1.0 - (age / closes).min(1.0)).powi(3);
                let beat = 0.5 + 0.5 * (age * 5.0 + turn).sin();
                let radius = open + (shut - open) * own - 0.01 * beat;
                place.translation = scene.spot(index, spot);
                // The two turn against each other, so that they look like one rope.
                let tilt = 0.16;
                let spin = age * if turn > 0.0 { -1.6 } else { 2.1 };
                place.rotation =
                    Quat::from_rotation_y(spin) * Quat::from_rotation_x(tilt * (1.0 - turn * 2.0));
                let alpha = bright * smooth(0.0, 0.08, age) * (0.75 + 0.25 * beat);
                Some(Values {
                    color: color.extend(alpha),
                    ..Values::new(color, [radius / half, width / half, 0.0, 0.25])
                })
            },
        );
    }
}

/// Someone is held by the throat.
pub fn choke(scene: &mut Scene<'_>, power: &Power, index: usize, ends: &Ends) -> Vec<SkinId> {
    collar(scene, power, index, ends);
    let (zone, level) = if power.look == Look::Wound {
        (Zone::Chest, 0.55)
    } else {
        (Zone::Neck, 1.0)
    };
    let skin = Skin {
        zone,
        level,
        fill: if zone == Zone::Chest { 0.25 } else { 0.0 },
        flow: -0.25,
        ..Skin::of(power.side)
    };
    let own = power.clone();
    scene.trickle(
        index,
        anchor(power.look),
        0.25,
        &[ends],
        move |scene, at| {
            let smoke = Spray {
                spread: 40.0,
                speed: [0.1, 0.3],
                lift: 0.35,
                size: [0.04, 0.1],
                alpha: 0.6,
                shape: round(0.15),
                ..ink(3)
            };
            scene.smoke(&own, smoke, at);
        },
    );
    if power.look == Look::Choke && power.is_dark() {
        // The blood goes back down when the hand opens.
        let over = ends.clone();
        scene.drive(None, move |scene, _| {
            if !over.is_over() {
                return true;
            }
            if scene.is_here(index) {
                let red = Skin {
                    tint: WEAK_RED,
                    high: WEAK_RED,
                    edge: WEAK_RED.extend(0.6),
                    level: 0.7,
                    flow: -0.4,
                    rises: false,
                    ..Skin::default()
                };
                scene.wear(index, red, [0.7, 0.15], Some(0.7));
            }
            false
        });
    }
    scene
        .wear(index, skin, [0.15, 0.3], None)
        .into_iter()
        .collect()
}

/// The hand closes a little more.
pub fn squeeze(scene: &mut Scene<'_>, power: &Power, index: usize) {
    let look = power.look;
    let from = if look == Look::Wound { 0.4 } else { 0.2 };
    let ring = Ring {
        color: FORCE_RIM * 1.6,
        alpha: 0.8,
        radius: [from, from * 0.5],
        width: 0.03,
        grows: 0.1,
        seconds: 0.28,
        fades: 0.1,
        ..Ring::default()
    };
    scene.ring_with(ring, move |scene| {
        let is_here = scene.is_here(index);
        is_here.then(|| scene.spot(index, anchor(look)))
    });
    let at = scene.spot(index, anchor(look));
    scene.embers(power, at, 5);
}

/// The floor under a field that draws life out of all in it.
pub fn field(scene: &mut Scene<'_>, power: &Power) {
    if power.look != Look::DeathField || power.is_beam() {
        return;
    }
    let at = power.middle(scene, true);
    let radius = if power.is_alone { 1.5 } else { power.radius() };
    scene.ground(power, at, radius);
    let rising = Spray {
        spread: 30.0,
        speed: [0.4, 0.8],
        lift: 0.0,
        seconds: 1.4,
        size: [0.12, 0.26],
        streams: power.arm.min(3.0),
        shape: round(radius * 0.9),
        ..ink(20)
    };
    scene.smoke(power, rising, at);
}

/// Dark lightning holds someone, and their life flies back to the hand.
pub fn drain(scene: &mut Scene<'_>, power: &Power, index: usize, weaker: bool) {
    let seconds = power.arm;
    let caster = power.caster.filter(|caster| *caster != index);
    let at = scene.chest(index);
    scene.embers(power, at, if weaker { 4 } else { 8 });
    let is_first = power.target == Some(index) || power.target.is_none();
    if let Some(caster) = caster.filter(|_| !power.is_alone) {
        let color = Vec3::new(0.5, 0.04, 0.1);
        for (dark, width) in [(true, 0.2), (false, if weaker { 0.07 } else { 0.1 })] {
            let strand = Strand {
                color: if dark { DARK_INK } else { color * 2.0 },
                is_dark: dark,
                width,
                ..Strand::lightning(color, width)
            };
            scene.thread(strand, [0.05, seconds], &power.over, move |scene| {
                let is_here = scene.is_here(caster) && scene.is_here(index);
                is_here.then(|| [scene.spot(caster, Spot::Left), scene.chest(index)])
            });
        }
    }
    let count = match (power.look, is_first) {
        (Look::DrainLife, _) => 12,
        (_, true) => 10,
        _ => 4,
    };
    let every = 1.1
        / if weaker {
            count as f32 * 0.5
        } else {
            count as f32
        };
    let mut next = 0.0;
    let mut n = 0_u32;
    let over = power.over.clone();
    let lamp = scene.lamp(scene.root, at, DARK_CRIMSON, 1.6, 5.0);
    scene.drive(lamp, move |scene, age| {
        if !scene.is_here(index) || over.is_over() {
            return false;
        }
        let from = scene.chest(index);
        let to = match caster {
            Some(caster) => scene.spot(caster, Spot::Left),
            None => scene.spot(index, Spot::Head) + Vec3::Y * 0.5,
        };
        put(
            scene.tree,
            lamp,
            siloxide::asset::Transform::at(from.lerp(to, 0.5)),
        );
        if scene.seconds > 0.0 && age >= next {
            next = age + every;
            n += 1;
            let flight = Flight {
                color: if n.is_multiple_of(3) {
                    DARK_BLOOD
                } else {
                    DARK_CRIMSON * 1.4
                },
                is_dark: n.is_multiple_of(3),
                width: 0.06,
                seconds: scene.dice.between(0.8, 1.2),
                tail: 0.2,
                bow: 0.5,
                sway: 0.12,
                ..Flight::default()
            };
            scene.fly(flight, from, move |scene| match caster {
                Some(caster) => {
                    let is_here = scene.is_here(caster);
                    is_here.then(|| scene.spot(caster, Spot::Left))
                }
                None => Some(to),
            });
        }
        age < seconds
    });
}
