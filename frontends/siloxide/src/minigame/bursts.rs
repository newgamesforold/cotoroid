// SPDX-License-Identifier: GPL-3.0-or-later
//! What is seen where a bullet hits and where a craft is destroyed, beside the content's own clips. They are made here, with the sizes
//! and colours of `frontends/godot/scripts/minigame_fx.gd`.

use std::sync::Arc;

use glam::Vec4;
use siloxide::asset::{Curve, Emitter, EmitterShape, Gradient, MeshData, Param, Transform};
use siloxide::prelude::*;
use siloxide::render::{
    Billboard, Instance, Light, MeshId, PackedMesh, ShadowCasting, StandardMaterial,
};
use siloxide::world::{Effect, EffectPart};

/// So many are there at once at most.
const MOST: usize = 16;
const SPARK: Vec3 = Vec3::new(1.0, 0.7, 0.35);

/// Shows them, each kind made when it is first needed.
#[derive(Debug, Default)]
pub struct Bursts {
    hit: Option<Arc<Effect>>,
    /// By the radius in centimetres.
    explosions: Vec<(u32, Arc<Effect>)>,
    shown: Vec<NodeId>,
}

/// How large an explosion a craft of some radius makes, in metres.
fn size_of(radius_mm: i64) -> f32 {
    (radius_mm as f32 / 1000.0 * 0.35).clamp(1.0, 9.0)
}

impl Bursts {
    /// A bullet hit something.
    pub fn hit(&mut self, tree: &mut Tree, parent: NodeId, at: Vec3) {
        if self.hit.is_none() {
            self.hit = made(hit(tree));
        }
        let effect = self.hit.clone();
        self.show(tree, parent, effect, at);
    }

    /// A craft of some radius was destroyed.
    pub fn explosion(&mut self, tree: &mut Tree, parent: NodeId, at: Vec3, radius_mm: i64) {
        let size = size_of(radius_mm);
        let key = (size * 100.0) as u32;
        let known = self.explosions.iter().find(|(own, _)| *own == key);
        let effect = match known {
            Some((_, effect)) => Some(Arc::clone(effect)),
            None => {
                let effect = made(explosion(tree, size));
                self.explosions
                    .extend(effect.clone().map(|effect| (key, effect)));
                effect
            }
        };
        self.show(tree, parent, effect, at);
    }

    fn show(&mut self, tree: &mut Tree, parent: NodeId, effect: Option<Arc<Effect>>, at: Vec3) {
        self.shown.retain(|node| tree.contains(*node));
        if !super::has_effects(tree) {
            return;
        }
        if let Some(effect) = effect.filter(|_| self.shown.len() < MOST) {
            let node = tree.play_effect(parent, &effect, Transform::at(at));
            self.shown.push(node);
        }
    }
}

fn made(effect: Result<Effect, BoxError>) -> Option<Arc<Effect>> {
    effect
        .inspect_err(|error| log::warn!("an effect cannot be shown: {error}"))
        .ok()
        .map(Arc::new)
}

/// A small glowing shape in the colour of its particles.
fn glow(tree: &mut Tree, mesh: &MeshData, billboard: Billboard) -> Result<Instance, BoxError> {
    let renderer = tree.renderer()?;
    let mesh: MeshId = renderer.create_mesh(PackedMesh::new(mesh)?)?;
    let material = StandardMaterial {
        billboard,
        billboard_keep_scale: true,
        vertex_color: true,
        ..StandardMaterial::glow(Vec3::ONE)
    };
    let mut instance = Instance::new(mesh, renderer.create_material(material));
    instance.shadow = ShadowCasting::Off;
    Ok(instance)
}

