// SPDX-License-Identifier: GPL-3.0-or-later
//! The light of an area: its colours and fog, and which lamps of its models are lit.

use cotoroid_frontend::lighting::{decode_colour, mm_to_m};
use cotoroid_protocol::AreaLightingView;
use glam::{EulerRot, Quat, Vec3};
use siloxide::asset::{ImageData, ImageFormat, ImageShape, Transform};
use siloxide::prelude::*;
use siloxide::render::{
    Adjustments, Environment, Fog, FogKind, Glow, GlowBlend, Light, LightKind, Shadow, Ssao, Ssil,
    Ssr, Tonemap,
};
use siloxide::world::{LampKind, LampWeight, LightOffset3d, SharedPicture};

use super::models::{AreaModel, Lamp};
use super::room_light;
use super::shadows::Caster;
use super::tiers::{Level, Tiers};

// What lights a surface. A mesh can be on several of these layers.

/// Surfaces whose light is in light maps.
pub const BAKED: u32 = 1;
/// What the lamps shine on that only light who moves.
pub const ACTORS: u32 = 2;
/// The ground of an area without light maps, under its suns.
pub const SUNLIT: u32 = 4;
/// Rooms with light maps, which show the shadows of people.
pub const SHADED: u32 = 8;
/// People throw shadows on those.
pub const CASTERS: u32 = 16;
/// The light that keeps everything that has no light map from looking flat, and the part of it that is left for those who take
/// the light of their room.
const FILLED: u32 = 32;
const HALF_FILLED: u32 = 64;
/// Floors of rooms without light maps, which take the soft patch under someone's feet.
pub const FLOOR: u32 = 128;
/// The sheet over sunlit ground that only a shadow darkens.
pub const SHADE: u32 = 256;

/// Things without a light map.
pub const THINGS: u32 = ACTORS | FILLED;
/// People, and people who take the light of their room.
pub const PEOPLE: u32 = ACTORS | FILLED | CASTERS;
pub const PEOPLE_IN_ROOMS: u32 = ACTORS | HALF_FILLED | CASTERS;

/// How bright light maps are shown: with today's tone curve and as they are.
pub const GAIN: f32 = 1.1;
const CLASSIC_GAIN: f32 = 1.0;

/// Where the area's own sun is.
const SUN: Vec3 = Vec3::new(0.3, 0.71, -0.64);
/// Actors are never in darker light than this.
const AMBIENT_FLOOR: f32 = 0.3;
const DEFAULT_AMBIENT: Vec3 = Vec3::new(0.52, 0.52, 0.56);
const DEFAULT_BACKGROUND: Vec3 = Vec3::new(0.03, 0.035, 0.05);
const FILL: Vec3 = Vec3::new(1.0, 0.97, 0.92);
const FILL_ENERGY: f32 = 0.5;

/// Lamps that begin further away than this from the camera are out.
const MAX_DISTANCE: f32 = 45.0;
/// How often it is worked out who stands in the light of which lamp, in seconds.
const CHOOSE_EVERY: f32 = 0.1;
/// A lamp stays this far from the middle of whoever it lights, in metres, while it is not higher above their feet than the second.
const ACTOR_GAP: f32 = 0.6;
const ACTOR_HEIGHT: f32 = 2.2;
/// Someone's middle, for whom a lamp is chosen.
const ACTOR_MIDDLE: f32 = 1.1;
pub const ACTOR_LAMP_DECAY: f32 = 0.35;
pub const MAX_MULTIPLIER: f32 = 3.0;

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

/// How bright a linear colour looks.
#[must_use]
pub fn luminance(color: Vec3) -> f32 {
    color.dot(Vec3::new(0.2126, 0.7152, 0.0722))
}

/// The ambient light of an area on who moves, as it is stored. `suns` is what its suns add.
#[must_use]
pub fn ambient(area: &AreaLightingView, suns: Vec3) -> Vec3 {
    let own = stored(area.dynamic_ambient).unwrap_or(DEFAULT_AMBIENT);
    (own + suns).max(Vec3::splat(AMBIENT_FLOOR))
}

