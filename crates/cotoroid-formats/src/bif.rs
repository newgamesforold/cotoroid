// SPDX-License-Identifier: GPL-3.0-or-later

//! BIFF V1 (`data/*.bif`): bulk resource storage addressed through a KEY.
//!
//! A BIF has no names. It holds a **variable resource table** of
//! `(id, offset, size, type)` rows followed by the resource data; the KEY
//! file says which `(resref, type)` lives in which row (see [`crate::key`]).
//!
//! # Reading without loading the file
//!
//! KotOR's BIFs are large (the biggest ones are well over 100 MB) and there
//! are dozens of them, but a game session touches a tiny fraction of the
//! bytes. The API is therefore split in two:
//!
//! * [`BifIndex`] holds only the 20-byte header and the 16-byte-per-resource
//!   table. It is built from a `Read + Seek` ([`BifIndex::parse_from`]),
//!   reading just those two ranges, or from a slice ([`BifIndex::parse`]).
//! * A resource is fetched by `offset + size` with
//!   [`BifIndex::read_resource`] (any `Read + Seek`) or borrowed from a slice
//!   with [`BifIndex::resource_slice`]. Nothing else is read.
//!
//! The access abstraction is `Read + Seek` rather than a memory map on
//! purpose: the workspace forbids `unsafe` (a map needs it), a mapped file
//! cannot be replaced or deleted on Windows while open and a truncated file
//! would fault instead of returning an error, whereas `Read + Seek` works the
//! same for a `File`, a `Cursor` (tests, fuzzing) and a network or archive
//! stream, and its failures are ordinary `Result`s.
//!
//! # Validation
//!
//! The index is built only if every resource extent (`offset + size`) lies
//! inside the file. The count of fixed resources must be zero (xoreos
//! rejects non-zero; reone and KotOR.js ignore the field; no KotOR BIF uses
//! it). Overlapping extents are accepted: the data is read-only, so sharing
//! is harmless to the reader.

use std::io::{Read, Seek};

use crate::archive::{
    ArchiveError, MAX_ENTRIES, SliceSource, Source, StreamSource, check_extent, check_magic,
    check_table, le32, read_extent, slice_extent, to_u32,
};

const FORMAT: &str = "BIF";

/// Size of the file header.
pub const HEADER_SIZE: usize = 20;
/// Size of a variable resource table row.
pub const ENTRY_SIZE: usize = 16;

/// One row of the variable resource table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BifEntry {
    /// The id stored in the row: in original BIFs the full KEY resource id,
    /// `(bif_index << 20) | row`. Readers ignore it (rows are addressed by
    /// position).
    pub id: u32,
    /// Byte offset of the data from the start of the file.
    pub offset: u32,
    /// Size of the data in bytes.
    pub size: u32,
    /// Resource type id as stored (32 bits in a BIF; 16 in a KEY).
    pub res_type: u32,
}

impl BifEntry {
    /// The type as the 16-bit id used by KEY, ERF and RIM, or `None` if the
    /// stored value does not fit.
    #[must_use]
    pub fn type_id(&self) -> Option<u16> {
        u16::try_from(self.res_type).ok()
    }
}

/// The index of a BIF: header and variable resource table, no data.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BifIndex {
    /// The variable resource table, in file order. Row `i` is the resource
    /// whose KEY resource index is `i`.
    pub entries: Vec<BifEntry>,
    /// Length of the file the index was read from; extents were validated
    /// against it.
    pub file_len: u64,
}

impl BifIndex {
    /// Index a BIF held in memory (or just its leading bytes: everything up
    /// to the end of the resource table must be present, and `file_len`
    /// gives the real size of the file for validating the extents).
    ///
    /// # Errors
    ///
    /// [`ArchiveError`] for a bad header, a table that does not fit or an
    /// extent outside `file_len`.
    pub fn parse_prefix(prefix: &[u8], file_len: u64) -> Result<Self, ArchiveError> {
        let mut src = SliceSource(prefix);
        Self::parse_source(&mut src, file_len)
    }

    /// Index a BIF held entirely in memory.
    ///
    /// # Errors
    ///
    /// As [`BifIndex::parse_prefix`].
    pub fn parse(data: &[u8]) -> Result<Self, ArchiveError> {
        Self::parse_prefix(data, u64::try_from(data.len()).unwrap_or(u64::MAX))
    }

