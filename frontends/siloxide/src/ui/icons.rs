// SPDX-License-Identifier: GPL-3.0-or-later
//! The pictures of the game's own interface: items, powers, portraits and maps. Each is converted when it is first
//! wanted (`AudioResources::icon_file`), and kept for as long as the game runs.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::Path;

use siloxide::asset::ImageData;
use siloxide::canvas::TextureId;
use siloxide::gpu::Gpu;
use siloxide::prelude::*;
use siloxide::world::upload_image;

use crate::play::Play;

/// The pictures that have been looked for, by name. A resource of the tree.
#[derive(Debug, Default)]
pub struct Icons(RefCell<BTreeMap<String, Option<(TextureId, Vec2)>>>);

/// The picture of that name and its size in pixels, if the content has one.
#[must_use]
pub fn find(tree: &Tree, name: Option<&str>) -> Option<(TextureId, Vec2)> {
    let name = name.filter(|name| !name.is_empty())?.to_ascii_lowercase();
    let icons = tree.resource::<Icons>()?;
    if let Some(known) = icons.0.borrow().get(&name) {
        return *known;
    }
    let play = tree.resource::<Play>()?;
    let file = play.audio.icon_file(&play.cache_dir, &name);
    let picture = file.and_then(|file| match read(tree, &file) {
        Ok(picture) => Some(picture),
        Err(error) => {
            log::warn!("could not show the picture {name}: {error}");
            None
        }
    });
    icons.0.borrow_mut().insert(name, picture);
    picture
}

/// Show a picture file.
pub fn read(tree: &Tree, file: &Path) -> Result<(TextureId, Vec2), BoxError> {
    show(tree, &std::fs::read(file)?)
}

/// Show the bytes of a picture file.
pub fn show(tree: &Tree, bytes: &[u8]) -> Result<(TextureId, Vec2), BoxError> {
    let gpu = tree.resource::<Gpu>().ok_or("there is no graphics card")?;
    let image = ImageData::decode(bytes)?;
    let texture = upload_image(gpu, &image)?;
    Ok((
        texture,
        Vec2::new(image.width() as f32, image.height() as f32),
    ))
}
