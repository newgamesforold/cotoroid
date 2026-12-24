// SPDX-License-Identifier: GPL-3.0-or-later

//! RIM V1.0 (`modules/*.rim`, `rims/*.rim`): the read-only module resource
//! archive.
//!
//! A RIM is simpler than an ERF: a 120-byte header, one table of 32-byte
//! entries carrying name, type, id, offset and size, then the data. There is
//! no description and no separate resource list. See
//! `specs/formats/erf-rim.md`.
//!
//! As with [`crate::erf`], [`RimIndex`] indexes without loading data (slice or
//! `Read + Seek`) and [`Rim`] is the in-memory model with a writer:
//! `Rim::parse(&m.to_bytes()?) == m`.
//!
//! # Byte-exactness against originals
//!
//! [`Rim::to_bytes`] writes the canonical layout: header, entries, data back
//! to back in table order; the 4 reserved bytes at offset 8, the 100 reserved
//! header bytes, the high half of each type word and the entry ids (written as
//! the entry index) are zero or derived. An original with the same layout is
//! reproduced byte for byte.

use std::io::{Read, Seek};

use crate::archive::{
    ArchiveError, MAX_ENTRIES, SliceSource, Source, StreamSource, check_extent, check_magic,
    check_table, le16, le32, read_extent, slice_extent, to_u32,
};
use crate::resref::{MAX_RESREF_LEN, ResRef16};

const FORMAT: &str = "RIM";

/// Size of the file header.
pub const HEADER_SIZE: usize = 120;
/// Size of an entry: resref, type, id, offset, size.
pub const ENTRY_SIZE: usize = 32;

/// One entry of an indexed RIM.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RimEntryInfo {
    /// Resource name, lowercased.
    pub resref: ResRef16,
    /// Raw resource type id (the low 16 bits of the entry's type word).
    pub res_type: u16,
    /// The high 16 bits of the entry's type word. Every reference ignores
    /// them and original files have zero; kept for diagnostics.
    pub res_type_high: u16,
    /// The entry's id as stored (conventionally the entry index).
    pub id: u32,
    /// Byte offset of the data from the start of the file.
    pub offset: u32,
    /// Size of the data in bytes.
    pub size: u32,
}

/// An indexed RIM: the entry table, no data.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RimIndex {
    /// Entries in file order, duplicates preserved.
    pub entries: Vec<RimEntryInfo>,
    /// Length of the file the index was read from; extents were validated
    /// against it.
    pub file_len: u64,
}

impl RimIndex {
    /// Index a RIM held in memory.
    ///
    /// # Errors
    ///
    /// [`ArchiveError`] if the header or the table is malformed or out of
    /// range, or a data extent lies outside the input. Never panics.
    pub fn parse(data: &[u8]) -> Result<Self, ArchiveError> {
        let mut src = SliceSource(data);
        Self::parse_source(&mut src)
    }

    /// Index a RIM from a seekable reader, reading only the header and the
    /// entry table.
    ///
    /// # Errors
    ///
    /// As [`RimIndex::parse`], or [`ArchiveError::Io`] if reading fails.
    pub fn parse_from<R: Read + Seek>(reader: &mut R) -> Result<Self, ArchiveError> {
        let mut src = StreamSource::new(reader)?;
        Self::parse_source(&mut src)
    }

    fn parse_source(src: &mut impl Source) -> Result<Self, ArchiveError> {
        let file_len = src.len();
        if file_len < HEADER_SIZE as u64 {
            return Err(ArchiveError::TooShort {
                format: FORMAT,
                len: file_len,
            });
        }
        let header = src
            .region(FORMAT, "header", 0, HEADER_SIZE as u64)?
            .into_owned();
        check_magic(FORMAT, &header, &[b"RIM "], b"V1.0")?;
        let count = le32(&header, 12);
        let offset = le32(&header, 16);
        let n = check_table(
            FORMAT,
            "entry table",
            count,
            ENTRY_SIZE as u64,
            offset,
            file_len,
            MAX_ENTRIES,
        )?;
        let table = src.region(
            FORMAT,
            "entry table",
            u64::from(offset),
            (n * ENTRY_SIZE) as u64,
        )?;
        let mut entries = Vec::with_capacity(n);
        for (i, row) in table.as_chunks::<ENTRY_SIZE>().0.iter().enumerate() {
            let mut slot = [0u8; MAX_RESREF_LEN];
            slot.copy_from_slice(row.get(..MAX_RESREF_LEN).unwrap_or(&[0; MAX_RESREF_LEN]));
            let e = RimEntryInfo {
                resref: ResRef16::from_raw(&slot),
                res_type: le16(row, 16),
                res_type_high: le16(row, 18),
                id: le32(row, 20),
                offset: le32(row, 24),
                size: le32(row, 28),
            };
            check_extent(FORMAT, i, e.offset, e.size, file_len)?;
            entries.push(e);
        }
        Ok(Self { entries, file_len })
    }

