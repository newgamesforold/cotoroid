// SPDX-License-Identifier: GPL-3.0-or-later
//! The suns of outdoor areas. They are lamps of the sky's model that reach over everything: some light the ground that has no light
//! map, and some only who moves. They are always lit, and the more of their light arrives, the less is needed of the light that
//! keeps people from looking flat.

use siloxide::asset::{Aabb, AlphaMode};
use siloxide::gpu::Cull;
use siloxide::prelude::*;
use siloxide::render::LightKind;
use siloxide::world::{LampKind, LampWeight};

use super::cast::Part;
use super::light::{
    ACTOR_LAMP_DECAY, ACTORS, BAKED, FLOOR, MAX_MULTIPLIER, SUNLIT, fitted_energy, linear,
    luminance, original_strength,
};
use super::materials::{is_glow, is_light_mapped, notes};
use super::models::Lamp;
use super::shadows;

/// A lamp that lights the rooms and reaches so far, in metres, is a sun.
const SUN_RADIUS: f32 = 1000.0;
/// One that only lights who moves is one from here on.
const FAR_RADIUS: f32 = 100.0;
/// Nearer than this share of its radius, such a lamp is equally bright everywhere.
const FLAT: f32 = 0.1;
/// This much always stays of the light that keeps people from looking flat. Without any, the side away from the sun is too dark.
const LEAST_FILL: f32 = 0.25;
/// How fast it comes and goes, in shares a second.
const FILL_RATE: f32 = 2.0;

const FOR_ROOMS: i32 = 1;
const FOR_ACTORS: i32 = 2;

/// What a far lamp is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Sun,
    /// It only lights who moves.
    Far,
}

fn kind(lamp: &Lamp) -> Option<Kind> {
    if luminance(Vec3::from(lamp.color)) <= 0.0 {
        return None;
    }
    if lamp.radius >= SUN_RADIUS && lamp.dynamic_type == FOR_ROOMS && !lamp.ambient_only {
        return Some(Kind::Sun);
    }
    (lamp.radius >= FAR_RADIUS && lamp.dynamic_type == FOR_ACTORS).then_some(Kind::Far)
}

/// The suns of the present area.
#[derive(Debug)]
pub struct Suns {
    /// Each with how much of its light arrives.
    suns: Vec<(NodeId, f32)>,
    /// What those that have no direction add to the ambient light, as it is stored.
    pub ambient: Vec3,
    /// The share that is there now of the light that keeps people from looking flat.
    fill: f32,
}

impl Default for Suns {
    fn default() -> Self {
        Self {
            suns: Vec::new(),
            ambient: Vec3::ZERO,
            fill: 1.0,
        }
    }
}

#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(default)]
struct MeshNotes {
    mesh: Option<SelfLit>,
}

#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(default)]
struct SelfLit {
    self_illum: Option<serde_json::Value>,
}

impl Suns {
    /// Find them, once all rooms are there, and light what they light.
    pub fn settle(tree: &mut Tree, rooms: &[&Part]) -> Self {
        let mut lamps = Vec::new();
        for room in rooms.iter().filter(|room| !room.model.light_mapped) {
            let lamps_of = room.model.lamps.iter();
            for (bone, lamp) in lamps_of.filter(|(_, lamp)| lamp.radius > 0.0) {
                let Some(kind) = kind(lamp) else { continue };
                if let Some(node) = tree.bone_node(room.node, bone) {
                    lamps.push((node, lamp.clone(), kind));
                }
            }
        }
        let mut out = Self::default();
        let has_suns = lamps.iter().any(|(_, _, own)| *own == Kind::Sun);
        let (ground, baked) = grounds(tree, rooms);
        for floor in &ground {
            if let Some(mesh) = tree.get_mut::<Mesh3d>(floor.node) {
                // The lamps near it reach sunlit ground as they reach the other rooms.
                if has_suns {
                    mesh.instance.layers = BAKED | SUNLIT;
                } else {
                    mesh.instance.layers |= FLOOR;
                }
            }
            if has_suns && floor.is_solid {
                shadows::shade(tree, floor.node, floor.cull);
            }
        }
        if lamps.is_empty() {
            return out;
        }
        let ground: Vec<(NodeId, Aabb)> = ground.iter().map(|it| (it.node, it.bounds)).collect();
        let whole = |parts: &[(NodeId, Aabb)]| {
            let all = parts.iter().map(|(_, bounds)| *bounds);
            all.reduce(Aabb::union).map(|bounds| bounds.center())
        };
        let (lit, middle) = (whole(&ground), whole(&baked).or_else(|| whole(&ground)));
        for (node, lamp, own) in lamps {
            let to = match own {
                Kind::Sun => lit,
                Kind::Far => middle,
            };
            let Some(to) = to else { continue };
            out.light(tree, node, &lamp, own, to);
        }
        out
    }

