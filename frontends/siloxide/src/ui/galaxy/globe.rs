// SPDX-License-Identifier: GPL-3.0-or-later
//! A planet in a small world of its own that turns: its model if the asset cache has it, else a ball with its picture, or
//! the Star Forge built in code.

use std::path::PathBuf;

use cotoroid_assets::convert::convert_icon;
use cotoroid_resources::ResourceManager;
use siloxide::asset::{Aabb, Job, Loader, MeshData, Transform};
use siloxide::prelude::*;
use siloxide::render::{MaterialId, MeshId, PackedMesh, ShadowCasting, StandardMaterial};
use siloxide::world::{Mesh3d, SharedPicture};
use siloxide::{ModelViewElement, model_view};

use super::star_forge;
use crate::area::models::{AreaModel, Asked, AskedPicture};
use crate::play::Play;
use crate::ui::figure::with_models;

/// How much of the height of its view a planet takes.
pub const SHARE: f32 = 0.79;

/// What a planet looks like.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Body {
    pub row: i32,
    pub model: String,
    pub icon: String,
}

/// Shows a planet that turns by this much in a second. The mouse goes through it.
#[must_use]
pub fn globe(body: Body, spin: f32) -> Element<View> {
    model_view(move |tree, world| {
        let holder = tree.spawn_3d(world, "globe", Transform::default());
        tree.attach(
            holder,
            Globe {
                body: body.clone(),
                ..Globe::default()
            },
        );
    })
    .model_view(move |view| {
        // It leans towards who looks at it.
        view.pitch = 0.3;
        view.spin = spin;
        (view.can_turn, view.can_zoom) = (false, false);
        view.frame = Some(Aabb::new(
            Vec3::new(-0.35, -0.5, -0.35),
            Vec3::new(0.35, 0.5, 0.35),
        ));
    })
    .untouchable()
}

/// Reads and makes what the globe needs, and puts it there.
#[derive(Default)]
struct Globe {
    body: Body,
    is_done: bool,
    /// Finds the file of the picture.
    search: Option<(Loader, Job<Option<PathBuf>>)>,
    /// Where the picture is, once that is known.
    file: Option<Option<PathBuf>>,
    /// The picture on it must stay as long as the ball.
    picture: Option<SharedPicture>,
    own: Option<(MeshId, MaterialId)>,
}

impl std::fmt::Debug for Globe {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Globe")
            .field("body", &self.body)
            .field("is_done", &self.is_done)
            .finish_non_exhaustive()
    }
}

impl Behavior for Globe {
    fn process(&mut self, tree: &mut Tree, holder: NodeId, _: f32) {
        if !self.is_done {
            self.is_done = self.make(tree, holder);
        }
    }

    fn exit(&mut self, tree: &mut Tree, _: NodeId) {
        let own = self.own.take().zip(tree.renderer().ok());
        if let Some(((mesh, material), renderer)) = own {
            renderer.remove_mesh(mesh);
            renderer.remove_material(material);
        }
    }
}

impl Globe {
    /// Returns whether it is there, or cannot be.
    fn make(&mut self, tree: &mut Tree, holder: NodeId) -> bool {
        if !self.body.model.is_empty() {
            let name = &self.body.model;
            match with_models(tree, |models, tree| models.ask(tree, name)) {
                Some(Asked::Wait) => return false,
                Some(Asked::Here(model)) => {
                    show(tree, holder, &model);
                    return true;
                }
                Some(Asked::Never) | None => {}
            }
        }
        if self.body.icon.eq_ignore_ascii_case(star_forge::ICON) {
            match star_forge::show(tree, holder, star_forge::HEIGHT) {
                Ok(own) => self.own = Some(own),
                Err(error) => log::warn!("the Star Forge cannot be shown: {error}"),
            }
            return true;
        }
        let Some(file) = self.picture(tree) else {
            return false;
        };
        let asked =
            file.and_then(|file| with_models(tree, |models, tree| models.ask_picture(tree, &file)));
        let picture = match asked {
            Some(AskedPicture::Wait) => return false,
            Some(AskedPicture::Here(picture)) => Some(picture),
            Some(AskedPicture::Never) | None => None,
        };
        let mut material = StandardMaterial {
            roughness: 0.85,
            ..StandardMaterial::default()
        };
        match &picture {
            Some(picture) => material.albedo_map = Some(picture.id()),
            None => material.albedo = tint(self.body.row).extend(1.0),
        }
        match ball(tree, material) {
            Ok(own) => {
                let mut look = Mesh3d::new(own.0, own.1);
                look.instance.shadow = ShadowCasting::Off;
                tree.insert(holder, look);
                (self.own, self.picture) = (Some(own), picture);
            }
            Err(error) => log::warn!("the planets cannot be shown: {error}"),
        }
        true
    }

