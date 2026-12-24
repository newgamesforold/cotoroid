// SPDX-License-Identifier: GPL-3.0-or-later

//! KEY V1 (`chitin.key`): the index that maps resource names to BIF files.
//!
//! A KEY lists the BIF files of an installation (path relative to the game
//! root, with Windows separators) and, for every resource they hold, a
//! `(resref, type, resource id)` entry. The resource id packs the location:
//!
//! ```text
//! id = (bif_index << 20) | resource_index
//! ```
//!
//! `bif_index` selects an entry of [`KeyFile::bifs`] (12 bits) and
//! `resource_index` selects the row of that BIF's variable resource table
//! (20 bits). See `specs/formats/key-bif.md` for the byte layout and the
//! sources.
//!
//! [`KeyFile::resources`] is the raw key table **in file order, duplicates
//! preserved**. Which duplicate wins is a precedence decision for the
//! resolver, not the parser's.
//!
//! The reader works on a byte slice: a KotOR `chitin.key` is a few
//! megabytes, so loading it whole is the simplest correct option (the BIFs it
//! points at are the large files; see [`crate::bif`]).
//!
//! Version `V1.1` (Neverwinter Nights 2) is rejected.

use crate::archive::{
    ArchiveError, MAX_ENTRIES, SliceSource, Source, check_magic, check_table, le16, le32, to_u32,
};
use crate::resref::{MAX_RESREF_LEN, ResRef16};
use crate::text;

const FORMAT: &str = "KEY";

/// Size of the file header.
pub const HEADER_SIZE: usize = 64;
/// Size of a BIF table entry: file size, name offset, name length, drives.
pub const BIF_ENTRY_SIZE: usize = 12;
/// Size of a key table entry: resref, type, resource id.
pub const KEY_ENTRY_SIZE: usize = 22;
/// Most BIF entries accepted. A resource id has 12 bits for the BIF index.
pub const MAX_BIFS: usize = 1 << 12;
/// Longest BIF file name accepted, in bytes.
pub const MAX_BIF_NAME_LEN: usize = 1024;

/// One BIF listed in the file table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyBifEntry {
    /// Size of the BIF file in bytes, as recorded by the KEY.
    pub file_size: u32,
    /// Path as stored: relative to the game root, usually with `\`
    /// separators, no trailing NUL. Windows-1252 decoded.
    pub name: String,
    /// Which media held the file (a bit set of drives); `0` or `1` in
    /// practice. Preserved, never interpreted.
    pub drives: u16,
}

impl KeyBifEntry {
    /// The name with `\` turned into `/` and any leading `/` removed, which is
    /// how xoreos and reone normalise it. Case is left alone.
    #[must_use]
    pub fn normalized_name(&self) -> String {
        let slashed = self.name.replace('\\', "/");
        slashed.trim_start_matches('/').to_string()
    }
}

/// One row of the key table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct KeyEntry {
    /// The resource name, lowercased.
    pub resref: ResRef16,
    /// Raw resource type id (see the resource-type table in
    /// `specs/resources.md`; this crate has no registry).
    pub res_type: u16,
    /// Raw resource id: `(bif_index << 20) | resource_index`.
    pub resource_id: u32,
}

impl KeyEntry {
    /// Index of the BIF in [`KeyFile::bifs`] (the top 12 bits of the id).
    #[must_use]
    pub fn bif_index(&self) -> u32 {
        self.resource_id >> 20
    }

    /// Row in that BIF's variable resource table (the low 20 bits of the id).
    #[must_use]
    pub fn resource_index(&self) -> u32 {
        self.resource_id & 0x000F_FFFF
    }

    /// Build a resource id from its parts. The BIF index is masked to 12 bits
    /// and the resource index to 20 bits.
    #[must_use]
    pub fn make_id(bif_index: u32, resource_index: u32) -> u32 {
        ((bif_index & 0xFFF) << 20) | (resource_index & 0x000F_FFFF)
    }
}

/// A parsed KEY file.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct KeyFile {
    /// Build year, as stored (years since 1900).
    pub build_year: u32,
    /// Build day, as stored (day of year).
    pub build_day: u32,
    /// The BIF file table, in file order.
    pub bifs: Vec<KeyBifEntry>,
    /// The key table, in file order, duplicates preserved.
    pub resources: Vec<KeyEntry>,
}

