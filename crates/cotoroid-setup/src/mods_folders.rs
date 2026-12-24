// SPDX-License-Identifier: GPL-3.0-or-later
//! One mods folder per game, `mods/k1` and `mods/k2` (ADR-0064 amendment 6),
//! and the move there from the older layout: KotOR I's mods straight in
//! `mods`, KotOR II's in `k2/mods`.

use std::fs;
use std::path::{Path, PathBuf};

use cotoroid_mods::list::ModList;
use cotoroid_resources::GameId;
use cotoroid_resources::config::LocalPaths;

use crate::layout::ShippedLayout;
use crate::stored::{StoredError, write_paths_file};

/// Moves mods kept in the older layout to the per-game folders and points the
/// mod lists and `paths.toml` at them. Does nothing when there is nothing to
/// move. A folder the player chose elsewhere is left alone. Interrupted, it
/// goes on at the next call: the files already moved are in place and the
/// configuration still names the old folder.
///
/// # Errors
///
/// [`StoredError`] when a mod cannot be moved, its name is taken in the new
/// folder (nothing is overwritten), or a list or `paths.toml` cannot be
/// written.
pub fn separate_mods(layout: &ShippedLayout) -> Result<(), StoredError> {
    let paths = fs::read_to_string(layout.paths_file())
        .ok()
        .and_then(|text| LocalPaths::parse(&text).ok());
    let old_k1 = layout.mods_parent();
    let old_k2 = layout.data_root.join(GameId::K2.as_str()).join("mods");
    let new_k1 = layout.mods_root.clone();
    let new_k2 = layout.for_game(GameId::K2).mods_root;

    // Once `mods/k1` exists and is the configured folder, a file put straight
    // in `mods` is not known to be KotOR I's, so it stays where it is.
    let names_old = |p: &LocalPaths| p.mods_root.as_deref().map(Path::new) == Some(&*old_k1);
    let flat = !new_k1.is_dir() || paths.as_ref().is_some_and(names_old);
    if flat {
        move_entries(&old_k1, &new_k1, &[&new_k1, &new_k2])?;
    }
    move_entries(&old_k2, &new_k2, &[])?;
    // Only when empty.
    let _ = fs::remove_dir(&old_k2);
    let _ = fs::remove_dir(layout.data_root.join(GameId::K2.as_str()));

    for (game, old, new) in [
        (GameId::K1, &old_k1, &new_k1),
        (GameId::K2, &old_k2, &new_k2),
    ] {
        let file = layout.mod_list_file_for(game);
        if !file.is_file() {
            continue;
        }
        let list_err = |e: cotoroid_mods::list::ListError| StoredError::Io {
            path: file.clone(),
            source: std::io::Error::other(e.to_string()),
        };
        let mut list = ModList::load(&file).map_err(list_err)?;
        if list.mods_root.as_ref() == Some(old) {
            list.mods_root = Some(new.clone());
            list.save(&file).map_err(list_err)?;
        }
    }
    if let Some(mut paths) = paths {
        let before = paths.clone();
        repoint(&mut paths.mods_root, &old_k1, &new_k1);
        if let Some(k2) = &mut paths.k2 {
            repoint(&mut k2.mods_root, &old_k2, &new_k2);
        }
        if paths != before {
            write_paths_file(layout, &paths)?;
        }
    }
    Ok(())
}

fn repoint(value: &mut Option<String>, old: &Path, new: &Path) {
    if value.as_deref().map(Path::new) == Some(old) {
        *value = Some(new.to_string_lossy().into_owned());
    }
}

