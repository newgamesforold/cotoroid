// SPDX-License-Identifier: GPL-3.0-or-later
//! Where models and textures are read: [`cotoroid_frontend::game_files`] makes them from the game's own files.

use std::path::Path;

pub use cotoroid_frontend::game_files::read;
use siloxide::asset::{GltfError, Model};

/// Read a model, but not its pictures.
pub fn model(path: &Path) -> Result<Model, GltfError> {
    let folder = path.parent().unwrap_or(Path::new(""));
    let bytes = read(path).map_err(|error| GltfError::Read {
        file: path.display().to_string(),
        error,
    })?;
    Model::from_gltf(&bytes, |file| read(&folder.join(file)))
}
