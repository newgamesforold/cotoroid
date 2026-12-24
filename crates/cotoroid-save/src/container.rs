// SPDX-License-Identifier: GPL-3.0-or-later

//! The ERF container of `SAVEGAME.sav` and of the module archives nested in
//! it, read as **untrusted input** and written back canonically.
//!
//! `cotoroid-formats` already has a general ERF reader; this one is the strict
//! variant the save reader needs (`specs/saves.md` sections 6.1 and 8):
//!
//! * the raw 16-byte key names are kept with their case, so a rewrite can be
//!   **byte-identical** (the formats crate lowercases names);
//! * localized strings and other versions are `Unsupported`;
//! * every quantity taken from the header is validated with checked
//!   arithmetic against the real input length before anything is allocated:
//!   entry count, both table extents, every entry extent, the per-resource
//!   size and the sum of all sizes (which bounds overlap amplification to a
//!   factor of one);
//! * two views: [`ErfTables`] (header and tables, data stays in the reader,
//!   used for the big outer file) and [`ErfArchive`] (everything in memory,
//!   with [`ErfArchive::to_bytes`]).
//!
//! # Byte-exact rewrite
//!
//! [`ErfArchive::to_bytes`] writes: the 160-byte header (kind, `V1.0`, no
//! localized strings, tables at 160 and `160 + 24n`, build year and day and
//! description strref copied, 116 zero bytes), the key list (raw name,
//! resource id = index, type, zero), the resource list, then the data back to
//! back in table order. An archive laid out like that is reproduced byte for
//! byte; [`ErfTables::canonical`] says whether a parsed archive was. All 224
//! owner saves and 4,619 nested archives were laid out like that when the
//! format was surveyed.

use std::io::{Read, Seek, SeekFrom};

use cotoroid_formats::erf::ErfKind;
use cotoroid_formats::resref::{MAX_RESREF_LEN, ResRef16};
use cotoroid_formats::text;

use crate::error::{ContainerError, Warning};
use crate::limits::{MAX_ERF_DEPTH, MAX_NESTED_ENTRIES, MAX_OUTER_ENTRIES, MAX_RESOURCE_BYTES};

/// Size of the ERF header.
pub const HEADER_SIZE: usize = 160;
/// Size of a key list entry.
pub const KEY_ENTRY_SIZE: usize = 24;
/// Size of a resource list entry.
pub const RES_ENTRY_SIZE: usize = 8;

/// Resource type id of a nested module archive (`sav`).
pub const TYPE_SAV: u16 = 2057;
/// Resource type id of `res` (inventory).
pub const TYPE_RES: u16 = 0;
/// Resource type id of `ifo`.
pub const TYPE_IFO: u16 = 2014;
/// Resource type id of `fac` (factions).
pub const TYPE_FAC: u16 = 2038;
/// Resource type id of `utc` (creature).
pub const TYPE_UTC: u16 = 2027;
/// Resource type id of `are` (area).
pub const TYPE_ARE: u16 = 2012;
/// Resource type id of `git` (dynamic area state).
pub const TYPE_GIT: u16 = 2023;

/// Per-level limits of the container reader.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ErfLimits {
    /// Most entries a table may declare.
    pub max_entries: usize,
    /// Largest single resource in bytes.
    pub max_resource_bytes: u64,
}

impl ErfLimits {
    /// The limits for an archive at `depth` (1 is `SAVEGAME.sav`).
    #[must_use]
    pub const fn for_depth(depth: usize) -> Self {
        Self {
            max_entries: if depth <= 1 {
                MAX_OUTER_ENTRIES
            } else {
                MAX_NESTED_ENTRIES
            },
            max_resource_bytes: MAX_RESOURCE_BYTES,
        }
    }
}

/// Header fields that survive a rewrite.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ErfHeader {
    /// The signature.
    pub kind: ErfKind,
    /// Build year as stored (years since 1900).
    pub build_year: u32,
    /// Build day as stored.
    pub build_day: u32,
    /// Description string reference as stored.
    pub description_strref: u32,
}

/// One key/resource pair of the table view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntryInfo {
    /// The 16 name bytes as stored (case and any bytes after the first NUL
    /// kept, for a byte-exact rewrite).
    pub raw_name: [u8; MAX_RESREF_LEN],
    /// Raw resource type id.
    pub res_type: u16,
    /// Offset of the data from the start of the archive.
    pub offset: u32,
    /// Size of the data.
    pub size: u32,
}

