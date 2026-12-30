// SPDX-License-Identifier: GPL-3.0-or-later
//! What is used but has nothing of its own to see, such as the remains at a body or the foot of a ladder, borrows the shape
//! beside it: the line goes around that, and one can click on it. The rules are those of `pick_halo.gd`. What finds nothing
//! keeps its ball and its ring.

use std::collections::{BTreeMap, BTreeSet};

use cotoroid_protocol::EntityKind;
use siloxide::asset::{Aabb, Transform};
use siloxide::prelude::*;
use siloxide::world::PickArea3d;

use super::actors::Actor;
use super::cast::Part;
use super::halo::RING_BONES;
use super::is_pickable;
use super::surfaces::is_see_through;
use crate::play::Play;

/// How far on the ground a body may be from the place to be taken for it, in metres.
const BODY_REACH: f32 = 1.5;
/// How near to the place the outline of a fixture has to come, and how much farther than the nearest another may be.
const REACH: f32 = 1.3;
const BAND: f32 = 0.5;
/// What is wider than this on the ground is a wall or a floor.
const WIDEST: f32 = 3.5;
/// What is taller than this counts only if it is no wider than that, such as a ladder.
const TALL: f32 = 3.0;
const NARROW: f32 = 1.5;
/// How far below and above the place a fixture may be.
const BELOW: f32 = 1.0;
const ABOVE: f32 = 2.5;
/// What is so low and wide is a part of the floor.
const FLAT: f32 = 0.5;
const SPAN: f32 = 1.0;
/// The smallest a place to click on is along each side.
const LEAST: f32 = 0.3;
/// The name over what has a shape borrowed is at its top, but no higher above its place than this.
const NAME_HIGHEST: f32 = 2.2;
/// What has nothing at all has its name over the hook of its model, or so high above its place, and then a little higher.
const MARK_HEIGHT: f32 = 0.5;
const MARK_LIFT: f32 = 0.45;

#[derive(Debug, Default)]
struct Borrowed {
    /// What the line goes around. Nothing, if there was nothing to borrow.
    parts: Vec<NodeId>,
    areas: Vec<NodeId>,
    /// Where all of it is, in the world.
    around: Option<Aabb>,
}

/// Who has borrowed nothing yet is looked at every so many frames, a part of them in each frame. Most of them offer nothing
/// and never will, and an area can have hundreds.
const LOOK_EVERY: usize = 8;

/// What has been borrowed, by the number of who borrows.
#[derive(Debug, Default)]
pub struct Borrowing {
    borrowed: BTreeMap<usize, Borrowed>,
    frame: usize,
}

impl Borrowing {
    /// The nodes of the area are gone already.
    pub fn forget(&mut self) {
        self.borrowed.clear();
    }

    /// What someone borrows.
    #[must_use]
    pub fn parts(&self, index: usize) -> &[NodeId] {
        self.borrowed.get(&index).map_or(&[], |own| &own.parts)
    }

    /// Where the name of a door or a thing floats that has nothing of its own to see.
    #[must_use]
    pub fn name_place(&self, tree: &mut Tree, actor: &Actor, index: usize) -> Vec3 {
        let at = Vec3::from(tree.global_transform(actor.holder).translation);
        if let Some(around) = self.borrowed.get(&index).and_then(|own| own.around) {
            let top = around.max.y.min(at.y + NAME_HIGHEST);
            return Vec3::new(around.center().x, top, around.center().z);
        }
        let mut hooks = RING_BONES.iter();
        let hook = hooks.find_map(|name| actor.hook(tree, name));
        hook.unwrap_or(at + Vec3::Y * MARK_HEIGHT) + Vec3::Y * MARK_LIFT
    }