    fn light(&mut self, tree: &mut Tree, node: NodeId, lamp: &Lamp, own: Kind, to: Vec3) {
        let place = Vec3::from(tree.global_transform(node).translation);
        let distance = place.distance(to);
        let (multiplier, arrives) = match own {
            Kind::Sun => (
                lamp.multiplier.max(0.0),
                original_strength(distance, lamp.radius),
            ),
            Kind::Far if distance >= lamp.radius => {
                (lamp.multiplier.clamp(0.0, MAX_MULTIPLIER), 0.0)
            }
            Kind::Far => (
                lamp.multiplier.clamp(0.0, MAX_MULTIPLIER),
                original_strength(distance, lamp.radius),
            ),
        };
        if lamp.ambient_only {
            self.ambient += Vec3::from(lamp.color) * multiplier * arrives;
            tree.remove::<Light3d>(node);
            return;
        }
        let is_flat = own == Kind::Sun || distance < lamp.radius * FLAT;
        let Some(Light3d(light)) = tree.get_mut(node) else {
            return;
        };
        if let LightKind::Omni { decay, .. } = &mut light.kind {
            *decay = if is_flat { 0.0 } else { ACTOR_LAMP_DECAY };
        }
        light.energy = if is_flat {
            multiplier * arrives
        } else {
            fitted_energy(lamp.radius, multiplier)
        };
        light.layers = match own {
            Kind::Sun => ACTORS | SUNLIT,
            Kind::Far => ACTORS,
        };
        if own == Kind::Sun {
            light.specular = 0.0;
        }
        light.fade = None;
        // It reaches too far for a shadow of its own: see `shadows`.
        light.shadow = None;
        let always = LampWeight {
            importance: f32::INFINITY,
            kind: LampKind::Room,
        };
        tree.insert(node, always);
        let color = luminance(linear(Vec3::from(lamp.color)));
        self.suns.push((node, color * multiplier * arrives));
    }

    /// Whether a lamp is one of them.
    #[must_use]
    pub fn has(&self, node: NodeId) -> bool {
        self.suns.iter().any(|(sun, _)| *sun == node)
    }

    /// The share that is there now of the light that keeps people from looking flat.
    pub fn fill(&mut self, tree: &Tree, delta: f32) -> f32 {
        let shown = self
            .suns
            .iter()
            .filter(|(node, _)| tree.contains(*node) && tree.is_shown(*node));
        let arrives: f32 = shown.map(|(_, arrives)| arrives).sum();
        let wanted = (1.0 - arrives).clamp(LEAST_FILL, 1.0);
        let step = delta * FILL_RATE;
        self.fill += (wanted - self.fill).clamp(-step, step);
        self.fill
    }
}

/// A mesh of a room without a light map.
#[derive(Debug, Clone, Copy)]
struct Floor {
    node: NodeId,
    bounds: Aabb,
    /// Nothing is seen through it.
    is_solid: bool,
    cull: Cull,
}

/// Meshes with a light map, with their bounds in the world.
type Baked = Vec<(NodeId, Aabb)>;

/// The meshes of the rooms without a light map that are not the sky, and those with one.
fn grounds(tree: &Tree, rooms: &[&Part]) -> (Vec<Floor>, Baked) {
    let (mut ground, mut baked) = (Vec::new(), Vec::new());
    for room in rooms {
        let model = &room.model.model.model;
        for (node, bone, part) in room.model.parts(tree, room.node) {
            let own = &model.nodes[bone];
            let material = part.material.and_then(|index| model.materials.get(index));
            let has_light = material.is_some_and(is_light_mapped);
            // What glows by itself is the sky, or is painted behind the windows.
            let glows = notes::<MeshNotes>(own.extras.as_deref()).mesh;
            let glows = glows.is_some_and(|mesh| mesh.self_illum.is_some());
            let Some(bounds) = part.mesh.bounds() else {
                continue;
            };
            let bounds = bounds.transformed(&tree.global_transform(node));
            if has_light {
                baked.push((node, bounds));
            } else if !glows && !material.is_some_and(is_glow) {
                ground.push(Floor {
                    node,
                    bounds,
                    is_solid: material.is_none_or(|it| it.alpha == AlphaMode::Opaque),
                    cull: if material.is_some_and(|it| it.double_sided) {
                        Cull::None
                    } else {
                        Cull::Back
                    },
                });
            }
        }
    }
    (ground, baked)
}
