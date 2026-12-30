// SPDX-License-Identifier: GPL-3.0-or-later
//! The shells of `visualeffects.2da` (`progfx` 1401 to 1499): the body drawn again a hair larger, with an effect texture that
//! is added as light, such as for a shield or for stealth. They cover everything of the character, such as a head and a mask,
//! but not what it holds. The rules are those of `prog_fx.gd`.

use std::collections::BTreeMap;

use siloxide::asset::ImageData;
use siloxide::prelude::*;
use siloxide::render::{Material, MaterialId, Overlay, Value};
use siloxide::world::SharedPicture;

use super::kit::shader;
use super::scene::Scene;
use super::visuals::Life;
use crate::area::cast::meshes;
use crate::files;

/// No more than so many at once.
const MOST: usize = 48;

/// A texture, and its columns, rows and frames a second. One frame means that it scrolls instead.
type Picture = (SharedPicture, Vec3);

struct Shell {
    index: usize,
    life: Life,
    picture: Picture,
    material: MaterialId,
    /// The meshes that it is on.
    on: Vec<NodeId>,
    age: f32,
}

/// Every shell that someone wears.
#[derive(Default)]
pub struct Shells {
    /// `None` for a texture that the content does not have.
    pictures: BTreeMap<String, Option<Picture>>,
    worn: Vec<Shell>,
}

impl std::fmt::Debug for Shells {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Shells")
            .field("worn", &self.worn.len())
            .finish_non_exhaustive()
    }
}

impl Shells {
    /// The bodies are gone already.
    pub fn forget(&mut self, tree: &mut Tree) {
        for shell in self.worn.drain(..) {
            if let Ok(renderer) = tree.renderer() {
                renderer.remove_material(shell.material);
            }
        }
        // Another game may have other textures of the same names.
        self.pictures.clear();
    }

    #[must_use]
    pub fn count(&self) -> usize {
        self.worn.len()
    }
}

impl Scene<'_> {
    /// Draw someone again with a texture for as long as `life` says.
    pub fn wear_shell(&mut self, index: usize, texture: &str, life: Life) {
        if self.shells.worn.len() >= MOST {
            return;
        }
        let Some(picture) = self.shell_picture(texture) else {
            return;
        };
        let made = material(self.tree, &picture);
        let Some(material) = self.kit.checked(made) else {
            return;
        };
        self.shells.worn.push(Shell {
            index,
            life,
            picture,
            material,
            on: Vec::new(),
            age: 0.0,
        });
    }

    fn shell_picture(&mut self, name: &str) -> Option<Picture> {
        if let Some(known) = self.shells.pictures.get(name) {
            return known.clone();
        }
        let (audio, cache) = (&self.play.audio, &self.play.cache_dir);
        let found = match audio.flipbook_file(cache, name) {
            Some((file, book)) => {
                let grid = Vec3::new(book.numx as f32, book.numy as f32, book.fps as f32);
                Some((file, grid))
            }
            None => audio
                .icon_file(cache, name)
                .map(|file| (file, Vec3::new(1.0, 1.0, 0.0))),
        };
        let picture = found.and_then(|(file, grid)| {
            let image = ImageData::decode(&files::read(&file).ok()?).ok()?;
            Some((self.tree.share_picture(&image).ok()?, grid))
        });
        if picture.is_none() {
            log::warn!("there is no picture for the shell {name}");
        }
        self.shells
            .pictures
            .insert(name.to_owned(), picture.clone());
        picture
    }

    /// Keep every shell on the body that its wearer has now, and let it move.
    pub fn move_shells(&mut self) {
        let mut all = std::mem::take(&mut self.shells.worn);
        let seconds = self.seconds;
        all.retain_mut(|shell| {
            shell.age += seconds;
            let is_over = shell.life.is_over(shell.age);
            let meshes = match self.member(shell.index).filter(|_| !is_over) {
                Some(member) => {
                    let body = member.body.as_ref().map(|body| body.node);
                    let hands = member.hands.iter().flatten();
                    let hands: Vec<NodeId> = hands.map(|hand| hand.node).collect();
                    body.map_or_else(Vec::new, |body| meshes(self.tree, body, &hands))
                }
                None => Vec::new(),
            };
            for node in std::mem::take(&mut shell.on) {
                if !meshes.contains(&node)
                    && let Some(mesh) = self.tree.get_mut::<Mesh3d>(node)
                {
                    let overlays = &mut mesh.instance.overlays;
                    overlays.retain(|overlay| overlay.material != shell.material);
                }
            }
            // What is put on later is covered too.
            for node in &meshes {
                if let Some(mesh) = self.tree.get_mut::<Mesh3d>(*node)
                    && (mesh.instance.overlays.iter())
                        .all(|overlay| overlay.material != shell.material)
                {
                    let shell = Overlay::from(shell.material);
                    mesh.instance.overlays.push(shell);
                }
            }
            shell.on = meshes;
            if let Ok(renderer) = self.tree.renderer() {
                if is_over {
                    renderer.remove_material(shell.material);
                } else if let Some(material) = renderer.material_mut(shell.material) {
                    let grid = shell.picture.1.extend(shell.age);
                    // It is in the shader.
                    _ = material.set("grid", Value::from(grid));
                }
            }
            !is_over
        });
        self.shells.worn = all;
    }
}

fn material(tree: &mut Tree, (picture, grid): &Picture) -> Result<MaterialId, BoxError> {
    let shader = shader("shell.wgsl", include_str!("shaders/shell.wgsl"), &[])?;
    let material = Material::new(&shader)
        .with("picture", picture.id())?
        .with("grid", grid.extend(0.0))?;
    Ok(tree.renderer()?.create_material(material))
}
