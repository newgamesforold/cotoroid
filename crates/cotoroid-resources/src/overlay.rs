// SPDX-License-Identifier: GPL-3.0-or-later

//! The overlay of the `k1-modded` content profile (ADR-0054 decisions 7, 8 and
//! 11; the overlay amendment of ADR-0007).
//!
//! `cotoroid mods apply` (crate `cotoroid-mods`) replays the enabled mods
//! onto a virtual copy of the vanilla install and writes the result here:
//!
//! ```text
//! <cache_root>/mods/
//!   resolved/
//!     APPLIED                one line: the fingerprint of the applied set
//!     <fingerprint id>/
//!       index.json           the overlay (OverlayIndex), sorted JSON
//!   blobs/<xx>/<sha256>      content-addressed new bytes
//! ```
//!
//! * **The schema** ([`OverlayIndex`], version [`INDEX_VERSION`]) maps a
//!   game-folder path (lowercase, `/`, see [`normalize_game_path`]) to a
//!   [`Node`]: a whole file, a capsule held as an entry list, or a deletion
//!   (a dropped shadow). Bytes are a [`Content`]: a byte range of a base
//!   install file, of a file outside the install (the extraction cache), or
//!   of a blob. `cotoroid-mods` writes this very type; this crate does not
//!   depend on it.
//! * **The applied set.** The `k1-modded` profile reads the set named by
//!   `APPLIED`, never the mod list (ADR-0054 decision 11), so editing the
//!   list without applying changes nothing.
//! * **Untrusted input.** The index is a file on disk: it is size-capped and
//!   validated on load ([`OverlayIndex::parse`]), and nothing here panics on
//!   it.
//! * **Lazy reads.** [`Overlay::read_content`] opens the file the range lives
//!   in and reads only that range; no archive is loaded whole.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use cotoroid_formats::erf::{Erf, ErfKind};
use cotoroid_formats::resref::ResRef16;
use cotoroid_formats::rim::Rim;
use serde::{Deserialize, Serialize};

use crate::error::{Diagnostic, DiagnosticCode, ResourceError};
use crate::opener::find_path_ci;
use crate::provider::{
    EntryIndex, ProviderId, ProviderKind, ResourceKey, ResourceProvider, Result,
};
use crate::resref::ResRef;
use crate::restype::ResourceType;

/// Version of the index file format. A reader refuses any other version.
pub const INDEX_VERSION: u32 = 1;

/// The file naming the applied set, in `<cache_root>/mods/resolved/`.
pub const APPLIED_FILE: &str = "APPLIED";

/// Largest `index.json` read (the owner's full set is a few MB).
pub const MAX_INDEX_BYTES: u64 = 256 << 20;

/// Largest number of paths, and of capsule entries, an index may hold.
pub const MAX_INDEX_ITEMS: usize = 4_000_000;

/// Extensions of capsule files.
pub const CAPSULE_EXTENSIONS: [&str; 4] = ["mod", "erf", "rim", "sav"];

/// Normalises a game-folder path: `\` and `/` separators, parts trimmed,
/// empty and `.` parts dropped, lowercase. `None` for an empty path, `..`,
/// a drive letter (`:`) or NUL.
#[must_use]
pub fn normalize_game_path(path: &str) -> Option<String> {
    let mut parts = Vec::new();
    for part in path.split(['\\', '/']) {
        let part = part.trim();
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." || part.contains(':') || part.contains('\0') {
            return None;
        }
        parts.push(part.to_lowercase());
    }
    if parts.is_empty() {
        return None;
    }
    Some(parts.join("/"))
}

/// True when the path names a capsule (by extension).
#[must_use]
pub fn is_capsule_path(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    let ext = name.rsplit_once('.').map_or("", |(_, e)| e);
    CAPSULE_EXTENSIONS
        .iter()
        .any(|c| c.eq_ignore_ascii_case(ext))
}

/// `<cache_root>/mods/resolved`.
#[must_use]
pub fn resolved_dir(cache_root: &Path) -> PathBuf {
    cache_root.join("mods").join("resolved")
}

/// `<cache_root>/mods/resolved/APPLIED`.
#[must_use]
pub fn applied_path(cache_root: &Path) -> PathBuf {
    resolved_dir(cache_root).join(APPLIED_FILE)
}

/// `<cache_root>/mods/blobs`.
#[must_use]
pub fn blobs_dir(cache_root: &Path) -> PathBuf {
    cache_root.join("mods").join("blobs")
}

/// The folder name of a fingerprint: its first 16 characters.
#[must_use]
pub fn fingerprint_id(fingerprint: &str) -> &str {
    fingerprint.get(..16).unwrap_or(fingerprint)
}

/// `<cache_root>/mods/resolved/<fingerprint id>`.
#[must_use]
pub fn index_dir(cache_root: &Path, fingerprint: &str) -> PathBuf {
    resolved_dir(cache_root).join(fingerprint_id(fingerprint))
}

/// The file of a blob: `<blobs>/<first two hex digits>/<sha256>`.
#[must_use]
pub fn blob_path(blobs: &Path, sha256: &str) -> PathBuf {
    let prefix = sha256.get(..2).unwrap_or("xx");
    blobs.join(prefix).join(sha256)
}

