// SPDX-License-Identifier: GPL-3.0-or-later

//! The real [`ArchiveOpener`], over the `cotoroid-formats` readers.
//!
//! [`FormatsArchiveOpener`] turns an ERF/MOD, a RIM or a `chitin.key` with its
//! BIFs into [`ArchiveProvider`]s whose [`FileSource`] reads each entry by
//! `offset + size`. Only the indexes (headers and tables) are read when a
//! provider is opened; entry bytes are read on demand, never whole containers
//! (a texture pack is up to about 400 MB, a BIF over 100 MB).
//!
//! # Chitin rules (spec RL11, O5)
//!
//! * Every BIF the KEY names must exist under the game root. The stored path
//!   has `\` turned into `/` ([`cotoroid_formats::key::KeyBifEntry::normalized_name`])
//!   and is matched component by component, ASCII-case-insensitively, so
//!   `DATA\Models.BIF` finds `data/models.bif` on a case-sensitive
//!   filesystem. A missing BIF is an error
//!   ([`ResourceError::MissingRequired`]).
//! * BIFs under `data/` that the KEY does not name are never looked at.
//! * A KEY entry whose BIF index or row does not exist is an error
//!   ([`ResourceError::Container`]): the spec says every KEY entry resolves
//!   to a BIF entry, and the reference installs have none that do not.
//! * When the type recorded in the KEY differs from the type in the BIF row,
//!   **the BIF's type is trusted** (xoreos `BIFFile::mergeKEY`), and a
//!   [`DiagnosticCode::KeyTypeMismatch`] note is attached to the provider. If
//!   the BIF's 32-bit type does not fit 16 bits the KEY's type is used.
//! * One provider per BIF, ids `chitin:<normalised lowercase path>`, returned
//!   in ascending BIF index. Each provider holds the keys the KEY assigns to
//!   it, in key-table order, so inside one BIF the last key-table entry wins
//!   and across BIFs the higher BIF index wins once the stack builder has
//!   reversed the list (O5). Earlier duplicates stay visible to `trace`.

use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cotoroid_formats::archive::ArchiveError;
use cotoroid_formats::bif::BifIndex;
use cotoroid_formats::erf::ErfIndex;
use cotoroid_formats::key::KeyFile;
use cotoroid_formats::rim::RimIndex;

use crate::archive::{ArchiveProvider, FileSource, RawEntry};
use crate::error::{Diagnostic, DiagnosticCode, ResourceError};
use crate::layout::list_dir;
use crate::manager::SharedProvider;
use crate::provider::{ProviderId, ProviderKind, Result};
use crate::stack::ArchiveOpener;

/// The [`ArchiveOpener`] over the `cotoroid-formats` KEY/BIF, ERF and RIM
/// readers. Stateless.
#[derive(Debug, Clone, Copy, Default)]
pub struct FormatsArchiveOpener;

impl FormatsArchiveOpener {
    /// A new opener.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

fn container_error(path: &Path, err: &ArchiveError) -> ResourceError {
    ResourceError::Container {
        container: path.display().to_string(),
        message: err.to_string(),
    }
}

fn open_reader(path: &Path) -> Result<BufReader<File>> {
    File::open(path)
        .map(BufReader::new)
        .map_err(|e| ResourceError::io(path.display().to_string(), e))
}

/// Finds `rel` (a `/`-separated path) under `root`, matching every component
/// ASCII-case-insensitively. Components that are empty or `.` are skipped; a
/// `..` component, a `:` or a NUL makes the path unresolvable (a KEY file is
/// untrusted input and must not leave the game root). Returns the path as
/// spelled on disk, searching every case-matching directory when a
/// case-sensitive filesystem holds sibling directories whose names differ only
/// in case.
#[must_use]
pub fn find_path_ci(root: &Path, rel: &str) -> Option<PathBuf> {
    let components: Vec<&str> = rel
        .split('/')
        .filter(|c| !c.is_empty() && *c != ".")
        .collect();
    if components.is_empty()
        || components
            .iter()
            .any(|c| *c == ".." || c.contains([':', '\0']))
    {
        return None;
    }
    find_path_ci_rec(root, &components)
}

fn find_path_ci_rec(dir: &Path, components: &[&str]) -> Option<PathBuf> {
    let (first, rest) = components.split_first()?;
    let want_dir = !rest.is_empty();
    let entries = list_dir(dir).ok()?;
    for entry in entries {
        if entry.is_dir == want_dir && entry.name.eq_ignore_ascii_case(first) {
            let candidate = dir.join(&entry.name);
            if rest.is_empty() {
                return Some(candidate);
            }
            if let Some(found) = find_path_ci_rec(&candidate, rest) {
                return Some(found);
            }
        }
    }
    None
}

impl ArchiveOpener for FormatsArchiveOpener {
    fn open_erf(&self, id: ProviderId, kind: ProviderKind, path: &Path) -> Result<SharedProvider> {
        let mut reader = open_reader(path)?;
        let index = ErfIndex::parse_from(&mut reader).map_err(|e| container_error(path, &e))?;
        let entries = index.entries.iter().map(|e| {
            RawEntry::new(
                e.resref.to_text(),
                e.res_type,
                u64::from(e.offset),
                u64::from(e.size),
            )
        });
        Ok(Arc::new(ArchiveProvider::new(
            id,
            kind,
            Arc::new(FileSource::new(path)),
            entries,
        )))
    }

