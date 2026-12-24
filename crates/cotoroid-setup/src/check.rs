// SPDX-License-Identifier: GPL-3.0-or-later
//! Is this folder a KotOR I (or KotOR II) install? (`specs/installer.md` section 3.2)
//!
//! Needs `chitin.key`, every BIF it names, `dialog.tlk` and a `modules` folder
//! with at least one `.rim` or `.mod`. All names match ignoring case. Reads
//! `chitin.key` only; writes nothing.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use cotoroid_formats::key::KeyFile;
use thiserror::Error;

use crate::fsutil::{child_ci, path_ci};
use cotoroid_resources::GameId;

use crate::ids;

/// Largest `chitin.key` read (the original is about 1.5 MB).
const MAX_KEY_BYTES: u64 = 64 * 1024 * 1024;

/// A folder that is not a usable install; each variant names the file.
#[derive(Debug, Error)]
pub enum CheckError {
    /// The folder does not exist or is not a directory.
    #[error("{} is not a folder", .0.display())]
    NotAFolder(PathBuf),
    /// A required file or folder is missing.
    #[error("missing {name}")]
    Missing {
        /// The missing file or folder as the check names it.
        name: String,
    },
    /// `chitin.key` names a BIF that is not there.
    #[error("missing {name} (named by chitin.key)")]
    MissingBif {
        /// The BIF path as `chitin.key` spells it.
        name: String,
    },
    /// `modules` has no `.rim` or `.mod`.
    #[error("modules has no .rim or .mod file")]
    NoModules,
    /// `chitin.key` could not be read or parsed.
    #[error("chitin.key is unreadable: {0}")]
    BadKey(String),
}

/// What the check found.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct InstallCheck {
    /// The game root as checked.
    pub root: PathBuf,
    /// `chitin.key` as spelled on disk.
    pub chitin_key: PathBuf,
    /// Every BIF it names, as found on disk.
    pub bifs: Vec<PathBuf>,
    /// `dialog.tlk` as spelled on disk.
    pub dialog_tlk: PathBuf,
    /// The `modules` folder.
    pub modules_dir: PathBuf,
    /// Number of `.rim`/`.mod` files in `modules`.
    pub module_count: usize,
    /// Optional folders present: lowercase name to the path on disk. Names are
    /// those of [`ids::OPTIONAL_FOLDERS`].
    pub optional_folders: BTreeMap<String, PathBuf>,
    /// Whether the game's executable (`swkotor.exe`, or `swkotor2.exe` for
    /// KotOR II) exists (never read).
    pub has_executable: bool,
}

impl InstallCheck {
    /// Whether the optional folder (lowercase name) is present.
    #[must_use]
    pub fn has_folder(&self, name: &str) -> bool {
        self.optional_folders.contains_key(name)
    }
}

/// Checks `root` as a KotOR I install.
///
/// # Errors
///
/// [`CheckError`] naming the first missing piece.
pub fn check_install(root: &Path) -> Result<InstallCheck, CheckError> {
    check_install_for(GameId::K1, root)
}

/// Checks `root` as an install of `game`: the same required files for both
/// games, the optional folders and the executable of `game`.
///
/// # Errors
///
/// [`CheckError`] naming the first missing piece.
pub fn check_install_for(game: GameId, root: &Path) -> Result<InstallCheck, CheckError> {
    if !root.is_dir() {
        return Err(CheckError::NotAFolder(root.to_path_buf()));
    }
    let chitin_key = child_ci(root, "chitin.key")
        .filter(|p| p.is_file())
        .ok_or_else(|| CheckError::Missing {
            name: "chitin.key".into(),
        })?;
    let key = read_key(&chitin_key)?;
    let mut bifs = Vec::with_capacity(key.bifs.len());
    for bif in &key.bifs {
        let name = bif.normalized_name();
        match path_ci(root, &name).filter(|p| p.is_file()) {
            Some(p) => bifs.push(p),
            None => {
                return Err(CheckError::MissingBif {
                    name: bif.name.clone(),
                });
            }
        }
    }
    let dialog_tlk = child_ci(root, "dialog.tlk")
        .filter(|p| p.is_file())
        .ok_or_else(|| CheckError::Missing {
            name: "dialog.tlk".into(),
        })?;
    let modules_dir = child_ci(root, "modules")
        .filter(|p| p.is_dir())
        .ok_or_else(|| CheckError::Missing {
            name: "modules".into(),
        })?;
    let module_count = count_modules(&modules_dir);
    if module_count == 0 {
        return Err(CheckError::NoModules);
    }
    let mut optional_folders = BTreeMap::new();
    for name in ids::ids(game).optional_folders {
        if let Some(p) = child_ci(root, name).filter(|p| p.is_dir()) {
            optional_folders.insert((*name).to_string(), p);
        }
    }
    let has_executable = child_ci(root, ids::ids(game).exe).is_some_and(|p| p.is_file());
    Ok(InstallCheck {
        root: root.to_path_buf(),
        chitin_key,
        bifs,
        dialog_tlk,
        modules_dir,
        module_count,
        optional_folders,
        has_executable,
    })
}