fn is_sha256(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn mod_set_error(text: impl Into<String>) -> ResourceError {
    ResourceError::ModSet(text.into())
}

/// Reads `APPLIED`: `Ok(None)` when no set has been applied.
///
/// # Errors
///
/// An unreadable file, or one that does not hold one lowercase SHA-256.
pub fn read_applied(cache_root: &Path) -> Result<Option<String>> {
    let path = applied_path(cache_root);
    let file = match fs::File::open(&path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(ResourceError::io(path.display().to_string(), e)),
    };
    let mut text = String::new();
    file.take(1024)
        .read_to_string(&mut text)
        .map_err(|e| ResourceError::io(path.display().to_string(), e))?;
    let fp = text.trim();
    if !is_sha256(fp) {
        return Err(mod_set_error(format!(
            "{} does not hold a mod-set fingerprint: run `cotoroid mods apply`",
            path.display()
        )));
    }
    Ok(Some(fp.to_owned()))
}

/// Writes `APPLIED` atomically (a `.partial` file renamed over it).
///
/// # Errors
///
/// A fingerprint that is not a lowercase or I/O.
pub fn write_applied(cache_root: &Path, fingerprint: &str) -> Result<PathBuf> {
    if !is_sha256(fingerprint) {
        return Err(mod_set_error(format!(
            "`{fingerprint}` is not a mod-set fingerprint"
        )));
    }
    let dir = resolved_dir(cache_root);
    fs::create_dir_all(&dir).map_err(|e| ResourceError::io(dir.display().to_string(), e))?;
    let path = applied_path(cache_root);
    let tmp = dir.join(format!("{APPLIED_FILE}.partial"));
    fs::write(&tmp, format!("{fingerprint}\n"))
        .map_err(|e| ResourceError::io(tmp.display().to_string(), e))?;
    fs::rename(&tmp, &path).map_err(|e| ResourceError::io(path.display().to_string(), e))?;
    Ok(path)
}

/// Where content bytes live.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Source {
    /// A file of the base install (normalised game path).
    Base {
        /// The game path.
        path: String,
    },
    /// A file outside the install: the extraction cache or a mods folder.
    External {
        /// The absolute path.
        path: String,
    },
    /// A content-addressed blob.
    Blob {
        /// Its SHA-256.
        sha256: String,
    },
}

/// A byte range of a [`Source`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Content {
    /// Where the bytes are.
    pub source: Source,
    /// First byte.
    pub offset: u64,
    /// Length in bytes.
    pub len: u64,
    /// Of the range, when known (always for blobs and mod files).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
}

/// The kind of a capsule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CapsuleKind {
    /// `ERF `.
    Erf,
    /// `MOD `.
    Mod,
    /// `SAV `.
    Sav,
    /// `HAK `.
    Hak,
    /// `RIM `.
    Rim,
}

impl CapsuleKind {
    /// The kind of an ERF-family signature.
    #[must_use]
    pub fn of_erf(kind: ErfKind) -> Self {
        match kind {
            ErfKind::Mod => Self::Mod,
            ErfKind::Sav => Self::Sav,
            ErfKind::Hak => Self::Hak,
            _ => Self::Erf,
        }
    }
}

/// One entry of a capsule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapsuleEntry {
    /// Lowercase resref.
    pub resref: String,
    /// Resource type id.
    pub res_type: u16,
    /// Its bytes.
    pub content: Content,
}

/// A capsule held as an entry list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapsuleNode {
    /// The signature.
    pub kind: CapsuleKind,
    /// ERF build year (0 for RIM).
    #[serde(default)]
    pub build_year: u32,
    /// ERF build day.
    #[serde(default)]
    pub build_day: u32,
    /// ERF description StrRef (`0xFFFFFFFF` = none).
    #[serde(default = "no_strref")]
    pub description_strref: u32,
    /// Entries in table order.
    pub entries: Vec<CapsuleEntry>,
}

fn no_strref() -> u32 {
    u32::MAX
}

impl CapsuleNode {
    /// An empty capsule of `kind`.
    #[must_use]
    pub fn empty(kind: CapsuleKind) -> Self {
        Self {
            kind,
            build_year: 0,
            build_day: 0,
            description_strref: u32::MAX,
            entries: Vec::new(),
        }
    }

    /// The first entry with this name and type.
    #[must_use]
    pub fn find(&self, resref: &str, res_type: u16) -> Option<&CapsuleEntry> {
        self.entries
            .iter()
            .find(|e| e.res_type == res_type && e.resref.eq_ignore_ascii_case(resref))
    }

    /// Sets an entry's content: replaces the first match in place, else
    /// appends (PyKotor's `set_data`).
    pub fn set(&mut self, resref: &str, res_type: u16, content: Content) {
        let resref = resref.to_lowercase();
        if let Some(e) = self
            .entries
            .iter_mut()
            .find(|e| e.res_type == res_type && e.resref == resref)
        {
            e.content = content;
        } else {
            self.entries.push(CapsuleEntry {
                resref,
                res_type,
                content,
            });
        }
    }

