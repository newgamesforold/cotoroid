// SPDX-License-Identifier: GPL-3.0-or-later
//! What someone who is stunned, poisoned, asleep or the like looks like, for as long as it lasts.

use std::collections::BTreeMap;
use std::f32::consts::TAU;

use cotoroid_frontend::stepper::status_looks::StatusLook;
use cotoroid_protocol::CoreEvent;
use glam::Vec4;
use siloxide::asset::{Emitter, EmitterShape, Gradient, Param, Transform};
use siloxide::prelude::*;
use siloxide::world::Effect;

use super::bursts::Spray;
use super::kit::{Paint, Shape, Values, sized};
use super::marks::{Mark, Stain};
use super::palette::{
    DARK_INK, DUST, FORCE_CORE, FORCE_RIM, HASTE_AMBER, MIND_DARK, POISON_BILE, SLOW_EDGE,
    SLOW_SLATE, STASIS_ICE, STUN_WHITE, VALOR_GOLD, WEAK_RED, hex, shown,
};
use super::scene::{Ends, Scene, put, smooth};
use super::skins::{Motif, Skin, SkinId, Zone};
use super::strands::Strand;

/// No one shows more than so many at once.
const EACH: usize = 2;
/// How long one takes to come and to go, in seconds.
const COMES: f32 = 0.3;
const GOES: f32 = 0.4;

/// Where small things float round someone.
#[derive(Debug, Clone, Copy, PartialEq)]
enum At {
    Head,
    Throat,
    Chest,
    Middle,
    Feet,
    Hands,
}

/// Small things that float round someone.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Motes {
    count: u32,
    at: At,
    /// Half the size of the box that they come from, or the radius of a ring as its X with nothing else.
    space: Vec3,
    way: Vec3,
    speed: f32,
    spread: f32,
    lift: f32,
    around: f32,
    size: f32,
    seconds: f32,
    color: Vec3,
    paint: Paint,
}

const NO_MOTES: Motes = Motes {
    count: 0,
    at: At::Middle,
    space: Vec3::splat(0.2),
    way: Vec3::Y,
    speed: 0.22,
    spread: 12.0,
    lift: 0.0,
    around: 0.0,
    size: 0.06,
    seconds: 2.2,
    color: Vec3::ONE,
    paint: Paint::Mote,
};

/// What only one condition has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Extra {
    None,
    /// Frost on the floor, and splinters at the end.
    Ice,
    /// Three lights that circle over the head.
    Circling,
    /// Threads that hold the feet, in a puddle.
    Snare,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Style {
    skin: Skin,
    motes: Motes,
    extra: Extra,
    /// It lights up when damage is done to someone who has it.
    beats: bool,
    /// It lights up once more at its end.
    flares: bool,
}

/// Make someone look poisoned: green veins from the chest down, and drops that fall until `ends`. Whoever asks for it takes
/// the skin off again. It stands `stands_off` metres out, so that it can lie over another one.
pub(super) fn poisoned(
    scene: &mut Scene<'_>,
    index: usize,
    stands_off: f32,
    times: [f32; 2],
    ends: &Ends,
) -> Option<SkinId> {
    let style = style(StatusLook::Poison);
    float(scene, index, style.motes, None, ends);
    let skin = Skin {
        stands_off,
        ..style.skin
    };
    scene.wear(index, skin, times, None)
}