    /// Index a BIF from a seekable reader, reading only the header and the
    /// resource table.
    ///
    /// # Errors
    ///
    /// [`ArchiveError`] as above, or [`ArchiveError::Io`] if reading fails.
    pub fn parse_from<R: Read + Seek>(reader: &mut R) -> Result<Self, ArchiveError> {
        let mut src = StreamSource::new(reader)?;
        let len = src.len();
        Self::parse_source(&mut src, len)
    }

    fn parse_source(src: &mut impl Source, file_len: u64) -> Result<Self, ArchiveError> {
        let header = src.region(FORMAT, "header", 0, HEADER_SIZE as u64);
        let header = match header {
            Ok(h) if h.len() == HEADER_SIZE => h.into_owned(),
            _ => {
                return Err(ArchiveError::TooShort {
                    format: FORMAT,
                    len: file_len.min(src.len()),
                });
            }
        };
        check_magic(FORMAT, &header, &[b"BIFF"], b"V1  ")?;
        let var_count = le32(&header, 8);
        let fixed_count = le32(&header, 12);
        let table_offset = le32(&header, 16);
        if fixed_count != 0 {
            return Err(ArchiveError::Malformed {
                format: FORMAT,
                reason: "fixed resources are not supported (count is not zero)",
            });
        }
        // The table must lie inside the real file even when only a prefix of
        // it is available to read.
        let n = check_table(
            FORMAT,
            "variable resource table",
            var_count,
            ENTRY_SIZE as u64,
            table_offset,
            file_len,
            MAX_ENTRIES,
        )?;
        let table = src.region(
            FORMAT,
            "variable resource table",
            u64::from(table_offset),
            (n * ENTRY_SIZE) as u64,
        )?;
        let mut entries = Vec::with_capacity(n);
        for (i, row) in table.as_chunks::<ENTRY_SIZE>().0.iter().enumerate() {
            let e = BifEntry {
                id: le32(row, 0),
                offset: le32(row, 4),
                size: le32(row, 8),
                res_type: le32(row, 12),
            };
            check_extent(FORMAT, i, e.offset, e.size, file_len)?;
            entries.push(e);
        }
        Ok(Self { entries, file_len })
    }

    /// Number of resources.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True if the BIF holds no resources.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The row with the given index (a KEY resource index).
    #[must_use]
    pub fn get(&self, index: usize) -> Option<&BifEntry> {
        self.entries.get(index)
    }

    /// Fetch one resource's bytes from a seekable reader (the file this index
    /// was built from). Reads exactly `size` bytes at `offset`.
    ///
    /// # Errors
    ///
    /// [`ArchiveError::NoSuchEntry`] for a bad index, [`ArchiveError::Io`] if
    /// the reader fails or is shorter than when it was indexed.
    pub fn read_resource<R: Read + Seek>(
        &self,
        reader: &mut R,
        index: usize,
    ) -> Result<Vec<u8>, ArchiveError> {
        let e = self.entry(index)?;
        read_extent(reader, e.offset, e.size)
    }

    /// Borrow one resource's bytes from the whole file in memory.
    ///
    /// # Errors
    ///
    /// [`ArchiveError::NoSuchEntry`] for a bad index,
    /// [`ArchiveError::EntryOutOfRange`] if `data` is shorter than the file
    /// that was indexed.
    pub fn resource_slice<'a>(
        &self,
        data: &'a [u8],
        index: usize,
    ) -> Result<&'a [u8], ArchiveError> {
        let e = self.entry(index)?;
        slice_extent(FORMAT, index, data, e.offset, e.size)
    }

    fn entry(&self, index: usize) -> Result<&BifEntry, ArchiveError> {
        self.entries.get(index).ok_or(ArchiveError::NoSuchEntry {
            index,
            count: self.entries.len(),
        })
    }
}

/// One resource of an in-memory BIF, for building fixtures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BifResource {
    /// Resource type id (32 bits in a BIF).
    pub res_type: u32,
    /// The data.
    pub data: Vec<u8>,
}

/// A whole BIF in memory: the writer used to build synthetic fixtures.
///
/// Layout: header, variable resource table (ids are the row indices), then
/// the data blocks back to back in table order, without padding. Original
/// BIFs may order or pad their data differently, so `to_bytes` of a parsed
/// original is **not** byte-identical; `parse(to_bytes(m)) == m` is.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Bif {
    /// The resources, in row order.
    pub resources: Vec<BifResource>,
}

