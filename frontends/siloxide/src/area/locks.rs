// SPDX-License-Identifier: GPL-3.0-or-later
//! How hair and cloth move: a few guide points all over what hangs loose, each swinging by itself and held by its neighbours.
//!
//! The head pushes each guide as it gets faster or slower or turns, the air holds it back, its weight pulls it down when the
//! head tilts, and it comes back to where the model has it. It keeps its distance from where it grows, and does not go into the
//! head. Only what is drawn depends on it.

use std::f32::consts::TAU;
use std::sync::Arc;

use glam::{Affine3A, Vec3};

use super::skin::Skin;

/// The numbers that decide how lively it is. They were chosen against hanging chains with air, weight and a head in their way.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Feel {
    /// How much of what pushes the head reaches the hair. The rest is lost where hair rubs on hair.
    pub push: f32,
    /// How soon it comes to rest: at 1 without swinging past.
    pub damping: f32,
    /// How strongly neighbours hold on to each other, against the pull back to their own place.
    pub ties: f32,
    /// How strongly the weight of what hangs straight down pulls when the head tilts, in metres per second squared.
    pub weight: f32,
    /// How much the air holds back, per second.
    pub air: f32,
    /// How far it goes, for each metre that the file gives.
    pub gain: f32,
}

impl Feel {
    pub const USUAL: Self = Self {
        push: 0.35,
        damping: 0.7,
        ties: 1.0,
        weight: 9.8,
        air: 0.3,
        gain: 2.0,
    };
}

/// The most guides in one mesh, and the least distance between two, in metres.
const MOST: usize = 16;
const APART: f32 = 0.035;
/// Larger things, such as a cape, have them this share of their size apart.
const APART_SHARE: f32 = 0.16;
/// Points that are less free than this do not need a guide.
const FREE: f32 = 0.15;
/// How far the nearest neighbours may be, as a share of the distance between guides, and how many count.
const NEAR: f32 = 3.5;
const NEIGHBOURS: usize = 3;
/// It goes no further than this, and not by more than this share of its length. In metres.
const FURTHEST: f32 = 0.6;
const FURTHEST_SHARE: f32 = 0.5;
/// How far it gives way towards the head, as a share of how far it may go.
const INWARDS: f32 = 0.12;
/// How far it stays off the skin, in metres.
const CLEAR: f32 = 0.002;
/// How often what is in the skin is pushed out in each frame.
const PUSHES: usize = 4;
/// Keeps those that hardly move with their guides from pushing them far.
const STEADY: f32 = 0.15;
/// How much the weight still counts for what does not hang, such as a fringe or what is combed back: most of it is held up.
const COMBED: f32 = 0.2;
/// The first swing of a hanging chain is this much faster than that of a weight on a string of its length.
const CHAIN: f32 = 1.2;
const GRAVITY: f32 = 9.81;
/// What holds it moves unevenly from frame to frame, which this evens out, in seconds.
const EVEN: f32 = 0.04;
const PUSH_MOST: f32 = 40.0;
/// What moves faster than this was put somewhere else, in metres per second.
const JUMP: f32 = 25.0;
/// The longest step, and the longest frame that is made up for, in seconds.
const STEP: f32 = 1.0 / 120.0;
const LONGEST: f32 = 0.1;
/// Slower than this, and pushed less, it is at rest, in metres per second and per second squared.
const STILL: f32 = 1e-4;
const PUSH_STILL: f32 = 1e-3;

/// The head or body that it hangs on: everything nearest to a line from one end to the other lies inside.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Core {
    pub from: Vec3,
    pub to: Vec3,
}

