// SPDX-License-Identifier: GPL-3.0-or-later

//! `saves intake`: safely take a downloaded pack of saves into
//! `<lab>/private/saves/community/<source>/<pack-id>/` and write its
//! `provenance.toml` (PLAN section 3).
//!
//! There are two inputs, both **hostile**:
//!
//! * a `.zip` archive, which Cotoroid extracts itself (`intake_mode = "zip"`);
//! * a directory that someone else already extracted (`--dir`,
//!   `intake_mode = "extracted-dir"`), for example from a `.7z` that Cotoroid
//!   cannot read. The directory is only read, never changed or moved. The
//!   archive it came from can be named (`--archive`, hashed but not opened as
//!   an archive) or its hash supplied (`--archive-sha256`), so the provenance
//!   can say honestly that Cotoroid did not do the extraction.
//!
//! Both are two-pass and never write outside the destination:
//!
//! 1. *Validate* every entry before a byte is written. For a zip this is the
//!    central directory, without decompressing; for a directory it is a walk
//!    of the tree. Checked: entry count, names (no absolute paths, no `..`, no
//!    drive letters or `:` (NTFS streams), no control characters, no Windows
//!    reserved names, bounded length and depth), no case-insensitive
//!    duplicates, no file/directory conflicts, no symlinks, junctions, reparse
//!    points or other special entries, no executable file names, per-file and
//!    total sizes within bounds. A directory's files also have their first
//!    bytes checked against executable magic numbers. A zip is additionally
//!    checked for encryption, compression methods and expansion ratios. Any
//!    violation refuses the whole input before a byte is written.
//! 2. *Extract* (zip) or *copy* (directory; never move) into a staging
//!    directory next to the destination. Sizes are enforced on the bytes
//!    actually produced or read (declared sizes are not trusted), executable
//!    magic numbers (`MZ`, ELF, `#!`, Mach-O) are refused whatever the name,
//!    files are created exclusively and marked read-only. The staging
//!    directory is renamed to the destination only on success and removed on
//!    failure.
//!
//! [`dry_run`] runs pass 1 (and, for a directory, reads and hashes every file)
//! without writing anything, not even a quarantine record.
//!
//! A refused or failed input leaves a record at
//! `<lab>/private/saves/quarantine/intake-<hash prefix>/reason.txt`.
//! `source` and `pack-id` are slugs (`[a-z0-9][a-z0-9._-]*`), so the
//! destination cannot leave `community/`. An existing destination is never
//! overwritten.
//!
//! `provenance.toml` records `tree_sha256`, a hash of the files taken in (see
//! [`Manifest`]), whichever way they arrived.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

use sha2::{Digest, Sha256};
use zip::CompressionMethod;
use zip::ZipArchive;

use crate::saves_scan::{BlindCatalogue, ScanOptions, ScanReport, scan, write_quarantine};

/// Largest archive file accepted.
pub const MAX_ARCHIVE_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// Most entries (files and directories) in an archive or tree.
pub const MAX_ENTRIES: usize = 20_000;
/// Largest single extracted file.
pub const MAX_ENTRY_BYTES: u64 = 512 * 1024 * 1024;
/// Largest total of extracted bytes.
pub const MAX_TOTAL_BYTES: u64 = 4 * 1024 * 1024 * 1024;
/// Entries above [`RATIO_FLOOR_BYTES`] may not expand by more than this factor.
pub const MAX_RATIO: u64 = 200;
/// Entries at or below this size are exempt from the ratio rule.
pub const RATIO_FLOOR_BYTES: u64 = 1024 * 1024;
/// Most directory levels in an entry path.
pub const MAX_PATH_DEPTH: usize = 12;
/// Longest single path component.
pub const MAX_COMPONENT_LEN: usize = 255;
/// Longest whole path.
pub const MAX_PATH_LEN: usize = 480;
/// Longest slug for `source` and `pack-id`.
pub const MAX_SLUG_LEN: usize = 64;

/// File extensions (lowercase) that are never extracted.
pub const DENIED_EXTENSIONS: &[&str] = &[
    "app", "apk", "bash", "bat", "cmd", "com", "cpl", "dll", "dmg", "drv", "exe", "gadget", "hta",
    "inf", "jar", "js", "jse", "lnk", "msi", "msix", "appx", "msp", "mst", "ocx", "pif", "ps1",
    "psm1", "pl", "py", "pyc", "rb", "reg", "scf", "scr", "sh", "so", "sys", "url", "vbe", "vbs",
    "wsf", "wsh", "dylib",
];

const RESERVED_NAMES: &[&str] = &[
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// The size bounds of a tree walk (a struct so tests can use small ones).
#[derive(Debug, Clone, Copy)]
struct Limits {
    max_entries: usize,
    max_entry_bytes: u64,
    max_total_bytes: u64,
}

const LIMITS: Limits = Limits {
    max_entries: MAX_ENTRIES,
    max_entry_bytes: MAX_ENTRY_BYTES,
    max_total_bytes: MAX_TOTAL_BYTES,
};

/// Why an input was refused or failed.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum IntakeError {
    /// `source` or `pack-id` is not a slug.
    #[error(
        "`{0}` is not a valid slug (use a-z, 0-9, `.`, `_`, `-`; at most {MAX_SLUG_LEN} characters; no leading `.`)"
    )]
    BadSlug(String),
    /// The archive path is not a regular file.
    #[error("the archive is not a regular file")]
    NotAFile,
    /// The `--dir` path is not a directory.
    #[error("the source is not a directory")]
    NotADirectory,
    /// A supplied archive hash is not 64 hexadecimal digits.
    #[error("the archive SHA-256 must be 64 hexadecimal digits")]
    BadArchiveHash,
    /// The archive file is too large.
    #[error("the archive is {0} bytes; the limit is {MAX_ARCHIVE_BYTES}")]
    ArchiveTooLarge(u64),
    /// The destination already exists.
    #[error("the destination already exists: {0}")]
    DestinationExists(String),
    /// The zip cannot be read.
    #[error("not a readable zip archive: {0}")]
    BadZip(String),
    /// An entry was refused.
    #[error("entry {index} refused: {reason}")]
    Unsafe {
        /// Entry index (central directory order for a zip, walk order for a
        /// directory).
        index: usize,
        /// Why (fixed text; never the entry's name or content).
        reason: &'static str,
    },
    /// The input as a whole is over a limit.
    #[error("input refused: {0}")]
    Limit(&'static str),
    /// A file system operation failed.
    #[error("{what}: {message}")]
    Io {
        /// What was being done.
        what: &'static str,
        /// The error text.
        message: String,
    },
}

impl IntakeError {
    fn io(what: &'static str, e: &std::io::Error) -> Self {
        Self::Io {
            what,
            message: e.to_string(),
        }
    }

    /// A stable short code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::BadSlug(_) => "bad-slug",
            Self::NotAFile => "not-a-file",
            Self::NotADirectory => "not-a-directory",
            Self::BadArchiveHash => "bad-archive-hash",
            Self::ArchiveTooLarge(_) => "archive-too-large",
            Self::DestinationExists(_) => "destination-exists",
            Self::BadZip(_) => "bad-zip",
            Self::Unsafe { .. } => "unsafe-entry",
            Self::Limit(_) => "limit",
            Self::Io { .. } => "io",
        }
    }
}

/// Provenance fields given on the command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Provenance {
    /// `source_url`.
    pub source_url: String,
    /// `uploader`.
    pub uploader: String,
    /// `claimed_edition`: steam, gog, disc or unknown.
    pub claimed_edition: String,
    /// `claimed_k1cp`: a version, `none` or `unknown`.
    pub claimed_k1cp: String,
    /// `claimed_mods`.
    pub claimed_mods: Vec<String>,
    /// `playthrough_hint`.
    pub playthrough_hint: String,
    /// `notes`.
    pub notes: String,
    /// `downloaded` as `YYYY-MM-DD`.
    pub downloaded: String,
}

/// A directory that was extracted from an archive by something else.
#[derive(Debug, Clone)]
pub struct DirInput {
    /// The extracted tree. Only read.
    pub dir: PathBuf,
    /// The archive it came from: hashed (as bytes), never opened as an archive.
    pub archive: Option<PathBuf>,
    /// The archive's SHA-256 when the file is not at hand (64 hex digits).
    /// Not used when `archive` is given.
    pub archive_sha256: Option<String>,
}

/// What to take in.
#[derive(Debug, Clone)]
pub enum IntakeInput {
    /// A zip file that Cotoroid extracts (`intake_mode = "zip"`).
    Zip(PathBuf),
    /// A directory someone else extracted (`intake_mode = "extracted-dir"`).
    Dir(DirInput),
}

/// What to take in and where to put it.
#[derive(Debug, Clone)]
pub struct IntakeRequest {
    /// The zip file or the extracted directory.
    pub input: IntakeInput,
    /// `<lab>/private/saves`.
    pub saves_root: PathBuf,
    /// The lab root (for display paths).
    pub lab_root: PathBuf,
    /// Source slug (`deadlystream`, `nexus`, ...).
    pub source: String,
    /// Pack slug; derived from the input's name and archive hash when `None`.
    pub pack_id: Option<String>,
    /// Provenance fields.
    pub provenance: Provenance,
}

/// What an intake did.
#[derive(Debug)]
pub struct IntakeReport {
    /// The destination directory.
    pub destination: PathBuf,
    /// `zip` or `extracted-dir`.
    pub intake_mode: &'static str,
    /// SHA-256 of the archive; `None` for a directory with no archive named.
    pub archive_sha256: Option<String>,
    /// SHA-256 of the files taken in (see [`Manifest`]).
    pub tree_sha256: String,
    /// Files extracted or copied.
    pub files: usize,
    /// Directories created.
    pub dirs: usize,
    /// Bytes extracted or copied.
    pub bytes: u64,
    /// The scan of the saves taken in (classification not attempted).
    pub scan: ScanReport,
    /// Quarantine records written.
    pub quarantined: usize,
}

/// What a dry run found (nothing was written).
#[derive(Debug)]
pub struct DryRunReport {
    /// Where an intake would put the pack.
    pub destination: PathBuf,
    /// `zip` or `extracted-dir`.
    pub intake_mode: &'static str,
    /// SHA-256 of the archive; `None` for a directory with no archive named.
    pub archive_sha256: Option<String>,
    /// SHA-256 of the files (see [`Manifest`]); `None` for a zip, whose
    /// contents a dry run does not decompress.
    pub tree_sha256: Option<String>,
    /// Files that would be taken in.
    pub files: usize,
    /// Directories that would be created.
    pub dirs: usize,
    /// Bytes that would be written (declared sizes for a zip).
    pub bytes: u64,
    /// What this dry run did not check.
    pub note: Option<&'static str>,
}

/// Whether `s` is a slug.
#[must_use]
pub fn is_slug(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= MAX_SLUG_LEN
        && s.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-')
        })
        && !s.starts_with('.')
        && !s.ends_with('.')
}