fn read_key(path: &Path) -> Result<KeyFile, CheckError> {
    let len = fs::metadata(path)
        .map_err(|e| CheckError::BadKey(e.to_string()))?
        .len();
    if len > MAX_KEY_BYTES {
        return Err(CheckError::BadKey(format!("{len} bytes is too large")));
    }
    let data = fs::read(path).map_err(|e| CheckError::BadKey(e.to_string()))?;
    KeyFile::parse(&data).map_err(|e| CheckError::BadKey(e.to_string()))
}

fn count_modules(dir: &Path) -> usize {
    let Ok(read) = fs::read_dir(dir) else {
        return 0;
    };
    read.flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter(|e| {
            let name = e.file_name().to_string_lossy().to_lowercase();
            name.ends_with(".rim") || name.ends_with(".mod")
        })
        .count()
}

/// The game a folder is an install of, from the executable it holds:
/// `swkotor.exe` is KotOR I and `swkotor2.exe` KotOR II. A folder with neither
/// is KotOR II when it is laid out as that game ([`is_kotor_ii`]: its native
/// Linux build). `None` when nothing tells, or it holds both executables: then
/// the caller has to name the game.
#[must_use]
pub fn game_of_folder(root: &Path) -> Option<GameId> {
    let mut found = GameId::ALL.into_iter().filter(|g| has_exe(root, *g));
    let Some(first) = found.next() else {
        return is_kotor_ii(root).then_some(GameId::K2);
    };
    found.next().is_none().then_some(first)
}

fn has_exe(root: &Path, game: GameId) -> bool {
    child_ci(root, ids::ids(game).exe).is_some_and(|p| p.is_file())
}

/// Whether `root` holds KotOR II's files and not KotOR I's: `chitin.key` and
/// the other required files are named alike in both games. `swkotor2.exe` tells;
/// without either game's program (Steam's native Linux build has none), the
/// voice folder only KotOR II has, or the folder that build keeps its files in.
#[must_use]
pub fn is_kotor_ii(root: &Path) -> bool {
    if has_exe(root, GameId::K2) {
        return true;
    }
    if has_exe(root, GameId::K1) {
        return false;
    }
    child_ci(root, GameId::K2.traits().voice_dir).is_some_and(|p| p.is_dir())
        || root
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case(ids::STEAM_ASSETS))
}

/// Where the files of the install of `game` at `root` are: `root` itself, or
/// the folder inside it that holds them ([`ids::GameIds::asset_folders`]) when
/// `root` has no `chitin.key`.
#[must_use]
pub fn content_root(game: GameId, root: &Path) -> PathBuf {
    let has_key = |dir: &Path| child_ci(dir, "chitin.key").is_some_and(|p| p.is_file());
    if !has_key(root) {
        for name in ids::ids(game).asset_folders {
            if let Some(inner) = child_ci(root, name).filter(|p| has_key(p)) {
                return inner;
            }
        }
    }
    root.to_path_buf()
}

/// For the folder picker: the game root for a folder the player picked, which
/// may be the root or any folder inside it. Walks up to the nearest folder
/// holding `swkotor.exe` or `chitin.key`.
#[must_use]
pub fn resolve_picked(picked: &Path) -> Option<PathBuf> {
    resolve_picked_for(GameId::K1, picked)
}