/// Sparks that fly apart from a middle and fall.
fn sparks(count: u32, seconds: f32, speed: f32, length: f32) -> Emitter {
    let flat = |value: f32| Curve::linear([(0.0, value), (1.0, value)]);
    Emitter {
        amount: count,
        lifetime: seconds,
        lifetime_randomness: 0.4,
        one_shot: true,
        explosiveness: 0.95,
        spread: 180.0,
        velocity: speed * 0.4..=speed,
        gravity: Vec3::Y * -4.0,
        damping: Param::new(speed * 0.3, speed * 0.6),
        align_y: true,
        scale_axes: Some([flat(length * 0.12), flat(length), flat(length * 0.12)]),
        color_ramp: Some(Gradient::new([
            (0.0, Vec3::splat(4.0).extend(1.0)),
            (0.3, (SPARK * 3.0).extend(1.0)),
            (1.0, (SPARK * 0.4).extend(0.0)),
        ])),
        ..Emitter::default()
    }
}

/// A ball of soft fire that swells and fades.
fn fire(count: u32, seconds: f32, size: f32) -> Emitter {
    Emitter {
        amount: count,
        lifetime: seconds,
        lifetime_randomness: 0.4,
        one_shot: true,
        explosiveness: 0.9,
        shape: EmitterShape::Sphere { radius: size * 0.2 },
        spread: 180.0,
        velocity: size * 0.3..=size,
        damping: Param::new(size, size * 1.5),
        scale: Param::new(size * 0.6, size * 1.1).over_life(Curve::linear([
            (0.0, 0.3),
            (0.3, 1.0),
            (1.0, 1.3),
        ])),
        color_ramp: Some(Gradient::new([
            (0.0, Vec4::new(2.5, 2.2, 1.6, 0.9)),
            (0.25, Vec4::new(1.6, 0.8, 0.25, 0.7)),
            (0.6, Vec4::new(0.7, 0.16, 0.04, 0.4)),
            (1.0, Vec4::new(0.05, 0.02, 0.01, 0.0)),
        ])),
        ..Emitter::default()
    }
}

fn flash(size: f32, energy: f32) -> Light {
    Light::omni(Vec3::ZERO, size * 6.0, SPARK, energy)
}

/// A disc whose colour fades out towards its edge.
fn soft_disc() -> MeshData {
    let mut mesh = MeshData::default();
    mesh.positions.push([0.0; 3]);
    mesh.colors.push([1.0; 4]);
    const SIDES: u32 = 16;
    for side in 0..SIDES {
        let (y, x) = (std::f32::consts::TAU * side as f32 / SIDES as f32).sin_cos();
        mesh.positions.push([x / 2.0, y / 2.0, 0.0]);
        // Clear, but as bright.
        mesh.colors.push([1.0, 1.0, 1.0, 0.0]);
        mesh.indices.extend([0, side + 1, (side + 1) % SIDES + 1]);
    }
    mesh.normals = vec![[0.0, 0.0, 1.0]; mesh.positions.len()];
    mesh
}

fn hit(tree: &mut Tree) -> Result<Effect, BoxError> {
    let spark = glow(tree, &MeshData::sphere(0.5, 1.0, 6, 4), Billboard::Off)?;
    let puff = glow(tree, &soft_disc(), Billboard::Full)?;
    Ok(Effect {
        parts: vec![
            EffectPart::flash(flash(0.9, 6.0), 0.25),
            EffectPart::particles(fire(3, 0.4, 0.5), puff),
            EffectPart::particles(sparks(6, 0.8, 5.0, 0.35), spark),
        ],
    })
}

fn explosion(tree: &mut Tree, size: f32) -> Result<Effect, BoxError> {
    let spark = glow(tree, &MeshData::sphere(0.5, 1.0, 6, 4), Billboard::Off)?;
    let puff = glow(tree, &soft_disc(), Billboard::Full)?;
    Ok(Effect {
        parts: vec![
            EffectPart::flash(flash(size, 12.0), 0.6),
            EffectPart::particles(fire(24, 1.1, size), puff),
            EffectPart::particles(sparks(40, 1.4, size * 5.0, size * 0.3), spark),
        ],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_larger_craft_makes_a_larger_explosion_within_limits() {
        assert_eq!(size_of(0), 1.0);
        assert_eq!(size_of(10_000), 3.5);
        assert_eq!(size_of(500_000), 9.0);
    }
}