/// How a condition looks.
fn style(look: StatusLook) -> Style {
    let skin = |color: Vec3, level: f32, breath: f32, beats: f32| Skin {
        tint: color,
        high: color,
        edge: Vec4::ZERO,
        accent: Vec4::ZERO,
        torn: 0.0,
        rises: false,
        rim: 1.7,
        level,
        breath,
        beats,
        stands_off: 0.012,
        ..Skin::default()
    };
    let motes = |count: u32, at: At, color: Vec3| Motes {
        count,
        at,
        color,
        ..NO_MOTES
    };
    let plain = |skin: Skin, motes: Motes| Style {
        skin,
        motes,
        extra: Extra::None,
        beats: false,
        flares: false,
    };
    match look {
        StatusLook::Stasis => Style {
            extra: Extra::Ice,
            ..plain(
                Skin {
                    heart: shown(0.85, 0.95, 1.0).extend(0.25),
                    motif: Motif::Facets,
                    strength: 0.9,
                    fill: 0.35,
                    stands_off: 0.02,
                    covers: true,
                    ..skin(STASIS_ICE, 0.75, 0.1, 0.1)
                },
                Motes {
                    space: Vec3::new(0.3, 0.75, 0.3),
                    speed: 0.02,
                    spread: 180.0,
                    size: 0.03,
                    seconds: 1.6,
                    ..motes(8, At::Middle, STASIS_ICE)
                },
            )
        },
        StatusLook::Stun => plain(
            Skin {
                motif: Motif::Rings,
                strength: 1.1,
                rim: 1.2,
                ..skin(STUN_WHITE, 0.9, 0.15, 2.0)
            },
            // Sparks jump from the hands.
            Motes {
                space: Vec3::splat(0.03),
                speed: 1.6,
                spread: 180.0,
                lift: -4.0,
                size: 0.03,
                seconds: 0.3,
                ..motes(3, At::Hands, STUN_WHITE)
            },
        ),
        StatusLook::Sleep => Style {
            flares: true,
            ..plain(
                Skin {
                    motif: Motif::Waves,
                    strength: 0.5,
                    creep: -0.05,
                    zone: Zone::HeadAndChest,
                    ..skin(hex(0xB3_99_FF), 0.7, 0.8, 0.25)
                },
                Motes {
                    space: Vec3::new(0.08, 0.05, 0.08),
                    speed: 0.18,
                    spread: 20.0,
                    size: 0.07,
                    seconds: 3.0,
                    ..motes(3, At::Head, hex(0xB3_99_FF))
                },
            )
        },
        StatusLook::ForceHeld => Style {
            beats: true,
            ..plain(
                Skin {
                    edge: FORCE_RIM.extend(0.5),
                    motif: Motif::Band,
                    strength: 1.1,
                    stands_off: 0.04,
                    ..skin(FORCE_CORE, 0.9, 0.1, 0.5)
                },
                Motes {
                    space: Vec3::new(0.42, 0.0, 0.0),
                    speed: 0.1,
                    spread: 5.0,
                    around: 1.2,
                    size: 0.03,
                    seconds: 2.0,
                    paint: Paint::Puff,
                    ..motes(6, At::Chest, DUST)
                },
            )
        },
        StatusLook::Fear => plain(
            Skin {
                motif: Motif::Streaks,
                strength: 0.8,
                creep: -0.35,
                ink: DARK_INK.extend(0.8),
                threads: false,
                zone: Zone::HeadAndShoulders,
                ..skin(MIND_DARK, 1.0, 0.35, 1.8)
            },
            Motes {
                space: Vec3::new(0.22, 0.05, 0.12),
                way: Vec3::NEG_Y,
                speed: 0.15,
                spread: 20.0,
                lift: -1.2,
                size: 0.05,
                seconds: 1.2,
                ..motes(4, At::Throat, MIND_DARK)
            },
        ),
        StatusLook::Confused => Style {
            extra: Extra::Circling,
            ..plain(
                Skin {
                    motif: Motif::Veins,
                    strength: 0.3,
                    creep: -0.12,
                    zone: Zone::Head,
                    rises: true,
                    ..skin(hex(0xFF_D9_4D), 0.5, 0.3, 0.9)
                },
                NO_MOTES,
            )
        },
        StatusLook::Poison => Style {
            beats: true,
            ..plain(
                Skin {
                    motif: Motif::Veins,
                    strength: 0.7,
                    creep: -0.18,
                    ink: shown(0.05, 0.09, 0.02).extend(0.55),
                    threads: true,
                    zone: Zone::ChestAndBelow,
                    ..skin(POISON_BILE, 1.3, 0.25, 0.6)
                },
                Motes {
                    space: Vec3::new(0.2, 0.3, 0.15),
                    speed: 0.04,
                    spread: 180.0,
                    lift: -1.6,
                    size: 0.03,
                    seconds: 1.0,
                    ..motes(8, At::Chest, POISON_BILE)
                },
            )
        },
        StatusLook::Rooted => Style {
            extra: Extra::Snare,
            ..plain(
                Skin {
                    motif: Motif::Veins,
                    strength: 0.8,
                    creep: 0.05,
                    zone: Zone::Legs,
                    rises: true,
                    ..skin(shown(0.6, 0.75, 0.3), 0.9, 0.2, 0.4)
                },
                NO_MOTES,
            )
        },
        StatusLook::Slow => plain(
            Skin {
                edge: SLOW_EDGE.extend(0.8),
                motif: Motif::Waves,
                strength: 0.6,
                creep: -0.12,
                ..skin(SLOW_SLATE, 1.0, 0.3, 0.3)
            },
            Motes {
                space: Vec3::splat(0.28),
                speed: 0.03,
                lift: -0.5,
                size: 0.045,
                seconds: 2.2,
                ..motes(6, At::Head, SLOW_SLATE)
            },
        ),
        StatusLook::Haste => plain(
            Skin {
                motif: Motif::Waves,
                strength: 0.6,
                creep: 0.6,
                rises: true,
                ..skin(HASTE_AMBER, 0.9, 0.2, 1.6)
            },
            Motes {
                space: Vec3::new(0.22, 0.3, 0.22),
                speed: 1.2,
                spread: 6.0,
                size: 0.03,
                seconds: 0.8,
                ..motes(8, At::Feet, HASTE_AMBER)
            },
        ),
        StatusLook::Static => plain(
            Skin {
                motif: Motif::Static,
                strength: 0.9,
                jumps: 12.0,
                zone: Zone::Head,
                ..skin(shown(0.85, 0.85, 0.9), 1.0, 0.2, 1.0)
            },
            Motes {
                space: Vec3::new(0.26, 0.0, 0.0),
                speed: 0.0,
                around: 0.8,
                size: 0.035,
                seconds: 0.45,
                ..motes(8, At::Head, shown(0.85, 0.85, 0.9))
            },
        ),
        StatusLook::Weakened => plain(
            Skin {
                motif: Motif::Veins,
                strength: 0.3,
                creep: -0.12,
                ..skin(WEAK_RED, 0.5, 0.2, 0.5)
            },
            NO_MOTES,
        ),
        StatusLook::Strengthened => plain(
            Skin {
                motif: Motif::Veins,
                strength: 0.3,
                creep: 0.15,
                rises: true,
                ..skin(VALOR_GOLD, 0.5, 0.2, 0.5)
            },
            NO_MOTES,
        ),
    }
}

