// SPDX-License-Identifier: GPL-3.0-or-later
//! Flat pieces of a floor that overlap in one plane, such as a rug that a room has at just the height of its floor. Nothing says
//! which of them is seen, so they would flicker. The later one in the model belongs on top.

use siloxide::prelude::*;

/// What is thicker than this is not flat, and what is further apart is not in one plane, in metres.
const FLAT: f32 = 0.0005;
/// How many steps nearer to the camera a piece counts than the one below it. A step is 1/4096 of its distance.
const STEPS: u8 = 1;

/// How many others lie below each, for boxes in the order of the model.
#[must_use]
pub fn layers(boxes: &[(Vec3, Vec3)]) -> Vec<u8> {
    let mut all: Vec<u8> = Vec::with_capacity(boxes.len());
    let is_flat = |(least, most): &(Vec3, Vec3)| most.y - least.y <= FLAT;
    for (index, own) in boxes.iter().enumerate() {
        let below = boxes[..index].iter().zip(&all).filter(|(other, _)| {
            is_flat(own)
                && is_flat(other)
                && (own.0.y - other.0.y).abs() <= FLAT
                && own.0.x < other.1.x
                && other.0.x < own.1.x
                && own.0.z < other.1.z
                && other.0.z < own.1.z
        });
        let layer = below.map(|(_, layer)| layer.saturating_add(1)).max();
        all.push(layer.unwrap_or(0));
    }
    all
}

/// Put the flat pieces of a room in order, of which these are the nodes of all meshes.
pub fn put_in_order(tree: &mut Tree, parts: &[(NodeId, Vec3, Vec3)]) {
    let boxes: Vec<(Vec3, Vec3)> = parts
        .iter()
        .map(|(node, least, most)| {
            let place = tree.global_transform(*node);
            let corners = [least.x, most.x].into_iter().flat_map(|x| {
                let (y, z) = ([least.y, most.y], [least.z, most.z]);
                y.into_iter()
                    .flat_map(move |y| z.into_iter().map(move |z| Vec3::new(x, y, z)))
            });
            let start = (Vec3::INFINITY, Vec3::NEG_INFINITY);
            corners.fold(start, |around, corner| {
                let corner = place.transform_point3(corner);
                (around.0.min(corner), around.1.max(corner))
            })
        })
        .collect();
    for ((node, ..), layer) in parts.iter().zip(layers(&boxes)) {
        if layer > 0
            && let Some(mesh) = tree.get_mut::<Mesh3d>(*node)
        {
            mesh.instance.raised = layer.saturating_mul(STEPS);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rug_lies_on_the_floor_and_what_lies_on_the_rug_on_both() {
        let flat = |from: f32, to: f32, height: f32| {
            (Vec3::new(from, height, 0.0), Vec3::new(to, height, 1.0))
        };
        let boxes = [
            flat(0.0, 9.0, 0.0),
            flat(1.0, 3.0, 0.0),
            flat(2.0, 4.0, 0.0002),
            flat(1.0, 3.0, 0.5),
            (Vec3::ZERO, Vec3::ONE),
            flat(9.0, 10.0, 0.0),
        ];
        assert_eq!(layers(&boxes), [0, 1, 2, 0, 0, 0]);
    }
}
