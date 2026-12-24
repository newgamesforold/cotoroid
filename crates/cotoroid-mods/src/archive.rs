// SPDX-License-Identifier: GPL-3.0-or-later

//! Archive extraction through the system bsdtar (libarchive).
//!
//! The archive is untrusted input. Every listed entry name is validated, the
//! extraction goes to `<dest>.partial`, the result is walked (no symlinks or
//! reparse points, size cap) and only then renamed to `<dest>`. Nothing in an
//! archive is ever executed.

// The extraction watcher paces its polling with wall-clock time; it never reaches a result.
// This is not a simulation crate.
#![allow(clippy::disallowed_methods)]

use std::fs;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

use crate::progress::Progress;

/// Archive extensions the scanner accepts (lowercase, no dot).
pub const ARCHIVE_EXTENSIONS: [&str; 3] = ["zip", "7z", "rar"];

/// Limits applied to one extraction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExtractLimits {
    /// Most entries an archive may list.
    pub max_entries: usize,
    /// Most bytes the extracted files may add up to.
    pub max_total_bytes: u64,
}

impl Default for ExtractLimits {
    fn default() -> Self {
        Self {
            max_entries: 100_000,
            max_total_bytes: 64 * 1024 * 1024 * 1024,
        }
    }
}

/// Errors of archive handling.
#[derive(Debug, thiserror::Error)]
pub enum ArchiveError {
    /// No libarchive tar was found.
    #[error("no tool for .7z and .rar archives: {0}")]
    NoTool(String),
    /// The tar program failed.
    #[error("tar failed ({what}): {detail}")]
    Tar {
        /// Which step.
        what: &'static str,
        /// Its message.
        detail: String,
    },
    /// An entry name is unsafe.
    #[error("unsafe archive entry {name:?}: {reason}")]
    UnsafeEntry {
        /// The entry name.
        name: String,
        /// Why it was refused.
        reason: &'static str,
    },
    /// More entries than allowed.
    #[error("archive lists {count} entries, more than the limit of {limit}")]
    TooManyEntries {
        /// Entries listed.
        count: usize,
        /// The limit.
        limit: usize,
    },
    /// The extracted files are too large.
    #[error("extracted size exceeds the limit of {limit} bytes")]
    TooLarge {
        /// The limit.
        limit: u64,
    },
    /// The extraction contains a symlink or reparse point.
    #[error("extracted tree contains a link: {0}")]
    Link(String),
    /// The job was cancelled; nothing is left at the destination.
    #[error("cancelled")]
    Cancelled,
    /// An I/O error.
    #[error("{context}: {source}")]
    Io {
        /// What was being done.
        context: String,
        /// The error.
        #[source]
        source: std::io::Error,
    },
}

fn io_err(context: impl Into<String>) -> impl FnOnce(std::io::Error) -> ArchiveError {
    let context = context.into();
    move |source| ArchiveError::Io { context, source }
}

/// A usable tar program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TarTool {
    /// The executable.
    pub path: PathBuf,
    /// The first line of its `--version` output.
    pub version: String,
}

fn probe(path: &Path) -> Option<TarTool> {
    let out = Command::new(path)
        .arg("--version")
        .stdin(Stdio::null())
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    if !out.status.success() || !text.to_ascii_lowercase().contains("libarchive") {
        return None;
    }
    Some(TarTool {
        path: path.to_path_buf(),
        version: text.lines().next().unwrap_or_default().trim().to_owned(),
    })
}

/// Where the Linux package keeps its own `bsdtar`, beside the program
/// (`tooling/package-linux.sh`).
const SHIPPED_TAR: &str = "tools/bsdtar";

/// The programs to try on Linux, in order: the package's own copy, then
/// `bsdtar` and `tar` from `PATH` (a build from source ships none).
fn tar_candidates(program_dir: Option<&Path>) -> Vec<PathBuf> {
    program_dir
        .map(|d| d.join(SHIPPED_TAR))
        .into_iter()
        .chain(["bsdtar", "tar"].map(PathBuf::from))
        .collect()
}

