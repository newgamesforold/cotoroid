// SPDX-License-Identifier: GPL-3.0-or-later

//! ERF V1.0 and its relatives `MOD`, `SAV` and `HAK` (same layout, different
//! signature): the general-purpose resource archive.
//!
//! KotOR uses it for modules (`modules/*.mod`, K1CP), dialogue archives
//! (`*_dlg.erf`), texture packs (`TexturePacks/*.erf`), `patch.erf`, `lips`
//! (`lips/*.mod`) and save games (`.sav`). The layout is a 160-byte header
//! followed by a localized description, a key list (name and type), a
//! resource list (offset and size) and the data. See
//! `specs/formats/erf-rim.md` for the byte layout and the sources.
//!
//! Two views are provided:
//!
//! * [`ErfIndex`]: header, description and tables **without data**. Built from
//!   a slice or any `Read + Seek` ([`ErfIndex::parse_from`]); resources are
//!   fetched one at a time by `offset + size`
//!   ([`ErfIndex::read_resource`], [`ErfIndex::resource_slice`]). Use this to
//!   serve resources from big archives (the texture packs are hundreds of
//!   megabytes).
//! * [`Erf`]: the whole archive in memory, with a writer
//!   ([`Erf::to_bytes`]). Used for synthetic fixtures and for save round
//!   trips: `Erf::parse(&m.to_bytes()?) == m`.
//!
//! # Byte-exactness against originals
//!
//! [`Erf::to_bytes`] lays the file out canonically: header, description,
//! key list, resource list, data back to back in table order. The key list's
//! resource id is the entry index, the unused key field and the 116 reserved
//! header bytes are zero, and the description offset is always 160. An
//! original archive that does the same is reproduced byte for byte; others
//! differ in those bytes or in the order and padding of the data, but
//! re-reading the written file yields an equal model.
//!
//! Versions other than `V1.0` (`V1.1` of Neverwinter Nights 2 and the
//! Dragon Age variants) are rejected.

use std::io::{Read, Seek};

use crate::archive::{
    ArchiveError, MAX_ENTRIES, SliceSource, Source, StreamSource, check_extent, check_magic,
    check_table, le16, le32, read_extent, slice_extent, to_u32,
};
use crate::resref::{MAX_RESREF_LEN, ResRef16};
use crate::text;

const FORMAT: &str = "ERF";

/// Size of the file header.
pub const HEADER_SIZE: usize = 160;
/// Size of a key list entry: resref, resource id, type, unused.
pub const KEY_ENTRY_SIZE: usize = 24;
/// Size of a resource list entry: offset, size.
pub const RES_ENTRY_SIZE: usize = 8;

/// Which signature the archive carries; the layout is the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[non_exhaustive]
pub enum ErfKind {
    /// `ERF `: generic archive (texture packs, `patch.erf`, `*_dlg.erf`).
    #[default]
    Erf,
    /// `MOD `: module archive (and `lips/*.mod`).
    Mod,
    /// `SAV `: save-game archive.
    Sav,
    /// `HAK `: Neverwinter Nights hak pack; accepted for completeness.
    Hak,
}

impl ErfKind {
    /// The four signature bytes.
    #[must_use]
    pub fn signature(self) -> [u8; 4] {
        match self {
            Self::Erf => *b"ERF ",
            Self::Mod => *b"MOD ",
            Self::Sav => *b"SAV ",
            Self::Hak => *b"HAK ",
        }
    }

    /// The kind for a signature, if it is one of the four.
    #[must_use]
    pub fn from_signature(sig: [u8; 4]) -> Option<Self> {
        match &sig {
            b"ERF " => Some(Self::Erf),
            b"MOD " => Some(Self::Mod),
            b"SAV " => Some(Self::Sav),
            b"HAK " => Some(Self::Hak),
            _ => None,
        }
    }
}

/// One entry of the localized description.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalizedString {
    /// `language * 2 + gender`, as in a GFF `CExoLocString`.
    pub id: u32,
    /// The text, decoded as Windows-1252 regardless of language (bytes are
    /// preserved exactly; see [`crate::text`]). Stored without a terminator
    /// unless the file carries one.
    pub text: String,
}

