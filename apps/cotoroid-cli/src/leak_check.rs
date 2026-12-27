// SPDX-License-Identifier: GPL-3.0-or-later

//! Leak check: keep game, K1CP and save content out of the repository.
//!
//! The decision logic ([`check`]) is pure: it takes repo-relative paths, a
//! [`FileSource`] for sizes/hashes, an [`Allowlist`] and a [`ManifestHashes`]
//! set, and returns typed [`Violation`]s. Git and filesystem plumbing live in
//! [`run`] and are kept thin.
//!
//! Rules:
//!
//! 1. Protected extensions (see [`PROTECTED_EXTENSIONS`]) fail unless the path
//!    is allowlisted with a reason.
//! 2. Files larger than [`MAX_FILE_BYTES`] fail unless allowlisted.
//! 3. Any path with a `private/` directory component fails. Always; the
//!    allowlist cannot lift it.
//! 4. If private manifests (`<lab root>/private/manifests/*.sha256`) exist, any
//!    file whose SHA-256 matches a manifest entry fails. Always; the allowlist
//!    cannot lift it. Skipped silently when no manifests exist. The hash of the
//!    empty file is ignored (an empty file cannot be game content, and
//!    manifests may list zero-byte resources).
//! 5. Allowlist entries without a reason comment are themselves errors.
//! 6. Pages under `docs/kb/` are linted by [`kb`]; the allowlist cannot lift it.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, bail};
use sha2::{Digest, Sha256};

pub mod kb;

/// Extensions (lowercase, no dot) that identify game or save content, and the
/// release signing key.
pub const PROTECTED_EXTENSIONS: &[&str] = &[
    "bif", "key", "tlk", "rim", "mod", "erf", "sav", "tpc", "ncs", "mdl", "mdx", "wav", "wok",
    "mp3", "dlg", "utc", "git", "are", "ifo", "gff", "2da", "res",
    // The release signing key (`cotoroid-cli release keygen`, ADR-0061 amendment 7): never committed.
    "secret",
];

/// Largest file allowed without an allowlist entry (2 MiB).
pub const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;

/// Repo-relative location of the allowlist.
pub const ALLOWLIST_PATH: &str = "tests/synthetic/ALLOWLIST.txt";

/// SHA-256 of zero bytes; never treated as a manifest match.
const EMPTY_SHA256: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

/// A leak-check failure.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum Violation {
    /// A file with a protected extension that is not allowlisted.
    #[error(
        "{path}: protected extension `.{extension}` (synthetic fixtures must be listed, with a reason, in {ALLOWLIST_PATH})"
    )]
    ProtectedExtension {
        /// Offending path.
        path: String,
        /// Lowercase extension without the dot.
        extension: String,
    },
    /// A file over the size limit that is not allowlisted.
    #[error("{path}: {size} bytes exceeds the {MAX_FILE_BYTES}-byte limit")]
    TooLarge {
        /// Offending path.
        path: String,
        /// Size in bytes.
        size: u64,
    },
    /// A path inside a `private/` directory.
    #[error("{path}: path is inside a private/ directory and must never be committed")]
    PrivatePath {
        /// Offending path.
        path: String,
    },
    /// File content matches a hash in a private manifest.
    #[error("{path}: content hash matches private manifest entry {manifest}: {entry}")]
    ManifestMatch {
        /// Offending path.
        path: String,
        /// Manifest file the hash came from.
        manifest: String,
        /// The manifest entry (path or hash) that matched.
        entry: String,
    },
    /// An allowlist line without a reason comment.
    #[error("{ALLOWLIST_PATH}:{line}: allowlist entry has no `# reason` comment: {entry}")]
    AllowlistMissingReason {
        /// 1-based line number.
        line: usize,
        /// The offending line, trimmed.
        entry: String,
    },
    /// A knowledge-base page that breaks a lint rule (see [`kb`]).
    #[error("{path}:{line}: knowledge-base rule `{rule}`: {detail}")]
    KbPage {
        /// Offending page.
        path: String,
        /// 1-based line number.
        line: usize,
        /// Rule name.
        rule: &'static str,
        /// What matched.
        detail: String,
    },
    /// A file that could not be read.
    #[error("{path}: could not be read: {message}")]
    Unreadable {
        /// Offending path.
        path: String,
        /// I/O error text.
        message: String,
    },
}

