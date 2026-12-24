// SPDX-License-Identifier: GPL-3.0-or-later

//! A provider over a directory of loose files (`Override/`, the stream
//! directories, `movies/`).
//!
//! The directory is scanned **once** at construction into a lowercase
//! `(type, resref)` index. The provider never depends on the case-sensitivity
//! of the filesystem (RL13) and **never follows symbolic links**: a symlink to
//! a file or directory is skipped and recorded as a diagnostic.
//!
//! * File name `stem.ext`: `stem` is everything before the last dot, folded
//!   with ASCII-only lowercase; the extension selects the type (T3). Files
//!   with an unregistered extension or no extension are ignored silently.
//! * A stem of 17 to 64 bytes is indexed under its full lowercased name (N3,
//!   O12, ADR-0007 am. 2): the game truncates such names, Cotoroid does not. A
//!   stem longer than 64 bytes is skipped with a
//!   [`DiagnosticCode::StemTooLong`] diagnostic.
//! * Which subfolders are read is a [`DirScope`]: `Override/` reads its top
//!   level and `Override/textures` only (O2, ADR-0007 am. 2); other subfolders
//!   are ignored.
//! * Two files that fold to the same key resolve deterministically (RL16): the
//!   shallower relative path wins, at equal depth the lexicographically greater
//!   lowercased relative path wins; the others are listed by
//!   [`ResourceProvider::locations`] and recorded as
//!   [`DiagnosticCode::DuplicateFile`].
//!
//! [`DirectoryProvider::scan_with_overlay`] builds the same directory of a
//! virtual install (the `k1-modded` profile, ADR-0054 decision 8): the base
//! folder's files, minus those the overlay replaces or deletes, plus the
//! overlay's files, under the same rules. An overlay file is read by its byte
//! range, lazily.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::error::{Diagnostic, DiagnosticCode, ResourceError};
use crate::overlay::{Content, Node, Overlay};
use crate::provider::{ProviderId, ProviderKind, ResourceKey, ResourceProvider, Result};
use crate::resref::{MAX_LOOSE_NAME_LEN, ResRef};
use crate::restype::ResourceType;

/// Which subfolders of a directory a scan reads.
///
/// `bool` converts to it (`true` is [`DirScope::Recursive`]) so a plain
/// "recursive or not" call site stays short.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DirScope {
    /// Only the files directly in the directory.
    TopLevel,
    /// The top level and the files directly in its `textures` subfolder
    /// (case-insensitive); every other subfolder is ignored. The game reads
    /// `Override/` this way (O2).
    #[default]
    TopLevelAndTextures,
    /// The top level and the files directly in any of its subfolders; folders
    /// inside those are ignored. KotOR II reads `Override/` this way.
    OneLevel,
    /// The whole tree.
    Recursive,
}

impl From<bool> for DirScope {
    fn from(recursive: bool) -> Self {
        if recursive {
            Self::Recursive
        } else {
            Self::TopLevel
        }
    }
}

impl DirScope {
    /// Whether the subfolder `name`, directly under a directory at `depth`,
    /// is read.
    fn enters(self, name: &str, depth: usize) -> bool {
        match self {
            Self::TopLevel => false,
            Self::TopLevelAndTextures => depth == 0 && name.eq_ignore_ascii_case("textures"),
            Self::OneLevel => depth == 0,
            Self::Recursive => true,
        }
    }

    /// Whether a file at the overlay-relative path `rel` is read.
    fn takes(self, rel: &str) -> bool {
        let mut parts = rel.split('/');
        let first = parts.next().unwrap_or_default();
        match rel.matches('/').count() {
            0 => true,
            1 => match self {
                Self::TopLevel => false,
                Self::TopLevelAndTextures => first.eq_ignore_ascii_case("textures"),
                Self::OneLevel | Self::Recursive => true,
            },
            _ => self == Self::Recursive,
        }
    }
}

/// Where an indexed file's bytes come from.
#[derive(Debug, Clone)]
enum Origin {
    /// The file at `path`.
    Disk,
    /// A byte range of the overlay; `path` is the file it lives in.
    Overlay {
        overlay: Arc<Overlay>,
        content: Content,
        /// The range is the whole of `path` (so `fs_path` may hand it out).
        whole_file: bool,
    },
    /// Bytes built at scan time (an overlay capsule node in a directory).
    Memory(Arc<Vec<u8>>),
}

