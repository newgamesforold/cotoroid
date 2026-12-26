// SPDX-License-Identifier: GPL-3.0-or-later
//! Hair, straps, robes and flags that swing on what they hang on.
//!
//! The files say for each point how free it is, and for each mesh how far it may go, how tight it is, and how fast it swings
//! (ADR-0004). The engine swings it like a pendulum around what holds it.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::Deserialize;
use siloxide::asset::{Model, Swing};
use siloxide::prelude::*;
use siloxide::world::Swing3d;

use super::materials::notes;
use super::tiers::Tiers;

/// The files let hair swing by two centimetres. This makes more of it.
const GAIN: f32 = 3.0;
/// The least and the furthest that something swings, in metres.
const LEAST: f32 = 0.004;
const FURTHEST: f32 = 0.6;
/// What moves faster than this was put somewhere else, in metres per second.
const JUMP: f32 = 25.0;
/// The air goes along with whoever wears it but for this share.
const STILL_AIR: f32 = 0.07;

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
    period: f32,
    weight_attribute: Option<String>,
}

/// How something swings.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Spring {
    /// How far, in metres.
    radius: f32,
    /// How often in a second.
    frequency: f32,
    damping: f32,
}

impl Spring {
    fn of(dangly: &Dangly) -> Self {
        let tight = dangly.tightness.clamp(0.0, 12.0);
        let period = dangly.period.clamp(0.0, 12.0);
        Self {
            radius: (dangly.displacement * GAIN).clamp(0.0, FURTHEST),
            frequency: (0.9 + 0.22 * tight + 0.12 * period).clamp(1.0, 3.5),
            damping: (0.28 + 0.035 * tight).clamp(0.28, 0.7),
        }
    }
}

/// Free the points of the meshes that hang loose. Returns how each swings, by the place of its node. This comes before the model
/// goes to the GPU.
pub fn loosen(model: &mut Model) -> BTreeMap<usize, Swing> {
    let mut swings = BTreeMap::new();
    for (index, node) in model.nodes.iter().enumerate() {
        let dangly = notes::<Notes>(node.extras.as_deref()).mesh.dangly;
        let Some((dangly, mesh)) = dangly.zip(node.mesh) else {
            continue;
        };
        let spring = Spring::of(&dangly);
        // Where the converter knows no numbers for the points, the mesh stays as it is.
        let has_numbers = dangly.weight_attribute.as_deref() == Some("TEXCOORD_2");
        if !has_numbers || node.skin.is_some() || spring.radius < LEAST {
            continue;
        }
        let parts = model.meshes.get_mut(mesh);
        for part in parts.into_iter().flat_map(|mesh| &mut mesh.primitives) {
            let numbers = part.mesh.custom[0].clone();
            if numbers.len() != part.mesh.positions.len() {
                continue;
            }
            let free = |index: usize| {
                let own = numbers[index][0].clamp(0.0, 1.0);
                own * (1.0 + own) / 2.0
            };
            let mesh = Arc::make_mut(&mut part.mesh);
            mesh.set_freedom(|index, _| free(index));
            swings
                .entry(index)
                .or_insert_with(|| swing(Swing::of(mesh), &spring, &mesh.positions, &mesh.weights));
        }
    }
    swings
}

fn swing(mut swing: Swing, spring: &Spring, points: &[[f32; 3]], weights: &[[f32; 4]]) -> Swing {
    // How far the freest point is from what holds the mesh: the files give the way it may go in metres.
    let mean = |side: usize| {
        let sum = points
            .iter()
            .zip(weights)
            .fold((Vec3::ZERO, 0.0), |sum, (point, weights)| {
                let share = weights[side].powi(4);
                (sum.0 + Vec3::from(*point) * share, sum.1 + share)
            });
        if sum.1 > 0.0 {
            sum.0 / sum.1
        } else {
            Vec3::ZERO
        }
    };
    let length = mean(0).distance(mean(1)).max(0.02);
    let loose = &mut swing.loose;
    loose.frequency = spring.frequency;
    loose.damping = spring.damping;
    loose.drag = 2.0 * spring.damping * std::f32::consts::TAU * spring.frequency * STILL_AIR;
    loose.gravity = Vec3::ZERO;
    loose.limit = (spring.radius / length).atan();
    loose.jump = JUMP / 60.0;
    swing
}

/// How far a mesh may turn, for when the player lets things swing again.
#[derive(Debug, Clone, Copy)]
struct Limit(f32);

/// Let a mesh in the scene swing.
pub fn hang(tree: &mut Tree, node: NodeId, swing: &Swing) {
    let limit = swing.loose.limit;
    let mut own = swing.clone();
    if !Tiers::read(tree).swings {
        own.loose.limit = 0.0;
    }
    tree.insert(node, Swing3d::new(own));
    tree.insert(node, Limit(limit));
    if let Some(mesh) = tree.get_mut::<Mesh3d>(node) {
        mesh.instance.margin = mesh.instance.margin.max(FURTHEST);
    }
}

/// Let everything swing, or hang stiffly.
pub fn set_all(tree: &mut Tree, swings: bool) {
    let all: Vec<(NodeId, f32)> = tree
        .iter::<Limit>()
        .map(|(node, limit)| (node, limit.0))
        .collect();
    for (node, limit) in all {
        if let Some(own) = tree.get_mut::<Swing3d>(node) {
            own.swing.loose.limit = if swings { limit } else { 0.0 };
        }
    }
}

#[cfg(test)]
mod tests {
    use siloxide::asset::{MeshData, ModelMesh, ModelNode, Primitive};

    use super::*;

    #[test]
    fn a_tight_mesh_swings_fast_and_not_far() {
        let spring = |displacement, tightness| {
            Spring::of(&Dangly {
                displacement,
                tightness,
                ..Dangly::default()
            })
        };
        let (soft, tight) = (spring(0.05, 1.0), spring(0.05, 10.0));
        assert!(soft.frequency < tight.frequency && soft.damping < tight.damping);
        assert!((soft.radius - 0.15).abs() < 1e-6);
        assert_eq!(spring(5.0, 1.0).radius, FURTHEST);
    }

    #[test]
    fn points_are_as_free_as_the_file_says() {
        let mesh = MeshData {
            positions: vec![[0.0; 3], [0.0, -0.5, 0.0]],
            custom: [vec![[0.0; 4], [1.0, 0.0, 0.0, 0.0]], vec![], vec![]],
            ..MeshData::default()
        };
        let extras = r#"{"kotor":{"mesh":{"dangly":{"displacement":0.02,"tightness":2.0,"period":1.0,"weight_attribute":"TEXCOORD_2"}}}}"#;
        let mut model = Model {
            nodes: vec![ModelNode {
                mesh: Some(0),
                extras: Some(extras.into()),
                ..ModelNode::default()
            }],
            meshes: vec![ModelMesh {
                primitives: vec![Primitive {
                    mesh: mesh.into(),
                    material: None,
                    extras: None,
                }],
                ..ModelMesh::default()
            }],
            ..Model::default()
        };
        let swings = loosen(&mut model);
        let own = &swings[&0].loose;
        assert!((own.limit - 0.12_f32.atan()).abs() < 1e-4, "{}", own.limit);
        let weights = &model.meshes[0].primitives[0].mesh.weights;
        assert_eq!((weights[0][1], weights[1][1]), (0.0, 1.0));
    }
}
