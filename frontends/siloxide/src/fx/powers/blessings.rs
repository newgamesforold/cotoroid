// SPDX-License-Identifier: GPL-3.0-or-later
//! What someone gives themselves or their friends: speed, a clear mind, protection.

use std::f32::consts::TAU;

use siloxide::prelude::*;

use super::designs::Look;
use super::parts::{Spot, dust, round, specks};
use super::{Power, TICKS};
use crate::fx::bursts::{Ring, Spray};
use crate::fx::kit::Paint;
use crate::fx::palette::{FORCE_CORE, FORCE_DEEP, FORCE_RIM, LIGHT_HEART, Side, VALOR_GOLD};
use crate::fx::scene::{Ends, Scene, ease_out};
use crate::fx::skins::{Motif, Skin, SkinId};
use crate::fx::strands::Strand;

/// Which of three a power is, from the weakest.
fn rank(look: Look) -> u8 {
    match look {
        Look::SpeedMastery | Look::MindMastery | Look::Armour => 2,
        Look::KnightSpeed | Look::KnightMind | Look::Shield => 1,
        _ => 0,
    }
}

fn is_speed(look: Look) -> bool {
    matches!(look, Look::Speed | Look::KnightSpeed | Look::SpeedMastery)
}

pub fn release(scene: &mut Scene<'_>, power: &Power) {
    let Some(index) = power.caster.or(power.target) else {
        return;
    };
    let at = scene.feet(index);
    let radius = power.radius();
    if radius > 0.0 && !power.is_alone {
        let middle = power.middle(scene, true);
        scene.ground(power, middle, radius);
    }
    if is_speed(power.look) {
        rush(scene, index, at, f32::from(rank(power.look)));
    }
}

/// A gust that goes out from someone, with lines of wind.
fn rush(scene: &mut Scene<'_>, index: usize, at: Vec3, rank: f32) {
    let chest = scene.chest(index);
    scene.bend(
        at + Vec3::Y * 0.9,
        [0.4, 1.7 + 0.5 * rank],
        0.45,
        0.03 + 0.006 * rank,
    );
    let count = 6 + 3 * rank as u32;
    for n in 0..count {
        let turn = n as f32 * TAU / count as f32 + scene.dice.between(0.0, 0.4);
        let way = Vec3::new(turn.cos(), 0.04, turn.sin());
        let from = at + Vec3::Y * scene.dice.between(0.15, 1.5);
        let speed = scene.dice.between(4.5, 7.0);
        let long = 0.8 + 0.25 * rank;
        let line = Strand {
            alpha: 0.6,
            white: [0.4, 0.3, 0.1, 0.0],
            jagged: None,
            ..Strand::lightning(FORCE_RIM, 0.05)
        };
        let Some(node) = scene.strand(line, from + way * 0.35, from + way * 0.4) else {
            return;
        };
        scene.drive(node, move |scene, age| {
            let out = 0.35 + speed * age;
            let near = (out - long).max(0.35);
            let width = 0.05 * (1.0 - age / 0.35);
            scene.stretch(node, from + way * near, from + way * (out + 0.01), width);
            age < 0.35
        });
    }
    let kick = Spray {
        spread: 60.0,
        speed: [1.2, 2.6],
        lift: -2.5,
        shape: round(0.3),
        ..dust(14 + 6 * rank as u32)
    };
    scene.throw(&kick, at + Vec3::Y * 0.05);
    let glints = Spray {
        shape: round(0.4),
        ..specks(10, FORCE_RIM)
    };
    scene.throw(&glints, at + Vec3::Y * 0.1);
    scene.flash_light(chest, FORCE_RIM, 1.0 + 0.2 * rank, 3.0, 0.4);
}

/// What stays with someone. Returns what they wear.
pub fn hold(scene: &mut Scene<'_>, power: &Power, index: usize, ends: &Ends) -> Vec<SkinId> {
    match power.look {
        look if is_speed(look) => hurry(scene, power, index, ends),
        Look::Valor | Look::KnightMind | Look::MindMastery => clear(scene, power, index, ends),
        Look::Aura | Look::Shield | Look::Armour => cover(scene, power, index, ends),
        _ => resist(scene, power, index),
    }
}