#[derive(Debug, Clone)]
struct FileEntry {
    path: PathBuf,
    /// Lowercased relative path with `/` separators.
    rel_lower: String,
    /// Relative path as spelled on disk with `/` separators.
    rel: String,
    depth: usize,
    size: u64,
    origin: Origin,
}

/// A directory of loose files, indexed at construction.
#[derive(Debug, Clone)]
pub struct DirectoryProvider {
    id: ProviderId,
    kind: ProviderKind,
    root: PathBuf,
    /// Candidates per key, winner first.
    index: BTreeMap<ResourceKey, Vec<FileEntry>>,
    diagnostics: Vec<Diagnostic>,
}

type Found = BTreeMap<ResourceKey, Vec<FileEntry>>;

/// The key of a file name, or `None` (with a diagnostic for a stem over the
/// loose-name limit)
/// when the file is not a resource.
fn key_of(name: &str, rel: &str, diagnostics: &mut Vec<Diagnostic>) -> Option<ResourceKey> {
    let (stem, ext) = name.rsplit_once('.')?;
    let restype = ResourceType::from_extension(ext)?;
    if stem.is_empty() {
        return None;
    }
    if stem.len() > MAX_LOOSE_NAME_LEN {
        diagnostics.push(Diagnostic::new(
            DiagnosticCode::StemTooLong,
            format!("{rel} (stem is {} bytes)", stem.len()),
        ));
        return None;
    }
    let resref = ResRef::new_loose(stem).ok()?;
    Some(ResourceKey::new(resref, restype))
}

