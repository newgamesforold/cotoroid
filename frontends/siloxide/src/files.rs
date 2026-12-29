// SPDX-License-Identifier: GPL-3.0-or-later
//! Where models and textures of the asset cache are read.
//!
//! Usually these are files. A tool that measures loading can have their bytes made in another way: see [`replace`].

use std::fmt::Debug;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use siloxide::asset::{GltfError, Model};

/// Something that has the bytes of the files of the asset cache.
pub trait Files: Debug + Send + Sync {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>>;
}

static OTHER: OnceLock<Box<dyn Files>> = OnceLock::new();

/// Ask `files` from here on, in place of the disk. That can be done once in a program: `false` if it has been done.
pub fn replace(files: Box<dyn Files>) -> bool {
    OTHER.set(files).is_ok()
}

/// The bytes of a model or a texture of the asset cache.
pub fn read(path: &Path) -> io::Result<Vec<u8>> {
    match OTHER.get() {
        Some(files) => files.read(&plain(path)),
        None => std::fs::read(path),
    }
}

/// Read a model of the asset cache, but not its pictures.
pub fn model(path: &Path) -> Result<Model, GltfError> {
    let folder = path.parent().unwrap_or(Path::new(""));
    let bytes = read(path).map_err(|error| GltfError::Read {
        file: path.display().to_string(),
        error,
    })?;
    Model::from_gltf(&bytes, |file| read(&folder.join(file)))
}

/// A model names its textures as `../textures/<name>`. This is the path without the way back.
fn plain(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut plain = PathBuf::new();
    for part in path.components() {
        if part == Component::ParentDir {
            plain.pop();
        } else {
            plain.push(part);
        }
    }
    plain
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_texture_has_one_path_whoever_names_it() {
        let by_model = Path::new("cache/models").join("../textures/wall.dds");
        assert_eq!(plain(&by_model), Path::new("cache/textures/wall.dds"));
        let by_scene = Path::new("cache/stunts/v1").join("../../textures/wall.dds");
        assert_eq!(plain(&by_scene), Path::new("cache/textures/wall.dds"));
    }
}