impl Bif {
    /// Read every resource of a BIF into memory. The sum of the resource
    /// sizes may not exceed the input length (this bounds the allocation when
    /// extents overlap).
    ///
    /// # Errors
    ///
    /// As [`BifIndex::parse`], or [`ArchiveError::Malformed`] when resources
    /// overlap enough to exceed the input length in total.
    pub fn parse(data: &[u8]) -> Result<Self, ArchiveError> {
        let index = BifIndex::parse(data)?;
        let mut budget = u64::try_from(data.len()).unwrap_or(u64::MAX);
        let mut resources = Vec::with_capacity(index.len());
        for (i, e) in index.entries.iter().enumerate() {
            budget = budget
                .checked_sub(u64::from(e.size))
                .ok_or(ArchiveError::Malformed {
                    format: FORMAT,
                    reason: "resource sizes sum to more than the input (overlapping extents)",
                })?;
            resources.push(BifResource {
                res_type: e.res_type,
                data: index.resource_slice(data, i)?.to_vec(),
            });
        }
        Ok(Self { resources })
    }

    /// Serialise as the BIF at KEY file-table index 0: row ids are the row
    /// indices. See [`Bif::to_bytes_as`].
    ///
    /// # Errors
    ///
    /// [`ArchiveError::TooLarge`] if a count, size or offset exceeds 32 bits.
    pub fn to_bytes(&self) -> Result<Vec<u8>, ArchiveError> {
        self.to_bytes_as(0)
    }

