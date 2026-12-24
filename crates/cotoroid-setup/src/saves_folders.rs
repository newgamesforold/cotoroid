// SPDX-License-Identifier: GPL-3.0-or-later
//! One saves folder per game, `Saved Games\Cotoroid\k1` and `\k2` (ADR-0064
//! amendment 7), and the move there from the older layout, where KotOR I's
//! saves were straight in `Saved Games\Cotoroid`.

use std::fs;
use std::path::{Path, PathBuf};

use cotoroid_resources::config::LocalPaths;

use crate::layout::ShippedLayout;
use crate::stored::{StoredError, write_paths_file};

/// Moves KotOR I saves kept straight in the saves folder to its `k1` folder
/// and points `paths.toml` there. KotOR II's folder is where it always was.
/// Returns how many files moved.
///
/// Does nothing once `paths.toml` names another folder: the new one, or one
/// the player chose. Only save files move (`.cotsav` and the records beside
/// them). When one cannot be moved, those already moved go back and the
/// configuration keeps the old folder, so the game still lists every save.
/// Stopped half way (a power cut), the next call goes on.
///
/// # Errors
///
/// [`StoredError`] when a save cannot be moved, its name is taken in the new
/// folder (nothing is overwritten), or `paths.toml` cannot be written.
pub fn separate_saves(layout: &ShippedLayout) -> Result<usize, StoredError> {
    let old = layout.saves_parent();
    let new = &layout.saves_dir;
    let paths = fs::read_to_string(layout.paths_file())
        .ok()
        .and_then(|text| LocalPaths::parse(&text).ok());
    let named = paths.as_ref().and_then(|p| p.cotoroid_saves.as_deref());
    if named.is_some_and(|p| Path::new(p) != old) {
        return Ok(0);
    }

    let files = save_files(&old)?;
    let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new();
    let result = move_all(&files, new, &mut moved).and_then(|()| match &paths {
        Some(p) if named.is_some() => {
            let mut p = p.clone();
            fs::create_dir_all(new).map_err(at(new))?;
            p.cotoroid_saves = Some(new.to_string_lossy().into_owned());
            write_paths_file(layout, &p)
        }
        _ => Ok(()),
    });
    if let Err(e) = result {
        for (from, to) in moved.iter().rev() {
            let _ = fs::rename(to, from);
        }
        return Err(e);
    }
    Ok(moved.len())
}

fn at(path: &Path) -> impl FnOnce(std::io::Error) -> StoredError {
    let path = path.to_path_buf();
    move |source| StoredError::Io { path, source }
}

/// The save files straight in `dir`: `<name>.cotsav` and `<name>.cotsav.*`.
fn save_files(dir: &Path) -> Result<Vec<PathBuf>, StoredError> {
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut files = Vec::new();
    for entry in fs::read_dir(dir).map_err(at(dir))? {
        let path = entry.map_err(at(dir))?.path();
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        if path.is_file() && (name.ends_with(".cotsav") || name.contains(".cotsav.")) {
            files.push(path);
        }
    }
    files.sort();
    Ok(files)
}

