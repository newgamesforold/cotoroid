// SPDX-License-Identifier: GPL-3.0-or-later
//! Turns the materials of converted models into Siloxide's.
//!
//! What the converter writes is described in ADR-0004: the light map is in the place of glTF's occlusion texture,
//! and what glTF has no word for is under `extras.kotor`.

use std::sync::OnceLock;

use serde::Deserialize;
use siloxide::asset::{AlphaMode as FileAlpha, ImageData, ModelMaterial, TextureUse};
use siloxide::gpu::{Cull, TextureId};
use siloxide::prelude::*;
use siloxide::render::{
    AlphaMode, BlendMode, DepthWrite, Material, MaterialId, RenderError, SurfaceShader,
};
use siloxide::world::{
    ModelError, ModelTextures, SharedMaterial, SharedPicture, standard_material,
};

use super::relief;
use super::surfaces::{Around, Features, Kind};

const SURFACE: &str = include_str!("surface.wgsl");

/// What the converter says about a material beyond glTF.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct MaterialNotes {
    blending: Option<String>,
    lightmap_missing: bool,
}

/// What is under `extras.kotor` of a part of a converted model. Nothing, if it is not there or not as expected: a
/// model that lacks its notes is still a model.
pub fn notes<T: for<'a> Deserialize<'a> + Default>(extras: Option<&str>) -> T {
    #[derive(Deserialize)]
    struct Extras<T> {
        kotor: T,
    }
    extras
        .and_then(|text| serde_json::from_str::<Extras<T>>(text).ok())
        .map_or_else(T::default, |all| all.kotor)
}

/// Whether a material adds light, such as a beam or a flare. Such a thing hides nothing.
#[must_use]
pub fn is_glow(material: &ModelMaterial) -> bool {
    notes::<MaterialNotes>(material.extras.as_deref())
        .blending
        .as_deref()
        == Some("additive")
}

/// Whether the light of a material was worked out beforehand.
#[must_use]
pub fn is_light_mapped(material: &ModelMaterial) -> bool {
    let notes: MaterialNotes = notes(material.extras.as_deref());
    notes.blending.as_deref() != Some("additive")
        && material.base_color_texture.is_some()
        && (material.occlusion_texture.is_some() || notes.lightmap_missing)
}

/// While this is a resource, every surface has the engine's standard material, to compare what each costs.
#[derive(Debug)]
pub struct PlainMaterials;

/// What a surface is made of beside the pictures that its model names.
#[derive(Debug, Clone, Default)]
pub struct Extra {
    pub features: Features,
    /// What it reflects.
    pub around: Option<ImageData>,
    pub relief: Option<ImageData>,
}

/// The two pictures of waves that all water shares. They take a while, so whoever reads a model with water makes them.
pub fn waves() -> Option<&'static [ImageData; 2]> {
    static WAVES: OnceLock<Option<[ImageData; 2]>> = OnceLock::new();
    let made = WAVES.get_or_init(|| Some([relief::waves(false).ok()?, relief::waves(true).ok()?]));
    made.as_ref()
}

/// Make the material of a surface. `fogged` is whether the model it is for disappears in fog.
pub fn make(
    tree: &mut Tree,
    material: &ModelMaterial,
    textures: &ModelTextures,
    extra: &Extra,
    fogged: bool,
) -> Result<SharedMaterial, ModelError> {
    let has_picture = material.base_color_texture.is_some();
    let ready = Ready::bring(tree, extra)?;
    let mut made = None;
    let is_own = is_light_mapped(material) || has_picture && extra.features.any();
    if is_own && tree.resource::<PlainMaterials>().is_none() {
        match surface(material, textures, &extra.features, &ready, fogged) {
            Ok(mut own) => {
                if extra.features.is_figure {
                    own.next_pass = Some(front(tree, own.state.cull)?);
                }
                made = Some(own);
            }
            Err(error) => log::warn!(
                "the material {} is shown without its light map and the like: {error}",
                material.name
            ),
        }
    }
    let made = made.unwrap_or_else(|| standard(material, textures, fogged));
    // From here on it keeps its pictures.
    Ok(tree.share_material(made)?)
}

/// Draws nothing but how far away the front of a see-through figure is, before its colours are drawn. So its eyes and teeth do not show
/// through its face.
const FRONT: &str = "
render_mode unshaded, fog_disabled, shadows_disabled, depth_draw_always, alpha_blend;

fn vertex(v: ptr<function, Vertex>) {
    // The front itself must still be seen.
    v.position -= v.normal * 0.004;
}