#[derive(Debug)]
struct Shown {
    skin: Option<SkinId>,
    ends: Ends,
}

/// The conditions that are shown, by who has them.
#[derive(Debug, Default)]
pub struct Conditions {
    shown: BTreeMap<(usize, u8), Shown>,
}

impl Conditions {
    /// Someone who is hurt while something holds them flinches in it.
    pub fn see(&mut self, scene: &mut Scene<'_>, events: &[CoreEvent]) {
        for event in events {
            if let CoreEvent::Damaged { target, .. } = event
                && let Some(index) = scene.index(*target)
            {
                self.hurt(scene, index);
            }
        }
    }

    pub fn forget(&mut self) {
        self.shown.clear();
    }

    #[must_use]
    pub fn count(&self) -> usize {
        self.shown.len()
    }

    /// Someone was hurt.
    pub fn hurt(&mut self, scene: &mut Scene<'_>, index: usize) {
        for ((who, look), shown) in &self.shown {
            if *who == index
                && ALL
                    .get(usize::from(*look))
                    .is_some_and(|look| style(*look).beats)
                && let Some(skin) = shown.skin
            {
                scene.flare(skin);
            }
        }
    }

    /// Show the conditions that there are now, except those for which something else is shown. With `is_shown` off the
    /// player wants none of them.
    pub fn advance(
        &mut self,
        scene: &mut Scene<'_>,
        is_shown: bool,
        is_replaced: impl Fn(usize, StatusLook) -> bool,
    ) {
        let mut wanted: Vec<(usize, u8)> = Vec::new();
        let looks = if is_shown {
            scene.play.stepper.status_looks()
        } else {
            Vec::new()
        };
        for now in looks {
            let has = wanted
                .iter()
                .filter(|(index, _)| *index == now.index)
                .count();
            let is_there = scene
                .member(now.index)
                .is_some_and(|member| member.body.is_some());
            if has < EACH && is_there && !is_replaced(now.index, now.look) {
                wanted.push((now.index, number(now.look)));
            }
        }
        self.shown.retain(|key, shown| {
            let stays = wanted.contains(key);
            if !stays {
                let look = ALL.get(usize::from(key.1)).copied();
                if let Some(skin) = shown.skin {
                    if look.is_some_and(|look| style(look).flares) {
                        scene.flare(skin);
                    }
                    scene.take_off(skin, GOES);
                }
                shown.ends.end();
            }
            stays
        });
        for key in wanted {
            if self.shown.contains_key(&key) {
                continue;
            }
            let Some(look) = ALL.get(usize::from(key.1)) else {
                continue;
            };
            let style = style(*look);
            let skin = scene.wear(key.0, style.skin, [COMES, GOES], None);
            let ends = Ends::default();
            if style.motes.count > 0 {
                if style.motes.at == At::Hands {
                    for hand in [&["rhand"], &["lhand"]] {
                        float(scene, key.0, style.motes, Some(hand), &ends);
                    }
                } else {
                    float(scene, key.0, style.motes, None, &ends);
                }
            }
            match style.extra {
                Extra::None => {}
                Extra::Ice => freeze(scene, key.0, &ends),
                Extra::Circling => circle(scene, key.0, style.skin.tint, &ends),
                Extra::Snare => snare(scene, key.0, style.skin.tint, &ends),
            }
            self.shown.insert(key, Shown { skin, ends });
        }
    }
}