/// Finds the libarchive tar: `%SystemRoot%\System32\tar.exe` on Windows,
/// otherwise the package's own `bsdtar`, then `bsdtar` and `tar` from `PATH`.
///
/// # Errors
///
/// [`ArchiveError::NoTool`] when none is found or none mentions libarchive.
pub fn find_tar() -> Result<TarTool, ArchiveError> {
    if cfg!(windows) {
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        let path = Path::new(&root).join("System32").join("tar.exe");
        return probe(&path).ok_or_else(|| {
            ArchiveError::NoTool(format!(
                "{} is missing or is not bsdtar (libarchive)",
                path.display()
            ))
        });
    }
    let exe = std::env::current_exe().ok();
    for path in tar_candidates(exe.as_deref().and_then(Path::parent)) {
        if let Some(tool) = probe(&path) {
            return Ok(tool);
        }
    }
    Err(ArchiveError::NoTool(
        "install `bsdtar` (in the package `bsdtar` or `libarchive-tools`)".to_owned(),
    ))
}

/// Whether `path` has a `.zip` extension (ASCII case-insensitive).
#[must_use]
pub fn is_zip_archive(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("zip"))
}

/// Checks one entry name from a listing.
///
/// # Errors
///
/// [`ArchiveError::UnsafeEntry`] for absolute paths, drive letters, `..`
/// components and NUL bytes.
pub fn validate_entry_name(name: &str) -> Result<(), ArchiveError> {
    let bad = |reason| {
        Err(ArchiveError::UnsafeEntry {
            name: name.to_owned(),
            reason,
        })
    };
    if name.contains('\0') {
        return bad("contains NUL");
    }
    if name.starts_with('/') || name.starts_with('\\') {
        return bad("absolute path");
    }
    let bytes = name.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return bad("drive letter");
    }
    if name.split(['/', '\\']).any(|part| part == "..") {
        return bad("`..` component");
    }
    Ok(())
}

/// Lists an archive and validates every entry.
///
/// # Errors
///
/// Tar failure, an unsafe entry or too many entries.
pub fn list_entries(
    tool: &TarTool,
    archive: &Path,
    limits: ExtractLimits,
) -> Result<Vec<String>, ArchiveError> {
    let out = Command::new(&tool.path)
        .arg("-tf")
        .arg(archive)
        .stdin(Stdio::null())
        .output()
        .map_err(io_err(format!("cannot run {}", tool.path.display())))?;
    if !out.status.success() {
        return Err(ArchiveError::Tar {
            what: "list",
            detail: String::from_utf8_lossy(&out.stderr).trim().to_owned(),
        });
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut names = Vec::new();
    for line in text.lines() {
        let name = line.trim_end_matches('\r');
        if name.is_empty() {
            continue;
        }
        names.push(name.to_owned());
        if names.len() > limits.max_entries {
            return Err(ArchiveError::TooManyEntries {
                count: names.len(),
                limit: limits.max_entries,
            });
        }
    }
    for name in &names {
        validate_entry_name(name)?;
    }
    Ok(names)
}

/// SHA-256 of a file, lowercase hex.
///
/// # Errors
///
/// I/O errors.
pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    sha256_file_with(path, &mut |_| true)
}

/// [`sha256_file`] that reports the bytes read after every 1 MiB chunk and
/// stops when `step` returns false.
///
/// # Errors
///
/// I/O errors; [`std::io::ErrorKind::Interrupted`] when `step` stopped it.
pub fn sha256_file_with(path: &Path, step: &mut dyn FnMut(u64) -> bool) -> std::io::Result<String> {
    let mut file = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    let mut total: u64 = 0;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        total += n as u64;
        if !step(total) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "cancelled",
            ));
        }
    }
    Ok(hex(&hasher.finalize()))
}

/// Lowercase hex of bytes.
#[must_use]
pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// True when the metadata is a symlink or (on Windows) any reparse point.
fn is_link(meta: &fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return true;
        }
    }
    false
}