/// A slug made from arbitrary text (lowercase, other characters become `-`).
#[must_use]
pub fn slugify(s: &str) -> String {
    let mut out: String = s
        .chars()
        .map(|c| {
            let c = c.to_ascii_lowercase();
            if c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '-') {
                c
            } else {
                '-'
            }
        })
        .collect();
    out.truncate(40);
    let out = out.trim_matches('-').to_owned();
    if out.is_empty() {
        "pack".to_owned()
    } else {
        out
    }
}

/// Validate and normalise an entry name into path components.
///
/// # Errors
///
/// A fixed reason string.
pub fn normalise_name(name: &str, is_dir: bool) -> Result<Vec<String>, &'static str> {
    if name.is_empty() {
        return Err("empty name");
    }
    if name.len() > MAX_PATH_LEN {
        return Err("path too long");
    }
    if name.starts_with('/') || name.starts_with('\\') {
        return Err("absolute path");
    }
    if name.chars().any(|c| c.is_control()) {
        return Err("control character in name");
    }
    let mut parts = Vec::new();
    for raw in name.split(['/', '\\']) {
        if raw.is_empty() || raw == "." {
            continue;
        }
        if raw == ".." {
            return Err("parent directory component");
        }
        if raw.len() > MAX_COMPONENT_LEN {
            return Err("path component too long");
        }
        if raw.contains([':', '<', '>', '"', '|', '?', '*']) {
            return Err("character not allowed in a file name");
        }
        if raw.ends_with('.') || raw.ends_with(' ') {
            return Err("name ends with a dot or space");
        }
        let stem = raw.split('.').next().unwrap_or("").to_ascii_lowercase();
        if RESERVED_NAMES.contains(&stem.as_str()) {
            return Err("reserved device name");
        }
        parts.push(raw.to_owned());
    }
    if parts.is_empty() && !is_dir {
        return Err("empty name");
    }
    if parts.len() > MAX_PATH_DEPTH {
        return Err("path too deep");
    }
    if !is_dir
        && let Some(last) = parts.last()
        && let Some((_, ext)) = last.rsplit_once('.')
        && DENIED_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str())
    {
        return Err("executable or script file name");
    }
    Ok(parts)
}

/// Whether the first bytes of a file look like an executable.
#[must_use]
pub fn looks_executable(head: &[u8]) -> bool {
    head.starts_with(b"MZ")
        || head.starts_with(b"\x7fELF")
        || head.starts_with(b"#!")
        || head.starts_with(&[0xCF, 0xFA, 0xED, 0xFE])
        || head.starts_with(&[0xCE, 0xFA, 0xED, 0xFE])
        || head.starts_with(&[0xFE, 0xED, 0xFA, 0xCE])
        || head.starts_with(&[0xFE, 0xED, 0xFA, 0xCF])
        || head.starts_with(&[0xCA, 0xFE, 0xBA, 0xBE])
}

#[derive(Debug, Clone)]
struct Planned {
    index: usize,
    parts: Vec<String>,
    is_dir: bool,
    size: u64,
    /// The source file (directory mode only).
    src: Option<PathBuf>,
}

/// What a pass 2 produced.
#[derive(Debug)]
struct Built {
    files: usize,
    dirs: usize,
    bytes: u64,
    tree_sha256: String,
}

/// The hash of the files taken in, whichever way they arrived.
///
/// One line per regular file, `<sha256 of the file>  <size in bytes>  <path>`
/// with `/` separators and the path's own case, each ended by `\n`, sorted by
/// path (byte order). `tree_sha256` is the SHA-256 of those lines
/// concatenated. Directories do not appear (empty ones are not content), so
/// the same files give the same hash from a zip or from an extracted tree.
#[derive(Debug, Default)]
pub struct Manifest {
    lines: Vec<(String, String)>,
}

impl Manifest {
    fn add(&mut self, parts: &[String], sha256: &str, size: u64) {
        let path = parts.join("/");
        let line = format!("{sha256}  {size}  {path}\n");
        self.lines.push((path, line));
    }

    fn finish(mut self) -> String {
        self.lines.sort();
        let mut h = Sha256::new();
        for (_, line) in &self.lines {
            h.update(line.as_bytes());
        }
        cotoroid_save::digest::to_hex(&h.finalize())
    }
}

/// Record `parts` as taken; refuses case-insensitive duplicates.
fn register_path(
    seen: &mut BTreeMap<String, bool>,
    parts: &[String],
    is_dir: bool,
) -> Result<(), &'static str> {
    if parts.is_empty() {
        return Ok(());
    }
    let key = parts.join("/").to_lowercase();
    match seen.insert(key, is_dir) {
        Some(prev) if !(prev && is_dir) => Err("duplicate path"),
        _ => Ok(()),
    }
}

/// No file may also be a directory prefix of another entry.
fn check_file_dir_conflicts(seen: &BTreeMap<String, bool>) -> Result<(), &'static str> {
    for (path, is_dir) in seen {
        if *is_dir {
            continue;
        }
        let prefix = format!("{path}/");
        if seen
            .range(prefix.clone()..)
            .next()
            .is_some_and(|(k, _)| k.starts_with(&prefix))
        {
            return Err("a file and a directory share a path");
        }
    }
    Ok(())
}

/// Pass 1 (zip): check every entry from the central directory.
fn plan<R: Read + std::io::Seek>(archive: &mut ZipArchive<R>) -> Result<Vec<Planned>, IntakeError> {
    let n = archive.len();
    if n > MAX_ENTRIES {
        return Err(IntakeError::Limit("too many entries"));
    }
    let mut planned = Vec::with_capacity(n);
    let mut seen: BTreeMap<String, bool> = BTreeMap::new(); // lowercased path -> is_dir
    let mut total: u64 = 0;
    for index in 0..n {
        let unsafe_ = |reason| IntakeError::Unsafe { index, reason };
        let f = archive
            .by_index_raw(index)
            .map_err(|e| IntakeError::BadZip(e.to_string()))?;
        if f.encrypted() {
            return Err(unsafe_("encrypted entry"));
        }
        if !matches!(
            f.compression(),
            CompressionMethod::Stored | CompressionMethod::Deflated
        ) {
            return Err(unsafe_("unsupported compression method"));
        }
        let mode_type = f.unix_mode().map(|m| m & 0o170_000);
        match mode_type {
            None | Some(0 | 0o100_000 | 0o040_000) => {}
            Some(0o120_000) => return Err(unsafe_("symbolic link")),
            Some(_) => return Err(unsafe_("special file")),
        }
        let is_dir = f.is_dir();
        let name = f.name().map_err(|_| unsafe_("name is not valid text"))?;
        let parts = normalise_name(&name, is_dir).map_err(unsafe_)?;
        let size = f.size();
        if !is_dir {
            if size > MAX_ENTRY_BYTES {
                return Err(unsafe_("file too large"));
            }
            total = total.saturating_add(size);
            if total > MAX_TOTAL_BYTES {
                return Err(IntakeError::Limit("extracted size too large"));
            }
            if size > RATIO_FLOOR_BYTES && size / f.compressed_size().max(1) > MAX_RATIO {
                return Err(unsafe_("compression ratio too high"));
            }
        }
        register_path(&mut seen, &parts, is_dir).map_err(unsafe_)?;
        planned.push(Planned {
            index,
            parts,
            is_dir,
            size,
            src: None,
        });
    }
    check_file_dir_conflicts(&seen).map_err(|reason| IntakeError::Unsafe { index: 0, reason })?;
    Ok(planned)
}

/// Whether the metadata describes a Windows reparse point (junction, mount
/// point, symlink, cloud placeholder...).
#[cfg(windows)]
fn is_reparse_point(meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn is_reparse_point(_meta: &fs::Metadata) -> bool {
    false
}

/// The first bytes of a file (at most 8).
fn read_head(path: &Path) -> Result<Vec<u8>, IntakeError> {
    let f = File::open(path).map_err(|e| IntakeError::io("cannot open a source file", &e))?;
    let mut head = Vec::with_capacity(8);
    f.take(8)
        .read_to_end(&mut head)
        .map_err(|e| IntakeError::io("cannot read a source file", &e))?;
    Ok(head)
}

/// Pass 1 (directory): walk the tree without following links and check every
/// entry. Reads at most the first 8 bytes of each file.
fn plan_dir(root: &Path, limits: &Limits) -> Result<Vec<Planned>, IntakeError> {
    let meta = fs::symlink_metadata(root)
        .map_err(|e| IntakeError::io("cannot stat the source directory", &e))?;
    if meta.file_type().is_symlink() || is_reparse_point(&meta) {
        return Err(IntakeError::Unsafe {
            index: 0,
            reason: "the source directory is a link",
        });
    }
    if !meta.is_dir() {
        return Err(IntakeError::NotADirectory);
    }
    let mut planned: Vec<Planned> = Vec::new();
    let mut seen: BTreeMap<String, bool> = BTreeMap::new();
    let mut total: u64 = 0;
    let mut stack: Vec<(PathBuf, Vec<String>)> = vec![(root.to_path_buf(), Vec::new())];
    while let Some((dir, prefix)) = stack.pop() {
        let mut names: Vec<std::ffi::OsString> = fs::read_dir(&dir)
            .map_err(|e| IntakeError::io("cannot list a source directory", &e))?
            .map(|e| e.map(|e| e.file_name()))
            .collect::<Result<_, _>>()
            .map_err(|e| IntakeError::io("cannot list a source directory", &e))?;
        names.sort();
        for name in names {
            let index = planned.len();
            let unsafe_ = |reason| IntakeError::Unsafe { index, reason };
            if index >= limits.max_entries {
                return Err(IntakeError::Limit("too many entries"));
            }
            let name_str = name
                .to_str()
                .ok_or_else(|| unsafe_("name is not valid text"))?;
            let path = dir.join(&name);
            let m = fs::symlink_metadata(&path)
                .map_err(|e| IntakeError::io("cannot stat a source entry", &e))?;
            let ft = m.file_type();
            if ft.is_symlink() {
                return Err(unsafe_("symbolic link"));
            }
            if is_reparse_point(&m) {
                return Err(unsafe_("reparse point"));
            }
            let is_dir = ft.is_dir();
            if !is_dir && !ft.is_file() {
                return Err(unsafe_("special file"));
            }
            let mut rel = prefix.clone();
            rel.push(name_str.to_owned());
            if rel.len() > MAX_PATH_DEPTH {
                return Err(unsafe_("path too deep"));
            }
            let parts = normalise_name(&rel.join("/"), is_dir).map_err(unsafe_)?;
            if parts != rel {
                return Err(unsafe_("name changed by normalisation"));
            }
            let size = if is_dir { 0 } else { m.len() };
            if !is_dir {
                if size > limits.max_entry_bytes {
                    return Err(unsafe_("file too large"));
                }
                total = total.saturating_add(size);
                if total > limits.max_total_bytes {
                    return Err(IntakeError::Limit("extracted size too large"));
                }
                if looks_executable(&read_head(&path)?) {
                    return Err(unsafe_("executable content"));
                }
            }
            register_path(&mut seen, &parts, is_dir).map_err(unsafe_)?;
            if is_dir {
                stack.push((path.clone(), rel));
            }
            planned.push(Planned {
                index,
                parts,
                is_dir,
                size,
                src: Some(path),
            });
        }
    }
    check_file_dir_conflicts(&seen).map_err(|reason| IntakeError::Unsafe { index: 0, reason })?;
    Ok(planned)
}

fn sha256_file(path: &Path) -> Result<String, IntakeError> {
    let mut f = File::open(path).map_err(|e| IntakeError::io("cannot open the archive", &e))?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = f
            .read(&mut buf)
            .map_err(|e| IntakeError::io("cannot read the archive", &e))?;
        if n == 0 {
            break;
        }
        h.update(buf.get(..n).unwrap_or(&[]));
    }
    Ok(cotoroid_save::digest::to_hex(&h.finalize()))
}