/// Afterimages of the hands, the head and the feet while they move, and streaks over the body.
fn hurry(scene: &mut Scene<'_>, power: &Power, index: usize, ends: &Ends) -> Vec<SkinId> {
    let rank = f32::from(rank(power.look));
    let seconds = 0.15 + 0.05 * rank;
    let color = FORCE_RIM.lerp(FORCE_DEEP, 0.3) * 1.2;
    for (spot, width, long) in [
        (Spot::Right, 0.045, 1.2),
        (Spot::Left, 0.035, 1.0),
        (Spot::Head, 0.035, 1.0),
        (Spot::Throat, 0.035, 1.0),
        (Spot::Hips, 0.06, 1.0),
        (Spot::Feet, 0.04, 1.3),
    ] {
        scene.after_image((index, spot), (color, width, seconds * long), ends);
    }
    let mut last = scene.feet(index);
    let mut far = 0.0;
    let over = ends.clone();
    scene.drive(None, move |scene, _| {
        if over.is_over() || !scene.is_here(index) {
            return false;
        }
        let at = scene.feet(index);
        let step = at - last;
        last = at;
        // A jump of the camera or a door is no stride.
        if step.length() > 1.5 || scene.seconds <= 0.0 {
            return true;
        }
        if step.length() / scene.seconds > 1.2 {
            far += step.length();
        }
        if far >= 0.9 {
            far = 0.0;
            let back = -step.normalize_or(Vec3::X);
            let puff = Spray {
                way: back + Vec3::Y * 0.7,
                spread: 30.0,
                speed: [0.6, 1.5],
                lift: -1.5,
                seconds: 0.45,
                ..dust(3)
            };
            scene.throw(&puff, at + Vec3::Y * 0.05);
        }
        true
    });
    let skin = Skin {
        motif: Motif::Streaks,
        strength: 0.8 + 0.15 * rank,
        creep: 1.2 + 0.4 * rank,
        level: 0.35 + 0.08 * rank,
        rim: 0.6,
        ..Skin::of(power.side)
    };
    let skin = scene.wear(index, skin, [0.2, 0.4], None);
    skin.into_iter().collect()
}

/// A ring that rises from the floor to the head and leaves a faint light behind.
fn clear(scene: &mut Scene<'_>, power: &Power, index: usize, ends: &Ends) -> Vec<SkinId> {
    let rank = rank(power.look);
    for (n, color) in [(0_u8, FORCE_CORE), (1, FORCE_RIM), (2, FORCE_CORE)] {
        let begun = scene.now;
        let behind = f32::from(n);
        let radius = 0.55 - 0.04 * behind;
        let ring = Ring {
            color: color * 1.4,
            alpha: 0.8 - 0.15 * behind,
            radius: [radius, radius],
            width: 0.07 - 0.015 * behind,
            grows: 0.01,
            seconds: 0.55,
            fades: 0.3,
            ..Ring::default()
        };
        scene.ring_with(ring, move |scene| {
            let age = ((scene.now - begun) / TICKS) as f32;
            let up = 2.4 * ease_out(age / 0.4, 2.0) - 0.35 * behind;
            let own = scene.is_here(index).then(|| scene.feet(index))?;
            Some(own + Vec3::Y * up.max(0.0))
        });
    }
    let feet = scene.feet(index);
    let rising = Spray {
        spread: 10.0,
        speed: [1.5, 3.0],
        streams: 0.4,
        shape: round(0.5),
        ..specks(12, FORCE_RIM)
    };
    scene.throw(&rising, feet);
    let over = Ends::default();
    let stop = over.clone();
    scene.after(0.8, move |_| stop.end());
    scene.whirl((1, FORCE_RIM, 0.06), (1.0, 1.3), 2.2, move |scene, _| {
        (!over.is_over() && scene.is_here(index)).then(|| (scene.feet(index), [0.4, 0.3]))
    });
    let is_light = power.side == Side::Light;
    let gold = if is_light { VALOR_GOLD } else { FORCE_RIM };
    if rank >= 2 {
        let over = ends.clone();
        let halo = Ring {
            color: gold,
            alpha: 0.5,
            radius: [0.5, 0.5],
            width: 0.03,
            grows: 0.3,
            seconds: 1e6,
            fades: 1e6,
            broken: 0.5,
            ..Ring::default()
        };
        scene.ring_with(halo, move |scene| {
            (!over.is_over() && scene.is_here(index)).then(|| scene.chest(index))
        });
    }
    if rank >= 1 {
        scene.trickle(index, Spot::Throat, 1.2, &[ends], move |scene, at| {
            let side = scene.to_eye(at).cross(Vec3::Y).normalize_or(Vec3::X);
            for side in [side, -side] {
                let motes = Spray {
                    spread: 15.0,
                    speed: [0.1, 0.25],
                    seconds: 1.3,
                    ..specks(2, gold)
                };
                scene.throw(&motes, at + side * 0.22);
            }
        });
    }
    let base = Skin {
        level: 0.25,
        flow: 0.5,
        rim: 1.4,
        torn: 0.45,
        ..Skin::of(power.side)
    };
    let mut skins: Vec<SkinId> = scene
        .wear(index, base, [0.5, 0.3], None)
        .into_iter()
        .collect();
    if is_light {
        let warm = Skin {
            tint: VALOR_GOLD,
            high: LIGHT_HEART,
            edge: LIGHT_HEART.extend(0.8),
            sharp: 3.5,
            level: 0.09,
            flow: 0.7,
            torn: 0.9,
            ..base
        };
        skins.extend(scene.wear(index, warm, [0.8, 0.3], None));
    }
    skins
}

