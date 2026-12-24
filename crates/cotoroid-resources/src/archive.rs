// SPDX-License-Identifier: GPL-3.0-or-later

//! A generic archive-backed provider.
//!
//! `cotoroid-formats` does not depend on this crate. Its KEY/BIF, ERF/MOD/SAV
//! and RIM readers expose, per entry, a lowercased resref string, a raw `u16`
//! type id, and an offset and size in the container. [`ArchiveProvider`] is built
//! from exactly such entries (as [`RawEntry`]) plus an [`EntrySource`] that reads
//! byte ranges, and maps them to [`ResRef`] and [`ResourceType`]:
//!
//! * ids outside the registry become `Unknown(id)` and are kept (T1);
//! * names that are not valid resrefs (empty, longer than 16 bytes, containing
//!   NUL) are skipped with a [`DiagnosticCode::InvalidEntryName`] diagnostic;
//! * a key listed more than once resolves to the **last** entry (O5, O15).
//!
//! `size` never touches the source; `read` fetches only the entry's byte range
//! (a BIF or a 400 MB texture pack is never loaded whole).
//!
//! One provider is one container. For `chitin.key` build one provider per BIF
//! (id `chitin:<bif>`, kind [`ProviderKind::Chitin`]) from the KEY entries that
//! point into it, and return them in ascending BIF index order from
//! [`crate::ArchiveOpener::open_chitin`].

use std::fmt;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::Arc;

use crate::error::{Diagnostic, DiagnosticCode, ResourceError};
use crate::provider::{
    EntryIndex, ProviderId, ProviderKind, ResourceKey, ResourceProvider, Result,
};
use crate::resref::ResRef;
use crate::restype::ResourceType;

/// Reads byte ranges of one container.
pub trait EntrySource: fmt::Debug + Send + Sync {
    /// Reads exactly `size` bytes at `offset`.
    ///
    /// # Errors
    ///
    /// I/O errors, or a range outside the container.
    fn read_at(&self, offset: u64, size: u64) -> Result<Vec<u8>>;
}

/// An entry as the format readers describe it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawEntry {
    /// Resref text (already lowercased by the reader; it is normalised again).
    pub resref: String,
    /// Raw numeric type id.
    pub type_id: u16,
    /// Byte offset of the data in the container.
    pub offset: u64,
    /// Data size in bytes.
    pub size: u64,
}

impl RawEntry {
    /// Builds an entry.
    #[must_use]
    pub fn new(resref: impl Into<String>, type_id: u16, offset: u64, size: u64) -> Self {
        Self {
            resref: resref.into(),
            type_id,
            offset,
            size,
        }
    }
}

/// An [`EntrySource`] over a file, opened for each read (no handle is held, so
/// the provider is `Send + Sync` without locking).
#[derive(Debug, Clone)]
pub struct FileSource {
    path: PathBuf,
}

impl FileSource {
    /// A source for `path`; the file is not opened until the first read.
    #[must_use]
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }
}

impl EntrySource for FileSource {
    fn read_at(&self, offset: u64, size: u64) -> Result<Vec<u8>> {
        let ctx = || self.path.display().to_string();
        let mut file = File::open(&self.path).map_err(|e| ResourceError::io(ctx(), e))?;
        file.seek(SeekFrom::Start(offset))
            .map_err(|e| ResourceError::io(ctx(), e))?;
        let mut buf = Vec::new();
        file.take(size)
            .read_to_end(&mut buf)
            .map_err(|e| ResourceError::io(ctx(), e))?;
        if (buf.len() as u64) != size {
            return Err(ResourceError::Container {
                container: ctx(),
                message: format!("entry at {offset} of {size} bytes extends past the end"),
            });
        }
        Ok(buf)
    }
}

/// An [`EntrySource`] over bytes in memory (tests, synthetic archives).
#[derive(Debug, Clone)]
pub struct MemorySource {
    bytes: Vec<u8>,
}

impl MemorySource {
    /// A source over `bytes`.
    #[must_use]
    pub fn new(bytes: impl Into<Vec<u8>>) -> Self {
        Self {
            bytes: bytes.into(),
        }
    }
}

impl EntrySource for MemorySource {
    fn read_at(&self, offset: u64, size: u64) -> Result<Vec<u8>> {
        let out_of_range = || ResourceError::Container {
            container: "memory".into(),
            message: format!("range {offset}+{size} outside container"),
        };
        let start = usize::try_from(offset).map_err(|_| out_of_range())?;
        let end = start
            .checked_add(usize::try_from(size).map_err(|_| out_of_range())?)
            .ok_or_else(out_of_range)?;
        self.bytes
            .get(start..end)
            .map(<[u8]>::to_vec)
            .ok_or_else(out_of_range)
    }
}

/// A provider over one archive container.
#[derive(Debug, Clone)]
pub struct ArchiveProvider {
    id: ProviderId,
    kind: ProviderKind,
    source: Arc<dyn EntrySource>,
    /// Per key: `(offset, size, entry ordinal)`; the ordinal is the position in
    /// the input, reported by `locations`.
    index: EntryIndex<(u64, u64, usize)>,
    diagnostics: Vec<Diagnostic>,
}