fn move_all(
    files: &[PathBuf],
    to: &Path,
    moved: &mut Vec<(PathBuf, PathBuf)>,
) -> Result<(), StoredError> {
    if files.is_empty() {
        return Ok(());
    }
    fs::create_dir_all(to).map_err(at(to))?;
    for path in files {
        let Some(name) = path.file_name() else {
            continue;
        };
        let dest = to.join(name);
        if fs::symlink_metadata(&dest).is_ok() {
            return Err(at(&dest)(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                "a save of this name is already here",
            )));
        }
        fs::rename(path, &dest).map_err(at(path))?;
        moved.push((path.clone(), dest));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_resources::GameId;

    const FILES: [&str; 3] = ["one.cotsav", "one.cotsav.seam", "Two.COTSAV"];

    fn old_layout(t: &Path) -> ShippedLayout {
        let l = ShippedLayout::under(t);
        let k2 = l.for_game(GameId::K2).saves_dir;
        fs::create_dir_all(&k2).unwrap();
        fs::write(k2.join("other.cotsav"), "k2").unwrap();
        for f in FILES {
            fs::write(l.saves_parent().join(f), f).unwrap();
        }
        fs::write(l.saves_parent().join("notes.txt"), "mine").unwrap();
        write_config(&l, &l.saves_parent());
        l
    }

    fn write_config(l: &ShippedLayout, saves: &Path) {
        fs::create_dir_all(&l.config_dir).unwrap();
        let paths = LocalPaths {
            cotoroid_saves: Some(saves.to_string_lossy().into_owned()),
            ..LocalPaths::default()
        };
        write_paths_file(l, &paths).unwrap();
    }

    fn configured(l: &ShippedLayout) -> PathBuf {
        let text = fs::read_to_string(l.paths_file()).unwrap();
        PathBuf::from(LocalPaths::parse(&text).unwrap().cotoroid_saves.unwrap())
    }

    #[test]
    fn older_saves_move_to_k1_and_the_configuration_follows() {
        let t = tempfile::tempdir().unwrap();
        let l = old_layout(t.path());
        assert_eq!(separate_saves(&l).unwrap(), 3);
        for f in FILES {
            assert_eq!(fs::read(l.saves_dir.join(f)).unwrap(), f.as_bytes());
            assert!(!l.saves_parent().join(f).exists());
        }
        assert!(l.saves_parent().join("notes.txt").is_file());
        let k2 = l.for_game(GameId::K2).saves_dir;
        assert_eq!(fs::read(k2.join("other.cotsav")).unwrap(), b"k2");
        assert_eq!(configured(&l), l.saves_dir);
        // Afterwards a file put straight in the folder is nobody's and stays.
        fs::write(l.saves_parent().join("stray.cotsav"), "").unwrap();
        assert_eq!(separate_saves(&l).unwrap(), 0);
        assert!(l.saves_parent().join("stray.cotsav").is_file());
    }

    #[test]
    fn a_failed_move_puts_every_save_back_and_keeps_the_old_folder() {
        let t = tempfile::tempdir().unwrap();
        let l = old_layout(t.path());
        fs::create_dir_all(&l.saves_dir).unwrap();
        fs::write(l.saves_dir.join("one.cotsav.seam"), "another").unwrap();
        assert!(separate_saves(&l).is_err());
        for f in FILES {
            assert!(l.saves_parent().join(f).is_file(), "{f}");
        }
        assert_eq!(
            fs::read(l.saves_dir.join("one.cotsav.seam")).unwrap(),
            b"another"
        );
        assert_eq!(configured(&l), l.saves_parent());
        fs::remove_file(l.saves_dir.join("one.cotsav.seam")).unwrap();
        assert_eq!(separate_saves(&l).unwrap(), 3);
    }

    #[test]
    fn an_interrupted_move_goes_on() {
        let t = tempfile::tempdir().unwrap();
        let l = old_layout(t.path());
        fs::create_dir_all(&l.saves_dir).unwrap();
        fs::rename(l.saves_parent().join(FILES[0]), l.saves_dir.join(FILES[0])).unwrap();
        assert_eq!(separate_saves(&l).unwrap(), 2);
        assert!(FILES.iter().all(|f| l.saves_dir.join(f).is_file()));
    }

    #[test]
    fn saves_kept_by_an_uninstall_move_and_a_chosen_folder_stays() {
        let t = tempfile::tempdir().unwrap();
        let l = old_layout(t.path());
        // The player chose another folder: nothing moves.
        let elsewhere = t.path().join("my saves");
        write_config(&l, &elsewhere);
        assert_eq!(separate_saves(&l).unwrap(), 0);
        assert_eq!(configured(&l), elsewhere);
        // Uninstalled with the saves kept, then installed again: no
        // configuration, and none is written here.
        fs::remove_file(l.paths_file()).unwrap();
        assert_eq!(separate_saves(&l).unwrap(), 3);
        assert!(!l.paths_file().exists());
        // A new install makes no folders.
        let empty = ShippedLayout::under(&t.path().join("new"));
        assert_eq!(separate_saves(&empty).unwrap(), 0);
        assert!(!empty.saves_parent().exists());
    }
}