const ALL: [StatusLook; 13] = [
    StatusLook::Stasis,
    StatusLook::Stun,
    StatusLook::Sleep,
    StatusLook::ForceHeld,
    StatusLook::Fear,
    StatusLook::Confused,
    StatusLook::Poison,
    StatusLook::Rooted,
    StatusLook::Slow,
    StatusLook::Haste,
    StatusLook::Static,
    StatusLook::Weakened,
    StatusLook::Strengthened,
];

fn number(look: StatusLook) -> u8 {
    let place = ALL.iter().position(|one| *one == look);
    place.unwrap_or_default() as u8
}

/// Let small things float round someone until `ends`.
fn float(
    scene: &mut Scene<'_>,
    index: usize,
    motes: Motes,
    hand: Option<&'static [&'static str]>,
    ends: &Ends,
) {
    let is_ring = motes.space.y == 0.0;
    let shape = if is_ring {
        let radius = motes.space.x;
        EmitterShape::Ring {
            axis: Vec3::Y,
            height: 0.05,
            radius,
            inner_radius: radius * 0.85,
        }
    } else {
        EmitterShape::Box {
            extents: motes.space,
        }
    };
    let bright = |alpha: f32| motes.color.extend(alpha);
    // Half as many again where all is shown.
    let amount = if scene.is_ultra() {
        motes.count * 3 / 2
    } else {
        motes.count
    };
    let emitter = Emitter {
        amount,
        lifetime: motes.seconds,
        lifetime_randomness: 0.5,
        shape,
        direction: motes.way,
        spread: motes.spread,
        velocity: motes.speed * 0.6..=motes.speed,
        gravity: Vec3::Y * motes.lift,
        damping: Param::new(0.05, 0.15),
        radial_acceleration: Param::new(-motes.around * 0.5, -motes.around * 0.5),
        tangential_acceleration: Param::new(motes.around, motes.around),
        scale: Param::new(motes.size * 0.6, motes.size),
        color_ramp: Some(Gradient::new([
            (0.0, bright(0.0)),
            (0.2, bright(0.75)),
            (0.7, bright(0.35)),
            (1.0, bright(0.0)),
        ])),
        ..Emitter::default()
    };
    let Some(part) = scene.particles(emitter, motes.paint) else {
        return;
    };
    let node = scene.effect(Effect::new([part]), Transform::default());
    let ends = ends.clone();
    let place = move |scene: &mut Scene<'_>| {
        let at = if let Some(hand) = hand {
            scene.hand(index, hand)
        } else {
            let (height, head) = scene.stature(index);
            let up = match motes.at {
                At::Head => head + 0.05,
                At::Throat => head - 0.12 * height,
                At::Chest | At::Hands => head - 0.25 * height,
                At::Middle => 0.5 * height,
                At::Feet => 0.05,
            };
            scene.feet(index) + Vec3::Y * up
        };
        put(scene.tree, node, Transform::at(at));
    };
    place(scene);
    scene.drive(None, move |scene, _| {
        place(scene);
        if ends.is_over() || !scene.is_here(index) {
            // Those that are in the air go out by themselves.
            scene.tree.end_effect(node, GOES);
            return false;
        }
        true
    });
}

fn freeze(scene: &mut Scene<'_>, index: usize, ends: &Ends) {
    let mark = Mark {
        stain: Stain::Frost,
        color: STASIS_ICE,
        alpha: 0.4,
        size: Vec3::new(1.2, 0.35, 1.2),
        seconds: f32::INFINITY,
        fades: GOES,
        comes: COMES,
    };
    let floor = scene.floor_mark(index, mark);
    let ends = ends.clone();
    scene.drive(None, move |scene, _| {
        if !ends.is_over() && scene.is_here(index) {
            return true;
        }
        if let Some(floor) = floor {
            scene.marks.fade(floor);
        }
        shatter(scene, index);
        false
    });
}

