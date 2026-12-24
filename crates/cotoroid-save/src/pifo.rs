// SPDX-License-Identifier: GPL-3.0-or-later

//! `pifo.ifo` (GFF `IFO `): the player template that autosaves carry instead
//! of `Screen.tga`. It has a single root field, `Mod_PlayerList`, holding the
//! player creature. Only the length of that list and the class list of its
//! first member are read.

use cotoroid_formats::gff::Gff;

use crate::error::{FileKind, SaveError};
use crate::gffutil::parse_gff;
use crate::module::{PlayerSummary, player_from_ifo};

const FILE: FileKind = FileKind::Pifo;

/// The typed view of `pifo.ifo`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerTemplate {
    /// Length of `Mod_PlayerList`.
    pub player_count: usize,
    /// Class list of the first member.
    pub player: Option<PlayerSummary>,
}

impl PlayerTemplate {
    /// Read `pifo.ifo` bytes.
    ///
    /// # Errors
    ///
    /// [`SaveError`] if the GFF is malformed or is not an `IFO `.
    pub fn parse(bytes: &[u8]) -> Result<Self, SaveError> {
        Ok(Self::from_gff(&parse_gff(bytes, FILE, b"IFO ")?))
    }

    /// Read a parsed GFF.
    #[must_use]
    pub fn from_gff(gff: &Gff) -> Self {
        let (player_count, player) = player_from_ifo(gff);
        Self {
            player_count,
            player,
        }
    }
}
