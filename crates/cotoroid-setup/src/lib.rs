// SPDX-License-Identifier: GPL-3.0-or-later
//! First-run setup for a released Cotoroid (ADR-0061, `specs/installer.md`).
//!
//! Finds the player's KotOR I install, checks it, identifies its edition and
//! K1CP state, keeps the stored install and builds the `paths.toml` the runtime
//! reads. Not a simulation crate: it may read the Windows registry. It never
//! writes into the game folder, and every path root and the registry are
//! injectable so tests touch nothing real.

pub mod check;
pub mod discover;
pub mod error;
pub mod identify;
pub mod ids;
pub mod k1cp;
pub mod layout;
pub mod mods_folders;
pub mod original_saves;
pub mod override_scan;
pub mod registry;
pub mod releases;
pub mod saves_folders;
pub mod space;
pub mod stored;
pub mod update;
pub mod vdf;

#[cfg(windows)]
mod sys;
#[cfg(unix)]
mod sys_unix;

pub(crate) mod fsutil;

#[cfg(test)]
pub(crate) mod testutil;
