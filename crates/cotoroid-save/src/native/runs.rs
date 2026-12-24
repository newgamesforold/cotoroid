// SPDX-License-Identifier: GPL-3.0-or-later

//! Runs (ADR-0067): the saves of one playthrough in a folder of their own,
//! one level under a game's Cotoroid saves folder. The folder is the run: its
//! name is the run's name, and nothing else records it. A save straight in
//! the saves folder belongs to no run ("loose": a tool's, or one from before
//! runs).
//!
//! Only folder names, file names and save headers are handled here; which run
//! a game is in is its frontend's business. Headers are untrusted input: a
//! name from one becomes a folder name only through [`folder_name`].

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use super::container::{EXTENSION, NativeHeader};

/// Longest name of a run's folder, in characters (the save names' limit).
pub const MAX_RUN_NAME: usize = 64;
/// The folder of a run whose character has no name.
pub const UNNAMED: &str = "Unnamed";
/// The suffixes of the files that travel with a save.
pub const SIDECAR_SUFFIXES: [&str; 2] = [".seam", ".waits"];

/// Whether `stem` is a name Windows keeps for a device (`con`, `com1`).
#[must_use]
pub fn is_device_name(stem: &str) -> bool {
    let stem = stem.to_ascii_lowercase();
    ["con", "prn", "aux", "nul"].contains(&stem.as_str())
        || ["com", "lpt"].iter().any(|p| {
            stem.strip_prefix(p)
                .is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit())
        })
}

/// The folder name for a run of `character`: its letters, digits, spaces,
/// `-` and `_`, every other character `_`, with room for the number
/// [`free_name`] may add. [`UNNAMED`] when nothing is left to read.
#[must_use]
pub fn folder_name(character: &str) -> String {
    let name: String = character
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .take(MAX_RUN_NAME - 6)
        .collect();
    let name = name.trim();
    if !name.chars().any(|c| c.is_ascii_alphanumeric()) {
        return UNNAMED.to_owned();
    }
    if is_device_name(name) {
        return format!("{name}_");
    }
    name.to_owned()
}

/// The names in `root`, lowercase: a name is taken whatever its case, on
/// every system, so a saves folder can be copied between them.
fn taken(root: &Path) -> BTreeSet<String> {
    fs::read_dir(root)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().to_lowercase())
        .collect()
}

fn free_in(taken: &BTreeSet<String>, base: &str) -> String {
    if !taken.contains(&base.to_lowercase()) {
        return base.to_owned();
    }
    (2_u32..)
        .map(|n| format!("{base} {n}"))
        .find(|name| !taken.contains(&name.to_lowercase()))
        .unwrap_or_else(|| base.to_owned())
}

/// `base`, or `base 2`, `base 3`.. when something in `root` has the name.
#[must_use]
pub fn free_name(root: &Path, base: &str) -> String {
    free_in(&taken(root), base)
}

/// Makes the folder of a new run of `character` in `root` and returns its
/// name. A folder that exists is never taken over.
///
/// # Errors
///
/// The folder cannot be made.
pub fn create(root: &Path, character: &str) -> io::Result<String> {
    fs::create_dir_all(root)?;
    let base = folder_name(character);
    loop {
        let name = free_name(root, &base);
        match fs::create_dir(root.join(&name)) {
            Ok(()) => return Ok(name),
            // Another program made it since the folder was read.
            Err(e)
                if e.kind() == io::ErrorKind::AlreadyExists
                    && taken(root).contains(&name.to_lowercase()) => {}
            Err(e) => return Err(e),
        }
    }
}

/// Splits the listed name of a save into its run and file: `run/file` or a
/// bare `file`. `None` for anything else: a path, more folders, `..`, a
/// drive.
#[must_use]
pub fn split(listed: &str) -> Option<(Option<&str>, &str)> {
    let plain = |s: &str| {
        let mut parts = Path::new(s).components();
        !s.contains([':', '/', '\\'])
            && matches!(parts.next(), Some(Component::Normal(_)))
            && parts.next().is_none()
    };
    let listed = listed.trim();
    match listed.split_once('/') {
        Some((run, file)) if plain(run) && plain(file) => Some((Some(run), file)),
        None if plain(listed) => Some((None, listed)),
        _ => None,
    }
}

