// SPDX-License-Identifier: GPL-3.0-or-later

//! The virtual install (ADR-0054 decision 7): a read-only base install plus a
//! copy-on-write overlay of game-folder paths.
//!
//! * **Paths** are game-folder paths, compared case-insensitively:
//!   `override/x.tga`, `modules/x.mod`, `dialog.tlk`, `streamwaves/...`.
//!   [`normalize`] lowercases them and uses `/`; `..`, drive letters and NUL
//!   are refused.
//! * **The base** is never written. It is listed once when the install is
//!   opened.
//! * **The overlay** maps a path to a [`Node`]: a file, a capsule held as an
//!   entry list, or a deletion.
//! * **Capsules** (`.mod`, `.erf`, `.rim`, `.sav`) are entry lists. Reading
//!   an entry of an untouched capsule reads the archive in place. Writing an
//!   entry turns the capsule into an overlay entry list whose untouched
//!   entries point into the original archive. Writing the capsule path as a
//!   file replaces it wholesale.
//! * **Content** ([`Content`]) is a byte range of a base file, of a file
//!   outside the install (the extraction cache or a mods folder), or of a
//!   content-addressed blob. New bytes become blobs; they stay in memory
//!   until [`VirtualInstall::save_index`] writes the referenced ones under
//!   `<cache_root>/mods/blobs/`.
//! * **The index** ([`ResolvedIndex`]) is the overlay as sorted JSON.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use cotoroid_formats::erf::{Erf, ErfHeader, ErfIndex, ErfKind};
use cotoroid_formats::resref::ResRef16;
use cotoroid_formats::rim::{Rim, RimIndex};
use sha2::{Digest, Sha256};

use crate::archive::hex;

// The overlay schema (paths -> blob sources, capsule entry lists,
// deletions) is owned by `cotoroid-resources`, which reads it for the
// `k1-modded` profile (ADR-0054 decision 8). This crate writes that very type.
pub use cotoroid_resources::overlay::{
    CAPSULE_EXTENSIONS, CapsuleEntry, CapsuleKind, CapsuleNode, Content, INDEX_VERSION, Node,
    Source,
};

/// The resolved overlay as written to `index.json`
/// ([`cotoroid_resources::overlay::OverlayIndex`]).
pub type ResolvedIndex = cotoroid_resources::overlay::OverlayIndex;

/// Errors of the virtual install.
#[derive(Debug, thiserror::Error)]
pub enum VfsError {
    /// A path that is not a game-folder path.
    #[error("invalid game path `{0}`")]
    Path(String),
    /// An I/O error.
    #[error("{context}: {source}")]
    Io {
        /// What was being done.
        context: String,
        /// The error.
        #[source]
        source: std::io::Error,
    },
    /// A capsule could not be read or written.
    #[error("capsule {path}: {message}")]
    Archive {
        /// The capsule path.
        path: String,
        /// The reader's or writer's message.
        message: String,
    },
    /// A capsule operation on a path that holds no capsule.
    #[error("the capsule {0} does not exist")]
    NoCapsule(String),
    /// A resource name that cannot be stored in a capsule.
    #[error("cannot store `{0}` in a capsule (unknown type or name too long)")]
    BadResource(String),
    /// The index could not be serialised.
    #[error("cannot serialise the index: {0}")]
    Serialise(String),
}

fn io_err(context: impl Into<String>) -> impl FnOnce(std::io::Error) -> VfsError {
    let context = context.into();
    move |source| VfsError::Io { context, source }
}

/// Normalises a game-folder path: `\` and `/` separators, empty and `.`
/// parts dropped, lowercase.
///
/// # Errors
///
/// [`VfsError::Path`] for an empty path, `..`, a drive letter (`:`) or NUL.
pub fn normalize(path: &str) -> Result<String, VfsError> {
    cotoroid_resources::overlay::normalize_game_path(path)
        .ok_or_else(|| VfsError::Path(path.to_owned()))
}

/// The lowercase extension of a path (without the dot).
#[must_use]
pub fn extension(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.rsplit_once('.').map_or("", |(_, e)| e)
}

/// True when the path names a capsule.
#[must_use]
pub fn is_capsule_path(path: &str) -> bool {
    let ext = extension(path).to_ascii_lowercase();
    CAPSULE_EXTENSIONS.contains(&ext.as_str())
}

/// The module root of a capsule file name (`tar_m02aa_s.rim` → `tar_m02aa`),
/// as PyKotor's `Installation.get_module_root`.
#[must_use]
pub fn module_root(path: &str) -> String {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let stem = name
        .rsplit_once('.')
        .map_or(name, |(s, _)| s)
        .to_lowercase();
    let stem = stem.strip_suffix("_s").unwrap_or(&stem).to_owned();
    stem.strip_suffix("_dlg").unwrap_or(&stem).to_owned()
}