impl Core {
    /// The way out of it at a point.
    fn out(&self, point: Vec3) -> Vec3 {
        let along = self.to - self.from;
        let share = (point - self.from).dot(along) / along.length_squared().max(1e-9);
        (point - (self.from + along * share.clamp(0.0, 1.0))).normalize_or_zero()
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Guide {
    rest: Vec3,
    /// From where it grows to where it is at rest.
    arm: Vec3,
    /// How far it may go.
    reach: f32,
    /// Away from what it hangs on, or zero if nothing is in its way.
    out: Vec3,
    neighbours: Vec<usize>,
    /// How much of its weight pulls when the head tilts.
    hangs: f32,
    /// How fast it swings, in radians per second.
    turns: f32,
}

/// A point of the mesh, or the middle between two, that could go into the skin.
#[derive(Debug, Clone, PartialEq)]
struct Watched {
    rest: Vec3,
    /// How far it is from the skin at rest, and how near it may come.
    far: f32,
    least: f32,
    /// The guides that move it, and by how much each.
    shares: Vec<(usize, f32)>,
}

/// The skin that a mesh stays off.
#[derive(Debug, Clone, PartialEq)]
struct Off {
    skin: Arc<Skin>,
    /// From the mesh's own space to that of the skin, and back.
    to_skin: Affine3A,
    back: Affine3A,
    /// The nearest first.
    watched: Vec<Watched>,
}

/// Where the guides of a mesh are. All copies of the mesh share it.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    guides: Vec<Guide>,
    up: Vec3,
    feel: Feel,
    off: Option<Off>,
}

impl Layout {
    /// For points that are `free` from 0 to 1, which may go by `displacement` metres. Everything is in the mesh's own space, and
    /// `up` is the way up there when whoever wears it stands straight.
    #[must_use]
    pub fn new(
        points: &[Vec3],
        free: &[f32],
        displacement: f32,
        tightness: f32,
        core: Option<Core>,
        up: Vec3,
        feel: Feel,
    ) -> Self {
        let least = free.iter().copied().fold(1.0, f32::min) + 0.05;
        let held = || {
            let all = points.iter().zip(free);
            all.filter(|(_, free)| **free <= least)
                .map(|(point, _)| *point)
        };
        let loose: Vec<Vec3> = {
            let mut all: Vec<(Vec3, f32)> =
                points.iter().copied().zip(free.iter().copied()).collect();
            all.retain(|(_, free)| *free > FREE);
            all.sort_by(|a, b| b.1.total_cmp(&a.1));
            all.into_iter().map(|(point, _)| point).collect()
        };
        let low = loose.iter().copied().fold(Vec3::INFINITY, Vec3::min);
        let high = loose.iter().copied().fold(Vec3::NEG_INFINITY, Vec3::max);
        let apart = if loose.is_empty() {
            APART
        } else {
            APART.max((high - low).length() * APART_SHARE)
        };
        // The freest first, and then always the one that is furthest from those that are there.
        let mut places: Vec<Vec3> = loose.first().copied().into_iter().collect();
        let mut distances = vec![f32::INFINITY; loose.len()];
        while let Some(last) = places.last().copied().filter(|_| places.len() < MOST) {
            for (distance, point) in distances.iter_mut().zip(&loose) {
                *distance = distance.min(point.distance(last));
            }
            let far = (0..loose.len()).max_by(|a, b| distances[*a].total_cmp(&distances[*b]));
            match far {
                Some(far) if distances[far] > apart => places.push(loose[far]),
                _ => break,
            }
        }
        let nearest = |to: Vec3| {
            held().min_by(|a, b| a.distance_squared(to).total_cmp(&b.distance_squared(to)))
        };
        let guide = |(own, rest): (usize, &Vec3)| {
            let arm = *rest - nearest(*rest).unwrap_or(*rest);
            let length = arm.length().max(0.04);
            let mut neighbours: Vec<usize> = (0..places.len())
                .filter(|other| {
                    *other != own && places[*other].distance(*rest) < apart.min(length) * NEAR
                })
                .collect();
            neighbours.sort_by(|a, b| {
                places[*a]
                    .distance(*rest)
                    .total_cmp(&places[*b].distance(*rest))
            });
            neighbours.truncate(NEIGHBOURS);
            let often = (GRAVITY / length).sqrt() / TAU * CHAIN;
            // A tight one is a little quicker.
            let often = often * (1.0 + 0.08 * (tightness.clamp(0.0, 6.0) - 1.0));
            Guide {
                rest: *rest,
                arm,
                reach: (displacement * feel.gain)
                    .min(length * FURTHEST_SHARE)
                    .clamp(1e-4, FURTHEST),
                out: core.map_or(Vec3::ZERO, |core| core.out(*rest)),
                neighbours,
                hangs: COMBED + (1.0 - COMBED) * (-arm.normalize_or_zero().dot(up)).max(0.0),
                turns: TAU * often.clamp(0.7, 2.6),
            }
        };
        let guides = places.iter().enumerate().map(guide).collect();
        Self {
            guides,
            up,
            feel,
            off: None,
        }
    }

