// SPDX-License-Identifier: GPL-3.0-or-later

//! Importing the player's original KotOR saves into Cotoroid's own saves at
//! first run (ADR-0061 decision 12).
//!
//! Read-only on the originals: the game's save folders are only listed and
//! read, never written. An import converts each chosen save with
//! `cotoroid_core::world_save::import` and writes
//! `<cotoroid_saves>/<import name>.cotsav`. An existing file is never
//! overwritten: it means "already imported".
//!
//! Where original saves live (ADR-0061 am. 4): the game's
//! own `<install root>/saves` on every edition, and, for a game under
//! `Program Files`, the UAC `VirtualStore` mirror
//! `%LOCALAPPDATA%/VirtualStore/<path without the drive>/saves`. Steam's cloud
//! copy (`<steam>/userdata/<id>/32370/remote`) is not a source: the game reads
//! `<install root>/saves`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use cotoroid_core::world_save::import::{ConvertError, convert_opened};
use cotoroid_resources::{
    CliOverrides, GameId, ProfileId, ResolvedConfig, ResourceManager, StackOptions, home_from_env,
    load_config_file, process_env, resolve,
};
use cotoroid_save::discover::discover_saves;
use cotoroid_save::folder::SlotKind;
use cotoroid_save::native::{EXTENSION, NativeSave, container::read_header, runs};
use cotoroid_save::{OriginalSave, SaveImage, SlotName};
use serde::Serialize;

/// The longest import name, in characters.
pub const MAX_NAME_CHARS: usize = 64;

/// Why an import could not start.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ImportError {
    /// The configuration could not be read.
    #[error("the configuration cannot be read: {0}")]
    Config(String),
    /// The content stack could not be opened.
    #[error("the game content cannot be opened: {0}")]
    Content(String),
}

/// Where a save folder was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FolderSource {
    /// `<game root>/saves`.
    GameFolder,
    /// `%LOCALAPPDATA%/VirtualStore/<game root without drive>/saves`.
    VirtualStore,
    /// KotOR II's Steam Cloud copy: `<game root>/cloudsaves/<steam id>`, one
    /// folder per Steam account (provisional).
    CloudSaves,
}

impl FolderSource {
    /// The name used in dictionaries and JSON.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::GameFolder => "game_folder",
            Self::VirtualStore => "virtual_store",
            Self::CloudSaves => "cloud_saves",
        }
    }
}

/// One place original saves are looked for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SaveFolder {
    /// The folder.
    pub path: PathBuf,
    /// Which location it is.
    pub source: FolderSource,
    /// Whether it exists.
    pub exists: bool,
}

/// The kind of a slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SaveKind {
    /// `QUICKSAVE`.
    Quick,
    /// `AUTOSAVE`.
    Auto,
    /// `Game<n>`.
    Game,
    /// A folder name that is not a slot name.
    Other,
}

impl SaveKind {
    /// The name used in dictionaries and JSON.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Quick => "quick",
            Self::Auto => "auto",
            Self::Game => "game",
            Self::Other => "other",
        }
    }
}

/// One original save folder, as listed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ListedSave {
    /// The save folder.
    pub path: PathBuf,
    /// The folder's own name.
    pub folder_name: String,
    /// The player-facing name: the player's own, else Quicksave, Autosave, `Game <n>` or the folder name.
    pub name: String,
    /// The area's display name (empty when unreadable).
    pub area: String,
    /// The module (empty when unreadable).
    pub module: String,
    /// Play time in seconds.
    pub time_played_seconds: u32,
    /// The slot kind.
    pub kind: SaveKind,
    /// The slot number, when the folder name has one.
    pub slot_number: Option<u32>,
    /// Whether it can be read as a save.
    pub readable: bool,
    /// Why not (empty when readable).
    pub reason: String,
    /// The name of the Cotoroid save an import would write.
    pub import_name: String,
    /// Whether that save already exists.
    pub imported: bool,
}

