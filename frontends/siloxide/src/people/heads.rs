// SPDX-License-Identifier: GPL-3.0-or-later
//! Heads that turn to whoever speaks, as `frontends/godot/scripts/head_turn.gd` has them. Whom a head follows is the
//! core's to say. How far and how fast it goes is decided here.

use std::collections::{BTreeMap, BTreeSet};
use std::f32::consts::PI;

use cotoroid_frontend::head_track;
use siloxide::asset::{Gaze, Skeleton};
use siloxide::prelude::*;
use siloxide::world::{Aimed, Rig, Target};

use crate::area::cast::{Cast, Member, Part};
use crate::area::shot;
use crate::play::Play;

/// How far a head turns from where the body faces, to the sides and up or down.
const TO_THE_SIDE: f32 = 40.0 * PI / 180.0;
const UP: f32 = 30.0 * PI / 180.0;
/// Someone further round than this is not looked at.
const BEHIND: f32 = 110.0 * PI / 180.0;
/// A body that has to turn after all brings the other this far into the reach of the head.
const MARGIN: f32 = 5.0 * PI / 180.0;
/// How long a head takes for most of the way, in seconds.
const SECONDS: f32 = 0.35;
/// How high a head is, in metres, if a model has none.
const HEAD: f32 = 1.6;
/// The bones that turn a head. The first that a model has is taken.
const NECKS: [&str; 2] = ["hturn_g", "head_g"];
const EYES: &str = "head_g";

/// A resource of the tree: whose head follows the one they talk with, by their index in the stepper. Their bodies need not
/// turn as long as the head can.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Covering(pub BTreeSet<usize>);

/// Where a body turns to while its head follows someone: nowhere, if the head can do it alone.
#[must_use]
pub fn body_aim(drawn: f32, wanted: f32) -> f32 {
    let off = (wanted - drawn + PI).rem_euclid(2.0 * PI) - PI;
    if off.abs() <= TO_THE_SIDE {
        drawn
    } else {
        drawn + off - off.signum() * (TO_THE_SIDE - MARGIN)
    }
}

/// The way a head should look for a way `to` someone, both as seen from the body, which faces -Z. `None` for straight ahead.
fn limited(to: Vec3) -> Option<Vec3> {
    let side = (-to.x).atan2(-to.z);
    let up = to.y.atan2(to.x.hypot(to.z));
    if side.abs() > BEHIND {
        return None;
    }
    let (side, up) = (side.clamp(-TO_THE_SIDE, TO_THE_SIDE), up.clamp(-UP, UP));
    Some(Quat::from_rotation_y(side) * Quat::from_rotation_x(up) * Vec3::NEG_Z)
}

/// The way that a bone looks in its own space, if at rest it looks where the model does.
fn ahead(skeleton: &Skeleton, bone: usize) -> Vec3 {
    let mut rotation = Quat::IDENTITY;
    let mut at = Some(bone);
    while let Some(bone) = at {
        rotation = skeleton.rest(bone).rotation * rotation;
        at = skeleton.parent(bone);
    }
    rotation.normalize().inverse() * Vec3::NEG_Z
}

#[derive(Debug, Default)]
pub struct Heads {
    /// Whether people with this look turn their heads.
    looks: BTreeMap<i32, bool>,
}

impl Heads {
    pub fn begin(&mut self, tree: &mut Tree) {
        self.looks.clear();
        tree.insert_resource(Covering::default());
    }

    /// Whether the content lets someone turn their head now.
    fn may(&mut self, play: &Play, index: usize) -> bool {
        let stepper = &play.stepper;
        if !stepper.entity_alive(index)
            || stepper.entity_is_staged(index)
            || stepper.entity_head_follow_locked(index)
        {
            return false;
        }
        let Some(looks) = stepper.entity_appearance_row(index) else {
            return false;
        };
        *self.looks.entry(looks).or_insert_with(|| {
            // Only a body with a head of its own turns it.
            head_track::resolve(&play.audio.manager, i64::from(looks))
                .is_some_and(|row| row.track && row.model_type.eq_ignore_ascii_case("B"))
        })
    }

