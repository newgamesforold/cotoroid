// SPDX-License-Identifier: GPL-3.0-or-later
//! Whom someone with a gamepad means, who has no mouse to point with: the rules of `soft_target.gd`.

use cotoroid_protocol::EntityKind;
use siloxide::prelude::*;

use crate::area::View;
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
}

impl Candidate {
    /// Less is better.
    fn score(self) -> f32 {
        let bonus = if self.is_enemy { 0.15 } else { 0.0 };
        self.off * 4.0 + self.distance / 25.0 - bonus
    }

    fn is_near(self) -> bool {
        let kind = usize::from(!self.is_enemy);
        self.off <= CONES[kind] && self.distance <= REACHES[kind]
    }
}

fn choose(there: &[Candidate], before: Option<usize>, locked: Option<usize>) -> Option<usize> {
    let find = |index: Option<usize>| there.iter().find(|one| Some(one.index) == index).copied();
    if let Some(locked) = find(locked).filter(|one| one.off <= KEPT) {
        return Some(locked.index);
    }
    let near = there.iter().copied().filter(|one| one.is_near());
    let best = near.min_by(|one, other| {
        let order = one.score().total_cmp(&other.score());
        order.then(one.index.cmp(&other.index))
    })?;
    let before = find(before).filter(|one| one.is_near());
    let stays = before.filter(|one| one.score() <= best.score() + STICKY);
    Some(stays.unwrap_or(best).index)
}

/// Whom the player means, if they look at anyone. `before` was meant until now.
#[must_use]
pub fn target(tree: &Tree, play: &Play, before: Option<usize>) -> Option<usize> {
    let view = tree.resource::<View>()?;
    let (stepper, size) = (&play.stepper, tree.ui_size());
    let own = play.position(play.focus()?);
    let there = stepper.with_affordances(|list| {
        let can = list.iter().filter(|one| one.action.is_some());
        let there = can.filter_map(|one| {
            let index = stepper.index_of(one.target)?;
            let high = match one.kind {
                EntityKind::Creature | EntityKind::Player | EntityKind::Door => 1.0,
                _ => 0.5,
            };
            let place = play.position(index);
            let at = view.camera.project(place + Vec3::Y * high, size)?;
            Some(Candidate {
                index,
                is_enemy: one.hostile == Some(true),
                off: at.distance(size / 2.0) / size.y.max(1.0),
                distance: place.distance(own),
            })
        });
        there.collect::<Vec<_>>()
    });
    let locked = view.selected.and_then(|id| stepper.index_of(id));
    choose(&there, before, locked)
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
        }
    }

    #[test]
    fn whoever_is_near_the_middle_is_meant() {
        let there = [one(1, true, 0.25, 10.0), one(2, true, 0.05, 10.0)];
        assert_eq!(choose(&there, None, None), Some(2));
        assert_eq!(choose(&[one(1, false, 0.2, 2.0)], None, None), None);
        assert_eq!(choose(&[one(1, true, 0.2, 2.0)], None, None), Some(1));
        assert_eq!(choose(&[one(1, false, 0.1, 12.0)], None, None), None);
    }

    #[test]
    fn it_does_not_jump_between_two_that_are_as_good() {
        let there = [one(1, true, 0.10, 10.0), one(2, true, 0.08, 10.0)];
        assert_eq!(choose(&there, Some(1), None), Some(1));
        let there = [one(1, true, 0.20, 10.0), one(2, true, 0.05, 10.0)];
        assert_eq!(choose(&there, Some(1), None), Some(2));
        assert_eq!(choose(&there, Some(2), Some(1)), Some(1));
    }
}