/// Walks an extracted tree: refuses links, counts bytes and entries.
fn audit_tree(dest: &Path, limits: ExtractLimits) -> Result<(), ArchiveError> {
    let mut total: u64 = 0;
    let mut count: usize = 0;
    let mut stack = vec![dest.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let rd = fs::read_dir(&dir).map_err(io_err(format!("cannot read {}", dir.display())))?;
        for entry in rd {
            let entry = entry.map_err(io_err(format!("cannot read {}", dir.display())))?;
            let path = entry.path();
            let rel = path.strip_prefix(dest).map_err(|_| {
                ArchiveError::Link(format!("{} escapes the destination", path.display()))
            })?;
            if rel.components().any(|c| !matches!(c, Component::Normal(_))) {
                return Err(ArchiveError::Link(format!("{} escapes", rel.display())));
            }
            let meta = fs::symlink_metadata(&path)
                .map_err(io_err(format!("cannot stat {}", path.display())))?;
            if is_link(&meta) {
                return Err(ArchiveError::Link(rel.display().to_string()));
            }
            count += 1;
            if count > limits.max_entries {
                return Err(ArchiveError::TooManyEntries {
                    count,
                    limit: limits.max_entries,
                });
            }
            if meta.is_dir() {
                stack.push(path);
            } else {
                total = total.saturating_add(meta.len());
                if total > limits.max_total_bytes {
                    return Err(ArchiveError::TooLarge {
                        limit: limits.max_total_bytes,
                    });
                }
            }
        }
    }
    Ok(())
}

/// The extraction directory of an archive with the given hash.
#[must_use]
pub fn extract_dir(cache_root: &Path, archive_sha256: &str) -> PathBuf {
    cache_root.join("mods").join("extract").join(archive_sha256)
}

/// Extracts `archive` (whose SHA-256 is `archive_sha256`) into
/// `<cache_root>/mods/extract/<sha>/`, using the built-in pure-Rust extractor
/// for `.zip` archives and lazily probing `bsdtar` (`tar_cache`) only for
/// `.7z`/`.rar`.
///
/// # Errors
///
/// Any [`ArchiveError`]; [`ArchiveError::Cancelled`] when stopped.
pub fn extract_archive_with(
    archive: &Path,
    archive_sha256: &str,
    cache_root: &Path,
    limits: ExtractLimits,
    progress: Option<&Progress>,
    tar_cache: &mut Option<Result<TarTool, String>>,
) -> Result<PathBuf, ArchiveError> {
    let dest = extract_dir(cache_root, archive_sha256);
    if dest.is_dir() {
        return Ok(dest);
    }
    if progress.is_some_and(Progress::is_cancelled) {
        return Err(ArchiveError::Cancelled);
    }
    if is_zip_archive(archive) {
        return extract_zip_with(archive, &dest, limits, progress);
    }
    let tool = match tar_cache.get_or_insert_with(|| {
        find_tar().map_err(|e| match e {
            ArchiveError::NoTool(msg) => msg,
            other => other.to_string(),
        })
    }) {
        Ok(t) => t,
        Err(msg) => return Err(ArchiveError::NoTool(msg.clone())),
    };
    extract_with(tool, archive, archive_sha256, cache_root, limits, progress)
}

fn extract_zip_with(
    archive: &Path,
    dest: &Path,
    limits: ExtractLimits,
    progress: Option<&Progress>,
) -> Result<PathBuf, ArchiveError> {
    let expected = validate_zip_entries(archive, limits)?;
    let mut partial = dest.as_os_str().to_os_string();
    partial.push(".partial");
    let partial = PathBuf::from(partial);
    if partial.exists() {
        fs::remove_dir_all(&partial).map_err(io_err("cannot clear a stale .partial"))?;
    }
    fs::create_dir_all(&partial).map_err(io_err(format!("cannot create {}", partial.display())))?;
    let result = extract_zip_into(archive, &partial, limits, progress, expected);
    if let Err(e) = result {
        remove_tree(&partial);
        return Err(e);
    }
    match fs::rename(&partial, dest) {
        Ok(()) => Ok(dest.to_path_buf()),
        Err(e) => {
            remove_tree(&partial);
            if dest.is_dir() {
                Ok(dest.to_path_buf())
            } else {
                Err(ArchiveError::Io {
                    context: format!("cannot move {} into place", partial.display()),
                    source: e,
                })
            }
        }
    }
}

fn zip_err(err: zip::result::ZipError) -> ArchiveError {
    ArchiveError::Tar {
        what: "zip",
        detail: err.to_string(),
    }
}

