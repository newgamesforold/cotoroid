// SPDX-License-Identifier: GPL-3.0-or-later

//! Finding save folders below a root.
//!
//! A directory is a save folder if it holds a regular file called (ASCII
//! case-insensitively) `savenfo.res`, `GLOBALVARS.res`, `PARTYTABLE.res` or
//! `SAVEGAME.sav`. Save folders are not entered. Symlinks are never followed.
//! The search is breadth-first, at most [`MAX_DISCOVERY_DEPTH`] directory
//! levels below the root, and bounded in directories visited, entries read
//! per directory and saves found; whatever hits a bound is reported in
//! [`Discovery::notes`].

use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};

use crate::error::{FileKind, SaveError};
use crate::limits::{
    MAX_DISCOVERY_DEPTH, MAX_DISCOVERY_DIRS, MAX_DISCOVERY_ENTRIES_PER_DIR, MAX_SAVES_PER_ROOT,
};

/// The result of [`discover_saves`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Discovery {
    /// Save folders, sorted by path.
    pub saves: Vec<PathBuf>,
    /// Bounds that were hit and entries that were skipped.
    pub notes: Vec<String>,
}

/// Find the save folders at or below `root`.
///
/// # Errors
///
/// [`SaveError::NotADirectory`] if `root` is not a directory;
/// [`SaveError::Io`] if it cannot be listed. Unreadable sub-directories are
/// skipped with a note.
pub fn discover_saves(root: &Path) -> Result<Discovery, SaveError> {
    let meta = fs::metadata(root).map_err(|e| SaveError::io("scan root", &e))?;
    if !meta.is_dir() {
        return Err(SaveError::NotADirectory);
    }
    let mut out = Discovery::default();
    let mut queue: VecDeque<(PathBuf, usize)> = VecDeque::new();
    queue.push_back((root.to_path_buf(), 0));
    let mut visited = 0usize;
    let mut skipped_links = 0usize;
    while let Some((dir, depth)) = queue.pop_front() {
        visited += 1;
        if visited > MAX_DISCOVERY_DIRS {
            out.notes
                .push(format!("stopped after {MAX_DISCOVERY_DIRS} directories"));
            break;
        }
        let rd = match fs::read_dir(&dir) {
            Ok(rd) => rd,
            Err(e) if depth > 0 => {
                out.notes
                    .push(format!("skipped an unreadable directory ({:?})", e.kind()));
                continue;
            }
            Err(e) => return Err(SaveError::io("scan root", &e)),
        };
        let mut is_save = false;
        let mut subdirs: Vec<PathBuf> = Vec::new();
        let mut read = 0usize;
        for entry in rd {
            let Ok(entry) = entry else { continue };
            read += 1;
            if read > MAX_DISCOVERY_ENTRIES_PER_DIR {
                out.notes.push(format!(
                    "a directory has more than {MAX_DISCOVERY_ENTRIES_PER_DIR} entries; the rest were not read"
                ));
                break;
            }
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_symlink() {
                skipped_links += 1;
            } else if ft.is_dir() {
                subdirs.push(entry.path());
            } else if ft.is_file() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if FileKind::from_file_name(&name).is_some_and(FileKind::is_required) {
                    is_save = true;
                }
            }
        }
        if is_save {
            if out.saves.len() >= MAX_SAVES_PER_ROOT {
                out.notes.push(format!(
                    "more than {MAX_SAVES_PER_ROOT} save folders; the rest were skipped"
                ));
                break;
            }
            out.saves.push(dir);
        } else if depth < MAX_DISCOVERY_DEPTH {
            subdirs.sort();
            for d in subdirs {
                queue.push_back((d, depth + 1));
            }
        } else if !subdirs.is_empty() {
            out.notes.push(format!(
                "directories deeper than {MAX_DISCOVERY_DEPTH} levels were not searched"
            ));
        }
    }
    if skipped_links > 0 {
        out.notes
            .push(format!("{skipped_links} symlinks were not followed"));
    }
    out.notes.sort();
    out.notes.dedup();
    out.saves.sort();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(p: &Path) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, b"x").unwrap();
    }

    #[test]
    fn finds_saves_at_any_allowed_depth_and_does_not_enter_them() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        touch(&r.join("a/000001 - AUTOSAVE/SAVENFO.RES"));
        touch(&r.join("a/b/000002 - Game1/SAVEGAME.sav"));
        touch(&r.join("000003 - Game2/GLOBALVARS.res"));
        touch(&r.join("a/readme.txt"));
        touch(&r.join("a/000001 - AUTOSAVE/inner/savenfo.res"));
        fs::create_dir_all(r.join("empty")).unwrap();
        // Only unrelated files: not a save.
        touch(&r.join("notasave/Screen.tga"));
        let found = discover_saves(r).unwrap();
        let names: Vec<String> = found
            .saves
            .iter()
            .map(|p| {
                p.strip_prefix(r)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        assert_eq!(
            names,
            vec![
                "000003 - Game2",
                "a/000001 - AUTOSAVE",
                "a/b/000002 - Game1"
            ]
        );
    }

    #[test]
    fn depth_is_bounded() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        // MAX_DISCOVERY_DEPTH levels below the root is found, one more is not.
        let chain = |n: usize| {
            (0..n)
                .map(|i| format!("d{i}"))
                .collect::<Vec<_>>()
                .join("/")
        };
        touch(&r.join(chain(MAX_DISCOVERY_DEPTH)).join("savenfo.res"));
        touch(
            &r.join("x")
                .join(chain(MAX_DISCOVERY_DEPTH))
                .join("savenfo.res"),
        );
        let found = discover_saves(r).unwrap();
        assert_eq!(found.saves.len(), 1);
        assert!(found.saves[0].ends_with(format!("d{}", MAX_DISCOVERY_DEPTH - 1)));
        assert!(found.notes.iter().any(|n| n.contains("deeper")));
    }

    #[test]
    fn root_may_be_a_save_and_non_directories_are_errors() {
        let d = tempfile::tempdir().unwrap();
        touch(&d.path().join("savenfo.res"));
        assert_eq!(
            discover_saves(d.path()).unwrap().saves,
            vec![d.path().to_path_buf()]
        );
        assert!(matches!(
            discover_saves(&d.path().join("savenfo.res")),
            Err(SaveError::NotADirectory)
        ));
        assert!(matches!(
            discover_saves(&d.path().join("missing")),
            Err(SaveError::Io { .. })
        ));
    }
}