/// What [`list_saves`] found.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct SaveListing {
    /// The places looked in.
    pub folders: Vec<SaveFolder>,
    /// The saves, newest slot first.
    pub saves: Vec<ListedSave>,
    /// Anything worth saying (a folder that could not be searched).
    pub notes: Vec<String>,
}

/// The `saves` folder of `game_root`, spelled as it is on disk
/// (ASCII case-insensitive match); `<root>/saves` when absent.
#[must_use]
pub fn game_saves_folder(game_root: &Path) -> SaveFolder {
    let found = fs::read_dir(game_root).ok().and_then(|rd| {
        let mut names: Vec<PathBuf> = rd
            .filter_map(Result::ok)
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .eq_ignore_ascii_case("saves")
            })
            .map(|e| e.path())
            .collect();
        names.sort();
        names.into_iter().next()
    });
    match found {
        Some(path) => SaveFolder {
            path,
            source: FolderSource::GameFolder,
            exists: true,
        },
        None => SaveFolder {
            path: game_root.join("saves"),
            source: FolderSource::GameFolder,
            exists: false,
        },
    }
}

/// Where Windows file virtualisation would have put the game's `saves`
/// folder: `<local_app_data>/VirtualStore/<game root without the drive>/saves`.
/// `None` unless the game root is under `Program Files` or
/// `Program Files (x86)`. Pure.
#[must_use]
pub fn virtual_store_saves(game_root: &Path, local_app_data: &Path) -> Option<PathBuf> {
    let text = game_root.to_string_lossy().replace('\\', "/");
    let rest = match text.as_bytes() {
        [d, b':', ..] if d.is_ascii_alphabetic() => &text[2..],
        _ => &text[..],
    };
    let parts: Vec<&str> = rest.split('/').filter(|p| !p.is_empty()).collect();
    let first = parts.first()?;
    if !(first.eq_ignore_ascii_case("Program Files")
        || first.eq_ignore_ascii_case("Program Files (x86)"))
    {
        return None;
    }
    let mut p = local_app_data.join("VirtualStore");
    for part in parts {
        p.push(part);
    }
    p.push("saves");
    Some(p)
}

/// Both places, in order: the game folder, then (when it applies) the
/// VirtualStore mirror.
#[must_use]
pub fn save_folders(game_root: &Path, local_app_data: Option<&Path>) -> Vec<SaveFolder> {
    let mut out = vec![game_saves_folder(game_root)];
    if let Some(p) = local_app_data.and_then(|l| virtual_store_saves(game_root, l)) {
        let exists = p.is_dir();
        out.push(SaveFolder {
            path: p,
            source: FolderSource::VirtualStore,
            exists,
        });
    }
    out
}

/// Every place `game`'s original saves are looked for. KotOR I: see
/// [`save_folders`]. KotOR II adds the Steam Cloud copy,
/// `<game root>/cloudsaves/<steam id>/`, one folder per Steam account, after
/// the others (provisional).
#[must_use]
pub fn save_folders_for(
    game: GameId,
    game_root: &Path,
    local_app_data: Option<&Path>,
) -> Vec<SaveFolder> {
    let mut out = save_folders(game_root, local_app_data);
    if game == GameId::K2 {
        out.extend(cloud_save_folders(game_root));
    }
    out
}

/// The per-account folders under `<game root>/cloudsaves`, sorted by name.
fn cloud_save_folders(game_root: &Path) -> Vec<SaveFolder> {
    let Some(cloud) = fs::read_dir(game_root).ok().and_then(|rd| {
        let mut found: Vec<PathBuf> = rd
            .filter_map(Result::ok)
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .eq_ignore_ascii_case("cloudsaves")
            })
            .map(|e| e.path())
            .collect();
        found.sort();
        found.into_iter().next()
    }) else {
        return Vec::new();
    };
    let mut accounts: Vec<PathBuf> = fs::read_dir(cloud)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.path())
        .collect();
    accounts.sort();
    accounts
        .into_iter()
        .map(|path| SaveFolder {
            path,
            source: FolderSource::CloudSaves,
            exists: true,
        })
        .collect()
}

