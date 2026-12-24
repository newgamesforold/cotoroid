// SPDX-License-Identifier: GPL-3.0-or-later

//! The content hash of a save folder, for the index id and for deduplication
//! (`specs/saves.md` section 8.3).
//!
//! The hash is SHA-256 over text lines `lowercased name TAB size TAB sha256`
//! of every regular file of the folder, sorted by lowercased name. It does not
//! depend on the folder's path or name, on the case of the file names, or on
//! the order the file system lists them in, so copies of a save collide and
//! different saves do not.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use sha2::{Digest, Sha256};

use crate::error::SaveError;
use crate::folder::{EntryKind, OriginalSave};

/// One file's digest line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileDigest {
    /// Lowercased file name.
    pub name: String,
    /// Size in bytes.
    pub size: u64,
    /// Lowercase hex SHA-256 of the contents.
    pub sha256: String,
}

/// The digest of a folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderDigest {
    /// Per-file digests, sorted by name.
    pub files: Vec<FileDigest>,
    /// Lowercase hex SHA-256 over the file lines.
    pub content_hash: String,
}

/// Lowercase hex of a byte string.
#[must_use]
pub fn to_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
}

/// SHA-256 of a file, reading at most `size` bytes (the size seen when the
/// folder was listed, so a file that grows cannot make this unbounded).
///
/// # Errors
///
/// [`SaveError::Io`] if the file cannot be read or is shorter than `size`.
pub fn hash_file(path: &Path, size: u64) -> Result<String, SaveError> {
    let mut f = File::open(path).map_err(|e| SaveError::io("file to hash", &e))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut left = size;
    while left > 0 {
        let want = usize::try_from(left.min(buf.len() as u64)).unwrap_or(buf.len());
        let n = f
            .read(buf.get_mut(..want).unwrap_or(&mut []))
            .map_err(|e| SaveError::io("file to hash", &e))?;
        if n == 0 {
            return Err(SaveError::Io {
                what: "file to hash".into(),
                kind: std::io::ErrorKind::UnexpectedEof,
                message: "file is shorter than when it was listed".into(),
            });
        }
        hasher.update(buf.get(..n).unwrap_or(&[]));
        left -= n as u64;
    }
    Ok(to_hex(&hasher.finalize()))
}

/// Combine per-file digests into the folder hash.
#[must_use]
pub fn combine(files: &[FileDigest]) -> String {
    let mut h = Sha256::new();
    for f in files {
        h.update(format!("{}\t{}\t{}\n", f.name, f.size, f.sha256).as_bytes());
    }
    to_hex(&h.finalize())
}

/// Digest every regular file of an opened save folder.
///
/// # Errors
///
/// [`SaveError::Io`] if a file cannot be read.
pub fn digest_folder(save: &OriginalSave) -> Result<FolderDigest, SaveError> {
    let mut entries: Vec<(String, String, u64)> = Vec::new();
    for f in &save.files {
        entries.push((f.name.to_ascii_lowercase(), f.name.clone(), f.size));
    }
    for e in &save.extra_files {
        if e.kind == EntryKind::File {
            entries.push((e.name.to_ascii_lowercase(), e.name.clone(), e.size));
        }
    }
    entries.sort();
    let mut files = Vec::with_capacity(entries.len());
    for (lower, disk, size) in entries {
        files.push(FileDigest {
            name: lower,
            size,
            sha256: hash_file(&save.path.join(&disk), size)?,
        });
    }
    let content_hash = combine(&files);
    Ok(FolderDigest {
        files,
        content_hash,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_and_known_vector() {
        assert_eq!(to_hex(&[0, 1, 0xAB, 0xFF]), "0001abff");
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("f");
        std::fs::write(&p, b"abc").unwrap();
        assert_eq!(
            hash_file(&p, 3).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        // Reading fewer bytes than the file has hashes the prefix only.
        assert_eq!(
            hash_file(&p, 1).unwrap(),
            "ca978112ca1bbdcafac231b39a23dc4da786eff8147c4e72b9807785afee48bb"
        );
        // Longer than the file is an error.
        assert!(hash_file(&p, 4).is_err());
    }

    #[test]
    fn hash_ignores_name_case_and_folder_but_not_content() {
        let make = |dir: &Path, nfo: &str, content: &[u8]| {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join(nfo), content).unwrap();
            std::fs::write(dir.join("Screen.tga"), b"tga").unwrap();
            digest_folder(&OriginalSave::open(dir).unwrap())
                .unwrap()
                .content_hash
        };
        let d = tempfile::tempdir().unwrap();
        let a = make(&d.path().join("one"), "savenfo.res", b"data");
        let b = make(&d.path().join("two copy"), "SAVENFO.RES", b"data");
        let c = make(&d.path().join("three"), "savenfo.res", b"other");
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert_eq!(a.len(), 64);
    }
}
