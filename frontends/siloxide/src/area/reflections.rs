// SPDX-License-Identifier: GPL-3.0-or-later
//! What water and polished floors reflect of the room that they are in (`fx_atmosphere_probes.gd`). Each room is captured once from
//! its middle, soon after it is there, and without anyone in it. Outside of all rooms, the surroundings of the area are reflected.

use siloxide::asset::{Aabb, Transform};
use siloxide::prelude::*;
use siloxide::render::Probe;
use siloxide::world::Probe3d;

use super::cast::Part;
use super::light::{BAKED, SHADED, SUNLIT};
use super::materials::is_glow;

/// No more rooms than this, those that are nearest at first. The engine shows up to 32.
const MOST: usize = 24;
/// A mesh of this size is a part of the sky, in metres from corner to corner.
const HUGE: f32 = 300.0;
/// What is smaller than this is no room, in metres.
const LEAST: f32 = 2.0;
/// How far a capture reaches beyond the walls, in metres.
const MARGIN: f32 = 0.75;
const BLEND: f32 = 1.5;
const INTENSITY: f32 = 0.85;

/// The captures of the present area.
#[derive(Debug, Default)]
pub struct Reflections {
    /// `None` until they are wanted for the first time.
    probes: Option<Vec<NodeId>>,
}

impl Reflections {
    /// Have them, or do without. The rooms have to be there.
    pub fn set(&mut self, tree: &mut Tree, rooms: &[&Part], eye: Vec3, is_wanted: bool) {
        if is_wanted == self.probes.is_some() {
            return;
        }
        if !is_wanted {
            for probe in self.probes.take().into_iter().flatten() {
                tree.free(probe);
            }
            return;
        }
        let mut boxes: Vec<(NodeId, Aabb)> = rooms
            .iter()
            .filter_map(|room| Some((room.node, walls(tree, room)?)))
            .collect();
        let away = |bounds: &Aabb| bounds.center().distance_squared(eye);
        boxes.sort_by(|(_, a), (_, b)| away(a).total_cmp(&away(b)));
        boxes.truncate(MOST);
        let probes = boxes.into_iter().map(|(room, bounds)| {
            let place = tree.global_transform(room).inverse();
            let at = place.transform_point3(bounds.center());
            let node = tree.spawn_3d(room, "reflections", Transform::at(at));
            tree.insert(node, Probe3d(probe(bounds.max - bounds.min)));
            node
        });
        self.probes = Some(probes.collect());
    }
}

/// The box around the solid meshes of a room, in the world. `None` if that is too small to be a room.
fn walls(tree: &Tree, room: &Part) -> Option<Aabb> {
    let model = &room.model.model.model;
    let parts = room.model.parts(tree, room.node).into_iter();
    let solid = parts.filter_map(|(node, _, part)| {
        let material = part.material.and_then(|index| model.materials.get(index));
        let bounds = part.mesh.bounds()?;
        let is_solid = !material.is_some_and(is_glow);
        let is_near = (bounds.max - bounds.min).length() <= HUGE;
        (is_solid && is_near).then(|| bounds.transformed(&tree.global_transform(node)))
    });
    let whole = solid.reduce(Aabb::union)?;
    let size = whole.max - whole.min;
    (size.x >= LEAST || size.z >= LEAST).then_some(whole)
}

fn probe(size: Vec3) -> Probe {
    Probe {
        box_projection: true,
        blend: BLEND,
        intensity: INTENSITY,
        max_distance: size.max_element() * 1.5,
        layers: BAKED | SHADED | SUNLIT,
        ..Probe::new(Vec3::ZERO, size + Vec3::splat(MARGIN * 2.0))
    }
}
