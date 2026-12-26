// SPDX-License-Identifier: GPL-3.0-or-later
//! Where a way out leads that the leader stands before (`transition_panel.gd`).

use cotoroid_protocol::EntityKind;
use siloxide::prelude::*;

use super::fight::Fight;
use crate::area::cast::Cast;
use crate::play::Play;

/// How near a way out has to be, in metres.
const NEAR: f32 = 5.0;
/// Half of the width of a door, from which the distance is measured.
const HALF: f32 = 2.5;

/// How far a place is from a line across a door.
fn distance(door: Vec3, along: Vec3, at: Vec3) -> f32 {
    let along = Vec3::new(along.x, 0.0, along.z).normalize_or_zero();
    let to = Vec3::new(at.x - door.x, 0.0, at.z - door.z);
    (to - along * to.dot(along).clamp(-HALF, HALF)).length()
}

fn find(tree: &Tree) -> Option<String> {
    let play = tree.resource::<Play>()?;
    let stepper = &play.stepper;
    let at = play.position(stepper.leader_index()?);
    let cast = tree.resource::<Cast>()?;
    let doors = stepper.with_affordances(|list| {
        let targets = list.iter().map(|one| one.target);
        targets.collect::<Vec<_>>()
    });
    let mut nearest: Option<(f32, String)> = None;
    for door in doors {
        let Some(index) = stepper.index_of(door) else {
            continue;
        };
        if stepper.entity_kind(index) != Some(EntityKind::Door) {
            continue;
        }
        let text = stepper
            .door_destination(door)
            .filter(|text| !text.is_empty());
        let holder = cast.members.get(index).map(|member| member.holder);
        let (Some(text), Some(holder)) = (text, holder) else {
            continue;
        };
        let along = tree.global_transform(holder).x_axis;
        let far = distance(play.position(index), Vec3::from(along), at);
        if far <= nearest.as_ref().map_or(NEAR, |(far, _)| *far) {
            nearest = Some((far, text));
        }
    }
    if let Some((_, far, text)) = stepper.trigger_exit_near((NEAR * 1000.0) as i64) {
        let far = far as f32 / 1000.0;
        if nearest.as_ref().is_none_or(|(other, _)| far < *other) {
            nearest = Some((far, text));
        }
    }
    nearest.map(|(_, text)| text)
}

pub fn sign() -> Element<Follow> {
    follow(
        |tree| {
            let is_played = tree
                .resource::<Fight>()
                .is_some_and(|fight| fight.is_played);
            is_played.then(|| find(tree)).flatten()
        },
        |tree, text| {
            let Some(text) = text else {
                return Child::from(plain().untouchable());
            };
            let most = tree.ui_size().x * 0.6;
            let words = label(text).style("Name").name("way out");
            let words = if text.chars().count() as f32 * 11.0 > most {
                words.wrap(Wrap::WordSmart).min_width(most)
            } else {
                words
            };
            panel().style("Chip").untouchable().child(words).into()
        },
    )
    .untouchable()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_distance_is_that_to_the_line_of_the_door() {
        let (door, along) = (Vec3::new(10.0, 0.0, 0.0), Vec3::X * 3.0);
        let before = Vec3::new(12.0, 1.0, 4.0);
        assert!((distance(door, along, before) - 4.0).abs() < 1e-6);
        let beside = Vec3::new(15.5, 0.0, 4.0);
        assert!((distance(door, along, beside) - 5.0).abs() < 1e-6);
    }
}