impl KeyFile {
    /// Parse a KEY file.
    ///
    /// # Errors
    ///
    /// [`ArchiveError`] if the header, a table or a BIF name is malformed or
    /// lies outside the input. Never panics.
    pub fn parse(data: &[u8]) -> Result<Self, ArchiveError> {
        let mut src = SliceSource(data);
        if data.len() < HEADER_SIZE {
            return Err(ArchiveError::TooShort {
                format: FORMAT,
                len: src.len(),
            });
        }
        check_magic(FORMAT, data, &[b"KEY "], b"V1  ")?;
        let bif_count = le32(data, 8);
        let key_count = le32(data, 12);
        let off_files = le32(data, 16);
        let off_keys = le32(data, 20);
        let build_year = le32(data, 24);
        let build_day = le32(data, 28);

        let n_bifs = check_table(
            FORMAT,
            "BIF table",
            bif_count,
            BIF_ENTRY_SIZE as u64,
            off_files,
            src.len(),
            MAX_BIFS,
        )?;
        let n_keys = check_table(
            FORMAT,
            "key table",
            key_count,
            KEY_ENTRY_SIZE as u64,
            off_keys,
            src.len(),
            MAX_ENTRIES,
        )?;

        let mut raw_bifs = Vec::with_capacity(n_bifs);
        {
            let table = src.region(
                FORMAT,
                "BIF table",
                u64::from(off_files),
                (n_bifs * BIF_ENTRY_SIZE) as u64,
            )?;
            for row in table.as_chunks::<BIF_ENTRY_SIZE>().0 {
                raw_bifs.push((le32(row, 0), le32(row, 4), le16(row, 8), le16(row, 10)));
            }
        }
        let mut bifs = Vec::with_capacity(n_bifs);
        for (file_size, name_off, name_len, drives) in raw_bifs {
            if usize::from(name_len) > MAX_BIF_NAME_LEN {
                return Err(ArchiveError::Malformed {
                    format: FORMAT,
                    reason: "BIF file name is longer than 1024 bytes",
                });
            }
            let raw = src.region(
                FORMAT,
                "BIF file name",
                u64::from(name_off),
                u64::from(name_len),
            )?;
            let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
            bifs.push(KeyBifEntry {
                file_size,
                name: text::decode(raw.get(..end).unwrap_or(&[])),
                drives,
            });
        }

        let mut resources = Vec::with_capacity(n_keys);
        let table = src.region(
            FORMAT,
            "key table",
            u64::from(off_keys),
            (n_keys * KEY_ENTRY_SIZE) as u64,
        )?;
        for row in table.as_chunks::<KEY_ENTRY_SIZE>().0 {
            let mut slot = [0u8; MAX_RESREF_LEN];
            slot.copy_from_slice(row.get(..MAX_RESREF_LEN).unwrap_or(&[0; MAX_RESREF_LEN]));
            resources.push(KeyEntry {
                resref: ResRef16::from_raw(&slot),
                res_type: le16(row, 16),
                resource_id: le32(row, 18),
            });
        }

        Ok(Self {
            build_year,
            build_day,
            bifs,
            resources,
        })
    }

    /// Serialise with the canonical layout: header, BIF table, file-name
    /// table (each name NUL-terminated, the length counting the NUL), key
    /// table. The 32 reserved header bytes are written as zeros.
    ///
    /// Byte-exactness against an original `chitin.key` is not promised
    /// (reserved bytes, the order of the name table and any padding are not
    /// modelled); `parse(to_bytes(m)) == m` is.
    ///
    /// # Errors
    ///
    /// [`ArchiveError`] if a name cannot be encoded, a count or offset does
    /// not fit 32 bits, or a BIF name is longer than 65534 bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>, ArchiveError> {
        let mut names: Vec<Vec<u8>> = Vec::with_capacity(self.bifs.len());
        for bif in &self.bifs {
            let mut bytes = text::encode(&bif.name).map_err(|_| ArchiveError::Unwritable {
                what: "BIF file name",
                reason: "contains a character with no Windows-1252 byte",
            })?;
            if bytes.contains(&0) {
                return Err(ArchiveError::Unwritable {
                    what: "BIF file name",
                    reason: "contains a NUL byte",
                });
            }
            bytes.push(0);
            if bytes.len() > MAX_BIF_NAME_LEN || u16::try_from(bytes.len()).is_err() {
                return Err(ArchiveError::Unwritable {
                    what: "BIF file name",
                    reason: "longer than 1024 bytes",
                });
            }
            names.push(bytes);
        }
        let bif_count = to_u32(self.bifs.len(), FORMAT, "BIF count")?;
        let key_count = to_u32(self.resources.len(), FORMAT, "key count")?;
        let off_files = HEADER_SIZE;
        let off_names = off_files + self.bifs.len() * BIF_ENTRY_SIZE;
        let names_len: usize = names.iter().map(Vec::len).sum();
        let off_keys = off_names + names_len;
        let total = off_keys + self.resources.len() * KEY_ENTRY_SIZE;
        let off_keys32 = to_u32(off_keys, FORMAT, "key table offset")?;
        to_u32(total, FORMAT, "file size")?;

