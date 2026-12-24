// SPDX-License-Identifier: GPL-3.0-or-later

//! Scanning the mods folder.
//!
//! Each top-level archive (`.zip`, `.7z`, `.rar`) or directory is one mod
//! entry; other files are ignored and reported. Identity is name + size +
//! mtime + SHA-256. A hash cache at `<cache_root>/mods/scan-cache.json` keyed
//! by entry name lets an unchanged entry skip hashing.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::archive::{ARCHIVE_EXTENSIONS, hex, sha256_file_with};
use crate::progress::{Phase, Progress};

/// Whether an entry is an archive or a plain folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EntryKind {
    /// A `.zip`, `.7z` or `.rar` file.
    Archive,
    /// A directory.
    Folder,
}

/// One mod found in the mods folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScanEntry {
    /// File or folder name (the identity shown to the owner).
    pub name: String,
    /// Archive or folder.
    pub kind: EntryKind,
    /// Full path.
    pub path: PathBuf,
    /// Bytes (a folder: the sum of its files).
    pub size: u64,
    /// Modified time, milliseconds since the Unix epoch (a folder: the newest file).
    pub mtime: u64,
    /// SHA-256, lowercase hex (a folder: over its sorted file listing).
    pub sha256: String,
}

/// The result of a scan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScanResult {
    /// Entries in default order (see [`default_order`]).
    pub entries: Vec<ScanEntry>,
    /// Top-level files that are not archives, sorted.
    pub ignored: Vec<String>,
}

/// Scan errors.
#[derive(Debug, thiserror::Error)]
pub enum ScanError {
    /// The scan was cancelled.
    #[error("cancelled")]
    Cancelled,
    /// An I/O error.
    #[error("{context}: {source}")]
    Io {
        /// What was being done.
        context: String,
        /// The error.
        #[source]
        source: std::io::Error,
    },
}

