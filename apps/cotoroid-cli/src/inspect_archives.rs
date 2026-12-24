// SPDX-License-Identifier: GPL-3.0-or-later

//! `inspect key|bif|erf|rim <file> [--listing]`.
//!
//! The default output is shape only: entry counts, a histogram of raw type
//! ids (as counts), total sizes and the number of duplicate `(resref, type)`
//! keys. No resource name and no content is printed, so it is safe to run on
//! game archives.
//!
//! `--listing` additionally prints one tab-separated line per entry (resource
//! names, sizes and SHA-256 hashes of the data). That output is game-derived:
//! redirect it to `private/logs/`, never into the repository. It is the input
//! of the PyKotor cross-check in `tooling/crosscheck/archives_dump.py`.
//!
//! Listing line formats (all fields tab-separated):
//!
//! * `erf`, `rim`: `resref  type  size  sha256`
//! * `bif`: `index  id  type  size  sha256` (a BIF has no names)
//! * `key`: `bif  index  name  file_size  drives` for each BIF, then
//!   `key  resref  type  resource_id` for each key, in file order.
//!
//! Archives are read through `Read + Seek`; only the tables (and, for
//! `--listing`, one resource at a time) are loaded.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use anyhow::Context;
use cotoroid_formats::bif::BifIndex;
use cotoroid_formats::erf::ErfIndex;
use cotoroid_formats::key::KeyFile;
use cotoroid_formats::resref::ResRef16;
use cotoroid_formats::rim::RimIndex;
use sha2::{Digest, Sha256};

/// Which archive format `inspect` was asked to read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveKind {
    /// KEY V1.
    Key,
    /// BIFF V1.
    Bif,
    /// ERF/MOD/SAV/HAK V1.0.
    Erf,
    /// RIM V1.0.
    Rim,
}

/// Shape of an archive: counts only.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ArchiveShape {
    /// Format name.
    pub format: &'static str,
    /// Extra `key: value` lines specific to the format.
    pub extra: Vec<(&'static str, String)>,
    /// Number of resource entries.
    pub entries: usize,
    /// Entries per raw type id.
    pub by_type: BTreeMap<u32, usize>,
    /// Sum of the entries' data sizes (BIF/ERF/RIM).
    pub total_bytes: u64,
    /// Number of entries whose `(resref, type)` key occurred earlier in the
    /// same archive (not meaningful for BIF).
    pub duplicate_keys: usize,
}

impl ArchiveShape {
    /// Render the shape as `key: value` lines.
    #[must_use]
    pub fn render(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "format: {}", self.format);
        for (k, v) in &self.extra {
            let _ = writeln!(out, "{k}: {v}");
        }
        let _ = writeln!(out, "entries: {}", self.entries);
        if self.format != "key" {
            let _ = writeln!(out, "total_bytes: {}", self.total_bytes);
        }
        if self.format != "bif" {
            let _ = writeln!(out, "duplicate_keys: {}", self.duplicate_keys);
        }
        let _ = writeln!(out, "distinct_types: {}", self.by_type.len());
        for (ty, n) in &self.by_type {
            let _ = writeln!(out, "type.{ty}: {n}");
        }
        out
    }
}

fn count_duplicates<'a>(keys: impl Iterator<Item = (&'a ResRef16, u16)>) -> usize {
    let mut seen = BTreeSet::new();
    let mut dups = 0;
    for (r, t) in keys {
        if !seen.insert((*r, t)) {
            dups += 1;
        }
    }
    dups
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut s = String::with_capacity(64);
    for b in digest {
        let _ = write!(s, "{b:02x}");
    }
    s
}

fn open(path: &Path) -> anyhow::Result<BufReader<File>> {
    let f = File::open(path).with_context(|| format!("cannot open {}", path.display()))?;
    Ok(BufReader::new(f))
}