/// A skin of streaming light over the whole body.
fn cover(scene: &mut Scene<'_>, power: &Power, index: usize, ends: &Ends) -> Vec<SkinId> {
    let rank = rank(power.look);
    let (level, off) = match rank {
        0 => (0.25, 0.013),
        1 => (0.3, 0.016),
        _ => (0.35, 0.02),
    };
    let heart = if power.side == Side::Universal {
        0.5
    } else {
        0.45
    };
    let skin = Skin {
        heart: power.side.accent().extend(heart),
        motif: Motif::Streaks,
        strength: 1.0,
        creep: 0.15,
        fill: 0.6,
        rim: 0.9,
        sharp: 2.0,
        level: level * 1.3,
        breath: 0.2,
        beats: 0.3,
        torn: 0.0,
        stands_off: off,
        covers: true,
        ..Skin::of(power.side)
    };
    if rank == 2 {
        let over = ends.clone();
        let ring = Ring {
            color: FORCE_CORE,
            alpha: 0.5,
            radius: [0.0, 0.7],
            width: 0.04,
            grows: 0.4,
            seconds: 1e6,
            fades: 1e6,
            paint: Paint::LaidRing,
            ..Ring::default()
        };
        scene.ring_with(ring, move |scene| {
            (!over.is_over() && scene.is_here(index)).then(|| scene.feet(index))
        });
    }
    let feet = scene.feet(index);
    let rising = Spray {
        spread: 10.0,
        speed: [0.8, 1.6],
        streams: 0.4,
        shape: round(0.5),
        ..specks(10, FORCE_RIM)
    };
    scene.throw(&rising, feet);
    if scene.is_ultra() {
        // A ring of motes round them that rises, or sinks for the dark side.
        let sinks = power.side.drift() < 0.0;
        let motes = Spray {
            way: if sinks { Vec3::NEG_Y } else { Vec3::Y },
            spread: 15.0,
            speed: [0.2, 0.45],
            lift: 0.0,
            seconds: 1.6,
            size: [0.03, 0.05],
            shape: round(0.7),
            ..specks(10, power.side.accent())
        };
        scene.throw(&motes, feet + Vec3::Y * if sinks { 0.8 } else { 0.05 });
    }
    scene
        .wear(index, skin, [0.3, 0.4], None)
        .into_iter()
        .collect()
}

/// A net of cells runs down the body, twice for the stronger ones, and leaves a faint light.
fn resist(scene: &mut Scene<'_>, power: &Power, index: usize) -> Vec<SkinId> {
    let twice = matches!(power.look, Look::ResistMore | Look::Immunity);
    let against_force = matches!(power.look, Look::ResistForce | Look::Immunity);
    let (line, strength, cells) = match power.look {
        Look::Immunity => (FORCE_CORE, 1.6, 10.0),
        Look::ResistForce => (FORCE_CORE, 1.6, 7.0),
        _ => (FORCE_RIM, 1.1, 7.0),
    };
    let net = Skin {
        tint: line,
        high: line,
        accent: power
            .side
            .accent()
            .extend(if against_force { 0.9 } else { 0.5 }),
        motif: Motif::Facets,
        strength,
        cells,
        rim: 0.3,
        torn: 0.0,
        stands_off: 0.03,
        rises: false,
        ..Skin::of(power.side)
    };
    let sweeps: &[f32] = if twice { &[0.0, 0.45] } else { &[0.0] };
    for wait in sweeps {
        scene.after(*wait, move |scene| {
            if scene.is_here(index) {
                scene.wear(index, net, [0.4, 0.3], Some(0.4));
            }
        });
    }
    let feet = scene.feet(index);
    let glints = Spray {
        shape: round(0.5),
        streams: 0.4,
        ..specks(12, line)
    };
    scene.throw(&glints, feet);
    let chest = scene.chest(index);
    scene.flash_light(chest, line, 0.9, 3.0, 0.4);
    let faint = Skin {
        tint: line,
        high: line,
        level: if twice { 0.15 } else { 0.1 },
        rim: 1.4,
        torn: 0.2,
        ..Skin::of(power.side)
    };
    let seconds = if twice { 1.2 } else { 0.8 };
    let skin = scene.wear(index, faint, [seconds, 0.3], None);
    skin.into_iter().collect()
}

/// Something did not get through: a ring on the side that it came from.
pub fn ripple(scene: &mut Scene<'_>, index: usize) {
    let s = scene.height(index) / 1.8;
    let turn = scene.dice.between(0.0, TAU);
    let way = Vec3::new(turn.cos(), 0.0, turn.sin());
    let at = scene.chest(index) + way * 0.3 * s;
    let ring = Ring {
        color: FORCE_RIM * 1.4,
        alpha: 0.8,
        radius: [0.0, 0.4],
        width: 0.05,
        grows: 0.3,
        seconds: 0.4,
        fades: 0.15,
        paint: Paint::RingFacing,
        ..Ring::default()
    };
    scene.ring(ring, at);
}
