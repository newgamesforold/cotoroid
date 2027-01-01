// SPDX-License-Identifier: GPL-3.0-or-later
//! Hair, straps, robes and flags that swing on what they hang on.
//!
//! The files say for each point how free it is, and for each mesh how far it may go and how tight it is (ADR-0004). How it moves is
//! in [`locks`](super::locks). Each guide there is a bone of the mesh, and its points follow the three nearest.

use std::collections::BTreeMap;
use std::sync::Arc;

use glam::Affine3A;
use serde::Deserialize;
use siloxide::asset::{Model, ModelNode, Skeleton};
use siloxide::prelude::*;
use siloxide::world::Bones3d;

use super::locks::{Core, Feel, Layout, Locks};
use super::materials::notes;
use super::tiers::Tiers;

/// What goes less far than this stays as it is, in metres.
const LEAST: f32 = 0.0013;
/// No point goes further than this, in metres.
const FURTHEST: f32 = 0.6;
/// What is thicker than this is no head or body that something could go into, in metres.
const THICKEST: f32 = 0.8;

/// What a mesh's `extras.kotor` says.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct Notes {
    mesh: MeshNotes,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct MeshNotes {
    dangly: Option<Dangly>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
struct Dangly {
    displacement: f32,
    tightness: f32,
    weight_attribute: Option<String>,
}

/// A mesh that hangs loose.
pub type Loose = Arc<Layout>;

/// What the file says about how the mesh of a node swings, if it does.
fn freed(node: &ModelNode) -> Option<Dangly> {
    let dangly = notes::<Notes>(node.extras.as_deref()).mesh.dangly?;
    // Where the converter knows no numbers for the points, the mesh stays as it is.
    let has_numbers = dangly.weight_attribute.as_deref() == Some("TEXCOORD_2");
    (has_numbers && node.skin.is_none() && dangly.displacement >= LEAST).then_some(dangly)
}

/// How free a point is whose number in the file is this: a strand bends more towards its end.
fn freedom(number: f32) -> f32 {
    let number = number.clamp(0.0, 1.0);
    number * (1.0 + number) / 2.0
}

/// Free the points of the meshes that hang loose. Returns how each swings, by the place of its node. This comes before the model
/// goes to the GPU.
pub fn loosen(model: &mut Model) -> BTreeMap<usize, Loose> {
    let all = model.nodes.iter().enumerate();
    let all = all.filter_map(|(index, node)| Some((index, node.mesh?, freed(node)?)));
    let all: Vec<(usize, usize, Dangly)> = all.collect();
    if all.is_empty() {
        return BTreeMap::new();
    }
    let skeleton = Skeleton::new(model);
    let core = core(model, &skeleton);
    let mut swings = BTreeMap::new();
    for (index, mesh, dangly) in all {
        let Some(mesh) = model.meshes.get_mut(mesh) else {
            continue;
        };
        let (mut points, mut free) = (Vec::new(), Vec::new());
        for part in &mesh.primitives {
            let numbers = &part.mesh.custom[0];
            if numbers.len() == part.mesh.positions.len() {
                points.extend(part.mesh.positions.iter().map(|point| Vec3::from(*point)));
                free.extend(numbers.iter().map(|number| freedom(number[0])));
            }
        }
        let back = skeleton.rest_global(index).inverse();
        let core = core.map(|core| Core {
            from: back.transform_point3(core.from),
            to: back.transform_point3(core.to),
        });
        let up = back.transform_vector3(Vec3::Y).normalize_or(Vec3::Y);
        let (far, tight) = (dangly.displacement, dangly.tightness);
        let layout = Layout::new(&points, &free, far, tight, core, up, Feel::USUAL);
        if layout.is_empty() {
            continue;
        }
        for part in &mut mesh.primitives {
            let numbers = part.mesh.custom[0].clone();
            let count = part.mesh.positions.len();
            let mesh = Arc::make_mut(&mut part.mesh);
            // The first bone is what holds it.
            (mesh.joints, mesh.weights) = (0..count)
                .map(|index| {
                    let free = numbers.get(index).map_or(0.0, |number| freedom(number[0]));
                    let [a, b, c] = layout.shares(Vec3::from(mesh.positions[index]));
                    let bone = |(guide, _): (usize, f32)| guide as u16 + 1;
                    (
                        [0, bone(a), bone(b), bone(c)],
                        [1.0 - free, a.1 * free, b.1 * free, c.1 * free],
                    )
                })
                .unzip();
        }
        swings.insert(index, Arc::new(layout));
    }
    swings
}

/// The head or body of a model, which is the largest of its meshes that do not hang loose, as it stands at rest.
fn core(model: &Model, skeleton: &Skeleton) -> Option<Core> {
    let solid = model.nodes.iter().enumerate().filter_map(|(index, node)| {
        let mesh = model.meshes.get(node.mesh?)?;
        let count: usize = mesh
            .primitives
            .iter()
            .map(|one| one.mesh.positions.len())
            .sum();
        freed(node).is_none().then_some((count, index, node, mesh))
    });
    let (_, index, node, mesh) = solid.max_by_key(|(count, ..)| *count)?;
    let own = skeleton.rest_global(index);
    let bones: Option<Vec<Affine3A>> =
        node.skin
            .and_then(|skin| model.skins.get(skin))
            .map(|skin| {
                let bones = skin.joints.iter().zip(&skin.inverse_bind);
                bones
                    .map(|(joint, inverse)| {
                        skeleton.rest_global(*joint) * Affine3A::from_mat4(*inverse)
                    })
                    .collect()
            });
    let points = mesh.primitives.iter().flat_map(|part| {
        let bones = bones.as_ref();
        part.mesh
            .positions
            .iter()
            .enumerate()
            .map(move |(index, point)| {
                let joint = part
                    .mesh
                    .joints
                    .get(index)
                    .zip(part.mesh.weights.get(index));
                let joint = joint.and_then(|(joints, weights)| {
                    let first = (0..4).max_by(|a, b| weights[*a].total_cmp(&weights[*b]))?;
                    bones?.get(usize::from(joints[first]))
                });
                joint.unwrap_or(&own).transform_point3(Vec3::from(*point))
            })
    });
    let around = siloxide::asset::Aabb::around(points)?;
    let (middle, size) = ((around.min + around.max) / 2.0, around.max - around.min);
    // Arms that are stretched out do not make a body thicker.
    let half = size.x.min(size.z) / 2.0;
    let line = Vec3::Y * (size.y / 2.0 - half).max(0.0);
    (half * 2.0 <= THICKEST).then_some(Core {
        from: middle - line,
        to: middle + line,
    })
}

/// How a mesh in the scene swings, for when the player lets things swing again.
#[derive(Debug, Clone)]
struct Hangs(Loose);

/// Let a mesh in the scene swing.
pub fn hang(tree: &mut Tree, node: NodeId, loose: &Loose) {
    let swings = Tiers::read(tree).swings;
    tree.insert(node, bones(loose, swings));
    tree.insert(node, Hangs(Arc::clone(loose)));
    if let Some(mesh) = tree.get_mut::<Mesh3d>(node) {
        mesh.instance.margin = mesh.instance.margin.max(FURTHEST);
    }
}

fn bones(layout: &Loose, swings: bool) -> Bones3d {
    let bones = Bones3d::new(layout.len() + 1);
    if !swings {
        return bones;
    }
    let (layout, mut locks) = (Arc::clone(layout), Locks::new(layout));
    bones.with_bend(move |place, seconds, bones| {
        locks.go_on(&layout, place, seconds);
        for (bone, offset) in bones.iter_mut().skip(1).zip(locks.offsets(&layout)) {
            *bone = Affine3A::from_translation(offset);
        }
    })
}

/// Let everything swing, or hang stiffly.
pub fn set_all(tree: &mut Tree, swings: bool) {
    let all = tree.iter::<Hangs>();
    let all: Vec<(NodeId, Loose)> = all.map(|(node, own)| (node, own.0.clone())).collect();
    for (node, loose) in all {
        let is_so = tree
            .get::<Bones3d>(node)
            .is_some_and(|own| own.bend.is_some() == swings);
        if !is_so {
            tree.insert(node, bones(&loose, swings));
        }
    }
}

#[cfg(test)]
mod tests {
    use siloxide::asset::{MeshData, ModelMesh, Primitive};

    use super::*;

    fn hair(extras: &str) -> Model {
        let mesh = MeshData {
            positions: vec![[0.0; 3], [0.0, -0.2, 0.0]],
            custom: [vec![[0.0; 4], [1.0, 0.0, 0.0, 0.0]], vec![], vec![]],
            ..MeshData::default()
        };
        Model {
            nodes: vec![ModelNode {
                mesh: Some(0),
                extras: Some(extras.into()),
                ..ModelNode::default()
            }],
            roots: vec![0],
            meshes: vec![ModelMesh {
                primitives: vec![Primitive {
                    mesh: mesh.into(),
                    material: None,
                    extras: None,
                }],
                ..ModelMesh::default()
            }],
            ..Model::default()
        }
    }

    #[test]
    fn points_are_as_free_as_the_file_says() {
        let extras = r#"{"kotor":{"mesh":{"dangly":{"displacement":0.02,"tightness":2.0,"period":1.0,"weight_attribute":"TEXCOORD_2"}}}}"#;
        let mut model = hair(extras);
        let swings = loosen(&mut model);
        assert_eq!(swings[&0].len(), 1);
        let mesh = &model.meshes[0].primitives[0].mesh;
        assert_eq!((mesh.weights[0][0], mesh.weights[1][0]), (1.0, 0.0));
        assert_eq!((mesh.joints[1][1], mesh.weights[1][1]), (1, 1.0));
    }

    #[test]
    fn what_has_no_numbers_or_goes_nowhere_stays_as_it_is() {
        for dangly in [
            r#"{"displacement":0.02,"tightness":2.0}"#,
            r#"{"displacement":0.0,"tightness":2.0,"weight_attribute":"TEXCOORD_2"}"#,
        ] {
            let mut model = hair(&format!(r#"{{"kotor":{{"mesh":{{"dangly":{dangly}}}}}}}"#));
            assert!(loosen(&mut model).is_empty());
            assert!(model.meshes[0].primitives[0].mesh.joints.is_empty());
        }
    }
}
