// SPDX-License-Identifier: GPL-3.0-or-later
//! The flares of bright lamps, on the lamp and along the line to the middle of the picture.

use std::path::Path;

use cotoroid_frontend::session::texture_file;
use siloxide::asset::{MeshData, Transform};
use siloxide::prelude::*;
use siloxide::render::{
    Instance, Material, MaterialId, MeshId, PackedMesh, ShadowCasting, SurfaceShader,
};
use siloxide::world::SharedPicture;

use super::light::THINGS;
use super::models::{AreaModel, AskedPicture, Lamp, Models};

const SHADER: &str = include_str!("flares.wgsl");
/// Not more lamps than this have one at a time: the nearest.
const MOST: usize = 4;
/// The outer share of its radius in which a flare gets weaker.
const FADE: f32 = 0.25;
/// The size of a flare in metres: for each unit of its file, at most, and where the file says nothing.
const UNIT: f32 = 0.2;
const LARGEST: f32 = 10.0;
const USUAL: f32 = 0.9;

/// One picture of a flare.
#[derive(Debug, Clone, PartialEq)]
struct Element {
    picture: String,
    size: f32,
    /// Where it is on the line, from 0 in the middle of the picture to 1 at the lamp.
    along: f32,
}

fn elements(lamp: &Lamp) -> Vec<Element> {
    let (Some(sizes), Some(places)) = (&lamp.flare_sizes, &lamp.flare_positions) else {
        let first = lamp.flare_textures.iter().take(1);
        return first
            .map(|picture| Element {
                picture: picture.clone(),
                size: USUAL,
                along: 1.0,
            })
            .collect();
    };
    let all = lamp.flare_textures.iter().zip(sizes).zip(places);
    all.filter(|((_, size), _)| **size > 0.0 && size.is_finite())
        .map(|((picture, size), along)| Element {
            picture: picture.clone(),
            size: (size * UNIT).min(LARGEST),
            along: *along,
        })
        .collect()
}

/// How strong a flare is from somewhere.
fn strength(radius: f32, distance: f32) -> f32 {
    ((radius - distance) / (radius * FADE)).clamp(0.0, 1.0)
}

#[derive(Debug)]
struct Flare {
    lamp: NodeId,
    radius: f32,
    tint: Vec3,
    /// What is still to come, as soon as someone is near.
    waits: Vec<Element>,
    shown: Vec<NodeId>,
}

/// All flares of the present area.
#[derive(Debug, Default)]
pub struct Flares {
    all: Vec<Flare>,
    quad: Option<MeshId>,
    materials: Vec<(MaterialId, SharedPicture)>,
}

impl Flares {
    /// Let the lamps of a model that is in the scene have theirs.
    pub fn add(&mut self, tree: &mut Tree, node: NodeId, model: &AreaModel) {
        for (name, lamp) in &model.lamps {
            let waits = elements(lamp);
            if lamp.flare_radius <= 0.0 || waits.is_empty() {
                continue;
            }
            let color = Vec3::from(lamp.color);
            let brightest = color.max_element();
            let tint = if brightest > 0.001 {
                color / brightest
            } else {
                Vec3::ONE
            };
            if let Some(lamp_node) = tree.bone_node(node, name) {
                self.all.push(Flare {
                    lamp: lamp_node,
                    radius: lamp.flare_radius,
                    tint: super::light::linear(tint),
                    waits,
                    shown: Vec::new(),
                });
            }
        }
    }

    pub fn update(&mut self, tree: &mut Tree, models: &mut Models, cache: &Path, camera: Vec3) {
        self.all.retain(|flare| tree.contains(flare.lamp));
        let mut near: Vec<(usize, f32)> = Vec::new();
        for (index, flare) in self.all.iter().enumerate() {
            let distance = camera.distance(tree.global_transform(flare.lamp).translation.into());
            if distance < flare.radius && tree.is_shown(flare.lamp) {
                near.push((index, distance));
            }
        }
        near.sort_by(|a, b| a.1.total_cmp(&b.1));
        near.truncate(MOST);
        for index in 0..self.all.len() {
            let distance = near.iter().find(|own| own.0 == index).map(|own| own.1);
            if distance.is_some() {
                self.make(tree, models, cache, index);
            }
            let flare = &self.all[index];
            for node in &flare.shown {
                if let Some(mesh) = tree.get_mut::<Mesh3d>(*node) {
                    mesh.instance.visible = distance.is_some();
                    let strong = distance.map_or(0.0, |far| strength(flare.radius, far));
                    mesh.set_value("strength", strong);
                }
            }
        }
    }