    /// Keep the mesh off a skin. `to_skin` goes from the mesh's own space to that of the skin while both are at rest. The edges are
    /// given by the numbers of their two points.
    pub fn keep_off(
        &mut self,
        skin: Arc<Skin>,
        to_skin: Affine3A,
        points: &[Vec3],
        free: &[f32],
        edges: impl IntoIterator<Item = (usize, usize)>,
    ) {
        let furthest = self.guides.iter().map(|guide| guide.reach);
        let furthest = furthest.fold(0.0, f32::max);
        let watch = |a: usize, b: usize| {
            let rest = (points[a] + points[b]) / 2.0;
            if free[a] + free[b] < FREE {
                return None;
            }
            let (far, _) = skin.distance(to_skin.transform_point3(rest))?;
            if far > furthest + CLEAR {
                return None;
            }
            let mut shares: Vec<(usize, f32)> = Vec::new();
            for point in [a, b] {
                for (guide, share) in self.shares(points[point]) {
                    let share = share * free[point] / 2.0;
                    match shares.iter_mut().find(|(other, _)| *other == guide) {
                        Some((_, own)) => *own += share,
                        None => shares.push((guide, share)),
                    }
                }
            }
            shares.retain(|(_, share)| *share > 0.0);
            // What lies on the skin or in it at rest may stay there.
            Some(Watched {
                rest,
                far,
                least: far.min(CLEAR),
                shares,
            })
        };
        let all = (0..points.len().min(free.len())).map(|point| (point, point));
        let mut watched: Vec<Watched> = all.chain(edges).filter_map(|(a, b)| watch(a, b)).collect();
        watched.sort_by(|a, b| a.far.total_cmp(&b.far));
        self.off = (!watched.is_empty()).then(|| Off {
            skin,
            to_skin,
            back: to_skin.inverse(),
            watched,
        });
    }

    /// How many guides there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.guides.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.guides.is_empty()
    }

    /// Where each guide is at rest, how that lies from where it grows, and how far it may go.
    pub fn described(&self) -> impl Iterator<Item = (Vec3, Vec3, f32)> + '_ {
        self.guides
            .iter()
            .map(|guide| (guide.rest, guide.arm, guide.reach))
    }

    /// The three guides that a point follows, and how much each of them counts.
    #[must_use]
    pub fn shares(&self, point: Vec3) -> [(usize, f32); 3] {
        let mut all: Vec<(usize, f32)> = self
            .guides
            .iter()
            .map(|guide| (point.distance(guide.rest) + 0.01).powi(-3))
            .enumerate()
            .collect();
        all.sort_by(|a, b| b.1.total_cmp(&a.1));
        all.resize(3, (0, 0.0));
        let sum: f32 = all.iter().map(|(_, share)| share).sum();
        [0, 1, 2].map(|index| {
            let (guide, share) = all[index];
            (guide, if sum > 0.0 { share / sum } else { 0.0 })
        })
    }
}

/// How one guide moves now. All of it but what is about the world is in the mesh's own space.
#[derive(Debug, Clone, Copy, Default)]
struct Lock {
    offset: Vec3,
    /// The same as it is shown: the further it goes, the harder it gets, and it stays off the skin.
    shown: Vec3,
    speed: Vec3,
    /// Where its place was in the world, how fast that was, and how fast it got faster.
    place: Vec3,
    pace: Vec3,
    push: Vec3,
}

