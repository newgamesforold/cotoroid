// SPDX-License-Identifier: GPL-3.0-or-later
//! Turns the materials of converted models into Siloxide's.
//!
//! What the converter writes is described in ADR-0004: the light map is in the place of glTF's occlusion texture,
//! and what glTF has no word for is under `extras.kotor`.

use std::collections::BTreeMap;

use serde::Deserialize;
use siloxide::asset::{AlphaMode as FileAlpha, ImageData, ModelMaterial, TextureUse};
use siloxide::gpu::{Cull, TextureId};
use siloxide::prelude::*;
use siloxide::render::{AlphaMode, BlendMode, DepthWrite, Material, RenderError, SurfaceShader};
use siloxide::world::{ModelTextures, SharedPicture, standard_material};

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

/// What a surface is made of beside the pictures that its model names.
#[derive(Debug, Clone, Default)]
pub struct Extra {
    pub features: Features,
    /// What it reflects.
    pub around: Option<ImageData>,
    pub relief: Option<ImageData>,
}

/// Makes materials.
#[derive(Debug)]
pub struct Materials {
    shaders: BTreeMap<Vec<&'static str>, SurfaceShader>,
    /// The waves of water, once there is some.
    waves: Option<[SharedPicture; 2]>,
}

/// The same on the GPU. It has to be kept as long as the material.
#[derive(Debug, Clone, Default)]
pub struct Ready {
    features: Features,
    around: Option<SharedPicture>,
    relief: Option<SharedPicture>,
    waves: Option<[SharedPicture; 2]>,
}

impl Materials {
    pub fn new() -> Result<Self, RenderError> {
        let mut made = Self {
            shaders: BTreeMap::new(),
            waves: None,
        };
        // Most rooms are made of these.
        for defines in [vec!["LIGHT_MAP"], vec!["LIGHT_MAP", "CUT"]] {
            made.shader(defines)?;
        }
        Ok(made)
    }

    fn shader(&mut self, defines: Vec<&'static str>) -> Result<SurfaceShader, RenderError> {
        if let Some(known) = self.shaders.get(&defines) {
            return Ok(known.clone());
        }
        let shader = SurfaceShader::with_options("surface.wgsl", SURFACE, &[], &defines)?;
        self.shaders.insert(defines, shader.clone());
        Ok(shader)
    }

    /// Bring the pictures of a surface to the GPU.
    pub fn bring(&mut self, tree: &mut Tree, extra: Extra) -> Result<Ready, BoxError> {
        let mut share =
            |image: Option<ImageData>| image.map(|image| tree.share_picture(&image)).transpose();
        let (around, relief) = (share(extra.around)?, share(extra.relief)?);
        let waves = match extra.features.kind {
            Kind::Water => Some(self.waves(tree)?),
            _ => None,
        };
        Ok(Ready {
            features: extra.features,
            around,
            relief,
            waves,
        })
    }

    /// `fogged` is whether the model it is for disappears in fog.
    pub fn make(
        &mut self,
        material: &ModelMaterial,
        textures: &ModelTextures,
        extra: &Ready,
        fogged: bool,
    ) -> Material {
        let has_picture = material.base_color_texture.is_some();
        if is_light_mapped(material) || has_picture && extra.features.any() {
            match self.surface(material, textures, extra, fogged) {
                Ok(made) => return made,
                Err(error) => log::warn!(
                    "the material {} is shown without its light map and the like: {error}",
                    material.name
                ),
            }
        }
        standard(material, textures, fogged)
    }

    fn waves(&mut self, tree: &mut Tree) -> Result<[SharedPicture; 2], BoxError> {
        if let Some(waves) = &self.waves {
            return Ok(waves.clone());
        }
        let first = tree.share_picture(&relief::waves(false)?)?;
        let second = tree.share_picture(&relief::waves(true)?)?;
        Ok(self.waves.insert([first, second]).clone())
    }

    fn surface(
        &mut self,
        material: &ModelMaterial,
        textures: &ModelTextures,
        extra: &Ready,
        fogged: bool,
    ) -> Result<Material, RenderError> {
        let features = &extra.features;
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
        ];
        let own = own.into_iter().filter_map(|(is, name)| is.then_some(name));
        let shader = self.shader(own.chain(around).collect())?;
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
        made.state.specular = is_lit && (is_water || around == Some("ENV_SKY"));
        made.state.ambient = !is_mapped && !is_water;
        if material.double_sided {
            made.state.cull = Cull::None;
        }
        made.state.fog = fogged && !is_glow;
        Ok(made)
    }
}

/// A plain surface under the lamps.
fn standard(material: &ModelMaterial, textures: &ModelTextures, fogged: bool) -> Material {
    let mut standard = standard_material(material, textures);
    // The texture there is a light map, whatever glTF says.
    standard.ao_map = None;
    standard.state.fog = fogged;
    standard.state.specular = false;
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