fn surface(in: SurfaceIn, s: ptr<function, Surface>) {
    s.albedo = vec3f(0.0);
    s.alpha = 0.0;
}
";
/// Before all other see-through things.
const FRONT_PRIORITY: i8 = -10;

/// The materials made of [`FRONT`], one for each way to leave out sides. A resource of the tree.
#[derive(Debug, Default)]
struct Fronts(Vec<(Cull, SharedMaterial)>);

fn front(tree: &mut Tree, cull: Cull) -> Result<MaterialId, ModelError> {
    let known = tree.resource::<Fronts>().and_then(|fronts| {
        let mut fronts = fronts.0.iter();
        fronts.find(|(own, _)| *own == cull)
    });
    if let Some((_, known)) = known {
        return Ok(known.id());
    }
    let mut material = Material::new(&SurfaceShader::new("front of a figure", FRONT)?);
    material.state.cull = cull;
    material.priority = FRONT_PRIORITY;
    let made = tree.share_material(material)?;
    let id = made.id();
    if tree.resource::<Fronts>().is_none() {
        tree.insert_resource(Fronts::default());
    }
    if let Some(fronts) = tree.resource_mut::<Fronts>() {
        fronts.0.push((cull, made));
    }
    Ok(id)
}

/// The pictures of an [`Extra`] on the GPU.
struct Ready {
    around: Option<SharedPicture>,
    relief: Option<SharedPicture>,
    waves: Option<[SharedPicture; 2]>,
}

impl Ready {
    fn bring(tree: &mut Tree, extra: &Extra) -> Result<Self, ModelError> {
        let mut share = |image: Option<&ImageData>| {
            let shared = image.map(|image| tree.share_picture(image));
            shared.transpose()
        };
        let around = share(extra.around.as_ref())?;
        let relief = share(extra.relief.as_ref())?;
        let is_water = extra.features.kind == Kind::Water;
        let [first, second] = match waves().filter(|_| is_water) {
            Some([first, second]) => [share(Some(first))?, share(Some(second))?],
            None => [None, None],
        };
        Ok(Self {
            around,
            relief,
            waves: first.zip(second).map(|(first, second)| [first, second]),
        })
    }
}