/// The surroundings that an area asks for. `suns` is what its suns add to the ambient light.
#[must_use]
pub fn environment(area: &AreaLightingView, suns: Vec3, tiers: &Tiers) -> Environment {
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
        ambient: linear(ambient(area, suns)),
        // The shadows of people take a share of the baked light, and leave the rest.
        baked_shade: Some(Vec3::ZERO),
        fog,
        ssao: tiers.at_least(Level::Fast).then(|| Ssao {
            radius: 1.2,
            intensity: 2.0,
            power: 1.6,
            detail: 0.6,
            light_affect: 0.25,
            ao_channel_affect: 0.0,
            ..Ssao::default()
        }),
        // For the polished and the wet.
        ssr: (tiers.surfaces() >= 4).then(Ssr::default),
        ssil: tiers.at_least(Level::Ultra).then(|| Ssil {
            radius: 4.0,
            intensity: 0.8,
            ..Ssil::default()
        }),
        glow: tiers.at_least(Level::Low).then(|| Glow {
            intensity: 0.55,
            bloom: 0.04,
            threshold: 0.95,
            blend: GlowBlend::Screen,
            ..Glow::default()
        }),
        tonemap: if tiers.is_classic {
            Tonemap::Linear
        } else {
            Tonemap::Agx {
                white: 16.29,
                contrast: 1.1,
            }
        },
        adjustments: (!tiers.is_classic).then(|| Adjustments {
            saturation: 1.08,
            ..Adjustments::default()
        }),
        ..Environment::default()
    }
}

/// A picture that raises every value to a power, for [`Adjustments::correction`].
pub fn curve(tree: &mut Tree, power: f32) -> Result<SharedPicture, BoxError> {
    let values = (0..=255_u8).flat_map(|index| {
        let value = (f32::from(index) / 255.0).powf(power) * 255.0;
        [value as u8, value as u8, value as u8, 255]
    });
    let pixels = values.collect();
    let image = ImageData::new(256, 1, ImageShape::Flat, ImageFormat::Rgba8, 1, pixels)?;
    Ok(tree.share_picture(&image)?)
}

/// Tell the shader of surfaces about the light of an area, and how much of its features to show.
pub fn set_surfaces(
    tree: &mut Tree,
    area: &AreaLightingView,
    tiers: &Tiers,
    has_sky: bool,
) -> Result<(), BoxError> {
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
    let gain = if tiers.is_classic { CLASSIC_GAIN } else { GAIN };
    renderer.set_global("light_gain", gain)?;
    renderer.set_global("surface_level", f32::from(tiers.surfaces()))?;
    renderer.set_global("effects_level", f32::from(tiers.level as u8))?;
    let around = linear(ambient(area, Vec3::ZERO));
    renderer.set_global("around_light", around.element_sum() / 3.0)?;
    renderer.set_global("has_sky", f32::from(u8::from(has_sky)))?;
    Ok(())
}

/// The light that keeps people and things from looking flat.
#[derive(Debug, Clone, Copy)]
pub struct Fill {
    whole: NodeId,
    /// For those who take the light of their room. The other half of it comes from there.
    half: NodeId,
}

/// The place of a light that shines from everywhere at once, by how far it is turned down and around, in degrees. The engine goes by
/// how its node is turned, and not by the direction that the light itself names.
#[must_use]
pub fn turned(down: f32, around: f32) -> Transform {
    Transform {
        rotation: Quat::from_rotation_y(around.to_radians())
            * Quat::from_rotation_x(down.to_radians()),
        ..Transform::IDENTITY
    }
}

fn fill_turn() -> Quat {
    Quat::from_euler(
        EulerRot::YXZ,
        35_f32.to_radians(),
        -58_f32.to_radians(),
        0.0,
    )
}

impl Fill {
    pub fn add(tree: &mut Tree, parent: NodeId) -> Self {
        let mut add = |name: &str, layers: u32| {
            let place = Transform {
                rotation: fill_turn(),
                ..Transform::IDENTITY
            };
            let node = tree.spawn_3d(parent, name, place);
            let light = Light {
                layers,
                specular: 0.0,
                ..Light::directional(Vec3::NEG_Z, linear(FILL), FILL_ENERGY)
            };
            tree.insert(node, Light3d(light));
            node
        };
        Self {
            whole: add("fill", FILLED),
            half: add("half fill", HALF_FILLED),
        }
    }

    /// `share` is what is left of it beside the suns.
    pub fn set(&self, tree: &mut Tree, share: f32, tiers: &Tiers) {
        for (node, part) in [(self.whole, 1.0), (self.half, room_light::KEPT)] {
            if let Some(Light3d(light)) = tree.get_mut(node) {
                light.energy = FILL_ENERGY * share * part;
                light.visible = !tiers.is_classic;
            }
        }
    }

    /// All of it, linear, and where it comes from.
    #[must_use]
    pub fn whole(share: f32) -> (Vec3, Vec3) {
        (linear(FILL) * FILL_ENERGY * share, fill_turn() * Vec3::Z)
    }
}

/// The lamps of an area that only light who moves, because their light on the rooms is in the light maps.
#[derive(Debug, Default)]
pub struct Lamps {
    placed: Vec<(NodeId, Lamp)>,
    /// Those that only make the ambient light around them brighter.
    ambient: Vec<(NodeId, Lamp)>,
    /// Those that throw shadows.
    casters: Vec<(NodeId, Lamp)>,
    until_choice: f32,
}

