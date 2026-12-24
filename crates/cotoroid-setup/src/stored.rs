// SPDX-License-Identifier: GPL-3.0-or-later
//! The stored install (`install.toml`) and the `paths.toml` the runtime reads.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use cotoroid_resources::config::{K2LocalPaths, LocalPaths};
use cotoroid_resources::{GameId, ProfileId};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::check::check_install_for;
use crate::discover::{Candidate, FoundBy, discover_game};
use crate::identify::{
    Identity, IdentityManifest, K1cpState, PatchStatus, TSLRCM, identify_game, language_id,
};
use crate::layout::ShippedLayout;
use crate::mods_folders::separate_mods;
use crate::registry::Registry;
use crate::saves_folders::separate_saves;

/// The content profile Cotoroid runs with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Profile {
    /// The game as installed (`k1-vanilla`, `k2-vanilla`).
    Vanilla,
    /// The community patch is in the game folder: K1CP for KotOR I
    /// (`k1-patched`); for KotOR II, TSLRCM with or without K2CP
    /// (`k2-patched`).
    Patched,
    /// The game with the mods the mod manager applies (`k1-modded`,
    /// `k2-modded`); for KotOR I, K1CP (if any) is applied through it.
    Modded,
}

impl Profile {
    /// The KotOR I `content_profile` text.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Vanilla => "k1-vanilla",
            Self::Patched => "k1-patched",
            Self::Modded => "k1-modded",
        }
    }

    /// The rule: K1CP found in the game folder is `k1-patched`; K1CP applied
    /// through the mod manager is `k1-modded`; otherwise `k1-vanilla`.
    #[must_use]
    pub fn choose(k1cp: &K1cpState, applied_through_mod_manager: bool) -> Self {
        if k1cp.is_present() {
            Self::Patched
        } else if applied_through_mod_manager {
            Self::Modded
        } else {
            Self::Vanilla
        }
    }

    /// [`Profile::choose`] for `game`. KotOR II has no community patch (yet),
    /// so it is `Vanilla` or `Modded` whatever the K1CP state says; written as
    /// `k2-vanilla` or `k2-modded` (see [`Profile::as_str_for`]).
    #[must_use]
    pub fn choose_for(game: GameId, k1cp: &K1cpState, applied_through_mod_manager: bool) -> Self {
        match game {
            GameId::K1 => Self::choose(k1cp, applied_through_mod_manager),
            GameId::K2 => {
                if applied_through_mod_manager {
                    Self::Modded
                } else {
                    Self::Vanilla
                }
            }
        }
    }

    /// [`Profile::choose_for`] from a whole identity: a KotOR II install with
    /// TSLRCM found is `Patched` (as a found K1CP outranks the mod
    /// manager for KotOR I); everything else is as [`Profile::choose_for`].
    #[must_use]
    pub fn choose_for_identity(
        game: GameId,
        id: &Identity,
        applied_through_mod_manager: bool,
    ) -> Self {
        if game == GameId::K2 && id.is_k2_patched() {
            Self::Patched
        } else {
            Self::choose_for(game, &id.k1cp, applied_through_mod_manager)
        }
    }

    /// The `content_profile` text for `game`: `k1-vanilla`, `k1-patched` or
    /// `k1-modded` ([`Profile::as_str`]) for KotOR I, `k2-vanilla`,
    /// `k2-patched` or `k2-modded` for KotOR II.
    #[must_use]
    pub fn as_str_for(self, game: GameId) -> &'static str {
        match game {
            GameId::K1 => self.as_str(),
            GameId::K2 if self == Self::Modded => "k2-modded",
            GameId::K2 if self == Self::Patched => "k2-patched",
            GameId::K2 => "k2-vanilla",
        }
    }
}

fn default_game() -> GameId {
    GameId::K1
}

fn is_k1(game: &GameId) -> bool {
    *game == GameId::K1
}

/// What `install.toml` records.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredInstall {
    /// The game; absent in the file means KotOR I.
    #[serde(default = "default_game", skip_serializing_if = "is_k1")]
    pub game: GameId,
    /// The game root.
    pub root: PathBuf,
    /// How it was found.
    pub found_by: FoundBy,
    /// Edition name, if identified.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edition: Option<String>,
    /// `dialog.tlk` language id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language_id: Option<u32>,
    /// K1CP state when stored.
    pub k1cp: K1cpState,
    /// The content profile.
    pub profile: Profile,
    /// KotOR II: the community patches found in the folder when stored.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub patches: Vec<PatchStatus>,
    /// The game folder's patches changed since the converted files were built,
    /// and the build has not been done since ([`StoredInstall::recheck`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub rebuild: bool,
}