fn surface(
    material: &ModelMaterial,
    textures: &ModelTextures,
    features: &Features,
    extra: &Ready,
    fogged: bool,
) -> Result<Material, RenderError> {
    let kind = features.kind;
    let is_glow = is_glow(material);
    let is_lit = !is_glow && kind != Kind::Sky;
    let is_mapped = is_lit && is_light_mapped(material);
    let light_map = material.occlusion_texture;
    let is_water = kind == Kind::Water;
    let is_blended = material.alpha == FileAlpha::Blend;
    let around = match (&features.around, &extra.around) {
        (None, _) => None,
        (Some(Around::Cube(_)), Some(_)) => Some("ENV_CUBE"),
        (Some(Around::Ball(_)), Some(_)) => Some("ENV_BALL"),
        _ => Some("ENV_SKY"),
    };
    let own = [
        (is_mapped, "LIGHT_MAP"),
        (
            is_mapped && light_map.is_some_and(|usage| usage.uv == 0),
            "LIGHT_ON_FIRST_UV",
        ),
        (
            is_lit && matches!(material.alpha, FileAlpha::Mask(_)),
            "CUT",
        ),
        (is_lit && is_blended && !is_water, "BLEND"),
        (features.alpha_is_mask && !is_water, "MASK"),
        (is_glow, "GLOW"),
        (kind == Kind::Sky, "SKY"),
        (kind == Kind::Sky && features.is_once, "CLAMP"),
        (kind == Kind::ForceField, "FIELD"),
        (is_water, "WATER"),
        (kind == Kind::Decal, "DECAL"),
        (features.cycle.is_some(), "CYCLE"),
        (features.scrolls && features.cycle.is_none(), "SCROLL"),
        (features.is_keyed, "KEYED"),
        (extra.relief.is_some(), "RELIEF"),
        (features.flutters, "FLUTTER"),
    ];
    let own = own.into_iter().filter_map(|(is, name)| is.then_some(name));
    let defines: Vec<&str> = own.chain(around).collect();
    // The engine has each variant once, however many materials ask for it.
    let shader = SurfaceShader::with_options("surface.wgsl", SURFACE, &[], &defines)?;
    let id = |usage: Option<TextureUse>| textures.get(usage?.texture).map(|(id, _)| id);
    let mut made = Material::new(&shader)
        .with("tint", material.base_color)?
        .with(
            "picture",
            id(material.base_color_texture).unwrap_or(TextureId::WHITE),
        )?
        .with("roughness", material.roughness)?
        .with("metallic", material.metallic)?;
    // Without its light map a surface is dark. With the light of the actors it would shine in a dark room.
    if let Some(light) = id(light_map).filter(|_| is_mapped) {
        made.set("light_map", light)?;
    }
    for (name, picture) in [("surroundings", &extra.around), ("relief", &extra.relief)] {
        if let Some(picture) = picture {
            made.set(name, picture.id())?;
        }
    }
    if let Some(cycle) = features.cycle {
        made.set("cycle", cycle)?;
    }
    if is_water {
        made.set("water_alpha", features.water_alpha)?;
        if let Some([first, second]) = &extra.waves {
            made.set("waves_a", first.id())?;
            made.set("waves_b", second.id())?;
        }
        made.state.alpha = AlphaMode::Blend;
        made.state.depth_write = DepthWrite::Always;
        made.state.cull = Cull::None;
        // Whatever lies under it shows through it, and is drawn first.
        made.priority = 1;
    } else if is_glow {
        made.state.alpha = AlphaMode::Blend;
        made.state.blend = BlendMode::Add;
        made.state.unshaded = true;
    } else if let FileAlpha::Mask(threshold) = material.alpha {
        made.set("cut", threshold)?;
        made.state.alpha = AlphaMode::Coverage;
    } else if is_blended && kind != Kind::Decal {
        // Hair and the like: its solid parts must hide what is behind them. What only has a mask is as solid everywhere.
        made.state.alpha = AlphaMode::DepthPrepass;
        if features.alpha_is_mask {
            made.state.alpha = AlphaMode::Blend;
            made.state.depth_write = DepthWrite::Always;
        }
    } else if is_blended {
        made.state.alpha = AlphaMode::Blend;
    }
    made.state.unshaded |= kind == Kind::Sky;
    made.state.ambient = !is_mapped && !is_water;
    let shines = is_water || around == Some("ENV_SKY");
    // What does not shine has a gloss of 0 in the shader. See `standard` for why it is not switched off.
    made.state.specular = is_lit && (shines || made.state.ambient);
    if material.double_sided {
        made.state.cull = Cull::None;
    }
    made.state.fog = fogged && !is_glow;
    Ok(made)
}

/// A plain surface under the lamps.
fn standard(material: &ModelMaterial, textures: &ModelTextures, fogged: bool) -> Material {
    let mut standard = standard_material(material, textures);
    // The texture there is a light map, whatever glTF says.
    standard.ao_map = None;
    standard.state.fog = fogged;
    // No gloss. It must not be switched off: the engine then adds the whole reflection of a room to whatever takes ambient light.
    standard.specular = 0.0;
    standard.metallic = 0.0;
    standard.state.lambert = true;
    if is_glow(material) {
        standard.state.unshaded = true;
        standard.state.blend = BlendMode::Add;
        standard.state.fog = false;
    }
    match material.alpha {
        FileAlpha::Mask(_) => {
            standard.state.alpha = AlphaMode::Coverage;
            standard.alpha_edge = 0.3;
        }
        // Hair and the like: its solid parts must hide what is behind them.
        FileAlpha::Blend if !is_glow(material) && !material.double_sided => {
            standard.state.alpha = AlphaMode::DepthPrepass;
        }
        FileAlpha::Blend | FileAlpha::Opaque => {}
    }
    standard.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What cannot be made is shown without its looks while the game goes on, so nobody would hear of a mistake in a shader.
    #[test]
    fn the_rarer_shaders_can_be_made() -> Result<(), BoxError> {
        siloxide::testing::Robot::new(crate::config(), |tree, _| {
            for defines in [
                &["SKY"][..],
                &["SKY", "CLAMP"],
                &["LIGHT_MAP", "FLUTTER"],
                &["BLEND", "KEYED", "FLUTTER"],
            ] {
                let shader = SurfaceShader::with_options("surface.wgsl", SURFACE, &[], defines)?;
                tree.share_material(Material::new(&shader))?;
            }
            let first = front(tree, Cull::Back)?;
            assert_eq!(front(tree, Cull::Back)?, first, "all figures share it");
            assert_ne!(front(tree, Cull::None)?, first);
            Ok(())
        })?;
        Ok(())
    }
}
