// SPDX-License-Identifier: GPL-3.0-or-later

//! Content profiles (PLAN §4, layer A).
//!
//! A *content profile* says which game content is loaded (vanilla, vanilla
//! patched with a community patch, or vanilla with the applied mod set:
//! `k1-modded`, ADR-0054). Every profile belongs to one game (ADR-0064) and
//! is named `<game>-<kind>`: `k1-vanilla`, `k1-patched`, `k1-modded` for
//! KotOR I and `k2-vanilla`, `k2-patched`, `k2-modded` for KotOR II.

use std::fmt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::ResourceError;
use crate::game::GameId;
use crate::layout::{ListedEntry, find_entry_ci};
use crate::opener::find_path_ci;
use crate::overlay::{ModSet, normalize_game_path};

/// Which content set is active.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ProfileId {
    /// The unpatched game.
    #[serde(rename = "k1-vanilla")]
    K1Vanilla,
    /// The game patched with a released K1CP. The default profile.
    #[serde(rename = "k1-patched")]
    K1Patched,
    /// Vanilla plus the mod set last applied by `cotoroid mods apply`
    /// (ADR-0054).
    #[serde(rename = "k1-modded")]
    K1Modded,
    /// The unpatched KotOR II (ADR-0064).
    #[serde(rename = "k2-vanilla")]
    K2Vanilla,
    /// KotOR II patched with TSLRCM, usually with K2CP (ADR-0064): the baseline, the
    /// default KotOR II profile.
    #[serde(rename = "k2-patched")]
    K2Patched,
    /// KotOR II vanilla plus its own applied mod set (ADR-0064, ADR-0054).
    #[serde(rename = "k2-modded")]
    K2Modded,
}

impl ProfileId {
    /// Every profile, KotOR I's first.
    pub const ALL: [Self; 6] = [
        Self::K1Vanilla,
        Self::K1Patched,
        Self::K1Modded,
        Self::K2Vanilla,
        Self::K2Patched,
        Self::K2Modded,
    ];

    /// Stable lowercase name, as used in the config file, saves and cache
    /// folder names.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::K1Vanilla => "k1-vanilla",
            Self::K1Patched => "k1-patched",
            Self::K1Modded => "k1-modded",
            Self::K2Vanilla => "k2-vanilla",
            Self::K2Patched => "k2-patched",
            Self::K2Modded => "k2-modded",
        }
    }

    /// Parses a (case-insensitive) profile name.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        let lower = name.trim().to_ascii_lowercase();
        Self::ALL.into_iter().find(|id| id.as_str() == lower)
    }

    /// The game the profile belongs to.
    #[must_use]
    pub const fn game(self) -> GameId {
        match self {
            Self::K1Vanilla | Self::K1Patched | Self::K1Modded => GameId::K1,
            Self::K2Vanilla | Self::K2Patched | Self::K2Modded => GameId::K2,
        }
    }

    /// Whether the profile reads the game through an applied mod set
    /// (ADR-0054): `k1-modded` and `k2-modded`.
    #[must_use]
    pub const fn is_modded(self) -> bool {
        matches!(self, Self::K1Modded | Self::K2Modded)
    }

    /// The game's modded profile.
    #[must_use]
    pub const fn modded_of(game: GameId) -> Self {
        match game {
            GameId::K1 => Self::K1Modded,
            GameId::K2 => Self::K2Modded,
        }
    }

    /// The game's default profile: `k1-patched` for KotOR I, `k2-patched` for
    /// KotOR II.
    #[must_use]
    pub const fn default_of(game: GameId) -> Self {
        match game {
            GameId::K1 => Self::K1Patched,
            GameId::K2 => Self::K2Patched,
        }
    }

    /// The game's profiles.
    pub fn of_game(game: GameId) -> impl Iterator<Item = Self> {
        Self::ALL.into_iter().filter(move |id| id.game() == game)
    }
}

impl fmt::Display for ProfileId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A resolved content profile: where the content is and what it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ContentProfile {
    /// Which profile this is.
    pub id: ProfileId,
    /// The game root (the directory holding `chitin.key`).
    pub install_root: PathBuf,
    /// Language code, e.g. `en`.
    pub language: String,
    /// K1CP release version; `None` for vanilla.
    pub k1cp_version: Option<String>,
    /// Hotfix applied on top of the release; `None` for vanilla or when none.
    pub k1cp_hotfix: Option<String>,
    /// The applied mod set, read over `install_root` (`k1-modded` and `k2-modded` only;
    /// ADR-0054). Left out of serialised output when absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mod_set: Option<ModSet>,
}

impl ContentProfile {
    /// The game the profile belongs to.
    #[must_use]
    pub const fn game(&self) -> GameId {
        self.id.game()
    }

    /// The fingerprint of the applied mod set (full SHA-256) for a modded profile;
    /// `None` for the other profiles, or when no set can be read.
    #[must_use]
    pub fn mod_set_fingerprint(&self) -> Option<String> {
        self.mod_set.as_ref().and_then(|m| m.fingerprint().ok())
    }

