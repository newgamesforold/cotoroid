// SPDX-License-Identifier: GPL-3.0-or-later
//! What is in the game's `override` folder, sorted by extension
//! (`specs/installer.md` section 7.1). Never reads file contents.
//!
//! The game reads the top level of `override` and the `override/textures`
//! folder only; files in any other subfolder are ignored by the game and by
//! Cotoroid (ADR-0007 am. 2). Stems longer than 16
//! characters are shortened by the game and read whole by Cotoroid.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use cotoroid_mods::detect::CONTENT_EXTENSIONS;

use crate::fsutil::child_ci;

/// Extensions the original game ignores in `override` (`nss` among them).
pub const IGNORED_EXTENSIONS: &[&str] = &[
    "nss", "txt", "md", "rtf", "pdf", "ini", "log", "jpg", "png", "bak",
];

/// Longest loose-file stem the original game reads whole; it shortens longer
/// ones. Cotoroid reads them whole (ADR-0007 am. 2).
pub const MAX_STEM_LEN: usize = 16;

const MAX_DEPTH: usize = 8;

/// A file: name and size.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct FileInfo {
    /// File name (a relative path with `/` for subfolder files).
    pub name: String,
    /// Size in bytes.
    pub size: u64,
}

/// The scan result. Every list is sorted by lowercase name.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct OverrideReport {
    /// Whether an `override` folder exists.
    pub present: bool,
    /// Files of a type Cotoroid reads.
    pub used: Vec<FileInfo>,
    /// Files the original game ignores too (`nss`, documents, images, logs).
    pub ignored_by_game: Vec<FileInfo>,
    /// Anything else.
    pub unsupported: Vec<FileInfo>,
    /// Files in subfolders other than `textures`, uncategorised: the game and
    /// Cotoroid both ignore them.
    pub in_subfolders: Vec<FileInfo>,
    /// Used files whose stem is longer than [`MAX_STEM_LEN`] characters. They
    /// are read (the original game shortens them); listed so the player knows
    /// the original game would not find them under that name.
    pub long_names: Vec<FileInfo>,
    /// Groups of top-level names that differ only in case.
    pub case_duplicates: Vec<Vec<String>>,
}

/// Scans `<root>\override`.
#[must_use]
pub fn scan_override(root: &Path) -> OverrideReport {
    let mut report = OverrideReport::default();
    let Some(dir) = child_ci(root, "override").filter(|p| p.is_dir()) else {
        return report;
    };
    report.present = true;
    let mut by_lower: BTreeMap<String, Vec<String>> = BTreeMap::new();
    walk(&dir, "", 0, &mut report, &mut by_lower);
    for list in [
        &mut report.used,
        &mut report.ignored_by_game,
        &mut report.unsupported,
        &mut report.in_subfolders,
        &mut report.long_names,
    ] {
        list.sort_by_key(|f| f.name.to_lowercase());
    }
    for (_, mut names) in by_lower {
        if names.len() > 1 {
            names.sort();
            report.case_duplicates.push(names);
        }
    }
    report
}

fn walk(
    dir: &Path,
    prefix: &str,
    depth: usize,
    report: &mut OverrideReport,
    by_lower: &mut BTreeMap<String, Vec<String>>,
) {
    let Ok(read) = fs::read_dir(dir) else {
        return;
    };
    for entry in read.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        if kind.is_dir() {
            if depth < MAX_DEPTH {
                let child = format!("{prefix}{name}/");
                walk(&entry.path(), &child, depth + 1, report, by_lower);
            }
            continue;
        }
        if !kind.is_file() {
            continue;
        }
        let info = FileInfo {
            name: format!("{prefix}{name}"),
            size: entry.metadata().map_or(0, |m| m.len()),
        };
        let in_textures = depth == 1 && prefix.eq_ignore_ascii_case("textures/");
        if depth > 0 && !in_textures {
            report.in_subfolders.push(info);
            continue;
        }
        by_lower
            .entry(format!("{prefix}{name}").to_lowercase())
            .or_default()
            .push(format!("{prefix}{name}"));
        let (stem, ext) = split_name(&name);
        let ext = ext.to_lowercase();
        if IGNORED_EXTENSIONS.contains(&ext.as_str()) {
            report.ignored_by_game.push(info);
        } else if CONTENT_EXTENSIONS.contains(&ext.as_str()) {
            if stem.chars().count() > MAX_STEM_LEN {
                report.long_names.push(info.clone());
            }
            report.used.push(info);
        } else {
            report.unsupported.push(info);
        }
    }
}

fn split_name(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i + 1..]),
        _ => (name, ""),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(dir: &Path, rel: &str, bytes: &[u8]) {
        let p = dir.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, bytes).unwrap();
    }

    #[test]
    fn groups_subfolders_long_names_and_case_duplicates() {
        let t = tempfile::tempdir().unwrap();
        let o = t.path().join("Override");
        put(&o, "a.tpc", b"1234");
        put(&o, "B.2DA", b"12");
        put(&o, "script.nss", b"x");
        put(&o, "Readme.TXT", b"x");
        put(&o, "thing.xyz", b"x");
        put(&o, "noext", b"x");
        put(&o, "a_very_long_texture_name.tga", b"x");
        put(&o, "sub/inner.tpc", b"x");
        put(&o, "Textures/skin.tga", b"x");
        put(&o, "Textures/deeper/more.tga", b"x");
        put(&o, "sub/deep/inner2.mdl", b"x");
        let r = scan_override(t.path());
        assert!(r.present);
        let names = |v: &[FileInfo]| v.iter().map(|f| f.name.clone()).collect::<Vec<_>>();
        assert_eq!(
            names(&r.used),
            [
                "a.tpc",
                "a_very_long_texture_name.tga",
                "B.2DA",
                "Textures/skin.tga"
            ]
        );
        assert_eq!(r.used[0].size, 4);
        assert_eq!(names(&r.ignored_by_game), ["Readme.TXT", "script.nss"]);
        assert_eq!(names(&r.unsupported), ["noext", "thing.xyz"]);
        assert_eq!(
            names(&r.in_subfolders),
            [
                "sub/deep/inner2.mdl",
                "sub/inner.tpc",
                "Textures/deeper/more.tga"
            ]
        );
        assert_eq!(names(&r.long_names), ["a_very_long_texture_name.tga"]);
        assert!(r.case_duplicates.is_empty());
    }

    #[test]
    fn case_only_duplicates_are_grouped() {
        let t = tempfile::tempdir().unwrap();
        let o = t.path().join("override");
        fs::create_dir_all(&o).unwrap();
        fs::write(o.join("Same.tpc"), b"1").unwrap();
        // A case-insensitive file system holds one of them; only assert when
        // both exist.
        if fs::write(o.join("same.tpc"), b"2").is_ok() && fs::read_dir(&o).unwrap().count() == 2 {
            let r = scan_override(t.path());
            assert_eq!(
                r.case_duplicates,
                vec![vec!["Same.tpc".to_string(), "same.tpc".to_string()]]
            );
        }
    }

    #[test]
    fn missing_override_is_not_present() {
        let t = tempfile::tempdir().unwrap();
        assert_eq!(scan_override(t.path()), OverrideReport::default());
    }

    #[test]
    fn name_splitting() {
        assert_eq!(split_name("a.b.tpc"), ("a.b", "tpc"));
        assert_eq!(split_name(".hidden"), (".hidden", ""));
        assert_eq!(split_name("x"), ("x", ""));
    }
}
