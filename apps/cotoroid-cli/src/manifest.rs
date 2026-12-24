// SPDX-License-Identifier: GPL-3.0-or-later

//! `manifest`: SHA-256 manifests of every file in each content root, plus an
//! install record.
//!
//! Each run covers the active game only (`--game k2` for KotOR II).
//!
//! Dry run (the default) only walks the roots and prints what would be written.
//! `--write` streams SHA-256 over every file (in parallel) and writes
//! `<slug>.sha256` files in `sha256sum` format plus the install record (`install-record.toml`, KotOR II's `install-record-k2.toml`) into
//! `<lab>/private/manifests/`, and nowhere else: [`ManifestDir`] is the only way
//! to write, and it refuses any other target.
//!
//! The manifests arm the leak check (`leak_check::ManifestHashes`): a repo file
//! whose hash matches an entry fails the check.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};

use cotoroid_resources::{
    GameId, ProfileId, ResolvedConfig, find_entry_ci, infer_edition, list_dir,
};
use rayon::prelude::*;
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::leak_check::hex;

use crate::doctor::human_bytes;
use crate::walk::{FileEntry, Walk, tally_top_level, walk_files};

/// Name of KotOR I's install record inside the manifest directory. Its name
/// and shape are unchanged since before KotOR II, so nothing that reads it breaks.
pub const INSTALL_RECORD_NAME: &str = "install-record.toml";

/// Name of KotOR II's install record: a separate file, so a KotOR II run never
/// re-stamps KotOR I's record with a `k2-*` profile (and the reverse).
pub const INSTALL_RECORD_NAME_K2: &str = "install-record-k2.toml";

/// The install record's file name for `game`.
#[must_use]
pub fn install_record_name(game: GameId) -> &'static str {
    match game {
        GameId::K2 => INSTALL_RECORD_NAME_K2,
        _ => INSTALL_RECORD_NAME,
    }
}

/// Whether the manifest-directory file `name` (a `<slug>.sha256` or an install
/// record) belongs to `game`. KotOR II's slugs start `kotor2-` or `k2-`; the
/// release root and everything else is KotOR I's.
#[must_use]
pub fn manifest_file_belongs_to(game: GameId, name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let is_k2 =
        lower.starts_with("kotor2-") || lower.starts_with("k2-") || lower == INSTALL_RECORD_NAME_K2;
    is_k2 == (game == GameId::K2)
}

/// Manifest errors.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ManifestError {
    /// The configured manifest directory is not `<lab>/private/manifests`.
    #[error("refusing to write to {}: manifests may only be written to {}", target.display(), allowed.display())]
    OutOfBounds {
        /// What was requested.
        target: PathBuf,
        /// The only permitted directory.
        allowed: PathBuf,
    },
    /// `<lab>/private` does not exist, so the lab root is probably wrong.
    #[error("{} does not exist; check lab_root (refusing to create it)", .0.display())]
    MissingPrivateDir(PathBuf),
    /// A file name that is not a plain manifest file name.
    #[error("refusing to write `{0}`: not a plain manifest file name")]
    BadFileName(String),
    /// An I/O error, with the path involved.
    #[error("{}: {source}", path.display())]
    Io {
        /// The path.
        path: PathBuf,
        /// The error.
        source: io::Error,
    },
    /// The install record could not be serialised.
    #[error("cannot serialise install record: {0}")]
    Serialize(#[from] toml::ser::Error),
}

fn io_err(path: &Path) -> impl FnOnce(io::Error) -> ManifestError + '_ {
    move |source| ManifestError::Io {
        path: path.to_path_buf(),
        source,
    }
}

// ---------------------------------------------------------------------------
// Roots

/// A content root to hash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentRoot {
    /// Manifest slug (file stem of `<slug>.sha256`).
    pub slug: String,
    /// Config key it came from.
    pub key: &'static str,
    /// Absolute directory.
    pub path: PathBuf,
}