/// Normalises a path to forward slashes without a leading `./`.
#[must_use]
pub fn normalize_path(path: &str) -> String {
    let unified = path.replace('\\', "/");
    unified.strip_prefix("./").unwrap_or(&unified).to_owned()
}

/// Allowlisted paths mapped to their reasons.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Allowlist {
    entries: BTreeMap<String, String>,
}

impl Allowlist {
    /// Parses allowlist text. Returns the valid entries plus a violation for
    /// every entry that lacks a reason. Blank lines and `#`-only lines are
    /// ignored.
    #[must_use]
    pub fn parse(text: &str) -> (Self, Vec<Violation>) {
        let mut entries = BTreeMap::new();
        let mut violations = Vec::new();
        for (index, raw) in text.lines().enumerate() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (path, reason) = match line.split_once('#') {
                Some((path, reason)) => (path.trim(), reason.trim()),
                None => (line, ""),
            };
            if path.is_empty() || reason.is_empty() {
                violations.push(Violation::AllowlistMissingReason {
                    line: index + 1,
                    entry: line.to_owned(),
                });
            } else {
                entries.insert(normalize_path(path), reason.to_owned());
            }
        }
        (Self { entries }, violations)
    }

    /// Whether `path` (repo-relative) is allowlisted.
    #[must_use]
    pub fn contains(&self, path: &str) -> bool {
        self.entries.contains_key(&normalize_path(path))
    }
}

/// SHA-256 hashes listed in private manifests.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ManifestHashes {
    /// lowercase hex hash -> (manifest label, entry)
    by_hash: BTreeMap<String, (String, String)>,
}

impl ManifestHashes {
    /// No manifests.
    #[must_use]
    pub fn empty() -> Self {
        Self::default()
    }

    /// Whether any hashes are loaded.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.by_hash.is_empty()
    }

    /// Adds entries from `sha256sum`-style text. Accepts `<hex>  <path>`,
    /// `<hex> *<path>` and bare `<hex>` lines; `#` comments, blank lines and
    /// anything that is not a 64-digit hex hash are ignored.
    pub fn add_manifest(&mut self, label: &str, text: &str) {
        for raw in text.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (hash, rest) = match line.split_once(char::is_whitespace) {
                Some((hash, rest)) => (hash, rest.trim().trim_start_matches('*')),
                None => (line, ""),
            };
            let hash = hash.to_ascii_lowercase();
            if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
                continue;
            }
            let entry = if rest.is_empty() {
                hash.clone()
            } else {
                rest.to_owned()
            };
            self.by_hash
                .entry(hash)
                .or_insert_with(|| (label.to_owned(), entry));
        }
    }

    fn lookup(&self, hash: &str) -> Option<&(String, String)> {
        if hash == EMPTY_SHA256 {
            return None;
        }
        self.by_hash.get(hash)
    }

    /// Loads every `*.sha256` file in `<lab_root>/private/manifests`. A missing
    /// directory is not an error (returns an empty set).
    ///
    /// # Errors
    ///
    /// Fails closed: if the directory or a manifest exists but cannot be read,
    /// the error is returned rather than silently weakening the check.
    pub fn load(lab_root: &Path) -> io::Result<Self> {
        let dir = lab_root.join("private").join("manifests");
        let read_dir = match std::fs::read_dir(&dir) {
            Ok(rd) => rd,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::empty()),
            Err(e) => return Err(e),
        };
        let mut files = Vec::new();
        for entry in read_dir {
            let path = entry?.path();
            let is_manifest = path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("sha256"));
            if is_manifest && path.is_file() {
                files.push(path);
            }
        }
        files.sort();
        let mut manifests = Self::empty();
        for path in files {
            let bytes = std::fs::read(&path)?;
            let label = path
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            manifests.add_manifest(&label, &String::from_utf8_lossy(&bytes));
        }
        Ok(manifests)
    }
}