impl EntryInfo {
    /// The name as a lowercased resref (bytes up to the first NUL).
    #[must_use]
    pub fn resref(&self) -> ResRef16 {
        ResRef16::from_raw(&self.raw_name)
    }

    /// The lowercased name as text.
    #[must_use]
    pub fn name(&self) -> String {
        name_text(&self.raw_name)
    }
}

pub(crate) fn name_text(raw: &[u8; MAX_RESREF_LEN]) -> String {
    text::decode(ResRef16::from_raw(raw).as_bytes())
}

/// Header and entry tables of an archive, without data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErfTables {
    /// Header fields.
    pub header: ErfHeader,
    /// Entries in table order, duplicates preserved.
    pub entries: Vec<EntryInfo>,
    /// Length of the archive the tables were read from.
    pub file_len: u64,
    /// Non-fatal observations (duplicate names).
    pub warnings: Vec<Warning>,
    canonical: bool,
}

fn le32(buf: &[u8], at: usize) -> u32 {
    buf.get(at..at + 4)
        .and_then(|s| <[u8; 4]>::try_from(s).ok())
        .map_or(0, u32::from_le_bytes)
}

fn le16(buf: &[u8], at: usize) -> u16 {
    buf.get(at..at + 2)
        .and_then(|s| <[u8; 2]>::try_from(s).ok())
        .map_or(0, u16::from_le_bytes)
}

fn read_at<R: Read + Seek>(r: &mut R, offset: u64, len: usize) -> Result<Vec<u8>, ContainerError> {
    r.seek(SeekFrom::Start(offset))?;
    let mut buf = vec![0u8; len];
    r.read_exact(&mut buf)?;
    Ok(buf)
}

impl ErfTables {
    /// Read header and tables from a seekable input.
    ///
    /// # Errors
    ///
    /// [`ContainerError`] for anything malformed, unsupported or over a limit.
    /// Never panics and never allocates more than the tables (at most
    /// `32 * limits.max_entries` bytes) before they are validated.
    pub fn read<R: Read + Seek>(r: &mut R, limits: ErfLimits) -> Result<Self, ContainerError> {
        let file_len = r.seek(SeekFrom::End(0))?;
        if file_len < HEADER_SIZE as u64 {
            return Err(ContainerError::TooShort { len: file_len });
        }
        let header = read_at(r, 0, HEADER_SIZE)?;
        let mut sig = [0u8; 4];
        sig.copy_from_slice(header.get(..4).unwrap_or(&[0; 4]));
        let kind =
            ErfKind::from_signature(sig).ok_or(ContainerError::BadSignature { found: sig })?;
        let mut ver = [0u8; 4];
        ver.copy_from_slice(header.get(4..8).unwrap_or(&[0; 4]));
        if &ver != b"V1.0" {
            return Err(ContainerError::UnsupportedVersion { found: ver });
        }
        if le32(&header, 8) != 0 || le32(&header, 12) != 0 {
            return Err(ContainerError::Unsupported {
                what: "localized strings",
            });
        }
        let count = u64::from(le32(&header, 16));
        if count > limits.max_entries as u64 {
            return Err(ContainerError::TooManyEntries {
                count,
                max: limits.max_entries,
            });
        }
        let n = usize::try_from(count).unwrap_or(0);
        let off_keys = u64::from(le32(&header, 24));
        let off_res = u64::from(le32(&header, 28));
        let key_len = count * KEY_ENTRY_SIZE as u64;
        let res_len = count * RES_ENTRY_SIZE as u64;
        let table_ok = |what: &'static str, off: u64, len: u64| match off.checked_add(len) {
            Some(end) if off >= HEADER_SIZE as u64 && end <= file_len => Ok(()),
            _ => Err(ContainerError::TableOutOfRange {
                what,
                offset: off,
                len,
                file_len,
            }),
        };
        table_ok("key list", off_keys, key_len)?;
        table_ok("resource list", off_res, res_len)?;
        if count > 0 && off_keys < off_res + res_len && off_res < off_keys + key_len {
            return Err(ContainerError::TablesOverlap);
        }