/// KotOR resource type ids by extension (the registry of
/// `cotoroid-resources/src/restype.rs`; duplicated here so this crate does
/// not depend on the resource stack, which will read the overlay in M3).
const RESOURCE_TYPES: &[(&str, u16)] = &[
    ("res", 0),
    ("bmp", 1),
    ("tga", 3),
    ("wav", 4),
    ("plt", 6),
    ("ini", 7),
    ("bmu", 8),
    ("txt", 10),
    ("mdl", 2002),
    ("nss", 2009),
    ("ncs", 2010),
    ("mod", 2011),
    ("are", 2012),
    ("set", 2013),
    ("ifo", 2014),
    ("bic", 2015),
    ("wok", 2016),
    ("2da", 2017),
    ("tlk", 2018),
    ("txi", 2022),
    ("git", 2023),
    ("bti", 2024),
    ("uti", 2025),
    ("btc", 2026),
    ("utc", 2027),
    ("dlg", 2029),
    ("itp", 2030),
    ("utt", 2032),
    ("dds", 2033),
    ("uts", 2035),
    ("ltr", 2036),
    ("gff", 2037),
    ("fac", 2038),
    ("ute", 2040),
    ("utd", 2042),
    ("utp", 2044),
    ("dft", 2045),
    ("gic", 2046),
    ("gui", 2047),
    ("utm", 2051),
    ("dwk", 2052),
    ("pwk", 2053),
    ("jrl", 2056),
    ("sav", 2057),
    ("utw", 2058),
    ("ssf", 2060),
    ("bik", 2063),
    ("ndb", 2064),
    ("ptm", 2065),
    ("ptt", 2066),
    ("lyt", 3000),
    ("vis", 3001),
    ("rim", 3002),
    ("pth", 3003),
    ("lip", 3004),
    ("bwm", 3005),
    ("txb", 3006),
    ("tpc", 3007),
    ("mdx", 3008),
    ("erf", 9997),
    ("bif", 9998),
    ("key", 9999),
];

/// The type id of an extension.
#[must_use]
pub fn res_type_of(ext: &str) -> Option<u16> {
    let ext = ext.to_ascii_lowercase();
    RESOURCE_TYPES
        .iter()
        .find(|(e, _)| *e == ext)
        .map(|(_, id)| *id)
}

/// The extension of a type id (`res<id>` when unknown).
#[must_use]
pub fn ext_of_type(id: u16) -> String {
    RESOURCE_TYPES
        .iter()
        .find(|(_, t)| *t == id)
        .map_or_else(|| format!("res{id}"), |(e, _)| (*e).to_owned())
}

/// Splits `name.ext` into a lowercase resref and a type id
/// (`ResourceIdentifier.from_path`).
///
/// # Errors
///
/// [`VfsError::BadResource`] for an unknown extension or a resref longer
/// than 16 characters.
pub fn resource_ident(file_name: &str) -> Result<(String, u16), VfsError> {
    let bad = || VfsError::BadResource(file_name.to_owned());
    let (stem, ext) = file_name.rsplit_once('.').ok_or_else(bad)?;
    let res_type = res_type_of(ext).ok_or_else(bad)?;
    let resref = stem.to_lowercase();
    ResRef16::new(&resref).map_err(|_| bad())?;
    Ok((resref, res_type))
}

#[derive(Debug, Clone)]
struct BaseFile {
    rel: String,
    len: u64,
}

/// Content-addressed blobs: new ones in memory until flushed.
#[derive(Debug, Clone)]
struct BlobStore {
    dir: PathBuf,
    pending: BTreeMap<String, Vec<u8>>,
}

impl BlobStore {
    fn path(&self, sha: &str) -> PathBuf {
        let prefix = sha.get(..2).unwrap_or("xx");
        self.dir.join(prefix).join(sha)
    }

    fn put(&mut self, bytes: Vec<u8>) -> Content {
        let sha = hex(&Sha256::digest(&bytes));
        let len = bytes.len() as u64;
        self.pending.entry(sha.clone()).or_insert(bytes);
        Content {
            source: Source::Blob {
                sha256: sha.clone(),
            },
            offset: 0,
            len,
            sha256: Some(sha),
        }
    }

    fn read(&self, sha: &str) -> Result<Vec<u8>, VfsError> {
        if let Some(b) = self.pending.get(sha) {
            return Ok(b.clone());
        }
        let p = self.path(sha);
        fs::read(&p).map_err(io_err(format!("cannot read blob {}", p.display())))
    }

    /// Writes the referenced pending blobs; returns how many were written.
    fn flush(&self, referenced: &BTreeSet<String>) -> Result<usize, VfsError> {
        let mut written = 0;
        for sha in referenced {
            let Some(bytes) = self.pending.get(sha) else {
                continue;
            };
            let path = self.path(sha);
            if path.is_file() {
                continue;
            }
            let parent = path.parent().unwrap_or(&self.dir);
            fs::create_dir_all(parent)
                .map_err(io_err(format!("cannot create {}", parent.display())))?;
            let tmp = path.with_extension("partial");
            fs::write(&tmp, bytes).map_err(io_err(format!("cannot write {}", tmp.display())))?;
            fs::rename(&tmp, &path).map_err(io_err(format!("cannot write {}", path.display())))?;
            written += 1;
        }
        Ok(written)
    }
}