/// `[A-Za-z0-9 _-]` stays; anything else becomes `_`.
fn sanitise(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == ' ' || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// The deterministic Cotoroid save name for an original save:
/// `KotOR <slot number> <name>` (`KotOR <name>` without a slot number),
/// sanitised and at most [`MAX_NAME_CHARS`] characters.
#[must_use]
pub fn import_name(slot_number: Option<u32>, name: &str) -> String {
    import_name_for(GameId::K1, slot_number, name)
}

/// [`import_name`] for `game`: the prefix is `KotOR` or `KotOR II`.
#[must_use]
pub fn import_name_for(game: GameId, slot_number: Option<u32>, name: &str) -> String {
    let title = match game {
        GameId::K1 => "KotOR",
        GameId::K2 => "KotOR II",
    };
    let full = match slot_number {
        Some(n) => format!("{title} {n:06} {name}"),
        None => format!("{title} {name}"),
    };
    let s: String = sanitise(&full).chars().take(MAX_NAME_CHARS).collect();
    s.trim_end().to_owned()
}

/// The file an earlier import of `name` is in: loose, or in a run.
#[must_use]
pub fn imported_file(cotoroid_saves: &Path, name: &str) -> Option<PathBuf> {
    let mut dirs = vec![cotoroid_saves.to_path_buf()];
    dirs.extend(
        runs::folders(cotoroid_saves)
            .iter()
            .map(|run| cotoroid_saves.join(run)),
    );
    dirs.iter()
        .map(|dir| import_file(dir, name))
        .find(|f| f.exists())
}

/// Puts an import into its run (ADR-0067): the folder `<character> imported`,
/// or `Imported` when the save does not name its character. Imports of one
/// character share it. An import that cannot be moved, or whose header cannot
/// be read, stays where it was written. Returns where it is.
fn into_run(cotoroid_saves: &Path, file: PathBuf) -> PathBuf {
    let Ok((header, _)) = read_header(&file) else {
        return file;
    };
    let run = runs::character_name(&header).map_or_else(
        || "Imported".to_owned(),
        |name| {
            let short: String = runs::folder_name(&name)
                .chars()
                .take(runs::MAX_RUN_NAME - 15)
                .collect();
            format!("{} imported", short.trim_end())
        },
    );
    let dir = cotoroid_saves.join(run);
    let Some(name) = file.file_name() else {
        return file;
    };
    let to = dir.join(name);
    if fs::create_dir_all(&dir).is_ok() && !to.exists() && fs::rename(&file, &to).is_ok() {
        return to;
    }
    file
}

/// The file an import of `name` is written to first (see [`into_run`]).
#[must_use]
pub fn import_file(cotoroid_saves: &Path, name: &str) -> PathBuf {
    cotoroid_saves.join(format!("{name}.{EXTENSION}"))
}

#[cfg(test)]
fn describe(folder: &Path, cotoroid_saves: &Path) -> ListedSave {
    describe_for(GameId::K1, folder, cotoroid_saves)
}

fn describe_for(game: GameId, folder: &Path, cotoroid_saves: &Path) -> ListedSave {
    let folder_name = folder
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let slot = SlotName::parse(&folder_name);
    let kind = match slot.map(|s| s.kind) {
        Some(SlotKind::Quick) => SaveKind::Quick,
        Some(SlotKind::Auto) => SaveKind::Auto,
        Some(SlotKind::Game(_)) => SaveKind::Game,
        None => SaveKind::Other,
    };
    let slot_number = slot.map(|s| s.number);
    // The name the game itself shows for a slot without a name of the player's.
    let fallback = match slot.map(|s| s.kind) {
        Some(SlotKind::Quick) => "Quicksave".to_owned(),
        Some(SlotKind::Auto) => "Autosave".to_owned(),
        Some(SlotKind::Game(n)) => format!("Game {n}"),
        None => folder_name.clone(),
    };
    let mut listed = ListedSave {
        path: folder.to_path_buf(),
        folder_name: folder_name.clone(),
        name: fallback.clone(),
        area: String::new(),
        module: String::new(),
        time_played_seconds: 0,
        kind,
        slot_number,
        readable: false,
        reason: String::new(),
        import_name: String::new(),
        imported: false,
    };
    let read = OriginalSave::open(folder)
        .map_err(|e| e.to_string())
        .and_then(|s| SaveImage::read(&s).map_err(|e| e.to_string()));
    match read {
        Ok(image) => {
            listed.readable = true;
            listed.area = image.info.area_name.clone();
            listed.module = image.info.last_module.clone();
            listed.time_played_seconds = image.info.time_played_seconds;
            listed.name = match kind {
                SaveKind::Quick | SaveKind::Auto => fallback,
                _ => image
                    .info
                    .save_name
                    .as_deref()
                    .map(str::trim)
                    .filter(|n| !n.is_empty())
                    .map_or(fallback, str::to_owned),
            };
        }
        Err(reason) => listed.reason = reason,
    }
    listed.import_name = import_name_for(game, slot_number, &listed.name);
    listed.imported = imported_file(cotoroid_saves, &listed.import_name).is_some();
    listed
}

/// Lists the original saves of an install, newest slot first. Unreadable
/// saves are listed with a reason. Never writes.
#[must_use]
pub fn list_saves(
    game_root: &Path,
    local_app_data: Option<&Path>,
    cotoroid_saves: &Path,
) -> SaveListing {
    list_saves_for(GameId::K1, game_root, local_app_data, cotoroid_saves)
}

/// [`list_saves`] for `game`.
#[must_use]
pub fn list_saves_for(
    game: GameId,
    game_root: &Path,
    local_app_data: Option<&Path>,
    cotoroid_saves: &Path,
) -> SaveListing {
    let folders = save_folders_for(game, game_root, local_app_data);
    let mut saves = Vec::new();
    let mut notes = Vec::new();
    for f in folders.iter().filter(|f| f.exists) {
        match discover_saves(&f.path) {
            Ok(d) => {
                notes.extend(d.notes);
                saves.extend(
                    d.saves
                        .iter()
                        .map(|p| describe_for(game, p, cotoroid_saves)),
                );
            }
            Err(e) => notes.push(format!("{} cannot be searched: {e}", f.path.display())),
        }
    }
    saves.sort_by(|a, b| {
        b.slot_number
            .cmp(&a.slot_number)
            .then_with(|| a.folder_name.cmp(&b.folder_name))
    });
    notes.sort();
    notes.dedup();
    SaveListing {
        folders,
        saves,
        notes,
    }
}

/// An imported save.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Imported {
    /// The original folder.
    pub path: PathBuf,
    /// The import name.
    pub name: String,
    /// The file written.
    pub file: PathBuf,
    /// Saved facts the start could not apply.
    pub not_applied: u64,
}

