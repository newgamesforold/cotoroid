// SPDX-License-Identifier: GPL-3.0-or-later
//! A lightsaber that is thrown: it leaves the hand, reaches its target when the power takes effect, goes on to others, and
//! comes back.

use std::f32::consts::{PI, TAU};

use siloxide::asset::Transform;
use siloxide::prelude::*;

use super::Power;
use super::parts::{Spot, specks};
use crate::fx::bursts::{Sparks, Spray};
use crate::fx::palette::{FORCE_CORE, shown};
use crate::fx::scene::{Scene, lighter, put};
use crate::fx::strands::{Strand, bend_at};

/// How many times a second it turns.
const TURNS: f32 = 2.5;
/// How fast it goes from one to the next, in metres a second, and the shortest and longest time for that.
const HOPS: f32 = 12.0;
const HOP: [f32; 2] = [0.12, 0.35];
/// Half the length of the blade.
const HALF: f32 = 0.55;
/// It leaves the hand once so much of the time before the hit has gone.
const LEAVES: f32 = 0.7;

/// Under this height over the floor, in metres, the blade strikes sparks off it, at most this often, in seconds.
const GRAZES: f32 = 0.3;
const SPARKS: f32 = 0.12;

/// Whether the blade is low enough to strike the floor.
fn grazes(blade: f32, floor: f32) -> bool {
    blade - floor < GRAZES
}

/// It has to reach some others too.
pub fn chain(power: &Power, more: &[usize]) {
    for index in more {
        queue(power, *index);
    }
}

pub fn queue(power: &Power, index: usize) {
    let mut queue = power.queue.borrow_mut();
    if !queue.contains(&index) && power.target != Some(index) && power.caster != Some(index) {
        queue.push_back(index);
    }
}

/// One way of the blade.
enum Leg {
    Out,
    Hop(usize),
    Wait,
    Back { ahead: Vec3 },
}

pub fn throw(scene: &mut Scene<'_>, power: &Power) {
    let Some(caster) = power.caster else { return };
    let own = power.clone();
    scene.after(power.gather * LEAVES, move |scene| {
        if !own.over.is_over() && scene.is_here(caster) {
            leave(scene, &own, caster);
        }
    });
}