/// The virtual install.
#[derive(Debug, Clone)]
pub struct VirtualInstall {
    base_root: PathBuf,
    base: BTreeMap<String, BaseFile>,
    overlay: BTreeMap<String, Node>,
    blobs: BlobStore,
}

fn is_link(meta: &fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    false
}

impl VirtualInstall {
    /// Opens a base install (listing it) with blobs under
    /// `<cache_root>/mods/blobs/`.
    ///
    /// # Errors
    ///
    /// A missing or unreadable base folder.
    pub fn open(base_root: &Path, cache_root: &Path) -> Result<Self, VfsError> {
        let mut base = BTreeMap::new();
        let mut stack = vec![(base_root.to_path_buf(), String::new())];
        while let Some((dir, prefix)) = stack.pop() {
            let mut items: Vec<_> = fs::read_dir(&dir)
                .map_err(io_err(format!(
                    "cannot read base install {}",
                    dir.display()
                )))?
                .collect::<Result<_, _>>()
                .map_err(io_err(format!("cannot read {}", dir.display())))?;
            items.sort_by_key(fs::DirEntry::file_name);
            for item in items {
                let meta = fs::symlink_metadata(item.path())
                    .map_err(io_err(format!("cannot stat {}", item.path().display())))?;
                if is_link(&meta) {
                    continue;
                }
                let rel = format!("{prefix}{}", item.file_name().to_string_lossy());
                if meta.is_dir() {
                    stack.push((item.path(), format!("{rel}/")));
                } else if meta.is_file()
                    && let Ok(key) = normalize(&rel)
                {
                    base.entry(key).or_insert(BaseFile {
                        rel,
                        len: meta.len(),
                    });
                }
            }
        }
        Ok(Self {
            base_root: base_root.to_path_buf(),
            base,
            overlay: BTreeMap::new(),
            blobs: BlobStore {
                dir: cache_root.join("mods").join("blobs"),
                pending: BTreeMap::new(),
            },
        })
    }

    /// The base folder.
    #[must_use]
    pub fn base_root(&self) -> &Path {
        &self.base_root
    }

    /// A digest of the base listing (`stat:<files>:<sha256 of path\tsize lines>`),
    /// the fallback of the asset cache's content digest.
    #[must_use]
    pub fn stat_digest(&self) -> String {
        let text: String = self
            .base
            .iter()
            .map(|(p, f)| format!("{p}\t{}\n", f.len))
            .collect();
        format!(
            "stat:{}:{}",
            self.base.len(),
            hex(&Sha256::digest(text.as_bytes()))
        )
    }

    /// The overlay, sorted by path.
    #[must_use]
    pub fn overlay(&self) -> &BTreeMap<String, Node> {
        &self.overlay
    }

    /// True when `path` exists (overlay first, then the base).
    #[must_use]
    pub fn exists(&self, path: &str) -> bool {
        let Ok(key) = normalize(path) else {
            return false;
        };
        match self.overlay.get(&key) {
            Some(Node::Deleted) => false,
            Some(_) => true,
            None => self.base.contains_key(&key),
        }
    }

    /// The content of a whole file (`None` for a missing path or an overlay
    /// capsule, which has no single content).
    ///
    /// # Errors
    ///
    /// An invalid path.
    pub fn content_of(&self, path: &str) -> Result<Option<Content>, VfsError> {
        let key = normalize(path)?;
        Ok(match self.overlay.get(&key) {
            Some(Node::File { content }) => Some(content.clone()),
            Some(_) => None,
            None => self.base.get(&key).map(|f| Content {
                source: Source::Base { path: key.clone() },
                offset: 0,
                len: f.len,
                sha256: None,
            }),
        })
    }

    /// Lists the files directly in a folder (base and overlay, deletions
    /// removed), sorted.
    #[must_use]
    pub fn list_dir(&self, dir: &str) -> Vec<String> {
        let prefix = normalize(dir).map(|d| format!("{d}/")).unwrap_or_default();
        let direct = |p: &&String| {
            p.strip_prefix(&prefix)
                .is_some_and(|rest| !rest.is_empty() && !rest.contains('/'))
        };
        let mut out: BTreeSet<String> = self.base.keys().filter(direct).cloned().collect();
        for (p, node) in self.overlay.iter().filter(|(p, _)| direct(p)) {
            if matches!(node, Node::Deleted) {
                out.remove(p);
            } else {
                out.insert(p.clone());
            }
        }
        out.into_iter().collect()
    }