    /// Find a shape for everyone who needs one, once all that could be borrowed is there.
    pub fn update(
        &mut self,
        tree: &mut Tree,
        play: &Play,
        actors: &[Actor],
        rooms: &[Option<&Part>],
    ) {
        let stepper = &play.stepper;
        self.frame = (self.frame + 1) % LOOK_EVERY;
        for (index, actor) in actors.iter().enumerate() {
            if !self.borrowed.contains_key(&index) && index % LOOK_EVERY != self.frame {
                continue;
            }
            let kind = stepper.entity_kind(index);
            if !matches!(kind, Some(EntityKind::Door | EntityKind::Placeable))
                || actor.waits
                || actor.can_be_seen(tree)
            {
                continue;
            }
            // What was borrowed may have gone since.
            let is_lost = self
                .borrowed
                .get(&index)
                .is_some_and(|own| own.parts.iter().any(|part| !tree.contains(*part)));
            if is_lost && let Some(own) = self.borrowed.remove(&index) {
                for area in own.areas {
                    tree.free(area);
                }
                tree.insert(actor.holder, actor.halo_kind().area());
            }
            if let Some(own) = self.borrowed.get(&index) {
                // It gets its ball back whenever its body changes.
                if !own.areas.is_empty() {
                    tree.remove::<PickArea3d>(actor.holder);
                }
                continue;
            }
            if !is_pickable(stepper, index) {
                continue;
            }
            let Some((parts, boxes)) = find(tree, play, actors, rooms, index) else {
                continue;
            };
            let around = boxes.iter().copied().reduce(Aabb::union);
            let areas = boxes
                .into_iter()
                .map(|around| lay(tree, actor.holder, around))
                .collect::<Vec<_>>();
            if !areas.is_empty() {
                tree.remove::<PickArea3d>(actor.holder);
            }
            self.borrowed.insert(
                index,
                Borrowed {
                    parts,
                    areas,
                    around,
                },
            );
        }
    }
}

/// A place to click on, below `holder`, where `around` is in the world.
fn lay(tree: &mut Tree, holder: NodeId, around: Aabb) -> NodeId {
    let (_, turned, at) = tree
        .global_transform(holder)
        .to_scale_rotation_translation();
    let back = turned.inverse();
    let own = Transform {
        translation: back * (around.center() - at),
        rotation: back,
        ..Transform::IDENTITY
    };
    let node = tree.spawn_3d(holder, "borrowed", own);
    let size = (around.max - around.min).max(Vec3::splat(LEAST));
    tree.insert(node, PickArea3d::cuboid(size));
    node
}

/// What to borrow, and where that is. `None` while a body nearby is still being read.
fn find(
    tree: &Tree,
    play: &Play,
    actors: &[Actor],
    rooms: &[Option<&Part>],
    index: usize,
) -> Option<(Vec<NodeId>, Vec<Aabb>)> {
    let place = |node: NodeId| Vec3::from(tree.global_transform(node).translation);
    let at = place(actors[index].holder);
    let ground = |other: Vec3| Vec2::new(other.x - at.x, other.z - at.z).length();
    let mut nearest: Option<(f32, NodeId, Aabb)> = None;
    for (other, actor) in actors.iter().enumerate() {
        let kind = play.stepper.entity_kind(other);
        let away = ground(place(actor.holder));
        if other == index
            || !matches!(kind, Some(EntityKind::Creature | EntityKind::Placeable))
            || away > BODY_REACH
            || !tree.is_shown(actor.holder)
            || is_pickable(&play.stepper, other)
        {
            continue;
        }
        if actor.waits {
            return None;
        }
        let Some(body) = actor.body else { continue };
        let Some(mut around) = tree.model_bounds(body) else {
            continue;
        };
        let head = actor.member().head;
        if let Some(head) = head.and_then(|head| tree.model_bounds(head.node)) {
            around = around.union(head);
        }
        if nearest.as_ref().is_none_or(|(best, ..)| away < *best) {
            nearest = Some((away, body, around));
        }
    }
    if let Some((_, body, around)) = nearest {
        return Some((vec![body], vec![around]));
    }
    Some(fixtures(tree, rooms, at))
}

