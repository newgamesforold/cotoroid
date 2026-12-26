// SPDX-License-Identifier: GPL-3.0-or-later
//! The light of an area: its colours and fog, and which lamps of its models are lit.

use cotoroid_frontend::lighting::{decode_colour, mm_to_m};
use cotoroid_protocol::AreaLightingView;
use glam::{EulerRot, Quat, Vec3};
use siloxide::prelude::*;
use siloxide::render::{
    Adjustments, Environment, Fog, FogKind, Glow, GlowBlend, Light, LightKind, Ssao, Tonemap,
};
use siloxide::world::{LampKind, LampLimits, LampWeight};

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
/// How many of them are kept for lamps that only light who moves, and how many effects may have.
const FOR_ACTORS: usize = 12;
const FOR_EFFECTS: usize = 8;
/// Lamps that begin further away than this from the camera are out.
const MAX_DISTANCE: f32 = 45.0;
const FADE: f32 = 0.25;
/// How often it is worked out who stands in the light of which lamp, in seconds.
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

/// How many lamps shine at once. The look of the game is made for the few that matter.
#[must_use]
pub fn limits() -> LampLimits {
    LampLimits {
        lit: BUDGET,
        for_characters: FOR_ACTORS,
        effects: FOR_EFFECTS,
        seconds: FADE,
        ..LampLimits::default()
    }
}

/// The lamps of an area that only light who moves, because their light on the rooms is in the light maps.
#[derive(Debug, Default)]
pub struct Lamps {
    placed: Vec<(NodeId, Lamp)>,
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
                layers: if model.light_mapped {
                    ACTORS
                } else {
                    ACTORS | BAKED
                },
                fade: Some((MAX_DISTANCE - 5.0 + lamp.radius, 5.0)),
                ..Light::omni(
                    Vec3::ZERO,
                    lamp.radius,
                    linear(Vec3::from(lamp.color)),
                    energy,
                )
            };
            let node = tree.spawn_3d(parent, "lamp", siloxide::asset::Transform::default());
            tree.insert(node, Light3d(light));
            if model.light_mapped && !lamp.ambient_only {
                let weight = LampWeight {
                    importance: 0.0,
                    kind: LampKind::Character,
                };
                tree.insert(node, weight);
                self.placed.push((node, lamp.clone()));
            }
        }
        self.until_choice = 0.0;
    }

    /// The lamps for actors go by who stands in their light, and not only by where the camera is.
    pub fn update(&mut self, tree: &mut Tree, actors: &[Vec3], delta: f32) {
        self.until_choice -= delta;
        if self.until_choice > 0.0 {
            return;
        }
        self.until_choice = CHOOSE_EVERY;
        self.placed.retain(|(node, _)| tree.contains(*node));
        for (node, lamp) in &self.placed {
            let place = Vec3::from(tree.global_transform(*node).translation);
            let middles = actors.iter().map(|actor| *actor + Vec3::Y * ACTOR_MIDDLE);
            let nearest = middles
                .map(|middle| middle.distance(place))
                .reduce(f32::min)
                .unwrap_or(f32::INFINITY);
            let importance = importance(lamp, nearest / lamp.radius.max(0.1));
            if let Some(weight) = tree.get_mut::<LampWeight>(*node) {
                weight.importance = importance;
            }
        }
    }
}

/// How much a lamp matters to whoever is nearest to it, at a share of its radius.
fn importance(lamp: &Lamp, share: f32) -> f32 {
    if share > 1.0 || lamp.color.iter().all(|value| *value <= 0.0) {
        return 0.0;
    }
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
    // The priority counts first, then the kind, then how near someone is.
    (priority * 4 - kind) as f32 * 4.0 + 3.0 * (1.0 - share)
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
        assert!(importance(&lamp(5, 1), 0.9) > importance(&lamp(3, 1), 0.1));
        assert!(importance(&lamp(3, 1), 0.9) > importance(&lamp(3, 0), 0.1));
        assert!(importance(&lamp(1, 0), 0.9) > importance(&lamp(5, 1), 1.1));
        assert_eq!(importance(&Lamp::default(), 0.1), 0.0);
    }
}
