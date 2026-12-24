// SPDX-License-Identifier: GPL-3.0-or-later
//! The crate-level error for operations that combine several modules.

use thiserror::Error;

use crate::check::CheckError;
use crate::identify::ManifestError;
use crate::stored::StoredError;

/// Any failure of a setup operation.
#[derive(Debug, Error)]
pub enum SetupError {
    /// The mod manager refused or failed.
    #[error("mod manager: {0}")]
    Mods(#[from] cotoroid_mods::Error),
    /// The game folder is not a usable install.
    #[error("install check: {0}")]
    Check(#[from] CheckError),
    /// Reading or writing the stored install failed.
    #[error("stored install: {0}")]
    Stored(#[from] StoredError),
    /// The identity manifest could not be read.
    #[error("{0}")]
    Manifest(#[from] ManifestError),
    /// The patch memo could not be written.
    #[error("{0}")]
    Release(String),
    /// The files the player picked are not the patch.
    #[error("{0}")]
    NotThePatch(String),
    /// A file-system error.
    #[error("{0}")]
    Io(#[from] std::io::Error),
}
