// SPDX-License-Identifier: GPL-3.0-or-later

//! Deterministic, read-only directory walking shared by `doctor` and `manifest`.
//!
//! Only metadata is read here (names, kinds, sizes). Symbolic links are never
//! followed; they are counted and skipped.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

/// One regular file found under a root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEntry {
    /// Path relative to the root, forward slashes, as spelled on disk.
    pub rel: String,
    /// Absolute (root-joined) path.
    pub path: PathBuf,
    /// Size in bytes.
    pub size: u64,
}

/// Result of [`walk_files`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Walk {
    /// Regular files, sorted by `rel` (byte order).
    pub files: Vec<FileEntry>,
    /// Symbolic links that were skipped.
    pub skipped_symlinks: u64,
}

impl Walk {
    /// Total size of all files.
    #[must_use]
    pub fn total_bytes(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }
}

fn invalid_name(path: &Path) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!("file name is not valid Unicode: {}", path.display()),
    )
}

/// Recursively lists the regular files under `root`.
///
/// # Errors
///
/// Any I/O error while reading a directory or its metadata, or a file name
/// that is not valid Unicode (it could not be recorded faithfully).
pub fn walk_files(root: &Path) -> io::Result<Walk> {
    let mut walk = Walk::default();
    let mut pending: Vec<(PathBuf, String)> = vec![(root.to_path_buf(), String::new())];
    while let Some((dir, prefix)) = pending.pop() {
        for entry in std::fs::read_dir(&dir)? {
            let entry = entry?;
            let path = entry.path();
            let name = entry
                .file_name()
                .into_string()
                .map_err(|_| invalid_name(&path))?;
            let rel = if prefix.is_empty() {
                name
            } else {
                format!("{prefix}/{name}")
            };
            let file_type = entry.file_type()?;
            if file_type.is_symlink() {
                walk.skipped_symlinks += 1;
            } else if file_type.is_dir() {
                pending.push((path, rel));
            } else if file_type.is_file() {
                let size = entry.metadata()?.len();
                walk.files.push(FileEntry { rel, path, size });
            }
        }
    }
    walk.files.sort_by(|a, b| a.rel.cmp(&b.rel));
    Ok(walk)
}

/// File count and size of one top-level directory (or of the root itself).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Tally {
    /// Number of files.
    pub files: u64,
    /// Total bytes.
    pub bytes: u64,
}

/// Groups files by the lowercase name of their first path component. Files
/// directly in the root are grouped under the empty string.
#[must_use]
pub fn tally_top_level(files: &[FileEntry]) -> BTreeMap<String, Tally> {
    let mut out: BTreeMap<String, Tally> = BTreeMap::new();
    for file in files {
        let key = file
            .rel
            .split_once('/')
            .map_or_else(String::new, |(first, _)| first.to_lowercase());
        let tally = out.entry(key).or_default();
        tally.files += 1;
        tally.bytes += file.size;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, rel: &str, bytes: &[u8]) {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        std::fs::write(path, bytes).expect("write");
    }

    #[test]
    fn walk_is_sorted_recursive_and_forward_slashed() {
        let dir = tempfile::tempdir().expect("tempdir");
        write(dir.path(), "b.txt", b"12");
        write(dir.path(), "Sub Dir/ñ.bin", b"123");
        write(dir.path(), "a/deep/er.txt", b"1");
        std::fs::create_dir(dir.path().join("empty")).expect("mkdir");

        let walk = walk_files(dir.path()).expect("walk");
        let rels: Vec<&str> = walk.files.iter().map(|f| f.rel.as_str()).collect();
        assert_eq!(rels, vec!["Sub Dir/ñ.bin", "a/deep/er.txt", "b.txt"]);
        assert_eq!(walk.total_bytes(), 6);
        assert_eq!(walk.skipped_symlinks, 0);
    }

    #[test]
    fn tally_groups_by_lowercased_first_component() {
        let dir = tempfile::tempdir().expect("tempdir");
        write(dir.path(), "Override/a", b"1");
        write(dir.path(), "override/b", b"22");
        write(dir.path(), "root.txt", b"333");
        let walk = walk_files(dir.path()).expect("walk");
        let tally = tally_top_level(&walk.files);
        // On case-insensitive file systems the two spellings are one directory;
        // either way the lowercase key aggregates them.
        assert_eq!(tally.get("override").map(|t| t.files), Some(2));
        assert_eq!(tally.get("").map(|t| t.bytes), Some(3));
    }

    #[test]
    fn missing_root_is_an_error() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert!(walk_files(&dir.path().join("nope")).is_err());
    }
}