    /// Serialise as the BIF at index `bif_index` of a KEY file table.
    ///
    /// In the original BIFs the id stored in each row is the **full KEY
    /// resource id** of that resource, `(bif_index << 20) | row` (verified on
    /// the reference installs: every row id equals the id of the KEY entry
    /// that points at it; PyKotor relies on it). The readers here ignore the
    /// field, so it only matters for byte-exactness.
    ///
    /// # Errors
    ///
    /// [`ArchiveError::TooLarge`] if a count, size or offset exceeds 32 bits.
    pub fn to_bytes_as(&self, bif_index: u32) -> Result<Vec<u8>, ArchiveError> {
        let count = to_u32(self.resources.len(), FORMAT, "resource count")?;
        let table_end = HEADER_SIZE + self.resources.len() * ENTRY_SIZE;
        let mut out = Vec::new();
        out.extend_from_slice(b"BIFFV1  ");
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&(HEADER_SIZE as u32).to_le_bytes());
        let mut offset = table_end;
        for (i, r) in self.resources.iter().enumerate() {
            let size = to_u32(r.data.len(), FORMAT, "resource size")?;
            let id = to_u32(i, FORMAT, "resource id")? | (bif_index << 20);
            out.extend_from_slice(&id.to_le_bytes());
            out.extend_from_slice(&to_u32(offset, FORMAT, "resource offset")?.to_le_bytes());
            out.extend_from_slice(&size.to_le_bytes());
            out.extend_from_slice(&r.res_type.to_le_bytes());
            offset += r.data.len();
        }
        to_u32(offset, FORMAT, "file size")?;
        for r in &self.resources {
            out.extend_from_slice(&r.data);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn sample() -> Bif {
        Bif {
            resources: vec![
                BifResource {
                    res_type: 2017,
                    data: b"first".to_vec(),
                },
                BifResource {
                    res_type: 3,
                    data: Vec::new(),
                },
                BifResource {
                    res_type: 2027,
                    data: vec![9; 40],
                },
            ],
        }
    }

    #[test]
    fn round_trip_and_random_access() {
        let bytes = sample().to_bytes().unwrap();
        assert_eq!(Bif::parse(&bytes).unwrap(), sample());

        let idx = BifIndex::parse(&bytes).unwrap();
        assert_eq!(idx.len(), 3);
        assert_eq!(idx.get(0).unwrap().type_id(), Some(2017));
        assert_eq!(idx.resource_slice(&bytes, 0).unwrap(), b"first");
        assert!(idx.resource_slice(&bytes, 1).unwrap().is_empty());
        assert_eq!(idx.resource_slice(&bytes, 2).unwrap(), &[9; 40][..]);

        let mut cur = Cursor::new(bytes.clone());
        let idx2 = BifIndex::parse_from(&mut cur).unwrap();
        assert_eq!(idx, idx2);
        assert_eq!(idx2.read_resource(&mut cur, 2).unwrap(), vec![9; 40]);
        assert!(matches!(
            idx2.read_resource(&mut cur, 3),
            Err(ArchiveError::NoSuchEntry { index: 3, count: 3 })
        ));
    }

    #[test]
    fn prefix_parse_validates_against_the_real_length() {
        let bytes = sample().to_bytes().unwrap();
        let table_end = HEADER_SIZE + 3 * ENTRY_SIZE;
        let idx = BifIndex::parse_prefix(&bytes[..table_end], bytes.len() as u64).unwrap();
        assert_eq!(idx, BifIndex::parse(&bytes).unwrap());
        // Pretend the file is shorter than the last extent.
        assert!(matches!(
            BifIndex::parse_prefix(&bytes[..table_end], (bytes.len() - 1) as u64),
            Err(ArchiveError::EntryOutOfRange { index: 2, .. })
        ));
    }

    #[test]
    fn row_ids_follow_the_key_convention() {
        let bytes = sample().to_bytes_as(3).unwrap();
        let idx = BifIndex::parse(&bytes).unwrap();
        assert_eq!(idx.entries[0].id, 3 << 20);
        assert_eq!(idx.entries[2].id, (3 << 20) | 2);
        // The ids do not affect what is read.
        assert_eq!(Bif::parse(&bytes).unwrap(), sample());
        assert_eq!(sample().to_bytes().unwrap()[20..24], 0u32.to_le_bytes());
    }

    #[test]
    fn empty_bif() {
        let bytes = Bif::default().to_bytes().unwrap();
        assert_eq!(bytes.len(), HEADER_SIZE);
        assert!(BifIndex::parse(&bytes).unwrap().is_empty());
    }

    #[test]
    fn rejects_bad_headers() {
        assert!(matches!(
            BifIndex::parse(b"BIFFV1"),
            Err(ArchiveError::TooShort { .. })
        ));
        let mut bytes = sample().to_bytes().unwrap();
        bytes[0] = b'X';
        assert!(matches!(
            BifIndex::parse(&bytes),
            Err(ArchiveError::BadSignature { .. })
        ));
        let mut bytes = sample().to_bytes().unwrap();
        bytes[5] = b'2';
        assert!(matches!(
            BifIndex::parse(&bytes),
            Err(ArchiveError::UnsupportedVersion { .. })
        ));
        let mut bytes = sample().to_bytes().unwrap();
        bytes[12] = 1; // fixed resource count
        assert!(matches!(
            BifIndex::parse(&bytes),
            Err(ArchiveError::Malformed { .. })
        ));
    }

    #[test]
    fn rejects_out_of_range_table_and_extents() {
        let good = sample().to_bytes().unwrap();
        // Table offset past the end.
        let mut bytes = good.clone();
        bytes[16..20].copy_from_slice(&(good.len() as u32).to_le_bytes());
        assert!(matches!(
            BifIndex::parse(&bytes),
            Err(ArchiveError::OutOfRange { .. })
        ));
        // Huge count.
        let mut bytes = good.clone();
        bytes[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(matches!(
            BifIndex::parse(&bytes),
            Err(ArchiveError::TooManyEntries { .. })
        ));
        // Truncated data: last extent now runs past the end.
        let short = &good[..good.len() - 1];
        assert!(matches!(
            BifIndex::parse(short),
            Err(ArchiveError::EntryOutOfRange { index: 2, .. })
        ));
        // Offset + size overflowing 32 bits.
        let mut bytes = good;
        bytes[HEADER_SIZE + 4..HEADER_SIZE + 8].copy_from_slice(&u32::MAX.to_le_bytes());
        bytes[HEADER_SIZE + 8..HEADER_SIZE + 12].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(matches!(
            BifIndex::parse(&bytes),
            Err(ArchiveError::EntryOutOfRange { index: 0, .. })
        ));
    }

    #[test]
    fn overlapping_extents_index_but_do_not_load_whole() {
        let mut bytes = sample().to_bytes().unwrap();
        // Point row 1 at row 0's data.
        let r0_off =
            u32::from_le_bytes(bytes[HEADER_SIZE + 4..HEADER_SIZE + 8].try_into().unwrap());
        let row1 = HEADER_SIZE + ENTRY_SIZE;
        bytes[row1 + 4..row1 + 8].copy_from_slice(&r0_off.to_le_bytes());
        bytes[row1 + 8..row1 + 12].copy_from_slice(&5u32.to_le_bytes());
        let idx = BifIndex::parse(&bytes).unwrap();
        assert_eq!(idx.resource_slice(&bytes, 1).unwrap(), b"first");
    }
}
