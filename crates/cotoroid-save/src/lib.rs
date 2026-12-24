// SPDX-License-Identifier: GPL-3.0-or-later

//! Reader for original KotOR I and KotOR II save folders (KotOR II's additions are optional fields, `specs/saves.md` section 12.4).
//!
//! Part of the deterministic simulation layer: no global state, no clocks, no
//! unseeded randomness, no hash-ordered iteration. Saves downloaded from the
//! internet are **untrusted input**: nothing here panics on malformed input,
//! every size is checked against a named limit ([`limits`]) before anything is
//! allocated or read, and the folder is never written to.
//!
//! * [`OriginalSave::open`] reads a folder and returns what it found:
//!   `savenfo.res` as [`SaveInfo`], `GLOBALVARS.res` as [`GlobalVars`],
//!   `PARTYTABLE.res` as [`PartyTable`], `SAVEGAME.sav` as [`SaveGame`] (the
//!   outer ERF, nested module archives opened lazily), plus the presence of
//!   `Screen.tga` and the optional `pifo.ifo`.
//! * [`container`] holds the strict ERF reader and the canonical writer; a
//!   read followed by a write reproduces `SAVEGAME.sav` byte for byte when
//!   the file was laid out canonically (all 224 surveyed files were).
//! * [`discover`] finds save folders below a root; [`digest`] hashes a folder
//!   for the index id.
//! * [`classify`] compares a save with a content profile through the
//!   [`ContentCatalogue`] trait.
//! * [`state`] reads the in-memory [`SaveImage`] a world start needs
//!   (ADR-0021); [`synthetic_state`] builds saved module state for tests.
//! * [`synthetic`] builds hand-made save folders for tests.
//!
//! The layout, the packing of the global variables and the limits are
//! specified in `specs/saves.md`; the contract is ADR-0008.

pub mod classify;
pub mod container;
pub mod digest;
pub mod discover;
pub mod error;
pub mod folder;
mod gffutil;
pub mod globals;
pub mod info;
pub mod items;
pub mod labels;
pub mod limits;
pub mod module;
// Cotoroid's own save files (ADR-0031).
pub mod native;
pub mod party;
pub mod pifo;
pub mod savegame;
// The in-memory image a world start reads (ADR-0021).
pub mod state;
pub mod synthetic;
pub mod synthetic_state;

pub use classify::{Classification, ContentCatalogue, Presence, SaveClass, SaveEvidence, classify};
pub use container::{ErfArchive, ErfEntry, ErfLimits, ErfTables};
pub use error::{ContainerError, FileKind, SaveError, Warning};
pub use folder::{Completeness, OriginalSave, Part, SlotKind, SlotName};
pub use globals::{GlobalCounts, GlobalVars, Location};
pub use info::SaveInfo;
pub use items::{MAX_SAVED_ITEMS, SavedItem, SavedItemList};
pub use module::{ClassLevel, ModuleSummary, PlayerSummary};
pub use party::PartyTable;
pub use pifo::PlayerTemplate;
pub use savegame::{ContainerSummary, SaveGame};
pub use state::{
    MAX_COMPANION_ENTRIES, SaveImage, SaveImageError, SavedCompanion, SavedModuleState,
    read_module_state,
};