    /// Serialises the capsule, reading each entry with `read`.
    ///
    /// # Errors
    ///
    /// A resref that does not fit a capsule, an error from `read`, or a
    /// writer error, as text.
    pub fn to_bytes(
        &self,
        mut read: impl FnMut(&Content) -> std::result::Result<Vec<u8>, String>,
    ) -> std::result::Result<Vec<u8>, String> {
        let mut items = Vec::with_capacity(self.entries.len());
        for e in &self.entries {
            let resref = ResRef16::new(&e.resref)
                .map_err(|_| format!("cannot store `{}` in a capsule", e.resref))?;
            items.push((resref, e.res_type, read(&e.content)?));
        }
        if self.kind == CapsuleKind::Rim {
            let mut rim = Rim::default();
            for (r, t, d) in items {
                rim.push(r, t, d);
            }
            return rim.to_bytes().map_err(|e| e.to_string());
        }
        let kind = match self.kind {
            CapsuleKind::Mod => ErfKind::Mod,
            CapsuleKind::Sav => ErfKind::Sav,
            CapsuleKind::Hak => ErfKind::Hak,
            CapsuleKind::Erf | CapsuleKind::Rim => ErfKind::Erf,
        };
        let mut erf = Erf::new(kind);
        erf.header.build_year = self.build_year;
        erf.header.build_day = self.build_day;
        erf.header.description_strref = self.description_strref;
        for (r, t, d) in items {
            erf.push(r, t, d);
        }
        erf.to_bytes().map_err(|e| e.to_string())
    }
}

/// What the overlay holds for a path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "node", rename_all = "snake_case")]
pub enum Node {
    /// A whole file (a capsule installed wholesale is a file too).
    File {
        /// Its bytes.
        content: Content,
    },
    /// A capsule as an entry list.
    Capsule {
        /// The entries.
        capsule: CapsuleNode,
    },
    /// The path is gone (a dropped shadow, a renamed Override file).
    Deleted,
}

/// The resolved overlay, as written to `index.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OverlayIndex {
    /// [`INDEX_VERSION`].
    pub version: u32,
    /// The mod-set fingerprint (full SHA-256).
    pub fingerprint: String,
    /// The base install folder (`/` separators).
    pub base_root: String,
    /// The base install digest.
    pub base_digest: String,
    /// The overlay, sorted by path.
    pub files: BTreeMap<String, Node>,
}

impl OverlayIndex {
    /// Parses and validates an index file's bytes.
    ///
    /// # Errors
    ///
    /// [`ResourceError::ModSet`] for JSON that is not an index, or an index
    /// that fails [`OverlayIndex::validate`].
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let index: Self = serde_json::from_slice(bytes)
            .map_err(|e| mod_set_error(format!("the overlay index is malformed: {e}")))?;
        index
            .validate()
            .map_err(|e| mod_set_error(format!("the overlay index is invalid: {e}")))?;
        Ok(index)
    }

    /// Checks everything a reader relies on: the version, the fingerprint,
    /// every path normalised, every range without overflow, blob names,
    /// capsule nodes only at capsule paths, resrefs that fit, and the
    /// counts.
    ///
    /// # Errors
    ///
    /// The first problem, as text.
    pub fn validate(&self) -> std::result::Result<(), String> {
        if self.version != INDEX_VERSION {
            return Err(format!(
                "version {} (this build reads version {INDEX_VERSION})",
                self.version
            ));
        }
        if !is_sha256(&self.fingerprint) {
            return Err("the fingerprint is not a lowercase SHA-256".into());
        }
        if self.files.len() > MAX_INDEX_ITEMS {
            return Err(format!("{} paths", self.files.len()));
        }
        let mut entries = 0usize;
        for (path, node) in &self.files {
            if normalize_game_path(path).as_deref() != Some(path.as_str()) {
                return Err(format!("`{path}` is not a normalised game path"));
            }
            match node {
                Node::Deleted => {}
                Node::File { content } => {
                    check_content(content).map_err(|e| format!("{path}: {e}"))?
                }
                Node::Capsule { capsule } => {
                    if !is_capsule_path(path) {
                        return Err(format!("{path}: a capsule node at a non-capsule path"));
                    }
                    entries = entries.saturating_add(capsule.entries.len());
                    if entries > MAX_INDEX_ITEMS {
                        return Err("too many capsule entries".into());
                    }
                    for e in &capsule.entries {
                        if ResRef::new(&e.resref).is_err() || e.resref.to_lowercase() != e.resref {
                            return Err(format!("{path}: entry name `{}`", e.resref));
                        }
                        check_content(&e.content)
                            .map_err(|m| format!("{path}: {}: {m}", e.resref))?;
                    }
                }
            }
        }
        Ok(())
    }
}

