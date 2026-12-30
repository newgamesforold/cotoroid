// SPDX-License-Identifier: GPL-3.0-or-later
//! Hair, straps, robes and flags that swing on what they hang on.
//!
//! The files say for each point how free it is, and for each mesh how far it may go, how tight it is, and how fast it swings
//! (ADR-0004). The engine swings it like a pendulum around what holds it.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::Deserialize;
use siloxide::asset::{Model, ModelNode, Swing};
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

/// A mesh that hangs loose.
#[derive(Debug, Clone)]
pub struct Loose {
    swing: Swing,
    spring: Spring,
    /// The middle of what holds it, in its own space.
    held_at: Vec3,
}

/// Whether the mesh of a node hangs loose.
#[must_use]
pub fn is_loose(node: &ModelNode) -> bool {
    freed(node).is_some()
}

/// What the file says about how the mesh of a node swings, if it does.
fn freed(node: &ModelNode) -> Option<Spring> {
    let dangly = notes::<Notes>(node.extras.as_deref()).mesh.dangly?;
    let spring = Spring::of(&dangly);
    // Where the converter knows no numbers for the points, the mesh stays as it is.
    let has_numbers = dangly.weight_attribute.as_deref() == Some("TEXCOORD_2");
    (has_numbers && node.skin.is_none() && spring.radius >= LEAST).then_some(spring)
}

/// Free the points of the meshes that hang loose. Returns how each swings, by the place of its node. This comes before the model
/// goes to the GPU.
pub fn loosen(model: &mut Model) -> BTreeMap<usize, Loose> {
    let mut swings = BTreeMap::new();
    for (index, node) in model.nodes.iter().enumerate() {
        let Some((spring, mesh)) = freed(node).zip(node.mesh) else {
            continue;
        };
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
                .or_insert_with(|| loose(Swing::of(mesh), spring, &mesh.positions, &mesh.weights));
        }
    }
    swings
}

fn loose(mut swing: Swing, spring: Spring, points: &[[f32; 3]], weights: &[[f32; 4]]) -> Loose {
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
    let held_at = mean(0);
    let length = held_at.distance(mean(1)).max(0.02);
    let loose = &mut swing.loose;
    loose.frequency = spring.frequency;
    loose.damping = spring.damping;
    loose.drag = 2.0 * spring.damping * std::f32::consts::TAU * spring.frequency * STILL_AIR;
    loose.gravity = Vec3::ZERO;
    loose.limit = (spring.radius / length).atan();
    loose.jump = JUMP / 60.0;
    Loose {
        swing,
        spring,
        held_at,
    }
}

/// How strongly something flutters. It does so only while it swings: nothing here is moved by wind.
///
/// The engine turns the whole mesh and does not say how fast. So the same spring is worked out here once more, for one point of it.
#[derive(Debug, Clone)]
struct Flutter {
    spring: Spring,
    held_at: Vec3,
    /// Where what holds it was, how fast that was, and how fast it got faster.
    last: Option<Vec3>,
    speed: Vec3,
    push: Vec3,
    /// How far its free end is from where it hangs at rest, and how fast that is.
    offset: Vec3,
    offset_speed: Vec3,
    phase: f32,
    /// From 0 to 1.
    strength: f32,
}

/// How far something flutters at most, as a share of how far it swings.
const FLUTTER: f32 = 0.05;
/// It does so when it swings with this share of its fastest.
const FLUTTER_FULL: f32 = 0.25;
/// In radians a second.
const FLUTTER_SPEED: f32 = 3.1;
/// How long it takes until it flutters or no longer does, in seconds.
const FLUTTER_SECONDS: f32 = 0.3;
/// Weaker than this, it is still.
const FLUTTER_LEAST: f32 = 0.01;
/// What holds it moves unevenly from frame to frame, which this evens out, in seconds.
const PUSH_SECONDS: f32 = 0.05;
const PUSH_MOST: f32 = 60.0;
const PUSH_SHARE: f32 = 0.2;
/// The longest step of the spring, and the longest frame that counts, in seconds.
const STEP: f32 = 1.0 / 90.0;
const LONGEST: f32 = 0.05;

impl Flutter {
    fn new(loose: &Loose, phase: f32) -> Self {
        Self {
            spring: loose.spring,
            held_at: loose.held_at,
            last: None,
            speed: Vec3::ZERO,
            push: Vec3::ZERO,
            offset: Vec3::ZERO,
            offset_speed: Vec3::ZERO,
            phase,
            strength: 0.0,
        }
    }