/// The listed name of `file` in `run` (empty: loose).
#[must_use]
pub fn join(run: &str, file: &str) -> String {
    if run.is_empty() {
        file.to_owned()
    } else {
        format!("{run}/{file}")
    }
}

/// The run folders of `root`, by name. Links are not followed.
#[must_use]
pub fn folders(root: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(root)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// `path` with `suffix` after its whole name.
#[must_use]
pub fn sidecar(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// Whether `name` is a save or one of the files that travel with one.
#[must_use]
pub fn is_save_file(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let save = |n: &str| n.strip_suffix(EXTENSION).is_some_and(|n| n.ends_with('.'));
    save(&name)
        || SIDECAR_SUFFIXES
            .iter()
            .any(|s| name.strip_suffix(s).is_some_and(save))
}

/// The saves (`.cotsav` files) straight in `dir`, by name.
#[must_use]
pub fn saves_in(dir: &Path) -> Vec<String> {
    let mut files: Vec<String> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| {
            Path::new(n)
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case(EXTENSION))
        })
        .collect();
    files.sort();
    files
}

/// The name of the character a save is of: the header's, else the one the
/// run was started with (its origin). `None`: no name (a tool's run, a default player).
#[must_use]
pub fn character_name(header: &NativeHeader) -> Option<String> {
    header
        .character
        .as_ref()
        .map(|c| c.name.trim().to_owned())
        .filter(|n| !n.is_empty())
        .or_else(|| header.origin.player_name())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native::{SavedCharacter, SavedClass};

    #[test]
    fn a_folder_name_is_safe_whatever_the_character_is_called() {
        assert_eq!(folder_name(" Ana Vel "), "Ana Vel");
        assert_eq!(folder_name("../../Zoë: K'ar"), "______Zo__ K_ar");
        assert_eq!(folder_name(""), UNNAMED);
        assert_eq!(folder_name("..."), UNNAMED);
        assert_eq!(folder_name("Con"), "Con_");
        assert!(folder_name(&"x".repeat(500)).len() <= MAX_RUN_NAME - 6);
    }

    #[test]
    fn two_characters_of_one_name_get_two_runs_whatever_the_case() {
        let t = tempfile::tempdir().unwrap();
        assert_eq!(create(t.path(), "Ana Vel").unwrap(), "Ana Vel");
        assert_eq!(create(t.path(), "ANA VEL").unwrap(), "ANA VEL 2");
        assert_eq!(create(t.path(), "Ana Vel").unwrap(), "Ana Vel 3");
    }

    #[test]
    fn a_listed_name_is_one_file_in_at_most_one_folder() {
        assert_eq!(split("a.cotsav"), Some((None, "a.cotsav")));
        assert_eq!(split("Ana/a.cotsav"), Some((Some("Ana"), "a.cotsav")));
        for bad in [
            "", "/a", "Ana/", "../a", "Ana/..", "Ana/../a", "a/b/c", "C:a", "C:/a", "Ana\\a", "./a",
        ] {
            assert_eq!(split(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_name_comes_from_the_header_else_from_the_origin() {
        let mut h = super::super::container::test_header();
        assert_eq!(character_name(&h), None);
        h.origin = crate::native::RunOrigin::content(Some(
            r#"{"classes":[],"name":{"first":"Ana","last":"Vel"}}"#,
        ))
        .continued();
        assert_eq!(character_name(&h).as_deref(), Some("Ana Vel"));
        h.character = Some(SavedCharacter {
            name: "Bo".into(),
            classes: vec![
                SavedClass { class: 1, level: 3 },
                SavedClass { class: 4, level: 2 },
            ],
        });
        assert_eq!(character_name(&h).as_deref(), Some("Bo"));
        assert_eq!(h.character.unwrap().level(), 5);
    }
}