fn check_content(c: &Content) -> std::result::Result<(), String> {
    if c.offset.checked_add(c.len).is_none() {
        return Err("the range overflows".into());
    }
    if let Some(sha) = &c.sha256
        && !is_sha256(sha)
    {
        return Err("a content hash is not a lowercase SHA-256".into());
    }
    match &c.source {
        Source::Base { path } => {
            if normalize_game_path(path).as_deref() != Some(path.as_str()) {
                return Err(format!("base path `{path}` is not normalised"));
            }
        }
        Source::External { path } => {
            if path.contains('\0') || !Path::new(path).is_absolute() {
                return Err(format!("external path `{path}` is not absolute"));
            }
        }
        Source::Blob { sha256 } => {
            if !is_sha256(sha256) {
                return Err(format!("blob name `{sha256}` is not a lowercase SHA-256"));
            }
        }
    }
    Ok(())
}

fn same_folder(a: &str, b: &str) -> bool {
    let clean = |s: &str| s.replace('\\', "/").trim_end_matches('/').to_owned();
    let (a, b) = (clean(a), clean(b));
    if cfg!(windows) {
        a.eq_ignore_ascii_case(&b)
    } else {
        a == b
    }
}

/// An index ready to be read: the base files it names are located, and
/// blobs are found under the blob folder.
#[derive(Debug)]
pub struct Overlay {
    index: OverlayIndex,
    base_root: PathBuf,
    blobs: PathBuf,
    base_paths: BTreeMap<String, PathBuf>,
}

impl Overlay {
    /// Opens a validated index over `base_root`, with blobs in `blobs`.
    ///
    /// # Errors
    ///
    /// [`ResourceError::ModSet`] when the index was resolved over another
    /// base folder, or names a base file that is missing.
    pub fn open(index: OverlayIndex, base_root: &Path, blobs: &Path) -> Result<Self> {
        let root_text = base_root.to_string_lossy();
        if !same_folder(&index.base_root, &root_text) {
            return Err(mod_set_error(format!(
                "the applied mod set was resolved over {}, but the modded profile's base is {}: run `cotoroid mods apply`",
                index.base_root, root_text
            )));
        }
        let mut wanted = BTreeSet::new();
        let mut add = |c: &Content| {
            if let Source::Base { path } = &c.source {
                wanted.insert(path.clone());
            }
        };
        for node in index.files.values() {
            match node {
                Node::File { content } => add(content),
                Node::Capsule { capsule } => capsule.entries.iter().for_each(|e| add(&e.content)),
                Node::Deleted => {}
            }
        }
        let mut base_paths = BTreeMap::new();
        for path in wanted {
            let found = find_path_ci(base_root, &path).ok_or_else(|| {
                mod_set_error(format!(
                    "the applied mod set reads base file `{path}`, which is missing from {}: run `cotoroid mods apply`",
                    base_root.display()
                ))
            })?;
            base_paths.insert(path, found);
        }
        Ok(Self {
            index,
            base_root: base_root.to_path_buf(),
            blobs: blobs.to_path_buf(),
            base_paths,
        })
    }

    /// The index.
    #[must_use]
    pub fn index(&self) -> &OverlayIndex {
        &self.index
    }

    /// The base folder.
    #[must_use]
    pub fn base_root(&self) -> &Path {
        &self.base_root
    }

    /// The node at a normalised game path.
    #[must_use]
    pub fn node(&self, path: &str) -> Option<&Node> {
        self.index.files.get(path)
    }

    /// The nodes under `dir/` (normalised, no trailing `/`), with the path
    /// relative to it.
    pub fn under<'a>(&'a self, dir: &str) -> impl Iterator<Item = (&'a str, &'a Node)> + 'a {
        let prefix = format!("{dir}/");
        let skip = prefix.len();
        self.index
            .files
            .range(prefix.clone()..)
            .take_while(move |(p, _)| p.starts_with(&prefix))
            .map(move |(p, n)| (&p[skip..], n))
    }

    /// The file a source lives in.
    ///
    /// # Errors
    ///
    /// A base path the index did not name (not expected after
    /// [`Overlay::open`]).
    pub fn file_of(&self, source: &Source) -> Result<PathBuf> {
        match source {
            Source::Base { path } => self
                .base_paths
                .get(path)
                .cloned()
                .ok_or_else(|| mod_set_error(format!("base file `{path}` was not located"))),
            Source::External { path } => Ok(PathBuf::from(path)),
            Source::Blob { sha256 } => Ok(blob_path(&self.blobs, sha256)),
        }
    }

    /// Reads one content range (only that range).
    ///
    /// # Errors
    ///
    /// I/O, or a range that runs past the end of its file.
    pub fn read_content(&self, c: &Content) -> Result<Vec<u8>> {
        let path = self.file_of(&c.source)?;
        let ctx = || path.display().to_string();
        let mut f = fs::File::open(&path).map_err(|e| ResourceError::io(ctx(), e))?;
        f.seek(SeekFrom::Start(c.offset))
            .map_err(|e| ResourceError::io(ctx(), e))?;
        let mut out = Vec::new();
        f.take(c.len)
            .read_to_end(&mut out)
            .map_err(|e| ResourceError::io(ctx(), e))?;
        if out.len() as u64 != c.len {
            return Err(ResourceError::Container {
                container: ctx(),
                message: format!("range {}+{} runs past the end", c.offset, c.len),
            });
        }
        Ok(out)
    }

    /// Serialises a capsule node.
    ///
    /// # Errors
    ///
    /// As [`Overlay::read_content`], or a capsule that cannot be written.
    pub fn capsule_bytes(&self, path: &str, capsule: &CapsuleNode) -> Result<Vec<u8>> {
        capsule
            .to_bytes(|c| self.read_content(c).map_err(|e| e.to_string()))
            .map_err(|message| ResourceError::Container {
                container: path.to_owned(),
                message,
            })
    }

    /// Reads a whole file at a game path: `Ok(None)` when the overlay does
    /// not hold the path, `Ok(Some(None))` when the overlay deleted it.
    ///
    /// # Errors
    ///
    /// As [`Overlay::read_content`].
    pub fn read_file(&self, path: &str) -> Result<Option<Option<Vec<u8>>>> {
        match self.node(path) {
            None => Ok(None),
            Some(Node::Deleted) => Ok(Some(None)),
            Some(Node::File { content }) => self.read_content(content).map(|b| Some(Some(b))),
            Some(Node::Capsule { capsule }) => {
                self.capsule_bytes(path, capsule).map(|b| Some(Some(b)))
            }
        }
    }
}