fn io_err(context: impl Into<String>) -> impl FnOnce(std::io::Error) -> ScanError {
    let context = context.into();
    move |source| ScanError::Io { context, source }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CacheRow {
    size: u64,
    mtime: u64,
    sha256: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct HashCache {
    #[serde(default)]
    entries: BTreeMap<String, CacheRow>,
}

fn cache_path(cache_root: &Path) -> PathBuf {
    cache_root.join("mods").join("scan-cache.json")
}

fn load_cache(cache_root: &Path) -> HashCache {
    fs::read(cache_path(cache_root))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn save_cache(cache_root: &Path, cache: &HashCache) -> Result<(), ScanError> {
    let path = cache_path(cache_root);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(io_err(format!("cannot create {}", parent.display())))?;
    }
    let tmp = path.with_extension("json.tmp");
    let text = serde_json::to_vec_pretty(cache).unwrap_or_default();
    fs::write(&tmp, text).map_err(io_err(format!("cannot write {}", tmp.display())))?;
    fs::rename(&tmp, &path).map_err(io_err(format!("cannot replace {}", path.display())))
}

fn mtime_millis(meta: &fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// True when `name` ends in an archive extension (case-insensitive).
#[must_use]
pub fn is_archive_name(name: &str) -> bool {
    Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| {
            ARCHIVE_EXTENSIONS
                .iter()
                .any(|known| e.eq_ignore_ascii_case(known))
        })
}

/// The default mod order: names lowercased and compared by code point, ties
/// broken on the original name.
pub fn default_order(a: &str, b: &str) -> std::cmp::Ordering {
    a.to_lowercase()
        .cmp(&b.to_lowercase())
        .then_with(|| a.cmp(b))
}

/// Files of a folder mod: `(relative path with '/', size, mtime, path)`, sorted
/// by relative path. Symlinks and reparse points are skipped.
fn folder_files(root: &Path) -> Result<Vec<(String, u64, u64, PathBuf)>, ScanError> {
    let mut out = Vec::new();
    let mut stack = vec![(root.to_path_buf(), String::new())];
    while let Some((dir, prefix)) = stack.pop() {
        let rd = fs::read_dir(&dir).map_err(io_err(format!("cannot read {}", dir.display())))?;
        for entry in rd {
            let entry = entry.map_err(io_err(format!("cannot read {}", dir.display())))?;
            let path = entry.path();
            let meta = fs::symlink_metadata(&path)
                .map_err(io_err(format!("cannot stat {}", path.display())))?;
            if is_link(&meta) {
                continue;
            }
            let rel = format!("{prefix}{}", entry.file_name().to_string_lossy());
            if meta.is_dir() {
                stack.push((path, format!("{rel}/")));
            } else {
                out.push((rel, meta.len(), mtime_millis(&meta), path));
            }
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

fn is_link(meta: &fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    false
}

type FolderFile = (String, u64, u64, PathBuf);

fn cancelled_or(context: String) -> impl FnOnce(std::io::Error) -> ScanError {
    move |source| {
        if source.kind() == std::io::ErrorKind::Interrupted {
            ScanError::Cancelled
        } else {
            ScanError::Io { context, source }
        }
    }
}

/// SHA-256 over a sorted `(relative path, size, file sha256)` listing. Bytes
/// are reported across all files; a cancel stops between chunks.
fn hash_listing(files: &[FolderFile], progress: Option<&Progress>) -> Result<String, ScanError> {
    let total: u64 = files.iter().map(|f| f.1).sum();
    let mut base: u64 = 0;
    let mut hasher = Sha256::new();
    for (rel, size, _, path) in files {
        let file_hash = sha256_file_with(path, &mut |b| {
            if let Some(p) = progress {
                p.bytes(base + b, total);
                !p.is_cancelled()
            } else {
                true
            }
        })
        .map_err(cancelled_or(format!("cannot hash {}", path.display())))?;
        base += size;
        hasher.update(rel.as_bytes());
        hasher.update([0]);
        hasher.update(size.to_le_bytes());
        hasher.update(file_hash.as_bytes());
        hasher.update(*b"\n");
    }
    Ok(hex(&hasher.finalize()))
}

/// One top-level entry found by [`discover`], not yet hashed.
#[derive(Debug, Clone)]
pub struct Candidate {
    /// File or folder name.
    pub name: String,
    /// Archive or folder.
    pub kind: EntryKind,
    /// Full path.
    pub path: PathBuf,
    /// Bytes (a folder: the sum of its files).
    pub size: u64,
    /// Modified time in milliseconds.
    pub mtime: u64,
    files: Option<Vec<FolderFile>>,
}

/// What [`discover`] found.
#[derive(Debug, Clone)]
pub struct Discovered {
    /// Entries in default order.
    pub candidates: Vec<Candidate>,
    /// Top-level files that are not archives, sorted.
    pub ignored: Vec<String>,
}

/// Lists the mods folder without hashing anything, so a job knows how many
/// mods there are before it starts on them.
///
/// # Errors
///
/// A missing or unreadable `mods_root`, or an unreadable entry.
pub fn discover(mods_root: &Path) -> Result<Discovered, ScanError> {
    let rd = fs::read_dir(mods_root).map_err(io_err(format!(
        "cannot read mods folder {}",
        mods_root.display()
    )))?;
    let mut candidates = Vec::new();
    let mut ignored = Vec::new();
    for item in rd {
        let item = item.map_err(io_err("cannot list the mods folder"))?;
        let name = item.file_name().to_string_lossy().into_owned();
        let path = item.path();
        let meta = fs::symlink_metadata(&path)
            .map_err(io_err(format!("cannot stat {}", path.display())))?;
        if is_link(&meta) {
            ignored.push(name);
            continue;
        }
        let (kind, size, mtime, files) = if meta.is_dir() {
            let files = folder_files(&path)?;
            let size = files.iter().map(|f| f.1).sum();
            let mtime = files.iter().map(|f| f.2).max().unwrap_or(0);
            (EntryKind::Folder, size, mtime, Some(files))
        } else if meta.is_file() && is_archive_name(&name) {
            (EntryKind::Archive, meta.len(), mtime_millis(&meta), None)
        } else {
            ignored.push(name);
            continue;
        };
        candidates.push(Candidate {
            name,
            kind,
            path,
            size,
            mtime,
            files,
        });
    }
    candidates.sort_by(|a, b| default_order(&a.name, &b.name));
    ignored.sort_by(|a, b| default_order(a, b));
    Ok(Discovered {
        candidates,
        ignored,
    })
}

/// The hash cache while a scan runs: the stored rows are read, the new ones
/// collected and then written by [`ScanCache::save`].
#[derive(Debug, Default)]
pub struct ScanCache {
    old: HashCache,
    new: HashCache,
}

impl ScanCache {
    /// Loads the stored rows (none when absent or unreadable).
    #[must_use]
    pub fn load(cache_root: &Path) -> Self {
        Self {
            old: load_cache(cache_root),
            new: HashCache::default(),
        }
    }

    /// Hashes one candidate, or takes the stored hash when its size and
    /// mtime still match. Reports bytes and honours a cancel when hashing.
    ///
    /// # Errors
    ///
    /// I/O, or [`ScanError::Cancelled`].
    pub fn entry(
        &mut self,
        c: &Candidate,
        progress: Option<&Progress>,
    ) -> Result<ScanEntry, ScanError> {
        let cached = self
            .old
            .entries
            .get(&c.name)
            .filter(|row| row.size == c.size && row.mtime == c.mtime);
        let sha256 = match cached {
            Some(row) => row.sha256.clone(),
            None => match &c.files {
                Some(files) => hash_listing(files, progress)?,
                None => {
                    let ctx = format!("cannot hash {}", c.path.display());
                    sha256_file_with(&c.path, &mut |b| {
                        if let Some(p) = progress {
                            p.bytes(b, c.size);
                            !p.is_cancelled()
                        } else {
                            true
                        }
                    })
                    .map_err(cancelled_or(ctx))?
                }
            },
        };
        self.new.entries.insert(
            c.name.clone(),
            CacheRow {
                size: c.size,
                mtime: c.mtime,
                sha256: sha256.clone(),
            },
        );
        Ok(ScanEntry {
            name: c.name.clone(),
            kind: c.kind,
            path: c.path.clone(),
            size: c.size,
            mtime: c.mtime,
            sha256,
        })
    }

    /// Writes the rows collected so far.
    ///
    /// # Errors
    ///
    /// I/O.
    pub fn save(&self, cache_root: &Path) -> Result<(), ScanError> {
        save_cache(cache_root, &self.new)
    }
}

/// Scans `mods_root`.
///
/// # Errors
///
/// A missing or unreadable `mods_root`, or an unreadable entry.
pub fn scan(mods_root: &Path, cache_root: &Path) -> Result<ScanResult, ScanError> {
    scan_with(mods_root, cache_root, None)
}

/// [`scan`] that reports per-mod progress ("Checking <name> (3 of 9)", bytes
/// of the one being hashed) and stops when `progress` is cancelled; a
/// cancelled scan writes nothing.
///
/// # Errors
///
/// As [`scan`]; [`ScanError::Cancelled`].
pub fn scan_with(
    mods_root: &Path,
    cache_root: &Path,
    progress: Option<&Progress>,
) -> Result<ScanResult, ScanError> {
    if let Some(p) = progress {
        p.begin(Phase::Listing, 0);
    }
    let found = discover(mods_root)?;
    if let Some(p) = progress {
        p.begin(Phase::Checking, found.candidates.len() as u64);
    }
    let mut cache = ScanCache::load(cache_root);
    let mut entries = Vec::new();
    for c in &found.candidates {
        if let Some(p) = progress {
            if p.is_cancelled() {
                return Err(ScanError::Cancelled);
            }
            p.item(Phase::Checking, &c.name, c.size);
        }
        entries.push(cache.entry(c, progress)?);
        if let Some(p) = progress {
            p.finish_item();
        }
    }
    cache.save(cache_root)?;
    Ok(ScanResult {
        entries,
        ignored: found.ignored,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().expect("tempdir");
        let mods = dir.path().join("mods");
        let cache = dir.path().join("cache");
        fs::create_dir_all(&mods).expect("mods");
        (dir, mods, cache)
    }

    #[test]
    fn archives_and_folders_are_entries_other_files_are_ignored() {
        let (_d, mods, cache) = setup();
        fs::write(mods.join("002 B.ZIP"), b"b").expect("w");
        fs::write(mods.join("001 a.7z"), b"a").expect("w");
        fs::write(mods.join("003.rar"), b"c").expect("w");
        fs::write(mods.join("notes.txt"), b"n").expect("w");
        fs::create_dir_all(mods.join("000 folder")).expect("d");
        fs::write(mods.join("000 folder/x.tga"), b"x").expect("w");
        let r = scan(&mods, &cache).expect("scan");
        let names: Vec<_> = r.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["000 folder", "001 a.7z", "002 B.ZIP", "003.rar"]);
        assert_eq!(r.entries[0].kind, EntryKind::Folder);
        assert_eq!(r.entries[1].kind, EntryKind::Archive);
        assert_eq!(r.ignored, ["notes.txt"]);
        assert_eq!(r.entries[1].size, 1);
        assert_eq!(r.entries[1].sha256.len(), 64);
    }

    #[test]
    fn order_ignores_case_and_ties_break_on_the_original_name() {
        let mut names = vec!["b.zip", "A.zip", "a.zip", "B.zip"];
        names.sort_by(|a, b| default_order(a, b));
        assert_eq!(names, ["A.zip", "a.zip", "B.zip", "b.zip"]);
    }

    #[test]
    fn the_hash_cache_skips_unchanged_entries_and_rehashes_changed_ones() {
        let (_d, mods, cache) = setup();
        let zip = mods.join("a.zip");
        fs::write(&zip, b"one").expect("w");
        let first = scan(&mods, &cache).expect("scan");
        // Poison the cache: a matching size+mtime must be trusted, not re-hashed.
        let mut c = load_cache(&cache);
        c.entries.get_mut("a.zip").expect("row").sha256 = "f".repeat(64);
        save_cache(&cache, &c).expect("save");
        let second = scan(&mods, &cache).expect("scan");
        assert_eq!(second.entries[0].sha256, "f".repeat(64));
        // A changed size forces a re-hash.
        fs::write(&zip, b"three").expect("w");
        let third = scan(&mods, &cache).expect("scan");
        assert_ne!(third.entries[0].sha256, "f".repeat(64));
        assert_ne!(third.entries[0].sha256, first.entries[0].sha256);
        assert_eq!(third.entries[0].size, 5);
    }

    #[test]
    fn folder_hash_depends_on_names_and_contents_not_on_order_of_creation() {
        let (_d, mods, cache) = setup();
        for (folder, files) in [
            ("a", [("x.txt", "1"), ("y/z.txt", "2")]),
            ("b", [("y/z.txt", "2"), ("x.txt", "1")]),
            ("c", [("x.txt", "1"), ("y/z.txt", "3")]),
        ] {
            for (rel, body) in files {
                let p = mods.join(folder).join(rel);
                fs::create_dir_all(p.parent().expect("parent")).expect("d");
                fs::write(p, body).expect("w");
            }
        }
        let r = scan(&mods, &cache).expect("scan");
        assert_eq!(r.entries[0].sha256, r.entries[1].sha256);
        assert_ne!(r.entries[0].sha256, r.entries[2].sha256);
        assert_eq!(r.entries[0].size, 2);
    }

    #[test]
    fn a_missing_mods_folder_is_an_error_and_an_empty_one_is_fine() {
        let (_d, mods, cache) = setup();
        assert!(scan(&mods.join("nope"), &cache).is_err());
        let r = scan(&mods, &cache).expect("scan");
        assert!(r.entries.is_empty() && r.ignored.is_empty());
    }
}