/// Access to the files being checked (working tree, Git index, or memory).
pub trait FileSource {
    /// Size of `path` in bytes.
    ///
    /// # Errors
    ///
    /// `NotFound` if the file does not exist; other I/O errors as they occur.
    fn size(&self, path: &str) -> io::Result<u64>;
    /// Lowercase hex SHA-256 of the content of `path`.
    ///
    /// # Errors
    ///
    /// As for [`FileSource::size`].
    fn sha256(&self, path: &str) -> io::Result<String>;
    /// Content of `path` as (lossy) UTF-8 text.
    ///
    /// # Errors
    ///
    /// As for [`FileSource::size`].
    fn read_text(&self, path: &str) -> io::Result<String>;
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}

/// Files read from a directory on disk.
#[derive(Debug, Clone)]
pub struct DiskFiles {
    root: PathBuf,
}

impl DiskFiles {
    /// Reads files relative to `root`.
    #[must_use]
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }
}

impl FileSource for DiskFiles {
    fn size(&self, path: &str) -> io::Result<u64> {
        Ok(std::fs::metadata(self.root.join(path))?.len())
    }

    fn sha256(&self, path: &str) -> io::Result<String> {
        crate::manifest::hash_file(&self.root.join(path))
    }

    fn read_text(&self, path: &str) -> io::Result<String> {
        let bytes = std::fs::read(self.root.join(path))?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }
}

/// Files as staged in the Git index (so partial staging is checked correctly).
#[derive(Debug, Clone)]
pub struct IndexFiles {
    root: PathBuf,
}

impl IndexFiles {
    /// Reads blobs from the index of the repository at `root`.
    #[must_use]
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    fn git(&self, args: &[&str], object: &str) -> io::Result<Vec<u8>> {
        let output = Command::new("git")
            .arg("-C")
            .arg(&self.root)
            .args(args)
            .arg(format!(":{object}"))
            .stdin(Stdio::null())
            .output()?;
        if output.status.success() {
            Ok(output.stdout)
        } else {
            Err(io::Error::new(
                io::ErrorKind::NotFound,
                String::from_utf8_lossy(&output.stderr).trim().to_owned(),
            ))
        }
    }
}

impl FileSource for IndexFiles {
    fn size(&self, path: &str) -> io::Result<u64> {
        let out = self.git(&["cat-file", "-s"], path)?;
        String::from_utf8_lossy(&out)
            .trim()
            .parse()
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }

    fn sha256(&self, path: &str) -> io::Result<String> {
        let blob = self.git(&["cat-file", "blob"], path)?;
        Ok(hex(&Sha256::digest(&blob)))
    }

    fn read_text(&self, path: &str) -> io::Result<String> {
        let blob = self.git(&["cat-file", "blob"], path)?;
        Ok(String::from_utf8_lossy(&blob).into_owned())
    }
}

/// In-memory files, for tests.
#[derive(Debug, Clone, Default)]
pub struct MemFiles {
    files: BTreeMap<String, Vec<u8>>,
}

impl MemFiles {
    /// Creates an empty file set.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a file.
    pub fn insert(&mut self, path: &str, content: impl Into<Vec<u8>>) {
        self.files.insert(normalize_path(path), content.into());
    }

    fn get(&self, path: &str) -> io::Result<&Vec<u8>> {
        self.files
            .get(&normalize_path(path))
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no such file"))
    }
}

impl FileSource for MemFiles {
    fn size(&self, path: &str) -> io::Result<u64> {
        Ok(self.get(path)?.len() as u64)
    }

    fn sha256(&self, path: &str) -> io::Result<String> {
        Ok(hex(&Sha256::digest(self.get(path)?)))
    }

    fn read_text(&self, path: &str) -> io::Result<String> {
        Ok(String::from_utf8_lossy(self.get(path)?).into_owned())
    }
}