/// A lamp of a model that shines on people. None of these stays inside of someone: see [`clear_of`].
#[derive(Debug, Clone, Copy)]
struct ShinesOnPeople;

/// What [`put_up`] did.
#[derive(Debug, Default)]
pub struct PutUp {
    /// Lamps that only light who moves, because their light on the rooms is in the light maps.
    pub for_actors: Vec<(NodeId, Lamp)>,
    /// The places of lamps that only add to the ambient light of whoever is near.
    pub ambient: Vec<(NodeId, Lamp)>,
    pub casters: Vec<(NodeId, Lamp)>,
}

/// The original's light at a distance from a lamp.
#[must_use]
pub fn original_strength(distance: f32, radius: f32) -> f32 {
    let radius = radius.max(0.1);
    1.0 / (1.0 + 9.0 * distance * distance / (2.0 * radius * radius))
}

/// The energy with which a lamp here is as bright as in the original at half its radius.
#[must_use]
pub fn fitted_energy(radius: f32, multiplier: f32) -> f32 {
    let radius = radius.max(0.1);
    let at_half = (1.0 - 0.5_f32.powi(4)).powi(2) * (radius * 0.5).powf(-ACTOR_LAMP_DECAY);
    original_strength(radius * 0.5, radius) / at_half * multiplier.min(MAX_MULTIPLIER)
}

/// How bright a lamp is drawn.
#[must_use]
pub fn energy(lamp: &Lamp, light_mapped: bool) -> f32 {
    let multiplier = lamp.multiplier.max(0.0);
    match (lamp.ambient_only, light_mapped) {
        (true, _) => multiplier * 0.5,
        (false, true) => fitted_energy(lamp.radius, multiplier),
        (false, false) => multiplier,
    }
}

/// Put up the lamps of a model that is in the scene.
pub fn put_up(tree: &mut Tree, node: NodeId, model: &AreaModel, kind: LampKind) -> PutUp {
    let mut out = PutUp::default();
    for (bone, lamp) in &model.lamps {
        // What it does to the rooms is in their light maps.
        let is_dark = lamp.radius <= 0.0;
        if is_dark || (model.light_mapped && !lamp.lights_actors()) {
            continue;
        }
        // It is on the bone itself, where clips look for what they change.
        let Some(node) = tree.bone_node(node, bone) else {
            continue;
        };
        if model.light_mapped && lamp.ambient_only {
            out.ambient.push((node, lamp.clone()));
            continue;
        }
        if lamp.has_shadow() {
            out.casters.push((node, lamp.clone()));
        }
        let (decay, specular) = match (lamp.ambient_only, model.light_mapped) {
            (true, _) => (0.8, 0.0),
            (false, true) => (ACTOR_LAMP_DECAY, 0.5),
            (false, false) => (1.4, 0.5),
        };
        let shape = LightKind::Omni {
            position: Vec3::ZERO,
            range: lamp.radius,
            decay,
            size: 0.0,
        };
        let light = Light {
            kind: shape,
            specular,
            layers: if model.light_mapped {
                ACTORS
            } else {
                ACTORS | BAKED
            },
            shadow: lamp.has_shadow().then(|| Shadow {
                bias: 0.05,
                ..Shadow::default()
            }),
            fade: Some((MAX_DISTANCE - 5.0 + lamp.radius, 5.0)),
            ..Light::omni(
                Vec3::ZERO,
                lamp.radius,
                linear(Vec3::from(lamp.color)),
                energy(lamp, model.light_mapped),
            )
        };
        tree.insert(node, Light3d(light));
        tree.insert(node, ShinesOnPeople);
        if model.light_mapped && !lamp.ambient_only {
            let weight = LampWeight {
                importance: 0.0,
                kind: LampKind::Character,
            };
            tree.insert(node, weight);
            out.for_actors.push((node, lamp.clone()));
        } else if kind == LampKind::Effect {
            let weight = LampWeight {
                importance: importance(lamp, 0.0),
                kind,
            };
            tree.insert(node, weight);
        }
    }
    out
}

impl Lamps {
    /// Put up the lamps of a model that is in the scene.
    pub fn add(&mut self, tree: &mut Tree, node: NodeId, model: &AreaModel) {
        let own = put_up(tree, node, model, LampKind::default());
        self.placed.extend(own.for_actors);
        self.ambient.extend(own.ambient);
        self.casters.extend(own.casters);
        self.until_choice = 0.0;
    }