/// Indexes the files under `root` into `found`.
fn collect_disk(
    root: &Path,
    scope: DirScope,
    found: &mut Found,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<()> {
    // Work list of (directory, relative prefix as spelled, depth).
    let mut work: Vec<(PathBuf, String, usize)> = vec![(root.to_path_buf(), String::new(), 0)];
    while let Some((dir, prefix, depth)) = work.pop() {
        let read =
            fs::read_dir(&dir).map_err(|e| ResourceError::io(dir.display().to_string(), e))?;
        for entry in read {
            let entry = entry.map_err(|e| ResourceError::io(dir.display().to_string(), e))?;
            let file_type = entry
                .file_type()
                .map_err(|e| ResourceError::io(entry.path().display().to_string(), e))?;
            let name_os = entry.file_name();
            let Some(name) = name_os.to_str() else {
                diagnostics.push(Diagnostic::new(
                    DiagnosticCode::NonUtf8Name,
                    format!("{prefix}{}", name_os.to_string_lossy()),
                ));
                continue;
            };
            let rel = format!("{prefix}{name}");
            if file_type.is_symlink() {
                diagnostics.push(Diagnostic::new(DiagnosticCode::SymlinkSkipped, rel));
                continue;
            }
            if file_type.is_dir() {
                if scope.enters(name, depth) {
                    work.push((entry.path(), format!("{rel}/"), depth + 1));
                }
                continue;
            }
            if !file_type.is_file() {
                continue;
            }
            let Some(key) = key_of(name, &rel, diagnostics) else {
                continue;
            };
            let size = entry
                .metadata()
                .map_err(|e| ResourceError::io(entry.path().display().to_string(), e))?
                .len();
            found.entry(key).or_default().push(FileEntry {
                path: entry.path(),
                rel_lower: rel.to_ascii_lowercase(),
                rel,
                depth,
                size,
                origin: Origin::Disk,
            });
        }
    }
    Ok(())
}

/// Orders each key's candidates (RL16) and records the shadowed ones.
fn finish(found: &mut Found, diagnostics: &mut Vec<Diagnostic>) {
    for (key, entries) in found.iter_mut() {
        entries.sort_by(|a, b| {
            (a.depth, Reverse(&a.rel_lower), &a.rel).cmp(&(b.depth, Reverse(&b.rel_lower), &b.rel))
        });
        if let Some((winner, rest)) = entries.split_first() {
            for loser in rest {
                diagnostics.push(Diagnostic::new(
                    DiagnosticCode::DuplicateFile,
                    format!("{key}: kept {}, shadowed {}", winner.rel, loser.rel),
                ));
            }
        }
    }
}

impl DirectoryProvider {
    /// Scans `root` as far as `scope` says (`Override/` per the profile option
    /// `override_scope`; stream directories recursively). A `bool` is accepted
    /// for `scope`: `true` reads the whole tree, `false` the top level only.
    ///
    /// # Errors
    ///
    /// [`ResourceError::Io`] when `root` cannot be read as a directory. A
    /// caller that treats the directory as optional checks for its existence
    /// first (see [`crate::LayerStackBuilder::from_profile`]).
    pub fn scan(
        id: impl Into<ProviderId>,
        kind: ProviderKind,
        root: &Path,
        scope: impl Into<DirScope>,
    ) -> Result<Self> {
        let scope = scope.into();
        let mut found = Found::new();
        let mut diagnostics = Vec::new();
        collect_disk(root, scope, &mut found, &mut diagnostics)?;
        finish(&mut found, &mut diagnostics);
        Ok(Self {
            id: id.into(),
            kind,
            root: root.to_path_buf(),
            index: found,
            diagnostics,
        })
    }

    /// Scans the folder `game_dir` (a normalised game path such as
    /// `override` or `streamwaves`) of a virtual install: the base folder
    /// `base` when it exists, minus every file the overlay holds a node for,
    /// plus the overlay's files there. The naming, recursion and duplicate
    /// rules are those of [`DirectoryProvider::scan`]. The provider's root
    /// is `root`.
    ///
    /// # Errors
    ///
    /// As [`DirectoryProvider::scan`], and an overlay capsule node that
    /// cannot be serialised.
    pub fn scan_with_overlay(
        id: impl Into<ProviderId>,
        kind: ProviderKind,
        root: &Path,
        base: Option<&Path>,
        game_dir: &str,
        scope: impl Into<DirScope>,
        overlay: &Arc<Overlay>,
    ) -> Result<Self> {
        let scope = scope.into();
        let mut found = Found::new();
        let mut diagnostics = Vec::new();
        if let Some(base) = base {
            collect_disk(base, scope, &mut found, &mut diagnostics)?;
        }
        // The overlay replaces or deletes the base files it names.
        let named: BTreeSet<&str> = overlay.under(game_dir).map(|(rel, _)| rel).collect();
        for entries in found.values_mut() {
            entries.retain(|e| !named.contains(e.rel_lower.as_str()));
        }
        found.retain(|_, v| !v.is_empty());
        for (rel, node) in overlay.under(game_dir) {
            let depth = rel.matches('/').count();
            if !scope.takes(rel) {
                continue;
            }
            let name = rel.rsplit('/').next().unwrap_or(rel);
            if matches!(node, Node::Deleted) {
                continue;
            }
            let Some(key) = key_of(name, rel, &mut diagnostics) else {
                continue;
            };
            let (path, size, origin) = match node {
                Node::Deleted => continue,
                Node::File { content } => {
                    let path = overlay.file_of(&content.source)?;
                    let whole_file = content.offset == 0
                        && fs::metadata(&path).is_ok_and(|m| m.len() == content.len);
                    (
                        path,
                        content.len,
                        Origin::Overlay {
                            overlay: Arc::clone(overlay),
                            content: content.clone(),
                            whole_file,
                        },
                    )
                }
                Node::Capsule { capsule } => {
                    let full = format!("{game_dir}/{rel}");
                    let bytes = overlay.capsule_bytes(&full, capsule)?;
                    (
                        root.join(rel),
                        bytes.len() as u64,
                        Origin::Memory(Arc::new(bytes)),
                    )
                }
            };
            found.entry(key).or_default().push(FileEntry {
                path,
                rel_lower: rel.to_owned(),
                rel: rel.to_owned(),
                depth,
                size,
                origin,
            });
        }
        finish(&mut found, &mut diagnostics);
        Ok(Self {
            id: id.into(),
            kind,
            root: root.to_path_buf(),
            index: found,
            diagnostics,
        })
    }

    /// The scanned root.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    fn winner(&self, key: &ResourceKey) -> Option<&FileEntry> {
        self.index.get(key).and_then(|v| v.first())
    }
}

