// SPDX-License-Identifier: GPL-3.0-or-later
//! Small file-system helpers shared by the modules.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// Finds `name` directly inside `dir`, ignoring case. Returns the real path.
pub(crate) fn child_ci(dir: &Path, name: &str) -> Option<PathBuf> {
    let wanted = name.to_lowercase();
    let exact = dir.join(name);
    if exact.exists() {
        return Some(exact);
    }
    for entry in fs::read_dir(dir).ok()?.flatten() {
        if entry.file_name().to_string_lossy().to_lowercase() == wanted {
            return Some(entry.path());
        }
    }
    None
}

/// Resolves a relative path (either separator) under `root`, one component at
/// a time, ignoring case.
pub(crate) fn path_ci(root: &Path, relative: &str) -> Option<PathBuf> {
    let mut current = root.to_path_buf();
    for part in relative.split(['\\', '/']).filter(|p| !p.is_empty()) {
        current = child_ci(&current, part)?;
    }
    Some(current)
}

/// SHA-256 of a file as lowercase hex, streamed.
pub(crate) fn sha256_file(path: &Path) -> Option<String> {
    let mut file = fs::File::open(path).ok()?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Some(hex(&hasher.finalize()))
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}

/// Total size in bytes of the regular files under `dir`, to `depth` levels.
/// Symbolic links are not followed.
pub(crate) fn dir_size(dir: &Path, depth: usize) -> u64 {
    let Ok(read) = fs::read_dir(dir) else {
        return 0;
    };
    let mut total = 0u64;
    for entry in read.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_file() {
            total = total.saturating_add(entry.metadata().map_or(0, |m| m.len()));
        } else if kind.is_dir() && depth > 0 {
            total = total.saturating_add(dir_size(&entry.path(), depth - 1));
        }
    }
    total
}
