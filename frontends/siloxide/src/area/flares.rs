// SPDX-License-Identifier: GPL-3.0-or-later
//! The flares of bright lamps, on the lamp and along the line to the middle of the picture.

use std::path::Path;

use cotoroid_frontend::session::texture_file;
use siloxide::asset::Transform;
use siloxide::prelude::*;
use siloxide::render::FlarePiece;
use siloxide::world::{Flare3d, SharedPicture};

use super::light::THINGS;
use super::models::{AreaModel, AskedPicture, Lamp, Models};

/// Not more lamps than this have one at a time: the nearest.
const MOST: usize = 4;
/// The outer share of its radius in which a flare gets weaker.
const FADE: f32 = 0.25;
/// The size of a flare in metres: for each unit of its file, at most, and where the file says nothing.
const UNIT: f32 = 0.2;
const LARGEST: f32 = 10.0;
const USUAL: f32 = 0.9;
/// The most of the picture's height that one covers.
const HIGHEST: f32 = 0.8;
/// How large the lamp itself is, in metres, and how near to the edge of the picture its flare gets weaker, as a share of the
/// picture's height.
const LAMP: f32 = 0.15;
const EDGE: f32 = 0.06;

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

impl Element {
    fn piece(&self, picture: &SharedPicture, tint: Vec3) -> FlarePiece {
        // The engine counts from the lamp, and 1 is the middle of the picture.
        FlarePiece::new(picture.id(), 1.0 - self.along, HIGHEST)
            .with_metres(self.size)
            .with_color(tint)
    }
}

#[derive(Debug)]
struct Flare {
    lamp: NodeId,
    radius: f32,
    tint: Vec3,
    /// What is still to come, as soon as someone is near.
    waits: Vec<Element>,
    /// It has a node of its own, so that it does not go out with the lamp.
    node: NodeId,
    pictures: Vec<SharedPicture>,
}

/// All flares of the present area.
#[derive(Debug, Default)]
pub struct Flares {
    all: Vec<Flare>,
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
                let own = tree.spawn_3d(lamp_node, "flare", Transform::default());
                let flare = Flare3d {
                    radius: LAMP,
                    edge: EDGE,
                    layers: THINGS,
                    ..Flare3d::new(Vec::new())
                };
                tree.insert(own, flare);
                self.all.push(Flare {
                    lamp: lamp_node,
                    radius: lamp.flare_radius,
                    tint: super::light::linear(tint),
                    waits,
                    node: own,
                    pictures: Vec::new(),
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
            if let Some(own) = tree.get_mut::<Flare3d>(flare.node) {
                own.strength = distance.map_or(0.0, |far| strength(flare.radius, far));
            }
        }
    }

    /// Show what of a flare has been read by now.
    fn make(&mut self, tree: &mut Tree, models: &mut Models, cache: &Path, index: usize) {
        let flare = &mut self.all[index];
        let (node, tint, pictures) = (flare.node, flare.tint, &mut flare.pictures);
        flare.waits.retain(|element| {
            let file = texture_file(cache, &element.picture);
            match file.map(|file| models.ask_picture(tree, &file)) {
                Some(AskedPicture::Wait) => return true,
                Some(AskedPicture::Here(picture)) => {
                    if let Some(own) = tree.get_mut::<Flare3d>(node) {
                        own.pieces.push(element.piece(&picture, tint));
                    }
                    pictures.push(picture);
                }
                None | Some(AskedPicture::Never) => {
                    log::warn!("there is no picture {} for a flare", element.picture);
                }
            }
            false
        });
    }

    /// Let go of everything.
    pub fn clear(&mut self, tree: &mut Tree) {
        for flare in self.all.drain(..) {
            tree.free(flare.node);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