/// A save that was not imported, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NotImported {
    /// The original folder.
    pub path: PathBuf,
    /// The import name.
    pub name: String,
    /// Why.
    pub reason: String,
}

/// What an import did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ImportReport {
    /// Written.
    pub imported: Vec<Imported>,
    /// Could not be converted or written.
    pub failed: Vec<NotImported>,
    /// Already imported.
    pub skipped: Vec<NotImported>,
    /// Stopped by the cancel flag before the end.
    pub cancelled: bool,
}

/// Progress before each save.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportProgress {
    /// 1-based index of the save about to be converted.
    pub index: usize,
    /// Saves in the job.
    pub total: usize,
    /// Its import name.
    pub name: String,
}

/// Imports `folders` (original save folders), converting each with
/// `convert(folder, dest)`, which writes the Cotoroid save to `dest` and
/// returns the not-applied count. `cancelled` is asked between saves. The loop owns naming, skipping an existing
/// file, cancelling between saves and the report.
pub fn import_with(
    folders: &[PathBuf],
    cotoroid_saves: &Path,
    cancelled: impl Fn() -> bool,
    progress: impl FnMut(&ImportProgress),
    convert: impl FnMut(&Path, &Path) -> Result<u64, String>,
) -> ImportReport {
    import_with_for(
        GameId::K1,
        folders,
        cotoroid_saves,
        cancelled,
        progress,
        convert,
    )
}

