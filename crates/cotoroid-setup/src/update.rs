// SPDX-License-Identifier: GPL-3.0-or-later
//! Updates of Cotoroid itself (ADR-0061 amendment 7, `specs/installer.md`
//! section 9): which published release is newer than this build, which of its
//! files this platform installs, and whether a downloaded file is the one the
//! release's signed checksum list names.
//!
//! Nothing here goes online. The frontend fetches the release list and the
//! files (Godot's `HTTPRequest`) and hands the bytes and paths to these
//! functions, so every decision is testable without a network.
//!
//! A release is trusted only through `SHA256SUMS.txt` and its Ed25519
//! signature `SHA256SUMS.txt.sig`, checked against the public key built into
//! this program ([`RELEASE_KEY`], from `config/release-key.pub`). A build
//! whose key file holds no key offers no update and says why.

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use ed25519_compact::{KeyPair, PublicKey, Seed, Signature};
use semver::Version;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::fsutil::sha256_file;

/// The public repository whose GitHub releases are the update feed.
pub const RELEASES_REPO: &str = "newgamesforold/cotoroid";
/// The checksum list every release carries.
pub const SUMS_NAME: &str = "SHA256SUMS.txt";
/// Its detached Ed25519 signature, hex.
pub const SIG_NAME: &str = "SHA256SUMS.txt.sig";
/// How often the automatic check asks, in seconds (once a day).
pub const CHECK_INTERVAL_SECS: u64 = 24 * 60 * 60;
/// The release key file, as built in: comment lines (`#`) and one line of 64
/// hex digits, or `none` while no key has been made.
pub const RELEASE_KEY: &str = include_str!("../../../config/release-key.pub");

/// What can go wrong with an update.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum UpdateError {
    /// The release list was not the JSON GitHub sends.
    #[error("the release list could not be read: {0}")]
    BadList(String),
    /// This build's version is not a release version.
    #[error("this build ({0}) is not a release, so it is not updated")]
    NotARelease(String),
    /// The newest release lacks a file the update needs.
    #[error("release {tag} has no {missing}")]
    Incomplete {
        /// The release tag.
        tag: String,
        /// The file it lacks.
        missing: String,
    },
    /// This build carries no release key.
    #[error("this build has no release key, so it cannot check an update")]
    NoKey,
    /// A key file or key text is malformed.
    #[error("the release key is malformed: {0}")]
    BadKey(String),
    /// The signature does not match the checksum list.
    #[error("the checksum list's signature is not valid: the update was refused")]
    BadSignature,
    /// The checksum list is malformed.
    #[error("the checksum list is malformed: {0}")]
    BadSums(String),
    /// The checksum list does not name the file.
    #[error("the checksum list does not name {0}")]
    NotListed(String),
    /// The downloaded file's hash differs from the list.
    #[error("{0} does not match its checksum: the download was refused")]
    HashMismatch(String),
    /// A file could not be read or written.
    #[error("{0}")]
    Io(String),
}

impl From<std::io::Error> for UpdateError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e.to_string())
    }
}

/// The platform an update is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    /// The Inno Setup installer, `Cotoroid-<v>-Setup.exe`.
    Windows,
    /// The portable folder, `Cotoroid-<v>-linux-x86_64.tar.gz`.
    Linux,
}

impl Platform {
    /// The platform this program was built for, if it is updated at all.
    #[must_use]
    pub const fn current() -> Option<Self> {
        if cfg!(windows) {
            Some(Self::Windows)
        } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
            Some(Self::Linux)
        } else {
            None
        }
    }

    /// The package file name of `version` for this platform.
    #[must_use]
    pub fn package_name(self, version: &str) -> String {
        match self {
            Self::Windows => format!("Cotoroid-{version}-Setup.exe"),
            Self::Linux => format!("Cotoroid-{version}-linux-x86_64.tar.gz"),
        }
    }
}

/// One file of a release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asset {
    /// Its file name.
    pub name: String,
    /// Where it is downloaded from.
    pub url: String,
    /// Its size in bytes, as GitHub reports it.
    pub size: u64,
}