    /// Go on for some seconds. `held` is where what holds it is now.
    fn go_on(&mut self, held: Vec3, seconds: f32) {
        let last = self.last.replace(held).unwrap_or(held);
        if seconds <= 0.0 || seconds > LONGEST {
            (self.speed, self.push) = (Vec3::ZERO, Vec3::ZERO);
            return;
        }
        let speed = (held - last) / seconds;
        if speed.length() > JUMP {
            // It was put somewhere else.
            (self.speed, self.push) = (Vec3::ZERO, Vec3::ZERO);
            (self.offset, self.offset_speed) = (Vec3::ZERO, Vec3::ZERO);
            self.strength = 0.0;
            return;
        }
        let reaches = |time: f32| 1.0 - (-seconds / time).exp();
        let push = ((speed - self.speed) / seconds).clamp_length_max(PUSH_MOST);
        self.push = self.push.lerp(push, reaches(PUSH_SECONDS));
        self.speed = speed;
        let turns = self.spring.frequency * std::f32::consts::TAU;
        let brake = 2.0 * self.spring.damping * turns;
        let steps = (seconds / STEP).ceil();
        let step = seconds / steps;
        for _ in 0..steps as usize {
            let pull = -self.push * PUSH_SHARE
                - speed * brake * STILL_AIR
                - self.offset * turns * turns
                - self.offset_speed * brake;
            self.offset_speed += pull * step;
            self.offset += self.offset_speed * step;
        }
        self.offset = self.offset.clamp_length_max(self.spring.radius * 1.5);
        let fast = FLUTTER_FULL * self.spring.radius * turns;
        let wanted = (self.offset_speed.length() / fast).min(1.0);
        self.strength += (wanted - self.strength) * reaches(FLUTTER_SECONDS);
        self.phase = (self.phase + FLUTTER_SPEED * seconds) % (std::f32::consts::TAU * 50.0);
    }

    /// How far it flutters, in metres, and how far that has gone on, for the shader.
    fn shown(&self) -> Vec2 {
        if self.strength < FLUTTER_LEAST {
            return Vec2::ZERO;
        }
        Vec2::new(self.spring.radius * FLUTTER * self.strength, self.phase)
    }
}

/// Let everything that swings flutter a little.
pub fn flutter(tree: &mut Tree, delta: f32) {
    let all: Vec<NodeId> = tree.iter::<Flutter>().map(|(node, _)| node).collect();
    for node in all {
        if !tree.is_shown(node) {
            continue;
        }
        let (place, seconds) = (tree.global_transform(node), delta * tree.speed_at(node));
        let Some(own) = tree.get_mut::<Flutter>(node) else {
            continue;
        };
        let before = own.shown();
        own.go_on(place.transform_point3(own.held_at), seconds);
        let now = own.shown();
        if now != before
            && let Some(mesh) = tree.get_mut::<Mesh3d>(node)
        {
            mesh.set_value("flutter", now);
        }
    }
}

/// How far a mesh may turn, for when the player lets things swing again.
#[derive(Debug, Clone, Copy)]
struct Limit(f32);

/// Let a mesh in the scene swing.
pub fn hang(tree: &mut Tree, node: NodeId, loose: &Loose) {
    let limit = loose.swing.loose.limit;
    // Two of them do not flutter in step.
    let phase = tree.iter::<Flutter>().count() as f32 * 2.4;
    tree.insert(node, Flutter::new(loose, phase));
    let mut own = loose.swing.clone();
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
        if !swings && let Some(mesh) = tree.get_mut::<Mesh3d>(node) {
            mesh.set_value("flutter", Vec2::ZERO);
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
    fn it_flutters_only_while_it_swings() {
        let loose = Loose {
            swing: Swing::new(Vec3::ZERO, Vec3::NEG_Y),
            spring: Spring {
                radius: 0.06,
                frequency: 1.5,
                damping: 0.3,
            },
            held_at: Vec3::ZERO,
        };
        let mut own = Flutter::new(&loose, 0.0);
        let frame = 1.0 / 60.0;
        for _ in 0..60 {
            own.go_on(Vec3::ONE, frame);
        }
        assert_eq!(own.shown(), Vec2::ZERO, "nobody moves");
        let mut most: f32 = 0.0;
        for step in 0..60 {
            let at = (step as f32 * frame * 6.0).sin() * 0.3;
            own.go_on(Vec3::new(1.0 + at, 1.0, 1.0), frame);
            most = most.max(own.shown().x);
        }
        assert!(most > 0.0005 && most <= 0.06 * FLUTTER, "{most}");
        let held = own.shown();
        own.go_on(Vec3::ONE, 0.0);
        assert_eq!(own.shown(), held, "the clock is held");
        for _ in 0..600 {
            own.go_on(Vec3::ONE, frame);
        }
        assert_eq!(own.shown(), Vec2::ZERO, "it has come to rest");
        own.go_on(Vec3::ONE * 50.0, frame);
        assert_eq!(own.shown(), Vec2::ZERO, "it was put somewhere else");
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
        let own = &swings[&0].swing.loose;
        assert!((own.limit - 0.12_f32.atan()).abs() < 1e-4, "{}", own.limit);
        let weights = &model.meshes[0].primitives[0].mesh.weights;
        assert_eq!((weights[0][1], weights[1][1]), (0.0, 1.0));
    }
}