fn validate_zip_entries(archive: &Path, limits: ExtractLimits) -> Result<u64, ArchiveError> {
    let file =
        fs::File::open(archive).map_err(io_err(format!("cannot open {}", archive.display())))?;
    let mut zip = zip::ZipArchive::new(file).map_err(zip_err)?;
    if zip.len() > limits.max_entries {
        return Err(ArchiveError::TooManyEntries {
            count: zip.len(),
            limit: limits.max_entries,
        });
    }
    let mut expected: u64 = 0;
    for i in 0..zip.len() {
        let entry = zip.by_index_raw(i).map_err(zip_err)?;
        let raw_name = entry.name().map_err(zip_err)?;
        validate_entry_name(&raw_name)?;
        if entry
            .unix_mode()
            .is_some_and(|mode| (mode & 0o17_0000) == 0o12_0000)
        {
            return Err(ArchiveError::Link(raw_name.into_owned()));
        }
        expected = expected.saturating_add(entry.size());
    }
    Ok(expected)
}

fn extract_zip_into(
    archive: &Path,
    partial: &Path,
    limits: ExtractLimits,
    progress: Option<&Progress>,
    expected: u64,
) -> Result<(), ArchiveError> {
    let file =
        fs::File::open(archive).map_err(io_err(format!("cannot open {}", archive.display())))?;
    let mut zip = zip::ZipArchive::new(file).map_err(zip_err)?;
    if let Some(p) = progress {
        p.bytes(0, expected);
        p.tick();
        if p.is_cancelled() {
            return Err(ArchiveError::Cancelled);
        }
    }
    let mut written: u64 = 0;
    let mut buf = vec![0u8; 64 * 1024];
    for i in 0..zip.len() {
        if let Some(p) = progress {
            p.tick();
            if p.is_cancelled() {
                return Err(ArchiveError::Cancelled);
            }
        }
        let mut entry = zip.by_index(i).map_err(zip_err)?;
        let raw_name = entry.name().map_err(zip_err)?.into_owned();
        validate_entry_name(&raw_name)?;
        if entry
            .unix_mode()
            .is_some_and(|mode| (mode & 0o17_0000) == 0o12_0000)
        {
            return Err(ArchiveError::Link(raw_name));
        }
        let mut rel = PathBuf::new();
        for part in raw_name.split(['/', '\\']) {
            if !part.is_empty() && part != "." {
                rel.push(part);
            }
        }
        if rel.as_os_str().is_empty() {
            continue;
        }
        let target = partial.join(&rel);
        if entry.is_dir() {
            fs::create_dir_all(&target)
                .map_err(io_err(format!("cannot create {}", target.display())))?;
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)
                .map_err(io_err(format!("cannot create {}", parent.display())))?;
        }
        let mut out = fs::File::create(&target)
            .map_err(io_err(format!("cannot create {}", target.display())))?;
        loop {
            let n = entry
                .read(&mut buf)
                .map_err(io_err(format!("cannot read {raw_name}")))?;
            if n == 0 {
                break;
            }
            written = written.saturating_add(n as u64);
            if written > limits.max_total_bytes {
                return Err(ArchiveError::TooLarge {
                    limit: limits.max_total_bytes,
                });
            }
            out.write_all(&buf[..n])
                .map_err(io_err(format!("cannot write {}", target.display())))?;
            if let Some(p) = progress {
                p.bytes(written, expected);
                p.tick();
                if p.is_cancelled() {
                    return Err(ArchiveError::Cancelled);
                }
            }
        }
    }
    if let Some(p) = progress {
        p.bytes(written, expected.max(written));
    }
    audit_tree(partial, limits)
}

/// Extracts `archive` (whose SHA-256 is `archive_sha256`) into
/// `<cache_root>/mods/extract/<sha>/` and returns that directory. An existing
/// directory is reused.
///
/// # Errors
///
/// Any [`ArchiveError`]; on failure nothing is left at the destination.
pub fn extract(
    tool: &TarTool,
    archive: &Path,
    archive_sha256: &str,
    cache_root: &Path,
    limits: ExtractLimits,
) -> Result<PathBuf, ArchiveError> {
    extract_with(tool, archive, archive_sha256, cache_root, limits, None)
}