/// Everything in an ERF header and description except the tables.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ErfHeader {
    /// The signature.
    pub kind: ErfKind,
    /// Build year as stored (years since 1900).
    pub build_year: u32,
    /// Build day as stored (day of year).
    pub build_day: u32,
    /// String reference of the description (`0xFFFFFFFF` = none).
    pub description_strref: u32,
    /// The localized description strings.
    pub descriptions: Vec<LocalizedString>,
}

/// One key/resource pair of an indexed archive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ErfEntryInfo {
    /// Resource name, lowercased.
    pub resref: ResRef16,
    /// Raw resource type id.
    pub res_type: u16,
    /// Byte offset of the data from the start of the file.
    pub offset: u32,
    /// Size of the data in bytes.
    pub size: u32,
    /// The "resource id" field of the key entry as stored. Writers store the
    /// entry index; readers pair key and resource entries by position (as
    /// xoreos does) and keep this only for diagnostics.
    pub key_id: u32,
}

/// An indexed ERF: header, description and entry tables, no data.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ErfIndex {
    /// Header and description.
    pub header: ErfHeader,
    /// Entries in file order, duplicates preserved.
    pub entries: Vec<ErfEntryInfo>,
    /// Length of the file the index was read from; extents were validated
    /// against it.
    pub file_len: u64,
}

impl ErfIndex {
    /// Index an archive held in memory.
    ///
    /// # Errors
    ///
    /// [`ArchiveError`] if the header or a table is malformed or out of
    /// range, or a data extent lies outside the input. Never panics.
    pub fn parse(data: &[u8]) -> Result<Self, ArchiveError> {
        let mut src = SliceSource(data);
        Self::parse_source(&mut src)
    }

    /// Index an archive from a seekable reader, reading only the header, the
    /// description and the two tables.
    ///
    /// # Errors
    ///
    /// As [`ErfIndex::parse`], or [`ArchiveError::Io`] if reading fails.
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
        let sig = check_magic(
            FORMAT,
            &header,
            &[b"ERF ", b"MOD ", b"SAV ", b"HAK "],
            b"V1.0",
        )?;
        let kind = ErfKind::from_signature(sig).ok_or(ArchiveError::BadSignature {
            format: FORMAT,
            found: sig,
        })?;
        let lang_count = le32(&header, 8);
        let desc_size = le32(&header, 12);
        let entry_count = le32(&header, 16);
        let off_desc = le32(&header, 20);
        let off_keys = le32(&header, 24);
        let off_res = le32(&header, 28);
        let build_year = le32(&header, 32);
        let build_day = le32(&header, 36);
        let description_strref = le32(&header, 40);

        let descriptions = if lang_count == 0 || off_desc == 0 || off_desc == u32::MAX {
            Vec::new()
        } else {
            let region = src.region(
                FORMAT,
                "localized description",
                u64::from(off_desc),
                u64::from(desc_size),
            )?;
            parse_descriptions(&region, lang_count)?
        };

        let n = check_table(
            FORMAT,
            "key list",
            entry_count,
            KEY_ENTRY_SIZE as u64,
            off_keys,
            file_len,
            MAX_ENTRIES,
        )?;
        check_table(
            FORMAT,
            "resource list",
            entry_count,
            RES_ENTRY_SIZE as u64,
            off_res,
            file_len,
            MAX_ENTRIES,
        )?;

        let mut entries = Vec::with_capacity(n);
        {
            let keys = src.region(
                FORMAT,
                "key list",
                u64::from(off_keys),
                (n * KEY_ENTRY_SIZE) as u64,
            )?;
            for row in keys.as_chunks::<KEY_ENTRY_SIZE>().0 {
                let mut slot = [0u8; MAX_RESREF_LEN];
                slot.copy_from_slice(row.get(..MAX_RESREF_LEN).unwrap_or(&[0; MAX_RESREF_LEN]));
                entries.push(ErfEntryInfo {
                    resref: ResRef16::from_raw(&slot),
                    key_id: le32(row, 16),
                    res_type: le16(row, 20),
                    offset: 0,
                    size: 0,
                });
            }
        }
        let res = src.region(
            FORMAT,
            "resource list",
            u64::from(off_res),
            (n * RES_ENTRY_SIZE) as u64,
        )?;
        for (i, (entry, row)) in entries
            .iter_mut()
            .zip(res.as_chunks::<RES_ENTRY_SIZE>().0)
            .enumerate()
        {
            entry.offset = le32(row, 0);
            entry.size = le32(row, 4);
            check_extent(FORMAT, i, entry.offset, entry.size, file_len)?;
        }