/// Whether any directory component of `path` is `private` (case-insensitive).
fn in_private_dir(path: &str) -> bool {
    let mut parts: Vec<&str> = path.split('/').collect();
    parts.pop(); // the file name itself is not a directory
    parts.iter().any(|c| c.eq_ignore_ascii_case("private"))
}

/// Lowercase extension of the file name (`name.rsplit('.')`), if any.
fn extension_of(path: &str) -> Option<String> {
    let name = path.rsplit('/').next()?;
    let (_, ext) = name.rsplit_once('.')?;
    (!ext.is_empty()).then(|| ext.to_ascii_lowercase())
}

/// Applies every rule to `paths` (repo-relative). Pure apart from reading
/// through `files`. Output is sorted by path, then rule, and deduplicated
/// input paths are checked once.
#[must_use]
pub fn check(
    paths: &[String],
    files: &dyn FileSource,
    allow: &Allowlist,
    manifests: &ManifestHashes,
) -> Vec<Violation> {
    let unique: BTreeSet<String> = paths.iter().map(|p| normalize_path(p)).collect();
    let mut violations = Vec::new();

    for path in &unique {
        let allowed = allow.contains(path);

        if in_private_dir(path) {
            violations.push(Violation::PrivatePath { path: path.clone() });
            continue;
        }

        if !allowed
            && let Some(ext) = extension_of(path)
            && PROTECTED_EXTENSIONS.contains(&ext.as_str())
        {
            violations.push(Violation::ProtectedExtension {
                path: path.clone(),
                extension: ext,
            });
        }

        match files.size(path) {
            Ok(size) => {
                if !allowed && size > MAX_FILE_BYTES {
                    violations.push(Violation::TooLarge {
                        path: path.clone(),
                        size,
                    });
                }
            }
            // Tracked but deleted in the working tree: nothing to leak.
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => {
                violations.push(Violation::Unreadable {
                    path: path.clone(),
                    message: e.to_string(),
                });
                continue;
            }
        }

        if kb::is_kb_page(path) {
            match files.read_text(path) {
                Ok(text) => violations.extend(kb::lint_page(path, &text)),
                Err(e) => violations.push(Violation::Unreadable {
                    path: path.clone(),
                    message: e.to_string(),
                }),
            }
        }

        if !manifests.is_empty() {
            match files.sha256(path) {
                Ok(hash) => {
                    if let Some((manifest, entry)) = manifests.lookup(&hash) {
                        violations.push(Violation::ManifestMatch {
                            path: path.clone(),
                            manifest: manifest.clone(),
                            entry: entry.clone(),
                        });
                    }
                }
                Err(e) => violations.push(Violation::Unreadable {
                    path: path.clone(),
                    message: e.to_string(),
                }),
            }
        }
    }
    violations
}

/// Outcome of [`run`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// Number of files examined.
    pub files_checked: usize,
    /// Everything that failed.
    pub violations: Vec<Violation>,
}

