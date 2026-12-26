// SPDX-License-Identifier: GPL-3.0-or-later
//! Shows that one can do something with what is under the mouse: a golden line around it, a glow all over a door, and a ring where
//! the thing itself has nothing to see.

use siloxide::asset::{MeshData, Transform};
use siloxide::prelude::*;
use siloxide::render::{Material, MaterialId, MeshId, PackedMesh, ShadowCasting, SurfaceShader};
use siloxide::world::{LookId, Rig};

use super::cast::Part;

const SHADER: &str = include_str!("halo.wgsl");
/// How high above its place the ring is, in metres, and what the model may have instead to look at.
const RING_HEIGHT: f32 = 0.5;
pub const RING_BONES: [&str; 3] = ["lookathook", "talkdummy", "headhook"];
/// How many pixels wide the ring is at least, for things and for creatures.
const LEAST: f32 = 16.0;
const LEAST_CREATURE: f32 = 32.0;
/// Where one can click on what has nothing to see: the radius of a ball and how high its middle is, in metres.
const BALL: (f32, f32) = (0.6, 0.5);
const BALL_CREATURE: (f32, f32) = (0.6, 0.9);
const BALL_DOOR: (f32, f32) = (1.0, 1.2);

/// What is under the mouse.
#[derive(Debug, Clone)]
pub struct Target {
    /// Where it stands.
    pub holder: NodeId,
    /// Its body, if that can be seen.
    pub body: Option<Part>,
    /// Where the ring belongs from there, if its model says so.
    pub ring: Option<Vec3>,
    pub kind: Kind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Creature,
    Door,
    Thing,
}

impl Kind {
    fn ball(self) -> (f32, f32) {
        match self {
            Self::Creature => BALL_CREATURE,
            Self::Door => BALL_DOOR,
            Self::Thing => BALL,
        }
    }

    /// How far along a line of sight one meets something without anything to see that stands at a place, if one does.
    #[must_use]
    pub fn meet(self, stands: Vec3, from: Vec3, way: Vec3) -> Option<f32> {
        let (radius, height) = self.ball();
        let from = from - (stands + Vec3::Y * height);
        let along = from.dot(way);
        let left = along * along - from.length_squared() + radius * radius;
        let is_past = along > 0.0 && from.length() > radius;
        (left >= 0.0 && !is_past).then(|| (-along - left.sqrt()).max(0.0))
    }
}

#[derive(Debug)]
struct Drawn {
    mask: MaterialId,
    outline: MaterialId,
    glow: MaterialId,
    ring: MaterialId,
    quad: MeshId,
}

/// The mark on what is under the mouse.
#[derive(Debug, Default)]
pub struct Halo {
    drawn: Option<Drawn>,
    on: Option<On>,
}

#[derive(Debug)]
struct On {
    holder: NodeId,
    body: Option<NodeId>,
    looks: Vec<LookId>,
    ring: Option<NodeId>,
}

impl Halo {
    /// Mark this, and nothing else.
    pub fn set(&mut self, tree: &mut Tree, target: Option<&Target>) -> Result<(), BoxError> {
        let body = target.and_then(|target| Some(target.body.as_ref()?.node));
        let is_same = match (&self.on, target) {
            (None, None) => true,
            (Some(on), Some(target)) => on.holder == target.holder && on.body == body,
            _ => false,
        };
        if is_same {
            return Ok(());
        }
        self.take_off(tree);
        let Some(target) = target else { return Ok(()) };
        let mut on = On {
            holder: target.holder,
            body,
            looks: Vec::new(),
            ring: None,
        };
        if self.drawn.is_none() {
            self.drawn = Some(Drawn::make(tree)?);
        }
        let Some(drawn) = &self.drawn else {
            return Ok(());
        };
        if let Some(part) = &target.body {
            for (node, _, mesh) in part.model.parts(tree, part.node) {
                let middle = (mesh.mesh.bounds()).map_or(Vec3::ZERO, |bounds| bounds.center());
                if let Some(own) = tree.get_mut::<Mesh3d>(node) {
                    own.set_value("halo_center", middle);
                }
            }
            if let Some(rig) = tree.get_mut::<Rig>(part.node) {
                let looks: &[MaterialId] = match target.kind {
                    Kind::Door => &[drawn.glow],
                    _ => &[drawn.mask, drawn.outline],
                };
                on.looks
                    .extend(looks.iter().map(|look| rig.looks.add(*look, 0.0)));
            }
        } else {
            on.ring = Some(drawn.put_ring(tree, target));
        }
        self.on = Some(on);
        Ok(())
    }

    fn take_off(&mut self, tree: &mut Tree) {
        let Some(on) = self.on.take() else { return };
        if let Some(rig) = on.body.and_then(|body| tree.get_mut::<Rig>(body)) {
            for look in on.looks {
                rig.looks.end(look, 0.0);
            }
        }
        if let Some(ring) = on.ring {
            tree.free(ring);
        }
    }

    /// Let go of everything it has on the GPU.
    pub fn drop_all(&mut self, tree: &mut Tree) {
        self.take_off(tree);
        let Some(drawn) = self.drawn.take() else {
            return;
        };
        if let Ok(renderer) = tree.renderer() {
            for material in [drawn.mask, drawn.outline, drawn.glow, drawn.ring] {
                renderer.remove_material(material);
            }
            renderer.remove_mesh(drawn.quad);
        }
    }
}

impl Drawn {
    fn make(tree: &mut Tree) -> Result<Self, BoxError> {
        let renderer = tree.renderer()?;
        let mut make = |define: &str, priority| -> Result<MaterialId, BoxError> {
            let shader = SurfaceShader::with_options("halo.wgsl", SHADER, &[], &[define])?;
            let mut material = Material::new(&shader);
            // After everything of the thing itself, some of which may be glass.
            material.priority = priority;
            Ok(renderer.create_material(material))
        };
        Ok(Self {
            mask: make("MASK", 1)?,
            outline: make("OUTLINE", 2)?,
            glow: make("GLOW", 1)?,
            ring: make("RING", 2)?,
            quad: renderer.create_mesh(PackedMesh::new(&MeshData::quad(Vec2::ONE))?)?,
        })
    }

    fn put_ring(&self, tree: &mut Tree, target: &Target) -> NodeId {
        let ring = tree.spawn_3d(
            target.holder,
            "ring",
            Transform::at(target.ring.unwrap_or(Vec3::Y * RING_HEIGHT)),
        );
        let mut mesh = Mesh3d::new(self.quad, self.ring);
        mesh.instance.shadow = ShadowCasting::Off;
        // It is always the same size on the screen, so it can be larger than it says.
        mesh.instance.margin = 2.0;
        let least = if target.kind == Kind::Creature {
            LEAST_CREATURE
        } else {
            LEAST
        };
        mesh.set_value("least", least);
        tree.insert(ring, mesh);
        ring
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_meets_what_cannot_be_seen_where_it_stands() {
        let from = Vec3::new(0.0, 0.5, 5.0);
        let meet = |stands| Kind::Thing.meet(stands, from, Vec3::NEG_Z);
        let ahead = meet(Vec3::ZERO).expect("it is ahead");
        assert!((ahead - 4.4).abs() < 1e-5, "{ahead}");
        assert_eq!(meet(Vec3::X), None);
        assert_eq!(meet(Vec3::Z * 9.0), None);
        assert_eq!(meet(Vec3::Z * 5.0), Some(0.0));
    }
}