/// [`resolve_picked`] for `game`: the marker is that game's executable or
/// `chitin.key`, in the folder or where [`content_root`] finds it.
#[must_use]
pub fn resolve_picked_for(game: GameId, picked: &Path) -> Option<PathBuf> {
    let exe = ids::ids(game).exe;
    picked.ancestors().find_map(|dir| {
        if !dir.is_dir() {
            return None;
        }
        let has = |n| child_ci(dir, n).is_some_and(|p| p.is_file());
        if has(exe) || has("chitin.key") {
            return Some(dir.to_path_buf());
        }
        let inner = content_root(game, dir);
        (inner != dir).then_some(inner)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{Spec, make_install};

    #[test]
    fn a_folder_is_the_game_whose_executable_it_holds() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(game_of_folder(dir.path()), None);
        fs::write(dir.path().join("SWKOTOR2.EXE"), b"x").unwrap();
        assert_eq!(game_of_folder(dir.path()), Some(GameId::K2));
        fs::write(dir.path().join("swkotor.exe"), b"x").unwrap();
        assert_eq!(
            game_of_folder(dir.path()),
            None,
            "both executables: ambiguous"
        );
        fs::remove_file(dir.path().join("SWKOTOR2.EXE")).unwrap();
        assert_eq!(game_of_folder(dir.path()), Some(GameId::K1));
    }

    #[test]
    fn a_folder_named_like_an_executable_is_not_one() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("swkotor2.exe")).unwrap();
        assert_eq!(game_of_folder(dir.path()), None);
    }

    #[test]
    fn a_complete_install_passes_and_lists_optional_folders() {
        let dir = tempfile::tempdir().unwrap();
        make_install(dir.path(), &Spec::default());
        fs::create_dir(dir.path().join("Override")).unwrap();
        fs::create_dir(dir.path().join("movies")).unwrap();
        let c = check_install(dir.path()).unwrap();
        assert_eq!(c.bifs.len(), 2);
        assert_eq!(c.module_count, 1);
        assert!(c.has_executable);
        assert!(c.has_folder("override") && c.has_folder("movies"));
        assert!(!c.has_folder("lips"));
    }

    #[test]
    fn a_patched_or_replaced_executable_never_invalidates_the_install() {
        // widescreen and 4 GB patched executables keep the
        // install valid; the check never reads or hashes `swkotor.exe`.
        let dir = tempfile::tempdir().unwrap();
        make_install(dir.path(), &Spec::default());
        fs::write(dir.path().join("swkotor.exe"), b"patched-widescreen-laa").unwrap();
        let c = check_install(dir.path()).unwrap();
        assert!(c.has_executable);
    }

    #[test]
    fn names_match_ignoring_case() {
        let dir = tempfile::tempdir().unwrap();
        make_install(
            dir.path(),
            &Spec {
                upper_case: true,
                ..Spec::default()
            },
        );
        assert!(check_install(dir.path()).is_ok());
    }

    #[test]
    fn missing_chitin_key_is_named() {
        let dir = tempfile::tempdir().unwrap();
        make_install(dir.path(), &Spec::default());
        fs::remove_file(dir.path().join("chitin.key")).unwrap();
        let e = check_install(dir.path()).unwrap_err();
        assert!(matches!(&e, CheckError::Missing { name } if name == "chitin.key"));
        assert!(e.to_string().contains("chitin.key"));
    }

    #[test]
    fn missing_bif_is_named() {
        let dir = tempfile::tempdir().unwrap();
        make_install(dir.path(), &Spec::default());
        fs::remove_file(dir.path().join("data").join("models.bif")).unwrap();
        let e = check_install(dir.path()).unwrap_err();
        assert!(matches!(&e, CheckError::MissingBif { name } if name.contains("models.bif")));
    }

    #[test]
    fn missing_tlk_modules_and_empty_modules() {
        let dir = tempfile::tempdir().unwrap();
        make_install(dir.path(), &Spec::default());
        fs::remove_file(dir.path().join("modules").join("a.rim")).unwrap();
        assert!(matches!(
            check_install(dir.path()),
            Err(CheckError::NoModules)
        ));
        fs::remove_dir(dir.path().join("modules")).unwrap();
        assert!(matches!(
            check_install(dir.path()),
            Err(CheckError::Missing { name }) if name == "modules"
        ));
        fs::remove_file(dir.path().join("dialog.tlk")).unwrap();
        assert!(matches!(
            check_install(dir.path()),
            Err(CheckError::Missing { name }) if name == "dialog.tlk"
        ));
    }

    #[test]
    fn a_garbage_key_is_an_error_not_a_panic() {
        let dir = tempfile::tempdir().unwrap();
        make_install(dir.path(), &Spec::default());
        fs::write(dir.path().join("chitin.key"), b"not a key").unwrap();
        assert!(matches!(
            check_install(dir.path()),
            Err(CheckError::BadKey(_))
        ));
        assert!(matches!(
            check_install(&dir.path().join("nope")),
            Err(CheckError::NotAFolder(_))
        ));
    }

    #[test]
    fn picked_folder_inside_the_game_resolves_to_the_root() {
        let dir = tempfile::tempdir().unwrap();
        make_install(dir.path(), &Spec::default());
        let inner = dir.path().join("modules");
        assert_eq!(resolve_picked(&inner).as_deref(), Some(dir.path()));
        assert_eq!(resolve_picked(dir.path()).as_deref(), Some(dir.path()));
        let other = tempfile::tempdir().unwrap();
        // A temp folder outside any install has no marker above it, unless the
        // machine's temp tree is itself inside one.
        if resolve_picked(other.path()).is_some() {
            return;
        }
        assert_eq!(resolve_picked(other.path()), None);
    }
}