    pub fn update(&mut self, tree: &mut Tree, play: &Play) {
        let Some(cast) = tree.resource::<Cast>() else {
            return;
        };
        let stepper = &play.stepper;
        // An animated shot shows what its author wants.
        let is_talk = stepper.dialogue_active() && !shot::is_animated(stepper);
        let members: Vec<(usize, Member, Option<Member>)> = cast
            .members
            .iter()
            .enumerate()
            .filter(|(_, member)| member.head.is_some())
            .map(|(index, member)| {
                let other = is_talk
                    .then(|| stepper.head_look_target(index))
                    .flatten()
                    .filter(|_| self.may(play, index))
                    .and_then(|other| cast.members.get(other).cloned());
                (index, member.clone(), other)
            })
            .collect();
        let mut covering = BTreeSet::new();
        for (index, member, other) in members {
            let Some(head) = &member.head else { continue };
            let Some(neck) = NECKS.iter().find_map(|name| head.bone_name(name)) else {
                continue;
            };
            let target = other.map(|other| {
                covering.insert(index);
                let from: Vec3 = place(tree, head, &neck);
                let body = tree.global_transform(member.holder);
                let to = body.inverse().transform_vector3(eyes(tree, &other) - from);
                let to = limited(to).unwrap_or(Vec3::NEG_Z);
                // Far enough away that it does not matter how the head moves meanwhile.
                from + body.transform_vector3(to) * 100.0
            });
            aim(tree, head, &neck, target);
        }
        if tree.resource::<Covering>().map(|own| &own.0) != Some(&covering) {
            tree.insert_resource(Covering(covering));
        }
    }
}

fn place(tree: &mut Tree, part: &Part, bone: &str) -> Vec3 {
    let node = part.bone(tree, bone).unwrap_or(part.node);
    tree.global_transform(node).translation.into()
}

/// Where one looks at when one looks at someone.
fn eyes(tree: &mut Tree, whom: &Member) -> Vec3 {
    let head = whom.head.as_ref();
    match head.filter(|head| head.bone_name(EYES).is_some()) {
        Some(head) => place(tree, head, EYES),
        None => Vec3::from(tree.global_transform(whom.holder).translation) + Vec3::Y * HEAD,
    }
}

/// Let a head look at a place, or go back to what its clips say.
fn aim(tree: &mut Tree, head: &Part, neck: &str, target: Option<Vec3>) {
    let Some(rig) = tree.get_mut::<Rig>(head.node) else {
        return;
    };
    let target = target.map(Target::Place);
    if let Some(gaze) = rig.gazes.first_mut() {
        gaze.at = target;
        return;
    }
    let (Some(target), Some(bone)) = (target, rig.pose.skeleton().bone(neck)) else {
        return;
    };
    let mut gaze = Gaze::new(neck);
    gaze.forward = ahead(rig.pose.skeleton(), bone);
    // The limits are those of the target. This is only for a clip that itself looks away.
    gaze.limit = 80_f32.to_radians();
    gaze.gives_up = PI;
    gaze.seconds = SECONDS;
    rig.gazes.push(Aimed::new(gaze, target));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_body_stands_still_while_the_head_can_follow() {
        assert_eq!(body_aim(0.3, 0.3 + 0.6), 0.3);
        let turned = body_aim(0.0, PI / 2.0);
        assert!((PI / 2.0 - turned - (TO_THE_SIDE - MARGIN)).abs() < 1e-5);
        // The short way round.
        let turned = body_aim(3.0, -3.0);
        assert_eq!(turned, 3.0);
    }

    #[test]
    fn a_head_turns_only_so_far() {
        let side = |way: Vec3| (-way.x).atan2(-way.z).to_degrees();
        let left = limited(Vec3::new(-5.0, 0.0, -5.0)).expect("it is in front");
        assert!((side(left) - 40.0).abs() < 1e-3, "{left}");
        let near = limited(Vec3::new(1.0, 0.0, -5.0)).expect("it is in front");
        assert!((side(near) + 11.31).abs() < 0.01, "{near}");
        let high = limited(Vec3::new(0.0, 9.0, -1.0)).expect("it is in front");
        assert!((high.y.asin().to_degrees() - 30.0).abs() < 1e-3);
        assert_eq!(limited(Vec3::Z), None);
    }
}