/// The applied mod set of a `k1-modded` profile: where it lives and, loaded on
/// first use and shared by clones, its overlay.
///
/// `APPLIED` and the index are read lazily, so resolving a configuration
/// never fails because no set was applied; opening the profile does, with
/// an error that names `cotoroid mods apply`.
#[derive(Clone)]
pub struct ModSet {
    cache_root: PathBuf,
    base_root: PathBuf,
    applied: Arc<OnceLock<std::result::Result<String, String>>>,
    overlay: Arc<OnceLock<std::result::Result<Arc<Overlay>, String>>>,
}

impl fmt::Debug for ModSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ModSet")
            .field("cache_root", &self.cache_root)
            .field("base_root", &self.base_root)
            .field("applied", &self.applied.get())
            .finish_non_exhaustive()
    }
}

impl PartialEq for ModSet {
    fn eq(&self, other: &Self) -> bool {
        self.cache_root == other.cache_root && self.base_root == other.base_root
    }
}

impl Eq for ModSet {}

impl Serialize for ModSet {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut st = s.serialize_struct("ModSet", 2)?;
        st.serialize_field("cache_root", &self.cache_root)?;
        st.serialize_field("fingerprint", &self.fingerprint().ok())?;
        st.end()
    }
}

impl ModSet {
    /// The set applied under `cache_root`, over the base install `base_root`.
    #[must_use]
    pub fn applied(cache_root: &Path, base_root: &Path) -> Self {
        Self {
            cache_root: cache_root.to_path_buf(),
            base_root: base_root.to_path_buf(),
            applied: Arc::new(OnceLock::new()),
            overlay: Arc::new(OnceLock::new()),
        }
    }

    /// The set with this `fingerprint` (full SHA-256) under `cache_root`,
    /// whatever `APPLIED` names: a save made with another mod set loaded on
    /// its own content (ADR-0031 amendment 26). Its index is read on first
    /// use, as for [`Self::applied`], and must still be present.
    #[must_use]
    pub fn pinned(cache_root: &Path, base_root: &Path, fingerprint: &str) -> Self {
        let set = Self::applied(cache_root, base_root);
        let _ = set.applied.set(Ok(fingerprint.to_owned()));
        set
    }

    /// A set already loaded (tests and tools).
    #[must_use]
    pub fn from_overlay(cache_root: &Path, overlay: Overlay) -> Self {
        let set = Self::applied(cache_root, &overlay.base_root.clone());
        let _ = set.applied.set(Ok(overlay.index.fingerprint.clone()));
        let _ = set.overlay.set(Ok(Arc::new(overlay)));
        set
    }

    /// The cache root the set lives under.
    #[must_use]
    pub fn cache_root(&self) -> &Path {
        &self.cache_root
    }

    /// The fingerprint of the applied set (full SHA-256), from `APPLIED`.
    ///
    /// # Errors
    ///
    /// [`ResourceError::ModSet`]: no set applied, or an unreadable `APPLIED`.
    pub fn fingerprint(&self) -> Result<String> {
        self.applied
            .get_or_init(|| match read_applied(&self.cache_root) {
                Ok(Some(fp)) => Ok(fp),
                Ok(None) => Err(format!(
                    "no mod set has been applied (no {}): run `cotoroid mods apply`",
                    applied_path(&self.cache_root).display()
                )),
                Err(e) => Err(e.to_string()),
            })
            .clone()
            .map_err(mod_set_error)
    }

    /// The overlay of the applied set, loaded and validated on first use.
    ///
    /// # Errors
    ///
    /// [`ResourceError::ModSet`]: no set applied, a missing or invalid
    /// index, or an index resolved over another base install.
    pub fn overlay(&self) -> Result<Arc<Overlay>> {
        self.overlay
            .get_or_init(|| self.load().map(Arc::new).map_err(|e| e.to_string()))
            .clone()
            .map_err(mod_set_error)
    }

