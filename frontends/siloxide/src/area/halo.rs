// SPDX-License-Identifier: GPL-3.0-or-later
//! Shows that one can do something with what is under the mouse: a golden line around it, a glow all over a door, and a ring where
//! neither the thing itself nor what is beside it has anything to see.

use siloxide::asset::{MeshData, Transform};
use siloxide::prelude::*;
use siloxide::render::{
    Material, MaterialId, MeshId, Overlay, PackedMesh, ShadowCasting, SurfaceShader,
};
use siloxide::world::{LookId, Outline3d, PickArea3d, Rig};

use super::cast::meshes;
use crate::ui::theme::COLORS;

const SHADER: &str = include_str!("halo.wgsl");
/// The highlight of the game, linear, for the line, the glow and the ring.
fn highlight() -> Vec3 {
    let color = COLORS.highlight;
    let part = |part: u8| (f32::from(part) / 255.0).powf(2.2);
    Vec3::new(part(color.r), part(color.g), part(color.b))
}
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
    pub body: Option<NodeId>,
    /// What it borrows from beside it, if it has no body to see.
    pub borrowed: Vec<NodeId>,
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
    /// Where the mouse finds something without anything to see, around the place where it stands.
    #[must_use]
    pub fn area(self) -> PickArea3d {
        let (radius, height) = match self {
            Self::Creature => BALL_CREATURE,
            Self::Door => BALL_DOOR,
            Self::Thing => BALL,
        };
        PickArea3d::Ball {
            middle: Vec3::Y * height,
            radius,
        }
    }
}

#[derive(Debug)]
struct Drawn {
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
    borrowed: Vec<NodeId>,
    glow: Option<LookId>,
    ring: Option<NodeId>,
}

impl Halo {
    /// Mark this, and nothing else.
    pub fn set(&mut self, tree: &mut Tree, target: Option<&Target>) -> Result<(), BoxError> {
        let body = target.and_then(|target| target.body);
        let is_same = match (&self.on, target) {
            (None, None) => true,
            (Some(on), Some(target)) => {
                on.holder == target.holder && on.body == body && on.borrowed == target.borrowed
            }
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
            borrowed: target.borrowed.clone(),
            glow: None,
            ring: None,
        };
        match body {
            Some(body) if target.kind == Kind::Door => {
                let glow = self.drawn(tree)?.glow;
                let rig = tree.get_mut::<Rig>(body);
                on.glow = rig.map(|rig| rig.looks.add(glow, 0.0));
            }
            Some(body) => tree.outline(body, Some(Outline3d::new(highlight())), 0.0),
            None if target.borrowed.is_empty() => {
                on.ring = Some(self.drawn(tree)?.put_ring(tree, target));
            }
            None if target.kind == Kind::Door => {
                let glow = Overlay::from(self.drawn(tree)?.glow);
                for part in &target.borrowed {
                    for node in meshes(tree, *part, &[]) {
                        if let Some(mesh) = tree.get_mut::<Mesh3d>(node) {
                            mesh.instance.overlays.push(glow);
                        }
                    }
                }
            }
            None => {
                for part in &target.borrowed {
                    tree.outline(*part, Some(Outline3d::new(highlight())), 0.0);
                }
            }
        }
        self.on = Some(on);
        Ok(())
    }

    fn drawn(&mut self, tree: &mut Tree) -> Result<&Drawn, BoxError> {
        match &mut self.drawn {
            Some(drawn) => Ok(drawn),
            none => Ok(none.insert(Drawn::make(tree)?)),
        }
    }

    fn take_off(&mut self, tree: &mut Tree) {
        let Some(on) = self.on.take() else { return };
        if let Some(body) = on.body {
            tree.outline(body, None, 0.0);
            if let (Some(glow), Some(rig)) = (on.glow, tree.get_mut::<Rig>(body)) {
                rig.looks.end(glow, 0.0);
            }
        }
        for part in on.borrowed {
            if tree.contains(part) {
                tree.outline(part, None, 0.0);
                self.wipe_glow(tree, part);
            }
        }
        if let Some(ring) = on.ring {
            tree.free(ring);
        }
    }

    /// Take the glow off what was borrowed, which has no look of its own to end.
    fn wipe_glow(&self, tree: &mut Tree, part: NodeId) {
        let Some(glow) = self.drawn.as_ref().map(|drawn| drawn.glow) else {
            return;
        };
        for node in meshes(tree, part, &[]) {
            if let Some(mesh) = tree.get_mut::<Mesh3d>(node) {
                let overlays = &mut mesh.instance.overlays;
                overlays.retain(|overlay| overlay.material != glow);
            }
        }
    }

    /// Let go of everything it has on the GPU.
    pub fn drop_all(&mut self, tree: &mut Tree) {
        self.take_off(tree);
        let Some(drawn) = self.drawn.take() else {
            return;
        };
        if let Ok(renderer) = tree.renderer() {
            for material in [drawn.glow, drawn.ring] {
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
            material.set("color", highlight().extend(1.0))?;
            Ok(renderer.create_material(material))
        };
        Ok(Self {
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
