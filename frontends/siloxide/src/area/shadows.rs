// SPDX-License-Identifier: GPL-3.0-or-later
//! The shadows of people. Light maps know nothing of who walks about, so a sun that lights nothing takes away from the baked light
//! where someone is in its way. It shines from the area's own lamp that throws shadows, if there is one near, or from where the
//! light comes that keeps people from looking flat. Under everyone's feet there is a soft dark patch as well.

use siloxide::asset::Transform;
use siloxide::prelude::*;
use siloxide::render::{Light, Shadow};
use siloxide::world::SoftShadow3d;

use super::light::{BAKED, CASTERS, SHADED};
use super::tiers::{Level, Tiers};

/// Nobody further from the camera than this throws a shadow, in metres.
const FAR: f32 = 35.0;
/// How dark it gets.
const DARKNESS: f32 = 0.8;
/// The lowest it comes from, in degrees. A lamp as high as a head would throw the shadow through the whole room.
const LOWEST: f32 = 25.0;
/// How fast a shadow goes and comes from elsewhere, in shares a second, and how fast it follows a lamp that one walks past.
const FADE: f32 = 4.0;
const TURN: f32 = 6.0;
/// Another lamp has to be this much nearer to take over, so that a shadow between two does not jump.
const HOLD: f32 = 0.8;
/// How dark the patch is at the feet, alone and beside a real shadow.
const PATCH: f32 = 0.7;
const PATCH_BESIDE: f32 = 0.45;

/// A lamp that throws shadows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Caster {
    pub node: NodeId,
    pub at: Vec3,
    pub range: f32,
}

/// The lamp that throws the shadow of someone at a place: the nearest that reaches there, or the one that did it before.
#[must_use]
pub fn choose(lamps: &[Caster], at: Vec3, held: Option<NodeId>) -> Option<Caster> {
    let reach = lamps.iter().filter_map(|lamp| {
        let distance = lamp.at.distance(at);
        let hold = if Some(lamp.node) == held { HOLD } else { 1.0 };
        (distance <= lamp.range).then_some((lamp, distance * hold))
    });
    reach
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(lamp, _)| *lamp)
}

/// Which way the light goes from a lamp to someone.
#[must_use]
pub fn way(from: Vec3, to: Vec3) -> Vec3 {
    let way = to - from;
    let flat = Vec2::new(way.x, way.z).length();
    let down = (-way.y).max(flat * LOWEST.to_radians().tan());
    Vec3::new(way.x, -down, way.z)
        .try_normalize()
        .unwrap_or(Vec3::NEG_Y)
}

/// The shadow of everyone in the present area.
#[derive(Debug, Default)]
pub struct Shadows {
    node: Option<NodeId>,
    lamp: Option<NodeId>,
    way: Option<Vec3>,
    /// How much of it is there.
    strength: f32,
}

impl Shadows {
    /// `nearest` is whoever is nearest to the camera, and `usual` the way of the light where no lamp throws a shadow.
    pub fn update(
        &mut self,
        tree: &mut Tree,
        stage: NodeId,
        (lamps, nearest, usual): (&[Caster], Option<Vec3>, Vec3),
        tiers: &Tiers,
        delta: f32,
    ) {
        if !tiers.at_least(Level::Full) {
            if let Some(node) = self.node.take() {
                tree.free(node);
            }
            *self = Self::default();
            return;
        }
        let lamp = nearest.and_then(|at| choose(lamps, at, self.lamp));
        let wanted = match (lamp, nearest) {
            (Some(lamp), Some(at)) => way(lamp.at, at),
            _ => usual,
        };
        let lamp = lamp.map(|lamp| lamp.node);
        match self.way {
            None => {
                (self.lamp, self.way, self.strength) = (lamp, Some(wanted), 1.0);
            }
            Some(_) if lamp != self.lamp => {
                self.strength = (self.strength - FADE * delta).max(0.0);
                if self.strength == 0.0 {
                    (self.lamp, self.way) = (lamp, Some(wanted));
                }
            }
            Some(way) => {
                self.strength = (self.strength + FADE * delta).min(1.0);
                self.way = way.lerp(wanted, (TURN * delta).min(1.0)).try_normalize();
            }
        }
        let node = *self.node.get_or_insert_with(|| {
            let node = tree.spawn_3d(stage, "shadow", Transform::default());
            tree.insert(node, Light3d(sun()));
            node
        });
        let Some(way) = self.way else { return };
        if let Some(spatial) = tree.get_mut::<Spatial>(node) {
            spatial.local.rotation = Quat::from_rotation_arc(Vec3::NEG_Z, way);
        }
        if let Some(Light3d(light)) = tree.get_mut(node) {
            light.energy = DARKNESS * self.strength;
        }
    }
}

/// How the light-map shader takes it, its energy is the share of the baked light that is lost in its shadow.
fn sun() -> Light {
    let shadow = Shadow {
        casters: CASTERS,
        distance: FAR,
        splits: [0.3, 1.0, 1.0],
        blur: 1.0,
        ..Shadow::default()
    };
    Light {
        layers: SHADED,
        specular: 0.0,
        baked: true,
        fog_energy: 0.0,
        ..Light::directional(Vec3::NEG_Y, Vec3::ONE, DARKNESS)
    }
    .with_shadow(shadow)
}

/// Lay a soft dark patch under someone's feet, or change the one that is there.
pub fn lay_patch(tree: &mut Tree, body: NodeId, tiers: &Tiers) {
    let strength = match tiers {
        tiers if tiers.at_least(Level::Full) => PATCH_BESIDE,
        tiers if tiers.at_least(Level::Fast) => PATCH,
        _ => 0.0,
    };
    let own = tree.children(body).iter().copied();
    let own = own
        .collect::<Vec<_>>()
        .into_iter()
        .find(|node| tree.get::<SoftShadow3d>(*node).is_some());
    let node = match own {
        Some(node) => node,
        None if strength > 0.0 => match tree.add_soft_shadow(body, BAKED) {
            Some(node) => node,
            None => return,
        },
        None => return,
    };
    if let Some(patch) = tree.get_mut::<SoftShadow3d>(node) {
        patch.strength = strength;
    }
    if let Some(Decal3d(decal)) = tree.get_mut(node) {
        decal.fade = Some((FAR - 5.0, 5.0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shadow_stays_with_its_lamp_until_another_is_much_nearer() {
        let mut tree = Tree::new();
        let root = tree.root();
        let nodes = [tree.spawn(root, "a"), tree.spawn(root, "b")];
        let lamps = [(nodes[0], 0.0), (nodes[1], 10.0)];
        let lamps = lamps.map(|(node, x)| Caster {
            node,
            at: Vec3::X * x,
            range: 8.0,
        });
        let found = |x: f32, held| choose(&lamps, Vec3::X * x, held).map(|lamp| lamp.node);
        assert_eq!(found(4.9, None), Some(nodes[0]));
        assert_eq!(found(5.2, None), Some(nodes[1]));
        assert_eq!(found(5.2, Some(nodes[0])), Some(nodes[0]));
        assert_eq!(found(7.0, Some(nodes[0])), Some(nodes[1]));
        assert_eq!(found(40.0, None), None);
    }

    #[test]
    fn a_low_lamp_throws_no_endless_shadow() {
        let level = way(Vec3::new(5.0, 1.0, 0.0), Vec3::new(0.0, 1.0, 0.0));
        assert!((level.y + LOWEST.to_radians().sin()).abs() < 1e-3);
        let steep = way(Vec3::new(0.0, 5.0, 0.0), Vec3::ZERO);
        assert_eq!(steep, Vec3::NEG_Y);
    }
}