    /// Lists every file under a folder, at any depth (base and overlay,
    /// deletions removed), sorted. Paths are full game-folder paths.
    #[must_use]
    pub fn list_tree(&self, dir: &str) -> Vec<String> {
        let Ok(d) = normalize(dir) else {
            return Vec::new();
        };
        let prefix = format!("{d}/");
        let mut out: BTreeSet<String> = self
            .base
            .keys()
            .filter(|p| p.starts_with(&prefix))
            .cloned()
            .collect();
        for (p, node) in self.overlay.iter().filter(|(p, _)| p.starts_with(&prefix)) {
            if matches!(node, Node::Deleted) {
                out.remove(p);
            } else {
                out.insert(p.clone());
            }
        }
        out.into_iter().collect()
    }

    /// Reads the bytes of a content range.
    ///
    /// # Errors
    ///
    /// I/O errors and ranges outside the file.
    pub fn read_content(&self, c: &Content) -> Result<Vec<u8>, VfsError> {
        let range_err = || VfsError::Archive {
            path: format!("{:?}", c.source),
            message: "range outside the data".into(),
        };
        match &c.source {
            Source::Blob { sha256 } => {
                let all = self.blobs.read(sha256)?;
                let start = usize::try_from(c.offset).map_err(|_| range_err())?;
                let end = start
                    .checked_add(usize::try_from(c.len).map_err(|_| range_err())?)
                    .ok_or_else(range_err)?;
                all.get(start..end)
                    .map(<[u8]>::to_vec)
                    .ok_or_else(range_err)
            }
            Source::Base { .. } | Source::External { .. } => {
                let path = self.file_of(&c.source)?;
                let mut f = fs::File::open(&path)
                    .map_err(io_err(format!("cannot open {}", path.display())))?;
                f.seek(SeekFrom::Start(c.offset))
                    .map_err(io_err(format!("cannot seek {}", path.display())))?;
                let mut out = Vec::new();
                f.take(c.len)
                    .read_to_end(&mut out)
                    .map_err(io_err(format!("cannot read {}", path.display())))?;
                if out.len() as u64 != c.len {
                    return Err(range_err());
                }
                Ok(out)
            }
        }
    }

    fn file_of(&self, source: &Source) -> Result<PathBuf, VfsError> {
        match source {
            Source::Base { path } => self
                .base
                .get(path)
                .map(|f| self.base_root.join(&f.rel))
                .ok_or_else(|| VfsError::Path(path.clone())),
            Source::External { path } => Ok(PathBuf::from(path)),
            Source::Blob { sha256 } => Ok(self.blobs.path(sha256)),
        }
    }

    /// Reads a file; an overlay capsule is serialised. `None` when missing.
    ///
    /// # Errors
    ///
    /// An invalid path, I/O, or a capsule that cannot be serialised.
    pub fn read(&self, path: &str) -> Result<Option<Vec<u8>>, VfsError> {
        let key = normalize(path)?;
        if let Some(Node::Capsule { capsule }) = self.overlay.get(&key) {
            return self.serialise_capsule(&key, capsule).map(Some);
        }
        match self.content_of(&key)? {
            Some(c) => self.read_content(&c).map(Some),
            None => Ok(None),
        }
    }

    /// The bytes of one path as a game folder would hold them (for the
    /// oracle diff): [`VirtualInstall::read`].
    ///
    /// # Errors
    ///
    /// As [`VirtualInstall::read`].
    pub fn materialize(&self, path: &str) -> Result<Option<Vec<u8>>, VfsError> {
        self.read(path)
    }

    /// Stores bytes as a blob and returns its content.
    pub fn put_blob(&mut self, bytes: Vec<u8>) -> Content {
        self.blobs.put(bytes)
    }

    /// Content pointing at a file outside the install (hashed now).
    ///
    /// # Errors
    ///
    /// The file cannot be read.
    pub fn external(path: &Path) -> Result<Content, VfsError> {
        let mut f =
            fs::File::open(path).map_err(io_err(format!("cannot open {}", path.display())))?;
        let mut hasher = Sha256::new();
        let mut buf = vec![0u8; 1 << 16];
        let mut len = 0u64;
        loop {
            let n = f
                .read(&mut buf)
                .map_err(io_err(format!("cannot read {}", path.display())))?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
            len += n as u64;
        }
        Ok(Content {
            source: Source::External {
                path: path.to_string_lossy().replace('\\', "/"),
            },
            offset: 0,
            len,
            sha256: Some(hex(&hasher.finalize())),
        })
    }

    /// Writes bytes to a path (as a blob).
    ///
    /// # Errors
    ///
    /// An invalid path.
    pub fn write(&mut self, path: &str, bytes: Vec<u8>) -> Result<(), VfsError> {
        let content = self.put_blob(bytes);
        self.write_content(path, content)
    }

    /// Points a path at content (replacing a capsule wholesale too).
    ///
    /// # Errors
    ///
    /// An invalid path.
    pub fn write_content(&mut self, path: &str, content: Content) -> Result<(), VfsError> {
        self.overlay
            .insert(normalize(path)?, Node::File { content });
        Ok(())
    }