/// The staging path of an entry, checked to be inside `staging`.
fn target_path(staging: &Path, p: &Planned) -> Result<PathBuf, IntakeError> {
    let mut rel = PathBuf::new();
    for part in &p.parts {
        rel.push(part);
    }
    // Defence in depth: every component is a plain name.
    if rel.components().any(|c| !matches!(c, Component::Normal(_))) {
        return Err(IntakeError::Unsafe {
            index: p.index,
            reason: "path escapes the destination",
        });
    }
    let target = staging.join(&rel);
    if !target.starts_with(staging) {
        return Err(IntakeError::Unsafe {
            index: p.index,
            reason: "path escapes the destination",
        });
    }
    Ok(target)
}

fn mark_read_only(target: &Path) -> Result<(), IntakeError> {
    let mut perms = fs::metadata(target)
        .map_err(|e| IntakeError::io("cannot stat a file", &e))?
        .permissions();
    perms.set_readonly(true);
    fs::set_permissions(target, perms)
        .map_err(|e| IntakeError::io("cannot mark a file read-only", &e))
}

/// Create the target file of a planned entry (and its parents), exclusively.
fn create_target(target: &Path) -> Result<File, IntakeError> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|e| IntakeError::io("cannot create a directory", &e))?;
    }
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(target)
        .map_err(|e| IntakeError::io("cannot create a file", &e))
}

/// Extract into `staging` (which must not exist yet and is inside the
/// destination's parent).
fn extract<R: Read + std::io::Seek>(
    archive: &mut ZipArchive<R>,
    planned: &[Planned],
    staging: &Path,
) -> Result<Built, IntakeError> {
    fs::create_dir(staging)
        .map_err(|e| IntakeError::io("cannot create the staging directory", &e))?;
    let (mut files, mut dirs, mut total) = (0usize, 0usize, 0u64);
    let mut manifest = Manifest::default();
    for p in planned {
        let target = target_path(staging, p)?;
        if p.is_dir {
            fs::create_dir_all(&target)
                .map_err(|e| IntakeError::io("cannot create a directory", &e))?;
            dirs += 1;
            continue;
        }
        let entry = archive
            .by_index(p.index)
            .map_err(|e| IntakeError::BadZip(e.to_string()))?;
        let mut out = create_target(&target)?;
        // Bound by the declared size: the decompressor must not produce more.
        let mut limited = entry.take(p.size.min(MAX_ENTRY_BYTES) + 1);
        let mut buf = vec![0u8; 64 * 1024];
        let mut written: u64 = 0;
        let mut hasher = Sha256::new();
        loop {
            let n = limited
                .read(&mut buf)
                .map_err(|e| IntakeError::io("cannot decompress an entry", &e))?;
            if n == 0 {
                break;
            }
            let chunk = buf.get(..n).unwrap_or(&[]);
            if written == 0 && looks_executable(chunk) {
                return Err(IntakeError::Unsafe {
                    index: p.index,
                    reason: "executable content",
                });
            }
            written += n as u64;
            total += n as u64;
            if written > p.size || total > MAX_TOTAL_BYTES {
                return Err(IntakeError::Unsafe {
                    index: p.index,
                    reason: "entry is larger than it declared",
                });
            }
            hasher.update(chunk);
            out.write_all(chunk)
                .map_err(|e| IntakeError::io("cannot write a file", &e))?;
        }
        drop(out);
        mark_read_only(&target)?;
        manifest.add(
            &p.parts,
            &cotoroid_save::digest::to_hex(&hasher.finalize()),
            written,
        );
        files += 1;
    }
    Ok(Built {
        files,
        dirs,
        bytes: total,
        tree_sha256: manifest.finish(),
    })
}

/// Read one planned source file, enforcing its planned size on the bytes
/// actually read, refusing executable content, hashing it and (when `out` is
/// given) writing it. Returns the file's SHA-256.
fn read_source_file(
    p: &Planned,
    mut out: Option<&mut File>,
    total: &mut u64,
    limits: &Limits,
) -> Result<String, IntakeError> {
    let unsafe_ = |reason| IntakeError::Unsafe {
        index: p.index,
        reason,
    };
    let src = p.src.as_ref().ok_or_else(|| unsafe_("no source path"))?;
    let f = File::open(src).map_err(|e| IntakeError::io("cannot open a source file", &e))?;
    let meta = f
        .metadata()
        .map_err(|e| IntakeError::io("cannot stat a source file", &e))?;
    if !meta.is_file() {
        return Err(unsafe_("special file"));
    }
    let mut limited = f.take(p.size.min(limits.max_entry_bytes) + 1);
    let mut buf = vec![0u8; 64 * 1024];
    let mut written: u64 = 0;
    let mut hasher = Sha256::new();
    loop {
        let n = limited
            .read(&mut buf)
            .map_err(|e| IntakeError::io("cannot read a source file", &e))?;
        if n == 0 {
            break;
        }
        let chunk = buf.get(..n).unwrap_or(&[]);
        if written == 0 && looks_executable(chunk) {
            return Err(unsafe_("executable content"));
        }
        written += n as u64;
        *total += n as u64;
        if written > p.size || *total > limits.max_total_bytes {
            return Err(unsafe_("entry is larger than it declared"));
        }
        hasher.update(chunk);
        if let Some(o) = out.as_mut() {
            o.write_all(chunk)
                .map_err(|e| IntakeError::io("cannot write a file", &e))?;
        }
    }
    if written != p.size {
        return Err(unsafe_("file changed while it was read"));
    }
    Ok(cotoroid_save::digest::to_hex(&hasher.finalize()))
}

/// Copy a planned tree into `staging` (which must not exist yet and is inside
/// the destination's parent). The source is only read.
fn copy_tree(planned: &[Planned], staging: &Path, limits: &Limits) -> Result<Built, IntakeError> {
    fs::create_dir(staging)
        .map_err(|e| IntakeError::io("cannot create the staging directory", &e))?;
    let (mut files, mut dirs, mut total) = (0usize, 0usize, 0u64);
    let mut manifest = Manifest::default();
    for p in planned {
        let target = target_path(staging, p)?;
        if p.is_dir {
            fs::create_dir_all(&target)
                .map_err(|e| IntakeError::io("cannot create a directory", &e))?;
            dirs += 1;
            continue;
        }
        let mut out = create_target(&target)?;
        let sha = read_source_file(p, Some(&mut out), &mut total, limits)?;
        drop(out);
        mark_read_only(&target)?;
        manifest.add(&p.parts, &sha, p.size);
        files += 1;
    }
    Ok(Built {
        files,
        dirs,
        bytes: total,
        tree_sha256: manifest.finish(),
    })
}

/// Read and hash every file of a planned tree without writing anything.
fn hash_tree(planned: &[Planned], limits: &Limits) -> Result<Built, IntakeError> {
    let (mut files, mut dirs, mut total) = (0usize, 0usize, 0u64);
    let mut manifest = Manifest::default();
    for p in planned {
        if p.is_dir {
            dirs += 1;
            continue;
        }
        let sha = read_source_file(p, None, &mut total, limits)?;
        manifest.add(&p.parts, &sha, p.size);
        files += 1;
    }
    Ok(Built {
        files,
        dirs,
        bytes: total,
        tree_sha256: manifest.finish(),
    })
}

