// SPDX-License-Identifier: GPL-3.0-or-later
//! The light of an area: its colours and fog, and which lamps of its models are lit.

use cotoroid_frontend::lighting::{decode_colour, mm_to_m};
use cotoroid_protocol::AreaLightingView;
use glam::{EulerRot, Quat, Vec3};
use siloxide::prelude::*;
use siloxide::render::{
    Adjustments, Environment, Fog, FogKind, Glow, GlowBlend, Light, LightKind, Ssao, Tonemap,
};

use super::models::{AreaModel, Lamp};

/// Rooms whose light is in light maps.
pub const BAKED: u32 = 1;
/// Everything else.
pub const ACTORS: u32 = 2;

/// Where the area's own sun is.
const SUN: Vec3 = Vec3::new(0.3, 0.71, -0.64);
/// Actors are never in darker light than this.
const AMBIENT_FLOOR: f32 = 0.3;
const DEFAULT_AMBIENT: Vec3 = Vec3::new(0.52, 0.52, 0.56);
const DEFAULT_BACKGROUND: Vec3 = Vec3::new(0.03, 0.035, 0.05);
const FILL: Vec3 = Vec3::new(1.0, 0.97, 0.92);
const FILL_ENERGY: f32 = 0.5;

/// How many lamps are lit at once.
const BUDGET: usize = 20;
/// Lamps that begin further away than this from the camera are out.
const MAX_DISTANCE: f32 = 45.0;
const FADE_IN: f32 = 0.3;
const FADE_OUT: f32 = 0.15;
/// How often lamps are chosen anew, in seconds.
const CHOOSE_EVERY: f32 = 0.1;
/// Someone's middle, for whom a lamp is chosen.
const ACTOR_MIDDLE: f32 = 1.1;
const ACTOR_LAMP_DECAY: f32 = 0.35;
const MAX_MULTIPLIER: f32 = 3.0;

/// A colour of an area file, from 0 to 1 as it is stored.
#[must_use]
pub fn stored(color: Option<u32>) -> Option<Vec3> {
    color.map(|word| Vec3::from(decode_colour(word)))
}