/// One published release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    /// The tag, `v<version>`.
    pub tag: String,
    /// The version the tag names.
    pub version: Version,
    /// Marked as a pre-release on GitHub (or a pre-release version).
    pub prerelease: bool,
    /// The release notes, as written.
    pub notes: String,
    /// The release's web page.
    pub page_url: String,
    /// Its files.
    pub assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
}

#[derive(Deserialize)]
struct GhRelease {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

/// The releases in a GitHub `releases` list (`GET /repos/{repo}/releases`).
/// Drafts and tags that are not `v<semver>` are left out.
///
/// # Errors
/// [`UpdateError::BadList`] when the text is not such a list.
pub fn parse_releases(json: &str) -> Result<Vec<Release>, UpdateError> {
    let list: Vec<GhRelease> =
        serde_json::from_str(json).map_err(|e| UpdateError::BadList(e.to_string()))?;
    Ok(list
        .into_iter()
        .filter(|r| !r.draft)
        .filter_map(|r| {
            let version = r
                .tag_name
                .strip_prefix('v')
                .and_then(|v| Version::parse(v).ok())?;
            Some(Release {
                prerelease: r.prerelease || !version.pre.is_empty(),
                version,
                tag: r.tag_name,
                notes: r.body.unwrap_or_default(),
                page_url: r.html_url,
                assets: r
                    .assets
                    .into_iter()
                    .map(|a| Asset {
                        name: a.name,
                        url: a.browser_download_url,
                        size: a.size,
                    })
                    .collect(),
            })
        })
        .collect())
}

/// A newer release and the three files this platform needs from it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offer {
    /// Its version, as the tag names it without the `v`.
    pub version: String,
    /// Its tag.
    pub tag: String,
    /// Whether it is a pre-release.
    pub prerelease: bool,
    /// The release notes.
    pub notes: String,
    /// The release page.
    pub page_url: String,
    /// The installer or the portable package.
    pub package: Asset,
    /// `SHA256SUMS.txt`.
    pub sums: Asset,
    /// `SHA256SUMS.txt.sig`.
    pub signature: Asset,
}

/// The answer to "is there an update?".
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// Nothing newer is published (for the channel asked).
    UpToDate,
    /// This release is newer.
    Offer(Box<Offer>),
}

/// Whether `current` is a version this program updates from: a plain semver
/// (`0.9.0`, `1.0.0-rc1`), not a development build (`dev`, `0.9.0-dev`).
#[must_use]
pub fn is_release_version(current: &str) -> bool {
    Version::parse(current).is_ok_and(|v| v.pre.as_str() != "dev" && v.build.is_empty())
}

/// The newest release above `current` for `platform`: pre-releases only with
/// `include_prereleases`. The newest one wins even when it lacks a file
/// (that is an error, not a quiet step back to an older release).
///
/// # Errors
/// [`UpdateError::NotARelease`] when `current` is not a release version;
/// [`UpdateError::Incomplete`] when the newest release lacks a file.
pub fn decide(
    releases: &[Release],
    current: &str,
    platform: Platform,
    include_prereleases: bool,
) -> Result<Decision, UpdateError> {
    if !is_release_version(current) {
        return Err(UpdateError::NotARelease(current.to_owned()));
    }
    let here = Version::parse(current).map_err(|_| UpdateError::NotARelease(current.into()))?;
    let Some(best) = releases
        .iter()
        .filter(|r| include_prereleases || !r.prerelease)
        .filter(|r| r.version > here)
        .max_by(|a, b| a.version.cmp(&b.version))
    else {
        return Ok(Decision::UpToDate);
    };
    let version = best.version.to_string();
    let find = |name: &str| {
        best.assets
            .iter()
            .find(|a| a.name == name)
            .cloned()
            .ok_or_else(|| UpdateError::Incomplete {
                tag: best.tag.clone(),
                missing: name.to_owned(),
            })
    };
    Ok(Decision::Offer(Box::new(Offer {
        package: find(&platform.package_name(&version))?,
        sums: find(SUMS_NAME)?,
        signature: find(SIG_NAME)?,
        version,
        tag: best.tag.clone(),
        prerelease: best.prerelease,
        notes: best.notes.clone(),
        page_url: best.page_url.clone(),
    })))
}

