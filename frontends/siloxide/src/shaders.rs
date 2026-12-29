// SPDX-License-Identifier: GPL-3.0-or-later
//! Prepared shaders, which are kept between starts of the program.
//!
//! To prepare them takes the graphics driver many seconds the first time, and again after an update of the driver or of the
//! game. The engine writes them into a file when the program ends. Here that is done as soon as an area has made new ones, so
//! that a program that is ended from outside does not have to make them all again.

use std::path::PathBuf;
use std::time::Instant;

use siloxide::gpu::Gpu;
use siloxide::prelude::*;

/// Where the player's are, if there is a home folder. [`crate::windowed`] has the engine read them from there.
#[must_use]
pub fn file_of_user() -> Option<PathBuf> {
    let folders = siloxide::app::Folders::of_user(&crate::config().title)?;
    Some(folders.cache.join("shaders.bin"))
}

/// The file to write them into. Without this resource, nothing is written before the end.
#[derive(Debug, Clone)]
pub struct ShaderFile(pub PathBuf);

impl ShaderFile {
    #[must_use]
    pub fn of_user() -> Option<Self> {
        file_of_user().map(Self)
    }
}

/// How far the shaders of an area are.
#[derive(Debug, Default)]
pub(crate) struct Compiling {
    since: Option<Instant>,
    most: usize,
    pub left: usize,
}

impl Compiling {
    pub fn go_on(&mut self, left: usize) {
        self.since.get_or_insert_with(Instant::now);
        self.most = self.most.max(left);
        self.left = left;
    }

    /// All are there.
    pub fn finish(&mut self, tree: &Tree) {
        let done = std::mem::take(self);
        let Some(since) = done.since else { return };
        let seconds = since.elapsed().as_secs_f32();
        log::info!("shaders: {} prepared in {seconds:.1} s", done.most);
        keep(tree);
    }
}

fn keep(tree: &Tree) {
    let file = tree.resource::<ShaderFile>();
    let Some((ShaderFile(path), gpu)) = file.cloned().zip(tree.resource::<Gpu>()) else {
        return;
    };
    match gpu.pipeline_cache() {
        // The disk may be slow, and nothing waits for it.
        Ok(bytes) => {
            _ = std::thread::spawn(move || {
                if let Err(error) = siloxide::app::write_file(&path, &bytes) {
                    log::warn!("prepared shaders cannot be kept: {error}");
                }
            })
        }
        Err(error) => log::warn!("prepared shaders cannot be kept: {error}"),
    }
}