    /// Removes a path from the virtual install.
    ///
    /// # Errors
    ///
    /// An invalid path.
    pub fn delete(&mut self, path: &str) -> Result<(), VfsError> {
        let key = normalize(path)?;
        if self.base.contains_key(&key) {
            self.overlay.insert(key, Node::Deleted);
        } else {
            self.overlay.remove(&key);
        }
        Ok(())
    }

    /// Moves a file (used for `!OverrideType=rename`).
    ///
    /// # Errors
    ///
    /// An invalid path or a missing source.
    pub fn rename(&mut self, from: &str, to: &str) -> Result<(), VfsError> {
        let key = normalize(from)?;
        let node = match self.overlay.get(&key) {
            Some(Node::Capsule { capsule }) => Node::Capsule {
                capsule: capsule.clone(),
            },
            _ => Node::File {
                content: self
                    .content_of(&key)?
                    .ok_or_else(|| VfsError::Path(from.to_owned()))?,
            },
        };
        self.overlay.insert(normalize(to)?, node);
        self.delete(&key)
    }

    // ------------------------------------------------------------ capsules

    fn index_capsule(&self, path: &str, c: &Content) -> Result<CapsuleNode, VfsError> {
        let arch = |e: cotoroid_formats::archive::ArchiveError| VfsError::Archive {
            path: path.to_owned(),
            message: e.to_string(),
        };
        let whole_file = c.offset == 0 && !matches!(c.source, Source::Blob { .. });
        let (mut node, entries): (CapsuleNode, Vec<(ResRef16, u16, u32, u32)>) = if whole_file {
            let file = self.file_of(&c.source)?;
            let mut f =
                fs::File::open(&file).map_err(io_err(format!("cannot open {}", file.display())))?;
            let mut sig = [0u8; 4];
            f.read_exact(&mut sig)
                .map_err(io_err(format!("cannot read {}", file.display())))?;
            f.seek(SeekFrom::Start(0))
                .map_err(io_err(format!("cannot seek {}", file.display())))?;
            if &sig == b"RIM " {
                let idx = RimIndex::parse_from(&mut f).map_err(arch)?;
                (
                    CapsuleNode::empty(CapsuleKind::Rim),
                    idx.entries
                        .iter()
                        .map(|e| (e.resref, e.res_type, e.offset, e.size))
                        .collect(),
                )
            } else {
                let idx = ErfIndex::parse_from(&mut f).map_err(arch)?;
                (
                    header_node(&idx.header),
                    idx.entries
                        .iter()
                        .map(|e| (e.resref, e.res_type, e.offset, e.size))
                        .collect(),
                )
            }
        } else {
            let bytes = self.read_content(c)?;
            if bytes.starts_with(b"RIM ") {
                let idx = RimIndex::parse(&bytes).map_err(arch)?;
                (
                    CapsuleNode::empty(CapsuleKind::Rim),
                    idx.entries
                        .iter()
                        .map(|e| (e.resref, e.res_type, e.offset, e.size))
                        .collect(),
                )
            } else {
                let idx = ErfIndex::parse(&bytes).map_err(arch)?;
                (
                    header_node(&idx.header),
                    idx.entries
                        .iter()
                        .map(|e| (e.resref, e.res_type, e.offset, e.size))
                        .collect(),
                )
            }
        };
        node.entries = entries
            .into_iter()
            .map(|(resref, res_type, offset, size)| CapsuleEntry {
                resref: cotoroid_formats::text::decode(resref.as_bytes()).to_lowercase(),
                res_type,
                content: Content {
                    source: c.source.clone(),
                    offset: c.offset + u64::from(offset),
                    len: u64::from(size),
                    sha256: None,
                },
            })
            .collect();
        Ok(node)
    }

    /// The entry list of the capsule at `path`, wherever it lives; `None`
    /// when there is no capsule there.
    ///
    /// # Errors
    ///
    /// An invalid path, I/O, or a malformed archive.
    pub fn capsule_entries(&self, path: &str) -> Result<Option<CapsuleNode>, VfsError> {
        let key = normalize(path)?;
        if let Some(Node::Capsule { capsule }) = self.overlay.get(&key) {
            return Ok(Some(capsule.clone()));
        }
        match self.content_of(&key)? {
            Some(c) => self.index_capsule(&key, &c).map(Some),
            None => Ok(None),
        }
    }

    /// True when the capsule holds `resref.type`.
    ///
    /// # Errors
    ///
    /// As [`VirtualInstall::capsule_entries`].
    pub fn capsule_contains(
        &self,
        path: &str,
        resref: &str,
        res_type: u16,
    ) -> Result<bool, VfsError> {
        Ok(self
            .capsule_entries(path)?
            .is_some_and(|c| c.find(resref, res_type).is_some()))
    }

    /// Reads one entry of a capsule (`None` when the capsule or the entry is missing).
    ///
    /// # Errors
    ///
    /// As [`VirtualInstall::capsule_entries`].
    pub fn capsule_read(
        &self,
        path: &str,
        resref: &str,
        res_type: u16,
    ) -> Result<Option<Vec<u8>>, VfsError> {
        let Some(capsule) = self.capsule_entries(path)? else {
            return Ok(None);
        };
        match capsule.find(resref, res_type) {
            Some(e) => self.read_content(&e.content).map(Some),
            None => Ok(None),
        }
    }