impl ResourceProvider for DirectoryProvider {
    fn id(&self) -> &ProviderId {
        &self.id
    }

    fn kind(&self) -> ProviderKind {
        self.kind
    }

    fn keys(&self) -> Result<Vec<ResourceKey>> {
        Ok(self.index.keys().copied().collect())
    }

    fn size(&self, key: &ResourceKey) -> Result<Option<u64>> {
        Ok(self.winner(key).map(|e| e.size))
    }

    fn read(&self, key: &ResourceKey) -> Result<Option<Vec<u8>>> {
        match self.winner(key) {
            None => Ok(None),
            Some(e) => match &e.origin {
                Origin::Disk => fs::read(&e.path)
                    .map(Some)
                    .map_err(|err| ResourceError::io(e.path.display().to_string(), err)),
                Origin::Overlay {
                    overlay, content, ..
                } => overlay.read_content(content).map(Some),
                Origin::Memory(bytes) => Ok(Some(bytes.as_ref().clone())),
            },
        }
    }

    fn locations(&self, key: &ResourceKey) -> Vec<String> {
        self.index
            .get(key)
            .map(|v| v.iter().map(|e| e.rel.clone()).collect())
            .unwrap_or_default()
    }

    fn fs_path(&self, key: &ResourceKey) -> Option<PathBuf> {
        self.winner(key).and_then(|e| match &e.origin {
            Origin::Disk
            | Origin::Overlay {
                whole_file: true, ..
            } => Some(e.path.clone()),
            Origin::Overlay { .. } | Origin::Memory(_) => None,
        })
    }

    fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(s: &str) -> ResourceKey {
        ResourceKey::parse(s).unwrap()
    }