/// [`import_with`] for `game` (it decides the import names).
pub fn import_with_for(
    game: GameId,
    folders: &[PathBuf],
    cotoroid_saves: &Path,
    cancelled: impl Fn() -> bool,
    mut progress: impl FnMut(&ImportProgress),
    mut convert: impl FnMut(&Path, &Path) -> Result<u64, String>,
) -> ImportReport {
    let mut report = ImportReport::default();
    let total = folders.len();
    for (i, folder) in folders.iter().enumerate() {
        if cancelled() {
            report.cancelled = true;
            break;
        }
        let listed = describe_for(game, folder, cotoroid_saves);
        let name = listed.import_name.clone();
        progress(&ImportProgress {
            index: i + 1,
            total,
            name: listed.name.clone(),
        });
        let file = import_file(cotoroid_saves, &name);
        if imported_file(cotoroid_saves, &name).is_some() {
            report.skipped.push(NotImported {
                path: folder.clone(),
                name,
                reason: "already imported".to_owned(),
            });
            continue;
        }
        if !listed.readable {
            report.failed.push(NotImported {
                path: folder.clone(),
                name,
                reason: listed.reason,
            });
            continue;
        }
        match convert(folder, &file) {
            Ok(not_applied) => report.imported.push(Imported {
                path: folder.clone(),
                name,
                file: into_run(cotoroid_saves, file),
                not_applied,
            }),
            Err(reason) => report.failed.push(NotImported {
                path: folder.clone(),
                name,
                reason,
            }),
        }
    }
    report
}

/// Reads `paths_file` into a [`ResolvedConfig`] (the setup's `paths.toml`).
///
/// # Errors
///
/// [`ImportError::Config`].
pub fn resolve_paths(paths_file: &Path) -> Result<ResolvedConfig, ImportError> {
    let env: BTreeMap<String, String> = process_env();
    let file = load_config_file(paths_file).map_err(|e| ImportError::Config(e.to_string()))?;
    resolve(
        file.as_ref(),
        &env,
        home_from_env(&env).as_deref(),
        &CliOverrides::default(),
    )
    .map_err(|e| ImportError::Config(e.to_string()))
}

/// Writes `native` to `dest`, never over an existing file.
fn write_new(native: &mut NativeSave, dest: &Path) -> Result<(), String> {
    if dest.exists() {
        return Err("already imported".to_owned());
    }
    native.write(dest).map(|_| ()).map_err(|e| e.to_string())
}

/// Imports `folders` for real: opens the active profile's content once and
/// converts each save into `cfg.cotoroid_saves`.
///
/// # Errors
///
/// [`ImportError::Content`] when the content stack cannot be opened; a save
/// that fails is in the report, not an error.
pub fn import(
    cfg: &ResolvedConfig,
    folders: &[PathBuf],
    cancelled: impl Fn() -> bool,
    progress: impl FnMut(&ImportProgress),
) -> Result<ImportReport, ImportError> {
    import_for(
        cfg.content_profile.game(),
        cfg,
        folders,
        cancelled,
        progress,
    )
}