    /// Number of entries.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True if the RIM has no entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Indices of the entries named `(resref, res_type)`, in file order. More
    /// than one means a duplicate; the resolver decides which wins.
    pub fn find_all(&self, resref: ResRef16, res_type: u16) -> impl Iterator<Item = usize> + '_ {
        self.entries
            .iter()
            .enumerate()
            .filter(move |(_, e)| e.resref == resref && e.res_type == res_type)
            .map(|(i, _)| i)
    }

    /// Fetch one entry's bytes from a seekable reader (the file this index was
    /// built from). Reads exactly `size` bytes at `offset`.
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

    /// Borrow one entry's bytes from the whole archive in memory.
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

    fn entry(&self, index: usize) -> Result<&RimEntryInfo, ArchiveError> {
        self.entries.get(index).ok_or(ArchiveError::NoSuchEntry {
            index,
            count: self.entries.len(),
        })
    }
}

/// One resource of an in-memory RIM.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RimResource {
    /// Resource name, lowercased.
    pub resref: ResRef16,
    /// Raw resource type id.
    pub res_type: u16,
    /// The data.
    pub data: Vec<u8>,
}

/// A whole RIM in memory, with a writer.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Rim {
    /// Resources in table order, duplicates preserved.
    pub resources: Vec<RimResource>,
}

impl Rim {
    /// Append a resource.
    pub fn push(&mut self, resref: ResRef16, res_type: u16, data: Vec<u8>) {
        self.resources.push(RimResource {
            resref,
            res_type,
            data,
        });
    }

    /// Read a whole RIM into memory. The sum of the resource sizes may not
    /// exceed the input length (this bounds the allocation when extents
    /// overlap).
    ///
    /// # Errors
    ///
    /// As [`RimIndex::parse`], or [`ArchiveError::Malformed`] when entries
    /// overlap enough to exceed the input length in total.
    pub fn parse(data: &[u8]) -> Result<Self, ArchiveError> {
        let index = RimIndex::parse(data)?;
        let mut budget = u64::try_from(data.len()).unwrap_or(u64::MAX);
        let mut resources = Vec::with_capacity(index.len());
        for (i, e) in index.entries.iter().enumerate() {
            budget = budget
                .checked_sub(u64::from(e.size))
                .ok_or(ArchiveError::Malformed {
                    format: FORMAT,
                    reason: "resource sizes sum to more than the input (overlapping entries)",
                })?;
            resources.push(RimResource {
                resref: e.resref,
                res_type: e.res_type,
                data: index.resource_slice(data, i)?.to_vec(),
            });
        }
        Ok(Self { resources })
    }

    /// Serialise with the canonical layout (see the module documentation).
    ///
    /// # Errors
    ///
    /// [`ArchiveError::TooLarge`] if a count, size or offset exceeds 32 bits.
    pub fn to_bytes(&self) -> Result<Vec<u8>, ArchiveError> {
        let count = to_u32(self.resources.len(), FORMAT, "entry count")?;
        let off_data = HEADER_SIZE + self.resources.len() * ENTRY_SIZE;
        let data_len: usize = self.resources.iter().map(|r| r.data.len()).sum();
        to_u32(off_data + data_len, FORMAT, "file size")?;

        let mut out = Vec::with_capacity(off_data + data_len);
        out.extend_from_slice(b"RIM V1.0");
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&(HEADER_SIZE as u32).to_le_bytes());
        out.extend_from_slice(&[0u8; 100]);
        let mut offset = off_data;
        for (i, r) in self.resources.iter().enumerate() {
            out.extend_from_slice(&r.resref.to_raw());
            out.extend_from_slice(&u32::from(r.res_type).to_le_bytes());
            out.extend_from_slice(&to_u32(i, FORMAT, "entry id")?.to_le_bytes());
            out.extend_from_slice(&to_u32(offset, FORMAT, "resource offset")?.to_le_bytes());
            out.extend_from_slice(&to_u32(r.data.len(), FORMAT, "resource size")?.to_le_bytes());
            offset += r.data.len();
        }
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

    fn sample() -> Rim {
        let mut r = Rim::default();
        r.push(ResRef16::new("Room01").unwrap(), 3000, b"layout".to_vec());
        r.push(ResRef16::new("room01").unwrap(), 3000, b"again".to_vec());
        r.push(ResRef16::new("nothing").unwrap(), 3001, Vec::new());
        r
    }