/// Inspect an archive file; returns the shape and, when `listing` is set, the
/// content-bearing listing.
///
/// # Errors
///
/// Fails if the file cannot be read or parsed as the requested format.
pub fn inspect(
    kind: ArchiveKind,
    path: &Path,
    listing: bool,
) -> anyhow::Result<(ArchiveShape, String)> {
    let mut reader = open(path)?;
    let mut list = String::new();
    let shape = match kind {
        ArchiveKind::Key => {
            let bytes =
                std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
            let key = KeyFile::parse(&bytes)
                .with_context(|| format!("cannot parse {} as KEY", path.display()))?;
            let mut shape = ArchiveShape {
                format: "key",
                entries: key.resources.len(),
                ..ArchiveShape::default()
            };
            shape.extra.push(("bifs", key.bifs.len().to_string()));
            shape
                .extra
                .push(("dangling_bif_indices", key.dangling_entries().to_string()));
            shape.extra.push((
                "bif_file_size_sum",
                key.bifs
                    .iter()
                    .map(|b| u64::from(b.file_size))
                    .sum::<u64>()
                    .to_string(),
            ));
            for k in &key.resources {
                *shape.by_type.entry(u32::from(k.res_type)).or_default() += 1;
            }
            shape.duplicate_keys =
                count_duplicates(key.resources.iter().map(|k| (&k.resref, k.res_type)));
            if listing {
                for (i, b) in key.bifs.iter().enumerate() {
                    let _ = writeln!(
                        list,
                        "bif\t{i}\t{}\t{}\t{}",
                        b.normalized_name(),
                        b.file_size,
                        b.drives
                    );
                }
                for k in &key.resources {
                    let _ = writeln!(list, "key\t{}\t{}\t{}", k.resref, k.res_type, k.resource_id);
                }
            }
            shape
        }
        ArchiveKind::Bif => {
            let index = BifIndex::parse_from(&mut reader)
                .with_context(|| format!("cannot parse {} as BIF", path.display()))?;
            let mut shape = ArchiveShape {
                format: "bif",
                entries: index.len(),
                ..ArchiveShape::default()
            };
            shape.extra.push(("file_len", index.file_len.to_string()));
            for (i, e) in index.entries.iter().enumerate() {
                *shape.by_type.entry(e.res_type).or_default() += 1;
                shape.total_bytes += u64::from(e.size);
                if listing {
                    let data = index.read_resource(&mut reader, i)?;
                    let _ = writeln!(
                        list,
                        "{i}\t{}\t{}\t{}\t{}",
                        e.id,
                        e.res_type,
                        e.size,
                        sha256_hex(&data)
                    );
                }
            }
            shape
        }
        ArchiveKind::Erf => {
            let index = ErfIndex::parse_from(&mut reader)
                .with_context(|| format!("cannot parse {} as ERF", path.display()))?;
            let mut shape = ArchiveShape {
                format: "erf",
                entries: index.len(),
                ..ArchiveShape::default()
            };
            shape.extra.push((
                "kind",
                String::from_utf8_lossy(&index.header.kind.signature())
                    .trim()
                    .to_string(),
            ));
            shape
                .extra
                .push(("descriptions", index.header.descriptions.len().to_string()));
            shape.extra.push(("file_len", index.file_len.to_string()));
            shape.extra.push((
                "key_id_not_index",
                index
                    .entries
                    .iter()
                    .enumerate()
                    .filter(|(i, e)| usize::try_from(e.key_id).ok() != Some(*i))
                    .count()
                    .to_string(),
            ));
            for (i, e) in index.entries.iter().enumerate() {
                *shape.by_type.entry(u32::from(e.res_type)).or_default() += 1;
                shape.total_bytes += u64::from(e.size);
                if listing {
                    let data = index.read_resource(&mut reader, i)?;
                    let _ = writeln!(
                        list,
                        "{}\t{}\t{}\t{}",
                        e.resref,
                        e.res_type,
                        e.size,
                        sha256_hex(&data)
                    );
                }
            }
            shape.duplicate_keys =
                count_duplicates(index.entries.iter().map(|e| (&e.resref, e.res_type)));
            shape
        }
        ArchiveKind::Rim => {
            let index = RimIndex::parse_from(&mut reader)
                .with_context(|| format!("cannot parse {} as RIM", path.display()))?;
            let mut shape = ArchiveShape {
                format: "rim",
                entries: index.len(),
                ..ArchiveShape::default()
            };
            shape.extra.push(("file_len", index.file_len.to_string()));
            shape.extra.push((
                "type_high_bits_nonzero",
                index
                    .entries
                    .iter()
                    .filter(|e| e.res_type_high != 0)
                    .count()
                    .to_string(),
            ));
            for (i, e) in index.entries.iter().enumerate() {
                *shape.by_type.entry(u32::from(e.res_type)).or_default() += 1;
                shape.total_bytes += u64::from(e.size);
                if listing {
                    let data = index.read_resource(&mut reader, i)?;
                    let _ = writeln!(
                        list,
                        "{}\t{}\t{}\t{}",
                        e.resref,
                        e.res_type,
                        e.size,
                        sha256_hex(&data)
                    );
                }
            }
            shape.duplicate_keys =
                count_duplicates(index.entries.iter().map(|e| (&e.resref, e.res_type)));
            shape
        }
    };
    Ok((shape, list))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_formats::erf::{Erf, ErfKind};
    use cotoroid_formats::rim::Rim;

    fn write_temp(bytes: &[u8], name: &str) -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        (dir, path)
    }

    #[test]
    fn erf_shape_has_counts_and_no_names() {
        let mut e = Erf::new(ErfKind::Mod);
        e.push(ResRef16::new("secretname").unwrap(), 2017, b"abc".to_vec());
        e.push(ResRef16::new("SecretName").unwrap(), 2017, b"de".to_vec());
        e.push(ResRef16::new("other").unwrap(), 3, Vec::new());
        let (_dir, path) = write_temp(&e.to_bytes().unwrap(), "x.mod");
        let (shape, listing) = inspect(ArchiveKind::Erf, &path, false).unwrap();
        assert!(listing.is_empty());
        assert_eq!(shape.entries, 3);
        assert_eq!(shape.total_bytes, 5);
        assert_eq!(shape.duplicate_keys, 1);
        assert_eq!(shape.by_type[&2017], 2);
        let text = shape.render();
        assert!(text.contains("type.2017: 2"));
        assert!(text.contains("kind: MOD"));
        assert!(!text.contains("secretname"));
    }

    #[test]
    fn listing_has_names_sizes_and_hashes() {
        let mut r = Rim::default();
        r.push(ResRef16::new("abc").unwrap(), 3000, b"hello".to_vec());
        let (_dir, path) = write_temp(&r.to_bytes().unwrap(), "x.rim");
        let (shape, listing) = inspect(ArchiveKind::Rim, &path, true).unwrap();
        assert_eq!(shape.entries, 1);
        assert_eq!(
            listing,
            "abc\t3000\t5\t2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824\n"
        );
    }

    #[test]
    fn garbage_is_an_error() {
        let (_dir, path) = write_temp(b"not an archive at all", "x.bif");
        assert!(inspect(ArchiveKind::Bif, &path, false).is_err());
        assert!(inspect(ArchiveKind::Key, &path, false).is_err());
    }
}