        let keys = read_at(r, off_keys, n * KEY_ENTRY_SIZE)?;
        let res = read_at(r, off_res, n * RES_ENTRY_SIZE)?;
        let mut entries = Vec::with_capacity(n);
        let mut canonical = off_keys == HEADER_SIZE as u64
            && u64::from(le32(&header, 20)) == HEADER_SIZE as u64
            && off_res == off_keys + key_len
            && header
                .get(44..)
                .is_none_or(|rest| rest.iter().all(|&b| b == 0));
        let mut next_offset = off_res + res_len;
        let mut sum: u64 = 0;
        for (i, (k, v)) in keys
            .as_chunks::<KEY_ENTRY_SIZE>()
            .0
            .iter()
            .zip(res.as_chunks::<RES_ENTRY_SIZE>().0.iter())
            .enumerate()
        {
            let mut raw_name = [0u8; MAX_RESREF_LEN];
            raw_name.copy_from_slice(k.get(..MAX_RESREF_LEN).unwrap_or(&[0; MAX_RESREF_LEN]));
            let res_type = le16(k, 20);
            let offset = le32(v, 0);
            let size = le32(v, 4);
            if u64::from(size) > limits.max_resource_bytes {
                return Err(ContainerError::EntryTooLarge {
                    index: i,
                    size,
                    max: limits.max_resource_bytes,
                });
            }
            if size > 0 {
                let end = u64::from(offset) + u64::from(size);
                if u64::from(offset) < HEADER_SIZE as u64 || end > file_len {
                    return Err(ContainerError::EntryOutOfRange {
                        index: i,
                        offset,
                        size,
                        file_len,
                    });
                }
            }
            sum += u64::from(size);
            if sum > file_len {
                return Err(ContainerError::ResourceSumTooLarge { file_len });
            }
            canonical &= u64::from(le32(k, 16)) == i as u64
                && le16(k, 22) == 0
                && u64::from(offset) == next_offset;
            next_offset += u64::from(size);
            entries.push(EntryInfo {
                raw_name,
                res_type,
                offset,
                size,
            });
        }
        canonical &= next_offset == file_len;

        let mut warnings = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for (i, e) in entries.iter().enumerate() {
            if !seen.insert((e.resref(), e.res_type)) {
                warnings.push(Warning::new(
                    "duplicate-entry",
                    format!("entry {i} repeats an earlier name and type"),
                ));
            }
        }

        Ok(Self {
            header: ErfHeader {
                kind,
                build_year: le32(&header, 32),
                build_day: le32(&header, 36),
                description_strref: le32(&header, 40),
            },
            entries,
            file_len,
            warnings,
            canonical,
        })
    }

    /// Read header and tables from a byte slice.
    ///
    /// # Errors
    ///
    /// As [`ErfTables::read`].
    pub fn from_slice(data: &[u8], limits: ErfLimits) -> Result<Self, ContainerError> {
        Self::read(&mut std::io::Cursor::new(data), limits)
    }

    /// Whether the archive was laid out exactly as [`ErfArchive::to_bytes`]
    /// writes it (so a rewrite is byte-identical).
    #[must_use]
    pub fn canonical(&self) -> bool {
        self.canonical
    }

    /// Index of the first entry called `name` (ASCII case-insensitive) of
    /// type `res_type`.
    #[must_use]
    pub fn find(&self, name: &str, res_type: u16) -> Option<usize> {
        let want = ResRef16::new(name).ok()?;
        self.entries
            .iter()
            .position(|e| e.res_type == res_type && e.resref() == want)
    }

    /// Borrow one entry's data from the archive bytes these tables came from.
    ///
    /// # Errors
    ///
    /// [`ContainerError::NoSuchEntry`], or [`ContainerError::EntryOutOfRange`]
    /// if `data` is shorter than the archive that was indexed.
    pub fn entry_slice<'a>(
        &self,
        data: &'a [u8],
        index: usize,
    ) -> Result<&'a [u8], ContainerError> {
        let e = self.entry(index)?;
        if e.size == 0 {
            // The offset of an empty entry is never dereferenced (writers
            // are free to put anything there).
            return Ok(&[]);
        }
        let start = usize::try_from(e.offset).unwrap_or(usize::MAX);
        let len = usize::try_from(e.size).unwrap_or(usize::MAX);
        start
            .checked_add(len)
            .and_then(|end| data.get(start..end))
            .ok_or(ContainerError::EntryOutOfRange {
                index,
                offset: e.offset,
                size: e.size,
                file_len: data.len() as u64,
            })
    }

    /// Read one entry's data from a seekable input.
    ///
    /// # Errors
    ///
    /// [`ContainerError::NoSuchEntry`] or an I/O error (including the file
    /// having shrunk since it was indexed).
    pub fn read_entry<R: Read + Seek>(
        &self,
        r: &mut R,
        index: usize,
    ) -> Result<Vec<u8>, ContainerError> {
        let e = self.entry(index)?;
        read_at(r, u64::from(e.offset), usize::try_from(e.size).unwrap_or(0))
    }

    fn entry(&self, index: usize) -> Result<&EntryInfo, ContainerError> {
        self.entries.get(index).ok_or(ContainerError::NoSuchEntry {
            index,
            count: self.entries.len(),
        })
    }
}