/// Reading or writing the stored files failed.
#[derive(Debug, Error)]
pub enum StoredError {
    /// File-system error.
    #[error("{}: {source}", path.display())]
    Io {
        /// The file or folder.
        path: PathBuf,
        /// The cause.
        source: io::Error,
    },
    /// `install.toml` is malformed.
    #[error("install.toml: {0}")]
    Parse(#[from] toml::de::Error),
    /// A value could not be written as TOML.
    #[error("cannot write TOML: {0}")]
    Serialize(#[from] toml::ser::Error),
    /// The configuration file is laid out in a way the KotOR II switch cannot
    /// change; the file is left as it was.
    #[error("{}: set `enabled` under `[k2]` by hand, the file is written in a way Cotoroid cannot change", .0.display())]
    SwitchNotWritten(PathBuf),
}

impl StoredInstall {
    /// Parses `install.toml` text.
    ///
    /// # Errors
    ///
    /// [`StoredError::Parse`] for malformed text.
    pub fn parse(text: &str) -> Result<Self, StoredError> {
        Ok(toml::from_str(text)?)
    }

    /// The TOML text.
    ///
    /// # Errors
    ///
    /// [`StoredError::Serialize`] if a path is not valid Unicode.
    pub fn to_toml(&self) -> Result<String, StoredError> {
        Ok(toml::to_string(self)?)
    }

    /// Builds a KotOR I record from a discovered candidate by identifying it.
    #[must_use]
    pub fn from_candidate(
        candidate: &Candidate,
        manifest: &IdentityManifest,
        applied_through_mod_manager: bool,
    ) -> Self {
        Self::from_candidate_for(GameId::K1, candidate, manifest, applied_through_mod_manager)
    }

    /// [`StoredInstall::from_candidate`] for `game`.
    #[must_use]
    pub fn from_candidate_for(
        game: GameId,
        candidate: &Candidate,
        manifest: &IdentityManifest,
        applied_through_mod_manager: bool,
    ) -> Self {
        let id = identify_game(game, &candidate.path, manifest);
        let profile = Profile::choose_for_identity(game, &id, applied_through_mod_manager);
        Self {
            game,
            root: candidate.path.clone(),
            found_by: candidate.found_by.clone(),
            edition: id.edition,
            language_id: id.language_id,
            profile,
            k1cp: id.k1cp,
            patches: id.patches,
            rebuild: false,
        }
    }

    /// The record brought up to date with the identity of its folder now
    /// (ADR-0064 amendment 8), or `None` when nothing in it changed. A patch
    /// that came, went or changed version also sets `rebuild`. A K1CP that the
    /// mod manager applies (`k1-modded`) keeps its state and profile, and so does
    /// a K2CP (`k2-modded`) while the folder has the TSLRCM it needs. The caller
    /// has checked that the folder has no [`Identity::k2_patch_problem`].
    #[must_use]
    pub fn recheck(&self, id: &Identity) -> Option<Self> {
        let mut next = self.clone();
        next.edition.clone_from(&id.edition);
        next.language_id = id.language_id;
        next.patches.clone_from(&id.patches);
        if self.profile != Profile::Modded || (self.game == GameId::K2 && !id.is_k2_patched()) {
            next.k1cp = id.k1cp.clone();
            next.profile = Profile::choose_for_identity(self.game, id, false);
        }
        // A record from before `patches` was kept says nothing about them.
        let patches_changed = !self.patches.is_empty() && self.patches != next.patches;
        if patches_changed || self.k1cp != next.k1cp || self.profile != next.profile {
            next.rebuild = true;
        }
        (next != *self).then_some(next)
    }
}

/// Reads `install.toml`; `Ok(None)` when it does not exist.
///
/// # Errors
///
/// [`StoredError`] if it exists but cannot be read or parsed.
pub fn read_install(layout: &ShippedLayout) -> Result<Option<StoredInstall>, StoredError> {
    read_install_for(layout, GameId::K1)
}

/// [`read_install`] for `game` (KotOR II's is `install.k2.toml`).
///
/// # Errors
///
/// [`StoredError`] if it exists but cannot be read or parsed.
pub fn read_install_for(
    layout: &ShippedLayout,
    game: GameId,
) -> Result<Option<StoredInstall>, StoredError> {
    let path = layout.install_file_for(game);
    match fs::read_to_string(&path) {
        Ok(text) => StoredInstall::parse(&text).map(Some),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(StoredError::Io { path, source }),
    }
}

fn s(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// The `LocalPaths` the runtime reads for this install.
///
/// `lab_root` and `private_root` are the data root, `vanilla_reference` and
/// `k1cp_reference` the game folder, and `saves_root` is the saves index, never
/// the game folder.
#[must_use]
pub fn write_paths(layout: &ShippedLayout, stored: &StoredInstall) -> LocalPaths {
    if stored.game == GameId::K2 {
        return write_paths_k2(layout, stored);
    }
    let (version, hotfix) = match &stored.k1cp {
        K1cpState::Found { version, hotfix } => (Some(version.clone()), hotfix.clone()),
        _ => (None, None),
    };
    LocalPaths {
        lab_root: Some(s(&layout.data_root)),
        private_root: Some(s(&layout.data_root)),
        vanilla_reference: Some(s(&stored.root)),
        k1cp_reference: Some(s(&stored.root)),
        saves_root: Some(s(&layout.saves_index())),
        cotoroid_saves: Some(s(&layout.saves_dir)),
        playtest_logs: Some(s(&layout.playtest_logs())),
        mods_root: Some(s(&layout.mods_root)),
        mod_list: Some(s(&layout.mod_list_file())),
        cache_root: Some(s(&layout.cache_root)),
        manifest_root: Some(s(&layout.manifest_root())),
        content_profile: Some(stored.profile.as_str().to_string()),
        k1cp_version: version,
        k1cp_hotfix: hotfix,
        edition: stored.edition.clone(),
        ..LocalPaths::default()
    }
}

/// A KotOR II install's `paths.toml`: the shared keys (data, caches, saves
/// index), the active `content_profile`, and the `[k2]` table with the
/// install as `vanilla_reference` (`patched_reference` for the `k2-patched`
/// profile) and KotOR II's own saves, logs, mods and mod list
/// (`layout.for_game`).
fn write_paths_k2(layout: &ShippedLayout, stored: &StoredInstall) -> LocalPaths {
    let g = layout.for_game(GameId::K2);
    // K2CP applied by Cotoroid (`k2-modded`) goes over a folder that has TSLRCM.
    let over_tslrcm = stored
        .patches
        .iter()
        .any(|p| p.name == TSLRCM && p.state.is_present());
    let (vanilla, patched) = if stored.profile == Profile::Patched
        || (stored.profile == Profile::Modded && over_tslrcm)
    {
        (None, Some(s(&stored.root)))
    } else {
        (Some(s(&stored.root)), None)
    };
    LocalPaths {
        lab_root: Some(s(&layout.data_root)),
        private_root: Some(s(&layout.data_root)),
        saves_root: Some(s(&layout.saves_index())),
        cache_root: Some(s(&layout.cache_root)),
        manifest_root: Some(s(&layout.manifest_root())),
        content_profile: Some(stored.profile.as_str_for(GameId::K2).to_string()),
        k2: Some(K2LocalPaths {
            vanilla_reference: vanilla,
            patched_reference: patched,
            cotoroid_saves: Some(s(&g.saves_dir)),
            playtest_logs: Some(s(&layout.playtest_logs_for(GameId::K2))),
            mods_root: Some(s(&g.mods_root)),
            mod_list: Some(s(&layout.mod_list_file_for(GameId::K2))),
            edition: stored.edition.clone(),
            ..K2LocalPaths::default()
        }),
        ..LocalPaths::default()
    }
}

/// `paths.toml` as written for `stored`, merged with the file already there so
/// the other game's settings survive. A KotOR I write keeps an existing `[k2]`
/// table and replaces every other key (its output without one is exactly
/// [`write_paths`]). A KotOR II write replaces the `[k2]` table and keeps
/// every KotOR I key, `content_profile` included; with no existing file it is
/// [`write_paths`].
fn merged_paths(layout: &ShippedLayout, stored: &StoredInstall) -> LocalPaths {
    let mut next = write_paths(layout, stored);
    let existing = fs::read_to_string(layout.paths_file())
        .ok()
        .and_then(|text| LocalPaths::parse(&text).ok());
    let Some(mut old) = existing else {
        return next;
    };
    match stored.game {
        GameId::K1 => {
            next.k2 = old.k2.take();
            next
        }
        GameId::K2 => {
            // Whether KotOR II is on is the player's choice (Settings, Game
            // files, or the file itself), and the root this write
            // does not set (the vanilla one for a patched install, the patched
            // one otherwise) stays: a setup write keeps them.
            let kept = old.k2.take().unwrap_or_default();
            let mut table = next.k2.take().unwrap_or_default();
            table.enabled = kept.enabled;
            if table.patched_reference.is_some() {
                table.vanilla_reference = kept.vanilla_reference;
            } else {
                table.patched_reference = kept.patched_reference;
            }
            // A `k2-*` profile in the file is this game's own earlier write:
            // it follows the new install. KotOR I's profile stays.
            if old
                .content_profile
                .as_deref()
                .is_some_and(|p| p.starts_with("k2-"))
            {
                old.content_profile = next.content_profile;
            }
            old.k2 = Some(table);
            old
        }
    }
}

/// Moves mods and saves of the older folder layout ([`separate_mods`],
/// [`separate_saves`]), creates the folders and writes `install.toml` and `paths.toml`, each by
/// temp file and rename.
///
/// # Errors
///
/// [`StoredError`] on a file-system or serialisation failure.
pub fn write_all(layout: &ShippedLayout, stored: &StoredInstall) -> Result<(), StoredError> {
    separate_mods(layout)?;
    separate_saves(layout)?;
    let game_layout = layout.for_game(stored.game);
    for dir in [
        &layout.data_root,
        &layout.config_dir,
        &layout.cache_root,
        &game_layout.mods_root,
        &layout.logs_dir,
        &game_layout.saves_dir,
    ] {
        fs::create_dir_all(dir).map_err(|source| StoredError::Io {
            path: dir.clone(),
            source,
        })?;
    }
    write_atomic(&layout.install_file_for(stored.game), &stored.to_toml()?)?;
    write_paths_file(layout, &merged_paths(layout, stored))
}

/// Writes `paths.toml` by temp file and rename.
pub(crate) fn write_paths_file(
    layout: &ShippedLayout,
    paths: &LocalPaths,
) -> Result<(), StoredError> {
    let paths = toml::to_string(paths)?;
    let text = format!("# Written by Cotoroid setup; changes are overwritten.\n{paths}");
    write_atomic(&layout.paths_file(), &text)
}

fn write_atomic(path: &Path, text: &str) -> Result<(), StoredError> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    let io_err = |p: &Path| {
        let p = p.to_path_buf();
        move |source| StoredError::Io { path: p, source }
    };
    fs::write(&tmp, text).map_err(io_err(&tmp))?;
    fs::rename(&tmp, path).map_err(io_err(path))
}

/// Rewrites the top-level `content_profile` of the configuration file at
/// `path` to `profile`: the game switch (ADR-0064 decision 10). Only that
/// line changes (its comment, spacing and line ending stay); the file may be
/// a developer's hand-written `local.paths.toml` or setup's `paths.toml`. A
/// file without the key gets one before its first table. The key inside a
/// table (`[k2]`) is not the top-level one. Written by temp file and rename,
/// and checked to parse before it replaces the file.
///
/// # Errors
///
/// [`StoredError`] if the file cannot be read or written, or the result
/// would not parse.
pub fn set_content_profile(path: &Path, profile: ProfileId) -> Result<(), StoredError> {
    let text = fs::read_to_string(path).map_err(|source| StoredError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let next = with_content_profile(&text, profile.as_str());
    let parsed: LocalPaths = toml::from_str(&next)?;
    debug_assert_eq!(parsed.content_profile.as_deref(), Some(profile.as_str()));
    write_atomic(path, &next)
}

/// [`set_content_profile`] on text.
fn with_content_profile(text: &str, profile: &str) -> String {
    let mut out = String::with_capacity(text.len() + 32);
    let mut done = false;
    let mut in_table = false;
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if trimmed.starts_with('[') {
            if !done && !in_table {
                // The first table: the key belongs before it.
                out.push_str(&key_line(profile, newline));
                done = true;
            }
            in_table = true;
        }
        let is_key = !in_table
            && !done
            && trimmed
                .strip_prefix("content_profile")
                .is_some_and(|rest| rest.trim_start().starts_with('='));
        if is_key {
            out.push_str(&replace_value(line, profile));
            done = true;
        } else {
            out.push_str(line);
        }
    }
    if !done {
        if !out.is_empty() && !out.ends_with('\n') {
            out.push_str(newline);
        }
        out.push_str(&key_line(profile, newline));
    }
    out
}

/// Rewrites `enabled` in the `[k2]` table of the configuration file at `path`:
/// the KotOR II switch of the Settings screen (ADR-0064 amendment 13). Only
/// that line changes, or is added, with the table when the file has none; the
/// file may be a developer's hand-written `local.paths.toml` or setup's
/// `paths.toml`. Written by temp file and rename, and read back before it
/// replaces the file.
///
/// # Errors
///
/// [`StoredError`] if the file cannot be read or written, or the result
/// would not parse to the value asked for (the file is then unchanged).
pub fn set_k2_enabled(path: &Path, on: bool) -> Result<(), StoredError> {
    let text = fs::read_to_string(path).map_err(|source| StoredError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let next = with_k2_enabled(&text, on);
    // A `[k2]` written another way (an inline table, dotted keys) ends here.
    let written = toml::from_str::<LocalPaths>(&next)
        .ok()
        .and_then(|p| p.k2)
        .and_then(|k| k.enabled);
    if written != Some(on) {
        // A file that was broken before gives its own error.
        let _: LocalPaths = toml::from_str(&text)?;
        return Err(StoredError::SwitchNotWritten(path.to_path_buf()));
    }
    write_atomic(path, &next)
}

/// [`set_k2_enabled`] on text.
fn with_k2_enabled(text: &str, on: bool) -> String {
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let key = format!("enabled = {on}{newline}");
    let mut out = String::with_capacity(text.len() + 32);
    // Where a missing key goes: right after the table's header.
    let mut after_header = None;
    let mut in_k2 = false;
    let mut done = false;
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix('[') {
            in_k2 = rest
                .split_once(']')
                .is_some_and(|(name, _)| name.trim() == "k2");
            out.push_str(line);
            if in_k2 {
                if !line.ends_with('\n') {
                    out.push_str(newline);
                }
                after_header = Some(out.len());
            }
            continue;
        }
        let is_key = in_k2
            && !done
            && trimmed
                .strip_prefix("enabled")
                .is_some_and(|rest| rest.trim_start().starts_with('='));
        if is_key {
            out.push_str(&replace_raw_value(line, if on { "true" } else { "false" }));
            done = true;
        } else {
            out.push_str(line);
        }
    }
    if done {
        return out;
    }
    if let Some(at) = after_header {
        out.insert_str(at, &key);
        return out;
    }
    if !out.is_empty() {
        if !out.ends_with('\n') {
            out.push_str(newline);
        }
        out.push_str(newline);
    }
    out.push_str("[k2]");
    out.push_str(newline);
    out.push_str(&key);
    out
}

/// One `content_profile = ...` line with its value replaced, the rest kept.
fn replace_value(line: &str, profile: &str) -> String {
    replace_raw_value(line, &format!("\"{profile}\""))
}

/// One `key = value` line with its value replaced by the TOML text `raw`, the
/// rest (spacing, comment, line ending) kept.
fn replace_raw_value(line: &str, raw: &str) -> String {
    let Some(eq) = line.find('=') else {
        return line.to_owned();
    };
    let (head, after) = line.split_at(eq + 1);
    let value_start = after.len() - after.trim_start().len();
    let (gap, value) = after.split_at(value_start);
    let value_len = if let Some(quoted) = value.strip_prefix('"') {
        quoted.find('"').map_or(value.len(), |close| close + 2)
    } else {
        value
            .find(|c: char| c.is_whitespace() || c == '#')
            .unwrap_or(value.len())
    };
    let gap = if gap.is_empty() { " " } else { gap };
    format!("{head}{gap}{raw}{}", &value[value_len..])
}

fn key_line(profile: &str, newline: &str) -> String {
    format!("content_profile = \"{profile}\"{newline}")
}

/// The result of re-checking a stored install.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum Refresh {
    /// The stored folder still passes the check.
    StillValid,
    /// It does not, but the game was found elsewhere.
    Moved(Candidate),
    /// It does not and nothing suitable was found.
    Lost,
}

/// Re-checks `stored`. If the check fails, discovery runs again and prefers a
/// candidate found the same way (same kind of source), then one with the same
/// language id (the edition cannot be compared without a manifest; use
/// [`refresh_with`] for that).
#[must_use]
pub fn refresh(
    stored: &StoredInstall,
    reg: &dyn Registry,
    env: &BTreeMap<String, String>,
    drives: &[PathBuf],
) -> Refresh {
    refresh_inner(stored, None, reg, env, drives)
}

/// [`refresh`] that also compares the edition through `manifest`.
#[must_use]
pub fn refresh_with(
    stored: &StoredInstall,
    manifest: &IdentityManifest,
    reg: &dyn Registry,
    env: &BTreeMap<String, String>,
    drives: &[PathBuf],
) -> Refresh {
    refresh_inner(stored, Some(manifest), reg, env, drives)
}

fn refresh_inner(
    stored: &StoredInstall,
    manifest: Option<&IdentityManifest>,
    reg: &dyn Registry,
    env: &BTreeMap<String, String>,
    drives: &[PathBuf],
) -> Refresh {
    if check_install_for(stored.game, &stored.root).is_ok() {
        return Refresh::StillValid;
    }
    let candidates = discover_game(stored.game, reg, env, drives);
    let same_kind = candidates
        .iter()
        .find(|c| c.found_by.kind() == stored.found_by.kind());
    let same_identity = || {
        candidates.iter().find(|c| {
            let language_ok = stored
                .language_id
                .is_none_or(|l| language_id(&c.path) == Some(l));
            let edition_ok = match (manifest, &stored.edition) {
                (Some(m), Some(e)) => {
                    identify_game(stored.game, &c.path, m).edition.as_deref() == Some(e)
                }
                _ => true,
            };
            language_ok && edition_ok
        })
    };
    match same_kind.or_else(same_identity) {
        Some(c) => Refresh::Moved(c.clone()),
        None => Refresh::Lost,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids;
    use crate::registry::{FakeRegistry, Hive};
    use crate::testutil::{Spec, make_install};

    fn stored(root: &Path, k1cp: K1cpState, profile: Profile) -> StoredInstall {
        StoredInstall {
            game: GameId::K1,
            root: root.to_path_buf(),
            found_by: FoundBy::Steam {
                library: PathBuf::from("lib"),
            },
            edition: Some("steam".into()),
            language_id: Some(0),
            k1cp,
            profile,
            patches: Vec::new(),
            rebuild: false,
        }
    }

    #[test]
    fn the_game_switch_changes_only_the_content_profile_line() {
        let text = "# my config\nlab_root = \"x\"\ncontent_profile   = \"k1-patched\"   # the game\nlanguage = \"en\"\n\n[k2]\nenabled = true\ncontent_profile_note = 1\n";
        let next = with_content_profile(text, "k2-patched");
        assert_eq!(
            next,
            "# my config\nlab_root = \"x\"\ncontent_profile   = \"k2-patched\"   # the game\nlanguage = \"en\"\n\n[k2]\nenabled = true\ncontent_profile_note = 1\n"
        );
        assert_eq!(with_content_profile(&next, "k1-patched"), text);
    }

    #[test]
    fn a_missing_key_goes_before_the_first_table_and_a_table_key_is_left_alone() {
        let text = "lab_root = \"x\"\n[k2]\nenabled = true\n";
        let next = with_content_profile(text, "k1-patched");
        assert_eq!(
            next,
            "lab_root = \"x\"\ncontent_profile = \"k1-patched\"\n[k2]\nenabled = true\n"
        );
        let parsed = LocalPaths::parse(&next).unwrap();
        assert_eq!(parsed.content_profile.as_deref(), Some("k1-patched"));
        assert_eq!(parsed.k2.unwrap().enabled, Some(true));
        // No table, no final newline, CRLF kept.
        assert_eq!(
            with_content_profile("a = 1\r\nb = 2", "k1-patched"),
            "a = 1\r\nb = 2\r\ncontent_profile = \"k1-patched\"\r\n"
        );
        assert_eq!(
            with_content_profile("", "k1-patched"),
            "content_profile = \"k1-patched\"\n"
        );
        // A commented-out key is not the key.
        assert_eq!(
            with_content_profile("# content_profile = \"k1-vanilla\"\n", "k1-patched"),
            "# content_profile = \"k1-vanilla\"\ncontent_profile = \"k1-patched\"\n"
        );
    }

    #[test]
    fn the_kotor_ii_switch_changes_only_its_own_line() {
        // The key is there: its spacing and comment stay, and a key of the same
        // name in another table is left alone.
        let text = "enabled_note = 1\n[other]\nenabled = 7\n\n[k2] # mine\nedition = \"steam\"\nenabled   = false   # try it\n";
        let next = with_k2_enabled(text, true);
        assert_eq!(
            next,
            "enabled_note = 1\n[other]\nenabled = 7\n\n[k2] # mine\nedition = \"steam\"\nenabled   = true   # try it\n"
        );
        assert_eq!(with_k2_enabled(&next, false), text);
        // The table without the key, also as an unfinished last line.
        assert_eq!(
            with_k2_enabled("[k2]\nedition = \"steam\"\n[z]\na = 1\n", true),
            "[k2]\nenabled = true\nedition = \"steam\"\n[z]\na = 1\n"
        );
        assert_eq!(with_k2_enabled("[k2]", true), "[k2]\nenabled = true\n");
        // No table; line endings kept.
        assert_eq!(
            with_k2_enabled("a = 1\r\nb = 2", true),
            "a = 1\r\nb = 2\r\n\r\n[k2]\r\nenabled = true\r\n"
        );
        assert_eq!(with_k2_enabled("", false), "[k2]\nenabled = false\n");
        // A commented-out key or table is neither.
        assert_eq!(
            with_k2_enabled("# [k2]\n[k2]\n# enabled = true\n", false),
            "# [k2]\n[k2]\nenabled = false\n# enabled = true\n"
        );
    }

    #[test]
    fn the_kotor_ii_switch_leaves_a_file_it_cannot_change_alone() {
        let t = tempfile::tempdir().unwrap();
        let file = t.path().join("local.paths.toml");
        for text in ["k2 = { enabled = false }\n", "k2.enabled = false\n"] {
            fs::write(&file, text).unwrap();
            let e = set_k2_enabled(&file, true).unwrap_err();
            assert!(matches!(e, StoredError::SwitchNotWritten(_)), "{e}");
            assert_eq!(fs::read_to_string(&file).unwrap(), text);
        }
        fs::write(&file, "broken = = 1\n").unwrap();
        let e = set_k2_enabled(&file, true).unwrap_err();
        assert!(matches!(e, StoredError::Parse(_)), "{e}");
        assert!(set_k2_enabled(&t.path().join("none.toml"), true).is_err());
        fs::write(&file, "content_profile = \"k1-patched\"\n").unwrap();
        set_k2_enabled(&file, true).unwrap();
        let parsed = LocalPaths::parse(&fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(parsed.k2.unwrap().enabled, Some(true));
        assert_eq!(parsed.content_profile.as_deref(), Some("k1-patched"));
    }

    #[test]
    fn set_content_profile_writes_the_file_and_keeps_the_rest() {
        let t = tempfile::tempdir().unwrap();
        let file = t.path().join("local.paths.toml");
        fs::write(
            &file,
            "content_profile = \"k1-patched\"\n[k2]\nenabled = true\n",
        )
        .unwrap();
        set_content_profile(&file, ProfileId::K2Patched).unwrap();
        let parsed = LocalPaths::parse(&fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(parsed.content_profile.as_deref(), Some("k2-patched"));
        assert_eq!(parsed.k2.unwrap().enabled, Some(true));
        let mut tmp = file.clone().into_os_string();
        tmp.push(".tmp");
        assert!(!PathBuf::from(tmp).exists());
        assert!(set_content_profile(&t.path().join("none.toml"), ProfileId::K1Patched).is_err());
    }
    #[test]
    fn round_trip_through_files() {
        let t = tempfile::tempdir().unwrap();
        let layout = ShippedLayout::under(t.path());
        assert!(read_install(&layout).unwrap().is_none());
        let s = stored(
            &t.path().join("game"),
            K1cpState::Found {
                version: "1.10.0".into(),
                hotfix: Some("1.10.1".into()),
            },
            Profile::Patched,
        );
        write_all(&layout, &s).unwrap();
        assert_eq!(read_install(&layout).unwrap(), Some(s.clone()));
        let mut tmp = layout.install_file().into_os_string();
        tmp.push(".tmp");
        assert!(!PathBuf::from(tmp).exists());
        let text = fs::read_to_string(layout.paths_file()).unwrap();
        assert_eq!(LocalPaths::parse(&text).unwrap(), write_paths(&layout, &s));
        // Writing again replaces.
        write_all(&layout, &s).unwrap();
        for v in [K1cpState::FoundUnknownVersion, K1cpState::NotFound] {
            let again = stored(&t.path().join("g"), v, Profile::Vanilla);
            assert_eq!(
                StoredInstall::parse(&again.to_toml().unwrap()).unwrap(),
                again
            );
        }
    }

    #[test]
    fn write_paths_for_each_profile() {
        let layout = ShippedLayout::under(Path::new("x"));
        let game = Path::new("game");
        let k = write_paths(
            &layout,
            &stored(
                game,
                K1cpState::Found {
                    version: "1.10.0".into(),
                    hotfix: None,
                },
                Profile::Patched,
            ),
        );
        assert_eq!(k.content_profile.as_deref(), Some("k1-patched"));
        assert_eq!(k.k1cp_version.as_deref(), Some("1.10.0"));
        assert_eq!(k.k1cp_hotfix, None);
        assert_eq!(k.vanilla_reference.as_deref(), Some("game"));
        assert_eq!(k.k1cp_reference.as_deref(), Some("game"));
        assert_eq!(k.lab_root, k.private_root);
        assert_eq!(
            k.lab_root.as_deref(),
            Some(layout.data_root.to_str().unwrap())
        );
        assert_eq!(
            k.saves_root.as_deref(),
            Some(layout.saves_index().to_str().unwrap())
        );
        assert_eq!(
            k.cotoroid_saves.as_deref(),
            Some(layout.saves_dir.to_str().unwrap())
        );
        assert_eq!(
            k.mod_list.as_deref(),
            Some(layout.mod_list_file().to_str().unwrap())
        );
        assert_eq!(k.edition.as_deref(), Some("steam"));

        let v = write_paths(
            &layout,
            &stored(game, K1cpState::NotFound, Profile::Vanilla),
        );
        assert_eq!(v.content_profile.as_deref(), Some("k1-vanilla"));
        assert_eq!(v.k1cp_version, None);
        let m = write_paths(&layout, &stored(game, K1cpState::NotFound, Profile::Modded));
        assert_eq!(m.content_profile.as_deref(), Some("k1-modded"));
        let u = write_paths(
            &layout,
            &stored(game, K1cpState::FoundUnknownVersion, Profile::Patched),
        );
        assert_eq!(u.k1cp_version, None);
    }

    #[test]
    fn profile_rule() {
        let found = K1cpState::Found {
            version: "1".into(),
            hotfix: None,
        };
        assert_eq!(Profile::choose(&found, true), Profile::Patched);
        assert_eq!(
            Profile::choose(&K1cpState::FoundUnknownVersion, false),
            Profile::Patched
        );
        assert_eq!(Profile::choose(&K1cpState::NotFound, true), Profile::Modded);
        assert_eq!(
            Profile::choose(&K1cpState::NotFound, false),
            Profile::Vanilla
        );
    }

    #[test]
    fn from_candidate_identifies() {
        let t = tempfile::tempdir().unwrap();
        make_install(
            t.path(),
            &Spec {
                language_id: 4,
                ..Spec::default()
            },
        );
        let c = Candidate {
            path: t.path().to_path_buf(),
            found_by: FoundBy::Picked,
        };
        let s = StoredInstall::from_candidate(&c, &IdentityManifest::default(), false);
        assert_eq!(s.language_id, Some(4));
        assert_eq!(s.profile, Profile::Vanilla);
    }

    #[test]
    fn refresh_still_valid_moved_and_lost() {
        let t = tempfile::tempdir().unwrap();
        let old = t.path().join("old");
        let new = t.path().join("new");
        make_install(&old, &Spec::default());
        let mut s = stored(&old, K1cpState::NotFound, Profile::Vanilla);
        s.found_by = FoundBy::Retail;
        let reg = FakeRegistry::new();
        let env = BTreeMap::new();
        assert_eq!(refresh(&s, &reg, &env, &[]), Refresh::StillValid);

        fs::remove_dir_all(&old).unwrap();
        assert_eq!(refresh(&s, &reg, &env, &[]), Refresh::Lost);

        make_install(&new, &Spec::default());
        // Found by a different source than before: still taken, by identity.
        let mut reg = FakeRegistry::new();
        reg.set(
            Hive::LocalMachine,
            &format!("{}\\1", ids::GOG_ROOT_KEY),
            "path",
            &new.to_string_lossy(),
        );
        assert_eq!(
            refresh(&s, &reg, &env, &[]),
            Refresh::Moved(Candidate {
                path: new.clone(),
                found_by: FoundBy::Gog { key: "1".into() }
            })
        );
        // A different language is not the same install.
        s.language_id = Some(9);
        assert_eq!(refresh(&s, &reg, &env, &[]), Refresh::Lost);
    }

    #[test]
    fn refresh_prefers_the_same_kind_of_source() {
        let t = tempfile::tempdir().unwrap();
        let gog = t.path().join("gog");
        let retail = t.path().join("retail");
        make_install(&gog, &Spec::default());
        make_install(&retail, &Spec::default());
        let mut reg = FakeRegistry::new();
        reg.set(
            Hive::LocalMachine,
            &format!("{}\\1", ids::GOG_ROOT_KEY),
            "path",
            &gog.to_string_lossy(),
        );
        reg.set(
            Hive::LocalMachine,
            ids::RETAIL_KEYS[0],
            "Path",
            &retail.to_string_lossy(),
        );
        let mut s = stored(
            &t.path().join("gone"),
            K1cpState::NotFound,
            Profile::Vanilla,
        );
        s.found_by = FoundBy::Retail;
        match refresh(&s, &reg, &BTreeMap::new(), &[]) {
            Refresh::Moved(c) => assert_eq!(c.path, retail),
            other => panic!("{other:?}"),
        }
    }
}

#[cfg(test)]
mod k2_tests {
    use super::*;
    use crate::testutil::{Spec, make_k2_install};

    fn k1_stored(root: &Path) -> StoredInstall {
        StoredInstall {
            game: GameId::K1,
            root: root.to_path_buf(),
            found_by: FoundBy::Retail,
            edition: Some("steam".into()),
            language_id: Some(0),
            k1cp: K1cpState::Found {
                version: "1.10.0".into(),
                hotfix: None,
            },
            profile: Profile::Patched,
            patches: Vec::new(),
            rebuild: false,
        }
    }

    fn k2_stored(root: &Path) -> StoredInstall {
        StoredInstall {
            game: GameId::K2,
            root: root.to_path_buf(),
            found_by: FoundBy::Picked,
            edition: None,
            language_id: Some(0),
            k1cp: K1cpState::NotFound,
            profile: Profile::Vanilla,
            patches: Vec::new(),
            rebuild: false,
        }
    }

    #[test]
    fn k2_profiles_are_vanilla_or_modded_and_written_with_the_k2_names() {
        let found = K1cpState::Found {
            version: "1".into(),
            hotfix: None,
        };
        assert_eq!(
            Profile::choose_for(GameId::K2, &found, false),
            Profile::Vanilla
        );
        assert_eq!(
            Profile::choose_for(GameId::K2, &K1cpState::NotFound, true),
            Profile::Modded
        );
        assert_eq!(
            Profile::choose_for(GameId::K1, &found, false),
            Profile::Patched
        );
        assert_eq!(Profile::Vanilla.as_str_for(GameId::K2), "k2-vanilla");
        assert_eq!(Profile::Modded.as_str_for(GameId::K2), "k2-modded");
        assert_eq!(Profile::Patched.as_str_for(GameId::K1), "k1-patched");
    }

    #[test]
    fn a_stored_k2_install_writes_a_k2_table_and_keeps_the_k1_keys() {
        let t = tempfile::tempdir().unwrap();
        let layout = ShippedLayout::under(t.path());
        let k1 = k1_stored(&t.path().join("game1"));
        write_all(&layout, &k1).unwrap();
        let k1_only = fs::read_to_string(layout.paths_file()).unwrap();
        assert!(!k1_only.contains("k2"));

        let k2 = k2_stored(&t.path().join("game2"));
        write_all(&layout, &k2).unwrap();
        let text = fs::read_to_string(layout.paths_file()).unwrap();
        let paths = LocalPaths::parse(&text).unwrap();
        // KotOR I's keys are exactly as the K1 write left them.
        let expected_k1 = write_paths(&layout, &k1);
        assert_eq!(
            LocalPaths {
                k2: None,
                ..paths.clone()
            },
            expected_k1
        );
        let table = paths.k2.unwrap();
        let g = layout.for_game(GameId::K2);
        assert_eq!(
            table.vanilla_reference.as_deref(),
            Some(k2.root.to_str().unwrap())
        );
        assert_eq!(
            table.cotoroid_saves.as_deref(),
            Some(g.saves_dir.to_str().unwrap())
        );
        assert_eq!(
            table.mods_root.as_deref(),
            Some(g.mods_root.to_str().unwrap())
        );
        assert!(table.mod_list.as_deref().unwrap().ends_with("mods.k2.toml"));
        // Both stored installs exist, each in its own file.
        assert_eq!(read_install(&layout).unwrap(), Some(k1.clone()));
        assert_eq!(read_install_for(&layout, GameId::K2).unwrap(), Some(k2));
        assert!(g.saves_dir.is_dir() && g.mods_root.is_dir());

        // Writing KotOR I again keeps the [k2] table.
        write_all(&layout, &k1).unwrap();
        let again = LocalPaths::parse(&fs::read_to_string(layout.paths_file()).unwrap()).unwrap();
        assert!(again.k2.is_some());
        assert_eq!(LocalPaths { k2: None, ..again }, expected_k1);
    }

    #[test]
    fn a_k2_only_first_run_sets_the_k2_profile() {
        let t = tempfile::tempdir().unwrap();
        let layout = ShippedLayout::under(t.path());
        let k2 = k2_stored(&t.path().join("game2"));
        write_all(&layout, &k2).unwrap();
        let paths = LocalPaths::parse(&fs::read_to_string(layout.paths_file()).unwrap()).unwrap();
        assert_eq!(paths.content_profile.as_deref(), Some("k2-vanilla"));
        assert_eq!(paths.vanilla_reference, None);
        assert!(!layout.install_file().exists());
        assert!(layout.install_file_for(GameId::K2).is_file());
    }

    #[test]
    fn a_k2_write_keeps_the_owners_feature_flag_and_patched_root() {
        let t = tempfile::tempdir().unwrap();
        let layout = ShippedLayout::under(t.path());
        fs::create_dir_all(&layout.config_dir).unwrap();
        fs::write(
            layout.paths_file(),
            "[k2]\nenabled = true\npatched_reference = \"p2\"\n",
        )
        .unwrap();
        write_all(&layout, &k2_stored(&t.path().join("game2"))).unwrap();
        let paths = LocalPaths::parse(&fs::read_to_string(layout.paths_file()).unwrap()).unwrap();
        let table = paths.k2.unwrap();
        assert_eq!(table.enabled, Some(true));
        assert_eq!(table.patched_reference.as_deref(), Some("p2"));
        assert!(table.vanilla_reference.is_some());
    }

    #[test]
    fn a_k2_record_round_trips_and_a_k1_record_has_no_game_key() {
        let k2 = k2_stored(Path::new("g"));
        let text = k2.to_toml().unwrap();
        assert!(text.contains("game = \"k2\""));
        assert_eq!(StoredInstall::parse(&text).unwrap(), k2);
        let k1 = k1_stored(Path::new("g"));
        assert!(!k1.to_toml().unwrap().contains("game"));
    }

    #[test]
    fn from_candidate_for_k2_identifies_without_k1cp_and_refresh_checks_k2() {
        let t = tempfile::tempdir().unwrap();
        make_k2_install(t.path(), &Spec::default());
        let c = Candidate {
            path: t.path().to_path_buf(),
            found_by: FoundBy::Picked,
        };
        let s =
            StoredInstall::from_candidate_for(GameId::K2, &c, &IdentityManifest::default(), true);
        assert_eq!(s.game, GameId::K2);
        assert_eq!(s.profile, Profile::Modded);
        assert_eq!(s.k1cp, K1cpState::NotFound);
        assert_eq!(
            refresh(
                &s,
                &crate::registry::FakeRegistry::new(),
                &BTreeMap::new(),
                &[]
            ),
            Refresh::StillValid
        );
    }
    fn patched_identity() -> Identity {
        use crate::identify::{K2CP, PatchState, PatchStatus, TSLRCM};
        let found = |name: &str, version: &str| PatchStatus {
            name: name.into(),
            state: PatchState::Found {
                version: version.into(),
            },
        };
        Identity {
            edition: None,
            edition_language: None,
            language_id: None,
            k1cp: K1cpState::NotFound,
            patches: vec![found(TSLRCM, "1.8.6"), found(K2CP, "1.6.3")],
            patch_undone: false,
        }
    }

    #[test]
    fn tslrcm_chooses_the_patched_profile_with_or_without_k2cp() {
        let both = patched_identity();
        assert_eq!(
            Profile::choose_for_identity(GameId::K2, &both, false),
            Profile::Patched
        );
        // The mod manager does not outrank the patches (as K1CP outranks it).
        assert_eq!(
            Profile::choose_for_identity(GameId::K2, &both, true),
            Profile::Patched
        );
        // KotOR I never takes a patched profile from KotOR II's patches.
        assert_eq!(
            Profile::choose_for_identity(GameId::K1, &both, false),
            Profile::Vanilla
        );
        let mut one = both.clone();
        let k2cp = one.patches.pop().unwrap();
        assert_eq!(
            Profile::choose_for_identity(GameId::K2, &one, false),
            Profile::Patched
        );
        one.patches = vec![k2cp];
        assert_eq!(
            Profile::choose_for_identity(GameId::K2, &one, false),
            Profile::Vanilla
        );
        assert_eq!(Profile::Patched.as_str_for(GameId::K2), "k2-patched");
        let text = toml::to_string(&PatchedHolder {
            p: Profile::Patched,
        })
        .unwrap();
        assert!(text.contains("p = \"patched\""), "{text}");
    }

    #[test]
    fn a_recheck_notices_a_patch_that_came_or_went_and_asks_for_a_build() {
        let t = tempfile::tempdir().unwrap();
        let mut plain = patched_identity();
        for p in &mut plain.patches {
            p.state = crate::identify::PatchState::NotFound;
        }
        let mut stored = k2_stored(t.path());
        // An older record without the patches learns them quietly.
        stored.edition = None;
        stored.language_id = None;
        stored.profile = Profile::Vanilla;
        let learnt = stored.recheck(&plain).unwrap();
        assert!(!learnt.rebuild && learnt.patches.len() == 2);
        assert_eq!(learnt.recheck(&plain), None);
        // TSLRCM (and K2CP) installed since.
        let now = learnt.recheck(&patched_identity()).unwrap();
        assert!(now.rebuild);
        assert_eq!(now.profile, Profile::Patched);
        // Asked again before the build: still wanted, nothing new to write.
        assert_eq!(now.recheck(&patched_identity()), None);
        // Removed again.
        let back = now.recheck(&plain).unwrap();
        assert!(back.rebuild && back.profile == Profile::Vanilla);
        // Survives the file.
        assert_eq!(StoredInstall::parse(&now.to_toml().unwrap()).unwrap(), now);
    }

    #[test]
    fn a_recheck_keeps_a_k1cp_that_the_mod_manager_applies() {
        let t = tempfile::tempdir().unwrap();
        let mut id = patched_identity();
        id.patches.clear();
        let mut s = k1_stored(t.path());
        s.edition = None;
        s.language_id = None;
        s.profile = Profile::Modded;
        s.k1cp = K1cpState::Found {
            version: "1.10.0".into(),
            hotfix: None,
        };
        assert_eq!(s.recheck(&id), None);
        // In the folder it is the folder's.
        s.profile = Profile::Patched;
        let next = s.recheck(&id).unwrap();
        assert!(next.rebuild && next.profile == Profile::Vanilla);
    }

    #[derive(Serialize)]
    struct PatchedHolder {
        p: Profile,
    }

    #[test]
    fn a_patched_install_is_written_as_the_patched_reference_and_keeps_the_rest() {
        let t = tempfile::tempdir().unwrap();
        let layout = ShippedLayout::under(t.path());
        fs::create_dir_all(&layout.config_dir).unwrap();
        fs::write(
            layout.paths_file(),
            "[k2]
enabled = true
vanilla_reference = \"v2\"
",
        )
        .unwrap();
        let mut patched = k2_stored(&t.path().join("game2"));
        patched.profile = Profile::Patched;
        write_all(&layout, &patched).unwrap();
        let paths = LocalPaths::parse(&fs::read_to_string(layout.paths_file()).unwrap()).unwrap();
        let table = paths.k2.unwrap();
        assert_eq!(table.enabled, Some(true));
        assert_eq!(
            table.patched_reference.as_deref(),
            Some(patched.root.to_str().unwrap())
        );
        assert_eq!(table.vanilla_reference.as_deref(), Some("v2"));
        assert_eq!(
            read_install_for(&layout, GameId::K2)
                .unwrap()
                .unwrap()
                .profile,
            Profile::Patched
        );
    }

    #[test]
    fn a_k2_only_profile_follows_the_latest_write_but_kotor_is_profile_stays() {
        let t = tempfile::tempdir().unwrap();
        let layout = ShippedLayout::under(t.path());
        let mut k2 = k2_stored(&t.path().join("game2"));
        write_all(&layout, &k2).unwrap();
        k2.profile = Profile::Patched;
        write_all(&layout, &k2).unwrap();
        let paths = LocalPaths::parse(&fs::read_to_string(layout.paths_file()).unwrap()).unwrap();
        assert_eq!(paths.content_profile.as_deref(), Some("k2-patched"));
        // With KotOR I stored first, its profile is not replaced.
        let t2 = tempfile::tempdir().unwrap();
        let layout2 = ShippedLayout::under(t2.path());
        write_all(&layout2, &k1_stored(&t2.path().join("game1"))).unwrap();
        write_all(&layout2, &k2).unwrap();
        let paths = LocalPaths::parse(&fs::read_to_string(layout2.paths_file()).unwrap()).unwrap();
        assert_eq!(paths.content_profile.as_deref(), Some("k1-patched"));
    }
}
