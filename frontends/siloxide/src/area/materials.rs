// SPDX-License-Identifier: GPL-3.0-or-later
//! Turns the materials of converted models into Siloxide's.
//!
//! What the converter writes is described in ADR-0004: the light map is in the place of glTF's occlusion texture,
//! and what glTF has no word for is under `extras.kotor`.

use serde::Deserialize;
use siloxide::asset::{AlphaMode as FileAlpha, ModelMaterial};
use siloxide::gpu::{Cull, TextureId};
use siloxide::render::{AlphaMode, BlendMode, Material, RenderError, SurfaceShader};
use siloxide::world::{ModelTextures, standard_material};

const ROOM: &str = include_str!("room.wgsl");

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

/// Makes materials.
#[derive(Debug, Clone)]
pub struct Materials {
    /// The shader for light maps: opaque, cut out and blended, each with the light map on the second and on the first
    /// coordinates.
    room: [[SurfaceShader; 2]; 3],
}

impl Materials {
    pub fn new() -> Result<Self, RenderError> {
        let shader = |first: Option<&str>, second: Option<&str>| {
            let defines: Vec<&str> = [first, second].into_iter().flatten().collect();
            SurfaceShader::with_options("room.wgsl", ROOM, &[], &defines)
        };
        let both = |define| {
            Ok::<_, RenderError>([
                shader(define, None)?,
                shader(define, Some("LIGHT_ON_FIRST_UV"))?,
            ])
        };
        Ok(Self {
            room: [both(None)?, both(Some("CUT"))?, both(Some("BLEND"))?],
        })
    }

    /// `fogged` is whether the model it is for disappears in fog.
    #[must_use]
    pub fn make(
        &self,
        material: &ModelMaterial,
        textures: &ModelTextures,
        fogged: bool,
    ) -> Material {
        if is_light_mapped(material) {
            match self.light_mapped(material, textures, fogged) {
                Ok(made) => return made,
                Err(error) => log::warn!(
                    "the material {} is shown without its light map: {error}",
                    material.name
                ),
            }
        }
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

    fn light_mapped(
        &self,
        material: &ModelMaterial,
        textures: &ModelTextures,
        fogged: bool,
    ) -> Result<Material, RenderError> {
        let kind = match material.alpha {
            FileAlpha::Opaque => 0,
            FileAlpha::Mask(_) => 1,
            FileAlpha::Blend => 2,
        };
        let light_map = material.occlusion_texture;
        let on_first = light_map.is_some_and(|usage| usage.uv == 0);
        let shader = &self.room[kind][usize::from(on_first)];
        // Without its light map a surface is dark. With the light of the actors it would shine in a dark room.
        let light = light_map.and_then(|usage| textures.get(usage.texture));
        let picture = material
            .base_color_texture
            .and_then(|usage| textures.get(usage.texture));
        let mut made = Material::new(shader)
            .with("tint", material.base_color)?
            .with("picture", picture.map_or(TextureId::WHITE, |(id, _)| id))?;
        if let Some((light, _)) = light {
            made.set("light_map", light)?;
        }
        if let FileAlpha::Mask(threshold) = material.alpha {
            made.set("cut", threshold)?;
            made.state.alpha = AlphaMode::Coverage;
        }
        if material.double_sided {
            made.state.cull = Cull::None;
        }
        made.state.fog = fogged;
        Ok(made)
    }
}
