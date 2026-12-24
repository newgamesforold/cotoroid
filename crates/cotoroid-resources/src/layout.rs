// SPDX-License-Identifier: GPL-3.0-or-later

//! Game-root layout check. The decision logic is pure over a directory
//! listing; [`list_dir`] is the thin filesystem adapter.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use serde::Serialize;

use crate::game::GameId;

/// Files a game root must contain.
pub const REQUIRED_FILES: &[&str] = &["chitin.key", "dialog.tlk"];

/// Directories a KotOR I game root must contain.
pub const REQUIRED_DIRS: &[&str] = &["data", "modules", "texturepacks", "streamwaves"];

/// Directories a KotOR II game root must contain: KotOR I's with the voice
/// folder `streamvoice` (ADR-0064, [`crate::GameTraits::voice_dir`]).
pub const K2_REQUIRED_DIRS: &[&str] = &["data", "modules", "texturepacks", "streamvoice"];

/// Directories a game root of `game` must contain.
#[must_use]
pub const fn required_dirs(game: GameId) -> &'static [&'static str] {
    match game {
        GameId::K1 => REQUIRED_DIRS,
        GameId::K2 => K2_REQUIRED_DIRS,
    }
}

/// One entry of a directory listing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ListedEntry {
    /// File or directory name (no path), as spelled on disk.
    pub name: String,
    /// Whether it is a directory.
    pub is_dir: bool,
}

impl ListedEntry {
    /// A file entry.
    #[must_use]
    pub fn file(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            is_dir: false,
        }
    }

    /// A directory entry.
    #[must_use]
    pub fn dir(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            is_dir: true,
        }
    }
}

/// Finds an entry by name ignoring case, requiring it to be a directory
/// (`want_dir = true`) or a file (`false`).
#[must_use]
pub fn find_entry_ci<'a>(
    entries: &'a [ListedEntry],
    name: &str,
    want_dir: bool,
) -> Option<&'a ListedEntry> {
    let wanted = name.to_lowercase();
    entries
        .iter()
        .find(|e| e.is_dir == want_dir && e.name.to_lowercase() == wanted)
}

/// Result of [`check_game_root_layout`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct LayoutReport {
    /// Required name (lowercase) -> name as spelled on disk.
    pub present: BTreeMap<String, String>,
    /// Required names that were not found (or had the wrong kind).
    pub missing: Vec<String>,
}

impl LayoutReport {
    /// Whether every required entry is present.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.missing.is_empty()
    }
}

/// Checks a directory listing against the required KotOR I game-root layout,
/// matching names case-insensitively.
#[must_use]
pub fn check_game_root_layout(entries: &[ListedEntry]) -> LayoutReport {
    check_game_root_layout_for(GameId::K1, entries)
}

/// Checks a directory listing against `game`'s required game-root layout,
/// matching names case-insensitively.
#[must_use]
pub fn check_game_root_layout_for(game: GameId, entries: &[ListedEntry]) -> LayoutReport {
    let mut report = LayoutReport::default();
    let required = REQUIRED_FILES
        .iter()
        .map(|n| (*n, false))
        .chain(required_dirs(game).iter().map(|n| (*n, true)));
    for (name, want_dir) in required {
        match find_entry_ci(entries, name, want_dir) {
            Some(entry) => {
                report.present.insert(name.to_owned(), entry.name.clone());
            }
            None => report.missing.push(name.to_owned()),
        }
    }
    report
}

/// Lists a directory (names and kinds only; never opens files). Entries whose
/// names are not valid Unicode are listed lossily. The result is sorted by name.
///
/// # Errors
///
/// Any I/O error from reading the directory.
pub fn list_dir(path: &Path) -> io::Result<Vec<ListedEntry>> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(path)? {
        let entry = entry?;
        let is_dir = entry.file_type()?.is_dir();
        out.push(ListedEntry {
            name: entry.file_name().to_string_lossy().into_owned(),
            is_dir,
        });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full_listing() -> Vec<ListedEntry> {
        vec![
            ListedEntry::file("chitin.key"),
            ListedEntry::file("dialog.tlk"),
            ListedEntry::dir("data"),
            ListedEntry::dir("modules"),
            ListedEntry::dir("texturepacks"),
            ListedEntry::dir("streamwaves"),
        ]
    }

    #[test]
    fn complete_layout_is_valid() {
        let report = check_game_root_layout(&full_listing());
        assert!(report.is_valid(), "{report:?}");
        assert_eq!(report.present.len(), 6);
    }

    #[test]
    fn matching_is_case_insensitive() {
        let listing = vec![
            ListedEntry::file("CHITIN.KEY"),
            ListedEntry::file("Dialog.Tlk"),
            ListedEntry::dir("Data"),
            ListedEntry::dir("MODULES"),
            ListedEntry::dir("TexturePacks"),
            ListedEntry::dir("StreamWaves"),
        ];
        let report = check_game_root_layout(&listing);
        assert!(report.is_valid(), "{report:?}");
        assert_eq!(
            report.present.get("texturepacks").map(String::as_str),
            Some("TexturePacks")
        );
    }

    #[test]
    fn missing_and_wrong_kind_entries_are_reported() {
        let listing = vec![
            ListedEntry::dir("chitin.key"), // wrong kind
            ListedEntry::file("dialog.tlk"),
            ListedEntry::dir("data"),
            ListedEntry::file("modules"), // wrong kind
            ListedEntry::dir("streamwaves"),
        ];
        let report = check_game_root_layout(&listing);
        assert!(!report.is_valid());
        assert_eq!(
            report.missing,
            vec!["chitin.key", "modules", "texturepacks"]
        );
    }

    #[test]
    fn a_k2_root_has_streamvoice_not_streamwaves() {
        let mut listing = full_listing();
        listing.retain(|e| e.name != "streamwaves");
        listing.push(ListedEntry::dir("StreamVoice"));
        assert!(check_game_root_layout_for(GameId::K2, &listing).is_valid());
        assert_eq!(
            check_game_root_layout(&listing).missing,
            vec!["streamwaves"]
        );
        assert_eq!(
            check_game_root_layout_for(GameId::K2, &full_listing()).missing,
            vec!["streamvoice"]
        );
    }

    #[test]
    fn empty_listing_misses_everything() {
        assert_eq!(check_game_root_layout(&[]).missing.len(), 6);
    }

    #[test]
    fn list_dir_reports_kinds_sorted() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir(dir.path().join("b_dir")).expect("mkdir");
        std::fs::write(dir.path().join("a_file"), b"x").expect("write");
        let listing = list_dir(dir.path()).expect("list");
        assert_eq!(
            listing,
            vec![ListedEntry::file("a_file"), ListedEntry::dir("b_dir")]
        );
    }
}