/// [`extract`] that reports how many bytes have been written (against the
/// total the archive listing gives) and stops when `progress` is cancelled:
/// the tool is killed and the `.partial` directory removed.
///
/// libarchive's tar prints no progress, so the bytes written are measured by
/// walking the `.partial` directory about four times a second; the total is the
/// sum of the sizes in `tar -tv`. When that listing cannot be read the total is
/// left unknown and the caller shows the archive's size and the time spent.
///
/// # Errors
///
/// As [`extract`]; [`ArchiveError::Cancelled`] when stopped.
pub fn extract_with(
    tool: &TarTool,
    archive: &Path,
    archive_sha256: &str,
    cache_root: &Path,
    limits: ExtractLimits,
    progress: Option<&Progress>,
) -> Result<PathBuf, ArchiveError> {
    let dest = extract_dir(cache_root, archive_sha256);
    if dest.is_dir() {
        return Ok(dest);
    }
    if progress.is_some_and(Progress::is_cancelled) {
        return Err(ArchiveError::Cancelled);
    }
    list_entries(tool, archive, limits)?;
    let expected = progress.map_or(0, |_| listed_bytes(tool, archive));
    let mut partial = dest.clone().into_os_string();
    partial.push(".partial");
    let partial = PathBuf::from(partial);
    if partial.exists() {
        fs::remove_dir_all(&partial).map_err(io_err("cannot clear a stale .partial"))?;
    }
    fs::create_dir_all(&partial).map_err(io_err(format!("cannot create {}", partial.display())))?;
    let result = run_extract(tool, archive, &partial, limits, progress, expected);
    if let Err(e) = result {
        remove_tree(&partial);
        return Err(e);
    }
    match fs::rename(&partial, &dest) {
        Ok(()) => Ok(dest),
        Err(e) => {
            remove_tree(&partial);
            if dest.is_dir() {
                Ok(dest)
            } else {
                Err(ArchiveError::Io {
                    context: format!("cannot move {} into place", partial.display()),
                    source: e,
                })
            }
        }
    }
}

/// Removes a directory tree, retrying briefly: on Windows a killed tool's
/// handles close a moment after it exits.
fn remove_tree(dir: &Path) {
    for attempt in 0..20 {
        if fs::remove_dir_all(dir).is_ok() || !dir.exists() {
            return;
        }
        std::thread::sleep(Duration::from_millis(25 * (attempt + 1)));
    }
}

/// The sum of the sizes `tar -tv` lists (0 when the listing cannot be read or
/// has no sizes). A verbose line reads `perms links owner group size date
/// name`, so the size is the fifth whitespace-separated field.
fn listed_bytes(tool: &TarTool, archive: &Path) -> u64 {
    let Ok(out) = Command::new(&tool.path)
        .arg("-tvf")
        .arg(archive)
        .stdin(Stdio::null())
        .output()
    else {
        return 0;
    };
    if !out.status.success() {
        return 0;
    }
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| line.split_whitespace().nth(4)?.parse::<u64>().ok())
        .fold(0u64, u64::saturating_add)
}

/// Bytes of the files below `dir` (a walk of metadata; a file being written
/// is opened so its length is current).
fn tree_bytes(dir: &Path) -> u64 {
    let mut total: u64 = 0;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = fs::read_dir(&d) else { continue };
        for entry in rd.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                stack.push(entry.path());
            } else if kind.is_file() {
                total = total.saturating_add(fs::metadata(entry.path()).map_or(0, |m| m.len()));
            }
        }
    }
    total
}