    fn capsule_mut(&mut self, path: &str) -> Result<&mut CapsuleNode, VfsError> {
        let key = normalize(path)?;
        if !matches!(self.overlay.get(&key), Some(Node::Capsule { .. })) {
            let node = self
                .capsule_entries(&key)?
                .ok_or_else(|| VfsError::NoCapsule(key.clone()))?;
            self.overlay
                .insert(key.clone(), Node::Capsule { capsule: node });
        }
        match self.overlay.get_mut(&key) {
            Some(Node::Capsule { capsule }) => Ok(capsule),
            _ => Err(VfsError::NoCapsule(key)),
        }
    }

    /// Writes one entry of an existing capsule.
    ///
    /// # Errors
    ///
    /// A missing capsule, I/O, or a malformed archive.
    pub fn capsule_write_content(
        &mut self,
        path: &str,
        resref: &str,
        res_type: u16,
        content: Content,
    ) -> Result<(), VfsError> {
        self.capsule_mut(path)?.set(resref, res_type, content);
        Ok(())
    }

    /// Writes bytes as one entry of an existing capsule.
    ///
    /// # Errors
    ///
    /// As [`VirtualInstall::capsule_write_content`].
    pub fn capsule_write(
        &mut self,
        path: &str,
        resref: &str,
        res_type: u16,
        bytes: Vec<u8>,
    ) -> Result<(), VfsError> {
        let content = self.put_blob(bytes);
        self.capsule_write_content(path, resref, res_type, content)
    }

    /// Builds `modules/<root>.mod` from `<root>.rim` and `<root>_s.rim`
    /// (PyKotor `rim_to_mod`, KotOR I: no `_dlg.erf`).
    ///
    /// # Errors
    ///
    /// A missing `<root>.rim`, I/O, or a malformed archive.
    pub fn build_mod_from_rims(&mut self, path: &str) -> Result<(), VfsError> {
        let key = normalize(path)?;
        let root = module_root(&key);
        let dir = key.rsplit_once('/').map_or("", |(d, _)| d);
        let rim_path = |suffix: &str| {
            if dir.is_empty() {
                format!("{root}{suffix}.rim")
            } else {
                format!("{dir}/{root}{suffix}.rim")
            }
        };
        let main = rim_path("");
        let mut node = CapsuleNode::empty(CapsuleKind::Mod);
        let first = self
            .capsule_entries(&main)?
            .ok_or_else(|| VfsError::NoCapsule(main.clone()))?;
        for e in first.entries {
            node.set(&e.resref, e.res_type, e.content);
        }
        if let Some(s) = self.capsule_entries(&rim_path("_s"))? {
            for e in s.entries {
                node.set(&e.resref, e.res_type, e.content);
            }
        }
        self.overlay.insert(key, Node::Capsule { capsule: node });
        Ok(())
    }

    fn serialise_capsule(&self, path: &str, capsule: &CapsuleNode) -> Result<Vec<u8>, VfsError> {
        let arch = |e: cotoroid_formats::archive::ArchiveError| VfsError::Archive {
            path: path.to_owned(),
            message: e.to_string(),
        };
        let mut items = Vec::with_capacity(capsule.entries.len());
        for e in &capsule.entries {
            let resref =
                ResRef16::new(&e.resref).map_err(|_| VfsError::BadResource(e.resref.clone()))?;
            items.push((resref, e.res_type, self.read_content(&e.content)?));
        }
        if capsule.kind == CapsuleKind::Rim {
            let mut rim = Rim::default();
            for (r, t, d) in items {
                rim.push(r, t, d);
            }
            return rim.to_bytes().map_err(arch);
        }
        let kind = match capsule.kind {
            CapsuleKind::Mod => ErfKind::Mod,
            CapsuleKind::Sav => ErfKind::Sav,
            CapsuleKind::Hak => ErfKind::Hak,
            _ => ErfKind::Erf,
        };
        let mut erf = Erf::new(kind);
        erf.header.build_year = capsule.build_year;
        erf.header.build_day = capsule.build_day;
        erf.header.description_strref = capsule.description_strref;
        for (r, t, d) in items {
            erf.push(r, t, d);
        }
        erf.to_bytes().map_err(arch)
    }

    // ------------------------------------------------------------ index

    /// The overlay as an index.
    #[must_use]
    pub fn index(&self, fingerprint: &str, base_digest: &str) -> ResolvedIndex {
        ResolvedIndex {
            version: INDEX_VERSION,
            fingerprint: fingerprint.to_owned(),
            base_root: self.base_root.to_string_lossy().replace('\\', "/"),
            base_digest: base_digest.to_owned(),
            files: self.overlay.clone(),
        }
    }