fn git_output(cwd: &Path, args: &[&str]) -> anyhow::Result<Vec<u8>> {
    let output = Command::new("git")
        .arg("-C")
        .arg(cwd)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .context("failed to run git")?;
    if !output.status.success() {
        bail!(
            "`git {}` failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(output.stdout)
}

/// Splits NUL-separated `git -z` output into paths.
fn split_nul(bytes: &[u8]) -> Vec<String> {
    bytes
        .split(|b| *b == 0)
        .filter(|s| !s.is_empty())
        .map(|s| String::from_utf8_lossy(s).into_owned())
        .collect()
}

/// Runs the leak check for the Git repository containing `cwd`.
///
/// With `staged`, checks files added/copied/modified/renamed in the index (and
/// reads their staged content). Otherwise checks tracked files plus untracked,
/// non-ignored files in the working tree. `lab_root` locates optional private
/// manifests; `None` skips the manifest rule.
///
/// # Errors
///
/// Fails if `cwd` is not in a Git repository, git cannot be run, or existing
/// manifests cannot be read.
pub fn run(cwd: &Path, staged: bool, lab_root: Option<&Path>) -> anyhow::Result<Report> {
    let top = git_output(cwd, &["rev-parse", "--show-toplevel"])?;
    let root = PathBuf::from(String::from_utf8_lossy(&top).trim());

    let paths = if staged {
        split_nul(&git_output(
            &root,
            &[
                "diff",
                "--cached",
                "--name-only",
                "--diff-filter=ACMR",
                "-z",
            ],
        )?)
    } else {
        split_nul(&git_output(
            &root,
            &[
                "ls-files",
                "--cached",
                "--others",
                "--exclude-standard",
                "-z",
            ],
        )?)
    };

    let files: Box<dyn FileSource> = if staged {
        Box::new(IndexFiles::new(root.clone()))
    } else {
        Box::new(DiskFiles::new(root))
    };

    let (allow, mut violations) = match files.read_text(ALLOWLIST_PATH) {
        Ok(text) => Allowlist::parse(&text),
        Err(e) if e.kind() == io::ErrorKind::NotFound => (Allowlist::default(), Vec::new()),
        Err(e) => return Err(e).context("cannot read allowlist"),
    };

    let manifests = match lab_root {
        Some(lab) => ManifestHashes::load(lab)
            .with_context(|| format!("cannot read private manifests under {}", lab.display()))?,
        None => ManifestHashes::empty(),
    };

    violations.extend(check(&paths, files.as_ref(), &allow, &manifests));
    Ok(Report {
        files_checked: paths.len(),
        violations,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD_HASH: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"; // sha256("abc")

    fn paths(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    fn run_check(
        list: &[&str],
        files: &MemFiles,
        allow: &str,
        manifests: &ManifestHashes,
    ) -> Vec<Violation> {
        let (allow, mut v) = Allowlist::parse(allow);
        v.extend(check(&paths(list), files, &allow, manifests));
        v
    }

    fn files_with(entries: &[(&str, &[u8])]) -> MemFiles {
        let mut f = MemFiles::new();
        for (p, c) in entries {
            f.insert(p, *c);
        }
        f
    }

    #[test]
    fn clean_repo_passes() {
        let f = files_with(&[("src/main.rs", b"fn main() {}"), (".gitignore", b"target/")]);
        assert!(
            run_check(
                &["src/main.rs", ".gitignore"],
                &f,
                "",
                &ManifestHashes::empty()
            )
            .is_empty()
        );
    }

    #[test]
    fn every_protected_extension_fails() {
        for ext in PROTECTED_EXTENSIONS {
            let path = format!("data/file.{ext}");
            let f = files_with(&[(&path, b"x")]);
            let v = run_check(&[&path], &f, "", &ManifestHashes::empty());
            assert_eq!(
                v,
                [Violation::ProtectedExtension {
                    path: path.clone(),
                    extension: (*ext).to_owned()
                }],
                "{ext}"
            );
        }
    }

    #[test]
    fn extension_match_is_case_insensitive() {
        let f = files_with(&[("a/B.TLK", b"x"), ("a/c.Bif", b"x")]);
        let v = run_check(&["a/B.TLK", "a/c.Bif"], &f, "", &ManifestHashes::empty());
        assert_eq!(v.len(), 2);
    }

    #[test]
    fn dotfiles_and_similar_names_are_not_protected() {
        let f = files_with(&[
            (".gitignore", b"x"),
            (".gitattributes", b"x"),
            ("notes/modding.txt", b"x"),
            ("Cargo.lock", b"x"),
            ("keyboard", b"x"),
        ]);
        let list = [
            ".gitignore",
            ".gitattributes",
            "notes/modding.txt",
            "Cargo.lock",
            "keyboard",
        ];
        assert!(run_check(&list, &f, "", &ManifestHashes::empty()).is_empty());
    }

    #[test]
    fn allowlisted_protected_extension_passes() {
        let f = files_with(&[("tests/synthetic/tiny.2da", b"2DA V2.0")]);
        let allow = "tests/synthetic/tiny.2da  # hand-built synthetic fixture\n";
        assert!(
            run_check(
                &["tests/synthetic/tiny.2da"],
                &f,
                allow,
                &ManifestHashes::empty()
            )
            .is_empty()
        );
    }

    #[test]
    fn allowlist_accepts_backslashes_and_dot_slash() {
        let f = files_with(&[("tests/synthetic/tiny.2da", b"x")]);
        let allow = ".\\tests\\synthetic\\tiny.2da # fixture\n";
        assert!(
            run_check(
                &["tests/synthetic/tiny.2da"],
                &f,
                allow,
                &ManifestHashes::empty()
            )
            .is_empty()
        );
    }

    #[test]
    fn allowlist_entry_without_reason_is_an_error() {
        let f = files_with(&[("tests/x.2da", b"x")]);
        let v = run_check(
            &["tests/x.2da"],
            &f,
            "tests/x.2da\ntests/y.2da #   \n",
            &ManifestHashes::empty(),
        );
        assert!(v.contains(&Violation::AllowlistMissingReason {
            line: 1,
            entry: "tests/x.2da".into()
        }));
        assert!(v.contains(&Violation::AllowlistMissingReason {
            line: 2,
            entry: "tests/y.2da #".into()
        }));
        // The reasonless entry does not allowlist the file.
        assert!(
            v.iter()
                .any(|x| matches!(x, Violation::ProtectedExtension { .. }))
        );
    }

    #[test]
    fn allowlist_ignores_blank_and_comment_lines() {
        let (allow, v) = Allowlist::parse("\n# header\n   \n#\nfoo.2da # why\n");
        assert!(v.is_empty());
        assert!(allow.contains("foo.2da"));
        assert!(!allow.contains("bar.2da"));
    }

    #[test]
    fn oversized_file_fails_unless_allowlisted() {
        let big = vec![0_u8; usize::try_from(MAX_FILE_BYTES).unwrap() + 1];
        let f = files_with(&[("assets/big.txt", &big)]);
        let v = run_check(&["assets/big.txt"], &f, "", &ManifestHashes::empty());
        assert_eq!(
            v,
            [Violation::TooLarge {
                path: "assets/big.txt".into(),
                size: MAX_FILE_BYTES + 1
            }]
        );
        let ok = run_check(
            &["assets/big.txt"],
            &f,
            "assets/big.txt # synthetic blob\n",
            &ManifestHashes::empty(),
        );
        assert!(ok.is_empty());
    }

    #[test]
    fn file_exactly_at_limit_passes() {
        let exact = vec![0_u8; usize::try_from(MAX_FILE_BYTES).unwrap()];
        let f = files_with(&[("assets/exact.txt", &exact)]);
        assert!(run_check(&["assets/exact.txt"], &f, "", &ManifestHashes::empty()).is_empty());
    }

    #[test]
    fn private_paths_always_fail_even_if_allowlisted() {
        let f = files_with(&[
            ("private/notes.txt", b"x"), // pointer-scan: allow
            ("crates/x/private/y.rs", b"x"),
            ("Private\\z.txt", b"x"),
        ]);
        let allow = "private/notes.txt # nope\n"; // pointer-scan: allow
        let v = run_check(
            &[
                "private/notes.txt", // pointer-scan: allow
                "crates/x/private/y.rs",
                "Private\\z.txt",
            ],
            &f,
            allow,
            &ManifestHashes::empty(),
        );
        assert_eq!(v.len(), 3);
        assert!(v.iter().all(|x| matches!(x, Violation::PrivatePath { .. })));
    }

    #[test]
    fn file_named_private_is_not_a_private_directory() {
        let f = files_with(&[("docs/private", b"x"), ("src/private_api.rs", b"x")]);
        assert!(
            run_check(
                &["docs/private", "src/private_api.rs"],
                &f,
                "",
                &ManifestHashes::empty()
            )
            .is_empty()
        );
    }

    #[test]
    fn manifest_hash_match_fails_in_all_accepted_formats() {
        let f = files_with(&[("notes/a.txt", b"abc")]);
        for line in [
            format!("{GOOD_HASH}  some/original/path.bin"),
            format!("{GOOD_HASH} *some/original/path.bin"),
            GOOD_HASH.to_uppercase(),
            GOOD_HASH.to_owned(),
        ] {
            let mut m = ManifestHashes::empty();
            m.add_manifest("vanilla.sha256", &format!("# comment\n\n{line}\n"));
            let v = run_check(&["notes/a.txt"], &f, "", &m);
            assert_eq!(v.len(), 1, "{line}");
            assert!(
                matches!(&v[0], Violation::ManifestMatch { path, manifest, .. }
                    if path == "notes/a.txt" && manifest == "vanilla.sha256"),
                "{line}"
            );
        }
    }

    #[test]
    fn manifest_match_cannot_be_allowlisted() {
        let f = files_with(&[("notes/a.txt", b"abc")]);
        let mut m = ManifestHashes::empty();
        m.add_manifest("m.sha256", GOOD_HASH);
        let v = run_check(&["notes/a.txt"], &f, "notes/a.txt # please\n", &m);
        assert_eq!(v.len(), 1);
    }

    #[test]
    fn manifest_non_match_and_garbage_lines_pass() {
        let f = files_with(&[("notes/a.txt", b"different")]);
        let mut m = ManifestHashes::empty();
        m.add_manifest(
            "m.sha256",
            &format!("{GOOD_HASH}  x\nnot-a-hash  y\nabc123\n"),
        );
        assert!(!m.is_empty());
        assert!(run_check(&["notes/a.txt"], &f, "", &m).is_empty());
    }

    #[test]
    fn empty_file_hash_in_manifest_is_ignored() {
        let f = files_with(&[("docs/.gitkeep", b"")]);
        let mut m = ManifestHashes::empty();
        m.add_manifest("m.sha256", &format!("{EMPTY_SHA256}  empty.res"));
        assert!(run_check(&["docs/.gitkeep"], &f, "", &m).is_empty());
    }

    #[test]
    fn missing_file_is_skipped_but_unreadable_is_reported() {
        let f = MemFiles::new();
        assert!(run_check(&["gone.rs"], &f, "", &ManifestHashes::empty()).is_empty());

        struct Broken;
        impl FileSource for Broken {
            fn size(&self, _: &str) -> io::Result<u64> {
                Err(io::Error::new(io::ErrorKind::PermissionDenied, "denied"))
            }
            fn sha256(&self, _: &str) -> io::Result<String> {
                Err(io::Error::other("unused"))
            }
            fn read_text(&self, _: &str) -> io::Result<String> {
                Err(io::Error::other("unused"))
            }
        }
        let v = check(
            &paths(&["a.rs"]),
            &Broken,
            &Allowlist::default(),
            &ManifestHashes::empty(),
        );
        assert!(matches!(&v[..], [Violation::Unreadable { .. }]));
    }

    #[test]
    fn duplicate_paths_are_reported_once() {
        let f = files_with(&[("a.tlk", b"x")]);
        let v = run_check(
            &["a.tlk", "./a.tlk", "a.tlk"],
            &f,
            "",
            &ManifestHashes::empty(),
        );
        assert_eq!(v.len(), 1);
    }

    #[test]
    fn manifest_load_skips_silently_when_absent_and_reads_sha256_files() {
        let dir = tempfile::tempdir().unwrap();
        assert!(ManifestHashes::load(dir.path()).unwrap().is_empty());

        let manifests = dir.path().join("private").join("manifests");
        std::fs::create_dir_all(&manifests).unwrap();
        std::fs::write(
            manifests.join("vanilla.sha256"),
            format!("{GOOD_HASH}  a.bin\n"),
        )
        .unwrap();
        std::fs::write(
            manifests.join("ignored.txt"),
            format!("{}  b.bin\n", "0".repeat(64)),
        )
        .unwrap();
        let loaded = ManifestHashes::load(dir.path()).unwrap();
        assert!(loaded.lookup(GOOD_HASH).is_some());
        assert!(loaded.lookup(&"0".repeat(64)).is_none());
    }
}
