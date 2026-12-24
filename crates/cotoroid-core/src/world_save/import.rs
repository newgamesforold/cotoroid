// SPDX-License-Identifier: GPL-3.0-or-later

//! Converting an original KotOR save into a Cotoroid save (ADR-0061
//! decision 12: the first-run import of the player's own saves).
//!
//! This is the path `load_original_save` takes in the frontend, stopped
//! before the world is played: open the folder, read its image, set the
//! manager to the saved module, start a world from the save
//! ([`load_from_save`]) and write that world as a native save
//! ([`save_world`]). Nothing here touches the original folder.

use cotoroid_resources::{ResRef, ResourceManager};
use cotoroid_save::native::NativeSave;
use cotoroid_save::{OriginalSave, SaveImage};

use super::{SaveInfo, save_world};
use crate::module::LoadOptions;
use crate::saveload::load_from_save;

/// What converting one original save produced.
#[derive(Debug, Clone)]
pub struct Converted {
    /// The Cotoroid save, not yet written.
    pub native: NativeSave,
    /// The module the save was in (`LASTMODULE`).
    pub module: String,
    /// Saved facts the start could not apply (the load report's total).
    pub not_applied: u64,
    /// The run-header start line.
    pub start: String,
}

/// Why an original save could not be converted. Messages name the stage,
/// never the save's content.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ConvertError {
    /// The folder could not be opened or read as a save.
    #[error("the save folder cannot be read: {0}")]
    Read(String),
    /// `LASTMODULE` is not a module name.
    #[error("the save names an invalid module: {0}")]
    Module(String),
    /// The content has no such module, or it did not load.
    #[error("the save's module cannot be loaded: {0}")]
    Content(String),
    /// The world started from the save could not be written as a save.
    #[error("the converted world cannot be saved: {0}")]
    Write(String),
}

/// Converts the original save in `folder` to a Cotoroid save.
///
/// `manager` is the resource stack of `profile` (opened once by the caller and
/// reused for every save); `mod_set` is that profile's mod-set fingerprint
/// (`ContentProfile::mod_set_fingerprint`), `None` outside the `k1-modded`
/// profile.
///
/// # Errors
///
/// [`ConvertError`]: the folder is not a readable save, or its module is not
/// in the content, or the world cannot be saved. Never panics on a malformed
/// save.
pub fn convert_original(
    manager: &mut ResourceManager,
    folder: &std::path::Path,
    seed: u64,
    profile: &str,
    mod_set: Option<String>,
) -> Result<Converted, ConvertError> {
    let save = OriginalSave::open(folder).map_err(|e| ConvertError::Read(e.to_string()))?;
    convert_opened(manager, &save, seed, profile, mod_set)
}

/// [`convert_original`] for a save already opened.
///
/// # Errors
///
/// As [`convert_original`].
pub fn convert_opened(
    manager: &mut ResourceManager,
    save: &OriginalSave,
    seed: u64,
    profile: &str,
    mod_set: Option<String>,
) -> Result<Converted, ConvertError> {
    let image = SaveImage::read(save).map_err(|e| ConvertError::Read(e.to_string()))?;
    // A save of the other game is refused for that reason, not for its module
    // being absent from the profile.
    crate::saveload::check_save_game(&image, manager.game())
        .map_err(|e| ConvertError::Content(e.to_string()))?;
    let module =
        ResRef::new(&image.info.last_module).map_err(|e| ConvertError::Module(e.to_string()))?;
    // A manager built from layers (synthetic content) has no profile source and
    // already carries its module files: that is not an error.
    match manager.set_module_by_name(Some(&module)) {
        Ok(_) | Err(cotoroid_resources::ResourceError::Unavailable(_)) => {}
        Err(e) => return Err(ConvertError::Content(e.to_string())),
    }
    let mut loaded = load_from_save(manager, &image, seed, &LoadOptions::default())
        .map_err(|e| ConvertError::Content(e.to_string()))?;
    let start = loaded.start.header_line();
    let info = SaveInfo {
        profile: profile.to_owned(),
        origin: loaded.start.origin(),
        driver: None,
        mod_set,
    };
    // A fresh world holds the events of its load; a save is made between ticks.
    // `apply` with no commands clears them without advancing the tick.
    let _ = loaded.loaded.world.apply(&[]);
    let native =
        save_world(&loaded.loaded.world, &info).map_err(|e| ConvertError::Write(e.to_string()))?;
    Ok(Converted {
        native,
        module: image.info.last_module.clone(),
        not_applied: loaded.report.not_applied_total(),
        start,
    })
}