        Ok(Self {
            header: ErfHeader {
                kind,
                build_year,
                build_day,
                description_strref,
                descriptions,
            },
            entries,
            file_len,
        })
    }

    /// Number of entries.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True if the archive has no entries.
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

    fn entry(&self, index: usize) -> Result<&ErfEntryInfo, ArchiveError> {
        self.entries.get(index).ok_or(ArchiveError::NoSuchEntry {
            index,
            count: self.entries.len(),
        })
    }
}

fn parse_descriptions(region: &[u8], count: u32) -> Result<Vec<LocalizedString>, ArchiveError> {
    let bad = |reason| ArchiveError::Malformed {
        format: FORMAT,
        reason,
    };
    let count = usize::try_from(count).map_err(|_| bad("description count is too large"))?;
    // Each substring takes at least 8 bytes, so this bounds the allocation.
    if count > region.len() / 8 {
        return Err(bad("description count does not fit its region"));
    }
    let mut out = Vec::with_capacity(count);
    let mut pos = 0usize;
    for _ in 0..count {
        let end_head = pos + 8;
        let head = region
            .get(pos..end_head)
            .ok_or_else(|| bad("localized description is truncated"))?;
        let id = le32(head, 0);
        let len = usize::try_from(le32(head, 4)).unwrap_or(usize::MAX);
        let body = region
            .get(end_head..)
            .and_then(|r| r.get(..len))
            .ok_or_else(|| bad("localized description string runs past its region"))?;
        out.push(LocalizedString {
            id,
            text: text::decode(body),
        });
        pos = end_head + len;
    }
    Ok(out)
}

/// One resource of an in-memory archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErfResource {
    /// Resource name, lowercased.
    pub resref: ResRef16,
    /// Raw resource type id.
    pub res_type: u16,
    /// The data.
    pub data: Vec<u8>,
}

/// A whole ERF in memory, with a writer.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Erf {
    /// Header and description.
    pub header: ErfHeader,
    /// Resources in table order, duplicates preserved.
    pub resources: Vec<ErfResource>,
}

impl Erf {
    /// An empty archive of the given kind.
    #[must_use]
    pub fn new(kind: ErfKind) -> Self {
        Self {
            header: ErfHeader {
                kind,
                description_strref: u32::MAX,
                ..ErfHeader::default()
            },
            resources: Vec::new(),
        }
    }

    /// Append a resource.
    pub fn push(&mut self, resref: ResRef16, res_type: u16, data: Vec<u8>) {
        self.resources.push(ErfResource {
            resref,
            res_type,
            data,
        });
    }

    /// Read a whole archive into memory. The sum of the resource sizes may not
    /// exceed the input length (this bounds the allocation when extents
    /// overlap).
    ///
    /// # Errors
    ///
    /// As [`ErfIndex::parse`], or [`ArchiveError::Malformed`] when entries
    /// overlap enough to exceed the input length in total.
    pub fn parse(data: &[u8]) -> Result<Self, ArchiveError> {
        let index = ErfIndex::parse(data)?;
        let mut budget = u64::try_from(data.len()).unwrap_or(u64::MAX);
        let mut resources = Vec::with_capacity(index.len());
        for (i, e) in index.entries.iter().enumerate() {
            budget = budget
                .checked_sub(u64::from(e.size))
                .ok_or(ArchiveError::Malformed {
                    format: FORMAT,
                    reason: "resource sizes sum to more than the input (overlapping entries)",
                })?;
            resources.push(ErfResource {
                resref: e.resref,
                res_type: e.res_type,
                data: index.resource_slice(data, i)?.to_vec(),
            });
        }
        Ok(Self {
            header: index.header,
            resources,
        })
    }

