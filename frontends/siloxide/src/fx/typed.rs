// SPDX-License-Identifier: GPL-3.0-or-later
//! What damage of each kind looks like where it is done.

use siloxide::prelude::*;

use super::bursts::{Ring, Sparks, Spray};
use super::kit::Paint;
use super::palette::{
    ACID, COLD, DARK_CRIMSON, DUST, ELECTRIC, FIRE, ION, LIGHT_HEART, SONIC, hex, shown,
};
use super::scene::{Scene, TICKS, lighter};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Element {
    Fire,
    Cold,
    Electrical,
    Ion,
    Sonic,
    Acid,
    DarkSide,
    LightSide,
}

impl Element {
    /// The first of the names of kinds of damage that has a look, as the core's constants have them.
    #[must_use]
    pub fn first(names: &[String]) -> Option<Self> {
        names.iter().find_map(|name| {
            Some(match name.to_lowercase().as_str() {
                "fire" => Self::Fire,
                "cold" => Self::Cold,
                "electrical" => Self::Electrical,
                "ion" => Self::Ion,
                "sonic" => Self::Sonic,
                "acid" => Self::Acid,
                "dark_side" => Self::DarkSide,
                "light_side" => Self::LightSide,
                _ => return None,
            })
        })
    }

    /// The colour of its numbers.
    #[must_use]
    pub fn tint(self) -> Vec3 {
        match self {
            Self::Fire => shown(1.0, 0.42, 0.1),
            Self::Cold => shown(0.55, 0.82, 1.0),
            Self::Electrical => shown(0.7, 0.85, 1.0),
            Self::Ion => shown(0.2, 0.95, 0.95),
            Self::Sonic => shown(0.75, 0.6, 1.0),
            Self::Acid => shown(0.6, 0.9, 0.2),
            Self::DarkSide => shown(0.6, 0.04, 0.07),
            Self::LightSide => shown(1.0, 0.88, 0.5),
        }
    }
}

const HIT: f32 = 18.0 / TICKS as f32;

/// A ring that faces the camera.
fn facing(color: Vec3, to: f32, seconds: f32, alpha: f32, width: f32) -> Ring {
    Ring {
        color,
        alpha,
        radius: [0.05, to],
        width,
        grows: seconds,
        seconds,
        fades: 0.0,
        paint: Paint::RingFacing,
        ..Ring::default()
    }
}