    /// Reads a file of the game root (such as `dialog.tlk`), the overlay
    /// first (ADR-0054 decision 8). The name is matched case-insensitively.
    /// `Ok(None)` when the profile has no such file.
    ///
    /// # Errors
    ///
    /// A modded profile without an applied set, or I/O.
    pub fn read_root_file(&self, name: &str) -> Result<Option<Vec<u8>>, ResourceError> {
        if self.id.is_modded() && self.mod_set.is_none() {
            return Err(ResourceError::ModSet(format!(
                "the {} profile has no mod set: run `cotoroid mods apply`",
                self.id
            )));
        }
        if let Some(set) = &self.mod_set {
            let overlay = set.overlay()?;
            if let Some(key) = normalize_game_path(name)
                && let Some(found) = overlay.read_file(&key)?
            {
                return Ok(found);
            }
        }
        read_disk_file(&self.install_root, name)
    }

    /// The profile's `dialog.tlk`, overlay-aware. ADR-0007 decision 4 keeps
    /// the talk table outside the stack; this is the one accessor every
    /// reader uses. `Ok(None)` when the profile has none.
    ///
    /// # Errors
    ///
    /// As [`ContentProfile::read_root_file`].
    pub fn talk_table_bytes(&self) -> Result<Option<Vec<u8>>, ResourceError> {
        self.read_root_file("dialog.tlk")
    }
}

fn read_disk_file(root: &Path, name: &str) -> Result<Option<Vec<u8>>, ResourceError> {
    let Some(path) = find_path_ci(root, name) else {
        return Ok(None);
    };
    if !path.is_file() {
        return Ok(None);
    }
    std::fs::read(&path)
        .map(Some)
        .map_err(|e| ResourceError::io(path.display().to_string(), e))
}

/// An edition guessed from a marker file in an install directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InferredEdition {
    /// Edition name, e.g. `steam`.
    pub edition: &'static str,
    /// The marker file that implies it (as found on disk).
    pub marker: String,
}

/// Infers the edition from a directory listing of a game root. Only a weak
/// hint: a configured edition always wins over this.
#[must_use]
pub fn infer_edition(entries: &[ListedEntry]) -> Option<InferredEdition> {
    // Steam leaves `<appid>_install.vdf` in the install: 32370 for KotOR I,
    // 208580 for KotOR II (provisional).
    ["32370_install.vdf", "208580_install.vdf"]
        .iter()
        .find_map(|name| find_entry_ci(entries, name, false))
        .map(|e| InferredEdition {
            edition: "steam",
            marker: e.name.clone(),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_names_round_trip() {
        for id in ProfileId::ALL {
            assert_eq!(ProfileId::parse(id.as_str()), Some(id));
            let json = serde_json::to_string(&id).unwrap();
            assert_eq!(json, format!("\"{}\"", id.as_str()));
        }
        assert_eq!(ProfileId::parse("K1-Patched"), Some(ProfileId::K1Patched));
        assert_eq!(ProfileId::parse("K1-Modded"), Some(ProfileId::K1Modded));
        assert_eq!(ProfileId::parse("K2-Vanilla"), Some(ProfileId::K2Vanilla));
        assert_eq!(ProfileId::parse("K2-Patched"), Some(ProfileId::K2Patched));
        assert_eq!(ProfileId::parse("k2"), None);
        // The names before the rename are refused, not aliased.
        for old in ["vanilla", "k1cp", "modded"] {
            assert_eq!(ProfileId::parse(old), None);
        }
    }

    #[test]
    fn every_profile_belongs_to_one_game() {
        let k1: Vec<_> = ProfileId::of_game(GameId::K1)
            .map(ProfileId::as_str)
            .collect();
        assert_eq!(k1, ["k1-vanilla", "k1-patched", "k1-modded"]);
        let k2: Vec<_> = ProfileId::of_game(GameId::K2)
            .map(ProfileId::as_str)
            .collect();
        assert_eq!(k2, ["k2-vanilla", "k2-patched", "k2-modded"]);
        assert_eq!(ProfileId::K2Patched.game(), GameId::K2);
        assert!(!ProfileId::K2Patched.is_modded());
        assert_eq!(ProfileId::default_of(GameId::K1), ProfileId::K1Patched);
        assert_eq!(ProfileId::default_of(GameId::K2), ProfileId::K2Patched);
        for g in GameId::ALL {
            let m = ProfileId::modded_of(g);
            assert!(m.is_modded());
            assert_eq!(m.game(), g);
        }
        assert!(!ProfileId::K1Patched.is_modded());
    }

    #[test]
    fn edition_is_inferred_from_marker_case_insensitively() {
        let entries = vec![
            ListedEntry::file("32370_INSTALL.vdf"),
            ListedEntry::dir("data"),
        ];
        let inferred = infer_edition(&entries).expect("steam marker");
        assert_eq!(inferred.edition, "steam");
        assert_eq!(inferred.marker, "32370_INSTALL.vdf");
        assert_eq!(infer_edition(&[ListedEntry::dir("data")]), None);
        let k2 = infer_edition(&[ListedEntry::file("208580_install.vdf")]).expect("k2 marker");
        assert_eq!(k2.edition, "steam");
    }
}