    /// Serialise with the canonical layout (see the module documentation).
    ///
    /// # Errors
    ///
    /// [`ArchiveError::TooLarge`] if a count, size or offset exceeds 32 bits,
    /// [`ArchiveError::Unwritable`] if a description string has a character
    /// with no Windows-1252 byte.
    pub fn to_bytes(&self) -> Result<Vec<u8>, ArchiveError> {
        let mut desc = Vec::new();
        for s in &self.header.descriptions {
            let bytes = text::encode(&s.text).map_err(|_| ArchiveError::Unwritable {
                what: "ERF description",
                reason: "contains a character with no Windows-1252 byte",
            })?;
            desc.extend_from_slice(&s.id.to_le_bytes());
            desc.extend_from_slice(
                &to_u32(bytes.len(), FORMAT, "description string")?.to_le_bytes(),
            );
            desc.extend_from_slice(&bytes);
        }
        let count = to_u32(self.resources.len(), FORMAT, "entry count")?;
        let lang_count = to_u32(self.header.descriptions.len(), FORMAT, "description count")?;
        let off_keys = HEADER_SIZE + desc.len();
        let off_res = off_keys + self.resources.len() * KEY_ENTRY_SIZE;
        let off_data = off_res + self.resources.len() * RES_ENTRY_SIZE;
        let data_len: usize = self.resources.iter().map(|r| r.data.len()).sum();
        to_u32(off_data + data_len, FORMAT, "file size")?;

        let mut out = Vec::with_capacity(off_data + data_len);
        out.extend_from_slice(&self.header.kind.signature());
        out.extend_from_slice(b"V1.0");
        out.extend_from_slice(&lang_count.to_le_bytes());
        out.extend_from_slice(&to_u32(desc.len(), FORMAT, "description size")?.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&(HEADER_SIZE as u32).to_le_bytes());
        out.extend_from_slice(&to_u32(off_keys, FORMAT, "key list offset")?.to_le_bytes());
        out.extend_from_slice(&to_u32(off_res, FORMAT, "resource list offset")?.to_le_bytes());
        out.extend_from_slice(&self.header.build_year.to_le_bytes());
        out.extend_from_slice(&self.header.build_day.to_le_bytes());
        out.extend_from_slice(&self.header.description_strref.to_le_bytes());
        out.extend_from_slice(&[0u8; 116]);
        out.extend_from_slice(&desc);

        for (i, r) in self.resources.iter().enumerate() {
            out.extend_from_slice(&r.resref.to_raw());
            out.extend_from_slice(&to_u32(i, FORMAT, "resource id")?.to_le_bytes());
            out.extend_from_slice(&r.res_type.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
        }
        let mut offset = off_data;
        for r in &self.resources {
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

    fn sample() -> Erf {
        let mut e = Erf::new(ErfKind::Mod);
        e.header.build_year = 120;
        e.header.build_day = 200;
        e.header.descriptions = vec![LocalizedString {
            id: 0,
            text: "A module".into(),
        }];
        e.push(ResRef16::new("Alpha").unwrap(), 2017, b"one".to_vec());
        e.push(ResRef16::new("alpha").unwrap(), 2017, b"two".to_vec());
        e.push(ResRef16::new("empty").unwrap(), 3, Vec::new());
        e
    }

    #[test]
    fn round_trip_all_kinds() {
        for kind in [ErfKind::Erf, ErfKind::Mod, ErfKind::Sav, ErfKind::Hak] {
            let mut m = sample();
            m.header.kind = kind;
            let bytes = m.to_bytes().unwrap();
            assert_eq!(&bytes[..4], &kind.signature());
            let back = Erf::parse(&bytes).unwrap();
            assert_eq!(back, m);
            assert_eq!(back.to_bytes().unwrap(), bytes);
        }
    }

    #[test]
    fn index_from_slice_and_reader_agree() {
        let bytes = sample().to_bytes().unwrap();
        let idx = ErfIndex::parse(&bytes).unwrap();
        assert_eq!(idx.len(), 3);
        // Uppercase input names are lowercased, so both are one name.
        let dups: Vec<_> = idx
            .find_all(ResRef16::new("ALPHA").unwrap(), 2017)
            .collect();
        assert_eq!(dups, vec![0, 1]);
        assert_eq!(idx.resource_slice(&bytes, 1).unwrap(), b"two");

        let mut cur = Cursor::new(bytes.clone());
        let idx2 = ErfIndex::parse_from(&mut cur).unwrap();
        assert_eq!(idx, idx2);
        assert_eq!(idx2.read_resource(&mut cur, 0).unwrap(), b"one");
        assert!(idx2.read_resource(&mut cur, 2).unwrap().is_empty());
    }

    #[test]
    fn empty_archive() {
        let m = Erf::new(ErfKind::Erf);
        let bytes = m.to_bytes().unwrap();
        assert_eq!(bytes.len(), HEADER_SIZE);
        assert_eq!(Erf::parse(&bytes).unwrap(), m);
    }

    #[test]
    fn max_length_resref() {
        let mut m = Erf::new(ErfKind::Erf);
        m.push(ResRef16::new("ABCDEFGHIJKLMNOP").unwrap(), 1, vec![7]);
        let back = Erf::parse(&m.to_bytes().unwrap()).unwrap();
        assert_eq!(back.resources[0].resref.as_bytes(), b"abcdefghijklmnop");
    }

    #[test]
    fn rejects_bad_headers() {
        assert!(matches!(
            ErfIndex::parse(&[0u8; 100]),
            Err(ArchiveError::TooShort { .. })
        ));
        let good = sample().to_bytes().unwrap();
        let mut b = good.clone();
        b[0] = b'X';
        assert!(matches!(
            ErfIndex::parse(&b),
            Err(ArchiveError::BadSignature { .. })
        ));
        let mut b = good.clone();
        b[6] = b'1'; // V1.1
        assert!(matches!(
            ErfIndex::parse(&b),
            Err(ArchiveError::UnsupportedVersion { .. })
        ));
        // Entry count huge.
        let mut b = good.clone();
        b[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(matches!(
            ErfIndex::parse(&b),
            Err(ArchiveError::TooManyEntries { .. })
        ));
        // Key list offset past the end.
        let mut b = good.clone();
        b[24..28].copy_from_slice(&(good.len() as u32).to_le_bytes());
        assert!(matches!(
            ErfIndex::parse(&b),
            Err(ArchiveError::OutOfRange { .. })
        ));
        // Truncated: the last extent is cut.
        assert!(matches!(
            ErfIndex::parse(&good[..good.len() - 1]),
            Err(ArchiveError::EntryOutOfRange { .. })
        ));
    }

    #[test]
    fn description_errors() {
        let good = sample().to_bytes().unwrap();
        // Description size too small for the string it holds.
        let mut b = good.clone();
        b[12..16].copy_from_slice(&10u32.to_le_bytes());
        assert!(matches!(
            ErfIndex::parse(&b),
            Err(ArchiveError::Malformed { .. })
        ));
        // Language count larger than the region can hold.
        let mut b = good;
        b[8..12].copy_from_slice(&1000u32.to_le_bytes());
        assert!(matches!(
            ErfIndex::parse(&b),
            Err(ArchiveError::Malformed { .. })
        ));
    }

    #[test]
    fn absent_description_offsets_are_tolerated() {
        for off in [0u32, u32::MAX] {
            let mut b = sample().to_bytes().unwrap();
            b[20..24].copy_from_slice(&off.to_le_bytes());
            assert!(ErfIndex::parse(&b).unwrap().header.descriptions.is_empty());
        }
    }

    #[test]
    fn overlapping_entries_index_but_owned_load_is_budgeted() {
        let mut m = Erf::new(ErfKind::Erf);
        for name in ["a", "b", "c", "d", "e"] {
            m.push(ResRef16::new(name).unwrap(), 1, vec![1; 100]);
        }
        let mut bytes = m.to_bytes().unwrap();
        let idx = ErfIndex::parse(&bytes).unwrap();
        let first = idx.entries[0].offset;
        let res_list = HEADER_SIZE + 5 * KEY_ENTRY_SIZE;
        // Make every entry cover all 500 data bytes: 2500 bytes of extents in
        // an input of 820 bytes.
        for i in 0..5 {
            let at = res_list + i * RES_ENTRY_SIZE;
            bytes[at..at + 4].copy_from_slice(&first.to_le_bytes());
            bytes[at + 4..at + 8].copy_from_slice(&500u32.to_le_bytes());
        }
        let idx = ErfIndex::parse(&bytes).unwrap();
        assert_eq!(idx.resource_slice(&bytes, 4).unwrap().len(), 500);
        assert!(matches!(
            Erf::parse(&bytes),
            Err(ArchiveError::Malformed { .. })
        ));
    }
}