    /// The index as pretty JSON (deterministic: sorted maps, ordered lists).
    ///
    /// # Errors
    ///
    /// Serialisation failure (not expected).
    pub fn index_json(&self, fingerprint: &str, base_digest: &str) -> Result<String, VfsError> {
        serde_json::to_string_pretty(&self.index(fingerprint, base_digest))
            .map_err(|e| VfsError::Serialise(e.to_string()))
    }

    /// Blob hashes the overlay references.
    fn referenced_blobs(&self) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        let mut add = |c: &Content| {
            if let Source::Blob { sha256 } = &c.source {
                out.insert(sha256.clone());
            }
        };
        for node in self.overlay.values() {
            match node {
                Node::File { content } => add(content),
                Node::Capsule { capsule } => capsule.entries.iter().for_each(|e| add(&e.content)),
                Node::Deleted => {}
            }
        }
        out
    }

    /// Writes the referenced blobs and `<dir>/index.json`; returns the index path.
    ///
    /// # Errors
    ///
    /// I/O errors.
    pub fn save_index(
        &self,
        dir: &Path,
        fingerprint: &str,
        base_digest: &str,
    ) -> Result<PathBuf, VfsError> {
        self.blobs.flush(&self.referenced_blobs())?;
        fs::create_dir_all(dir).map_err(io_err(format!("cannot create {}", dir.display())))?;
        let path = dir.join("index.json");
        let tmp = dir.join("index.json.partial");
        fs::write(&tmp, self.index_json(fingerprint, base_digest)?)
            .map_err(io_err(format!("cannot write {}", tmp.display())))?;
        fs::rename(&tmp, &path).map_err(io_err(format!("cannot write {}", path.display())))?;
        Ok(path)
    }
}