#[cfg(test)]
mod k2_tests {
    use super::*;
    use crate::testutil::{Spec, make_install, make_k2_install};

    #[test]
    fn a_k2_tree_passes_as_k2_with_its_executable_and_voice_folder() {
        let dir = tempfile::tempdir().unwrap();
        make_k2_install(dir.path(), &Spec::default());
        fs::create_dir(dir.path().join("streamvoice")).unwrap();
        let c = check_install_for(GameId::K2, dir.path()).unwrap();
        assert!(c.has_executable);
        assert!(c.has_folder("streamvoice"));
        // As KotOR I the same tree has no swkotor.exe, but the required files
        // are the same, so it still passes the check.
        let k1 = check_install(dir.path()).unwrap();
        assert!(!k1.has_executable);
        assert!(!k1.has_folder("streamvoice"));
    }

    #[test]
    fn the_native_linux_build_is_found_inside_its_folder_and_told_from_kotor_i() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join("Knights of the Old Republic II");
        // Any spelling; a file system that ignores case answers as it was asked.
        let assets = game.join(if cfg!(windows) {
            "steamassets"
        } else {
            "SteamAssets"
        });
        make_k2_install(&assets, &Spec::default());
        fs::remove_file(assets.join("swkotor2.exe")).unwrap();
        fs::create_dir_all(game.join("lib")).unwrap();
        assert_eq!(content_root(GameId::K2, &game), assets);
        assert_eq!(content_root(GameId::K2, &assets), assets);
        // KotOR I has no such folder: the install's own folder stays.
        assert_eq!(content_root(GameId::K1, &game), game);
        for picked in [&game, &assets, &game.join("lib"), &assets.join("modules")] {
            assert_eq!(
                resolve_picked_for(GameId::K2, picked).as_deref(),
                Some(assets.as_path()),
                "{}",
                picked.display()
            );
        }
        assert!(is_kotor_ii(&assets));
        assert_eq!(game_of_folder(&assets), Some(GameId::K2));
        // The voice folder alone tells too, when the files were copied elsewhere.
        let copy = dir.path().join("copy");
        make_k2_install(&copy, &Spec::default());
        fs::remove_file(copy.join("swkotor2.exe")).unwrap();
        assert!(!is_kotor_ii(&copy));
        fs::create_dir(copy.join("StreamVoice")).unwrap();
        assert!(is_kotor_ii(&copy));
        // KotOR I's program settles it.
        fs::write(copy.join("swkotor.exe"), b"exe").unwrap();
        assert!(!is_kotor_ii(&copy));
        assert_eq!(game_of_folder(&copy), Some(GameId::K1));
    }

    #[test]
    fn a_k1_tree_has_no_k2_executable_and_a_missing_key_is_named_for_both() {
        let dir = tempfile::tempdir().unwrap();
        make_install(dir.path(), &Spec::default());
        assert!(
            !check_install_for(GameId::K2, dir.path())
                .unwrap()
                .has_executable
        );
        fs::remove_file(dir.path().join("chitin.key")).unwrap();
        for game in GameId::ALL {
            assert!(matches!(
                check_install_for(game, dir.path()),
                Err(CheckError::Missing { name }) if name == "chitin.key"
            ));
        }
    }

    #[test]
    fn picking_inside_a_k2_install_resolves_to_its_root() {
        let dir = tempfile::tempdir().unwrap();
        make_k2_install(dir.path(), &Spec::default());
        fs::remove_file(dir.path().join("chitin.key")).unwrap();
        let inner = dir.path().join("modules");
        // swkotor2.exe alone marks a KotOR II root; KotOR I's marker is absent.
        assert_eq!(
            resolve_picked_for(GameId::K2, &inner).as_deref(),
            Some(dir.path())
        );
        if resolve_picked(dir.path().parent().unwrap()).is_none() {
            assert_eq!(resolve_picked(&inner), None);
        }
    }
}