fn toml_string(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {
                let _ = write!(out, "\\u{:04X}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// What `provenance.toml` states about how the files arrived.
#[derive(Debug, Clone)]
struct Facts {
    /// `zip` or `extracted-dir`.
    intake_mode: &'static str,
    /// `hashed` (Cotoroid hashed the file), `supplied` (given on the command
    /// line) or `none`.
    archive_hash_origin: &'static str,
    archive_sha256: String,
    archive_name: Option<String>,
    tree_sha256: String,
    tree_files: usize,
    tree_bytes: u64,
}

/// The text of `provenance.toml` (PLAN section 3 template).
fn provenance_toml(req: &IntakeRequest, pack_id: &str, f: &Facts) -> String {
    let p = &req.provenance;
    let mods: Vec<String> = p.claimed_mods.iter().map(|m| toml_string(m)).collect();
    let extracted_by = if f.intake_mode == "zip" {
        "cotoroid"
    } else {
        "external"
    };
    let mut s = String::new();
    let _ = writeln!(
        s,
        "id               = {}",
        toml_string(&format!("{}-{pack_id}", req.source))
    );
    let _ = writeln!(s, "source_url       = {}", toml_string(&p.source_url));
    let _ = writeln!(s, "source_name      = {}", toml_string(&req.source));
    let _ = writeln!(s, "uploader         = {}", toml_string(&p.uploader));
    let _ = writeln!(s, "downloaded       = {}", p.downloaded);
    let _ = writeln!(s, "intake_mode      = {}", toml_string(f.intake_mode));
    let _ = writeln!(s, "extracted_by     = {}", toml_string(extracted_by));
    let _ = writeln!(s, "archive_sha256   = {}", toml_string(&f.archive_sha256));
    let _ = writeln!(
        s,
        "archive_hash_origin = {}",
        toml_string(f.archive_hash_origin)
    );
    if let Some(name) = &f.archive_name {
        let _ = writeln!(s, "archive_name     = {}", toml_string(name));
    }
    let _ = writeln!(s, "tree_sha256      = {}", toml_string(&f.tree_sha256));
    let _ = writeln!(s, "tree_files       = {}", f.tree_files);
    let _ = writeln!(s, "tree_bytes       = {}", f.tree_bytes);
    let _ = writeln!(s, "claimed_edition  = {}", toml_string(&p.claimed_edition));
    let _ = writeln!(s, "claimed_k1cp     = {}", toml_string(&p.claimed_k1cp));
    let _ = writeln!(s, "claimed_mods     = [{}]", mods.join(", "));
    let _ = writeln!(s, "playthrough_hint = {}", toml_string(&p.playthrough_hint));
    let _ = writeln!(s, "notes            = {}", toml_string(&p.notes));
    s
}

/// Whether `s` is a `YYYY-MM-DD` date.
#[must_use]
pub fn is_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10
        && b.iter().enumerate().all(|(i, c)| match i {
            4 | 7 => *c == b'-',
            _ => c.is_ascii_digit(),
        })
}

/// `YYYY-MM-DD` (UTC) for a count of days since 1970-01-01.
#[must_use]
pub fn civil_date(days_since_epoch: i64) -> String {
    // Howard Hinnant's civil_from_days.
    let z = days_since_epoch + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}")
}

/// What is known about the input before pass 1.
#[derive(Debug)]
struct Resolved {
    intake_mode: &'static str,
    archive_sha256: Option<String>,
    archive_hash_origin: &'static str,
    archive_name: Option<String>,
    /// The name of the zip or directory (for the quarantine record).
    input_name: String,
    /// Names the quarantine record (`intake-<first 16>`).
    quarantine_key: String,
    pack_id: String,
}

fn file_name_of(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Check the slugs, stat and hash the archive, and settle the pack id. Reads
/// only.
fn resolve(req: &IntakeRequest) -> Result<Resolved, IntakeError> {
    if !is_slug(&req.source) {
        return Err(IntakeError::BadSlug(req.source.clone()));
    }
    if let Some(p) = &req.pack_id
        && !is_slug(p)
    {
        return Err(IntakeError::BadSlug(p.clone()));
    }
    let r = match &req.input {
        IntakeInput::Zip(archive) => {
            let meta = fs::symlink_metadata(archive)
                .map_err(|e| IntakeError::io("cannot stat the archive", &e))?;
            if !meta.is_file() {
                return Err(IntakeError::NotAFile);
            }
            if meta.len() > MAX_ARCHIVE_BYTES {
                return Err(IntakeError::ArchiveTooLarge(meta.len()));
            }
            let sha256 = sha256_file(archive)?;
            let pack_id = req.pack_id.clone().unwrap_or_else(|| {
                let stem = archive
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default();
                format!("{}-{}", slugify(&stem), sha256.get(..8).unwrap_or(""))
            });
            Resolved {
                intake_mode: "zip",
                archive_hash_origin: "hashed",
                archive_name: Some(file_name_of(archive)),
                input_name: file_name_of(archive),
                quarantine_key: sha256.clone(),
                archive_sha256: Some(sha256),
                pack_id,
            }
        }
        IntakeInput::Dir(d) => {
            // The archive is hashed as bytes (any size, any format) and never
            // opened as an archive.
            let (archive_sha256, origin, archive_name) = match (&d.archive, &d.archive_sha256) {
                (Some(path), _) => {
                    let meta = fs::symlink_metadata(path)
                        .map_err(|e| IntakeError::io("cannot stat the archive", &e))?;
                    if !meta.is_file() {
                        return Err(IntakeError::NotAFile);
                    }
                    (Some(sha256_file(path)?), "hashed", Some(file_name_of(path)))
                }
                (None, Some(hex)) => {
                    let hex = hex.trim().to_ascii_lowercase();
                    if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                        return Err(IntakeError::BadArchiveHash);
                    }
                    (Some(hex), "supplied", None)
                }
                (None, None) => (None, "none", None),
            };
            let dir_name = file_name_of(&d.dir);
            let pack_id = req.pack_id.clone().unwrap_or_else(|| {
                match archive_sha256.as_deref().and_then(|h| h.get(..8)) {
                    Some(h) => format!("{}-{h}", slugify(&dir_name)),
                    None => slugify(&dir_name),
                }
            });
            let quarantine_key = archive_sha256.clone().unwrap_or_else(|| {
                let mut h = Sha256::new();
                h.update(b"extracted-dir:");
                h.update(d.dir.to_string_lossy().as_bytes());
                cotoroid_save::digest::to_hex(&h.finalize())
            });
            Resolved {
                intake_mode: "extracted-dir",
                archive_sha256,
                archive_hash_origin: origin,
                archive_name,
                input_name: dir_name,
                quarantine_key,
                pack_id,
            }
        }
    };
    if !is_slug(&r.pack_id) {
        return Err(IntakeError::BadSlug(r.pack_id));
    }
    Ok(r)
}

fn write_intake_quarantine(saves_root: &Path, r: &Resolved, err: &IntakeError) {
    let id = format!(
        "intake-{}",
        r.quarantine_key.get(..16).unwrap_or(&r.quarantine_key)
    );
    let dir = saves_root.join("quarantine").join(&id);
    if fs::create_dir_all(&dir).is_err() {
        return;
    }
    let mut text = format!(
        "intake-id: {id}\nintake-mode: {}\ninput: {}\n",
        r.intake_mode, r.input_name
    );
    if let Some(name) = &r.archive_name {
        let _ = writeln!(text, "archive: {name}");
    }
    if let Some(sha) = &r.archive_sha256 {
        let _ = writeln!(text, "archive-sha256: {sha}");
    }
    let _ = write!(
        text,
        "code: {}\nreason: {err}\nnote: this is a record only; nothing was extracted\n",
        err.code()
    );
    let _ = fs::write(dir.join("reason.txt"), text);
}

/// The destination of a pack, checked: `(parent, destination)`. Reads only.
fn destination_paths(
    req: &IntakeRequest,
    pack_id: &str,
) -> Result<(PathBuf, PathBuf), IntakeError> {
    let community = req.saves_root.join("community");
    let source_dir = community.join(&req.source);
    let destination = source_dir.join(pack_id);
    // The destination is built from two checked slugs under saves_root;
    // refuse if any existing parent is a symlink.
    for p in [&community, &source_dir] {
        if let Ok(m) = fs::symlink_metadata(p)
            && (m.file_type().is_symlink() || is_reparse_point(&m))
        {
            return Err(IntakeError::Unsafe {
                index: 0,
                reason: "a destination directory is a symlink",
            });
        }
    }
    if fs::symlink_metadata(&destination).is_ok() {
        return Err(IntakeError::DestinationExists(pack_id.to_owned()));
    }
    let staging = staging_path(&source_dir, pack_id);
    if fs::symlink_metadata(&staging).is_ok() {
        return Err(IntakeError::DestinationExists(format!(
            ".{pack_id}.partial"
        )));
    }
    Ok((source_dir, destination))
}

fn staging_path(source_dir: &Path, pack_id: &str) -> PathBuf {
    source_dir.join(format!(".{pack_id}.partial"))
}

/// A directory input must not be inside `community/` or contain the saves
/// root (which would copy the staging area into itself).
fn check_source_placement(dir: &Path, saves_root: &Path) -> Result<(), IntakeError> {
    let src = fs::canonicalize(dir)
        .map_err(|e| IntakeError::io("cannot resolve the source directory", &e))?;
    if let Ok(saves) = fs::canonicalize(saves_root) {
        if saves.starts_with(&src) {
            return Err(IntakeError::Unsafe {
                index: 0,
                reason: "the source directory contains the saves root",
            });
        }
        if src.starts_with(saves.join("community")) {
            return Err(IntakeError::Unsafe {
                index: 0,
                reason: "the source directory is inside community",
            });
        }
    }
    Ok(())
}

/// Pass 1 output.
enum Prepared {
    Zip {
        zip: Box<ZipArchive<File>>,
        planned: Vec<Planned>,
    },
    Dir {
        planned: Vec<Planned>,
    },
}

/// Pass 1 for either input. Reads only.
fn prepare(req: &IntakeRequest, limits: &Limits) -> Result<Prepared, IntakeError> {
    match &req.input {
        IntakeInput::Zip(archive) => {
            let file =
                File::open(archive).map_err(|e| IntakeError::io("cannot open the archive", &e))?;
            let mut zip = ZipArchive::new(file).map_err(|e| IntakeError::BadZip(e.to_string()))?;
            let planned = plan(&mut zip)?;
            Ok(Prepared::Zip {
                zip: Box::new(zip),
                planned,
            })
        }
        IntakeInput::Dir(d) => {
            check_source_placement(&d.dir, &req.saves_root)?;
            Ok(Prepared::Dir {
                planned: plan_dir(&d.dir, limits)?,
            })
        }
    }
}

/// Create the parent, fill a staging directory and rename it into place.
/// The staging directory is removed on any failure.
fn stage_and_place(
    source_dir: &Path,
    destination: &Path,
    pack_id: &str,
    fill: impl FnOnce(&Path) -> Result<Built, IntakeError>,
) -> Result<Built, IntakeError> {
    fs::create_dir_all(source_dir)
        .map_err(|e| IntakeError::io("cannot create the destination parent", &e))?;
    let staging = staging_path(source_dir, pack_id);
    if fs::symlink_metadata(&staging).is_ok() {
        return Err(IntakeError::DestinationExists(format!(
            ".{pack_id}.partial"
        )));
    }
    let built = match fill(&staging) {
        Ok(v) => v,
        Err(e) => {
            make_writable_and_remove(&staging);
            return Err(e);
        }
    };
    fs::rename(&staging, destination).map_err(|e| {
        make_writable_and_remove(&staging);
        IntakeError::io("cannot move the pack into place", &e)
    })?;
    Ok(built)
}

/// Run an intake.
///
/// # Errors
///
/// [`IntakeError`]; the refusal is also recorded in the quarantine
/// directory. Nothing is left at the destination on failure, and a source
/// directory is never changed.
pub fn intake(req: &IntakeRequest) -> Result<IntakeReport, IntakeError> {
    let resolved = resolve(req)?;
    let pack_id = resolved.pack_id.clone();

    let result = (|| {
        let (source_dir, destination) = destination_paths(req, &pack_id)?;
        let prepared = prepare(req, &LIMITS)?;
        let built = stage_and_place(
            &source_dir,
            &destination,
            &pack_id,
            |staging| match prepared {
                Prepared::Zip { mut zip, planned } => extract(&mut zip, &planned, staging),
                Prepared::Dir { planned } => copy_tree(&planned, staging, &LIMITS),
            },
        )?;
        Ok((destination, built))
    })();

    match result {
        Err(e) => {
            write_intake_quarantine(&req.saves_root, &resolved, &e);
            Err(e)
        }
        Ok((destination, built)) => {
            let facts = Facts {
                intake_mode: resolved.intake_mode,
                archive_hash_origin: resolved.archive_hash_origin,
                archive_sha256: resolved.archive_sha256.clone().unwrap_or_default(),
                archive_name: resolved.archive_name.clone(),
                tree_sha256: built.tree_sha256.clone(),
                tree_files: built.files,
                tree_bytes: built.bytes,
            };
            fs::write(
                destination.join("provenance.toml"),
                provenance_toml(req, &pack_id, &facts),
            )
            .map_err(|e| IntakeError::io("cannot write provenance.toml", &e))?;
            // Validate what was taken in: parse every save, record failures.
            let blind = BlindCatalogue;
            let report = scan(
                &req.lab_root,
                std::slice::from_ref(&destination),
                (&blind, &blind),
                &ScanOptions::default(),
            );
            let quarantined = write_quarantine(&req.saves_root.join("quarantine"), &report)
                .map_err(|e| IntakeError::Io {
                    what: "cannot write quarantine records",
                    message: e.to_string(),
                })?;
            Ok(IntakeReport {
                destination,
                intake_mode: resolved.intake_mode,
                archive_sha256: resolved.archive_sha256,
                tree_sha256: built.tree_sha256,
                files: built.files,
                dirs: built.dirs,
                bytes: built.bytes,
                scan: report,
                quarantined,
            })
        }
    }
}

/// Validate an input exactly as [`intake`] would and report what it would do,
/// writing nothing (no destination, no staging, no quarantine record).
///
/// For a directory every file is read and hashed, so the report carries the
/// `tree_sha256` an intake would record. For a zip only the central directory
/// is checked; the contents are not decompressed.
///
/// # Errors
///
/// [`IntakeError`], as for [`intake`] but without a quarantine record.
pub fn dry_run(req: &IntakeRequest) -> Result<DryRunReport, IntakeError> {
    let resolved = resolve(req)?;
    let (_, destination) = destination_paths(req, &resolved.pack_id)?;
    let (built, note) = match prepare(req, &LIMITS)? {
        Prepared::Zip { planned, .. } => {
            let files = planned.iter().filter(|p| !p.is_dir).count();
            let bytes = planned.iter().map(|p| p.size).sum();
            (
                (files, planned.len() - files, bytes, None),
                Some(
                    "zip: only the central directory was checked; executable magic numbers and actual sizes are checked while extracting",
                ),
            )
        }
        Prepared::Dir { planned } => {
            let b = hash_tree(&planned, &LIMITS)?;
            ((b.files, b.dirs, b.bytes, Some(b.tree_sha256)), None)
        }
    };
    Ok(DryRunReport {
        destination,
        intake_mode: resolved.intake_mode,
        archive_sha256: resolved.archive_sha256,
        tree_sha256: built.3,
        files: built.0,
        dirs: built.1,
        bytes: built.2,
        note,
    })
}

/// Remove a directory this module created (clearing read-only flags first).
fn make_writable_and_remove(dir: &Path) {
    fn clear(dir: &Path) {
        let Ok(rd) = fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_dir() {
                clear(&p);
            } else if ft.is_file()
                && let Ok(m) = fs::metadata(&p)
            {
                let mut perms = m.permissions();
                #[allow(clippy::permissions_set_readonly_false)]
                perms.set_readonly(false);
                let _ = fs::set_permissions(&p, perms);
            }
        }
    }
    clear(dir);
    let _ = fs::remove_dir_all(dir);
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_save::synthetic::SyntheticSave;
    use std::io::Cursor;
    use zip::write::SimpleFileOptions;
    use zip::{CompressionMethod, ZipWriter};

    fn opts() -> SimpleFileOptions {
        SimpleFileOptions::default().compression_method(CompressionMethod::Deflated)
    }

    struct Lab {
        dir: tempfile::TempDir,
    }

    impl Lab {
        fn new() -> Self {
            Self {
                dir: tempfile::tempdir().unwrap(),
            }
        }
        fn saves(&self) -> PathBuf {
            self.dir.path().join("private/saves")
        }
        fn zip(&self, name: &str, build: impl FnOnce(&mut ZipWriter<Cursor<Vec<u8>>>)) -> PathBuf {
            let mut w = ZipWriter::new(Cursor::new(Vec::new()));
            build(&mut w);
            let bytes = w.finish().unwrap().into_inner();
            let p = self.dir.path().join(name);
            fs::write(&p, bytes).unwrap();
            p
        }
        fn request(&self, archive: PathBuf) -> IntakeRequest {
            IntakeRequest {
                input: IntakeInput::Zip(archive),
                saves_root: self.saves(),
                lab_root: self.dir.path().to_path_buf(),
                source: "testsrc".into(),
                pack_id: Some("pack-1".into()),
                provenance: Provenance {
                    source_url: String::new(),
                    uploader: "Some \"One\"".into(),
                    claimed_edition: "unknown".into(),
                    claimed_k1cp: "unknown".into(),
                    claimed_mods: vec!["a mod".into()],
                    playthrough_hint: String::new(),
                    notes: "line\nbreak".into(),
                    downloaded: "2026-10-21".into(),
                },
            }
        }
        fn community_tree(&self) -> Vec<String> {
            fn walk(dir: &Path, out: &mut Vec<String>, base: &Path) {
                let Ok(rd) = fs::read_dir(dir) else { return };
                for e in rd.flatten() {
                    out.push(
                        e.path()
                            .strip_prefix(base)
                            .unwrap()
                            .to_string_lossy()
                            .replace('\\', "/"),
                    );
                    if e.file_type().unwrap().is_dir() {
                        walk(&e.path(), out, base);
                    }
                }
            }
            let mut out = Vec::new();
            walk(
                &self.dir.path().join("private"),
                &mut out,
                &self.dir.path().join("private"),
            );
            out.sort();
            out
        }
    }

    fn add_save(w: &mut ZipWriter<Cursor<Vec<u8>>>, prefix: &str) {
        let tmp = tempfile::tempdir().unwrap();
        let s = SyntheticSave::new("syn_m01aa");
        let dir = s.write_to(tmp.path()).unwrap();
        for e in fs::read_dir(&dir).unwrap().flatten() {
            let name = format!("{prefix}/{}", e.file_name().to_string_lossy());
            w.start_file(name, opts()).unwrap();
            w.write_all(&fs::read(e.path()).unwrap()).unwrap();
        }
    }

    fn is_refused(r: Result<IntakeReport, IntakeError>, reason: &str) {
        match r {
            Err(IntakeError::Unsafe { reason: got, .. }) => assert_eq!(got, reason),
            Err(IntakeError::Limit(got)) => assert_eq!(got, reason),
            other => panic!("expected refusal `{reason}`, got {other:?}"),
        }
    }

    #[test]
    fn extracts_a_synthetic_pack_writes_provenance_and_validates() {
        let lab = Lab::new();
        let zip = lab.zip("My Pack.zip", |w| {
            w.add_directory("saves/", opts()).unwrap();
            add_save(w, "saves/000002 - Game1");
            w.start_file("About.txt", opts()).unwrap();
            w.write_all(b"hello").unwrap();
        });
        let req = lab.request(zip);
        let report = intake(&req).unwrap();
        let dest = lab.saves().join("community/testsrc/pack-1");
        assert_eq!(report.destination, dest);
        assert_eq!(report.files, 6);
        assert_eq!(report.scan.stats.unique, 1);
        assert_eq!(report.quarantined, 0);
        assert_eq!(report.archive_sha256.as_deref().unwrap().len(), 64);
        assert!(dest.join("saves/000002 - Game1/SAVEGAME.sav").is_file());
        // Extracted files are read-only; provenance is parseable TOML with the
        // hash and the escaped fields.
        assert!(
            fs::metadata(dest.join("About.txt"))
                .unwrap()
                .permissions()
                .readonly()
        );
        let prov = fs::read_to_string(dest.join("provenance.toml")).unwrap();
        let t: toml::Table = toml::from_str(&prov).unwrap();
        assert_eq!(
            t["archive_sha256"].as_str().unwrap(),
            report.archive_sha256.as_deref().unwrap()
        );
        assert_eq!(t["uploader"].as_str().unwrap(), "Some \"One\"");
        assert_eq!(t["notes"].as_str().unwrap(), "line\nbreak");
        assert_eq!(t["id"].as_str().unwrap(), "testsrc-pack-1");
        assert_eq!(t["claimed_mods"].as_array().unwrap().len(), 1);
        assert_eq!(t["downloaded"].to_string(), "2026-10-21");
        // The staging directory is gone.
        assert!(
            !lab.saves()
                .join("community/testsrc/.pack-1.partial")
                .exists()
        );
        // A second intake into the same destination is refused.
        let again = lab.request(lab.dir.path().join("My Pack.zip"));
        assert!(matches!(
            intake(&again),
            Err(IntakeError::DestinationExists(_))
        ));
    }

    #[test]
    fn a_broken_save_inside_a_pack_gets_a_quarantine_record() {
        let lab = Lab::new();
        let zip = lab.zip("p.zip", |w| {
            w.start_file("000002 - Game1/savenfo.res", opts()).unwrap();
            w.write_all(b"not a gff at all").unwrap();
        });
        let report = intake(&lab.request(zip)).unwrap();
        assert_eq!(report.quarantined, 1);
        let q = lab.saves().join("quarantine");
        let rec = fs::read_dir(&q).unwrap().next().unwrap().unwrap().path();
        let text = fs::read_to_string(rec.join("reason.txt")).unwrap();
        assert!(text.contains("class: invalid"));
        assert!(text.contains("record only"));
    }

    #[test]
    fn zip_slip_and_absolute_paths_are_refused_before_anything_is_written() {
        for (name, reason) in [
            ("../evil.res", "parent directory component"),
            ("a/../../evil.res", "parent directory component"),
            ("a\\..\\..\\evil.res", "parent directory component"),
            ("/etc/evil.res", "absolute path"),
            ("\\evil.res", "absolute path"),
            ("C:/evil.res", "character not allowed in a file name"),
            ("a/b:stream", "character not allowed in a file name"),
            ("nul.txt", "reserved device name"),
            ("a/CON", "reserved device name"),
            ("name.", "name ends with a dot or space"),
            ("ctl\u{1}.res", "control character in name"),
        ] {
            let lab = Lab::new();
            let zip = lab.zip("p.zip", |w| {
                w.start_file("ok/file.res", opts()).unwrap();
                w.write_all(b"x").unwrap();
                w.start_file(name, opts()).unwrap();
                w.write_all(b"x").unwrap();
            });
            let r = intake(&lab.request(zip));
            is_refused(r, reason);
            // Nothing outside the allowed area, and nothing at the destination.
            let tree = lab.community_tree();
            assert!(
                !tree
                    .iter()
                    .any(|p| p.contains("evil") || p == "community/testsrc/pack-1"),
                "{name}: {tree:?}"
            );
            assert!(!lab.dir.path().join("evil.res").exists());
            assert!(!lab.saves().join("community/testsrc/pack-1").exists());
            // The refusal is recorded.
            assert!(
                tree.iter()
                    .any(|p| p.starts_with("saves/quarantine/intake-")),
                "{name}: {tree:?}"
            );
        }
    }

    #[test]
    fn symlink_entries_are_refused() {
        let lab = Lab::new();
        let zip = lab.zip("p.zip", |w| {
            w.add_symlink("link", "/etc/passwd", opts()).unwrap();
        });
        is_refused(intake(&lab.request(zip)), "symbolic link");
        assert!(!lab.saves().join("community/testsrc/pack-1").exists());
    }

    #[test]
    fn executables_are_refused_by_name_and_by_magic() {
        for name in [
            "setup.exe",
            "a/run.BAT",
            "x.dll",
            "s.sh",
            "m.ps1",
            "f.lnk",
            "p.py",
        ] {
            let lab = Lab::new();
            let zip = lab.zip("p.zip", |w| {
                w.start_file(name, opts()).unwrap();
                w.write_all(b"data").unwrap();
            });
            is_refused(intake(&lab.request(zip)), "executable or script file name");
        }
        for (head, label) in [
            (&b"MZ\x90\x00"[..], "pe"),
            (&b"\x7fELF\x02"[..], "elf"),
            (&b"#!/bin/sh\n"[..], "shebang"),
            (&[0xCA, 0xFE, 0xBA, 0xBE, 0, 0][..], "macho"),
        ] {
            let lab = Lab::new();
            let zip = lab.zip("p.zip", |w| {
                w.start_file("innocent.res", opts()).unwrap();
                w.write_all(head).unwrap();
            });
            is_refused(intake(&lab.request(zip)), "executable content");
            assert!(
                !lab.saves().join("community/testsrc/pack-1").exists(),
                "{label}"
            );
            assert!(
                !lab.saves()
                    .join("community/testsrc/.pack-1.partial")
                    .exists(),
                "{label}: staging removed"
            );
        }
    }

    #[test]
    fn too_many_entries_and_bomb_ratio_are_refused() {
        let lab = Lab::new();
        let zip = lab.zip("p.zip", |w| {
            for i in 0..=MAX_ENTRIES {
                w.start_file(
                    format!("f{i}"),
                    SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
                )
                .unwrap();
            }
        });
        is_refused(intake(&lab.request(zip)), "too many entries");

        let lab = Lab::new();
        let zip = lab.zip("bomb.zip", |w| {
            w.start_file("zeros.res", opts()).unwrap();
            w.write_all(&vec![0u8; 4 * 1024 * 1024]).unwrap();
        });
        is_refused(intake(&lab.request(zip)), "compression ratio too high");
        // The same size with ordinary data compresses far less and is accepted
        // as far as the ratio rule goes.
        let lab = Lab::new();
        let zip = lab.zip("ok.zip", |w| {
            w.start_file("small.res", opts()).unwrap();
            w.write_all(&vec![0u8; 100 * 1024]).unwrap();
        });
        assert!(intake(&lab.request(zip)).is_ok());
    }

    #[test]
    fn duplicate_and_conflicting_paths_are_refused() {
        let lab = Lab::new();
        let zip = lab.zip("p.zip", |w| {
            w.start_file("A/file.res", opts()).unwrap();
            w.start_file("a/FILE.res", opts()).unwrap();
        });
        is_refused(intake(&lab.request(zip)), "duplicate path");
        let lab = Lab::new();
        let zip = lab.zip("p.zip", |w| {
            w.start_file("dir", opts()).unwrap();
            w.start_file("dir/inner.res", opts()).unwrap();
        });
        is_refused(
            intake(&lab.request(zip)),
            "a file and a directory share a path",
        );
    }

    #[test]
    fn bad_slugs_bad_zips_and_non_files_are_errors() {
        let lab = Lab::new();
        let zip = lab.zip("p.zip", |_| {});
        for bad in [
            "",
            "..",
            ".hidden",
            "a/b",
            "A",
            "a b",
            "x\\y",
            &"a".repeat(65),
        ] {
            let mut req = lab.request(zip.clone());
            req.source = bad.into();
            assert!(
                matches!(intake(&req), Err(IntakeError::BadSlug(_))),
                "{bad:?}"
            );
            let mut req = lab.request(zip.clone());
            req.pack_id = Some(bad.into());
            assert!(
                matches!(intake(&req), Err(IntakeError::BadSlug(_))),
                "{bad:?}"
            );
        }
        let junk = lab.dir.path().join("junk.zip");
        fs::write(&junk, b"this is not a zip").unwrap();
        assert!(matches!(
            intake(&lab.request(junk)),
            Err(IntakeError::BadZip(_))
        ));
        assert!(matches!(
            intake(&lab.request(lab.dir.path().to_path_buf())),
            Err(IntakeError::NotAFile)
        ));
        // A derived pack id is a slug.
        let mut req = lab.request(zip);
        req.pack_id = None;
        let r = intake(&req).unwrap();
        let name = r
            .destination
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        assert!(is_slug(&name), "{name}");
        assert!(name.starts_with("p-"));
    }

    #[test]
    fn names_and_helpers() {
        assert_eq!(
            normalise_name("a/./b\\c.res", false).unwrap(),
            ["a", "b", "c.res"]
        );
        assert_eq!(normalise_name("dir/", true).unwrap(), ["dir"]);
        assert_eq!(normalise_name("./", true).unwrap(), Vec::<String>::new());
        assert!(normalise_name("", false).is_err());
        assert!(normalise_name(&"a/".repeat(MAX_PATH_DEPTH + 1), true).is_err());
        assert!(normalise_name(&"x".repeat(MAX_COMPONENT_LEN + 1), false).is_err());
        assert!(is_slug("deadlystream") && is_slug("a.b_c-1"));
        assert!(!is_slug("a/b") && !is_slug("") && !is_slug("."));
        assert_eq!(slugify("My Cool Pack (v2).zip"), "my-cool-pack--v2--zip");
        assert_eq!(slugify("***"), "pack");
        assert!(looks_executable(b"MZ") && !looks_executable(b"GFF V3.2"));
        assert_eq!(civil_date(0), "1970-01-01");
        assert_eq!(civil_date(20_747), "2026-10-21");
        assert!(is_date("2026-10-21") && !is_date("2026-1-21") && !is_date("20261021xx"));
        assert_eq!(toml_string("a\"b\\c\n"), "\"a\\\"b\\\\c\\n\"");
    }

    // ---- directory mode -------------------------------------------------

    /// Every file and directory below `dir` with its bytes, sorted.
    fn snapshot(dir: &Path) -> Vec<(String, Option<Vec<u8>>)> {
        fn walk(dir: &Path, base: &Path, out: &mut Vec<(String, Option<Vec<u8>>)>) {
            for e in fs::read_dir(dir).unwrap().flatten() {
                let rel = e
                    .path()
                    .strip_prefix(base)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                if e.file_type().unwrap().is_dir() {
                    out.push((rel, None));
                    walk(&e.path(), base, out);
                } else {
                    out.push((rel, Some(fs::read(e.path()).unwrap())));
                }
            }
        }
        let mut out = Vec::new();
        walk(dir, dir, &mut out);
        out.sort();
        out
    }

    impl Lab {
        /// A synthetic extracted pack: one save folder and a text file.
        fn tree(&self, name: &str) -> PathBuf {
            let root = self.dir.path().join("downloads").join(name);
            let save = root.join("saves/000002 - Game1");
            fs::create_dir_all(&save).unwrap();
            let tmp = tempfile::tempdir().unwrap();
            let s = SyntheticSave::new("syn_m01aa")
                .write_to(tmp.path())
                .unwrap();
            for e in fs::read_dir(&s).unwrap().flatten() {
                fs::write(save.join(e.file_name()), fs::read(e.path()).unwrap()).unwrap();
            }
            fs::write(root.join("About.txt"), b"hello").unwrap();
            root
        }

        fn dir_request(&self, dir: PathBuf, archive: Option<PathBuf>) -> IntakeRequest {
            let mut req = self.request(PathBuf::new());
            req.input = IntakeInput::Dir(DirInput {
                dir,
                archive,
                archive_sha256: None,
            });
            req
        }

        fn fake_archive(&self) -> PathBuf {
            let p = self.dir.path().join("downloads/pack.7z");
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            // Not a zip: it must be hashed as bytes and never opened.
            fs::write(&p, b"7z\xBC\xAF\x27\x1C not really an archive").unwrap();
            p
        }
    }

    fn dir_refused(lab: &Lab, tree: &Path, reason: &str) {
        let before = snapshot(tree);
        is_refused(intake(&lab.dir_request(tree.to_path_buf(), None)), reason);
        assert_eq!(snapshot(tree), before, "{reason}: source changed");
        let t = lab.community_tree();
        assert!(
            !t.iter().any(|p| p == "saves/community/testsrc/pack-1"),
            "{reason}: {t:?}"
        );
        assert!(
            !t.iter().any(|p| p.ends_with(".partial")),
            "{reason}: staging left: {t:?}"
        );
        assert!(
            t.iter().any(|p| p.starts_with("saves/quarantine/intake-")),
            "{reason}: no quarantine record: {t:?}"
        );
    }

    #[test]
    fn a_good_tree_is_copied_with_honest_provenance_and_the_source_is_untouched() {
        let lab = Lab::new();
        let tree = lab.tree("pack");
        let archive = lab.fake_archive();
        let before = snapshot(&tree);
        let archive_before = fs::read(&archive).unwrap();

        let report = intake(&lab.dir_request(tree.clone(), Some(archive.clone()))).unwrap();
        let dest = lab.saves().join("community/testsrc/pack-1");
        assert_eq!(report.destination, dest);
        assert_eq!(report.intake_mode, "extracted-dir");
        assert_eq!((report.files, report.dirs), (6, 2));
        assert_eq!(report.scan.stats.unique, 1);
        assert_eq!(report.quarantined, 0);
        assert!(dest.join("saves/000002 - Game1/SAVEGAME.sav").is_file());
        assert!(
            fs::metadata(dest.join("About.txt"))
                .unwrap()
                .permissions()
                .readonly()
        );
        // Copied, never moved or changed.
        assert_eq!(snapshot(&tree), before);
        assert_eq!(fs::read(&archive).unwrap(), archive_before);
        assert!(
            !lab.saves()
                .join("community/testsrc/.pack-1.partial")
                .exists()
        );

        // The archive was hashed as bytes; the tree has its own hash.
        let expect_archive = sha256_file(&archive).unwrap();
        assert_eq!(report.archive_sha256.as_deref(), Some(&*expect_archive));
        let prov = fs::read_to_string(dest.join("provenance.toml")).unwrap();
        let t: toml::Table = toml::from_str(&prov).unwrap();
        assert_eq!(t["intake_mode"].as_str().unwrap(), "extracted-dir");
        assert_eq!(t["extracted_by"].as_str().unwrap(), "external");
        assert_eq!(t["archive_sha256"].as_str().unwrap(), expect_archive);
        assert_eq!(t["archive_hash_origin"].as_str().unwrap(), "hashed");
        assert_eq!(t["archive_name"].as_str().unwrap(), "pack.7z");
        assert_eq!(t["tree_sha256"].as_str().unwrap(), report.tree_sha256);
        assert_eq!(t["tree_sha256"].as_str().unwrap().len(), 64);
        assert_eq!(t["tree_files"].as_integer().unwrap(), 6);
        assert_eq!(
            t["tree_bytes"].as_integer().unwrap(),
            i64::try_from(report.bytes).unwrap()
        );
        assert_eq!(t["id"].as_str().unwrap(), "testsrc-pack-1");
        assert_eq!(t["uploader"].as_str().unwrap(), "Some \"One\"");

        // The tree hash re-derives from the destination's files.
        let mut m = Manifest::default();
        for (rel, bytes) in snapshot(&dest) {
            if rel == "provenance.toml" {
                continue;
            }
            if let Some(b) = bytes {
                let parts: Vec<String> = rel.split('/').map(str::to_owned).collect();
                m.add(
                    &parts,
                    &cotoroid_save::digest::to_hex(&Sha256::digest(&b)),
                    b.len() as u64,
                );
            }
        }
        assert_eq!(m.finish(), report.tree_sha256);
    }

    #[test]
    fn a_zip_provenance_has_the_new_fields_too() {
        let lab = Lab::new();
        let zip = lab.zip("My Pack.zip", |w| {
            w.start_file("About.txt", opts()).unwrap();
            w.write_all(b"hello").unwrap();
        });
        let report = intake(&lab.request(zip)).unwrap();
        assert_eq!(report.intake_mode, "zip");
        let prov = fs::read_to_string(report.destination.join("provenance.toml")).unwrap();
        let t: toml::Table = toml::from_str(&prov).unwrap();
        assert_eq!(t["intake_mode"].as_str().unwrap(), "zip");
        assert_eq!(t["extracted_by"].as_str().unwrap(), "cotoroid");
        assert_eq!(t["archive_hash_origin"].as_str().unwrap(), "hashed");
        assert_eq!(t["archive_name"].as_str().unwrap(), "My Pack.zip");
        assert_eq!(t["tree_files"].as_integer().unwrap(), 1);
        assert_eq!(t["tree_sha256"].as_str().unwrap(), report.tree_sha256);
    }

    #[test]
    fn the_tree_hash_is_the_same_from_a_zip_and_from_a_directory() {
        let lab = Lab::new();
        let tree = lab.tree("pack");
        let zip = lab.zip("same.zip", |w| {
            for (rel, bytes) in snapshot(&tree) {
                if let Some(b) = bytes {
                    w.start_file(rel, opts()).unwrap();
                    w.write_all(&b).unwrap();
                }
            }
        });
        let from_zip = intake(&lab.request(zip)).unwrap();
        let mut req = lab.dir_request(tree, None);
        req.pack_id = Some("pack-2".into());
        let from_dir = intake(&req).unwrap();
        assert_eq!(from_zip.tree_sha256, from_dir.tree_sha256);
        assert_eq!(from_zip.files, from_dir.files);
        assert_eq!(from_zip.bytes, from_dir.bytes);
    }

    #[test]
    fn a_supplied_archive_hash_is_recorded_as_supplied_and_checked() {
        let lab = Lab::new();
        let tree = lab.tree("pack");
        let mut req = lab.dir_request(tree.clone(), None);
        if let IntakeInput::Dir(d) = &mut req.input {
            d.archive_sha256 = Some("AB".repeat(32));
        }
        let r = intake(&req).unwrap();
        assert_eq!(r.archive_sha256.as_deref(), Some(&*"ab".repeat(32)));
        let prov = fs::read_to_string(r.destination.join("provenance.toml")).unwrap();
        let t: toml::Table = toml::from_str(&prov).unwrap();
        assert_eq!(t["archive_hash_origin"].as_str().unwrap(), "supplied");
        assert!(!t.contains_key("archive_name"));

        for bad in ["", "abc", &"g".repeat(64), &"a".repeat(65)] {
            let mut req = lab.dir_request(tree.clone(), None);
            req.pack_id = Some("pack-3".into());
            if let IntakeInput::Dir(d) = &mut req.input {
                d.archive_sha256 = Some(bad.to_owned());
            }
            assert!(matches!(intake(&req), Err(IntakeError::BadArchiveHash)));
        }

        // No archive at all: said so, with an empty hash.
        let mut req = lab.dir_request(tree, None);
        req.pack_id = Some("pack-4".into());
        let r = intake(&req).unwrap();
        assert_eq!(r.archive_sha256, None);
        let prov = fs::read_to_string(r.destination.join("provenance.toml")).unwrap();
        let t: toml::Table = toml::from_str(&prov).unwrap();
        assert_eq!(t["archive_hash_origin"].as_str().unwrap(), "none");
        assert_eq!(t["archive_sha256"].as_str().unwrap(), "");
    }

    #[test]
    fn an_existing_destination_is_never_overwritten_by_a_directory_intake() {
        let lab = Lab::new();
        let tree = lab.tree("pack");
        let dest = lab.saves().join("community/testsrc/pack-1");
        fs::create_dir_all(&dest).unwrap();
        fs::write(dest.join("mine.txt"), b"keep").unwrap();
        let before = snapshot(&tree);
        assert!(matches!(
            intake(&lab.dir_request(tree.clone(), None)),
            Err(IntakeError::DestinationExists(_))
        ));
        assert_eq!(fs::read(dest.join("mine.txt")).unwrap(), b"keep");
        assert_eq!(snapshot(&dest).len(), 1);
        assert_eq!(snapshot(&tree), before);
        // A leftover staging directory is not reused either.
        let lab = Lab::new();
        let tree = lab.tree("pack");
        let staging = lab.saves().join("community/testsrc/.pack-1.partial");
        fs::create_dir_all(&staging).unwrap();
        assert!(matches!(
            intake(&lab.dir_request(tree, None)),
            Err(IntakeError::DestinationExists(_))
        ));
        assert!(staging.is_dir());
    }

    #[test]
    fn tree_walk_refusals() {
        // An executable name, and an executable magic number under any name.
        let lab = Lab::new();
        let tree = lab.tree("pack");
        fs::write(tree.join("saves/setup.EXE"), b"data").unwrap();
        dir_refused(&lab, &tree, "executable or script file name");

        for (head, label) in [
            (&b"MZ\x90\x00"[..], "pe"),
            (&b"\x7fELF\x02"[..], "elf"),
            (&b"#!/bin/sh\n"[..], "shebang"),
            (&[0xCA, 0xFE, 0xBA, 0xBE, 0, 0][..], "macho"),
        ] {
            let lab = Lab::new();
            let tree = lab.tree("pack");
            fs::write(tree.join("saves/000002 - Game1/innocent.res"), head).unwrap();
            dir_refused(&lab, &tree, "executable content");
            let _ = label;
        }

        // Too deep.
        let lab = Lab::new();
        let tree = lab.tree("pack");
        let deep = (0..=MAX_PATH_DEPTH).fold(tree.clone(), |p, i| p.join(format!("d{i}")));
        fs::create_dir_all(&deep).unwrap();
        fs::write(deep.join("f.res"), b"x").unwrap();
        dir_refused(&lab, &tree, "path too deep");

        // A path over the length limit (components under the component limit).
        let lab = Lab::new();
        let tree = lab.tree("pack");
        let long = tree
            .join("a".repeat(200))
            .join("b".repeat(200))
            .join("c".repeat(200));
        match fs::create_dir_all(&long).and_then(|()| fs::write(long.join("f.res"), b"x")) {
            Ok(()) => dir_refused(&lab, &tree, "path too long"),
            Err(e) => eprintln!("SKIPPED long-path case: cannot create it here ({e})"),
        }

        // Reserved device names cannot be created on Windows, so the walk's
        // check is exercised on the other systems; `normalise_name` (shared
        // with the zip path) is asserted everywhere.
        for n in ["nul.txt", "a/CON", "com1"] {
            assert_eq!(normalise_name(n, false), Err("reserved device name"));
        }
        #[cfg(not(windows))]
        {
            let lab = Lab::new();
            let tree = lab.tree("pack");
            fs::write(tree.join("saves/AUX.txt"), b"x").unwrap();
            dir_refused(&lab, &tree, "reserved device name");
        }
    }

    #[test]
    fn case_insensitive_duplicates_and_file_directory_conflicts_are_refused() {
        // The shared registry (what both walks use).
        let p = |s: &str| -> Vec<String> { s.split('/').map(str::to_owned).collect() };
        let mut seen = BTreeMap::new();
        assert_eq!(register_path(&mut seen, &p("A/file.res"), false), Ok(()));
        assert_eq!(
            register_path(&mut seen, &p("a/FILE.res"), false),
            Err("duplicate path")
        );
        let mut seen = BTreeMap::new();
        assert_eq!(register_path(&mut seen, &p("Dir"), true), Ok(()));
        assert_eq!(register_path(&mut seen, &p("dir"), true), Ok(()));
        assert_eq!(
            register_path(&mut seen, &p("DIR"), false),
            Err("duplicate path")
        );
        let mut seen = BTreeMap::new();
        register_path(&mut seen, &p("x"), false).unwrap();
        register_path(&mut seen, &p("x/y.res"), false).unwrap();
        assert_eq!(
            check_file_dir_conflicts(&seen),
            Err("a file and a directory share a path")
        );
        let mut seen = BTreeMap::new();
        register_path(&mut seen, &p("x"), false).unwrap();
        register_path(&mut seen, &p("x2/y.res"), false).unwrap();
        assert_eq!(check_file_dir_conflicts(&seen), Ok(()));

        // A real tree, where the file system can hold both spellings.
        let lab = Lab::new();
        let tree = lab.tree("pack");
        fs::write(tree.join("saves/Twin.res"), b"1").unwrap();
        let second = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(tree.join("saves/twin.RES"));
        match second {
            Ok(mut f) => {
                f.write_all(b"2").unwrap();
                drop(f);
                dir_refused(&lab, &tree, "duplicate path");
            }
            Err(e) => eprintln!("SKIPPED real duplicate case: case-insensitive file system ({e})"),
        }
    }

    #[test]
    fn symlinks_in_a_tree_are_refused() {
        let lab = Lab::new();
        let tree = lab.tree("pack");
        let outside = lab.dir.path().join("outside.res");
        fs::write(&outside, b"secret").unwrap();
        #[cfg(windows)]
        let made = std::os::windows::fs::symlink_file(&outside, tree.join("saves/link.res"));
        #[cfg(unix)]
        let made = std::os::unix::fs::symlink(&outside, tree.join("saves/link.res"));
        match made {
            Ok(()) => dir_refused(&lab, &tree, "symbolic link"),
            Err(e) => eprintln!("SKIPPED symlink case: cannot create a symlink here ({e})"),
        }
    }

    #[test]
    fn a_junction_or_symlinked_source_root_is_refused() {
        let lab = Lab::new();
        let tree = lab.tree("pack");
        let link = lab.dir.path().join("downloads/link");
        #[cfg(windows)]
        let made = std::os::windows::fs::symlink_dir(&tree, &link);
        #[cfg(unix)]
        let made = std::os::unix::fs::symlink(&tree, &link);
        match made {
            Ok(()) => is_refused(
                intake(&lab.dir_request(link, None)),
                "the source directory is a link",
            ),
            Err(e) => eprintln!("SKIPPED link-root case: cannot create a symlink here ({e})"),
        }
    }

    #[test]
    fn size_and_count_bounds_apply_to_a_tree_and_to_the_bytes_actually_read() {
        let lab = Lab::new();
        let tree = lab.tree("pack");
        let n_entries = snapshot(&tree).len();
        let small = Limits {
            max_entries: n_entries - 1,
            ..LIMITS
        };
        assert!(matches!(
            plan_dir(&tree, &small),
            Err(IntakeError::Limit("too many entries"))
        ));
        assert!(
            plan_dir(
                &tree,
                &Limits {
                    max_entries: n_entries,
                    ..LIMITS
                }
            )
            .is_ok()
        );
        assert!(matches!(
            plan_dir(
                &tree,
                &Limits {
                    max_entry_bytes: 4,
                    ..LIMITS
                }
            ),
            Err(IntakeError::Unsafe {
                reason: "file too large",
                ..
            })
        ));
        assert!(matches!(
            plan_dir(
                &tree,
                &Limits {
                    max_total_bytes: 10,
                    ..LIMITS
                }
            ),
            Err(IntakeError::Limit("extracted size too large"))
        ));

        // Sizes are enforced on what is read, not on what the walk saw.
        let f = lab.dir.path().join("f.res");
        fs::write(&f, b"0123456789").unwrap();
        let planned = |size| Planned {
            index: 0,
            parts: vec!["f.res".into()],
            is_dir: false,
            size,
            src: Some(f.clone()),
        };
        let mut total = 0;
        assert!(read_source_file(&planned(10), None, &mut total, &LIMITS).is_ok());
        let mut total = 0;
        assert!(matches!(
            read_source_file(&planned(4), None, &mut total, &LIMITS),
            Err(IntakeError::Unsafe {
                reason: "entry is larger than it declared",
                ..
            })
        ));
        let mut total = 0;
        assert!(matches!(
            read_source_file(&planned(20), None, &mut total, &LIMITS),
            Err(IntakeError::Unsafe {
                reason: "file changed while it was read",
                ..
            })
        ));
        let mut total = 0;
        assert!(matches!(
            read_source_file(
                &planned(10),
                None,
                &mut total,
                &Limits {
                    max_total_bytes: 5,
                    ..LIMITS
                }
            ),
            Err(IntakeError::Unsafe {
                reason: "entry is larger than it declared",
                ..
            })
        ));
        // The magic number is checked again on the bytes read.
        fs::write(&f, b"MZ\x90\x00 0123").unwrap();
        let mut total = 0;
        assert!(matches!(
            read_source_file(&planned(10), None, &mut total, &LIMITS),
            Err(IntakeError::Unsafe {
                reason: "executable content",
                ..
            })
        ));
    }

    #[test]
    fn staging_is_removed_when_the_copy_fails_midway() {
        let lab = Lab::new();
        let tree = lab.tree("pack");
        let mut planned = plan_dir(&tree, &LIMITS).unwrap();
        // The tree "changes" after the walk: the last file is now larger than
        // planned.
        let last = planned.iter_mut().rev().find(|p| !p.is_dir).unwrap();
        last.size = 1;
        let source_dir = lab.saves().join("community/testsrc");
        let destination = source_dir.join("pack-1");
        let r = stage_and_place(&source_dir, &destination, "pack-1", |staging| {
            copy_tree(&planned, staging, &LIMITS)
        });
        assert!(matches!(r, Err(IntakeError::Unsafe { .. })), "{r:?}");
        assert!(!source_dir.join(".pack-1.partial").exists());
        assert!(!destination.exists());
        // Files that were already written read-only did not stop the cleanup.
        assert!(source_dir.is_dir());
    }

    #[test]
    fn a_dry_run_validates_and_hashes_but_writes_nothing() {
        let lab = Lab::new();
        let tree = lab.tree("pack");
        let archive = lab.fake_archive();
        let before_lab = lab.community_tree();
        let before_src = snapshot(&tree);

        let dry = dry_run(&lab.dir_request(tree.clone(), Some(archive.clone()))).unwrap();
        assert_eq!(dry.intake_mode, "extracted-dir");
        assert_eq!((dry.files, dry.dirs), (6, 2));
        assert_eq!(dry.archive_sha256, Some(sha256_file(&archive).unwrap()));
        assert_eq!(
            dry.destination,
            lab.saves().join("community/testsrc/pack-1")
        );
        assert!(dry.note.is_none());
        assert_eq!(lab.community_tree(), before_lab);
        assert_eq!(snapshot(&tree), before_src);

        // The real run records the same numbers and the same tree hash.
        let real = intake(&lab.dir_request(tree.clone(), Some(archive))).unwrap();
        assert_eq!(dry.tree_sha256.as_deref(), Some(&*real.tree_sha256));
        assert_eq!(
            (dry.files, dry.dirs, dry.bytes),
            (real.files, real.dirs, real.bytes)
        );

        // A refused tree is reported but leaves no quarantine record.
        let lab = Lab::new();
        let tree = lab.tree("pack");
        fs::write(tree.join("saves/x.res"), b"MZ").unwrap();
        let before_lab = lab.community_tree();
        is_refused(
            dry_run(&lab.dir_request(tree, None)).map(|_| unreachable!()),
            "executable content",
        );
        assert_eq!(lab.community_tree(), before_lab);

        // A destination that exists is reported by a dry run too.
        let lab = Lab::new();
        let tree = lab.tree("pack");
        fs::create_dir_all(lab.saves().join("community/testsrc/pack-1")).unwrap();
        assert!(matches!(
            dry_run(&lab.dir_request(tree, None)),
            Err(IntakeError::DestinationExists(_))
        ));
    }

    #[test]
    fn a_zip_dry_run_checks_the_central_directory_only() {
        let lab = Lab::new();
        let zip = lab.zip("p.zip", |w| {
            w.start_file("a/b.res", opts()).unwrap();
            w.write_all(b"hello").unwrap();
        });
        let before = lab.community_tree();
        let dry = dry_run(&lab.request(zip)).unwrap();
        assert_eq!((dry.files, dry.bytes), (1, 5));
        assert!(dry.tree_sha256.is_none());
        assert!(dry.note.is_some());
        assert_eq!(lab.community_tree(), before);
        let zip = lab.zip("evil.zip", |w| {
            w.start_file("../x.res", opts()).unwrap();
        });
        assert!(dry_run(&lab.request(zip)).is_err());
        assert_eq!(lab.community_tree(), before);
    }

    #[test]
    fn a_source_that_contains_the_saves_root_or_sits_in_community_is_refused() {
        let lab = Lab::new();
        fs::create_dir_all(lab.saves()).unwrap();
        // The lab root contains private/saves.
        is_refused(
            intake(&lab.dir_request(lab.dir.path().to_path_buf(), None)),
            "the source directory contains the saves root",
        );
        // A pack already in community/.
        let inside = lab.saves().join("community/other/pack");
        fs::create_dir_all(&inside).unwrap();
        fs::write(inside.join("a.txt"), b"x").unwrap();
        is_refused(
            intake(&lab.dir_request(inside, None)),
            "the source directory is inside community",
        );
        // A sibling of community/ (like the owner's extracted folder) is fine.
        let sibling = lab.saves().join("Extracted Pack");
        fs::create_dir_all(&sibling).unwrap();
        fs::write(sibling.join("a.txt"), b"x").unwrap();
        assert!(intake(&lab.dir_request(sibling, None)).is_ok());
    }

    #[test]
    fn a_missing_or_non_directory_source_is_an_error() {
        let lab = Lab::new();
        let file = lab.dir.path().join("file.txt");
        fs::write(&file, b"x").unwrap();
        assert!(matches!(
            intake(&lab.dir_request(file, None)),
            Err(IntakeError::NotADirectory)
        ));
        assert!(matches!(
            intake(&lab.dir_request(lab.dir.path().join("nope"), None)),
            Err(IntakeError::Io { .. })
        ));
        // The archive named for hashing must be a regular file.
        let tree = lab.tree("pack");
        assert!(matches!(
            intake(&lab.dir_request(tree, Some(lab.dir.path().to_path_buf()))),
            Err(IntakeError::NotAFile)
        ));
        // Derived pack ids are slugs, with the archive hash when there is one.
        let tree = lab.tree("My Pack (v2)");
        let mut req = lab.dir_request(tree.clone(), Some(lab.fake_archive()));
        req.pack_id = None;
        let name = intake(&req).unwrap().destination;
        let name = name.file_name().unwrap().to_string_lossy().into_owned();
        assert!(is_slug(&name) && name.starts_with("my-pack--v2-"), "{name}");
        let mut req = lab.dir_request(tree, None);
        req.pack_id = None;
        let name = intake(&req).unwrap().destination;
        assert_eq!(name.file_name().unwrap().to_string_lossy(), "my-pack--v2");
    }

    /// Junctions need no privilege on Windows, so the reparse-point refusal
    /// is exercised even where symlinks cannot be created.
    #[cfg(windows)]
    #[test]
    fn junctions_in_or_at_the_root_of_a_tree_are_refused() {
        let lab = Lab::new();
        let tree = lab.tree("pack");
        let outside = lab.dir.path().join("outside");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("secret.res"), b"secret").unwrap();
        let junction = |link: &Path, target: &Path| {
            // `mklink` wants backslashes.
            let back = |p: &Path| p.to_string_lossy().replace('/', "\\");
            std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(back(link))
                .arg(back(target))
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false)
        };
        if !junction(&tree.join("saves/jn"), &outside) {
            eprintln!("SKIPPED junction case: mklink /J failed");
            return;
        }
        let before = snapshot(&outside);
        let r = intake(&lab.dir_request(tree.clone(), None));
        assert!(
            matches!(
                r,
                Err(IntakeError::Unsafe {
                    reason: "reparse point" | "symbolic link",
                    ..
                })
            ),
            "{r:?}"
        );
        assert_eq!(snapshot(&outside), before);
        assert!(!lab.saves().join("community/testsrc/pack-1").exists());
        // dry-run refuses it too.
        assert!(dry_run(&lab.dir_request(tree, None)).is_err());

        // A junction as the source root itself.
        let root_link = lab.dir.path().join("downloads/rootjn");
        if junction(&root_link, &lab.tree("other")) {
            is_refused(
                intake(&lab.dir_request(root_link, None)),
                "the source directory is a link",
            );
        }
    }
}