fn hex_bytes<const N: usize>(text: &str) -> Option<[u8; N]> {
    let t = text.trim();
    if t.len() != N * 2 || !t.is_ascii() {
        return None;
    }
    let mut out = [0u8; N];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&t[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

fn hex(bytes: &[u8]) -> String {
    use fmt::Write as _;
    bytes.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// The public key releases are checked against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseKey([u8; 32]);

impl ReleaseKey {
    /// From a key file: `#` comment lines and blank lines are skipped, the
    /// first other line is 64 hex digits, or `none` (no key).
    ///
    /// # Errors
    /// [`UpdateError::NoKey`] for `none` or no key line,
    /// [`UpdateError::BadKey`] for a line that is not a valid key.
    pub fn from_file_text(text: &str) -> Result<Self, UpdateError> {
        let line = text
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty() && !l.starts_with('#'))
            .ok_or(UpdateError::NoKey)?;
        if line.eq_ignore_ascii_case("none") {
            return Err(UpdateError::NoKey);
        }
        let bytes = hex_bytes::<32>(line)
            .ok_or_else(|| UpdateError::BadKey("expected 64 hex digits".into()))?;
        PublicKey::from_slice(&bytes)
            .map(|_| Self(bytes))
            .map_err(|e| UpdateError::BadKey(e.to_string()))
    }

    /// The key built into this program ([`RELEASE_KEY`]).
    ///
    /// # Errors
    /// As [`ReleaseKey::from_file_text`].
    pub fn built_in() -> Result<Self, UpdateError> {
        Self::from_file_text(RELEASE_KEY)
    }

    /// The key as 64 hex digits.
    #[must_use]
    pub fn to_hex(&self) -> String {
        hex(&self.0)
    }
}

/// A new signing key pair from 32 random bytes: (secret hex, public hex).
/// The caller supplies the randomness (the CLI uses the operating system's).
#[must_use]
pub fn key_pair(seed: [u8; 32]) -> (String, String) {
    let pair = KeyPair::from_seed(Seed::new(seed));
    (hex(&seed), hex(&pair.pk[..]))
}

/// The signature file text for `sums` under the secret key `secret_hex`.
///
/// # Errors
/// [`UpdateError::BadKey`] when the secret is not 64 hex digits.
pub fn sign(sums: &[u8], secret_hex: &str) -> Result<String, UpdateError> {
    let line = secret_hex
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with('#'))
        .unwrap_or("");
    let seed = hex_bytes::<32>(line)
        .ok_or_else(|| UpdateError::BadKey("the secret key is not 64 hex digits".into()))?;
    let pair = KeyPair::from_seed(Seed::new(seed));
    Ok(format!("{}\n", hex(&pair.sk.sign(sums, None)[..])))
}

/// A checked checksum list: file name and lowercase SHA-256 hex.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sums(Vec<(String, String)>);

impl Sums {
    /// The hash listed for `name`.
    #[must_use]
    pub fn digest_for(&self, name: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, h)| h.as_str())
    }
}

fn parse_sums(text: &str) -> Result<Sums, UpdateError> {
    let mut out = Vec::new();
    for line in text.lines().map(str::trim_end).filter(|l| !l.is_empty()) {
        let (hash, rest) = line
            .split_once(' ')
            .ok_or_else(|| UpdateError::BadSums(format!("line without a name: {line}")))?;
        let name = rest.trim_start().trim_start_matches('*');
        if hex_bytes::<32>(hash).is_none() || name.is_empty() || name.contains(['/', '\\']) {
            return Err(UpdateError::BadSums(format!("bad line: {line}")));
        }
        out.push((name.to_owned(), hash.to_ascii_lowercase()));
    }
    if out.is_empty() {
        return Err(UpdateError::BadSums("it is empty".into()));
    }
    Ok(Sums(out))
}