    /// Show what of a flare has been read by now.
    fn make(&mut self, tree: &mut Tree, models: &mut Models, cache: &Path, index: usize) {
        let mut waits = std::mem::take(&mut self.all[index].waits);
        waits.retain(|element| {
            let file = texture_file(cache, &element.picture);
            let asked = file.map(|file| models.ask_picture(tree, &file));
            match asked {
                Some(AskedPicture::Wait) => return true,
                Some(AskedPicture::Here(picture)) => {
                    if let Err(error) = self.show(tree, index, element, picture) {
                        log::error!("could not show the flare of a lamp: {error}");
                    }
                }
                None | Some(AskedPicture::Never) => {
                    log::warn!("there is no picture {} for a flare", element.picture);
                }
            }
            false
        });
        self.all[index].waits = waits;
    }

    fn show(
        &mut self,
        tree: &mut Tree,
        index: usize,
        element: &Element,
        picture: SharedPicture,
    ) -> Result<(), BoxError> {
        let flare = &mut self.all[index];
        let shader = SurfaceShader::with_options("flares.wgsl", SHADER, &[], &[])?;
        let material = Material::new(&shader)
            .with("picture", picture.id())?
            .with("tint", flare.tint)?
            .with("size", element.size)?
            .with("along", element.along)?;
        let renderer = tree.renderer()?;
        let quad = match self.quad {
            Some(quad) => quad,
            None => renderer.create_mesh(PackedMesh::new(&MeshData::quad(Vec2::ONE))?)?,
        };
        self.quad = Some(quad);
        let material = renderer.create_material(material);
        self.materials.push((material, picture));
        let node = tree.spawn_3d(flare.lamp, "flare", Transform::default());
        let mut mesh = Mesh3d::new(quad, material);
        mesh.instance = Instance {
            layers: THINGS,
            shadow: ShadowCasting::Off,
            // It goes anywhere in the picture.
            margin: flare.radius,
            ..Instance::new(quad, material)
        };
        tree.insert(node, mesh);
        flare.shown.push(node);
        Ok(())
    }

    /// Let go of everything.
    pub fn clear(&mut self, tree: &mut Tree) {
        for flare in self.all.drain(..) {
            for node in flare.shown {
                tree.free(node);
            }
        }
        if let Ok(renderer) = tree.renderer() {
            for (material, _) in self.materials.drain(..) {
                renderer.remove_material(material);
            }
            if let Some(quad) = self.quad.take() {
                renderer.remove_mesh(quad);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shader_can_be_read() -> Result<(), BoxError> {
        let shader = SurfaceShader::with_options("flares.wgsl", SHADER, &[], &[])?;
        Material::new(&shader)
            .with("tint", Vec3::ONE)?
            .with("size", 1.0)?
            .with("along", 1.0)?;
        Ok(())
    }

    #[test]
    fn a_flare_has_a_picture_for_each_size_and_place() {
        let mut lamp = Lamp {
            flare_textures: ["a", "b", "c"].map(str::to_owned).into(),
            ..Lamp::default()
        };
        let own = elements(&lamp);
        assert_eq!((own.len(), own[0].size, own[0].along), (1, USUAL, 1.0));
        lamp.flare_sizes = Some(vec![4.0, 0.0, 900.0]);
        lamp.flare_positions = Some(vec![1.0, 0.5, -0.5]);
        let own = elements(&lamp);
        assert_eq!(own.len(), 2);
        assert!((own[0].size - 0.8).abs() < 1e-6);
        assert_eq!((own[1].size, own[1].along), (LARGEST, -0.5));
    }

    #[test]
    fn a_flare_goes_at_the_end_of_its_radius() {
        assert_eq!(strength(10.0, 2.0), 1.0);
        assert!((strength(10.0, 8.75) - 0.5).abs() < 1e-6);
        assert_eq!(strength(10.0, 11.0), 0.0);
    }
}
