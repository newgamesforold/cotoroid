// SPDX-License-Identifier: GPL-3.0-or-later
//! Hair, straps, robes and flags that swing on what they hang on.
//!
//! The files say for each point how free it is, and for each mesh how far it may go and how tight it is (ADR-0004). How it moves is
//! in [`locks`](super::locks). Each guide there is a bone of the mesh, and its points follow the three nearest.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use glam::Affine3A;
use serde::Deserialize;
use siloxide::asset::{MeshData, Model, ModelNode, Skeleton};
use siloxide::prelude::*;
use siloxide::world::Bones3d;

use super::locks::{Core, Feel, Layout, Locks};
use super::materials::notes;
use super::skin::Skin;
use super::tiers::Tiers;

/// What goes less far than this stays as it is, in metres.
const LEAST: f32 = 0.0013;
/// No point goes further than this, in metres.
const FURTHEST: f32 = 0.6;
/// What is thicker than this is no head or body that something could go into, in metres.
const THICKEST: f32 = 0.8;

/// What is taller than this is more than a head, in metres.
const TALLEST_HEAD: f32 = 0.6;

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
    let solid = Solid::of(model, &skeleton);
    let core = solid.as_ref().and_then(Solid::core);
    let mut skins = BTreeMap::new();
    let mut swings = BTreeMap::new();
    for (index, mesh, dangly) in all {
        let Some(mesh) = model.meshes.get_mut(mesh) else {
            continue;
        };
        let (mut points, mut free) = (Vec::new(), Vec::new());
        let mut edges = BTreeSet::new();
        for part in &mesh.primitives {
            let numbers = &part.mesh.custom[0];
            if numbers.len() == part.mesh.positions.len() {
                edges.extend(edges_of(&part.mesh, points.len()));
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
        let mut layout = Layout::new(&points, &free, far, tight, core, up, Feel::USUAL);
        if layout.is_empty() {
            continue;
        }
        if let Some((solid, head)) = solid
            .as_ref()
            .and_then(|solid| Some((solid, solid.head_of(&skeleton, index)?)))
        {
            let skin = skins
                .entry(head)
                .or_insert_with(|| Skin::new(&solid.triangles(&skeleton, head)).map(Arc::new));
            if let Some(skin) = skin {
                let to_skin = skeleton.rest_global(index);
                layout.keep_off(Arc::clone(skin), to_skin, &points, &free, edges);
            }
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

/// The edges of the triangles of a mesh, by the numbers of their points, counted from `first`.
fn edges_of(mesh: &MeshData, first: usize) -> impl Iterator<Item = (usize, usize)> + '_ {
    let count = mesh.positions.len();
    let triangles = mesh.indices.as_chunks::<3>().0.iter();
    triangles
        .map(|corners| [corners[0], corners[1], corners[2]].map(|corner| corner as usize))
        .filter(move |corners| corners.iter().all(|corner| *corner < count))
        .flat_map(|[a, b, c]| [(a, b), (b, c), (c, a)])
        .map(move |(a, b)| (first + a.min(b), first + a.max(b)))
}

/// The head or body of a model, which is the largest of its meshes that do not hang loose, as it stands at rest.
struct Solid {
    /// Each point, and the node that moves it most.
    points: Vec<(Vec3, usize)>,
    triangles: Vec<[usize; 3]>,
    low: Vec3,
    high: Vec3,
}

impl Solid {
    fn of(model: &Model, skeleton: &Skeleton) -> Option<Self> {
        let solid = model.nodes.iter().enumerate().filter_map(|(index, node)| {
            let mesh = model.meshes.get(node.mesh?)?;
            let parts = mesh.primitives.iter();
            let count: usize = parts.map(|one| one.mesh.positions.len()).sum();
            freed(node).is_none().then_some((count, index, node, mesh))
        });
        let (_, index, node, mesh) = solid.max_by_key(|(count, ..)| *count)?;
        let own = (skeleton.rest_global(index), index);
        let skin = node.skin.and_then(|skin| model.skins.get(skin));
        let bones = skin.map(|skin| {
            let bones = skin.joints.iter().zip(&skin.inverse_bind);
            let bones = bones.map(|(joint, inverse)| {
                let bone = skeleton.rest_global(*joint) * Affine3A::from_mat4(*inverse);
                (bone, *joint)
            });
            bones.collect::<Vec<_>>()
        });
        let (mut points, mut triangles) = (Vec::new(), Vec::new());
        for part in &mesh.primitives {
            let (mesh, first) = (&part.mesh, points.len());
            points.extend(mesh.positions.iter().enumerate().map(|(index, point)| {
                let bone = mesh.joints.get(index).zip(mesh.weights.get(index));
                let bone = bone.and_then(|(joints, weights)| {
                    let most = (0..4).max_by(|a, b| weights[*a].total_cmp(&weights[*b]))?;
                    bones.as_ref()?.get(usize::from(joints[most]))
                });
                let (bone, node) = bone.unwrap_or(&own);
                (bone.transform_point3(Vec3::from(*point)), *node)
            }));
            let corners = mesh.indices.as_chunks::<3>().0.iter();
            let corners =
                corners.map(|one| [one[0], one[1], one[2]].map(|one| first + one as usize));
            let count = points.len();
            triangles.extend(corners.filter(|one| one.iter().all(|corner| *corner < count)));
        }
        let around = siloxide::asset::Aabb::around(points.iter().map(|(point, _)| *point))?;
        Some(Self {
            points,
            triangles,
            low: around.min,
            high: around.max,
        })
    }

    fn core(&self) -> Option<Core> {
        let (middle, size) = ((self.low + self.high) / 2.0, self.high - self.low);
        // Arms that are stretched out do not make a body thicker.
        let half = size.x.min(size.z) / 2.0;
        let line = Vec3::Y * (size.y / 2.0 - half).max(0.0);
        (half * 2.0 <= THICKEST).then_some(Core {
            from: middle - line,
            to: middle + line,
        })
    }

    /// What of it is the head that a mesh hangs on: all below this node, or all of it. `None` if the mesh is no hair.
    ///
    /// Only a head keeps its form. Legs under a robe do not stay where they are at rest.
    fn head_of(&self, skeleton: &Skeleton, mesh: usize) -> Option<Option<usize>> {
        if self.high.y - self.low.y <= TALLEST_HEAD {
            return Some(None);
        }
        let mut above = std::iter::successors(Some(mesh), |node| skeleton.parent(*node));
        let head = above.find(|node| {
            let name = skeleton.name(*node).to_ascii_lowercase();
            name.starts_with("head")
        });
        head.map(Some)
    }

    /// The triangles that belong to a head.
    fn triangles(&self, skeleton: &Skeleton, head: Option<usize>) -> Vec<[Vec3; 3]> {
        let belongs = |corner: usize| {
            let node = self.points[corner].1;
            let mut above = std::iter::successors(Some(node), |node| skeleton.parent(*node));
            head.is_none_or(|head| above.any(|node| node == head))
        };
        let own = self.triangles.iter();
        own.filter(|one| one.iter().all(|corner| belongs(*corner)))
            .map(|one| one.map(|corner| self.points[corner].0))
            .collect()
    }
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
        for (bone, offset) in bones.iter_mut().skip(1).zip(locks.offsets()) {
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
    use siloxide::asset::{ModelMesh, Primitive};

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
    fn hair_on_a_head_stays_off_its_skin() {
        let extras = r#"{"kotor":{"mesh":{"dangly":{"displacement":0.02,"tightness":1.0,"weight_attribute":"TEXCOORD_2"}}}}"#;
        let mut model = hair(extras);
        // A lock that hangs from above in front of a ball.
        let lock = Arc::make_mut(&mut model.meshes[0].primitives[0].mesh);
        lock.positions = vec![
            [0.0, 0.1, -0.1015],
            [0.0, 0.05, -0.1015],
            [0.0, 0.0, -0.1015],
        ];
        lock.custom[0] = vec![[0.0; 4], [0.6, 0.0, 0.0, 0.0], [1.0, 0.0, 0.0, 0.0]];
        let ball = super::super::skin::tests::ball(0.1);
        let head = MeshData {
            positions: ball
                .iter()
                .flatten()
                .map(|point| point.to_array())
                .collect(),
            indices: (0..ball.len() as u32 * 3).collect(),
            ..MeshData::default()
        };
        model.nodes.push(ModelNode {
            mesh: Some(1),
            ..ModelNode::default()
        });
        model.roots.push(1);
        model.meshes.push(ModelMesh {
            primitives: vec![Primitive {
                mesh: head.into(),
                material: None,
                extras: None,
            }],
            ..ModelMesh::default()
        });
        let layout = loosen(&mut model).remove(&0).expect("it hangs loose");
        let mut locks = Locks::new(&layout);
        let mut nearest = f32::INFINITY;
        for frame in 0..120 {
            // They walk forwards and turn, so that it is blown into the face.
            let time = frame as f32 / 60.0;
            let place = Affine3A::from_rotation_translation(
                Quat::from_rotation_y((time * 7.0).sin() * 0.6),
                Vec3::NEG_Z * time * time * 4.0,
            );
            locks.go_on(&layout, &place, 1.0 / 60.0);
            let offsets: Vec<Vec3> = locks.offsets().collect();
            let end = Vec3::new(0.0, 0.0, -0.1015);
            let shares = layout.shares(end);
            let end = end
                + shares
                    .map(|(guide, share)| offsets[guide] * share)
                    .iter()
                    .sum::<Vec3>();
            nearest = nearest.min(end.length() - 0.1);
        }
        assert!(nearest < 0.0013, "it is pressed to the face: {nearest}");
        assert!(nearest > -0.0002, "it does not go in: {nearest}");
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