    fn load(&self) -> Result<Overlay> {
        let fp = self.fingerprint()?;
        let path = index_dir(&self.cache_root, &fp).join("index.json");
        let file = fs::File::open(&path).map_err(|e| {
            mod_set_error(format!(
                "the applied mod set {} has no readable index at {} ({e}): run `cotoroid mods apply`",
                fingerprint_id(&fp),
                path.display()
            ))
        })?;
        let mut bytes = Vec::new();
        file.take(MAX_INDEX_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| ResourceError::io(path.display().to_string(), e))?;
        if bytes.len() as u64 > MAX_INDEX_BYTES {
            return Err(mod_set_error(format!(
                "{} is larger than {MAX_INDEX_BYTES} bytes",
                path.display()
            )));
        }
        let index = OverlayIndex::parse(&bytes)?;
        if index.fingerprint != fp {
            return Err(mod_set_error(format!(
                "{} belongs to mod set {}, not the applied {}: run `cotoroid mods apply`",
                path.display(),
                fingerprint_id(&index.fingerprint),
                fingerprint_id(&fp)
            )));
        }
        Overlay::open(index, &self.base_root, &blobs_dir(&self.cache_root))
    }
}

/// A capsule of the overlay held as an entry list (a `.mod` a mod patched or
/// built from a RIM pair), served as a provider. Each entry is read by its
/// own byte range, wherever it lives; nothing is serialised.
///
/// Entry names that are not resrefs are skipped with a diagnostic, and a key
/// listed twice resolves to the last entry, as in [`crate::ArchiveProvider`].
#[derive(Debug, Clone)]
pub struct OverlayCapsuleProvider {
    id: ProviderId,
    kind: ProviderKind,
    overlay: Arc<Overlay>,
    index: EntryIndex<(Content, usize)>,
    diagnostics: Vec<Diagnostic>,
}

impl OverlayCapsuleProvider {
    /// A provider over `capsule`, read through `overlay`.
    #[must_use]
    pub fn new(
        id: impl Into<ProviderId>,
        kind: ProviderKind,
        overlay: Arc<Overlay>,
        capsule: &CapsuleNode,
    ) -> Self {
        let mut index = EntryIndex::new();
        let mut diagnostics = Vec::new();
        for (ordinal, e) in capsule.entries.iter().enumerate() {
            match ResRef::new(&e.resref) {
                Ok(resref) => {
                    let key = ResourceKey::new(resref, ResourceType::from_id(e.res_type));
                    index.insert(key, (e.content.clone(), ordinal));
                }
                Err(err) => diagnostics.push(Diagnostic::new(
                    DiagnosticCode::InvalidEntryName,
                    format!("entry #{ordinal} (type {}): {err}", e.res_type),
                )),
            }
        }
        Self {
            id: id.into(),
            kind,
            overlay,
            index,
            diagnostics,
        }
    }
}

fn describe(source: &Source) -> String {
    match source {
        Source::Base { path } => format!("base {path}"),
        Source::External { path } => format!("mod file {path}"),
        Source::Blob { sha256 } => format!("blob {}", fingerprint_id(sha256)),
    }
}

impl ResourceProvider for OverlayCapsuleProvider {
    fn id(&self) -> &ProviderId {
        &self.id
    }

    fn kind(&self) -> ProviderKind {
        self.kind
    }

    fn keys(&self) -> Result<Vec<ResourceKey>> {
        Ok(self.index.keys())
    }

    fn size(&self, key: &ResourceKey) -> Result<Option<u64>> {
        Ok(self.index.get(key).map(|(c, _)| c.len))
    }

    fn read(&self, key: &ResourceKey) -> Result<Option<Vec<u8>>> {
        match self.index.get(key) {
            None => Ok(None),
            Some((c, _)) => self.overlay.read_content(c).map(Some),
        }
    }

    fn locations(&self, key: &ResourceKey) -> Vec<String> {
        self.index
            .get(key)
            .map(|(c, ordinal)| {
                vec![format!(
                    "entry #{ordinal} @{}+{} in {}",
                    c.offset,
                    c.len,
                    describe(&c.source)
                )]
            })
            .unwrap_or_default()
    }

    fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FP: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn content(source: Source, len: u64) -> Content {
        Content {
            source,
            offset: 0,
            len,
            sha256: None,
        }
    }

    fn index(base: &Path, files: Vec<(&str, Node)>) -> OverlayIndex {
        OverlayIndex {
            version: INDEX_VERSION,
            fingerprint: FP.into(),
            base_root: base.to_string_lossy().replace('\\', "/"),
            base_digest: "stat:0:x".into(),
            files: files.into_iter().map(|(p, n)| (p.to_owned(), n)).collect(),
        }
    }

    #[test]
    fn paths_normalise_and_refuse_escapes() {
        assert_eq!(
            normalize_game_path("Override\\A.TGA").as_deref(),
            Some("override/a.tga")
        );
        assert_eq!(normalize_game_path("./x").as_deref(), Some("x"));
        assert_eq!(normalize_game_path("..\\x"), None);
        assert_eq!(normalize_game_path("C:\\x"), None);
        assert_eq!(normalize_game_path(""), None);
        assert!(is_capsule_path("modules/x.MOD"));
        assert!(!is_capsule_path("override/x.tga"));
    }