/// The guides of one mesh in the world.
#[derive(Debug, Clone)]
pub struct Locks {
    locks: Vec<Lock>,
    /// Where the mesh was in the last frame.
    last: Option<Affine3A>,
    /// Nothing has moved it, and it hangs as it does at rest.
    is_still: bool,
}

impl Locks {
    #[must_use]
    pub fn new(layout: &Layout) -> Self {
        Self {
            locks: vec![Lock::default(); layout.len()],
            last: None,
            is_still: false,
        }
    }

    /// Go on for some seconds with the mesh at a `place` in the world.
    pub fn go_on(&mut self, layout: &Layout, place: &Affine3A, seconds: f32) {
        // Most of what hangs loose are the branches of trees, which never move.
        let is_same = self.last == Some(*place);
        if is_same && self.is_still {
            return;
        }
        let back = place.inverse();
        if !seconds.is_finite() || seconds <= 0.0 || !back.is_finite() {
            return;
        }
        let Feel {
            push,
            damping,
            ties,
            weight,
            air,
            ..
        } = layout.feel;
        let size = place.transform_vector3(Vec3::X).length().max(1e-6);
        let moved = self.locks.iter().zip(&layout.guides);
        let furthest = moved
            .map(|(lock, guide)| lock.place.distance(place.transform_point3(guide.rest)))
            .fold(0.0, f32::max);
        let is_new = self.last.replace(*place).is_none();
        if is_new || seconds > LONGEST || furthest > JUMP * seconds {
            // It was put here. It hangs as it did.
            for (lock, guide) in self.locks.iter_mut().zip(&layout.guides) {
                lock.place = place.transform_point3(guide.rest);
                (lock.pace, lock.push, lock.speed) = (Vec3::ZERO, Vec3::ZERO, Vec3::ZERO);
            }
            self.is_still = false;
            return;
        }
        let down = back.transform_vector3(Vec3::NEG_Y).normalize_or_zero();
        let tilt = (down + layout.up) * weight / size;
        // How much faster each has got in this frame.
        let gains: Vec<Vec3> = self
            .locks
            .iter_mut()
            .zip(&layout.guides)
            .map(|(lock, guide)| {
                let now = place.transform_point3(guide.rest);
                let pace = (now - lock.place) / seconds;
                let gains = (pace - lock.pace) / seconds;
                (lock.place, lock.pace) = (now, pace);
                gains
            })
            .collect();
        let steps = (seconds / STEP).ceil().max(1.0);
        let step = seconds / steps;
        let evens = 1.0 - (-step / EVEN).exp();
        let mut shares = vec![Vec3::ZERO; self.locks.len()];
        for _ in 0..steps as usize {
            for ((share, lock), guide) in shares.iter_mut().zip(&self.locks).zip(&layout.guides) {
                *share = lock.offset / guide.reach;
            }
            for ((lock, guide), gains) in self.locks.iter_mut().zip(&layout.guides).zip(&gains) {
                lock.push = lock.push.lerp(*gains, evens);
                let stiff = guide.turns * guide.turns;
                let held = match guide.neighbours.len() {
                    0 => Vec3::ZERO,
                    count => {
                        let sum: Vec3 = guide.neighbours.iter().map(|other| shares[*other]).sum();
                        sum / count as f32 * guide.reach - lock.offset
                    }
                };
                let world = -lock.push.clamp_length_max(PUSH_MOST) * push - lock.pace * air;
                let pull = back.transform_vector3(world) + tilt * guide.hangs - lock.offset * stiff
                    + held * stiff * ties
                    - lock.speed * 2.0 * damping * guide.turns;
                let mut offset = lock.offset + (lock.speed + pull * step) * step;
                let inwards = -offset.dot(guide.out) - INWARDS * guide.reach;
                if inwards > 0.0 {
                    offset += guide.out * inwards;
                }
                // Hair does not get longer.
                let length = guide.arm.length();
                if length > 0.02 {
                    offset =
                        (guide.arm + offset).normalize_or(guide.arm / length) * length - guide.arm;
                }
                offset = offset.clamp_length_max(guide.reach * 2.0);
                lock.speed = (offset - lock.offset) / step;
                lock.offset = offset;
            }
        }
        let is_still = |lock: &Lock| lock.speed.length() < STILL && lock.push.length() < PUSH_STILL;
        self.is_still = is_same && self.locks.iter().all(is_still);
        self.show(layout);
    }