/// The meshes of the rooms that stand at a place, and where each of them is.
fn fixtures(tree: &Tree, rooms: &[Option<&Part>], at: Vec3) -> (Vec<NodeId>, Vec<Aabb>) {
    let mut found: Vec<(f32, Vec<NodeId>, Aabb)> = Vec::new();
    for room in rooms.iter().flatten() {
        // The parts of one mesh of the file are one thing.
        let mut meshes: BTreeMap<usize, (Vec<NodeId>, Option<Aabb>)> = BTreeMap::new();
        let mut solid = BTreeSet::new();
        for (part, mesh, primitive) in room.model.parts(tree, room.node) {
            let is_hidden = std::iter::once(part)
                .chain(tree.ancestors(part))
                .take_while(|node| *node != room.node)
                .any(|node| !tree.visible(node));
            if is_hidden {
                continue;
            }
            let Some(around) = primitive.mesh.bounds() else {
                continue;
            };
            let around = around.transformed(&tree.global_transform(part));
            let materials = &room.model.model.model.materials;
            let material = primitive.material.and_then(|one| materials.get(one));
            if !material.is_some_and(is_see_through) {
                solid.insert(mesh);
            }
            let own = meshes.entry(mesh).or_default();
            own.0.push(part);
            own.1 = Some(own.1.map_or(around, |before| before.union(around)));
        }
        for (mesh, (parts, around)) in meshes {
            let Some(around) = around.filter(|_| solid.contains(&mesh)) else {
                continue;
            };
            if let Some(gap) = gap_to(around, at) {
                found.push((gap, parts, around));
            }
        }
    }
    let nearest = found
        .iter()
        .map(|(gap, ..)| *gap)
        .fold(f32::INFINITY, f32::min);
    found.retain(|(gap, ..)| *gap <= nearest + BAND);
    let boxes = found.iter().map(|(.., around)| *around).collect();
    let parts = found.into_iter().flat_map(|(_, parts, _)| parts).collect();
    (parts, boxes)
}

/// How far on the ground a place is from a mesh that can be a fixture there. `None` if it cannot.
fn gap_to(around: Aabb, at: Vec3) -> Option<f32> {
    let size = around.max - around.min;
    let widest = size.x.max(size.z);
    let is_wall = widest > WIDEST || size.y > TALL && widest > NARROW;
    let is_elsewhere = around.min.y > at.y + ABOVE || around.max.y < at.y - BELOW;
    let is_floor = size.y < FLAT && size.x.min(size.z) >= SPAN;
    let aside = |low: f32, high: f32, own: f32| (low - own).max(own - high).max(0.0);
    let gap = Vec2::new(
        aside(around.min.x, around.max.x, at.x),
        aside(around.min.z, around.max.z, at.z),
    )
    .length();
    (!is_wall && !is_elsewhere && !is_floor && gap <= REACH).then_some(gap)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn walls_floors_and_what_is_far_are_not_borrowed() {
        let gap =
            |min: [f32; 3], max: [f32; 3]| gap_to(Aabb::new(min.into(), max.into()), Vec3::ZERO);
        assert_eq!(gap([-0.2, 0.0, -0.2], [0.2, 1.0, 0.2]), Some(0.0));
        assert!(gap([-0.6, 0.0, 0.8], [0.6, 9.0, 1.0]).is_some(), "a ladder");
        assert_eq!(gap([-1.2, 0.0, 0.8], [1.2, 4.5, 1.0]), None, "a cliff");
        assert_eq!(gap([-2.0, 0.0, 0.5], [2.0, 2.0, 0.7]), None, "a wall");
        assert_eq!(gap([-0.8, 0.0, -0.8], [0.8, 0.2, 0.8]), None, "a slab");
        assert_eq!(gap([1.5, 0.0, 0.0], [2.0, 1.0, 0.5]), None, "too far");
        assert_eq!(gap([0.0, 3.0, 0.0], [0.5, 3.5, 0.5]), None, "too high");
    }
}