/// One resource of an in-memory archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErfEntry {
    /// The 16 name bytes as stored.
    pub raw_name: [u8; MAX_RESREF_LEN],
    /// Raw resource type id.
    pub res_type: u16,
    /// The data, opaque.
    pub data: Vec<u8>,
}

impl ErfEntry {
    /// A new entry; `name` is encoded as Windows-1252 and NUL-padded
    /// (case kept). Returns `None` if the name is longer than 16 bytes or has
    /// a character with no byte.
    #[must_use]
    pub fn new(name: &str, res_type: u16, data: Vec<u8>) -> Option<Self> {
        let bytes = text::encode(name).ok()?;
        if bytes.len() > MAX_RESREF_LEN || bytes.contains(&0) {
            return None;
        }
        let mut raw_name = [0u8; MAX_RESREF_LEN];
        for (d, s) in raw_name.iter_mut().zip(bytes.iter()) {
            *d = *s;
        }
        Some(Self {
            raw_name,
            res_type,
            data,
        })
    }

    /// The name as a lowercased resref.
    #[must_use]
    pub fn resref(&self) -> ResRef16 {
        ResRef16::from_raw(&self.raw_name)
    }

    /// The lowercased name as text.
    #[must_use]
    pub fn name(&self) -> String {
        name_text(&self.raw_name)
    }
}

/// A whole archive in memory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErfArchive {
    /// Header fields.
    pub header: ErfHeader,
    /// Entries in table order, duplicates preserved.
    pub entries: Vec<ErfEntry>,
    /// Level of this archive (1 is `SAVEGAME.sav`).
    pub depth: usize,
}

impl ErfArchive {
    /// An empty `MOD ` archive at level 1.
    #[must_use]
    pub fn new(kind: ErfKind, build_year: u32, build_day: u32) -> Self {
        Self {
            header: ErfHeader {
                kind,
                build_year,
                build_day,
                description_strref: 0,
            },
            entries: Vec::new(),
            depth: 1,
        }
    }

    /// Read a whole archive of level `depth` (1 for `SAVEGAME.sav`).
    ///
    /// # Errors
    ///
    /// [`ContainerError::NestingTooDeep`] if `depth` exceeds
    /// [`MAX_ERF_DEPTH`], or anything [`ErfTables::read`] reports.
    pub fn from_bytes(data: &[u8], depth: usize) -> Result<Self, ContainerError> {
        if depth > MAX_ERF_DEPTH {
            return Err(ContainerError::NestingTooDeep { max: MAX_ERF_DEPTH });
        }
        let tables = ErfTables::from_slice(data, ErfLimits::for_depth(depth))?;
        let mut entries = Vec::with_capacity(tables.entries.len());
        for (i, e) in tables.entries.iter().enumerate() {
            entries.push(ErfEntry {
                raw_name: e.raw_name,
                res_type: e.res_type,
                data: tables.entry_slice(data, i)?.to_vec(),
            });
        }
        Ok(Self {
            header: tables.header,
            entries,
            depth,
        })
    }

    /// Index of the first entry called `name` (ASCII case-insensitive) of
    /// type `res_type`.
    #[must_use]
    pub fn find(&self, name: &str, res_type: u16) -> Option<usize> {
        let want = ResRef16::new(name).ok()?;
        self.entries
            .iter()
            .position(|e| e.res_type == res_type && e.resref() == want)
    }