    /// The lamps that can throw someone's shadow now, or nothing in an area that has none, lit or not.
    #[must_use]
    pub fn casters(&self, tree: &Tree) -> Option<Vec<Caster>> {
        let there = self.casters.iter().filter(|(node, _)| tree.contains(*node));
        let there: Vec<_> = there.collect();
        if there.is_empty() {
            return None;
        }
        let shown = there.into_iter().filter(|(node, _)| tree.is_shown(*node));
        let casters = shown.map(|(node, lamp)| Caster {
            node: *node,
            at: tree.global_transform(*node).translation.into(),
            range: lamp.radius,
            brightness: luminance(Vec3::from(lamp.color)) * lamp.multiplier.max(0.0),
        });
        Some(casters.collect())
    }

    /// What lamps add to the ambient light at a place, as it is stored.
    #[must_use]
    pub fn ambient_at(&self, tree: &Tree, at: Vec3) -> Vec3 {
        let shown = self
            .ambient
            .iter()
            .filter(|(node, _)| tree.contains(*node) && tree.is_shown(*node));
        let light = shown.map(|(node, lamp)| {
            let place = Vec3::from(tree.global_transform(*node).translation);
            let distance = place.distance(at);
            if distance > lamp.radius {
                return Vec3::ZERO;
            }
            let strength = lamp.multiplier.max(0.0) * original_strength(distance, lamp.radius);
            Vec3::from(lamp.color) * strength
        });
        light.sum()
    }

    /// The lamps for actors go by who stands in their light, and not only by where the camera is.
    pub fn update(&mut self, tree: &mut Tree, actors: &[Vec3], delta: f32) {
        self.until_choice -= delta;
        if self.until_choice > 0.0 {
            return;
        }
        self.until_choice = CHOOSE_EVERY;
        self.placed.retain(|(node, _)| tree.contains(*node));
        self.ambient.retain(|(node, _)| tree.contains(*node));
        self.casters.retain(|(node, _)| tree.contains(*node));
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
        keep_clear(tree, actors);
    }
}

/// Move the lamps out of whoever stands in them, and those back that nobody stands in any more.
fn keep_clear(tree: &mut Tree, actors: &[Vec3]) {
    let lamps: Vec<NodeId> = tree
        .iter::<ShinesOnPeople>()
        .map(|(node, _)| node)
        .collect();
    for node in lamps {
        let place = tree.global_transform(node);
        match clear_of(Vec3::from(place.translation), actors) {
            Some(clear) => {
                let offset = LightOffset3d(place.inverse().transform_point3(clear));
                if tree.get::<LightOffset3d>(node) != Some(&offset) {
                    tree.insert(node, offset);
                }
            }
            None => _ = tree.remove::<LightOffset3d>(node),
        }
    }
}

/// Where a lamp shines from that is inside of someone, such as that of a screen whose reader stands close to it. It would make them
/// white from there, so it moves out to their side. `None` if it is clear of all of them. `actors` are where they stand.
fn clear_of(lamp: Vec3, actors: &[Vec3]) -> Option<Vec3> {
    let away = |feet: &Vec3| Vec2::new(lamp.x - feet.x, lamp.z - feet.z);
    let inside = actors.iter().filter(|feet| {
        (feet.y..=feet.y + ACTOR_HEIGHT).contains(&lamp.y) && away(feet).length() < ACTOR_GAP
    });
    let feet = inside.min_by(|a, b| away(a).length().total_cmp(&away(b).length()))?;
    let way = away(feet);
    let way = if way.length() < 0.01 {
        Vec2::X
    } else {
        way.normalize()
    };
    let out = way * ACTOR_GAP;
    Some(Vec3::new(feet.x + out.x, lamp.y, feet.z + out.y))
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
    fn a_lamp_moves_out_of_whoever_stands_in_it() {
        let clear = |lamp: Vec3| clear_of(lamp, &[Vec3::X * 9.0, Vec3::ZERO]);
        let chest = clear(Vec3::new(0.1, 1.4, 0.0)).expect("it is inside");
        assert!(chest.abs_diff_eq(Vec3::new(ACTOR_GAP, 1.4, 0.0), 1e-5));
        assert!(clear(Vec3::Y).is_some_and(|out| out.x == ACTOR_GAP));
        assert_eq!(clear(Vec3::new(0.2, 3.0, 0.0)), None, "above the head");
        assert_eq!(clear(Vec3::new(0.7, 1.4, 0.0)), None, "beside them");
    }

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
        let environment = environment(&area, Vec3::ZERO, &Tiers::default());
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
        let area = AreaLightingView {
            dynamic_ambient: color,
            ..Default::default()
        };
        environment(&area, Vec3::ZERO, &Tiers::default()).ambient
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