/// Slug of the K1CP release root: `k1cp-<version>-release`.
fn release_slug(config: &ResolvedConfig) -> String {
    let version = config.k1cp_version.as_deref().unwrap_or("unknown");
    let safe: String = version
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("k1cp-{safe}-release")
}

/// The content roots of the active game, in manifest order: KotOR I's four, or
/// KotOR II's three (`kotor2-vanilla-source`, `k2-vanilla-reference`,
/// `k2-patched-reference`; only while KotOR II is on, ADR-0064). A run hashes
/// and records only its own game's roots, so one game's run never touches the
/// other's manifests.
#[must_use]
pub fn content_roots(config: &ResolvedConfig) -> Vec<ContentRoot> {
    if config.game == GameId::K2 {
        if !config.k2_enabled {
            return Vec::new();
        }
        return vec![
            ContentRoot {
                slug: "kotor2-vanilla-source".to_owned(),
                key: "k2_vanilla_source",
                path: config.k2.vanilla_source.clone(),
            },
            ContentRoot {
                slug: "k2-vanilla-reference".to_owned(),
                key: "k2_vanilla_reference",
                path: config.k2.vanilla_reference.clone(),
            },
            ContentRoot {
                slug: "k2-patched-reference".to_owned(),
                key: "k2_patched_reference",
                path: config.k2.patched_reference.clone(),
            },
        ];
    }
    vec![
        ContentRoot {
            slug: "kotor1-vanilla-source".to_owned(),
            key: "vanilla_source",
            path: config.vanilla_source.clone(),
        },
        ContentRoot {
            slug: "vanilla-reference".to_owned(),
            key: "vanilla_reference",
            path: config.vanilla_reference.clone(),
        },
        ContentRoot {
            slug: "k1cp-reference".to_owned(),
            key: "k1cp_reference",
            path: config.k1cp_reference.clone(),
        },
        ContentRoot {
            slug: release_slug(config),
            key: "k1cp_release",
            path: config.k1cp_release.clone(),
        },
    ]
}

// ---------------------------------------------------------------------------
// Hashing

/// One hashed file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HashedEntry {
    /// Root-relative path, forward slashes.
    pub rel: String,
    /// Lowercase hex SHA-256.
    pub sha256: String,
    /// Size in bytes.
    pub size: u64,
}

/// Streams SHA-256 over a file (1 MiB buffer; never loads it whole).
///
/// # Errors
///
/// Any I/O error opening or reading the file.
pub fn hash_file(path: &Path) -> io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0_u8; 1 << 20];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex(&hasher.finalize()))
}

/// Hashes the given files in parallel. The output order equals the input order.
///
/// # Errors
///
/// The first I/O error encountered (a manifest must be complete or absent).
pub fn hash_files(files: &[FileEntry]) -> Result<Vec<HashedEntry>, ManifestError> {
    files
        .par_iter()
        .map(|f| {
            let sha256 = hash_file(&f.path).map_err(io_err(&f.path))?;
            Ok(HashedEntry {
                rel: f.rel.clone(),
                sha256,
                size: f.size,
            })
        })
        .collect()
}