    /// The file of the planet's picture. `None` while it is looked for.
    fn picture(&mut self, tree: &Tree) -> Option<Option<PathBuf>> {
        if let Some(file) = &self.file {
            return Some(file.clone());
        }
        if self.body.icon.is_empty() {
            return Some(None);
        }
        let search = self.search.get_or_insert_with(|| {
            let from = tree.resource::<Play>().map(|play| {
                let manager: ResourceManager = play.audio.manager.share_layers();
                (manager, play.cache_dir.clone())
            });
            let icon = self.body.icon.clone();
            let loader = Loader::with_threads(1);
            let job = loader.spawn(0, move |_| {
                let (manager, cache) = from?;
                convert_icon(&manager, &cache, &icon).ok().flatten()
            });
            (loader, job)
        });
        let file = search.1.poll()?.ok().flatten();
        self.search = None;
        self.file = Some(file.clone());
        Some(file)
    }
}

fn ball(tree: &mut Tree, material: StandardMaterial) -> Result<(MeshId, MaterialId), BoxError> {
    let shape = PackedMesh::new(&MeshData::sphere(0.5, 1.0, 48, 24))?;
    let renderer = tree.renderer()?;
    Ok((
        renderer.create_mesh(shape)?,
        renderer.create_material(material),
    ))
}

/// A colour of its own for a planet without a picture: soft, and as bright as the others.
fn tint(row: i32) -> Vec3 {
    const PALE: f32 = 0.45;
    const BRIGHT: f32 = 0.8;
    let hue = (row as f32 * 0.137).rem_euclid(1.0) * 6.0;
    let part = |shift: f32| {
        let away = ((hue + shift).rem_euclid(6.0) - 3.0).abs() - 1.0;
        BRIGHT * (1.0 - PALE + PALE * away.clamp(0.0, 1.0))
    };
    Vec3::new(part(0.0), part(4.0), part(2.0)).powf(2.2)
}

/// Put a model there as large as the ball would be. The planets of the game have more around them than the globe itself,
/// so only the mesh with the most corners is seen.
fn show(tree: &mut Tree, holder: NodeId, model: &AreaModel) {
    let own = &model.model.model;
    let parts = own.nodes.iter().filter_map(|node| node.mesh);
    let parts: Vec<_> = parts
        .flat_map(|mesh| &own.meshes[mesh].primitives)
        .collect();
    let count = |place: &usize| parts[*place].mesh.positions.len();
    let globe = (0..parts.len()).max_by_key(count);
    let node = tree.spawn_model(holder, &model.model, Transform::default());
    let children = tree.children(node).to_vec();
    for (place, child) in children.iter().enumerate() {
        tree.set_visible(*child, Some(place) == globe);
    }
    let found = globe.and_then(|globe| {
        let place = tree.global_transform(*children.get(globe)?);
        Some(parts[globe].mesh.bounds()?.transformed(&place))
    });
    if let Some(found) = found {
        let scale = 1.0 / found.extents().max_element().max(1e-3) / 2.0;
        tree.insert(
            node,
            Spatial::from(Transform {
                translation: -found.center() * scale,
                scale: Vec3::splat(scale),
                ..Transform::default()
            }),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::tint;

    #[test]
    fn planets_without_a_picture_look_different() {
        assert!(tint(0).x > tint(0).y && tint(0).x > tint(0).z);
        assert!(tint(1).distance(tint(3)) > 0.1);
        assert!(tint(7).max_element() <= 1.0 && tint(-2).min_element() > 0.0);
    }
}