    /// Open the `sav` entry `index` as an archive one level deeper.
    ///
    /// # Errors
    ///
    /// [`ContainerError::NestingTooDeep`] when the new level would exceed
    /// [`MAX_ERF_DEPTH`], [`ContainerError::NotAnArchive`] for an entry that
    /// is not type `sav`, [`ContainerError::NoSuchEntry`], or any error of the
    /// nested archive itself.
    pub fn open_nested(&self, index: usize) -> Result<Self, ContainerError> {
        let e = self.entries.get(index).ok_or(ContainerError::NoSuchEntry {
            index,
            count: self.entries.len(),
        })?;
        if e.res_type != TYPE_SAV {
            return Err(ContainerError::NotAnArchive {
                index,
                res_type: e.res_type,
            });
        }
        Self::from_bytes(&e.data, self.depth + 1)
    }

    /// Write the archive canonically (see the module documentation).
    ///
    /// # Errors
    ///
    /// [`ContainerError::TooLarge`] if a count, size or offset exceeds 32 bits.
    pub fn to_bytes(&self) -> Result<Vec<u8>, ContainerError> {
        let too_large = |what| ContainerError::TooLarge { what };
        let n = self.entries.len();
        let count = u32::try_from(n).map_err(|_| too_large("entry count"))?;
        let off_res = HEADER_SIZE + n * KEY_ENTRY_SIZE;
        let off_data = off_res + n * RES_ENTRY_SIZE;
        let data_len: usize = self.entries.iter().map(|e| e.data.len()).sum();
        let total = off_data
            .checked_add(data_len)
            .ok_or_else(|| too_large("file size"))?;
        u32::try_from(total).map_err(|_| too_large("file size"))?;

        let mut out = Vec::with_capacity(total);
        out.extend_from_slice(&self.header.kind.signature());
        out.extend_from_slice(b"V1.0");
        out.extend_from_slice(&0u32.to_le_bytes()); // language count
        out.extend_from_slice(&0u32.to_le_bytes()); // localized size
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&(HEADER_SIZE as u32).to_le_bytes()); // description offset
        out.extend_from_slice(&(HEADER_SIZE as u32).to_le_bytes()); // key list
        out.extend_from_slice(
            &u32::try_from(off_res)
                .map_err(|_| too_large("offset"))?
                .to_le_bytes(),
        );
        out.extend_from_slice(&self.header.build_year.to_le_bytes());
        out.extend_from_slice(&self.header.build_day.to_le_bytes());
        out.extend_from_slice(&self.header.description_strref.to_le_bytes());
        out.extend_from_slice(&[0u8; 116]);
        for (i, e) in self.entries.iter().enumerate() {
            out.extend_from_slice(&e.raw_name);
            out.extend_from_slice(&(i as u32).to_le_bytes());
            out.extend_from_slice(&e.res_type.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
        }
        let mut offset = off_data;
        for e in &self.entries {
            out.extend_from_slice(
                &u32::try_from(offset)
                    .map_err(|_| too_large("offset"))?
                    .to_le_bytes(),
            );
            out.extend_from_slice(&(e.data.len() as u32).to_le_bytes());
            offset += e.data.len();
        }
        for e in &self.entries {
            out.extend_from_slice(&e.data);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> ErfArchive {
        let mut a = ErfArchive::new(ErfKind::Mod, 125, 77);
        a.entries
            .push(ErfEntry::new("AVAILNPC0", 2027, vec![1, 2, 3]).unwrap());
        a.entries
            .push(ErfEntry::new("Module", 2014, vec![]).unwrap());
        a.entries
            .push(ErfEntry::new("end_m01aa", TYPE_SAV, b"xyz".to_vec()).unwrap());
        a
    }

    #[test]
    fn round_trip_is_byte_identical_and_keeps_case() {
        let a = sample();
        let bytes = a.to_bytes().unwrap();
        let back = ErfArchive::from_bytes(&bytes, 1).unwrap();
        assert_eq!(back, a);
        assert_eq!(back.to_bytes().unwrap(), bytes);
        let t = ErfTables::from_slice(&bytes, ErfLimits::for_depth(1)).unwrap();
        assert!(t.canonical());
        assert_eq!(t.entries[0].raw_name[..9], *b"AVAILNPC0");
        assert_eq!(t.entries[0].name(), "availnpc0");
        assert_eq!(t.find("MODULE", 2014), Some(1));
        assert_eq!(t.entry_slice(&bytes, 2).unwrap(), b"xyz");
    }

    #[test]
    fn non_canonical_layout_is_detected_and_still_reads() {
        let mut bytes = sample().to_bytes().unwrap();
        // Key id of entry 1 no longer equals its index.
        bytes[HEADER_SIZE + KEY_ENTRY_SIZE + 16] = 9;
        let t = ErfTables::from_slice(&bytes, ErfLimits::for_depth(1)).unwrap();
        assert!(!t.canonical());
        let m = ErfArchive::from_bytes(&bytes, 1).unwrap();
        assert_eq!(m.entries.len(), 3);
    }

    #[test]
    fn rejects_bad_headers() {
        let good = sample().to_bytes().unwrap();
        let lim = ErfLimits::for_depth(1);
        assert!(matches!(
            ErfTables::from_slice(&good[..100], lim),
            Err(ContainerError::TooShort { .. })
        ));
        let mut b = good.clone();
        b[0] = b'X';
        assert!(matches!(
            ErfTables::from_slice(&b, lim),
            Err(ContainerError::BadSignature { .. })
        ));
        let mut b = good.clone();
        b[6] = b'1';
        assert!(matches!(
            ErfTables::from_slice(&b, lim),
            Err(ContainerError::UnsupportedVersion { .. })
        ));
        let mut b = good.clone();
        b[8] = 1;
        assert!(matches!(
            ErfTables::from_slice(&b, lim),
            Err(ContainerError::Unsupported { .. })
        ));
        let mut b = good.clone();
        b[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(matches!(
            ErfTables::from_slice(&b, lim),
            Err(ContainerError::TooManyEntries { .. })
        ));
        // Key list inside the header.
        let mut b = good.clone();
        b[24..28].copy_from_slice(&10u32.to_le_bytes());
        assert!(matches!(
            ErfTables::from_slice(&b, lim),
            Err(ContainerError::TableOutOfRange { .. })
        ));
        // Resource list past the end.
        let mut b = good.clone();
        b[28..32].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(matches!(
            ErfTables::from_slice(&b, lim),
            Err(ContainerError::TableOutOfRange { .. })
        ));
        // Tables overlap.
        let mut b = good.clone();
        b[28..32].copy_from_slice(&(HEADER_SIZE as u32 + 8).to_le_bytes());
        assert!(matches!(
            ErfTables::from_slice(&b, lim),
            Err(ContainerError::TablesOverlap)
        ));
        // Truncated data.
        assert!(matches!(
            ErfTables::from_slice(&good[..good.len() - 1], lim),
            Err(ContainerError::EntryOutOfRange { .. })
        ));
    }

    #[test]
    fn entry_count_boundary() {
        let make = |n: usize| {
            let mut a = ErfArchive::new(ErfKind::Mod, 1, 1);
            for i in 0..n {
                a.entries
                    .push(ErfEntry::new(&format!("e{i}"), 1, vec![]).unwrap());
            }
            a.to_bytes().unwrap()
        };
        let outer = ErfLimits::for_depth(1);
        assert!(ErfTables::from_slice(&make(MAX_OUTER_ENTRIES), outer).is_ok());
        assert!(matches!(
            ErfTables::from_slice(&make(MAX_OUTER_ENTRIES + 1), outer),
            Err(ContainerError::TooManyEntries { .. })
        ));
        let nested = ErfLimits::for_depth(2);
        assert!(ErfTables::from_slice(&make(MAX_NESTED_ENTRIES), nested).is_ok());
        assert!(matches!(
            ErfTables::from_slice(&make(MAX_NESTED_ENTRIES + 1), nested),
            Err(ContainerError::TooManyEntries { .. })
        ));
    }

    #[test]
    fn oversized_claims_are_rejected_before_allocation() {
        let good = sample().to_bytes().unwrap();
        let lim = ErfLimits::for_depth(1);
        // One entry claims 4 GiB - 1.
        let mut b = good.clone();
        let at = HEADER_SIZE + 3 * KEY_ENTRY_SIZE + 4;
        b[at..at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(matches!(
            ErfTables::from_slice(&b, lim),
            Err(ContainerError::EntryTooLarge { .. })
        ));
        // Within the per-resource limit but past the input.
        let mut b = good.clone();
        b[at..at + 4].copy_from_slice(&1_000_000u32.to_le_bytes());
        assert!(matches!(
            ErfTables::from_slice(&b, lim),
            Err(ContainerError::EntryOutOfRange { .. })
        ));
        // Overlapping extents: every entry covers the whole data area.
        let mut a = ErfArchive::new(ErfKind::Mod, 1, 1);
        for i in 0..5 {
            a.entries
                .push(ErfEntry::new(&format!("e{i}"), 1, vec![7; 100]).unwrap());
        }
        let mut b = a.to_bytes().unwrap();
        let first = HEADER_SIZE + 5 * KEY_ENTRY_SIZE + 5 * RES_ENTRY_SIZE;
        for i in 0..5 {
            let at = HEADER_SIZE + 5 * KEY_ENTRY_SIZE + i * RES_ENTRY_SIZE;
            b[at..at + 4].copy_from_slice(&(first as u32).to_le_bytes());
            b[at + 4..at + 8].copy_from_slice(&500u32.to_le_bytes());
        }
        assert!(matches!(
            ErfTables::from_slice(&b, lim),
            Err(ContainerError::ResourceSumTooLarge { .. })
        ));
    }

    #[test]
    fn nesting_depth_is_limited() {
        let leaf = sample();
        let mut bytes = leaf.to_bytes().unwrap();
        // Wrap three more times: depth 4 at the innermost.
        for _ in 0..3 {
            let mut outer = ErfArchive::new(ErfKind::Mod, 1, 1);
            outer
                .entries
                .push(ErfEntry::new("inner", TYPE_SAV, bytes).unwrap());
            bytes = outer.to_bytes().unwrap();
        }
        let l1 = ErfArchive::from_bytes(&bytes, 1).unwrap();
        let l2 = l1.open_nested(0).unwrap();
        let l3 = l2.open_nested(0).unwrap();
        assert_eq!(l3.depth, MAX_ERF_DEPTH);
        assert_eq!(
            l3.open_nested(0),
            Err(ContainerError::NestingTooDeep { max: MAX_ERF_DEPTH })
        );
        assert!(matches!(
            ErfArchive::from_bytes(&bytes, MAX_ERF_DEPTH + 1),
            Err(ContainerError::NestingTooDeep { .. })
        ));
        assert!(matches!(
            leaf.open_nested(0),
            Err(ContainerError::NotAnArchive { .. })
        ));
    }

    #[test]
    fn duplicate_names_warn_and_are_kept() {
        let mut a = sample();
        a.entries
            .push(ErfEntry::new("MODULE", 2014, vec![9]).unwrap());
        let bytes = a.to_bytes().unwrap();
        let t = ErfTables::from_slice(&bytes, ErfLimits::for_depth(1)).unwrap();
        assert_eq!(t.warnings.len(), 1);
        assert_eq!(t.find("module", 2014), Some(1));
        assert_eq!(ErfArchive::from_bytes(&bytes, 1).unwrap().entries.len(), 4);
    }

    #[test]
    fn bytes_after_a_nul_in_a_name_are_preserved() {
        let mut a = sample();
        a.entries[0].raw_name[12] = b'Z';
        let bytes = a.to_bytes().unwrap();
        let back = ErfArchive::from_bytes(&bytes, 1).unwrap();
        assert_eq!(back.entries[0].raw_name[12], b'Z');
        assert_eq!(back.entries[0].name(), "availnpc0");
        assert_eq!(back.to_bytes().unwrap(), bytes);
    }

    #[test]
    fn empty_entries_may_carry_any_offset() {
        // Found by the sav_erf fuzz target: an entry of size 0 whose offset is
        // past the end made the owned reader fail where the table reader
        // had accepted the archive.
        let mut a = ErfArchive::new(ErfKind::Mod, 1, 1);
        a.entries.push(ErfEntry::new("empty", 1, vec![]).unwrap());
        a.entries
            .push(ErfEntry::new("full", 1, vec![1, 2, 3]).unwrap());
        let mut b = a.to_bytes().unwrap();
        let at = HEADER_SIZE + 2 * KEY_ENTRY_SIZE;
        b[at..at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        let back = ErfArchive::from_bytes(&b, 1).unwrap();
        assert_eq!(back.entries[0].data, Vec::<u8>::new());
        assert_eq!(back.entries[1].data, vec![1, 2, 3]);
        let t = ErfTables::from_slice(&b, ErfLimits::for_depth(1)).unwrap();
        assert!(!t.canonical());
        assert_eq!(t.entry_slice(&b, 0).unwrap(), &[] as &[u8]);
    }

    #[test]
    fn entry_names_longer_than_sixteen_bytes_are_refused() {
        assert!(ErfEntry::new("abcdefghijklmnopq", 1, vec![]).is_none());
        assert!(ErfEntry::new("abcdefghijklmnop", 1, vec![]).is_some());
    }
}