/// Renders entries in `sha256sum` format: `<hex>  <path>` per line, sorted by
/// path (byte order), `\n` line endings.
///
/// # Errors
///
/// [`ManifestError::BadFileName`] for a path containing a newline, which the
/// format cannot represent.
pub fn render_sha256sum(entries: &[HashedEntry]) -> Result<String, ManifestError> {
    let mut sorted: Vec<&HashedEntry> = entries.iter().collect();
    sorted.sort_by(|a, b| a.rel.cmp(&b.rel));
    let mut out = String::new();
    for e in sorted {
        if e.rel.contains(['\n', '\r']) {
            return Err(ManifestError::BadFileName(e.rel.clone()));
        }
        let _ = writeln!(out, "{}  {}", e.sha256, e.rel);
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Diffing

/// Counts from comparing two manifests.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct DiffSummary {
    /// In `other` but not in `base`.
    pub added: u64,
    /// In `base` but not in `other`.
    pub removed: u64,
    /// In both, with different hashes.
    pub changed: u64,
    /// In both, with equal hashes.
    pub unchanged: u64,
}

impl DiffSummary {
    /// Whether the two sets are identical.
    #[must_use]
    pub fn is_identical(&self) -> bool {
        self.added == 0 && self.removed == 0 && self.changed == 0
    }
}

/// Compares two manifests by path (case-insensitively, as on Windows) and hash.
#[must_use]
pub fn diff_entries(base: &[HashedEntry], other: &[HashedEntry]) -> DiffSummary {
    let index = |entries: &[HashedEntry]| -> BTreeMap<String, String> {
        entries
            .iter()
            .map(|e| (e.rel.to_lowercase(), e.sha256.clone()))
            .collect()
    };
    let base = index(base);
    let other = index(other);
    let mut summary = DiffSummary::default();
    for (path, hash) in &base {
        match other.get(path) {
            None => summary.removed += 1,
            Some(h) if h == hash => summary.unchanged += 1,
            Some(_) => summary.changed += 1,
        }
    }
    summary.added = other.keys().filter(|p| !base.contains_key(*p)).count() as u64;
    summary
}

// ---------------------------------------------------------------------------
// Safe output directory

/// The `<lab>/private/manifests` directory, validated. The only writer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestDir {
    path: PathBuf,
    private: PathBuf,
}

