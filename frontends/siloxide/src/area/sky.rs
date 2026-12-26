// SPDX-License-Identifier: GPL-3.0-or-later
//! What polished surfaces and water reflect where they have no picture of their own for it: the area's picture of its
//! surroundings. It is not drawn itself; the skies that are seen are parts of the rooms.

use std::path::Path;

use cotoroid_frontend::session::texture_file;
use siloxide::asset::{ImageData, ImageShape, Job};
use siloxide::prelude::*;
use siloxide::render::{Sky, SkyMaterial, SkyShader};
use siloxide::world::SharedPicture;

use super::models::Models;

// In the files, up is z.
const SKY: &str = "
param picture: texture(linear, repeat) = black;
param is_cube: f32 = 0.0;

fn sky(in: SkyIn) -> vec3f {
    let d = in.direction;
    if params.is_cube > 0.5 {
        return sample_cube(params.picture, vec3f(d.x, -d.z, d.y), 0.0).rgb;
    }
    let across = 0.5 + atan2(d.x, -d.z) / 6.28318530718;
    let down = 0.5 - asin(clamp(d.y, -1.0, 1.0)) / 3.14159265359;
    return sample_level(params.picture, vec2f(across, down), 0.0).rgb;
}
";

#[derive(Default)]
enum State {
    #[default]
    None,
    Reading(Job<Option<ImageData>>),
    Ready {
        sky: Sky,
        /// It has to be there as long as the sky.
        _picture: SharedPicture,
    },
}

/// The surroundings of the present area.
#[derive(Default)]
pub struct Surroundings {
    state: State,
}

impl std::fmt::Debug for Surroundings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Surroundings").finish_non_exhaustive()
    }
}

impl Surroundings {
    /// Begin to read the picture that an area names, from the asset cache.
    pub fn read(models: &Models, cache: &Path, name: Option<&str>) -> Self {
        // Many areas name one that the game does not have.
        let path = name.and_then(|name| texture_file(cache, name));
        Self {
            state: path.map_or(State::None, |path| State::Reading(models.read(&path))),
        }
    }

    /// Whether the picture has come since the last call.
    pub fn poll(&mut self, tree: &mut Tree) -> bool {
        let State::Reading(job) = &mut self.state else {
            return false;
        };
        let Some(result) = job.poll() else {
            return false;
        };
        let image = result.ok().flatten();
        let sky = image.map(|image| make(tree, &image)).transpose();
        self.state = match sky {
            Ok(Some((sky, picture))) => State::Ready {
                sky,
                _picture: picture,
            },
            Ok(None) => State::None,
            Err(error) => {
                log::warn!("could not show the surroundings of the area: {error}");
                State::None
            }
        };
        self.sky().is_some()
    }

    #[must_use]
    pub fn sky(&self) -> Option<&Sky> {
        match &self.state {
            State::Ready { sky, .. } => Some(sky),
            State::None | State::Reading(_) => None,
        }
    }
}

fn make(tree: &mut Tree, image: &ImageData) -> Result<(Sky, SharedPicture), BoxError> {
    let picture = tree.share_picture(image)?;
    let is_cube = image.shape() == ImageShape::Cube;
    let mut material = SkyMaterial::new(&SkyShader::new("area sky", SKY)?);
    material.set("picture", picture.id())?;
    material.set("is_cube", f32::from(u8::from(is_cube)))?;
    let sky = Sky {
        visible: false,
        ambient: 0.0,
        ..Sky::new(material)
    };
    Ok((sky, picture))
}
