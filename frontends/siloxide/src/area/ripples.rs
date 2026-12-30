// SPDX-License-Identifier: GPL-3.0-or-later
//! Rings that run over a force field from the spot where a shot struck it.
//!
//! The force-field shader (`surface.wgsl`) draws up to two of them on each mesh, from the place and the age that the
//! mesh is given here. [`Field`] says which meshes those are.

use glam::Vec4;
use siloxide::asset::Aabb;
use siloxide::prelude::*;

use super::surfaces::{Features, Kind};

/// What a force field's mesh is told of its ripples.
const SLOTS: [&str; 2] = ["hit_a", "hit_b"];
/// How long a ripple is seen, in seconds. The shader's own time is played this much faster.
const LIFE: f32 = 1.2;
const SHADER_LIFE: f32 = 1.6;
/// How far outside a mesh a shot can strike and still ripple it, in metres: walls are not quite where they look.
const REACH: f32 = 0.6;
/// No more than these run at once; the oldest goes for a new one.
const MOST: usize = 12;

/// A mesh that ripples, with the box around it in its own space.
#[derive(Debug, Clone, Copy)]
pub struct Field(pub Aabb);

/// Whether the surface is drawn as a force field or a hologram made of light.
#[must_use]
pub fn is_field(features: &Features) -> bool {
    features.kind == Kind::ForceField || features.kind == Kind::Glow && features.is_keyed
}

#[derive(Debug, Clone, Copy)]
struct Ripple {
    node: NodeId,
    slot: usize,
    at: Vec3,
    age: f32,
}

/// The ripples that are running.
#[derive(Debug, Default)]
pub struct Ripples {
    live: Vec<Ripple>,
}

impl Ripples {
    #[must_use]
    pub fn count(&self) -> usize {
        self.live.len()
    }

    /// Start a ripple at a place in the world on every field that is seen there. Returns how many meshes ripple.
    pub fn hit(&mut self, tree: &mut Tree, at: Vec3) -> usize {
        let struck: Vec<NodeId> = tree
            .iter::<Field>()
            .filter(|(node, field)| tree.is_shown(*node) && holds(tree, *node, field.0, at))
            .map(|(node, _)| node)
            .collect();
        for node in &struck {
            let slot = self.slot(tree, *node);
            if self.live.len() >= MOST {
                let oldest = self.live.remove(0);
                clear(tree, oldest);
            }
            let ripple = Ripple {
                node: *node,
                slot,
                at,
                age: 0.0,
            };
            show(tree, ripple);
            self.live.push(ripple);
        }
        struck.len()
    }

    /// The slot for a new ripple on a mesh. A third one takes that of the oldest.
    fn slot(&mut self, tree: &mut Tree, node: NodeId) -> usize {
        let own = |ripple: &&Ripple| ripple.node == node;
        let used: Vec<usize> = self.live.iter().filter(own).map(|r| r.slot).collect();
        if used.len() < SLOTS.len() {
            return usize::from(used.contains(&0));
        }
        let place = self.live.iter().position(|ripple| ripple.node == node);
        let Some(place) = place else { return 0 };
        let oldest = self.live.remove(place);
        clear(tree, oldest);
        oldest.slot
    }

    /// Let the ripples run on. `seconds` is 0 while the game's clock stands.
    pub fn advance(&mut self, tree: &mut Tree, seconds: f32) {
        self.live.retain_mut(|ripple| {
            ripple.age += seconds;
            if tree.get::<Mesh3d>(ripple.node).is_none() {
                return false;
            }
            if ripple.age > LIFE {
                clear(tree, *ripple);
                return false;
            }
            show(tree, *ripple);
            true
        });
    }

    /// The meshes are gone already.
    pub fn forget(&mut self) {
        self.live.clear();
    }
}

fn holds(tree: &Tree, node: NodeId, own: Aabb, at: Vec3) -> bool {
    let whole = own.transformed(&tree.global_transform(node));
    at.cmpge(whole.min - REACH).all() && at.cmple(whole.max + REACH).all()
}

fn set(tree: &mut Tree, ripple: Ripple, value: Vec4) {
    if let Some(mesh) = tree.get_mut::<Mesh3d>(ripple.node) {
        mesh.set_value(SLOTS[ripple.slot], value);
    }
}

fn show(tree: &mut Tree, ripple: Ripple) {
    set(
        tree,
        ripple,
        ripple.at.extend(ripple.age * SHADER_LIFE / LIFE),
    );
}

/// A negative age is none.
fn clear(tree: &mut Tree, ripple: Ripple) {
    set(tree, ripple, Vec4::new(0.0, 0.0, 0.0, -1.0));
}