/// Moves everything in `from` except `keep` into `to`, on the same volume.
fn move_entries(from: &Path, to: &Path, keep: &[&Path]) -> Result<(), StoredError> {
    let at = |path: &Path| {
        let path = path.to_path_buf();
        move |source| StoredError::Io { path, source }
    };
    if !from.is_dir() {
        return Ok(());
    }
    let mut entries: Vec<PathBuf> = Vec::new();
    for entry in fs::read_dir(from).map_err(at(from))? {
        let path = entry.map_err(at(from))?.path();
        if !keep.contains(&&*path) {
            entries.push(path);
        }
    }
    entries.sort();
    if entries.is_empty() {
        return Ok(());
    }
    fs::create_dir_all(to).map_err(at(to))?;
    for path in entries {
        let Some(name) = path.file_name() else {
            continue;
        };
        let dest = to.join(name);
        if fs::symlink_metadata(&dest).is_ok() {
            return Err(at(&dest)(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                "a mod of this name is already here",
            )));
        }
        fs::rename(&path, &dest).map_err(at(&path))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_resources::config::K2LocalPaths;

    fn old_layout(t: &Path) -> ShippedLayout {
        let l = ShippedLayout::under(t);
        for (dir, file) in [
            (l.mods_parent(), "001 a.zip"),
            (l.data_root.join("k2").join("mods"), "001 b.zip"),
        ] {
            fs::create_dir_all(dir.join("plain")).unwrap();
            fs::write(dir.join(file), file).unwrap();
        }
        fs::create_dir_all(&l.config_dir).unwrap();
        let text = |p: PathBuf| Some(p.to_string_lossy().into_owned());
        let paths = LocalPaths {
            mods_root: text(l.mods_parent()),
            k2: Some(K2LocalPaths {
                mods_root: text(l.data_root.join("k2").join("mods")),
                ..K2LocalPaths::default()
            }),
            ..LocalPaths::default()
        };
        write_paths_file(&l, &paths).unwrap();
        ModList {
            mods_root: Some(l.mods_parent()),
            ..ModList::default()
        }
        .save(&l.mod_list_file())
        .unwrap();
        l
    }

    fn read_paths(l: &ShippedLayout) -> LocalPaths {
        LocalPaths::parse(&fs::read_to_string(l.paths_file()).unwrap()).unwrap()
    }

    #[test]
    fn older_mods_move_to_their_games_folder_and_the_files_follow() {
        let t = tempfile::tempdir().unwrap();
        let l = old_layout(t.path());
        let k2 = l.for_game(GameId::K2).mods_root;
        separate_mods(&l).unwrap();
        assert!(l.mods_root.join("001 a.zip").is_file());
        assert!(l.mods_root.join("plain").is_dir());
        assert!(k2.join("001 b.zip").is_file());
        assert_eq!(fs::read_dir(l.mods_parent()).unwrap().count(), 2);
        assert!(!l.data_root.join("k2").exists());
        let p = read_paths(&l);
        assert_eq!(p.mods_root.as_deref(), l.mods_root.to_str());
        assert_eq!(p.k2.unwrap().mods_root.as_deref(), k2.to_str());
        assert_eq!(
            ModList::load(&l.mod_list_file()).unwrap().mods_root,
            Some(l.mods_root.clone())
        );
        // Afterwards a file straight in `mods` is nobody's and stays.
        fs::write(l.mods_parent().join("stray.zip"), "").unwrap();
        separate_mods(&l).unwrap();
        assert!(l.mods_parent().join("stray.zip").is_file());
    }

    #[test]
    fn an_interrupted_move_goes_on_and_overwrites_nothing() {
        let t = tempfile::tempdir().unwrap();
        let l = old_layout(t.path());
        // One file had moved, then it stopped.
        fs::create_dir_all(&l.mods_root).unwrap();
        fs::rename(l.mods_parent().join("plain"), l.mods_root.join("plain")).unwrap();
        fs::write(l.mods_root.join("001 a.zip"), "another").unwrap();
        assert!(separate_mods(&l).is_err());
        assert_eq!(fs::read(l.mods_root.join("001 a.zip")).unwrap(), b"another");
        fs::remove_file(l.mods_root.join("001 a.zip")).unwrap();
        separate_mods(&l).unwrap();
        assert_eq!(
            fs::read(l.mods_root.join("001 a.zip")).unwrap(),
            b"001 a.zip"
        );
    }

    #[test]
    fn a_folder_chosen_elsewhere_and_a_new_install_are_left_alone() {
        let t = tempfile::tempdir().unwrap();
        let l = ShippedLayout::under(t.path());
        separate_mods(&l).unwrap();
        assert!(!l.data_root.exists());
        fs::create_dir_all(&l.config_dir).unwrap();
        let elsewhere = t.path().join("my mods");
        ModList {
            mods_root: Some(elsewhere.clone()),
            ..ModList::default()
        }
        .save(&l.mod_list_file())
        .unwrap();
        separate_mods(&l).unwrap();
        assert_eq!(
            ModList::load(&l.mod_list_file()).unwrap().mods_root,
            Some(elsewhere)
        );
    }
}