/// The checksum list `sums`, once its signature `sig` (the `.sig` file's
/// text) is checked against `key`.
///
/// # Errors
/// [`UpdateError::BadSignature`] when the signature is malformed or does not
/// match; [`UpdateError::BadSums`] when the signed list is malformed.
pub fn verify_sums(sums: &[u8], sig: &[u8], key: &ReleaseKey) -> Result<Sums, UpdateError> {
    let sig_text = std::str::from_utf8(sig).map_err(|_| UpdateError::BadSignature)?;
    let bytes = hex_bytes::<64>(sig_text).ok_or(UpdateError::BadSignature)?;
    PublicKey::new(key.0)
        .verify(sums, &Signature::new(bytes))
        .map_err(|_| UpdateError::BadSignature)?;
    let text = std::str::from_utf8(sums).map_err(|_| UpdateError::BadSums("not text".into()))?;
    parse_sums(text)
}

/// Checks the downloaded `file` against the entry `name` of `sums`.
///
/// # Errors
/// [`UpdateError::NotListed`], [`UpdateError::HashMismatch`] or
/// [`UpdateError::Io`].
pub fn check_file(file: &Path, name: &str, sums: &Sums) -> Result<(), UpdateError> {
    let want = sums
        .digest_for(name)
        .ok_or_else(|| UpdateError::NotListed(name.to_owned()))?;
    let got = sha256_file(file)
        .ok_or_else(|| UpdateError::Io(format!("{} could not be read", file.display())))?;
    if got.eq_ignore_ascii_case(want) {
        Ok(())
    } else {
        Err(UpdateError::HashMismatch(name.to_owned()))
    }
}

/// The checks of one download in one call: the signature over the list, then
/// the package's hash.
///
/// # Errors
/// As [`verify_sums`] and [`check_file`].
pub fn verify_download(
    package: &Path,
    package_name: &str,
    sums_file: &Path,
    sig_file: &Path,
    key: &ReleaseKey,
) -> Result<(), UpdateError> {
    let sums = verify_sums(&fs::read(sums_file)?, &fs::read(sig_file)?, key)?;
    check_file(package, package_name, &sums)
}

/// What the updater remembers between launches (`<data_root>/updates/state.json`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateState {
    /// When the release list was last asked for, in Unix seconds (0 = never).
    #[serde(default)]
    pub last_check: u64,
    /// The `ETag` GitHub sent with the list, for a conditional request.
    #[serde(default)]
    pub etag: String,
    /// The last check's or download's problem ("" when it went through).
    #[serde(default)]
    pub last_error: String,
    /// A verified package waiting to be installed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ready: Option<Ready>,
}

/// A downloaded, verified update.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ready {
    /// Its version.
    pub version: String,
    /// The package file.
    pub file: PathBuf,
    /// The release notes.
    #[serde(default)]
    pub notes: String,
    /// The release page.
    #[serde(default)]
    pub page_url: String,
}

impl UpdateState {
    /// The state file in `dir` (missing or unreadable: a fresh state; a check
    /// then simply runs again).
    #[must_use]
    pub fn load(dir: &Path) -> Self {
        fs::read_to_string(dir.join("state.json"))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    /// Writes the state file into `dir`.
    ///
    /// # Errors
    /// [`UpdateError::Io`] when the folder or file cannot be written.
    pub fn save(&self, dir: &Path) -> Result<(), UpdateError> {
        fs::create_dir_all(dir)?;
        let text =
            serde_json::to_string_pretty(self).map_err(|e| UpdateError::Io(e.to_string()))?;
        let tmp = dir.join("state.json.tmp");
        fs::write(&tmp, text)?;
        fs::rename(&tmp, dir.join("state.json"))?;
        Ok(())
    }

    /// Whether an automatic check is due at `now` (Unix seconds).
    #[must_use]
    pub fn check_due(&self, now: u64) -> bool {
        self.last_check == 0
            || now < self.last_check
            || now - self.last_check >= CHECK_INTERVAL_SECS
    }

    /// The waiting update, if it is still newer than `current` and its file
    /// is still there. An installed or vanished one is forgotten.
    pub fn ready_for(&mut self, current: &str) -> Option<&Ready> {
        let keep = self.ready.as_ref().is_some_and(|r| {
            r.file.is_file()
                && match (Version::parse(&r.version), Version::parse(current)) {
                    (Ok(a), Ok(b)) => a > b,
                    _ => false,
                }
        });
        if !keep {
            self.ready = None;
        }
        self.ready.as_ref()
    }
}

/// Deletes the files in the updates folder `dir` that are not the waiting
/// package or the state file (older downloads, partial ones).
pub fn tidy(dir: &Path, state: &UpdateState) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let keep = state.ready.as_ref().map(|r| r.file.clone());
    for e in entries.flatten() {
        let p = e.path();
        let name = e.file_name();
        if name == "state.json" || keep.as_deref() == Some(p.as_path()) || !p.is_file() {
            continue;
        }
        let _ = fs::remove_file(&p);
    }
}