/// Show damage of a kind at a place on a body, or of none in particular.
pub fn show(scene: &mut Scene<'_>, element: Option<Element>, point: Vec3) {
    let at = point + scene.to_eye(point) * 0.3;
    let warm = shown(1.0, 0.95, 0.85);
    let flash = |scene: &mut Scene<'_>, color: Vec3, size: f32, energy: f32| {
        scene.star(
            at,
            size * 2.2,
            color.lerp(warm, 0.4),
            energy,
            8.0 / TICKS as f32,
        );
    };
    match element {
        None => {
            let look = (hex(0xDD_E4_FF), 0.7, 18.0);
            scene.burst(point, Vec3::ZERO, look, Some((Sparks::HIT, None)));
            scene.bend(at, [0.12, 0.3], 0.15, 0.02);
        }
        Some(Element::Fire) => {
            flash(scene, FIRE, 1.0, 2.6);
            let embers = Spray {
                spread: 60.0,
                speed: [0.5, 1.3],
                lift: 1.5,
                seconds: 0.55,
                size: [0.025, 0.05],
                color: lighter(FIRE, 0.15) * 2.0,
                paint: Paint::Mote,
                damping: 1.0,
                ..Spray::default()
            };
            scene.throw(&embers, at);
            scene.bend(at + Vec3::Y * 0.2, [0.15, 0.4], 0.15, 0.015);
        }
        Some(Element::Cold) => {
            flash(scene, COLD, 0.8, 2.6);
            let mist = Spray {
                count: 4,
                speed: [0.2, 0.8],
                seconds: HIT * 1.6,
                size: [0.3, 0.4],
                grows: 1.6,
                color: shown(0.85, 0.95, 1.0),
                alpha: 0.45,
                ..Spray::default()
            };
            scene.throw(&mist, at);
            let splinters = Spray {
                count: 6,
                spread: 80.0,
                speed: [1.0, 2.3],
                lift: -6.0,
                seconds: HIT * 1.8,
                size: [0.06, 0.09],
                color: lighter(COLD, 0.4),
                paint: Paint::Chip,
                ..Spray::default()
            };
            scene.throw(&splinters, at);
        }
        Some(Element::Electrical) => {
            flash(scene, ELECTRIC, 1.0, 2.6);
            scene.arcs(at, ELECTRIC, 3, 0.12, [0.35, 0.6]);
        }
        Some(Element::Ion) => {
            flash(scene, ION, 0.8, 2.6);
            scene.ring(facing(ION, 0.4, 0.4, 0.9, 0.03), at);
            scene.arcs(at, ION, 2, 0.4, [0.3, 0.5]);
        }
        Some(Element::Sonic) => {
            flash(scene, SONIC, 0.5, 1.2);
            scene.ring(facing(SONIC, 0.5, 0.2, 0.7, 0.04), at);
            scene.ring(facing(SONIC, 0.62, 0.3, 0.3, 0.03), at);
            scene.after(0.05, move |scene| {
                scene.ring(facing(SONIC, 0.8, 0.3, 0.25, 0.03), at);
            });
            scene.bend(at, [0.1, 0.5], 0.2, 0.03);
            let dust = Spray {
                count: 6,
                spread: 160.0,
                speed: [0.3, 0.9],
                lift: -1.0,
                seconds: 0.5,
                size: [0.06, 0.12],
                color: DUST,
                ..Spray::default()
            };
            scene.throw(&dust, point);
        }
        Some(Element::Acid) => {
            flash(scene, ACID, 0.7, 2.6);
            let drops = Spray {
                count: 7,
                spread: 80.0,
                speed: [0.8, 2.0],
                lift: -5.0,
                seconds: HIT * 1.4,
                size: [0.06, 0.09],
                color: ACID,
                paint: Paint::Mote,
                ..Spray::default()
            };
            scene.throw(&drops, at);
            let fumes = Spray {
                count: 4,
                spread: 40.0,
                speed: [0.4, 0.6],
                seconds: 0.6,
                size: [0.1, 0.18],
                grows: 1.5,
                color: ACID.lerp(Vec3::ONE, 0.4),
                alpha: 0.6,
                ..Spray::default()
            };
            scene.throw(&fumes, at);
        }
        Some(Element::DarkSide) => {
            let look = (DARK_CRIMSON * 1.2, 1.0, 18.0);
            scene.burst(point, Vec3::ZERO, look, Some((Sparks::HIT, None)));
            let black = Spray {
                count: 3,
                spread: 90.0,
                speed: [0.4, 1.2],
                seconds: 0.35,
                size: [0.18, 0.32],
                color: Vec3::new(0.012, 0.0, 0.012),
                alpha: 0.8,
                damping: 3.0,
                ..Spray::default()
            };
            scene.throw(&black, at);
            scene.ink(at, 3, 1.0);
        }
        Some(Element::LightSide) => {
            flash(scene, LIGHT_HEART, 1.0, 2.6);
            scene.ring(facing(LIGHT_HEART, 0.5, 0.4, 0.5, 0.08), at);
            let motes = Spray {
                count: 5,
                spread: 120.0,
                speed: [0.2, 0.6],
                lift: 0.8,
                seconds: 0.6,
                size: [0.03, 0.05],
                color: LIGHT_HEART * 2.0,
                paint: Paint::Mote,
                ..Spray::default()
            };
            scene.throw(&motes, at);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_kind_with_a_look_counts() {
        let names = |names: &[&str]| {
            names
                .iter()
                .map(|name| (*name).to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            Element::first(&names(&["UNIVERSAL", "ION", "FIRE"])),
            Some(Element::Ion)
        );
        assert_eq!(
            Element::first(&names(&["DARK_SIDE"])),
            Some(Element::DarkSide)
        );
        assert_eq!(Element::first(&names(&["ENERGY", "BLASTER"])), None);
    }
}