/// The ice on someone bursts.
pub fn shatter(scene: &mut Scene<'_>, index: usize) {
    let (height, _) = scene.stature(index);
    let s = height / 1.8;
    let splinters = Spray {
        count: 30,
        speed: [0.1, 0.9],
        lift: -9.8,
        seconds: 0.55,
        size: [0.025, 0.05],
        color: STASIS_ICE * 1.5,
        paint: Paint::Chip,
        shape: EmitterShape::Box {
            extents: Vec3::new(0.25 * s, 0.45 * height, 0.25 * s),
        },
        ..Spray::default()
    };
    let at = scene.feet(index) + Vec3::Y * height * 0.5;
    scene.throw(&splinters, at);
}

fn circle(scene: &mut Scene<'_>, index: usize, color: Vec3, ends: &Ends) {
    for n in 0..3 {
        let ends = ends.clone();
        let mut gone = 0.0_f32;
        scene.shown(
            Shape::Square,
            Paint::Star,
            sized(Vec3::ZERO, 0.16),
            move |scene, age, own| {
                if ends.is_over() || !scene.is_here(index) {
                    gone += scene.seconds / GOES;
                }
                if gone >= 1.0 {
                    return None;
                }
                let turn = age * 1.6 * TAU + n as f32 * TAU / 3.0;
                let tilt = 0.35 * (age * TAU * 0.7).sin();
                let round = Quat::from_rotation_x(tilt)
                    * Vec3::new(turn.cos() * 0.28, 0.0, turn.sin() * 0.28);
                let head = scene.stature(index).1;
                own.translation = scene.feet(index) + Vec3::Y * (head + 0.1) + round;
                let there = smooth(0.0, COMES, age) * (1.0 - gone);
                Some(Values {
                    color: color.extend(there),
                    ..Values::new(color, [0.1, 0.0, 4.0, 1.6])
                })
            },
        );
    }
}

fn snare(scene: &mut Scene<'_>, index: usize, color: Vec3, ends: &Ends) {
    let mark = Mark {
        stain: Stain::Blot,
        color,
        alpha: 0.5,
        size: Vec3::new(0.9, 0.35, 0.9),
        seconds: f32::INFINITY,
        fades: GOES,
        comes: COMES,
    };
    let floor = scene.floor_mark(index, mark);
    let thread = Strand {
        color,
        alpha: 0.85,
        white: [0.0, 0.8, 0.0, 0.0],
        width: 0.045,
        jagged: Some([0.12, 0.0]),
        is_dark: false,
    };
    let count = 5;
    let threads: Vec<_> = (0..count)
        .filter_map(|_| scene.strand(thread, Vec3::ZERO, Vec3::Y))
        .collect();
    let ends = ends.clone();
    let mut there = 0.0_f32;
    scene.drive(None, move |scene, age| {
        let goes = ends.is_over() || !scene.is_here(index);
        let step = scene.seconds / if goes { -GOES } else { COMES };
        there = (there + step).clamp(0.0, 1.0);
        let height = scene.stature(index).0 * 0.275 * there;
        let feet = scene.feet(index);
        for (n, thread) in threads.iter().enumerate() {
            let turn = TAU * n as f32 / count as f32 + 0.4;
            let from = feet + Vec3::new(turn.cos(), 0.0, turn.sin()) * 0.22;
            let sway = age * TAU * 0.3 + n as f32;
            let lean = Vec3::new(sway.sin(), 0.0, (sway * 1.7).cos()) * 0.12 * height;
            scene.stretch(
                *thread,
                from,
                from + Vec3::Y * height + lean,
                thread_width(there),
            );
        }
        if goes && there <= 0.0 {
            for thread in &threads {
                scene.tree.free(*thread);
            }
            return false;
        }
        if goes && let Some(floor) = floor {
            scene.marks.fade(floor);
        }
        true
    });
}

fn thread_width(there: f32) -> f32 {
    0.045 * there
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_condition_can_be_told_from_the_others() {
        for (n, look) in ALL.iter().enumerate() {
            assert_eq!(usize::from(number(*look)), n);
            for other in &ALL[n + 1..] {
                assert_ne!(style(*look), style(*other), "{look:?} and {other:?}");
            }
        }
        assert!(style(StatusLook::Stasis).skin.covers);
    }
}