/// The Windows installer's arguments for an update from the game: a silent
/// install of the same folder and choices that waits for process `pid` (the
/// game) to exit and starts the game again when done (`tooling/installer`).
#[must_use]
pub fn installer_args(pid: u32) -> Vec<String> {
    vec![
        "/SILENT".into(),
        "/SUPPRESSMSGBOXES".into(),
        "/NORESTART".into(),
        format!("/WAITPID={pid}"),
    ]
}

/// Linux: unpacks the portable package `tarball` beside the folder
/// `install_dir` and swaps it in. The old folder is renamed
/// `<install_dir>.old` (removed by [`linux_cleanup`] on the next start); the
/// running program keeps its open files. Uses the system `tar`.
///
/// # Errors
/// [`UpdateError::Io`] when unpacking or a rename fails; the old folder is
/// put back when the second rename fails.
pub fn linux_swap(tarball: &Path, install_dir: &Path, version: &str) -> Result<(), UpdateError> {
    let parent = install_dir
        .parent()
        .ok_or_else(|| UpdateError::Io("the install folder has no parent".into()))?;
    let name = install_dir
        .file_name()
        .ok_or_else(|| UpdateError::Io("the install folder has no name".into()))?
        .to_string_lossy()
        .into_owned();
    let staging = parent.join(format!(".{name}.update"));
    if staging.exists() {
        fs::remove_dir_all(&staging)?;
    }
    fs::create_dir_all(&staging)?;
    let status = std::process::Command::new("tar")
        .arg("-xzf")
        .arg(tarball)
        .arg("-C")
        .arg(&staging)
        .status()?;
    if !status.success() {
        let _ = fs::remove_dir_all(&staging);
        return Err(UpdateError::Io(format!("tar failed ({status})")));
    }
    let top = staging.join(format!("Cotoroid-{version}-linux-x86_64"));
    if !top.is_dir() {
        let _ = fs::remove_dir_all(&staging);
        return Err(UpdateError::Io(
            "the package does not hold the expected folder".into(),
        ));
    }
    let old = parent.join(format!("{name}.old"));
    if old.exists() {
        fs::remove_dir_all(&old)?;
    }
    fs::rename(install_dir, &old)?;
    if let Err(e) = fs::rename(&top, install_dir) {
        let _ = fs::rename(&old, install_dir);
        let _ = fs::remove_dir_all(&staging);
        return Err(e.into());
    }
    let _ = fs::remove_dir_all(&staging);
    Ok(())
}