        let mut out = Vec::with_capacity(total);
        out.extend_from_slice(b"KEY V1  ");
        out.extend_from_slice(&bif_count.to_le_bytes());
        out.extend_from_slice(&key_count.to_le_bytes());
        out.extend_from_slice(&to_u32(off_files, FORMAT, "BIF table offset")?.to_le_bytes());
        out.extend_from_slice(&off_keys32.to_le_bytes());
        out.extend_from_slice(&self.build_year.to_le_bytes());
        out.extend_from_slice(&self.build_day.to_le_bytes());
        out.extend_from_slice(&[0u8; 32]);

        let mut name_off = off_names;
        for (bif, name) in self.bifs.iter().zip(&names) {
            out.extend_from_slice(&bif.file_size.to_le_bytes());
            out.extend_from_slice(&to_u32(name_off, FORMAT, "name offset")?.to_le_bytes());
            let len = u16::try_from(name.len()).unwrap_or(u16::MAX);
            out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(&bif.drives.to_le_bytes());
            name_off += name.len();
        }
        for name in &names {
            out.extend_from_slice(name);
        }
        for key in &self.resources {
            out.extend_from_slice(&key.resref.to_raw());
            out.extend_from_slice(&key.res_type.to_le_bytes());
            out.extend_from_slice(&key.resource_id.to_le_bytes());
        }
        Ok(out)
    }

    /// Indices (into [`KeyFile::resources`]) of the entries named
    /// `(resref, res_type)`, in file order. More than one means a duplicate.
    pub fn find_all(&self, resref: ResRef16, res_type: u16) -> impl Iterator<Item = usize> + '_ {
        self.resources
            .iter()
            .enumerate()
            .filter(move |(_, k)| k.resref == resref && k.res_type == res_type)
            .map(|(i, _)| i)
    }

    /// Number of key entries whose BIF index is not a valid index into
    /// [`KeyFile::bifs`].
    #[must_use]
    pub fn dangling_entries(&self) -> usize {
        self.resources
            .iter()
            .filter(|k| usize::try_from(k.bif_index()).map_or(true, |i| i >= self.bifs.len()))
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> KeyFile {
        KeyFile {
            build_year: 103,
            build_day: 17,
            bifs: vec![
                KeyBifEntry {
                    file_size: 100,
                    name: "data\\a.bif".into(),
                    drives: 1,
                },
                KeyBifEntry {
                    file_size: 0,
                    name: "data\\b.bif".into(),
                    drives: 0,
                },
            ],
            resources: vec![
                KeyEntry {
                    resref: ResRef16::new("alpha").unwrap(),
                    res_type: 2017,
                    resource_id: KeyEntry::make_id(0, 0),
                },
                KeyEntry {
                    resref: ResRef16::new("beta").unwrap(),
                    res_type: 2017,
                    resource_id: KeyEntry::make_id(1, 5),
                },
            ],
        }
    }

    #[test]
    fn round_trip() {
        let k = sample();
        let bytes = k.to_bytes().unwrap();
        assert_eq!(KeyFile::parse(&bytes).unwrap(), k);
        assert_eq!(KeyFile::parse(&bytes).unwrap().to_bytes().unwrap(), bytes);
    }

    #[test]
    fn id_packing() {
        let id = KeyEntry::make_id(3, 0x12345);
        assert_eq!(id, 0x0031_2345);
        let e = KeyEntry {
            resref: ResRef16::EMPTY,
            res_type: 0,
            resource_id: id,
        };
        assert_eq!(e.bif_index(), 3);
        assert_eq!(e.resource_index(), 0x12345);
    }

    #[test]
    fn normalized_name() {
        let b = KeyBifEntry {
            file_size: 0,
            name: "\\data\\x.bif".into(),
            drives: 0,
        };
        assert_eq!(b.normalized_name(), "data/x.bif");
    }

    #[test]
    fn find_all_and_dangling() {
        let mut k = sample();
        k.resources.push(k.resources[0]);
        k.resources.push(KeyEntry {
            resref: ResRef16::new("gone").unwrap(),
            res_type: 3,
            resource_id: KeyEntry::make_id(9, 0),
        });
        let dups: Vec<_> = k.find_all(ResRef16::new("alpha").unwrap(), 2017).collect();
        assert_eq!(dups, vec![0, 2]);
        assert_eq!(k.dangling_entries(), 1);
    }
}