    #[test]
    fn applied_round_trips_and_is_validated() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read_applied(dir.path()).unwrap(), None);
        write_applied(dir.path(), FP).unwrap();
        assert_eq!(read_applied(dir.path()).unwrap().as_deref(), Some(FP));
        assert!(write_applied(dir.path(), "nope").is_err());
        fs::write(applied_path(dir.path()), "zz").unwrap();
        assert!(matches!(
            read_applied(dir.path()),
            Err(ResourceError::ModSet(_))
        ));
    }

    #[test]
    fn validation_refuses_what_a_reader_relies_on() {
        let base = Path::new("/base");
        let ok = index(
            base,
            vec![
                (
                    "override/a.tga",
                    Node::File {
                        content: content(Source::Blob { sha256: FP.into() }, 3),
                    },
                ),
                ("override/b.tpc", Node::Deleted),
            ],
        );
        assert_eq!(ok.validate(), Ok(()));
        let bytes = serde_json::to_vec(&ok).unwrap();
        assert_eq!(OverlayIndex::parse(&bytes).unwrap(), ok);

        let mut bad = ok.clone();
        bad.version = 2;
        assert!(bad.validate().is_err());
        let mut bad = ok.clone();
        bad.files.insert("Override/C.tga".into(), Node::Deleted);
        assert!(bad.validate().is_err());
        let mut bad = ok.clone();
        bad.files.insert(
            "override/c.tga".into(),
            Node::File {
                content: Content {
                    offset: u64::MAX,
                    ..content(Source::Blob { sha256: FP.into() }, 2)
                },
            },
        );
        assert!(bad.validate().is_err());
        let mut bad = ok.clone();
        bad.files.insert(
            "override/c.tga".into(),
            Node::File {
                content: content(
                    Source::Blob {
                        sha256: "../x".into(),
                    },
                    2,
                ),
            },
        );
        assert!(bad.validate().is_err());
        let mut bad = ok.clone();
        bad.files.insert(
            "override/c.tga".into(),
            Node::File {
                content: content(
                    Source::External {
                        path: "rel/x".into(),
                    },
                    2,
                ),
            },
        );
        assert!(bad.validate().is_err());
        let mut bad = ok.clone();
        bad.files.insert(
            "override/c.tga".into(),
            Node::Capsule {
                capsule: CapsuleNode::empty(CapsuleKind::Mod),
            },
        );
        assert!(bad.validate().is_err(), "capsule at a non-capsule path");
        let mut bad = ok;
        let mut cap = CapsuleNode::empty(CapsuleKind::Mod);
        cap.entries.push(CapsuleEntry {
            resref: "a_name_longer_than_16".into(),
            res_type: 2029,
            content: content(Source::Blob { sha256: FP.into() }, 1),
        });
        bad.files
            .insert("modules/x.mod".into(), Node::Capsule { capsule: cap });
        assert!(bad.validate().is_err());
        assert!(OverlayIndex::parse(b"{").is_err());
        assert!(OverlayIndex::parse(b"[]").is_err());
    }

    #[test]
    fn overlay_reads_ranges_lazily_and_checks_the_base() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("base");
        fs::create_dir_all(base.join("Modules")).unwrap();
        fs::write(base.join("Modules/A.rim"), b"0123456789").unwrap();
        let blobs = dir.path().join("blobs");
        let sha = "ab".repeat(32);
        fs::create_dir_all(blobs.join("ab")).unwrap();
        fs::write(blobs.join("ab").join(&sha), b"blob").unwrap();
        let idx = index(
            &base,
            vec![
                (
                    "override/x.2da",
                    Node::File {
                        content: Content {
                            offset: 3,
                            ..content(
                                Source::Base {
                                    path: "modules/a.rim".into(),
                                },
                                4,
                            )
                        },
                    },
                ),
                (
                    "override/y.2da",
                    Node::File {
                        content: content(Source::Blob { sha256: sha }, 4),
                    },
                ),
                (
                    "override/z.2da",
                    Node::File {
                        content: content(
                            Source::Base {
                                path: "modules/a.rim".into(),
                            },
                            40,
                        ),
                    },
                ),
            ],
        );
        let ov = Overlay::open(idx.clone(), &base, &blobs).unwrap();
        assert_eq!(
            ov.read_file("override/x.2da").unwrap(),
            Some(Some(b"3456".to_vec()))
        );
        assert_eq!(
            ov.read_file("override/y.2da").unwrap(),
            Some(Some(b"blob".to_vec()))
        );
        assert!(ov.read_file("override/z.2da").is_err(), "past the end");
        assert_eq!(ov.read_file("override/none.2da").unwrap(), None);
        let names: Vec<_> = ov.under("override").map(|(p, _)| p).collect();
        assert_eq!(names, ["x.2da", "y.2da", "z.2da"]);

        // Another base folder, or a missing base file, is refused.
        assert!(matches!(
            Overlay::open(idx.clone(), &dir.path().join("other"), &blobs),
            Err(ResourceError::ModSet(_))
        ));
        fs::remove_file(base.join("Modules/A.rim")).unwrap();
        assert!(matches!(
            Overlay::open(idx, &base, &blobs),
            Err(ResourceError::ModSet(_))
        ));
    }

    #[test]
    fn a_mod_set_without_applied_says_to_apply() {
        let dir = tempfile::tempdir().unwrap();
        let set = ModSet::applied(dir.path(), &dir.path().join("base"));
        let err = set.overlay().unwrap_err().to_string();
        assert!(err.contains("cotoroid mods apply"), "{err}");
        // An APPLIED that names a set with no index.
        write_applied(dir.path(), FP).unwrap();
        let set = ModSet::applied(dir.path(), &dir.path().join("base"));
        assert_eq!(set.fingerprint().unwrap(), FP);
        let err = set.overlay().unwrap_err().to_string();
        assert!(err.contains("no readable index"), "{err}");
    }

    #[test]
    fn a_mod_set_loads_the_applied_index_and_checks_its_fingerprint() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("base");
        fs::create_dir_all(&base).unwrap();
        let cache = dir.path().join("cache");
        let idx = index(&base, vec![("override/gone.2da", Node::Deleted)]);
        let idir = index_dir(&cache, FP);
        fs::create_dir_all(&idir).unwrap();
        fs::write(idir.join("index.json"), serde_json::to_vec(&idx).unwrap()).unwrap();
        write_applied(&cache, FP).unwrap();
        let set = ModSet::applied(&cache, &base);
        let ov = set.overlay().unwrap();
        assert_eq!(ov.index(), &idx);
        assert!(
            Arc::ptr_eq(&ov, &set.clone().overlay().unwrap()),
            "loaded once"
        );

        // An index under the right folder but for another set.
        let mut other = idx;
        other.fingerprint = "f".repeat(64);
        fs::write(idir.join("index.json"), serde_json::to_vec(&other).unwrap()).unwrap();
        let err = ModSet::applied(&cache, &base).overlay().unwrap_err();
        assert!(err.to_string().contains("not the applied"), "{err}");
    }

    /// ADR-0031 amendment 26: a save's own mod set is read by its
    /// fingerprint, whatever `APPLIED` names, and only while its index is
    /// still present.
    #[test]
    fn a_pinned_mod_set_ignores_applied_and_needs_its_index() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("base");
        fs::create_dir_all(&base).unwrap();
        let cache = dir.path().join("cache");
        let other = "f".repeat(64);
        write_applied(&cache, &other).unwrap();
        let set = ModSet::pinned(&cache, &base, FP);
        assert_eq!(set.fingerprint().unwrap(), FP);
        let err = set.overlay().unwrap_err().to_string();
        assert!(err.contains("no readable index"), "{err}");
        let idx = index(&base, vec![("override/gone.2da", Node::Deleted)]);
        let idir = index_dir(&cache, FP);
        fs::create_dir_all(&idir).unwrap();
        fs::write(idir.join("index.json"), serde_json::to_vec(&idx).unwrap()).unwrap();
        let set = ModSet::pinned(&cache, &base, FP);
        assert_eq!(set.overlay().unwrap().index(), &idx);
        assert_eq!(
            ModSet::applied(&cache, &base).fingerprint().unwrap(),
            other,
            "APPLIED is untouched"
        );
    }

    proptest::proptest! {
        #[test]
        fn parse_never_panics_on_bytes(bytes in proptest::collection::vec(0u8..=255, 0..512)) {
            let _ = OverlayIndex::parse(&bytes);
        }

        #[test]
        fn parse_never_panics_on_index_shaped_json(
            version in 0u32..3,
            fp in "[0-9a-f]{0,70}",
            path in ".{0,24}",
            source in 0u8..3,
            spath in ".{0,24}",
            offset in proptest::num::u64::ANY,
            len in proptest::num::u64::ANY,
            node in 0u8..3,
            resref in ".{0,20}",
            res_type in proptest::num::u16::ANY,
        ) {
            let src = match source {
                0 => serde_json::json!({"kind": "base", "path": spath}),
                1 => serde_json::json!({"kind": "external", "path": spath}),
                _ => serde_json::json!({"kind": "blob", "sha256": spath}),
            };
            let content = serde_json::json!({"source": src, "offset": offset, "len": len});
            let n = match node {
                0 => serde_json::json!({"node": "file", "content": content}),
                1 => serde_json::json!({"node": "capsule", "capsule": {
                    "kind": "mod",
                    "entries": [{"resref": resref, "res_type": res_type, "content": content}]
                }}),
                _ => serde_json::json!({"node": "deleted"}),
            };
            let doc = serde_json::json!({
                "version": version,
                "fingerprint": fp,
                "base_root": "/b",
                "base_digest": "",
                "files": { path: n },
            });
            let bytes = serde_json::to_vec(&doc).unwrap();
            if let Ok(idx) = OverlayIndex::parse(&bytes) {
                // Whatever passes validation is readable without panics.
                let dir = tempfile::tempdir().unwrap();
                let b = dir.path().join("b");
                if let Ok(ov) = Overlay::open(OverlayIndex { base_root: b.to_string_lossy().into_owned(), ..idx.clone() }, &b, dir.path()) {
                    for p in idx.files.keys() {
                        let _ = ov.read_file(p);
                    }
                }
            }
        }
    }
}