impl ArchiveProvider {
    /// Indexes `entries` in container order. Later entries for the same key
    /// replace earlier ones (O5, O15).
    pub fn new(
        id: impl Into<ProviderId>,
        kind: ProviderKind,
        source: Arc<dyn EntrySource>,
        entries: impl IntoIterator<Item = RawEntry>,
    ) -> Self {
        let mut index = EntryIndex::new();
        let mut diagnostics = Vec::new();
        for (ordinal, e) in entries.into_iter().enumerate() {
            match ResRef::new(&e.resref) {
                Ok(resref) => {
                    let key = ResourceKey::new(resref, ResourceType::from_id(e.type_id));
                    index.insert(key, (e.offset, e.size, ordinal));
                }
                Err(err) => diagnostics.push(Diagnostic::new(
                    DiagnosticCode::InvalidEntryName,
                    format!("entry #{ordinal} (type {}): {err}", e.type_id),
                )),
            }
        }
        Self {
            id: id.into(),
            kind,
            source,
            index,
            diagnostics,
        }
    }

    /// Appends notes recorded by the code that built the entries (for example
    /// the chitin opener's KEY/BIF type disagreements).
    #[must_use]
    pub fn with_diagnostics(mut self, extra: impl IntoIterator<Item = Diagnostic>) -> Self {
        self.diagnostics.extend(extra);
        self
    }

    /// Keys that appeared more than once, with the number of replaced entries
    /// (probes P-KEYDUP and P-CAPDUP).
    #[must_use]
    pub fn duplicates(&self) -> &std::collections::BTreeMap<ResourceKey, usize> {
        self.index.duplicates()
    }
}

impl ResourceProvider for ArchiveProvider {
    fn id(&self) -> &ProviderId {
        &self.id
    }

    fn kind(&self) -> ProviderKind {
        self.kind
    }

    fn keys(&self) -> Result<Vec<ResourceKey>> {
        Ok(self.index.keys())
    }

    fn size(&self, key: &ResourceKey) -> Result<Option<u64>> {
        Ok(self.index.get(key).map(|(_, size, _)| *size))
    }

    fn read(&self, key: &ResourceKey) -> Result<Option<Vec<u8>>> {
        match self.index.get(key) {
            None => Ok(None),
            Some((offset, size, _)) => self.source.read_at(*offset, *size).map(Some),
        }
    }

    fn locations(&self, key: &ResourceKey) -> Vec<String> {
        self.index
            .get(key)
            .map(|(offset, size, ordinal)| vec![format!("entry #{ordinal} @{offset}+{size}")])
            .unwrap_or_default()
    }

    fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn provider(entries: Vec<RawEntry>) -> ArchiveProvider {
        ArchiveProvider::new(
            "t",
            ProviderKind::PatchErf,
            Arc::new(MemorySource::new(b"AAAABBBBCCCC".to_vec())),
            entries,
        )
    }

    #[test]
    fn maps_raw_ids_reads_ranges_and_keeps_unknown_ids() {
        let p = provider(vec![
            RawEntry::new("Foo", 2017, 0, 4),
            RawEntry::new("bar", 2011, 4, 4),
            RawEntry::new("weird", 60000, 8, 4),
        ]);
        let foo = ResourceKey::parse("foo.2da").unwrap();
        assert_eq!(p.read(&foo).unwrap().unwrap(), b"AAAA");
        assert_eq!(p.size(&foo).unwrap(), Some(4));
        let bar = ResourceKey::new(ResRef::new("bar").unwrap(), ResourceType::Mod);
        assert_eq!(p.read(&bar).unwrap().unwrap(), b"BBBB");
        let weird = ResourceKey::new(ResRef::new("weird").unwrap(), ResourceType::from_id(60000));
        assert_eq!(p.read(&weird).unwrap().unwrap(), b"CCCC");
        assert_eq!(p.keys().unwrap().len(), 3);
    }

    #[test]
    fn duplicates_last_wins_and_bad_names_are_skipped() {
        let p = provider(vec![
            RawEntry::new("x", 2017, 0, 4),
            RawEntry::new("x", 2017, 4, 4),
            RawEntry::new("", 2017, 0, 1),
            RawEntry::new("0123456789abcdefg", 2017, 0, 1),
        ]);
        let x = ResourceKey::parse("x.2da").unwrap();
        assert_eq!(p.read(&x).unwrap().unwrap(), b"BBBB");
        assert_eq!(p.duplicates()[&x], 1);
        assert_eq!(p.keys().unwrap().len(), 1);
        assert_eq!(p.diagnostics().len(), 2);
        assert!(
            p.diagnostics()
                .iter()
                .all(|d| d.code == DiagnosticCode::InvalidEntryName)
        );
    }

    #[test]
    fn out_of_range_entry_is_an_error_not_a_panic() {
        let p = provider(vec![RawEntry::new("x", 2017, 10, 100)]);
        let x = ResourceKey::parse("x.2da").unwrap();
        assert_eq!(p.size(&x).unwrap(), Some(100));
        assert!(p.read(&x).is_err());
        let huge = provider(vec![RawEntry::new("y", 2017, u64::MAX, u64::MAX)]);
        assert!(huge.read(&ResourceKey::parse("y.2da").unwrap()).is_err());
    }

    #[test]
    fn file_source_reads_only_the_range() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.bif");
        std::fs::write(&path, b"0123456789").unwrap();
        let s = FileSource::new(&path);
        assert_eq!(s.read_at(3, 4).unwrap(), b"3456");
        assert!(s.read_at(8, 4).is_err());
    }
}