/// [`import`] for `game`: the active profile when it is of that game, else
/// the game's vanilla profile; the saves go to that game's `cotoroid_saves`.
///
/// # Errors
///
/// [`ImportError::Content`] when the content stack cannot be opened.
pub fn import_for(
    game: GameId,
    cfg: &ResolvedConfig,
    folders: &[PathBuf],
    cancelled: impl Fn() -> bool,
    progress: impl FnMut(&ImportProgress),
) -> Result<ImportReport, ImportError> {
    let profile = if cfg.content_profile.game() == game {
        cfg.active_profile()
    } else {
        cfg.profile(
            ProfileId::of_game(game)
                .next()
                .unwrap_or(cfg.content_profile),
        )
    };
    let saves_dir = if game == cfg.content_profile.game() {
        cfg.cotoroid_saves.clone()
    } else {
        cfg.game_paths(game).cotoroid_saves.clone()
    };
    let (mut manager, _) = ResourceManager::open_profile(&profile, StackOptions::default())
        .map_err(|e| ImportError::Content(e.to_string()))?;
    let profile_name = profile.id.to_string();
    let mod_set = profile.mod_set_fingerprint();
    Ok(import_with_for(
        game,
        folders,
        &saves_dir,
        cancelled,
        progress,
        |folder, dest| {
            let save = OriginalSave::open(folder).map_err(|e| e.to_string())?;
            let mut converted =
                convert_opened(&mut manager, &save, 0, &profile_name, mod_set.clone())
                    .map_err(|e: ConvertError| e.to_string())?;
            write_new(&mut converted.native, dest)?;
            Ok(converted.not_applied)
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_save::synthetic::SyntheticSave;
    use cotoroid_save::synthetic_state::SyntheticModuleState;
    use std::sync::atomic::{AtomicBool, Ordering};

    fn save_in(parent: &Path, folder: &str, name: Option<&str>) -> PathBuf {
        let mut s = SyntheticSave::new("syn_m01aa");
        s.folder_name = folder.to_owned();
        s.info.save_name = name.map(str::to_owned);
        SyntheticModuleState::minimal("syn_area", &[(4, 2)])
            .write_save(&s, parent)
            .unwrap()
    }

    #[test]
    fn lists_readable_unreadable_and_ignores_other_folders() {
        let t = tempfile::tempdir().unwrap();
        let game = t.path().join("game");
        let saves = game.join("SAVES");
        save_in(&saves, "000002 - Game1", Some("Before the Gate"));
        save_in(&saves, "000009 - QUICKSAVE", Some("QUICKSAVE"));
        save_in(&saves, "000003 - AUTOSAVE", None);
        let bad = save_in(&saves, "000005 - Game4", Some("Broken"));
        fs::write(bad.join("savenfo.res"), b"garbage").unwrap();
        fs::create_dir_all(saves.join("not a save")).unwrap();
        fs::write(saves.join("not a save").join("readme.txt"), b"x").unwrap();
        let out = t.path().join("own");

        let l = list_saves(&game, None, &out);
        assert_eq!(l.folders.len(), 1);
        assert!(l.folders[0].exists);
        let names: Vec<&str> = l.saves.iter().map(|s| s.folder_name.as_str()).collect();
        assert_eq!(
            names,
            [
                "000009 - QUICKSAVE",
                "000005 - Game4",
                "000003 - AUTOSAVE",
                "000002 - Game1"
            ]
        );
        assert_eq!(l.saves[0].name, "Quicksave");
        assert_eq!(l.saves[0].kind, SaveKind::Quick);
        assert_eq!(l.saves[2].name, "Autosave");
        assert_eq!(l.saves[3].name, "Before the Gate");
        assert_eq!(l.saves[3].module, "syn_m01aa");
        assert!(l.saves[3].readable && l.saves[3].reason.is_empty());
        assert!(!l.saves[1].readable);
        assert!(!l.saves[1].reason.is_empty());
        // An unreadable save still gets the slot's own name.
        assert_eq!(l.saves[1].name, "Game 4");
    }

    #[test]
    fn a_missing_saves_folder_is_listed_as_absent() {
        let t = tempfile::tempdir().unwrap();
        let l = list_saves(t.path(), None, &t.path().join("own"));
        assert!(l.saves.is_empty());
        assert!(!l.folders[0].exists);
    }

    #[test]
    fn names_are_sanitised_capped_and_numbered() {
        assert_eq!(
            import_name(Some(39), "Before Leviathan"),
            "KotOR 000039 Before Leviathan"
        );
        assert_eq!(import_name(None, "a/b:c"), "KotOR a_b_c");
        assert_eq!(import_name(Some(1), "Caf\u{e9}"), "KotOR 000001 Caf_");
        let long = import_name(Some(1), &"x".repeat(200));
        assert_eq!(long.chars().count(), MAX_NAME_CHARS);
        assert_eq!(
            import_name(Some(1), &"x ".repeat(100)).chars().last(),
            Some('x')
        );
    }

    #[test]
    fn kinds_come_from_the_folder_name() {
        let t = tempfile::tempdir().unwrap();
        let p = save_in(t.path(), "My Folder", Some("Named"));
        let s = describe(&p, t.path());
        assert_eq!(s.kind, SaveKind::Other);
        assert_eq!(s.slot_number, None);
        assert_eq!(s.import_name, "KotOR Named");
    }

    #[test]
    fn an_unnamed_game_slot_is_called_game_n() {
        let t = tempfile::tempdir().unwrap();
        let p = save_in(t.path(), "000007 - Game6", None);
        let s = describe(&p, t.path());
        assert_eq!(s.kind, SaveKind::Game);
        assert_eq!(s.name, "Game 6");
        assert_eq!(s.import_name, "KotOR 000007 Game 6");
    }

    #[test]
    fn virtual_store_applies_only_under_program_files() {
        let local = Path::new("L:/Users/p/AppData/Local");
        let p = virtual_store_saves(
            Path::new("C:\\Program Files (x86)\\LucasArts\\SWKotOR"),
            local,
        )
        .unwrap();
        let expect: PathBuf = local
            .join("VirtualStore")
            .join("Program Files (x86)")
            .join("LucasArts")
            .join("SWKotOR")
            .join("saves");
        assert_eq!(p, expect);
        assert!(virtual_store_saves(Path::new("D:\\Games\\swkotor"), local).is_none());
        assert!(
            virtual_store_saves(Path::new("c:/program files/x"), local).is_some(),
            "case-insensitive"
        );
        assert!(virtual_store_saves(Path::new("C:\\Program Files Extra\\x"), local).is_none());
    }

    #[test]
    fn already_imported_is_detected_and_never_overwritten() {
        let t = tempfile::tempdir().unwrap();
        let saves = t.path().join("saves");
        let a = save_in(&saves, "000001 - Game1", Some("One"));
        let b = save_in(&saves, "000002 - Game2", Some("Two"));
        let out = t.path().join("own");
        fs::create_dir_all(&out).unwrap();
        let existing = import_file(&out, "KotOR 000001 One");
        fs::write(&existing, b"keep").unwrap();
        assert!(describe(&a, &out).imported);
        assert!(!describe(&b, &out).imported);

        let cancel = AtomicBool::new(false);
        let mut seen = Vec::new();
        let r = import_with(
            &[a, b],
            &out,
            || cancel.load(Ordering::SeqCst),
            |p| seen.push((p.index, p.total, p.name.clone())),
            |_, dest| {
                fs::write(dest, b"new").map_err(|e| e.to_string())?;
                Ok(3)
            },
        );
        assert_eq!(fs::read(&existing).unwrap(), b"keep");
        assert_eq!(r.skipped.len(), 1);
        assert_eq!(r.imported.len(), 1);
        assert_eq!(r.imported[0].not_applied, 3);
        assert_eq!(r.imported[0].name, "KotOR 000002 Two");
        assert!(r.imported[0].file.is_file());
        assert_eq!(seen, [(1, 2, "One".into()), (2, 2, "Two".into())]);
    }

    #[test]
    fn failures_unreadable_saves_and_cancel_are_reported() {
        let t = tempfile::tempdir().unwrap();
        let saves = t.path().join("saves");
        let a = save_in(&saves, "000001 - Game1", Some("One"));
        let bad = save_in(&saves, "000002 - Game2", Some("Bad"));
        fs::write(bad.join("savenfo.res"), b"garbage").unwrap();
        let c = save_in(&saves, "000003 - Game3", Some("Three"));
        let out = t.path().join("own");
        let cancel = AtomicBool::new(false);
        let r = import_with(
            &[a.clone(), bad, c.clone()],
            &out,
            || cancel.load(Ordering::SeqCst),
            |_| {},
            |_, _| Err("no such module".to_owned()),
        );
        assert_eq!(r.failed.len(), 3);
        assert_eq!(r.failed[0].reason, "no such module");
        assert!(r.imported.is_empty() && !r.cancelled);

        let stop = AtomicBool::new(false);
        let r = import_with(
            &[a, c],
            &out,
            || stop.load(Ordering::SeqCst),
            |p| {
                if p.index == 1 {
                    stop.store(true, Ordering::SeqCst);
                }
            },
            |_, dest| {
                fs::create_dir_all(dest.parent().unwrap()).map_err(|e| e.to_string())?;
                fs::write(dest, b"x").map_err(|e| e.to_string())?;
                Ok(0)
            },
        );
        assert!(r.cancelled);
        assert_eq!(r.imported.len(), 1);
    }
}

#[cfg(test)]
mod k2_tests {
    use super::*;
    use cotoroid_save::synthetic::SyntheticSave;
    use cotoroid_save::synthetic_state::SyntheticModuleState;

    fn save_in(parent: &Path, folder: &str, name: &str) -> PathBuf {
        let mut s = SyntheticSave::new("syn_m01aa");
        s.folder_name = folder.to_owned();
        s.info.save_name = Some(name.to_owned());
        SyntheticModuleState::minimal("syn_area", &[(4, 2)])
            .write_save(&s, parent)
            .unwrap()
    }

    #[test]
    fn k2_cloudsaves_are_listed_one_folder_per_steam_account() {
        let t = tempfile::tempdir().unwrap();
        let game = t.path().join("game");
        save_in(&game.join("saves"), "000001 - Game1", "Local");
        save_in(
            &game.join("CloudSaves").join("76561190000000002"),
            "000002 - Game2",
            "Cloud B",
        );
        save_in(
            &game.join("CloudSaves").join("76561190000000001"),
            "000003 - Game3",
            "Cloud A",
        );
        let out = t.path().join("own");

        let k2 = list_saves_for(GameId::K2, &game, None, &out);
        assert_eq!(k2.folders.len(), 3);
        assert_eq!(k2.folders[0].source, FolderSource::GameFolder);
        assert!(
            k2.folders[1..]
                .iter()
                .all(|f| f.source == FolderSource::CloudSaves && f.exists)
        );
        assert!(k2.folders[1].path.ends_with("76561190000000001"));
        assert_eq!(k2.saves.len(), 3);
        assert!(
            k2.saves
                .iter()
                .all(|s| s.import_name.starts_with("KotOR II "))
        );
        assert!(k2.saves.iter().any(|s| s.name == "Cloud A"));

        // KotOR I looks only at `saves` and never at `cloudsaves`.
        let k1 = list_saves(&game, None, &out);
        assert_eq!(k1.folders.len(), 1);
        assert_eq!(k1.saves.len(), 1);
        assert!(k1.saves[0].import_name.starts_with("KotOR 0"));
    }

    #[test]
    fn import_names_carry_the_game() {
        assert_eq!(import_name(Some(3), "A"), "KotOR 000003 A");
        assert_eq!(import_name_for(GameId::K1, Some(3), "A"), "KotOR 000003 A");
        assert_eq!(
            import_name_for(GameId::K2, Some(3), "A"),
            "KotOR II 000003 A"
        );
        assert_eq!(import_name_for(GameId::K2, None, "A"), "KotOR II A");
        assert_eq!(FolderSource::CloudSaves.as_str(), "cloud_saves");
    }
}