    /// How far each guide is from where the model has it, in the mesh's own space.
    pub fn offsets(&self) -> impl Iterator<Item = Vec3> + '_ {
        self.locks.iter().map(|lock| lock.shown)
    }

    /// Work out what is shown, and push it out of the skin.
    fn show(&mut self, layout: &Layout) {
        let mut furthest: f32 = 0.0;
        for (lock, guide) in self.locks.iter_mut().zip(&layout.guides) {
            let far = lock.offset.length() / guide.reach;
            let soft = if far > 1e-5 { far.tanh() / far } else { 1.0 };
            lock.shown = lock.offset * soft;
            furthest = furthest.max(lock.shown.length());
        }
        let Some(off) = &layout.off else { return };
        let before: Vec<Vec3> = self.locks.iter().map(|lock| lock.shown).collect();
        for _ in 0..PUSHES {
            let mut is_in = false;
            // Those that are further from the skin than anything has moved cannot be in it.
            let near = off.watched.iter();
            for one in near.take_while(|one| one.far - furthest < CLEAR) {
                let moved = one
                    .shares
                    .iter()
                    .map(|(guide, share)| self.locks[*guide].shown * *share);
                let place = off.to_skin.transform_point3(one.rest + moved.sum::<Vec3>());
                let Some((far, out)) = off.skin.distance(place).filter(|(far, _)| *far < one.least)
                else {
                    continue;
                };
                is_in = true;
                let out = off.back.transform_vector3(out) * (one.least - far);
                let all: f32 = one.shares.iter().map(|(_, share)| share * share).sum();
                for (guide, share) in &one.shares {
                    self.locks[*guide].shown += out * (*share / (all + STEADY));
                }
            }
            if !is_in {
                break;
            }
            let all = self.locks.iter().map(|lock| lock.shown.length());
            furthest = all.fold(furthest, f32::max);
        }
        // It goes on from there, and no longer towards the skin.
        for (lock, before) in self.locks.iter_mut().zip(before) {
            let pushed = lock.shown - before;
            let Some(out) = pushed.try_normalize() else {
                continue;
            };
            lock.offset += pushed;
            lock.speed -= out * lock.speed.dot(out).min(0.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use glam::Quat;

    use super::*;

    /// A strand of 20 cm that hangs behind a head, in four rows.
    fn strand() -> Layout {
        let points: Vec<Vec3> = (0..5)
            .flat_map(|row| [-0.02, 0.02].map(|x| Vec3::new(x, -0.05 * row as f32, 0.1)))
            .collect();
        let free: Vec<f32> = (0..10).map(|index| (index / 2) as f32 / 4.0).collect();
        let core = Core {
            from: Vec3::ZERO,
            to: Vec3::ZERO,
        };
        Layout::new(&points, &free, 0.025, 1.0, Some(core), Vec3::Y, Feel::USUAL)
    }

    /// The furthest that any guide goes in some seconds, and where all are at the end.
    fn play(
        layout: &Layout,
        seconds: f32,
        rate: f32,
        place: impl Fn(f32) -> Affine3A,
    ) -> (f32, Vec<Vec3>) {
        let mut locks = Locks::new(layout);
        let mut most: f32 = 0.0;
        for frame in 0..=(seconds * rate).round() as usize {
            locks.go_on(layout, &place(frame as f32 / rate), 1.0 / rate);
            most = locks.offsets().map(Vec3::length).fold(most, f32::max);
        }
        (most, locks.offsets().collect())
    }

    /// Someone who walks off after half a second, nods as they go, and stops after two. Either takes a fifth of a second.
    fn walk(time: f32) -> Affine3A {
        let eased = |from: f32| {
            let since = (time - from).max(0.0);
            if since < 0.2 {
                since * since / 0.4
            } else {
                since - 0.1
            }
        };
        let gone = eased(0.5) - eased(2.0);
        let nod = (gone * 12.0).sin() * 0.03;
        Affine3A::from_translation(Vec3::new(0.0, nod, -3.0 * gone))
    }

    #[test]
    fn hair_trails_behind_and_comes_to_rest() {
        let layout = strand();
        assert!(layout.len() > 2);
        let (most, _) = play(&layout, 2.0, 60.0, walk);
        assert!(most > 0.005 && most <= 0.05, "{most}");
        let (_, after) = play(&layout, 4.0, 60.0, walk);
        assert!(
            after.iter().all(|offset| offset.length() < 1e-3),
            "{after:?}"
        );
        let (most, _) = play(&layout, 1.0, 60.0, |_| Affine3A::IDENTITY);
        assert!(most < 1e-6, "nobody moves: {most}");
    }

    #[test]
    fn hair_moves_alike_at_every_frame_rate() {
        let layout = strand();
        for end in [0.8, 1.4, 2.1, 2.4] {
            let (_, slow) = play(&layout, end, 30.0, walk);
            let (_, fast) = play(&layout, end, 240.0, walk);
            for (slow, fast) in slow.iter().zip(&fast) {
                assert!(slow.distance(*fast) < 0.01, "{end}: {slow} and {fast}");
            }
        }
    }

    #[test]
    fn hair_does_not_go_into_the_head_or_get_longer() {
        let layout = strand();
        // Backwards, so that it is blown against the head.
        let back = |time: f32| Affine3A::from_translation(Vec3::Z * 5.0 * time);
        let (_, offsets) = play(&layout, 1.0, 60.0, back);
        for (guide, offset) in layout.guides.iter().zip(&offsets) {
            assert!(-offset.dot(guide.out) <= INWARDS * guide.reach + 1e-3);
            let longer = (guide.arm + *offset).length() / guide.arm.length();
            assert!((longer - 1.0).abs() < 0.1, "{longer}");
        }
    }

    #[test]
    fn hair_hangs_down_from_a_head_that_tilts() {
        let layout = strand();
        let aside = |_: f32| Affine3A::from_quat(Quat::from_rotation_z(0.5));
        let mut locks = Locks::new(&layout);
        for frame in 0..180 {
            locks.go_on(&layout, &aside(frame as f32), 1.0 / 60.0);
        }
        // Down in the world is to this side in the space of the head.
        let down = aside(0.0).inverse().transform_vector3(Vec3::NEG_Y);
        for offset in locks.offsets() {
            assert!(offset.x * down.x > 0.0, "{offset}");
        }
    }

    #[test]
    fn hair_that_is_put_somewhere_else_hangs_as_it_did() {
        let layout = strand();
        let jump = |time: f32| {
            let far = if time < 0.5 { 0.0 } else { 40.0 };
            Affine3A::from_translation(Vec3::X * far)
        };
        let (most, _) = play(&layout, 1.0, 60.0, jump);
        assert!(most < 1e-4, "{most}");
        let mut locks = Locks::new(&layout);
        locks.go_on(&layout, &Affine3A::IDENTITY, 0.016);
        locks.go_on(&layout, &walk(1.0), 0.0);
        assert!(locks.offsets().all(|offset| offset == Vec3::ZERO));
    }

    #[test]
    fn a_mesh_without_free_points_has_no_guides() {
        let layout = Layout::new(
            &[Vec3::ZERO; 3],
            &[0.0; 3],
            0.1,
            1.0,
            None,
            Vec3::Y,
            Feel::USUAL,
        );
        assert!(layout.is_empty());
        assert_eq!(layout.shares(Vec3::ONE), [(0, 0.0); 3]);
        Locks::new(&layout).go_on(&layout, &Affine3A::IDENTITY, 0.016);
    }
}
