// SPDX-License-Identifier: GPL-3.0-or-later
//! Whom someone with a gamepad means, who has no mouse to point with: the rules of `soft_target.gd`.

use cotoroid_protocol::EntityKind;
use siloxide::prelude::*;

use super::menu;
use crate::area::{self, View};
use crate::menu::aim;
use crate::play::Play;

/// How far from the middle of the picture an enemy may be, or anything else, in parts of its height.
const CONES: [f32; 2] = [0.30, 0.18];
/// And how far from the leader, in metres.
const REACHES: [f32; 2] = [30.0, 10.0];
/// Whoever was chosen stays so until they are this far from the middle.
const KEPT: f32 = 0.6;
/// Another one has to be better by this much.
const STICKY: f32 = 0.12;

#[derive(Debug, Clone, Copy, PartialEq)]
struct Candidate {
    index: usize,
    is_enemy: bool,
    off: f32,
    distance: f32,
    /// No wall and no closed door is before it.
    is_seen: bool,
}

impl Candidate {
    /// Less is better.
    fn score(self) -> f32 {
        let bonus = if self.is_enemy { 0.15 } else { 0.0 };
        self.off * 4.0 + self.distance / 25.0 - bonus
    }

    fn is_near(self) -> bool {
        let kind = usize::from(!self.is_enemy);
        self.is_seen && self.off <= CONES[kind] && self.distance <= REACHES[kind]
    }
}

/// `exact` is what the very middle of the picture is on, which is meant before anything beside it. `on_mine` is whether that is
/// a mine on the floor: then only an enemy beside it can be meant.
fn choose(
    there: &[Candidate],
    before: Option<usize>,
    locked: Option<usize>,
    exact: Option<usize>,
    on_mine: bool,
) -> Option<usize> {
    let find = |index: Option<usize>| there.iter().find(|one| Some(one.index) == index).copied();
    if let Some(locked) = find(locked).filter(|one| one.off <= KEPT) {
        return Some(locked.index);
    }
    if let Some(exact) = find(exact).filter(|one| one.distance <= REACHES[0]) {
        return Some(exact.index);
    }
    let is_near = |one: &Candidate| one.is_near() && (one.is_enemy || !on_mine);
    let near = there.iter().copied().filter(is_near);
    let best = near.min_by(|one, other| {
        let order = one.score().total_cmp(&other.score());
        order.then(one.index.cmp(&other.index))
    })?;
    let before = find(before).filter(is_near);
    let stays = before.filter(|one| one.score() <= best.score() + STICKY);
    Some(stays.unwrap_or(best).index)
}

/// Whom the player means, if they look at anyone. `before` was meant until now.
#[must_use]
pub fn target(tree: &Tree, play: &Play, before: Option<usize>) -> Option<usize> {
    let view = tree.resource::<View>()?;
    let (stepper, size) = (&play.stepper, tree.ui_size());
    let own = play.position(play.focus()?);
    let through = area::looked_through(tree, stepper);
    let there = stepper.with_affordances(|list| {
        // A box that is locked for good has no action of its own, but can be forced.
        let can = list
            .iter()
            .filter(|one| one.action.is_some() || !one.extra.is_empty());
        let there = can.filter_map(|one| {
            if through.contains(&one.target) {
                return None;
            }
            let index = stepper.index_of(one.target)?;
            let high = match one.kind {
                EntityKind::Creature | EntityKind::Player | EntityKind::Door => 1.0,
                _ => 0.5,
            };
            let place = play.position(index);
            let point = place + Vec3::Y * high;
            let at = view.camera.project(point, size)?;
            let off = at.distance(size / 2.0) / size.y.max(1.0);
            // The outline would lie across the one who hides it.
            if off <= KEPT && area::party_covers(tree, stepper, &through, index, point) {
                return None;
            }
            Some(Candidate {
                index,
                is_enemy: one.hostile == Some(true),
                off,
                distance: place.distance(own),
                is_seen: one.line_of_sight != Some(false),
            })
        });
        there.collect::<Vec<_>>()
    });
    let locked = aim::locked(tree).and_then(|id| stepper.index_of(id));
    // Those who follow the leader walk through the middle more often than they are meant.
    let party = &stepper.control().party;
    let exact = view.middle.filter(|id| !party.contains(id));
    let exact = exact.and_then(|id| stepper.index_of(id));
    let middle = aim::pointer(tree).filter(|_| aim::is_soft(tree));
    let on_mine = middle.is_some_and(|at| menu::is_on_trap(tree, play, at));
    choose(&there, before, locked, exact, on_mine)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(index: usize, is_enemy: bool, off: f32, distance: f32) -> Candidate {
        Candidate {
            index,
            is_enemy,
            off,
            distance,
            is_seen: true,
        }
    }

    /// With nothing in the very middle.
    fn meant(there: &[Candidate], before: Option<usize>, locked: Option<usize>) -> Option<usize> {
        choose(there, before, locked, None, false)
    }

    #[test]
    fn whoever_is_near_the_middle_is_meant() {
        let there = [one(1, true, 0.25, 10.0), one(2, true, 0.05, 10.0)];
        assert_eq!(meant(&there, None, None), Some(2));
        assert_eq!(meant(&[one(1, false, 0.2, 2.0)], None, None), None);
        assert_eq!(meant(&[one(1, true, 0.2, 2.0)], None, None), Some(1));
        assert_eq!(meant(&[one(1, false, 0.1, 12.0)], None, None), None);
    }

    #[test]
    fn what_the_very_middle_is_on_is_meant_first() {
        let there = [one(1, true, 0.05, 5.0), one(2, false, 0.17, 12.0)];
        assert_eq!(meant(&there, None, None), Some(1));
        assert_eq!(choose(&there, None, None, Some(2), false), Some(2));
        // Unless someone was chosen with a key, or nothing can be done with it.
        assert_eq!(choose(&there, None, Some(1), Some(2), false), Some(1));
        assert_eq!(choose(&there, None, None, Some(3), false), Some(1));
    }

    #[test]
    fn nobody_behind_a_wall_is_meant() {
        let hidden = Candidate {
            is_seen: false,
            ..one(1, true, 0.05, 5.0)
        };
        assert_eq!(meant(&[hidden], Some(1), None), None);
        let there = [hidden, one(2, false, 0.1, 5.0)];
        assert_eq!(meant(&there, None, None), Some(2));
    }

    #[test]
    fn a_door_beside_a_mine_does_not_take_its_place() {
        let door = one(1, false, 0.1, 5.0);
        assert_eq!(meant(&[door], None, None), Some(1));
        assert_eq!(choose(&[door], Some(1), None, None, true), None);
        let there = [door, one(2, true, 0.2, 5.0)];
        assert_eq!(choose(&there, None, None, None, true), Some(2));
    }

    #[test]
    fn it_does_not_jump_between_two_that_are_as_good() {
        let there = [one(1, true, 0.10, 10.0), one(2, true, 0.08, 10.0)];
        assert_eq!(meant(&there, Some(1), None), Some(1));
        let there = [one(1, true, 0.20, 10.0), one(2, true, 0.05, 10.0)];
        assert_eq!(meant(&there, Some(1), None), Some(2));
        assert_eq!(meant(&there, Some(2), Some(1)), Some(1));
    }
}