    fn touch(root: &Path, rel: &str, bytes: &[u8]) {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, bytes).unwrap();
    }

    #[test]
    fn indexes_case_insensitively_and_ignores_unknown_extensions() {
        let dir = tempfile::tempdir().unwrap();
        touch(dir.path(), "FOO.2DA", b"a");
        touch(dir.path(), "readme.docx", b"x");
        touch(dir.path(), "noext", b"x");
        let p = DirectoryProvider::scan("t", ProviderKind::Override, dir.path(), false).unwrap();
        assert_eq!(p.keys().unwrap(), vec![key("foo.2da")]);
        assert_eq!(p.read(&key("FOO.2da")).unwrap(), Some(b"a".to_vec()));
        assert_eq!(p.size(&key("foo.2da")).unwrap(), Some(1));
        assert!(p.diagnostics().is_empty());
    }

    #[test]
    fn recursion_flag_controls_subdirectories() {
        let dir = tempfile::tempdir().unwrap();
        touch(dir.path(), "sub/deep/x.2da", b"s");
        let flat = DirectoryProvider::scan("t", ProviderKind::Override, dir.path(), false).unwrap();
        assert!(flat.keys().unwrap().is_empty());
        let deep = DirectoryProvider::scan("t", ProviderKind::Override, dir.path(), true).unwrap();
        assert_eq!(deep.keys().unwrap(), vec![key("x.2da")]);
    }

    #[test]
    fn scope_takes_matches_the_overlay_relative_paths() {
        let t = DirScope::TopLevelAndTextures;
        assert!(t.takes("a.2da"));
        assert!(t.takes("textures/a.tga"));
        assert!(t.takes("Textures/a.tga"));
        assert!(!t.takes("textures/d/a.tga"));
        assert!(!t.takes("sub/a.2da"));
        assert!(DirScope::Recursive.takes("sub/d/a.2da"));
        assert!(!DirScope::TopLevel.takes("textures/a.tga"));
    }

    #[test]
    fn long_stem_is_indexed_whole_up_to_the_limit() {
        let dir = tempfile::tempdir().unwrap();
        touch(dir.path(), "abcdefghijklmnop.2da", b"16"); // exactly 16
        touch(dir.path(), "AbcdefghijklmnopQ.2da", b"17"); // over 16: kept whole
        touch(dir.path(), &format!("{}.2da", "z".repeat(64)), b"64");
        touch(dir.path(), &format!("{}.2da", "z".repeat(65)), b"65");
        let p = DirectoryProvider::scan("t", ProviderKind::Override, dir.path(), false).unwrap();
        assert_eq!(p.keys().unwrap().len(), 3);
        assert_eq!(
            p.read(&key("abcdefghijklmnopq.2da")).unwrap(),
            Some(b"17".to_vec())
        );
        // Never a prefix match: the 16-byte name is its own file.
        assert_eq!(
            p.read(&key("abcdefghijklmnop.2da")).unwrap(),
            Some(b"16".to_vec())
        );
        assert_eq!(p.diagnostics().len(), 1);
        assert_eq!(p.diagnostics()[0].code, DiagnosticCode::StemTooLong);
    }

    #[test]
    fn textures_scope_reads_top_level_and_textures_only() {
        let dir = tempfile::tempdir().unwrap();
        touch(dir.path(), "top.2da", b"t");
        touch(dir.path(), "Textures/tex.2da", b"x");
        touch(dir.path(), "textures/deeper/d.2da", b"d");
        touch(dir.path(), "sub/s.2da", b"s");
        touch(dir.path(), "sub/textures/n.2da", b"n");
        let p = DirectoryProvider::scan(
            "t",
            ProviderKind::Override,
            dir.path(),
            DirScope::TopLevelAndTextures,
        )
        .unwrap();
        assert_eq!(p.keys().unwrap(), vec![key("tex.2da"), key("top.2da")]);
    }

    /// KotOR II's `Override/`.
    #[test]
    fn one_level_scope_reads_the_direct_subfolders_and_no_deeper() {
        let dir = tempfile::tempdir().unwrap();
        touch(dir.path(), "top.2da", b"t");
        touch(dir.path(), "sub/s.2da", b"s");
        touch(dir.path(), "sub/top.2da", b"shadowed");
        touch(dir.path(), "sub/deeper/d.2da", b"d");
        let p =
            DirectoryProvider::scan("t", ProviderKind::Override, dir.path(), DirScope::OneLevel)
                .unwrap();
        assert_eq!(p.keys().unwrap(), vec![key("s.2da"), key("top.2da")]);
        assert_eq!(p.read(&key("top.2da")).unwrap(), Some(b"t".to_vec()));
        assert!(DirScope::OneLevel.takes("sub/s.2da"));
        assert!(!DirScope::OneLevel.takes("sub/deeper/d.2da"));
    }

    #[test]
    fn duplicates_resolve_shallow_first_then_greater_path() {
        let dir = tempfile::tempdir().unwrap();
        touch(dir.path(), "x.2da", b"root");
        touch(dir.path(), "a/x.2da", b"a");
        touch(dir.path(), "B/x.2da", b"b");
        let p = DirectoryProvider::scan("t", ProviderKind::Override, dir.path(), true).unwrap();
        assert_eq!(p.read(&key("x.2da")).unwrap(), Some(b"root".to_vec()));
        assert_eq!(p.locations(&key("x.2da")), ["x.2da", "B/x.2da", "a/x.2da"]);
        assert_eq!(p.diagnostics().len(), 2);

        let dir2 = tempfile::tempdir().unwrap();
        touch(dir2.path(), "a/x.2da", b"a");
        touch(dir2.path(), "B/x.2da", b"b");
        let p2 = DirectoryProvider::scan("t", ProviderKind::Override, dir2.path(), true).unwrap();
        // "b/x.2da" > "a/x.2da" after lowercasing, so B wins.
        assert_eq!(p2.read(&key("x.2da")).unwrap(), Some(b"b".to_vec()));
    }

    #[test]
    fn missing_root_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let err =
            DirectoryProvider::scan("t", ProviderKind::Override, &dir.path().join("nope"), true);
        assert!(matches!(err, Err(ResourceError::Io { .. })));
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_are_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        touch(outside.path(), "secret.2da", b"s");
        std::os::unix::fs::symlink(outside.path(), dir.path().join("link")).unwrap();
        std::os::unix::fs::symlink(outside.path().join("secret.2da"), dir.path().join("f.2da"))
            .unwrap();
        let p = DirectoryProvider::scan("t", ProviderKind::Override, dir.path(), true).unwrap();
        assert!(p.keys().unwrap().is_empty());
        assert_eq!(p.diagnostics().len(), 2);
    }
}