/// Linux: removes the folder an earlier [`linux_swap`] set aside.
pub fn linux_cleanup(install_dir: &Path) {
    if let (Some(parent), Some(name)) = (install_dir.parent(), install_dir.file_name()) {
        let old = parent.join(format!("{}.old", name.to_string_lossy()));
        if old.is_dir() {
            let _ = fs::remove_dir_all(old);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asset(name: &str) -> serde_json::Value {
        serde_json::json!({"name": name, "browser_download_url": format!("https://example.invalid/{name}"), "size": 10})
    }

    fn release(tag: &str, pre: bool, names: &[&str]) -> serde_json::Value {
        serde_json::json!({
            "tag_name": tag, "draft": false, "prerelease": pre, "body": "notes",
            "html_url": format!("https://example.invalid/{tag}"),
            "assets": names.iter().map(|n| asset(n)).collect::<Vec<_>>(),
        })
    }

    fn full(v: &str, pre: bool) -> serde_json::Value {
        release(
            &format!("v{v}"),
            pre,
            &[
                &format!("Cotoroid-{v}-Setup.exe"),
                &format!("Cotoroid-{v}-linux-x86_64.tar.gz"),
                SUMS_NAME,
                SIG_NAME,
            ],
        )
    }

    fn list(items: Vec<serde_json::Value>) -> Vec<Release> {
        parse_releases(&serde_json::Value::Array(items).to_string()).unwrap()
    }

    #[test]
    fn the_newest_newer_release_is_offered_with_its_platform_files() {
        let rs = list(vec![
            full("0.9.0", false),
            full("0.11.0", false),
            full("0.10.2", false),
        ]);
        let Decision::Offer(o) = decide(&rs, "0.9.0", Platform::Windows, false).unwrap() else {
            panic!("expected an offer")
        };
        assert_eq!(o.version, "0.11.0");
        assert_eq!(o.package.name, "Cotoroid-0.11.0-Setup.exe");
        assert_eq!(o.sums.name, SUMS_NAME);
        let Decision::Offer(o) = decide(&rs, "0.9.0", Platform::Linux, false).unwrap() else {
            panic!("expected an offer")
        };
        assert_eq!(o.package.name, "Cotoroid-0.11.0-linux-x86_64.tar.gz");
    }

    #[test]
    fn versions_compare_as_semver_not_as_text() {
        let rs = list(vec![full("0.10.0", false)]);
        assert!(matches!(
            decide(&rs, "0.9.0", Platform::Windows, false),
            Ok(Decision::Offer(_))
        ));
        assert_eq!(
            decide(&rs, "0.10.0", Platform::Windows, false),
            Ok(Decision::UpToDate)
        );
        assert_eq!(
            decide(&rs, "0.11.0", Platform::Windows, false),
            Ok(Decision::UpToDate)
        );
    }

    #[test]
    fn pre_releases_are_offered_only_when_asked_for() {
        let rs = list(vec![full("1.0.0-rc1", true), full("0.10.0", false)]);
        let Decision::Offer(o) = decide(&rs, "0.9.0", Platform::Windows, false).unwrap() else {
            panic!()
        };
        assert_eq!(o.version, "0.10.0");
        let Decision::Offer(o) = decide(&rs, "0.9.0", Platform::Windows, true).unwrap() else {
            panic!()
        };
        assert_eq!(o.version, "1.0.0-rc1");
        assert!(o.prerelease);
    }

    #[test]
    fn a_pre_release_version_counts_as_one_even_unmarked() {
        let rs = list(vec![full("1.0.0-rc1", false)]);
        assert_eq!(
            decide(&rs, "0.9.0", Platform::Windows, false),
            Ok(Decision::UpToDate)
        );
    }

    #[test]
    fn drafts_and_odd_tags_are_left_out() {
        let mut draft = full("2.0.0", false);
        draft["draft"] = serde_json::json!(true);
        let rs = list(vec![
            draft,
            release("nightly", false, &[]),
            full("0.9.1", false),
        ]);
        assert_eq!(rs.len(), 1);
        assert_eq!(rs[0].tag, "v0.9.1");
    }

    #[test]
    fn a_newest_release_without_its_files_is_an_error_not_a_step_back() {
        let rs = list(vec![
            release("v0.11.0", false, &["Cotoroid-0.11.0-Setup.exe", SUMS_NAME]),
            full("0.10.0", false),
        ]);
        assert_eq!(
            decide(&rs, "0.9.0", Platform::Windows, false),
            Err(UpdateError::Incomplete {
                tag: "v0.11.0".into(),
                missing: SIG_NAME.into()
            })
        );
    }

    #[test]
    fn a_development_build_is_never_updated() {
        let rs = list(vec![full("0.10.0", false)]);
        for v in ["dev", "0.9.0-dev", "", "0.9"] {
            assert!(matches!(
                decide(&rs, v, Platform::Windows, false),
                Err(UpdateError::NotARelease(_))
            ));
        }
        assert!(is_release_version("0.9.0"));
        assert!(is_release_version("1.0.0-rc1"));
    }

    #[test]
    fn a_malformed_list_is_refused() {
        assert!(matches!(parse_releases("{}"), Err(UpdateError::BadList(_))));
        assert!(matches!(
            parse_releases("not json"),
            Err(UpdateError::BadList(_))
        ));
    }

    fn keys() -> (String, ReleaseKey) {
        let (secret, public) = key_pair([7u8; 32]);
        (
            secret,
            ReleaseKey::from_file_text(&format!("# test\n{public}\n")).unwrap(),
        )
    }

    fn sums_text(entries: &[(&str, &[u8])]) -> String {
        use sha2::{Digest, Sha256};
        entries
            .iter()
            .map(|(n, b)| format!("{}  {n}\n", hex(&Sha256::digest(b))))
            .collect()
    }

    #[test]
    fn a_signed_list_verifies_and_names_its_files() {
        let (secret, key) = keys();
        let sums = sums_text(&[("a.exe", b"one"), ("b.zip", b"two")]);
        let sig = sign(sums.as_bytes(), &secret).unwrap();
        let checked = verify_sums(sums.as_bytes(), sig.as_bytes(), &key).unwrap();
        assert!(checked.digest_for("a.exe").is_some());
        assert!(checked.digest_for("c.exe").is_none());
    }

    #[test]
    fn a_changed_list_or_another_key_fails_the_signature() {
        let (secret, key) = keys();
        let sums = sums_text(&[("a.exe", b"one")]);
        let sig = sign(sums.as_bytes(), &secret).unwrap();
        let tampered = sums_text(&[("a.exe", b"evil")]);
        assert_eq!(
            verify_sums(tampered.as_bytes(), sig.as_bytes(), &key),
            Err(UpdateError::BadSignature)
        );
        let (_, other) = key_pair([9u8; 32]);
        let other = ReleaseKey::from_file_text(&other).unwrap();
        assert_eq!(
            verify_sums(sums.as_bytes(), sig.as_bytes(), &other),
            Err(UpdateError::BadSignature)
        );
        assert_eq!(
            verify_sums(sums.as_bytes(), b"zz", &key),
            Err(UpdateError::BadSignature)
        );
    }

    #[test]
    fn a_download_is_checked_against_its_listed_hash() {
        let dir = tempfile::tempdir().unwrap();
        let (secret, key) = keys();
        let pkg = dir.path().join("Cotoroid-1.0.0-Setup.exe");
        fs::write(&pkg, b"installer").unwrap();
        let sums = sums_text(&[("Cotoroid-1.0.0-Setup.exe", b"installer")]);
        let sums_file = dir.path().join(SUMS_NAME);
        let sig_file = dir.path().join(SIG_NAME);
        fs::write(&sums_file, &sums).unwrap();
        fs::write(&sig_file, sign(sums.as_bytes(), &secret).unwrap()).unwrap();
        verify_download(
            &pkg,
            "Cotoroid-1.0.0-Setup.exe",
            &sums_file,
            &sig_file,
            &key,
        )
        .unwrap();
        fs::write(&pkg, b"installer!").unwrap();
        assert_eq!(
            verify_download(
                &pkg,
                "Cotoroid-1.0.0-Setup.exe",
                &sums_file,
                &sig_file,
                &key
            ),
            Err(UpdateError::HashMismatch("Cotoroid-1.0.0-Setup.exe".into()))
        );
        assert_eq!(
            verify_download(&pkg, "other.exe", &sums_file, &sig_file, &key),
            Err(UpdateError::NotListed("other.exe".into()))
        );
    }

    #[test]
    fn a_key_file_without_a_key_says_so() {
        assert_eq!(
            ReleaseKey::from_file_text("# none yet\nnone\n"),
            Err(UpdateError::NoKey)
        );
        assert_eq!(ReleaseKey::from_file_text(""), Err(UpdateError::NoKey));
        assert!(matches!(
            ReleaseKey::from_file_text("abcd"),
            Err(UpdateError::BadKey(_))
        ));
    }

    #[test]
    fn the_built_in_key_file_parses_or_says_there_is_no_key() {
        match ReleaseKey::built_in() {
            Ok(_) | Err(UpdateError::NoKey) => {}
            Err(e) => panic!("config/release-key.pub is malformed: {e}"),
        }
    }

    #[test]
    fn a_malformed_checksum_line_is_refused() {
        assert!(parse_sums("").is_err());
        assert!(parse_sums("abc  file").is_err());
        let h = "0".repeat(64);
        assert!(parse_sums(&format!("{h}  ../evil")).is_err());
        assert_eq!(
            parse_sums(&format!("{h} *file.exe\n"))
                .unwrap()
                .digest_for("file.exe"),
            Some(h.as_str())
        );
    }

    #[test]
    fn the_check_runs_once_a_day() {
        let mut s = UpdateState::default();
        assert!(s.check_due(1_000));
        s.last_check = 1_000;
        assert!(!s.check_due(1_000 + CHECK_INTERVAL_SECS - 1));
        assert!(s.check_due(1_000 + CHECK_INTERVAL_SECS));
        // A clock set back does not stop checks for good.
        assert!(s.check_due(10));
    }

    #[test]
    fn the_state_round_trips_and_forgets_an_installed_update() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("Cotoroid-1.0.0-Setup.exe");
        fs::write(&file, b"x").unwrap();
        let s = UpdateState {
            last_check: 5,
            etag: "\"abc\"".into(),
            last_error: String::new(),
            ready: Some(Ready {
                version: "1.0.0".into(),
                file: file.clone(),
                notes: String::new(),
                page_url: String::new(),
            }),
        };
        s.save(dir.path()).unwrap();
        let mut back = UpdateState::load(dir.path());
        assert_eq!(back, s);
        assert!(back.ready_for("0.9.0").is_some());
        assert!(back.ready_for("1.0.0").is_none());
        assert!(back.ready.is_none());
    }

    #[test]
    fn tidy_keeps_only_the_waiting_package_and_the_state() {
        let dir = tempfile::tempdir().unwrap();
        let keep = dir.path().join("Cotoroid-1.0.0-Setup.exe");
        let old = dir.path().join("Cotoroid-0.9.5-Setup.exe");
        fs::write(&keep, b"x").unwrap();
        fs::write(&old, b"x").unwrap();
        let s = UpdateState {
            ready: Some(Ready {
                version: "1.0.0".into(),
                file: keep.clone(),
                notes: String::new(),
                page_url: String::new(),
            }),
            ..UpdateState::default()
        };
        s.save(dir.path()).unwrap();
        tidy(dir.path(), &s);
        assert!(keep.is_file());
        assert!(!old.exists());
        assert!(dir.path().join("state.json").is_file());
    }

    #[test]
    fn the_installer_waits_for_the_game_and_runs_silently() {
        let a = installer_args(4242);
        assert!(a.contains(&"/SILENT".to_owned()));
        assert!(a.contains(&"/WAITPID=4242".to_owned()));
    }

    #[cfg(unix)]
    #[test]
    fn linux_swap_puts_the_new_folder_in_place_and_keeps_the_old_until_cleanup() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        let top = src.join("Cotoroid-1.0.0-linux-x86_64");
        fs::create_dir_all(&top).unwrap();
        fs::write(top.join("cotoroid"), b"new").unwrap();
        let tarball = dir.path().join("pkg.tar.gz");
        let ok = std::process::Command::new("tar")
            .arg("-czf")
            .arg(&tarball)
            .arg("-C")
            .arg(&src)
            .arg("Cotoroid-1.0.0-linux-x86_64")
            .status()
            .unwrap();
        assert!(ok.success());
        let install = dir.path().join("Cotoroid-0.9.0-linux-x86_64");
        fs::create_dir_all(&install).unwrap();
        fs::write(install.join("cotoroid"), b"old").unwrap();
        linux_swap(&tarball, &install, "1.0.0").unwrap();
        assert_eq!(fs::read(install.join("cotoroid")).unwrap(), b"new");
        let old = dir.path().join("Cotoroid-0.9.0-linux-x86_64.old");
        assert_eq!(fs::read(old.join("cotoroid")).unwrap(), b"old");
        linux_cleanup(&install);
        assert!(!old.exists());
        // A package without the expected folder changes nothing.
        assert!(linux_swap(&tarball, &install, "2.0.0").is_err());
        assert_eq!(fs::read(install.join("cotoroid")).unwrap(), b"new");
    }

    proptest::proptest! {
        #[test]
        fn parsing_any_text_never_panics(s in ".{0,400}") {
            let _ = parse_releases(&s);
            let _ = parse_sums(&s);
            let _ = ReleaseKey::from_file_text(&s);
        }
    }
}
