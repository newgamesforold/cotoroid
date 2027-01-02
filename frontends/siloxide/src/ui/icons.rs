// SPDX-License-Identifier: GPL-3.0-or-later
//! The pictures of the game's own interface: items, powers, portraits and maps.
//!
//! The engine asks for each by its name on a thread of its own, converts it when it is first wanted and lets go of it when
//! nothing shows it any more ([`Pictures`]). Names with a slash are files instead.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use cotoroid_assets::convert::convert_icon;
use cotoroid_resources::{ResRef, ResourceManager};
use siloxide::asset::{ImageData, ImageError};
use siloxide::canvas::TextureId;
use siloxide::gpu::Gpu;
use siloxide::pictures::{AskedPicture, NamedPicture, PictureFile, Pictures, upload_picture};
use siloxide::prelude::*;

use crate::play::Play;

/// Where the pictures of the present module come from.
type Source = Arc<Mutex<Option<(Arc<ResourceManager>, PathBuf)>>>;

/// Which pictures there are. A resource of the tree.
#[derive(Debug, Default)]
pub struct Icons {
    source: Source,
    /// The game and the module that the source is for.
    serial: Option<(u64, u64)>,
    known: RefCell<BTreeMap<String, bool>>,
}

/// Have the engine take the names of pictures as those of the game.
pub fn install(tree: &mut Tree) {
    let icons = Icons::default();
    let source = Arc::clone(&icons.source);
    tree.insert_resource(Pictures::new(move |name| read_named(&source, name)));
    tree.insert_resource(icons);
}

fn read_named(source: &Source, name: &str) -> Result<PictureFile, ImageError> {
    if name.contains(['/', '\\']) {
        return PictureFile::open(name);
    }
    // Only the manager is taken out under the lock, so that several pictures can be read at once.
    let from = source
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    let (manager, cache) = from.ok_or_else(|| ImageError::Invalid("no game is played".into()))?;
    let file = convert_icon(&manager, &cache, name)
        .map_err(|error| ImageError::Invalid(error.to_string()))?
        .ok_or_else(|| ImageError::Invalid(format!("there is no flat picture {name}")))?;
    PictureFile::open(file)
}

/// Take the pictures from the module that the party is in now.
pub fn update(tree: &mut Tree) {
    let Some(play) = tree.resource::<Play>() else {
        return;
    };
    let serial = Some((play.game, play.stepper.module_serial()));
    let Some(icons) = tree.resource::<Icons>().filter(|one| one.serial != serial) else {
        return;
    };
    let from = (
        Arc::new(play.audio.manager.share_layers()),
        play.cache_dir.clone(),
    );
    *icons.source.lock().unwrap_or_else(PoisonError::into_inner) = Some(from);
    let gone: Vec<String> = icons
        .known
        .borrow()
        .iter()
        .filter(|(_, is_there)| !**is_there)
        .map(|(name, _)| name.clone())
        .collect();
    // What was missing may be there now.
    if let Some(pictures) = tree.resource_mut::<Pictures>() {
        for name in &gone {
            pictures.forget(name);
        }
    }
    if let Some(icons) = tree.resource_mut::<Icons>() {
        icons.serial = serial;
        icons.known.borrow_mut().clear();
    }
}

/// The name as the engine is asked for it, if the content has such a picture. This only looks into the lists of files, and
/// does not need [`Play`]: whoever asks may have taken it out of the tree for the moment.
#[must_use]
pub fn known(tree: &Tree, name: Option<&str>) -> Option<String> {
    let name = name.filter(|name| !name.trim().is_empty())?;
    if name.contains(['/', '\\']) {
        return Some(name.to_owned());
    }
    let name = name.to_ascii_lowercase();
    let icons = tree.resource::<Icons>()?;
    if let Some(is_there) = icons.known.borrow().get(&name) {
        return is_there.then_some(name);
    }
    let from = icons
        .source
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    let (manager, _) = from?;
    let found = ResRef::new(&name).ok().and_then(|name| {
        let candidates = manager.trace_texture(&name).ok()?;
        (!candidates.is_empty()).then_some(())
    });
    icons
        .known
        .borrow_mut()
        .insert(name.clone(), found.is_some());
    found.map(|()| name)
}

/// The picture of that name in this much room, if the content has it. It appears as soon as it has been read.
#[must_use]
pub fn icon(tree: &Tree, name: Option<&str>, side: f32) -> Option<Element<Picture>> {
    let name = known(tree, name)?;
    Some(
        named_picture(&name, side, side)
            .min_size(side, side)
            .untouchable(),
    )
}

/// The picture itself, for what draws with textures. `None` until it has been read.
pub fn texture(tree: &mut Tree, name: &str) -> Option<NamedPicture> {
    let name = known(tree, Some(name))?;
    match tree
        .resource_mut::<Pictures>()?
        .ask(&name, glam::UVec2::ONE)
    {
        AskedPicture::Here(picture) => Some(picture),
        AskedPicture::Wait | AskedPicture::Never(_) => None,
    }
}

/// Show a picture file.
pub fn read(tree: &Tree, file: &Path) -> Result<(TextureId, Vec2), BoxError> {
    show(tree, &std::fs::read(file)?)
}

/// Show the bytes of a picture file.
pub fn show(tree: &Tree, bytes: &[u8]) -> Result<(TextureId, Vec2), BoxError> {
    let gpu = tree.resource::<Gpu>().ok_or("there is no graphics card")?;
    let image = ImageData::decode(bytes)?;
    let texture = upload_picture(gpu, &image)?;
    Ok((
        texture,
        Vec2::new(image.width() as f32, image.height() as f32),
    ))
}