    #[test]
    fn round_trip() {
        let m = sample();
        let bytes = m.to_bytes().unwrap();
        assert_eq!(&bytes[..8], b"RIM V1.0");
        let back = Rim::parse(&bytes).unwrap();
        assert_eq!(back, m);
        assert_eq!(back.to_bytes().unwrap(), bytes);
    }

    #[test]
    fn index_from_slice_and_reader_agree() {
        let bytes = sample().to_bytes().unwrap();
        let idx = RimIndex::parse(&bytes).unwrap();
        assert_eq!(idx.len(), 3);
        let dups: Vec<_> = idx
            .find_all(ResRef16::new("ROOM01").unwrap(), 3000)
            .collect();
        assert_eq!(dups, vec![0, 1]);
        assert_eq!(idx.resource_slice(&bytes, 0).unwrap(), b"layout");
        let mut cur = Cursor::new(bytes);
        let idx2 = RimIndex::parse_from(&mut cur).unwrap();
        assert_eq!(idx, idx2);
        assert_eq!(idx2.read_resource(&mut cur, 1).unwrap(), b"again");
        assert!(matches!(
            idx2.read_resource(&mut cur, 9),
            Err(ArchiveError::NoSuchEntry { index: 9, count: 3 })
        ));
    }

    #[test]
    fn empty_rim() {
        let bytes = Rim::default().to_bytes().unwrap();
        assert_eq!(bytes.len(), HEADER_SIZE);
        assert!(RimIndex::parse(&bytes).unwrap().is_empty());
        assert_eq!(Rim::parse(&bytes).unwrap(), Rim::default());
    }

    #[test]
    fn max_length_resref_and_type_high_bits() {
        let mut r = Rim::default();
        r.push(ResRef16::new("ABCDEFGHIJKLMNOP").unwrap(), 2017, vec![1]);
        let mut bytes = r.to_bytes().unwrap();
        // Set the (ignored) high half of the type word.
        bytes[HEADER_SIZE + 18] = 0xAB;
        let idx = RimIndex::parse(&bytes).unwrap();
        assert_eq!(idx.entries[0].res_type, 2017);
        assert_eq!(idx.entries[0].res_type_high, 0x00AB);
        assert_eq!(idx.entries[0].resref.as_bytes(), b"abcdefghijklmnop");
    }

    #[test]
    fn rejects_malformed_input() {
        assert!(matches!(
            RimIndex::parse(&[0u8; 119]),
            Err(ArchiveError::TooShort { .. })
        ));
        let good = sample().to_bytes().unwrap();
        let mut b = good.clone();
        b[0] = b'Z';
        assert!(matches!(
            RimIndex::parse(&b),
            Err(ArchiveError::BadSignature { .. })
        ));
        let mut b = good.clone();
        b[7] = b'1';
        assert!(matches!(
            RimIndex::parse(&b),
            Err(ArchiveError::UnsupportedVersion { .. })
        ));
        let mut b = good.clone();
        b[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(matches!(
            RimIndex::parse(&b),
            Err(ArchiveError::TooManyEntries { .. })
        ));
        let mut b = good.clone();
        b[16..20].copy_from_slice(&(good.len() as u32 - 8).to_le_bytes());
        assert!(matches!(
            RimIndex::parse(&b),
            Err(ArchiveError::OutOfRange { .. })
        ));
        assert!(matches!(
            RimIndex::parse(&good[..good.len() - 1]),
            Err(ArchiveError::EntryOutOfRange { .. })
        ));
    }

    #[test]
    fn overlapping_entries_index_but_owned_load_is_budgeted() {
        let mut m = Rim::default();
        for name in ["a", "b", "c", "d", "e"] {
            m.push(ResRef16::new(name).unwrap(), 1, vec![1; 100]);
        }
        let mut bytes = m.to_bytes().unwrap();
        let first = RimIndex::parse(&bytes).unwrap().entries[0].offset;
        for i in 0..5 {
            let at = HEADER_SIZE + i * ENTRY_SIZE;
            bytes[at + 24..at + 28].copy_from_slice(&first.to_le_bytes());
            bytes[at + 28..at + 32].copy_from_slice(&500u32.to_le_bytes());
        }
        let idx = RimIndex::parse(&bytes).unwrap();
        assert_eq!(idx.resource_slice(&bytes, 3).unwrap().len(), 500);
        assert!(matches!(
            Rim::parse(&bytes),
            Err(ArchiveError::Malformed { .. })
        ));
    }
}