fn header_node(h: &ErfHeader) -> CapsuleNode {
    CapsuleNode {
        kind: CapsuleKind::of_erf(h.kind),
        build_year: h.build_year,
        build_day: h.build_day,
        description_strref: h.description_strref,
        entries: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn erf(kind: ErfKind, items: &[(&str, &str, &[u8])]) -> Vec<u8> {
        let mut e = Erf::new(kind);
        for (r, ext, d) in items {
            e.push(
                ResRef16::new(r).unwrap(),
                res_type_of(ext).unwrap(),
                d.to_vec(),
            );
        }
        e.to_bytes().unwrap()
    }

    fn rim(items: &[(&str, &str, &[u8])]) -> Vec<u8> {
        let mut e = Rim::default();
        for (r, ext, d) in items {
            e.push(
                ResRef16::new(r).unwrap(),
                res_type_of(ext).unwrap(),
                d.to_vec(),
            );
        }
        e.to_bytes().unwrap()
    }

    fn base() -> (tempfile::TempDir, VirtualInstall) {
        let dir = tempfile::tempdir().unwrap();
        let b = dir.path().join("base");
        fs::create_dir_all(b.join("Override")).unwrap();
        fs::create_dir_all(b.join("Modules")).unwrap();
        fs::write(b.join("Override/A.tga"), b"tga").unwrap();
        fs::write(b.join("dialog.tlk"), b"tlk").unwrap();
        fs::write(
            b.join("Modules/m01.rim"),
            rim(&[("area", "are", b"are0"), ("x", "dlg", b"dlg0")]),
        )
        .unwrap();
        fs::write(
            b.join("Modules/m01_s.rim"),
            rim(&[("x", "dlg", b"dlg1"), ("y", "utc", b"utc")]),
        )
        .unwrap();
        fs::write(
            b.join("Modules/e.erf"),
            erf(ErfKind::Erf, &[("t", "tpc", b"tpc")]),
        )
        .unwrap();
        let vi = VirtualInstall::open(&b, &dir.path().join("cache")).unwrap();
        (dir, vi)
    }

    #[test]
    fn paths_normalise_and_refuse_escapes() {
        assert_eq!(normalize("Override\\A.TGA").unwrap(), "override/a.tga");
        assert_eq!(normalize("./dialog.tlk").unwrap(), "dialog.tlk");
        assert!(normalize("..\\x").is_err());
        assert!(normalize("C:\\x").is_err());
        assert!(normalize("").is_err());
        assert_eq!(module_root("modules/Tar_M02aa_s.rim"), "tar_m02aa");
        assert_eq!(resource_ident("Foo.DLG").unwrap(), ("foo".to_owned(), 2029));
        assert!(resource_ident("x.zzz").is_err());
        assert!(resource_ident("a_name_longer_than_16.dlg").is_err());
    }

    #[test]
    fn files_read_write_delete_and_list() {
        let (_d, mut vi) = base();
        assert!(vi.exists("override/a.tga"));
        assert_eq!(vi.read("OVERRIDE/a.TGA").unwrap().unwrap(), b"tga");
        vi.write("override/b.tpc", b"new".to_vec()).unwrap();
        assert_eq!(
            vi.list_dir("override"),
            ["override/a.tga", "override/b.tpc"]
        );
        vi.delete("override/a.tga").unwrap();
        assert!(!vi.exists("override/a.tga"));
        assert_eq!(vi.list_dir("Override"), ["override/b.tpc"]);
        vi.rename("override/b.tpc", "override/old_b.tpc").unwrap();
        assert_eq!(vi.list_dir("override"), ["override/old_b.tpc"]);
        assert!(!vi.overlay().contains_key("override/b.tpc"));
    }

    #[test]
    fn base_capsules_are_read_in_place_and_copied_on_write() {
        let (_d, mut vi) = base();
        assert_eq!(
            vi.capsule_read("modules/e.erf", "t", 3007)
                .unwrap()
                .unwrap(),
            b"tpc"
        );
        assert!(vi.overlay().is_empty());
        vi.capsule_write("modules/e.erf", "new", 2029, b"dlg".to_vec())
            .unwrap();
        vi.capsule_write("modules/e.erf", "T", 3007, b"tpc2".to_vec())
            .unwrap();
        let node = vi.capsule_entries("modules/e.erf").unwrap().unwrap();
        assert_eq!(node.entries.len(), 2);
        let bytes = vi.materialize("modules/e.erf").unwrap().unwrap();
        let back = Erf::parse(&bytes).unwrap();
        assert_eq!(back.header.kind, ErfKind::Erf);
        assert_eq!(back.resources[0].data, b"tpc2");
        assert_eq!(back.resources[1].data, b"dlg");
        assert!(matches!(
            vi.capsule_write("modules/none.mod", "a", 2029, vec![]),
            Err(VfsError::NoCapsule(_))
        ));
    }

    #[test]
    fn a_mod_is_built_from_rims() {
        let (_d, mut vi) = base();
        assert!(!vi.exists("modules/m01.mod"));
        vi.build_mod_from_rims("modules/m01.mod").unwrap();
        let node = vi.capsule_entries("modules/m01.mod").unwrap().unwrap();
        assert_eq!(node.kind, CapsuleKind::Mod);
        let names: Vec<_> = node
            .entries
            .iter()
            .map(|e| (e.resref.as_str(), e.res_type))
            .collect();
        assert_eq!(names, [("area", 2012), ("x", 2029), ("y", 2027)]);
        assert_eq!(
            vi.capsule_read("modules/m01.mod", "x", 2029)
                .unwrap()
                .unwrap(),
            b"dlg1"
        );
        // Untouched entries point into the base rims.
        assert!(matches!(
            node.entries[0].content.source,
            Source::Base { .. }
        ));
        assert!(vi.build_mod_from_rims("modules/zz.mod").is_err());
    }

    #[test]
    fn a_wholesale_capsule_file_reads_as_a_capsule() {
        let (d, mut vi) = base();
        let ext = d.path().join("x.mod");
        fs::write(&ext, erf(ErfKind::Mod, &[("a", "utc", b"one")])).unwrap();
        vi.write_content("modules/x.mod", VirtualInstall::external(&ext).unwrap())
            .unwrap();
        assert!(vi.capsule_contains("modules/x.mod", "a", 2027).unwrap());
        vi.capsule_write("modules/x.mod", "b", 2027, b"two".to_vec())
            .unwrap();
        let back = Erf::parse(&vi.materialize("modules/x.mod").unwrap().unwrap()).unwrap();
        assert_eq!(back.header.kind, ErfKind::Mod);
        assert_eq!(back.resources.len(), 2);
        assert_eq!(back.resources[0].data, b"one");
    }

    #[test]
    fn index_is_deterministic_and_blobs_are_saved() {
        let (d, mut vi) = base();
        vi.write("override/z.2da", b"z".to_vec()).unwrap();
        vi.write("override/a.2da", b"a".to_vec()).unwrap();
        vi.write("override/tmp.2da", b"gone".to_vec()).unwrap();
        vi.delete("override/tmp.2da").unwrap();
        vi.build_mod_from_rims("modules/m01.mod").unwrap();
        let one = vi.index_json("fp", "digest").unwrap();
        assert_eq!(one, vi.index_json("fp", "digest").unwrap());
        let keys: Vec<_> = vi.overlay().keys().cloned().collect();
        assert_eq!(
            keys,
            ["modules/m01.mod", "override/a.2da", "override/z.2da"]
        );
        let out = d.path().join("cache/mods/resolved/fp");
        let path = vi.save_index(&out, "fp", "digest").unwrap();
        assert_eq!(fs::read_to_string(path).unwrap(), one);
        let blobs = d.path().join("cache/mods/blobs");
        let count = walk_count(&blobs);
        assert_eq!(count, 2, "only referenced blobs are written");
        let parsed: ResolvedIndex = serde_json::from_str(&one).unwrap();
        assert_eq!(parsed.files.len(), 3);
    }

    fn walk_count(dir: &Path) -> usize {
        fs::read_dir(dir)
            .map(|rd| {
                rd.flatten()
                    .map(|e| {
                        if e.path().is_dir() {
                            walk_count(&e.path())
                        } else {
                            1
                        }
                    })
                    .sum()
            })
            .unwrap_or(0)
    }
}