fn leave(scene: &mut Scene<'_>, power: &Power, caster: usize) {
    let part = |scene: &Scene<'_>| {
        let member = scene.member(caster)?;
        Some(member.hands[0].as_ref()?.node)
    };
    let weapon = part(scene);
    let color = scene.blade_color(caster).unwrap_or(shown(0.3, 0.55, 1.0));
    let hand = scene.spot(caster, Spot::Right);
    let blade = Strand {
        alpha: 1.0,
        white: [0.75, 0.3, 0.1, 0.0],
        jagged: None,
        ..Strand::lightning(color, 0.13)
    };
    let Some(node) = scene.strand(blade, hand, hand + Vec3::X * 0.1) else {
        return;
    };
    let glow = Strand {
        alpha: 0.35,
        white: [0.1, 0.3, 0.1, 0.0],
        width: 0.4,
        ..blade
    };
    let glow = scene.strand(glow, hand, hand + Vec3::X * 0.1);
    let tether = Strand {
        alpha: 0.25,
        white: [0.1, 0.3, 0.1, 0.0],
        width: 0.02,
        ..Strand::lightning(FORCE_CORE, 0.02)
    };
    let tether = scene.strand(
        Strand {
            jagged: None,
            ..tether
        },
        hand,
        hand + Vec3::X * 0.1,
    );
    let lamp = scene.lamp(scene.root, hand, lighter(color, 0.2), 1.2, 3.0);
    if let Some(weapon) = weapon {
        scene.tree.set_visible(weapon, false);
        scene.thrown.insert(caster);
    }
    let side = move |scene: &mut Scene<'_>, to: Vec3| {
        let way = (to - scene.spot(caster, Spot::Right)).with_y(0.0);
        way.cross(Vec3::Y).normalize_or(Vec3::X)
    };
    let power = power.clone();
    let flight = (power.gather * (1.0 - LEAVES)).max(0.08);
    let (mut leg, mut since, mut from) = (Leg::Out, 0.0, hand);
    let mut takes = flight;
    let mut at = hand;
    let mut last = hand;
    let mut let_go = None;
    let mut spark = 0.0;
    scene.drive(node, move |scene, age| {
        let t = ((age - since) / takes).clamp(0.0, 1.0);
        let is_here = scene.is_here(caster);
        let home = if is_here {
            scene.spot(caster, Spot::Right)
        } else {
            at
        };
        if power.released.is_over() {
            let_go.get_or_insert(age);
        }
        let ease = 1.0 - (1.0 - t) * (1.0 - t);
        at = match leg {
            Leg::Out => {
                let to = power.goal(scene);
                from.lerp(to, ease) + side(scene, to) * 0.5 * (PI * t).sin()
            }
            Leg::Hop(index) => {
                let to = scene.chest(index);
                from.lerp(to, ease) + side(scene, to) * 0.25 * (PI * t).sin()
            }
            Leg::Wait => at,
            Leg::Back { ahead } => {
                // It swings round behind the last one before it comes back.
                let wide = side(scene, from) * 1.6;
                let back = from.lerp(home, 0.6) + wide;
                bend_at(
                    t * (1.6 - 0.6 * t),
                    [from, from + ahead * 2.2 + wide, back, home],
                )
            }
        };
        let is_over =
            !is_here || power.over.is_over() || t >= 1.0 && matches!(leg, Leg::Back { .. });
        if is_over {
            for node in [glow, tether, Some(lamp)].into_iter().flatten() {
                scene.tree.free(node);
            }
            scene.thrown.remove(&caster);
            // The weapon can be another one by now, but the hand is never left empty.
            let now = scene
                .member(caster)
                .and_then(|member| Some(member.hands[0].as_ref()?.node));
            for weapon in [weapon, now].into_iter().flatten() {
                scene.tree.set_visible(weapon, true);
            }
            return false;
        }
        let turn = age * TURNS * TAU;
        let along = Vec3::new(turn.cos(), 0.12 * (turn * 0.5).sin(), turn.sin()) * HALF;
        scene.stretch(node, at - along, at + along, 0.13);
        if let Some(glow) = glow {
            scene.stretch(glow, at - along, at + along, 0.4);
        }
        if let Some(tether) = tether {
            scene.stretch(tether, home, at + Vec3::Y * 0.01, 0.02);
        }
        put(scene.tree, lamp, Transform::at(at));
        if scene.is_ultra() && scene.seconds > 0.0 && age >= spark {
            let floor = scene.feet(caster).y;
            if grazes(at.y, floor) {
                spark = age + SPARKS;
                let struck = Spray {
                    spread: 70.0,
                    speed: [1.0, 2.5],
                    lift: -7.0,
                    seconds: 0.25,
                    size: [0.01, 0.025],
                    ..specks(4, color)
                };
                scene.throw(&struck, Vec3::new(at.x, floor + 0.02, at.z));
            }
        }
        if t < 1.0 && !matches!(leg, Leg::Wait) {
            last = at;
            return true;
        }
        if matches!(leg, Leg::Out | Leg::Hop(_)) {
            let came = (at - last).normalize_or(Vec3::X);
            if matches!(leg, Leg::Hop(_)) || power.target.is_some() {
                scene.sparks(Sparks::HIT, at, -came, lighter(color, 0.3) * 1.6);
                scene.star(at, 0.6, color, 1.6, 0.15);
            }
            from = at;
            leg = Leg::Wait;
        }
        let Some(let_go) = let_go else { return true };
        let next = power.queue.borrow_mut().pop_front();
        if let Some(index) = next.filter(|index| scene.is_here(*index)) {
            let far = at.distance(scene.chest(index));
            takes = (far / HOPS).clamp(HOP[0], HOP[1]);
            (since, from, leg) = (age, at, Leg::Hop(index));
            return true;
        }
        // The others are only known a moment after the first.
        if age - let_go > 0.05 {
            let ahead = (at - home).with_y(0.0).normalize_or(Vec3::X);
            takes = (power.arm - (age - let_go)).max(0.3);
            (since, from, leg) = (age, at, Leg::Back { ahead });
        }
        true
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_low_blade_strikes_the_floor() {
        assert!(grazes(1.2, 1.0) && grazes(0.29, 0.0));
        assert!(!grazes(1.0, 0.0));
    }
}