/// From the numbers of a picture to amounts of light.
#[must_use]
pub fn linear(color: Vec3) -> Vec3 {
    let curve = |value: f32| {
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    Vec3::new(curve(color.x), curve(color.y), curve(color.z))
}

/// The surroundings that an area asks for.
#[must_use]
pub fn environment(area: &AreaLightingView) -> Environment {
    let ambient = stored(area.dynamic_ambient)
        .unwrap_or(DEFAULT_AMBIENT)
        .max(Vec3::splat(AMBIENT_FLOOR));
    let fog = (area.fog_on && area.fog_far_mm > 0).then(|| {
        let begin = mm_to_m(area.fog_near_mm).max(0.0);
        let end = mm_to_m(area.fog_far_mm).max(begin + 0.5);
        let color = linear(stored(area.fog_color).unwrap_or(DEFAULT_BACKGROUND));
        Fog {
            sky_affect: 0.0,
            ..Fog::new(
                color,
                FogKind::Depth {
                    begin,
                    end,
                    curve: 1.0,
                    density: 1.0,
                },
            )
        }
    });
    Environment {
        // Through a gap in a room one sees more fog.
        background: fog.map_or(linear(DEFAULT_BACKGROUND), |fog| fog.color),
        ambient: linear(ambient),
        fog,
        ssao: Some(Ssao {
            radius: 1.2,
            intensity: 2.0,
            power: 1.6,
            detail: 0.6,
            light_affect: 0.25,
            ao_channel_affect: 0.0,
            ..Ssao::default()
        }),
        glow: Some(Glow {
            intensity: 0.55,
            bloom: 0.04,
            threshold: 0.95,
            blend: GlowBlend::Screen,
            ..Glow::default()
        }),
        tonemap: Tonemap::Agx {
            white: 16.29,
            contrast: 1.1,
        },
        adjustments: Some(Adjustments {
            saturation: 1.08,
            ..Adjustments::default()
        }),
        ..Environment::default()
    }
}

/// Tell the light-map shader about the sun of an area.
pub fn set_sun(tree: &mut Tree, area: &AreaLightingView) -> Result<(), BoxError> {
    let renderer = tree.renderer()?;
    renderer.set_global(
        "sun_ambient",
        stored(area.sun_ambient).unwrap_or(Vec3::ZERO),
    )?;
    renderer.set_global(
        "sun_diffuse",
        stored(area.sun_diffuse).unwrap_or(Vec3::ZERO),
    )?;
    renderer.set_global("sun_direction", SUN.normalize())?;
    Ok(())
}

/// The light that keeps actors from looking flat.
pub fn add_fill(tree: &mut Tree, parent: NodeId) -> NodeId {
    let node = tree.spawn_3d(
        parent,
        "fill",
        siloxide::asset::Transform {
            rotation: Quat::from_euler(
                EulerRot::YXZ,
                35_f32.to_radians(),
                -58_f32.to_radians(),
                0.0,
            ),
            ..Default::default()
        },
    );
    let light = Light {
        layers: ACTORS,
        specular: 0.0,
        ..Light::directional(Vec3::NEG_Z, linear(FILL), FILL_ENERGY)
    };
    tree.insert(node, Light3d(light));
    node
}

/// A lamp of a model in the scene.
#[derive(Debug, Clone)]
struct Placed {
    node: NodeId,
    lamp: Lamp,
    energy: f32,
    /// It only lights actors, because its light on the rooms is in their light maps.
    for_actors: bool,
    fade: f32,
    wanted: bool,
}

/// All lamps of an area. The GPU could show them all, but the look of the game is made for the few that matter.
#[derive(Debug, Default)]
pub struct Lamps {
    placed: Vec<Placed>,
    until_choice: f32,
}

/// The original's light at a distance from a lamp.
fn original_strength(distance: f32, radius: f32) -> f32 {
    let radius = radius.max(0.1);
    1.0 / (1.0 + 9.0 * distance * distance / (2.0 * radius * radius))
}

/// The energy with which a lamp here is as bright as in the original at half its radius.
fn fitted_energy(radius: f32, multiplier: f32) -> f32 {
    let radius = radius.max(0.1);
    let at_half = (1.0 - 0.5_f32.powi(4)).powi(2) * (radius * 0.5).powf(-ACTOR_LAMP_DECAY);
    original_strength(radius * 0.5, radius) / at_half * multiplier.min(MAX_MULTIPLIER)
}

impl Lamps {
    /// Put up the lamps of a model that is in the scene.
    pub fn add(&mut self, tree: &mut Tree, node: NodeId, model: &AreaModel) {
        for (bone, lamp) in &model.lamps {
            // What it does to the rooms is in their light maps.
            if model.light_mapped && !lamp.lights_actors() {
                continue;
            }
            let Some(parent) = tree.bone_node(node, bone) else {
                continue;
            };
            let multiplier = lamp.multiplier.max(0.0);
            let (energy, decay, specular) = if lamp.ambient_only {
                (multiplier * 0.5, 0.8, 0.0)
            } else if model.light_mapped {
                (
                    fitted_energy(lamp.radius, multiplier),
                    ACTOR_LAMP_DECAY,
                    0.5,
                )
            } else {
                (multiplier, 1.4, 0.5)
            };
            let kind = LightKind::Omni {
                position: Vec3::ZERO,
                range: lamp.radius,
                decay,
                size: 0.0,
            };
            let light = Light {
                kind,
                specular,
                visible: false,
                layers: if model.light_mapped {
                    ACTORS
                } else {
                    ACTORS | BAKED
                },
                ..Light::omni(Vec3::ZERO, lamp.radius, linear(Vec3::from(lamp.color)), 0.0)
            };
            let node = tree.spawn_3d(parent, "lamp", siloxide::asset::Transform::default());
            tree.insert(node, Light3d(light));
            self.placed.push(Placed {
                node,
                lamp: lamp.clone(),
                energy,
                for_actors: model.light_mapped && !lamp.ambient_only,
                fade: 0.0,
                wanted: false,
            });
        }
        self.until_choice = 0.0;
    }

    /// Choose lamps for the camera and for the places where someone stands, and fade them in and out.
    pub fn update(&mut self, tree: &mut Tree, eye: Vec3, actors: &[Vec3], delta: f32) {
        self.until_choice -= delta;
        if self.until_choice <= 0.0 {
            self.until_choice = CHOOSE_EVERY;
            self.placed.retain(|lamp| tree.contains(lamp.node));
            self.choose(tree, eye, actors);
        }
        for lamp in &mut self.placed {
            let target = if lamp.wanted { 1.0 } else { 0.0 };
            if lamp.fade == target {
                continue;
            }
            let step = delta / if lamp.wanted { FADE_IN } else { FADE_OUT };
            lamp.fade = if lamp.fade < target {
                (lamp.fade + step).min(1.0)
            } else {
                (lamp.fade - step).max(0.0)
            };
            if let Some(Light3d(light)) = tree.get_mut(lamp.node) {
                light.energy = lamp.energy * lamp.fade;
                light.visible = lamp.fade > 0.001;
            }
        }
    }

    fn choose(&mut self, tree: &Tree, eye: Vec3, actors: &[Vec3]) {
        let mut near: Vec<(f32, usize, Vec3)> = Vec::new();
        for (index, lamp) in self.placed.iter_mut().enumerate() {
            lamp.wanted = false;
            let place = Vec3::from(tree.global_transform(lamp.node).translation);
            let distance = place.distance(eye) - lamp.lamp.radius;
            if distance <= MAX_DISTANCE && tree.is_shown(lamp.node) {
                near.push((distance, index, place));
            }
        }
        near.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let first = &near[..near.len().min(BUDGET)];
        let (for_actors, others): (Vec<_>, Vec<_>) = first
            .iter()
            .map(|(_, index, _)| *index)
            .partition(|index| self.placed[*index].for_actors);
        let places = for_actors.len();
        // The lamps of the rooms go by the camera. Those for actors go by who stands in their light, as far as there is
        // room for them.
        let chosen: Vec<usize> = if actors.is_empty() {
            for_actors
        } else {
            let mut reaching: Vec<_> = near
                .iter()
                .filter(|(_, index, _)| self.placed[*index].for_actors)
                .filter_map(|(_, index, place)| {
                    let middles = actors.iter().map(|actor| *actor + Vec3::Y * ACTOR_MIDDLE);
                    let nearest = middles
                        .map(|middle| middle.distance(*place))
                        .reduce(f32::min)?;
                    let share = nearest / self.placed[*index].lamp.radius.max(0.1);
                    (share <= 1.0).then_some((*index, share))
                })
                .collect();
            reaching.sort_by(|a, b| {
                let rank = |index: usize| rank(&self.placed[index].lamp);
                rank(a.0)
                    .cmp(&rank(b.0))
                    .then(a.1.total_cmp(&b.1))
                    .then(a.0.cmp(&b.0))
            });
            reaching
                .into_iter()
                .take(places)
                .map(|(index, _)| index)
                .collect()
        };
        for index in chosen.into_iter().chain(others) {
            self.placed[index].wanted = true;
        }
    }

    /// How many lamps are lit.
    #[must_use]
    pub fn lit(&self) -> usize {
        self.placed.iter().filter(|lamp| lamp.wanted).count()
    }
}

/// Which lamps go first. Smaller is earlier.
fn rank(lamp: &Lamp) -> (bool, i32, i32) {
    let is_black = lamp.color.iter().all(|value| *value <= 0.0);
    let priority = if (1..=5).contains(&lamp.priority) {
        lamp.priority
    } else {
        5
    };
    let kind = match lamp.dynamic_type {
        1 => 0,
        2 => 1,
        0 => 2,
        _ => 3,
    };
    (is_black, -priority, kind)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_of_area_files_have_red_in_the_lowest_byte() {
        assert_eq!(stored(Some(0x0000_00ff)), Some(Vec3::X));
        assert_eq!(stored(Some(0x00ff_0000)), Some(Vec3::Z));
        assert_eq!(stored(None), None);
    }

    #[test]
    fn fog_hides_the_background() {
        let area = AreaLightingView {
            fog_on: true,
            fog_near_mm: 5_000,
            fog_far_mm: 40_000,
            fog_color: Some(0x0080_8080),
            ..Default::default()
        };
        let environment = environment(&area);
        let fog = environment.fog.expect("it is on");
        assert_eq!(fog.color, environment.background);
        assert_eq!(
            fog.kind,
            FogKind::Depth {
                begin: 5.0,
                end: 40.0,
                curve: 1.0,
                density: 1.0
            }
        );
        // Dark areas do not make dark actors.
        let dark = environment_ambient(Some(0));
        assert!(dark.x > 0.05);
    }

    fn environment_ambient(color: Option<u32>) -> Vec3 {
        environment(&AreaLightingView {
            dynamic_ambient: color,
            ..Default::default()
        })
        .ambient
    }

    #[test]
    fn a_lamp_is_as_bright_as_the_original_at_half_its_radius() {
        let (radius, distance) = (8.0_f32, 4.0_f32);
        let share = (1.0 - (distance / radius).powi(4)).powi(2) * distance.powf(-ACTOR_LAMP_DECAY);
        let shown = fitted_energy(radius, 1.0) * share;
        assert!((shown - original_strength(distance, radius)).abs() < 1e-4);
    }

    #[test]
    fn lamps_with_a_higher_priority_go_first() {
        let lamp = |priority, dynamic_type| Lamp {
            color: [1.0; 3],
            priority,
            dynamic_type,
            ..Lamp::default()
        };
        assert!(rank(&lamp(5, 1)) < rank(&lamp(3, 1)));
        assert!(rank(&lamp(3, 1)) < rank(&lamp(3, 0)));
        assert!(rank(&lamp(1, 0)) < rank(&Lamp::default()));
    }
}