/// Lexically resolves `.` and `..` without touching the file system.
fn lexical_clean(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn same_path(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| -> Vec<String> {
        p.components()
            .map(|c| {
                let s = c.as_os_str().to_string_lossy().into_owned();
                if cfg!(windows) { s.to_lowercase() } else { s }
            })
            .collect()
    };
    norm(a) == norm(b)
}

impl ManifestDir {
    /// Checks that `manifest_root` is exactly `<lab_root>/private/manifests`
    /// (after resolving `.`/`..`); does not touch the file system.
    ///
    /// # Errors
    ///
    /// [`ManifestError::OutOfBounds`] for any other directory.
    pub fn check(lab_root: &Path, manifest_root: &Path) -> Result<Self, ManifestError> {
        let private = lab_root.join("private");
        let allowed = lexical_clean(&private.join("manifests"));
        let target = lexical_clean(manifest_root);
        if !same_path(&target, &allowed) {
            return Err(ManifestError::OutOfBounds { target, allowed });
        }
        Ok(Self {
            path: allowed,
            private: lexical_clean(&private),
        })
    }

    /// As [`ManifestDir::check`], then creates the directory (never
    /// `<lab>/private` itself) and verifies, after resolving links, that it
    /// really lies inside `<lab>/private`.
    ///
    /// # Errors
    ///
    /// Out-of-bounds, missing `<lab>/private`, or I/O errors.
    pub fn open_for_write(lab_root: &Path, manifest_root: &Path) -> Result<Self, ManifestError> {
        let dir = Self::check(lab_root, manifest_root)?;
        if !dir.private.is_dir() {
            return Err(ManifestError::MissingPrivateDir(dir.private));
        }
        std::fs::create_dir_all(&dir.path).map_err(io_err(&dir.path))?;
        let real_private = std::fs::canonicalize(&dir.private).map_err(io_err(&dir.private))?;
        let real_dir = std::fs::canonicalize(&dir.path).map_err(io_err(&dir.path))?;
        if !real_dir.starts_with(&real_private) {
            return Err(ManifestError::OutOfBounds {
                target: real_dir,
                allowed: real_private.join("manifests"),
            });
        }
        Ok(dir)
    }

    /// The directory.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Writes `name` atomically (temp file, then rename). `name` must be a plain
    /// file name ending in `.sha256` or equal to [`INSTALL_RECORD_NAME`].
    ///
    /// # Errors
    ///
    /// [`ManifestError::BadFileName`] or I/O errors.
    pub fn write(&self, name: &str, contents: &[u8]) -> Result<PathBuf, ManifestError> {
        let mut parts = Path::new(name).components();
        let plain = matches!(parts.next(), Some(Component::Normal(_))) && parts.next().is_none();
        let allowed_name = name == INSTALL_RECORD_NAME
            || name == INSTALL_RECORD_NAME_K2
            || (name.len() > ".sha256".len() && name.ends_with(".sha256"));
        if !plain || !allowed_name || name.contains(['/', '\\']) {
            return Err(ManifestError::BadFileName(name.to_owned()));
        }
        let target = self.path.join(name);
        let temp = self.path.join(format!("{name}.tmp"));
        std::fs::write(&temp, contents).map_err(io_err(&temp))?;
        std::fs::rename(&temp, &target).map_err(io_err(&target))?;
        Ok(target)
    }
}

// ---------------------------------------------------------------------------
// Install record

#[derive(Debug, Serialize)]
struct RootRecord {
    path: String,
    manifest: String,
    files: u64,
    bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    saves_files: Option<u64>,
    skipped_symlinks: u64,
}

#[derive(Debug, Serialize)]
struct DiffRecord {
    base: String,
    other: String,
    added: u64,
    removed: u64,
    changed: u64,
    unchanged: u64,
    identical: bool,
}

#[derive(Debug, Serialize)]
struct InstallRecord {
    schema: u32,
    edition: String,
    edition_source: String,
    language: String,
    content_profile: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    k1cp_version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    k1cp_hotfix: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    holopatcher_installlog_sha256: Option<String>,
    roots: BTreeMap<String, RootRecord>,
    diff: BTreeMap<String, DiffRecord>,
}

/// Everything known about one hashed root.
#[derive(Debug, Clone)]
pub struct HashedRoot {
    /// The root.
    pub root: ContentRoot,
    /// Its hashed files, sorted by path.
    pub entries: Vec<HashedEntry>,
    /// Total bytes.
    pub bytes: u64,
    /// Skipped symbolic links.
    pub skipped_symlinks: u64,
    /// Files below the root's `saves` directory, if it has one.
    pub saves_files: Option<u64>,
}

fn saves_files_of(root: &Path, walk: &Walk) -> Option<u64> {
    let listing = list_dir(root).ok()?;
    find_entry_ci(&listing, "saves", true)?;
    Some(
        tally_top_level(&walk.files)
            .get("saves")
            .map_or(0, |t| t.files),
    )
}

fn lab_relative(lab_root: &Path, path: &Path) -> String {
    let shown = path.strip_prefix(lab_root).unwrap_or(path);
    shown.to_string_lossy().replace('\\', "/")
}

fn build_install_record(config: &ResolvedConfig, hashed: &[HashedRoot]) -> InstallRecord {
    // Edition: config wins; else a marker in the pristine source, then the others.
    let (edition, edition_source) = if let Some(e) = &config.edition {
        (e.clone(), "config".to_owned())
    } else {
        hashed
            .iter()
            .filter(|h| h.root.key != "k1cp_release")
            .find_map(|h| {
                list_dir(&h.root.path)
                    .ok()
                    .and_then(|l| infer_edition(&l))
                    .map(|i| (i.edition.to_owned(), format!("inferred: {}", i.marker)))
            })
            .unwrap_or_else(|| ("unknown".to_owned(), "default".to_owned()))
    };

    let by_key = |key: &str| hashed.iter().find(|h| h.root.key == key);
    let installlog = by_key("k1cp_release").and_then(|h| {
        h.entries
            .iter()
            .find(|e| e.rel.eq_ignore_ascii_case("installlog.txt"))
            .map(|e| e.sha256.clone())
    });

    let mut roots = BTreeMap::new();
    for h in hashed {
        roots.insert(
            h.root.slug.clone(),
            RootRecord {
                path: lab_relative(&config.lab_root, &h.root.path),
                manifest: format!("{}.sha256", h.root.slug),
                files: h.entries.len() as u64,
                bytes: h.bytes,
                saves_files: h.saves_files,
                skipped_symlinks: h.skipped_symlinks,
            },
        );
    }

    let mut diff = BTreeMap::new();
    let mut add_diff = |name: &str, base: Option<&HashedRoot>, other: Option<&HashedRoot>| {
        if let (Some(base), Some(other)) = (base, other) {
            let d = diff_entries(&base.entries, &other.entries);
            diff.insert(
                name.to_owned(),
                DiffRecord {
                    base: base.root.slug.clone(),
                    other: other.root.slug.clone(),
                    added: d.added,
                    removed: d.removed,
                    changed: d.changed,
                    unchanged: d.unchanged,
                    identical: d.is_identical(),
                },
            );
        }
    };
    add_diff(
        "vanilla_reference_vs_source",
        by_key("vanilla_source"),
        by_key("vanilla_reference"),
    );
    add_diff(
        "k1cp_reference_vs_vanilla_reference",
        by_key("vanilla_reference"),
        by_key("k1cp_reference"),
    );

    add_diff(
        "k2_vanilla_reference_vs_source",
        by_key("k2_vanilla_source"),
        by_key("k2_vanilla_reference"),
    );
    add_diff(
        "k2_patched_reference_vs_vanilla_reference",
        by_key("k2_vanilla_reference"),
        by_key("k2_patched_reference"),
    );

    let is_k1cp = config.content_profile == ProfileId::K1Patched;
    InstallRecord {
        schema: 1,
        edition,
        edition_source,
        language: config.language.clone(),
        content_profile: config.content_profile.to_string(),
        k1cp_version: config.k1cp_version.clone().filter(|_| is_k1cp),
        k1cp_hotfix: config.k1cp_hotfix.clone().filter(|_| is_k1cp),
        holopatcher_installlog_sha256: installlog,
        roots,
        diff,
    }
}

/// Renders the install record (TOML). Deterministic: no timestamps.
///
/// # Errors
///
/// Serialisation failure (not expected).
pub fn render_install_record(
    config: &ResolvedConfig,
    hashed: &[HashedRoot],
) -> Result<String, ManifestError> {
    let record = build_install_record(config, hashed);
    let body = toml::to_string_pretty(&record)?;
    Ok(format!(
        "# Generated by `cotoroid-cli manifest --write`. Private; never commit.\n{body}"
    ))
}

// ---------------------------------------------------------------------------
// Command

/// What a `manifest` run did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outcome {
    /// Files written (empty for a dry run).
    pub written: Vec<PathBuf>,
    /// Roots that were found, with file count and bytes.
    pub roots: Vec<(String, u64, u64)>,
    /// Slugs of roots that were missing and skipped.
    pub missing: Vec<String>,
}

