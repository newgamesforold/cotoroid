// SPDX-License-Identifier: GPL-3.0-or-later
//! The smoke in the scene behind the menu, and the motes that fall through it. The numbers are those of
//! `frontends/godot/scripts/title_backdrop.gd`.

use glam::Vec4;
use siloxide::asset::{
    Curve, Emitter, EmitterShape, Gradient, MeshData, Param, Transform, Turbulence,
};
use siloxide::prelude::*;
use siloxide::render::{Billboard, Instance, PackedMesh, ShadowCasting, StandardMaterial};
use siloxide::world::SharedMaterial;

use crate::area::light::{self, BAKED};
use crate::area::models::AreaModel;
use crate::area::room_light::stored;
use crate::area::sprites;

/// What the emitters of the smoke are called, whatever number follows. Beside them there is a thin mist on the floor.
const SMOKE: &str = "fx_puffysand";
/// The smoke is a dark grey that hardly shows in front of black. This lifts its colour, as it is stored, and its alpha.
const TINT: Vec4 = Vec4::new(3.0, 3.1, 3.4, 1.5);

const MOTES: u32 = 18;
/// How large a mote is with the shine around it, in metres.
const MOTE_SIZE: f32 = 0.072;
/// In seconds.
const MOTE_LIFE: f32 = 14.0;
/// The box in which they are born: its middle and its size.
const MOTES_AT: Vec3 = Vec3::new(0.0, 1.6, -1.0);
const MOTES_BOX: Vec3 = Vec3::new(5.0, 2.4, 2.5);
/// As light.
const MOTE_COLOR: Vec3 = Vec3::new(0.45, 0.7, 1.0);
/// How far from the middle of a mote, as a share of its radius, how much of it is there: a small core in a wide shine.
const MOTE_RINGS: [(f32, f32); 3] = [(0.12, 0.75), (0.35, 0.12), (1.0, 0.0)];

/// The motes, which take from the GPU what is theirs when they go.
#[derive(Debug)]
struct Motes {
    mesh: siloxide::render::MeshId,
    _material: SharedMaterial,
}

impl Behavior for Motes {
    fn exit(&mut self, tree: &mut Tree, _: NodeId) {
        if let Ok(renderer) = tree.renderer() {
            renderer.remove_mesh(self.mesh);
        }
    }
}

/// Let the emitters of a scene that has just been put there smoke.
pub fn light_up(tree: &mut Tree, node: NodeId, model: &AreaModel) {
    sprites::attach(tree, node, model, BAKED);
    let names = model
        .model
        .model
        .nodes
        .iter()
        .map(|part| part.name.as_str());
    let is_smoke = |name: &&str| {
        let start = name.get(..SMOKE.len());
        start.is_some_and(|start| start.eq_ignore_ascii_case(SMOKE))
    };
    for name in names.filter(is_smoke) {
        let Some(bone) = tree.bone_node(node, name) else {
            continue;
        };
        if let Some(Particles3d { particles, .. }) = tree.get_mut(bone) {
            let ramp = &mut particles.emitter.color_ramp;
            *ramp = ramp.take().map(|ramp| lifted(&ramp));
        }
    }
}

/// The colours of the smoke as they are shown. Amounts of light are multiplied, not the numbers that are stored.
fn lifted(ramp: &Gradient) -> Gradient {
    let by = light::linear(TINT.truncate());
    const STEPS: usize = 16;
    Gradient::new((0..=STEPS).map(|step| {
        let at = step as f32 / STEPS as f32;
        let color = ramp.sample(at);
        let shown = stored(light::linear(color.truncate()) * by);
        (at, shown.extend((color.w * TINT.w).min(1.0)))
    }))
}

/// Let a few faint motes fall through the smoke.
pub fn add_motes(tree: &mut Tree, parent: NodeId) -> Result<NodeId, BoxError> {
    let material = tree.share_material(StandardMaterial {
        billboard: Billboard::Full,
        billboard_keep_scale: true,
        vertex_color: true,
        ..StandardMaterial::glow(Vec3::ONE)
    })?;
    let mesh = tree.renderer()?.create_mesh(PackedMesh::new(&mote())?)?;
    let instance = Instance {
        layers: BAKED,
        shadow: ShadowCasting::Off,
        margin: MOTE_SIZE,
        ..Instance::new(mesh, material.id())
    };
    let node = tree.spawn_3d(parent, "motes", Transform::at(MOTES_AT));
    tree.insert(node, Particles3d::new(falling(), instance));
    tree.attach(
        node,
        Motes {
            mesh,
            _material: material,
        },
    );
    Ok(node)
}

fn falling() -> Emitter {
    let color = |alpha: f32| MOTE_COLOR.extend(alpha);
    let flat = Curve::linear([(0.0, MOTE_SIZE), (1.0, MOTE_SIZE)]);
    Emitter {
        amount: MOTES,
        lifetime: MOTE_LIFE,
        preprocess: MOTE_LIFE,
        shape: EmitterShape::Box {
            extents: MOTES_BOX * 0.5,
        },
        direction: Vec3::new(0.15, -1.0, 0.0),
        spread: 25.0,
        velocity: 0.05..=0.14,
        gravity: Vec3::ZERO,
        turbulence: Some(Turbulence {
            strength: 0.4,
            speed_random: 0.3,
            ..Turbulence::default()
        }),
        scale: Param::new(0.6, 1.2),
        scale_axes: Some([flat.clone(), flat.clone(), flat]),
        color_ramp: Some(Gradient::new([
            (0.0, color(0.0)),
            (0.2, color(0.4)),
            (0.75, color(0.3)),
            (1.0, color(0.0)),
        ])),
        ..Emitter::default()
    }
}

/// A disc one metre across that shines in its middle.
fn mote() -> MeshData {
    const SIDES: u32 = 16;
    let mut mesh = MeshData::default();
    mesh.positions.push([0.0; 3]);
    mesh.colors.push([1.0; 4]);
    for (ring, (radius, alpha)) in (0_u32..).zip(MOTE_RINGS) {
        for side in 0..SIDES {
            let (y, x) = (std::f32::consts::TAU * side as f32 / SIDES as f32).sin_cos();
            mesh.positions
                .push([x * radius * 0.5, y * radius * 0.5, 0.0]);
            mesh.colors.push([1.0, 1.0, 1.0, alpha]);
            let next = (side + 1) % SIDES;
            let outer = 1 + ring * SIDES;
            if ring == 0 {
                mesh.indices.extend([0, outer + side, outer + next]);
            } else {
                let inner = outer - SIDES;
                mesh.indices.extend([
                    inner + side,
                    outer + side,
                    outer + next,
                    inner + side,
                    outer + next,
                    inner + next,
                ]);
            }
        }
    }
    mesh.normals = vec![[0.0, 0.0, 1.0]; mesh.positions.len()];
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_smoke_is_lifted_and_black_smoke_stays_black() {
        let grey = Vec3::splat(0.1).extend(0.5);
        let ramp = Gradient::new([(0.0, grey), (1.0, Vec4::new(0.0, 0.0, 0.0, 0.9))]);
        let lifted = lifted(&ramp);
        let [first, last] = [0.0, 1.0].map(|at| lifted.sample(at));
        assert!(
            first.x > 0.3 && first.x < first.z && first.z < 0.6,
            "{first}"
        );
        assert!((first.w - 0.75).abs() < 1e-4, "{first}");
        assert!(
            last.truncate().max_element() < 1e-4 && last.w <= 1.0,
            "{last}"
        );
    }
}