    fn open_rim(&self, id: ProviderId, kind: ProviderKind, path: &Path) -> Result<SharedProvider> {
        let mut reader = open_reader(path)?;
        let index = RimIndex::parse_from(&mut reader).map_err(|e| container_error(path, &e))?;
        let entries = index.entries.iter().map(|e| {
            RawEntry::new(
                e.resref.to_text(),
                e.res_type,
                u64::from(e.offset),
                u64::from(e.size),
            )
        });
        Ok(Arc::new(ArchiveProvider::new(
            id,
            kind,
            Arc::new(FileSource::new(path)),
            entries,
        )))
    }

    fn open_chitin(&self, key_path: &Path, game_root: &Path) -> Result<Vec<SharedProvider>> {
        let key_bytes = std::fs::read(key_path)
            .map_err(|e| ResourceError::io(key_path.display().to_string(), e))?;
        let key = KeyFile::parse(&key_bytes).map_err(|e| container_error(key_path, &e))?;

        // Locate and index every BIF the KEY names.
        let mut bifs: Vec<(String, PathBuf, BifIndex)> = Vec::with_capacity(key.bifs.len());
        for (i, entry) in key.bifs.iter().enumerate() {
            let rel = entry.normalized_name();
            let path = find_path_ci(game_root, &rel).ok_or_else(|| {
                ResourceError::MissingRequired(format!("BIF #{i} `{rel}` named by chitin.key"))
            })?;
            let mut reader = open_reader(&path)?;
            let index =
                BifIndex::parse_from(&mut reader).map_err(|e| container_error(&path, &e))?;
            bifs.push((rel.to_ascii_lowercase(), path, index));
        }

        // Distribute the key table over the BIFs, in key-table order.
        let mut per_bif: Vec<(Vec<RawEntry>, Vec<Diagnostic>)> =
            bifs.iter().map(|_| (Vec::new(), Vec::new())).collect();
        for (n, k) in key.resources.iter().enumerate() {
            let bif_index = usize::try_from(k.bif_index()).unwrap_or(usize::MAX);
            let row = usize::try_from(k.resource_index()).unwrap_or(usize::MAX);
            let dangling = |what: &str| ResourceError::Container {
                container: key_path.display().to_string(),
                message: format!(
                    "key entry #{n} (type {}) points at {what}: BIF {bif_index}, row {row}",
                    k.res_type
                ),
            };
            let (_, _, index) = bifs
                .get(bif_index)
                .ok_or_else(|| dangling("a BIF that is not in the file table"))?;
            let bif_entry = index
                .get(row)
                .ok_or_else(|| dangling("a row that its BIF does not have"))?;
            let (entries, notes) = &mut per_bif[bif_index];
            let type_id = match bif_entry.type_id() {
                Some(t) => {
                    if t != k.res_type {
                        notes.push(Diagnostic::new(
                            DiagnosticCode::KeyTypeMismatch,
                            format!(
                                "key entry #{n}: KEY says type {}, BIF row {row} says {t}; BIF trusted",
                                k.res_type
                            ),
                        ));
                    }
                    t
                }
                None => k.res_type,
            };
            entries.push(RawEntry::new(
                k.resref.to_text(),
                type_id,
                u64::from(bif_entry.offset),
                u64::from(bif_entry.size),
            ));
        }

        Ok(bifs
            .into_iter()
            .zip(per_bif)
            .map(|((name, path, _), (entries, notes))| {
                let provider = ArchiveProvider::new(
                    ProviderId::new(format!("chitin:{name}")),
                    ProviderKind::Chitin,
                    Arc::new(FileSource::new(path)),
                    entries,
                )
                .with_diagnostics(notes);
                Arc::new(provider) as SharedProvider
            })
            .collect())
    }
}