/// Runs `manifest`. Output goes to `out`; the dry run writes nothing.
///
/// # Errors
///
/// Out-of-bounds target, I/O errors, or output errors.
pub fn run(
    config: &ResolvedConfig,
    write: bool,
    out: &mut dyn Write,
) -> Result<Outcome, anyhow::Error> {
    use anyhow::Context as _;

    // Validate the target first: a dry run refuses a bad target too.
    let checked = ManifestDir::check(&config.lab_root, &config.manifest_root)?;
    let mut outcome = Outcome::default();

    writeln!(
        out,
        "manifest: {} (target {})",
        if write {
            "WRITE"
        } else {
            "dry run; pass --write to hash and write"
        },
        checked.path().display()
    )?;

    // Scan (metadata only).
    let mut scans: Vec<(ContentRoot, Walk)> = Vec::new();
    for root in content_roots(config) {
        if !root.path.is_dir() {
            writeln!(
                out,
                "  {:<24} MISSING ({}), skipped",
                root.slug,
                root.path.display()
            )?;
            outcome.missing.push(root.slug.clone());
            continue;
        }
        let walk = walk_files(&root.path)
            .with_context(|| format!("while walking {}", root.path.display()))?;
        let bytes = walk.total_bytes();
        writeln!(
            out,
            "  {:<24} {:>6} files  {:>10}  {}",
            root.slug,
            walk.files.len(),
            human_bytes(bytes),
            root.path.display()
        )?;
        if walk.skipped_symlinks > 0 {
            writeln!(
                out,
                "    note: {} symbolic link(s) skipped",
                walk.skipped_symlinks
            )?;
        }
        outcome
            .roots
            .push((root.slug.clone(), walk.files.len() as u64, bytes));
        scans.push((root, walk));
    }
    let total_files: u64 = outcome.roots.iter().map(|r| r.1).sum();
    let total_bytes: u64 = outcome.roots.iter().map(|r| r.2).sum();
    writeln!(
        out,
        "  total: {total_files} files, {}",
        human_bytes(total_bytes)
    )?;

    if !write {
        for (root, _) in &scans {
            let target = checked.path().join(format!("{}.sha256", root.slug));
            writeln!(
                out,
                "  would write {} ({})",
                target.display(),
                if target.exists() {
                    "replaces existing"
                } else {
                    "new"
                }
            )?;
        }
        writeln!(
            out,
            "  would write {}",
            checked
                .path()
                .join(install_record_name(config.game))
                .display()
        )?;
        return Ok(outcome);
    }

    let dir = ManifestDir::open_for_write(&config.lab_root, &config.manifest_root)?;
    let mut hashed: Vec<HashedRoot> = Vec::new();
    for (root, walk) in scans {
        writeln!(out, "hashing {} ...", root.slug)?;
        out.flush()?;
        let entries = hash_files(&walk.files)?;
        let saves_files = saves_files_of(&root.path, &walk);
        hashed.push(HashedRoot {
            bytes: walk.total_bytes(),
            skipped_symlinks: walk.skipped_symlinks,
            saves_files,
            root,
            entries,
        });
    }
    for h in &hashed {
        let text = render_sha256sum(&h.entries)?;
        let path = dir.write(&format!("{}.sha256", h.root.slug), text.as_bytes())?;
        writeln!(
            out,
            "wrote {} ({} entries)",
            path.display(),
            h.entries.len()
        )?;
        outcome.written.push(path);
    }
    let record = render_install_record(config, &hashed)?;
    let path = dir.write(install_record_name(config.game), record.as_bytes())?;
    writeln!(out, "wrote {}", path.display())?;
    outcome.written.push(path);

    // Summarise the diffs on stdout (counts only).
    let by_key = |key: &str| hashed.iter().find(|h| h.root.key == key);
    for (label, base, other) in [
        (
            "vanilla-reference vs source",
            by_key("vanilla_source"),
            by_key("vanilla_reference"),
        ),
        (
            "k1cp-reference vs vanilla-reference",
            by_key("vanilla_reference"),
            by_key("k1cp_reference"),
        ),
        (
            "k2-vanilla-reference vs source",
            by_key("k2_vanilla_source"),
            by_key("k2_vanilla_reference"),
        ),
        (
            "k2-patched-reference vs vanilla-reference",
            by_key("k2_vanilla_reference"),
            by_key("k2_patched_reference"),
        ),
    ] {
        if let (Some(base), Some(other)) = (base, other) {
            let d = diff_entries(&base.entries, &other.entries);
            writeln!(
                out,
                "diff {label}: added {} removed {} changed {} unchanged {}{}",
                d.added,
                d.removed,
                d.changed,
                d.unchanged,
                if d.is_identical() { " (identical)" } else { "" }
            )?;
        }
    }
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(rel: &str, hash: &str) -> HashedEntry {
        HashedEntry {
            rel: rel.to_owned(),
            sha256: hash.to_owned(),
            size: 1,
        }
    }

    #[test]
    fn hash_file_matches_known_vector() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("abc.bin");
        std::fs::write(&path, b"abc").expect("write");
        assert_eq!(
            hash_file(&path).expect("hash"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn sha256sum_output_is_sorted_and_formatted() {
        let h = "a".repeat(64);
        let text = render_sha256sum(&[
            entry("b/z.bin", &h),
            entry("B.bin", &h),
            entry("a b/ü.txt", &h),
        ])
        .expect("render");
        assert_eq!(text, format!("{h}  B.bin\n{h}  a b/ü.txt\n{h}  b/z.bin\n"));
        assert!(render_sha256sum(&[entry("bad\nname", &h)]).is_err());
    }

    #[test]
    fn diff_counts_added_removed_changed_unchanged() {
        let base = [entry("a", "1"), entry("b", "2"), entry("c", "3")];
        let other = [entry("A", "1"), entry("b", "9"), entry("d", "4")];
        let d = diff_entries(&base, &other);
        assert_eq!(
            d,
            DiffSummary {
                added: 1,
                removed: 1,
                changed: 1,
                unchanged: 1
            }
        );
        assert!(!d.is_identical());
        assert!(diff_entries(&base, &base).is_identical());
    }

    #[test]
    fn manifest_dir_accepts_only_the_private_manifests_dir() {
        let lab = std::env::temp_dir().join("lab x");
        assert!(ManifestDir::check(&lab, &lab.join("private/manifests")).is_ok());
        assert!(ManifestDir::check(&lab, &lab.join("private/./manifests/")).is_ok());
        assert!(ManifestDir::check(&lab, &lab.join("private/other/../manifests")).is_ok());
        for bad in [
            lab.join("private"),
            lab.join("private/caches"),
            lab.join("manifests"),
            lab.join("private/manifests/sub"),
            lab.join("private/manifests/.."),
            lab.join("private/../x"),
            std::env::temp_dir(),
        ] {
            let err = ManifestDir::check(&lab, &bad).expect_err("must refuse");
            assert!(matches!(err, ManifestError::OutOfBounds { .. }), "{bad:?}");
        }
    }

    #[test]
    fn writer_rejects_odd_file_names_and_replaces_atomically() {
        let lab = tempfile::tempdir().expect("lab");
        std::fs::create_dir(lab.path().join("private")).expect("mkdir");
        let dir = ManifestDir::open_for_write(lab.path(), &lab.path().join("private/manifests"))
            .expect("open");
        for bad in [
            "../evil.sha256",
            "sub/x.sha256",
            "x.txt",
            ".sha256",
            "..",
            "x.sha256/y",
        ] {
            assert!(
                matches!(dir.write(bad, b"x"), Err(ManifestError::BadFileName(_))),
                "{bad}"
            );
        }
        dir.write("a.sha256", b"one").expect("write");
        let path = dir.write("a.sha256", b"two").expect("rewrite");
        assert_eq!(std::fs::read(path).expect("read"), b"two");
        assert!(!lab.path().join("private/manifests/a.sha256.tmp").exists());
    }

    #[test]
    fn open_for_write_refuses_when_private_is_missing() {
        let lab = tempfile::tempdir().expect("lab");
        let err = ManifestDir::open_for_write(lab.path(), &lab.path().join("private/manifests"))
            .expect_err("no private dir");
        assert!(matches!(err, ManifestError::MissingPrivateDir(_)));
        assert!(!lab.path().join("private").exists());
    }

    #[test]
    fn release_slug_is_sanitised() {
        let vars: BTreeMap<String, String> = [(
            "KOTOR_LAB_ROOT".to_owned(),
            std::env::temp_dir().to_string_lossy().into_owned(),
        )]
        .into();
        let mut cfg = cotoroid_resources::resolve(
            None,
            &vars,
            None,
            &cotoroid_resources::CliOverrides::default(),
        )
        .expect("resolve");
        cfg.k1cp_version = Some("1.10.0".into());
        assert_eq!(release_slug(&cfg), "k1cp-1.10.0-release");
        cfg.k1cp_version = Some("a/b c".into());
        assert_eq!(release_slug(&cfg), "k1cp-a_b_c-release");
    }
}