fn run_extract(
    tool: &TarTool,
    archive: &Path,
    partial: &Path,
    limits: ExtractLimits,
    progress: Option<&Progress>,
    expected: u64,
) -> Result<(), ArchiveError> {
    let Some(progress) = progress else {
        let out = Command::new(&tool.path)
            .arg("-x")
            .arg("-f")
            .arg(archive)
            .arg("-C")
            .arg(partial)
            .stdin(Stdio::null())
            .output()
            .map_err(io_err(format!("cannot run {}", tool.path.display())))?;
        if !out.status.success() {
            return Err(ArchiveError::Tar {
                what: "extract",
                detail: String::from_utf8_lossy(&out.stderr).trim().to_owned(),
            });
        }
        return audit_tree(partial, limits);
    };
    let mut child = Command::new(&tool.path)
        .arg("-x")
        .arg("-f")
        .arg(archive)
        .arg("-C")
        .arg(partial)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(io_err(format!("cannot run {}", tool.path.display())))?;
    // The tool's messages are read on their own thread so a full pipe never stalls it.
    let stderr = child.stderr.take();
    let reader = std::thread::spawn(move || {
        let mut text = String::new();
        if let Some(mut s) = stderr {
            let _ = s.read_to_string(&mut text);
        }
        text
    });
    progress.bytes(0, expected);
    let mut last_walk = Instant::now();
    let status = loop {
        progress.tick();
        if progress.is_cancelled() {
            let _ = child.kill();
            let _ = child.wait();
            let _ = reader.join();
            return Err(ArchiveError::Cancelled);
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {}
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = reader.join();
                return Err(ArchiveError::Io {
                    context: format!("cannot watch {}", tool.path.display()),
                    source: e,
                });
            }
        }
        if last_walk.elapsed() >= Duration::from_millis(250) {
            last_walk = Instant::now();
            progress.bytes(tree_bytes(partial), expected);
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let detail = reader.join().unwrap_or_default();
    if !status.success() {
        return Err(ArchiveError::Tar {
            what: "extract",
            detail: detail.trim().to_owned(),
        });
    }
    progress.bytes(expected, expected);
    audit_tree(partial, limits)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn make_zip(path: &Path, files: &[(&str, &[u8])]) {
        let file = fs::File::create(path).expect("create");
        let mut zip = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default();
        for (name, data) in files {
            zip.start_file(*name, opts).expect("start");
            zip.write_all(data).expect("write");
        }
        zip.finish().expect("finish");
    }

    #[test]
    fn entry_names_are_validated() {
        for ok in ["a/b.txt", "dir/", "a b/c.tga", "a..b/c"] {
            assert!(validate_entry_name(ok).is_ok(), "{ok}");
        }
        for bad in [
            "../x", "a/../x", "a\\..\\x", "/etc/x", "\\x", "C:/x", "c:x", "a\0b",
        ] {
            assert!(validate_entry_name(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn extracts_a_zip_and_reuses_the_directory() {
        let dir = tempfile::tempdir().expect("tempdir");
        let zip = dir.path().join("m.zip");
        make_zip(&zip, &[("Override/a.tga", b"aa"), ("readme.txt", b"hi")]);
        let sha = sha256_file(&zip).expect("hash");
        let cache = dir.path().join("cache");
        let mut tool = None;
        let out = extract_archive_with(
            &zip,
            &sha,
            &cache,
            ExtractLimits::default(),
            None,
            &mut tool,
        )
        .expect("extract");
        assert!(tool.is_none(), "zip extraction must not probe bsdtar");
        assert_eq!(out, extract_dir(&cache, &sha));
        assert_eq!(fs::read(out.join("Override/a.tga")).expect("read"), b"aa");
        assert!(!out.with_extension("partial").exists());
        // Reuse: a marker file survives a second call, even if the archive is gone.
        fs::write(out.join("marker"), b"x").expect("marker");
        fs::remove_file(&zip).expect("rm");
        let again = extract_archive_with(
            &zip,
            &sha,
            &cache,
            ExtractLimits::default(),
            None,
            &mut tool,
        )
        .expect("reuse");
        assert!(again.join("marker").exists());
    }

    #[test]
    fn traversal_entries_are_refused_and_nothing_is_left() {
        let dir = tempfile::tempdir().expect("tempdir");
        let zip = dir.path().join("evil.zip");
        make_zip(&zip, &[("../evil.txt", b"x")]);
        let sha = sha256_file(&zip).expect("hash");
        let cache = dir.path().join("cache");
        let mut tool = None;
        let err = extract_archive_with(
            &zip,
            &sha,
            &cache,
            ExtractLimits::default(),
            None,
            &mut tool,
        )
        .unwrap_err();
        assert!(matches!(err, ArchiveError::UnsafeEntry { .. }), "{err}");
        assert!(!extract_dir(&cache, &sha).exists());
        assert!(!dir.path().join("evil.txt").exists());
    }

    #[test]
    fn entry_count_cap_is_enforced() {
        let dir = tempfile::tempdir().expect("tempdir");
        let zip = dir.path().join("many.zip");
        make_zip(&zip, &[("a", b"1"), ("b", b"2"), ("c", b"3")]);
        let sha = sha256_file(&zip).expect("hash");
        let limits = ExtractLimits {
            max_entries: 2,
            ..ExtractLimits::default()
        };
        let mut tool = None;
        let err = extract_archive_with(&zip, &sha, &dir.path().join("c"), limits, None, &mut tool)
            .unwrap_err();
        assert!(matches!(err, ArchiveError::TooManyEntries { .. }), "{err}");
    }

    #[test]
    fn size_cap_is_enforced() {
        let dir = tempfile::tempdir().expect("tempdir");
        let zip = dir.path().join("big.zip");
        make_zip(&zip, &[("a", &[0u8; 100])]);
        let sha = sha256_file(&zip).expect("hash");
        let limits = ExtractLimits {
            max_total_bytes: 10,
            ..ExtractLimits::default()
        };
        let cache = dir.path().join("c");
        let mut tool = None;
        let err = extract_archive_with(&zip, &sha, &cache, limits, None, &mut tool).unwrap_err();
        assert!(matches!(err, ArchiveError::TooLarge { .. }), "{err}");
        assert!(!extract_dir(&cache, &sha).exists());
    }

    #[test]
    fn zip_symlinks_are_refused() {
        let dir = tempfile::tempdir().expect("tempdir");
        let zip_path = dir.path().join("link.zip");
        let file = fs::File::create(&zip_path).expect("create");
        let mut zip = zip::ZipWriter::new(file);
        zip.add_symlink(
            "Override/link.tga",
            "/etc/passwd",
            zip::write::SimpleFileOptions::default(),
        )
        .expect("add_symlink");
        zip.finish().expect("finish");
        let sha = sha256_file(&zip_path).expect("hash");
        let cache = dir.path().join("c");
        let mut tool = None;
        let err = extract_archive_with(
            &zip_path,
            &sha,
            &cache,
            ExtractLimits::default(),
            None,
            &mut tool,
        )
        .unwrap_err();
        assert!(matches!(err, ArchiveError::Link(_)), "{err}");
        assert!(!extract_dir(&cache, &sha).exists());
    }

    #[test]
    fn a_broken_archive_is_a_tar_error() {
        let dir = tempfile::tempdir().expect("tempdir");
        let bad = dir.path().join("bad.zip");
        fs::write(&bad, b"not an archive").expect("write");
        let mut tool = None;
        let err = extract_archive_with(
            &bad,
            "00",
            dir.path(),
            ExtractLimits::default(),
            None,
            &mut tool,
        )
        .unwrap_err();
        assert!(matches!(err, ArchiveError::Tar { .. }), "{err}");
    }

    #[test]
    fn the_packages_own_bsdtar_is_tried_before_the_systems() {
        assert_eq!(
            tar_candidates(Some(Path::new("game"))),
            [
                Path::new("game").join("tools/bsdtar"),
                "bsdtar".into(),
                "tar".into()
            ]
        );
        assert_eq!(
            tar_candidates(None),
            [PathBuf::from("bsdtar"), "tar".into()]
        );
    }

    #[test]
    fn bsdtar_extracts_when_available() {
        let Ok(tool) = find_tar() else {
            eprintln!("SKIPPED: bsdtar not installed");
            return;
        };
        let dir = tempfile::tempdir().expect("tempdir");
        let zip = dir.path().join("m.zip");
        make_zip(&zip, &[("Override/a.tga", b"aa")]);
        let sha = sha256_file(&zip).expect("hash");
        let out = extract(
            &tool,
            &zip,
            &sha,
            &dir.path().join("c"),
            ExtractLimits::default(),
        )
        .expect("bsdtar extract");
        assert_eq!(fs::read(out.join("Override/a.tga")).expect("read"), b"aa");
    }
}

#[cfg(test)]
mod progress_tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn the_listing_gives_the_expected_total_and_the_extraction_ends_at_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        let zip = dir.path().join("p.zip");
        let file = fs::File::create(&zip).expect("create");
        let mut z = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default();
        z.start_file("Override/a.tga", opts).expect("start");
        z.write_all(&[7u8; 1000]).expect("write");
        z.start_file("readme.txt", opts).expect("start");
        z.write_all(&[8u8; 234]).expect("write");
        z.finish().expect("finish");
        let sha = sha256_file(&zip).expect("hash");
        let progress = Progress::new();
        progress.reset();
        let mut tool = None;
        let out = extract_archive_with(
            &zip,
            &sha,
            &dir.path().join("cache"),
            ExtractLimits::default(),
            Some(&progress),
            &mut tool,
        )
        .expect("extract");
        assert!(out.join("Override/a.tga").is_file());
        let s = progress.snapshot();
        assert_eq!((s.bytes_done, s.bytes_total), (1234, 1234));
    }
}
