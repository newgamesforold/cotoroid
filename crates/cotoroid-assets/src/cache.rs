// SPDX-License-Identifier: GPL-3.0-or-later

//! The on-disk cache: layout, fingerprint and the provenance index
//! (ADR-0004).
//!
//! ```text
//! <cache_root>/<profile>/assets/
//!   LATEST                       fingerprint of the newest cache (one line)
//!   <fingerprint>/
//!     stamp.json                 converter, profile, fingerprint inputs
//!     index.json                 provenance of every asset (see [`Index`])
//!     models/<resref>.glb
//!     textures/<resref>.dds                 2D and cube textures (v19)
//!     icons/<resref>.png                    item icons (lazy, PNG)
//! ```
//!
//! The fingerprint is a SHA-256 over the converter version, the profile, the
//! texture quality and a digest of the content: the hash manifest of the
//! install under `private/manifests/` when there is one, otherwise a digest of
//! the sorted (path, size) list of every file in the install. For the
//! `k1-modded` profile the content digest is the applied mod-set fingerprint
//! (ADR-0004 section 25, ADR-0054 decision 10), so each mod set has its own
//! cache under `<cache_root>/k1-modded/assets/`. Changing any of
//! them selects a different directory, so a stale asset can never be mixed
//! into a newer cache. Inside one fingerprint directory, builds are
//! incremental: an asset whose winning source hash matches its index entry and
//! whose files exist is not converted again.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use cotoroid_resources::{ContentProfile, TextureQuality};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::convert::{Progress, STEP_REMOVE_OLD};
use crate::dds::StoredFormat;
use crate::model::ModelReport;
use crate::texture::{ColourSpace, TextureKind};
use crate::{AssetError, CONVERTER_NAME, CONVERTER_VERSION, sha256_hex};

/// Schema tag of `index.json`.
pub const INDEX_FORMAT: &str = "cotoroid-asset-cache-index/1";

/// How the content part of the fingerprint was obtained.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum ContentDigest {
    /// The SHA-256 of the install's hash manifest (`private/manifests/*.sha256`).
    Manifest {
        /// File name of the manifest.
        file: String,
        /// SHA-256 of the manifest file.
        sha256: String,
    },
    /// No manifest: SHA-256 of the sorted `path TAB size` lines of the install.
    Stat {
        /// Files counted.
        files: usize,
        /// SHA-256 of the listing.
        sha256: String,
    },
    /// The `k1-modded` profile: the applied mod-set fingerprint, which already
    /// digests the base install, the enabled mods and the patcher version
    /// (ADR-0054 decision 10).
    ModSet {
        /// The mod-set fingerprint (full SHA-256).
        sha256: String,
    },
}

impl ContentDigest {
    fn text(&self) -> String {
        match self {
            Self::Manifest { file, sha256 } => format!("manifest {file} {sha256}"),
            Self::Stat { files, sha256 } => format!("stat {files} {sha256}"),
            Self::ModSet { sha256 } => format!("modset {sha256}"),
        }
    }
}

/// A cache fingerprint and its inputs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fingerprint {
    /// First 16 hex digits of the SHA-256 over the inputs.
    pub id: String,
    /// Content digest.
    pub content: ContentDigest,
    /// Converter version.
    pub converter_version: u32,
    /// Profile id.
    pub profile: String,
    /// Texture quality (`high`, `medium`, `low`).
    pub texture_quality: String,
}

fn quality_label(q: TextureQuality) -> &'static str {
    match q {
        TextureQuality::High => "high",
        TextureQuality::Medium => "medium",
        TextureQuality::Low => "low",
    }
}

/// Lists the files under `dir` as (lowercase path below the install, size).
/// `rel` is the lowercase path of `dir`, for the listing only: folders are
/// opened as spelled on disk, which a case-sensitive filesystem requires.
fn walk_sizes(dir: &Path, rel: &str, out: &mut Vec<(String, u64)>) -> Result<(), AssetError> {
    let entries = std::fs::read_dir(dir).map_err(|e| AssetError::io("read dir", dir, &e))?;
    for entry in entries {
        let entry = entry.map_err(|e| AssetError::io("read dir", dir, &e))?;
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        let rel_path = if rel.is_empty() {
            name
        } else {
            format!("{rel}/{name}")
        };
        let ft = entry
            .file_type()
            .map_err(|e| AssetError::io("stat", &entry.path(), &e))?;
        if ft.is_dir() {
            walk_sizes(&entry.path(), &rel_path, out)?;
        } else if ft.is_file() {
            let len = entry
                .metadata()
                .map_err(|e| AssetError::io("stat", &entry.path(), &e))?
                .len();
            out.push((rel_path, len));
        }
    }
    Ok(())
}

/// Computes the fingerprint of a profile.
///
/// `manifest_root` is `private/manifests`; the manifest used is
/// `<install directory name>.sha256` in it. A profile with a mod set
/// (`k1-modded`) uses the applied set's fingerprint instead, and reads nothing
/// from the install.
///
/// # Errors
///
/// I/O errors reading the manifest or listing the install; for `k1-modded`, no
/// applied mod set.
pub fn fingerprint(
    profile: &ContentProfile,
    quality: TextureQuality,
    manifest_root: Option<&Path>,
) -> Result<Fingerprint, AssetError> {
    if let Some(set) = &profile.mod_set {
        let sha256 = set
            .fingerprint()
            .map_err(|e| AssetError::Resource(e.to_string()))?;
        return Ok(finish(profile, quality, ContentDigest::ModSet { sha256 }));
    }
    let manifest = manifest_root
        .zip(profile.install_root.file_name())
        .map(|(m, n)| {
            let file = format!("{}.sha256", n.to_string_lossy());
            (m.join(&file), file)
        });
    let content = match manifest {
        Some((path, file)) if path.is_file() => {
            let bytes = std::fs::read(&path).map_err(|e| AssetError::io("read", &path, &e))?;
            ContentDigest::Manifest {
                file,
                sha256: sha256_hex(&bytes),
            }
        }
        _ => {
            let mut files = Vec::new();
            walk_sizes(&profile.install_root, "", &mut files)?;
            files.sort();
            let text: String = files.iter().map(|(p, s)| format!("{p}\t{s}\n")).collect();
            ContentDigest::Stat {
                files: files.len(),
                sha256: sha256_hex(text.as_bytes()),
            }
        }
    };
    Ok(finish(profile, quality, content))
}

fn finish(
    profile: &ContentProfile,
    quality: TextureQuality,
    content: ContentDigest,
) -> Fingerprint {
    let profile_id = profile.id.to_string();
    let q = quality_label(quality);
    let inputs = format!(
        "{CONVERTER_NAME}\nconverter {CONVERTER_VERSION}\nprofile {profile_id}\nquality {q}\n{}\n",
        content.text()
    );
    Fingerprint {
        id: sha256_hex(inputs.as_bytes()).chars().take(16).collect(),
        content,
        converter_version: CONVERTER_VERSION,
        profile: profile_id,
        texture_quality: q.to_owned(),
    }
}

/// The asset cache directory of a profile's current content
/// (`<cache_root>/<profile>/assets/<fingerprint>`) when it can be named
/// without reading the install: the `k1-modded` profile's, from the applied
/// set. `None` for the other profiles, whose frontends follow `LATEST`.
///
/// # Errors
///
/// A `k1-modded` profile with no applied mod set.
pub fn mod_set_cache_dir(
    cache_root: &Path,
    profile: &ContentProfile,
    quality: TextureQuality,
) -> Result<Option<PathBuf>, AssetError> {
    if profile.mod_set.is_none() {
        return Ok(None);
    }
    let fp = fingerprint(profile, quality, None)?;
    Ok(Some(
        CacheLayout::new(cache_root, &profile.id.to_string(), &fp.id).dir(),
    ))
}

/// What [`remove_superseded`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SupersededReport {
    /// Fingerprint directories (and leftover tombstones) removed.
    pub removed: usize,
    /// Bytes they held (best effort: files that could not be measured count 0).
    pub bytes_freed: u64,
    /// Directories that could not be removed, with the error. They are retried
    /// at the next call.
    pub failures: Vec<(PathBuf, String)>,
}

const TOMBSTONE_SUFFIX: &str = ".removing";

/// Every file under `dir`, and the bytes they hold.
fn files_under(dir: &Path) -> (Vec<PathBuf>, u64) {
    let (mut files, mut total) = (Vec::new(), 0u64);
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.filter_map(Result::ok) {
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_dir() {
                stack.push(e.path());
            } else {
                total += e.metadata().map_or(0, |m| m.len());
                files.push(e.path());
            }
        }
    }
    (files, total)
}

/// Removes every fingerprint directory of `profile`'s asset cache except
/// `keep` (`<cache_root>/<profile>/assets/*`), plus tombstones left by an
/// earlier failed removal. `LATEST`, plain files and everything outside that
/// folder are never touched.
///
/// Each directory is first renamed to `.<name>.removing`, so a half-deleted
/// directory is never mistaken for a cache; it is then deleted. Best effort: a
/// directory that cannot be removed (on Windows, a file open by the running
/// game) is listed in [`SupersededReport::failures`] and retried next call.
///
/// A `keep` that is not a plain directory name (empty, `.`, `..`, or with a
/// separator) removes nothing and returns an error.
///
/// # Errors
///
/// [`AssetError::Resource`] for a bad `keep`.
pub fn remove_superseded(
    cache_root: &Path,
    profile: &str,
    keep: &str,
) -> Result<SupersededReport, AssetError> {
    remove_superseded_with_progress(cache_root, profile, keep, &Progress::new())
}

/// As [`remove_superseded`], reporting through `progress` and stopping early
/// when it is cancelled. Runs on worker threads of its own, which have all
/// ended when it returns.
///
/// # Errors
///
/// As [`remove_superseded`]; [`AssetError::Cancelled`] after
/// [`Progress::cancel`]. What is left is a tombstone, removed at the next call.
pub fn remove_superseded_with_progress(
    cache_root: &Path,
    profile: &str,
    keep: &str,
    progress: &Progress,
) -> Result<SupersededReport, AssetError> {
    let plain = !keep.is_empty()
        && keep != "."
        && keep != ".."
        && !keep.contains(['/', '\\', ':', '\0'])
        && !keep.ends_with(TOMBSTONE_SUFFIX);
    if !plain {
        return Err(AssetError::Resource(format!(
            "not a cache fingerprint name: {keep:?}"
        )));
    }
    let mut report = SupersededReport::default();
    let base = cache_root.join(profile).join("assets");
    let Ok(rd) = std::fs::read_dir(&base) else {
        return Ok(report);
    };
    let mut entries: Vec<_> = rd.filter_map(Result::ok).collect();
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for e in entries {
        let Ok(ft) = e.file_type() else { continue };
        if !ft.is_dir() || ft.is_symlink() {
            continue;
        }
        let name = e.file_name();
        let Some(name) = name.to_str() else { continue };
        let is_tomb = name.starts_with('.') && name.ends_with(TOMBSTONE_SUFFIX);
        if name == keep {
            continue;
        }
        if progress.is_cancelled() {
            return Err(AssetError::Cancelled);
        }
        let path = e.path();
        let tomb = if is_tomb {
            path.clone()
        } else {
            base.join(format!(".{name}{TOMBSTONE_SUFFIX}"))
        };
        if !is_tomb && let Err(err) = std::fs::rename(&path, &tomb) {
            report.failures.push((path, err.to_string()));
            continue;
        }
        progress.begin_step(STEP_REMOVE_OLD, 0);
        let (files, bytes) = files_under(&tomb);
        progress.begin_step(STEP_REMOVE_OLD, files.len());
        crate::workers::on_own_workers(|| {
            files.par_iter().for_each(|f| {
                if !progress.is_cancelled() {
                    // One that stays is reported by the removal of the folder.
                    let _ = std::fs::remove_file(f);
                    progress.tick();
                }
            });
        })?;
        if progress.is_cancelled() {
            return Err(AssetError::Cancelled);
        }
        match std::fs::remove_dir_all(&tomb) {
            Ok(()) => {
                report.removed += 1;
                report.bytes_freed += bytes;
            }
            Err(err) => report.failures.push((tomb, err.to_string())),
        }
    }
    Ok(report)
}

/// The file-name stem for a resref: lowercase letters, digits, `_` and `-` are
/// kept, every other byte becomes `%xx`, and a stem that is a Windows device
/// name gets a leading `%`. The mapping is injective, so two resrefs never
/// share a file.
#[must_use]
pub fn file_stem(resref: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(resref.len());
    for b in resref.bytes() {
        if b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-' {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02x}");
        }
    }
    const DEVICES: [&str; 6] = ["con", "prn", "aux", "nul", "com", "lpt"];
    let device = DEVICES.contains(&out.as_str())
        || ((out.starts_with("com") || out.starts_with("lpt"))
            && out.len() == 4
            && out.as_bytes().get(3).is_some_and(u8::is_ascii_digit));
    if device {
        out.insert(0, '%');
    }
    out
}

/// Paths of a cache.
#[derive(Debug, Clone)]
pub struct CacheLayout {
    base: PathBuf,
    fingerprint: String,
}

impl CacheLayout {
    /// The layout for `fingerprint` of `profile` under `cache_root`.
    #[must_use]
    pub fn new(cache_root: &Path, profile: &str, fingerprint: &str) -> Self {
        Self {
            base: cache_root.join(profile).join("assets"),
            fingerprint: fingerprint.to_owned(),
        }
    }

    /// The layout whose fingerprint directory is `dir` (`<base>/<id>`), as a
    /// frontend holds it after reading `LATEST`. `None` for a path without a
    /// parent or a final name.
    #[must_use]
    pub fn from_fingerprint_dir(dir: &Path) -> Option<Self> {
        let fingerprint = dir.file_name()?.to_str()?.to_owned();
        let base = dir.parent()?.to_path_buf();
        Some(Self { base, fingerprint })
    }

    /// The directory of this fingerprint.
    #[must_use]
    pub fn dir(&self) -> PathBuf {
        self.base.join(&self.fingerprint)
    }

    /// `<dir>/models`.
    #[must_use]
    pub fn models_dir(&self) -> PathBuf {
        self.dir().join("models")
    }

    /// `<dir>/textures`.
    #[must_use]
    pub fn textures_dir(&self) -> PathBuf {
        self.dir().join("textures")
    }

    /// `<dir>/index.json`.
    #[must_use]
    pub fn index_path(&self) -> PathBuf {
        self.dir().join("index.json")
    }

    /// `<dir>/stamp.json`.
    #[must_use]
    pub fn stamp_path(&self) -> PathBuf {
        self.dir().join("stamp.json")
    }

    /// `<cache_root>/<profile>/assets/LATEST`.
    #[must_use]
    pub fn latest_path(&self) -> PathBuf {
        self.base.join("LATEST")
    }

    /// The relative path (inside [`CacheLayout::dir`]) of a model.
    #[must_use]
    pub fn model_rel(resref: &str) -> String {
        format!("models/{}.glb", file_stem(resref))
    }

    /// The relative paths of a texture's files. Since converter version 19
    /// there is exactly one, `textures/<stem>.dds`, for a 2D texture and for
    /// a cube map alike (six faces inside the DDS).
    #[must_use]
    pub fn texture_rels(resref: &str, _kind: TextureKind) -> Vec<String> {
        vec![format!("textures/{}.dds", file_stem(resref))]
    }

    /// `<dir>/stunts/v1`.
    #[must_use]
    pub fn stunts_dir(&self) -> PathBuf {
        self.dir().join("stunts").join("v1")
    }

    /// The relative path (inside [`CacheLayout::dir`]) of a stunt variant.
    #[must_use]
    pub fn stunt_rel(body: &str, stunt: &str) -> String {
        format!("stunts/v1/{}__{}.glb", file_stem(body), file_stem(stunt))
    }

    /// The absolute path of a relative cache path.
    #[must_use]
    pub fn abs(&self, rel: &str) -> PathBuf {
        self.dir().join(rel)
    }
}

/// Where the winning copy of a resource came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceInfo {
    /// Resource key (`name.ext`).
    pub key: String,
    /// The winning layer.
    pub layer: String,
    /// The winning provider id.
    pub provider: String,
    /// Size of the winning entry in bytes.
    pub size: u64,
    /// SHA-256 of the winning entry.
    pub sha256: String,
    /// Providers that also hold the key (shadowed copies).
    pub shadowed: Vec<String>,
}

/// Index entry of a converted model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelEntry {
    /// Path of the `.glb` relative to the cache directory.
    pub file: String,
    /// Size of the `.glb`.
    pub bytes: u64,
    /// SHA-256 of the `.glb`.
    pub sha256: String,
    /// The MDL's provenance.
    pub source: SourceInfo,
    /// The MDX's provenance (absent when the model has none).
    pub mdx: Option<SourceInfo>,
    /// Texture resrefs the model uses.
    pub textures: Vec<String>,
    /// Supermodel resref, if any.
    pub supermodel: Option<String>,
    /// The whole supermodel chain, nearest first (empty without a supermodel).
    #[serde(default)]
    pub supermodel_chain: Vec<String>,
    /// The provenance of each supermodel in the chain, in chain order.
    #[serde(default)]
    pub supermodel_sources: Vec<SourceInfo>,
    /// Why the chain could not be followed (a cycle, too deep, a missing
    /// supermodel), if it could not.
    #[serde(default)]
    pub supermodel_error: Option<String>,
    /// (converter version 16) The model's textures that were not in the
    /// resource stack when it was converted (no link to them in the `.glb`),
    /// sorted. A cached model is reused only while this is still the stack's
    /// answer, so a texture that appears later (another module's capsule) gets
    /// its link.
    #[serde(default)]
    pub unavailable_textures: Vec<String>,
    /// What was and was not converted.
    pub report: ModelReport,
}

/// Index entry of a converted texture.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextureEntry {
    /// The DDS path relative to the cache directory (one file, also for a
    /// cube map).
    pub files: Vec<String>,
    /// 2D or cube.
    pub kind: TextureKind,
    /// Width of the stored top level (after any clamp).
    pub width: u32,
    /// Height of the stored top level.
    pub height: u32,
    /// Source format name.
    pub format: String,
    /// Whether the texture has an alpha channel (any alpha below 255).
    pub has_alpha: bool,
    /// Mip levels in the source.
    pub source_mips: u32,
    /// (v19) How the pixels are stored: `bc1`, `bc3`, `bc7` or `rgba8`.
    pub stored_format: StoredFormat,
    /// (v19) Mip levels written, top included (always a full chain).
    pub mips: u32,
    /// (v19) `srgb`, or `linear` for bump maps.
    pub colour_space: ColourSpace,
    /// (v19) Levels copied from the source; 0 when the texture was encoded.
    pub passthrough_mips: u32,
    /// (v19) Width of the source image (one face) before any clamp.
    pub source_width: u32,
    /// (v19) Height of the source image before any clamp.
    pub source_height: u32,
    /// Size of the DDS file.
    pub bytes: u64,
    /// TXI directives (key, value).
    pub txi: Vec<(String, String)>,
    /// TPC header alpha-test value.
    pub alpha_test: f32,
    /// The winning source's provenance.
    pub source: SourceInfo,
    /// (v20) The loose `.txi` of a TGA (the same resref, highest layer that
    /// holds one), whose directives are in `txi`. Always `None` for a TPC,
    /// which keeps only its embedded TXI until that is confirmed (ADR-0004
    /// section 27).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub txi_source: Option<SourceInfo>,
    /// The BC7 large-level preset's key label it was encoded with (ADR-0004
    /// section 39; empty for the default `ultra_fast`), for `assets prune`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub bc7_large: String,
}

/// (v15, ADR-0033) Index entry of a converted stunt animation variant.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StuntEntry {
    /// Path of the `.glb` relative to the cache directory (e.g. `stunts/v1/<body__stunt>.glb`).
    pub file: String,
    /// Size of the `.glb`.
    pub bytes: u64,
    /// SHA-256 of the `.glb`.
    pub sha256: String,
    /// Target body resref.
    pub body: String,
    /// Stunt source resref.
    pub stunt: String,
    /// Dependency digest over (CONVERTER_VERSION, body sha256, stunt sha256, supermodel sha256s).
    pub digest: String,
}

/// The provenance index of one cache directory.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Index {
    /// [`INDEX_FORMAT`].
    pub format: String,
    /// Converter name.
    pub converter: String,
    /// Converter version.
    pub converter_version: u32,
    /// Profile id.
    pub profile: String,
    /// Cache fingerprint.
    pub fingerprint: String,
    /// Texture quality of the stack the assets were resolved with.
    pub texture_quality: String,
    /// How the content digest was obtained.
    pub content: ContentDigest,
    /// Models by resref.
    pub models: BTreeMap<String, ModelEntry>,
    /// Stunt variants by `<body__stunt>`.
    #[serde(default)]
    pub stunts: BTreeMap<String, StuntEntry>,
    /// Textures by resref.
    pub textures: BTreeMap<String, TextureEntry>,
    /// Textures that a converted model names but the stack does not have.
    pub missing_textures: BTreeMap<String, Vec<String>>,
    /// Failed assets: `mdl:<resref>` or `tex:<resref>` to an error text.
    pub failures: BTreeMap<String, String>,
}

impl Index {
    /// An empty index for `fp`.
    #[must_use]
    pub fn new(fp: &Fingerprint) -> Self {
        Self {
            format: INDEX_FORMAT.to_owned(),
            converter: CONVERTER_NAME.to_owned(),
            converter_version: CONVERTER_VERSION,
            profile: fp.profile.clone(),
            fingerprint: fp.id.clone(),
            texture_quality: fp.texture_quality.clone(),
            content: fp.content.clone(),
            models: BTreeMap::new(),
            stunts: BTreeMap::new(),
            textures: BTreeMap::new(),
            missing_textures: BTreeMap::new(),
            failures: BTreeMap::new(),
        }
    }

    /// Loads the index of `layout`, or an empty one when there is none or it
    /// belongs to another converter version or fingerprint.
    ///
    /// # Errors
    ///
    /// Only I/O errors other than "not found"; an unparseable or foreign index
    /// starts a fresh one.
    pub fn load_or_new(layout: &CacheLayout, fp: &Fingerprint) -> Result<Self, AssetError> {
        let path = layout.index_path();
        match std::fs::read(&path) {
            Ok(bytes) => Ok(serde_json::from_slice::<Self>(&bytes)
                .ok()
                .filter(|i| {
                    i.format == INDEX_FORMAT
                        && i.converter_version == CONVERTER_VERSION
                        && i.fingerprint == fp.id
                })
                .unwrap_or_else(|| Self::new(fp))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::new(fp)),
            Err(e) => Err(AssetError::io("read", &path, &e)),
        }
    }

    /// Writes `index.json`, `stamp.json` and the `LATEST` pointer. Files are
    /// written next to their final name and renamed, so a reader never sees a
    /// half-written index.
    ///
    /// # Errors
    ///
    /// I/O or serialisation errors.
    pub fn save(&self, layout: &CacheLayout, fp: &Fingerprint) -> Result<(), AssetError> {
        let json = serde_json::to_vec_pretty(self).map_err(|e| AssetError::Index(e.to_string()))?;
        write_atomic(&layout.index_path(), &json)?;
        let stamp = serde_json::to_vec_pretty(fp).map_err(|e| AssetError::Index(e.to_string()))?;
        write_atomic(&layout.stamp_path(), &stamp)?;
        write_atomic(&layout.latest_path(), format!("{}\n", fp.id).as_bytes())
    }
}

/// Writes a file through a temporary name in the same directory, creating the
/// directory first.
///
/// # Errors
///
/// I/O errors.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), AssetError> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| AssetError::io("create dir", dir, &e))?;
    }
    // A unique temporary name, so two builds writing the same file (the
    // `LATEST` pointer of a profile is shared by all its fingerprints) never
    // share one temporary. Windows can refuse a rename onto a file another
    // process has just opened: retry briefly.
    let tmp = crate::store::unique_tmp(path);
    std::fs::write(&tmp, bytes).map_err(|e| AssetError::io("write", &tmp, &e))?;
    let mut last = None;
    for attempt in 0..8_u64 {
        match std::fs::rename(&tmp, path) {
            Ok(()) => return Ok(()),
            Err(e) => last = Some(e),
        }
        std::thread::sleep(std::time::Duration::from_millis(10 * (attempt + 1)));
    }
    let _ = std::fs::remove_file(&tmp);
    Err(match last {
        Some(e) => AssetError::io("rename", path, &e),
        None => AssetError::Index("rename retry loop did not run".into()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_resources::ProfileId;

    fn profile(root: &Path) -> ContentProfile {
        ContentProfile {
            id: ProfileId::K1Patched,
            install_root: root.to_path_buf(),
            language: "en".into(),
            k1cp_version: None,
            k1cp_hotfix: None,
            mod_set: None,
        }
    }

    fn mk_fp(root: &Path, profile: &str, name: &str, bytes: usize) {
        let d = root.join(profile).join("assets").join(name);
        std::fs::create_dir_all(d.join("models")).unwrap();
        std::fs::write(d.join("models/a.glb"), vec![0u8; bytes]).unwrap();
    }

    #[test]
    fn fingerprint_reads_mixed_case_folders_and_ignores_their_case() {
        let lower = tempfile::tempdir().unwrap();
        let mixed = tempfile::tempdir().unwrap();
        for (root, folder, file) in [
            (lower.path(), "override/sub", "a.tpc"),
            (mixed.path(), "Override/Sub", "A.TPC"),
        ] {
            let d = root.join(folder);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join(file), [0u8; 3]).unwrap();
        }
        let fp = |root: &Path| fingerprint(&profile(root), TextureQuality::High, None).unwrap();
        let mixed = fp(mixed.path());
        assert!(matches!(
            mixed.content,
            ContentDigest::Stat { files: 1, .. }
        ));
        assert_eq!(mixed, fp(lower.path()));
    }

    #[test]
    fn a_cancelled_removal_of_old_caches_is_finished_by_the_next() {
        let dir = tempfile::tempdir().unwrap();
        let r = dir.path();
        mk_fp(r, "k1-modded", "aaa", 10);
        mk_fp(r, "k1-modded", "keepme", 5);
        let progress = Progress::new();
        progress.cancel();
        let ended = remove_superseded_with_progress(r, "k1-modded", "keepme", &progress);
        assert!(matches!(ended, Err(AssetError::Cancelled)), "{ended:?}");
        progress.reset();
        let rep = remove_superseded_with_progress(r, "k1-modded", "keepme", &progress).unwrap();
        assert_eq!((rep.removed, rep.bytes_freed), (1, 10));
        assert_eq!((progress.done(), progress.total()), (1, 1));
        assert!(progress.is_tidying());
        assert!(r.join("k1-modded/assets/keepme/models/a.glb").is_file());
    }

    #[test]
    fn remove_superseded_keeps_keep_and_latest_and_other_profiles() {
        let dir = tempfile::tempdir().unwrap();
        let r = dir.path();
        mk_fp(r, "k1-modded", "aaa", 10);
        mk_fp(r, "k1-modded", "bbb", 20);
        mk_fp(r, "k1-modded", "keepme", 5);
        mk_fp(r, "k1-vanilla", "aaa", 7);
        std::fs::write(r.join("k1-modded/assets/LATEST"), "keepme").unwrap();
        std::fs::write(r.join("k1-modded/assets/stray.txt"), "x").unwrap();
        let rep = remove_superseded(r, "k1-modded", "keepme").unwrap();
        assert_eq!(rep.removed, 2);
        assert_eq!(rep.bytes_freed, 30);
        assert!(rep.failures.is_empty());
        let a = r.join("k1-modded/assets");
        assert!(a.join("keepme/models/a.glb").is_file());
        assert!(a.join("LATEST").is_file());
        assert!(a.join("stray.txt").is_file());
        assert!(!a.join("aaa").exists() && !a.join("bbb").exists());
        assert!(r.join("k1-vanilla/assets/aaa/models/a.glb").is_file());
    }

    #[test]
    fn remove_superseded_refuses_a_bad_keep_and_removes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let r = dir.path();
        mk_fp(r, "k1-modded", "aaa", 10);
        for bad in ["", ".", "..", "a/b", "a\\b", "..\\x"] {
            assert!(remove_superseded(r, "k1-modded", bad).is_err(), "{bad:?}");
        }
        assert!(r.join("k1-modded/assets/aaa").is_dir());
    }

    #[test]
    fn remove_superseded_cleans_a_tombstone_and_tolerates_a_missing_folder() {
        let dir = tempfile::tempdir().unwrap();
        let r = dir.path();
        assert_eq!(
            remove_superseded(r, "k1-modded", "k").unwrap(),
            SupersededReport::default()
        );
        mk_fp(r, "k1-modded", ".old.removing", 9);
        mk_fp(r, "k1-modded", "k", 1);
        let rep = remove_superseded(r, "k1-modded", "k").unwrap();
        assert_eq!(rep.removed, 1);
        assert!(!r.join("k1-modded/assets/.old.removing").exists());
        assert!(r.join("k1-modded/assets/k").is_dir());
    }
    #[test]
    fn fingerprint_follows_content_quality_and_manifest() {
        let dir = tempfile::tempdir().unwrap();
        let install = dir.path().join("inst");
        std::fs::create_dir_all(install.join("data")).unwrap();
        std::fs::write(install.join("data/a.bif"), b"12345").unwrap();
        let p = profile(&install);
        let a = fingerprint(&p, TextureQuality::High, None).unwrap();
        assert!(matches!(a.content, ContentDigest::Stat { files: 1, .. }));
        assert_eq!(a.id.len(), 16);
        assert_eq!(a, fingerprint(&p, TextureQuality::High, None).unwrap());
        assert_ne!(a.id, fingerprint(&p, TextureQuality::Low, None).unwrap().id);

        std::fs::write(install.join("data/a.bif"), b"123456").unwrap();
        let b = fingerprint(&p, TextureQuality::High, None).unwrap();
        assert_ne!(a.id, b.id, "a size change selects another cache");

        let manifests = dir.path().join("manifests");
        std::fs::create_dir_all(&manifests).unwrap();
        std::fs::write(manifests.join("inst.sha256"), b"abc  data/a.bif\n").unwrap();
        let c = fingerprint(&p, TextureQuality::High, Some(&manifests)).unwrap();
        assert!(matches!(c.content, ContentDigest::Manifest { .. }));
        std::fs::write(manifests.join("inst.sha256"), b"abd  data/a.bif\n").unwrap();
        let d = fingerprint(&p, TextureQuality::High, Some(&manifests)).unwrap();
        assert_ne!(c.id, d.id);
    }

    /// The `k1-vanilla` and `k1-patched` fingerprints are pinned: the `k1-modded` profile
    /// (ADR-0054) must not move them. The values were taken from the
    /// converter before the modded profile existed, and re-taken at each
    /// `CONVERTER_VERSION` bump (v20: ADR-0004 section 27; v21: section 28; v22: section 31; v23: section 33; v24: section 34; v27: section 37; v28: section 38; v29: section 40; v30: section 41; v31: section 42; v32: section 43; v33: section 44) and when the KotOR I profiles were renamed `k1-*` (the profile name is a fingerprint input), which moves every
    /// fingerprint.
    #[test]
    fn vanilla_and_k1cp_fingerprints_are_pinned() {
        let dir = tempfile::tempdir().unwrap();
        let install = dir.path().join("inst");
        std::fs::create_dir_all(install.join("data")).unwrap();
        std::fs::write(install.join("data/a.bif"), b"12345").unwrap();
        std::fs::write(install.join("chitin.key"), b"key").unwrap();
        let mut p = profile(&install);
        let stat = |p: &ContentProfile| fingerprint(p, TextureQuality::High, None).unwrap();
        let manifests = dir.path().join("manifests");
        std::fs::create_dir_all(&manifests).unwrap();
        std::fs::write(manifests.join("inst.sha256"), b"abc  data/a.bif\n").unwrap();
        let man =
            |p: &ContentProfile| fingerprint(p, TextureQuality::High, Some(&manifests)).unwrap();
        let got_k1cp = (stat(&p).id, man(&p).id);
        p.id = ProfileId::K1Vanilla;
        let got_vanilla = (stat(&p).id, man(&p).id);
        assert_eq!(
            got_k1cp,
            ("d5ecaaf3abcf076a".to_owned(), "6865edecb1815d1e".to_owned())
        );
        assert_eq!(
            got_vanilla,
            ("9b92fbe517285d16".to_owned(), "3d0426f49cf6aef0".to_owned())
        );
    }

    /// `k1-modded`: the content digest is the applied set's fingerprint, so
    /// each set has its own cache, and nothing of the install is read.
    #[test]
    fn modded_fingerprint_follows_the_applied_set() {
        use cotoroid_resources::ModSet;
        use cotoroid_resources::overlay::write_applied;
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("cache");
        let base = dir.path().join("no such install");
        let p = |_: ()| ContentProfile {
            id: ProfileId::K1Modded,
            install_root: base.clone(),
            language: "en".into(),
            k1cp_version: None,
            k1cp_hotfix: None,
            mod_set: Some(ModSet::applied(&cache, &base)),
        };
        assert!(matches!(
            fingerprint(&p(()), TextureQuality::High, None),
            Err(AssetError::Resource(_))
        ));
        let one = "1".repeat(64);
        write_applied(&cache, &one).unwrap();
        let a = fingerprint(&p(()), TextureQuality::High, None).unwrap();
        assert_eq!(a.content, ContentDigest::ModSet { sha256: one });
        assert_eq!(a.profile, "k1-modded");
        assert_eq!(a, fingerprint(&p(()), TextureQuality::High, None).unwrap());
        assert_ne!(
            a.id,
            fingerprint(&p(()), TextureQuality::Low, None).unwrap().id
        );
        write_applied(&cache, &"2".repeat(64)).unwrap();
        let b = fingerprint(&p(()), TextureQuality::High, None).unwrap();
        assert_ne!(a.id, b.id, "another set, another cache");
        let d = mod_set_cache_dir(dir.path(), &p(()), TextureQuality::High)
            .unwrap()
            .unwrap();
        assert!(d.ends_with(Path::new("k1-modded").join("assets").join(&b.id)));
        assert_eq!(
            mod_set_cache_dir(dir.path(), &profile(&base), TextureQuality::High).unwrap(),
            None
        );
    }

    #[test]
    fn layout_paths() {
        let l = CacheLayout::new(Path::new("/c"), "k1-patched", "abc");
        assert!(
            l.dir().ends_with("k1-patched/assets/abc")
                || l.dir().ends_with("k1-patched\\assets\\abc")
        );
        assert_eq!(CacheLayout::model_rel("x"), "models/x.glb");
        assert_eq!(
            CacheLayout::texture_rels("t", TextureKind::Flat),
            ["textures/t.dds"]
        );
        let cube = CacheLayout::texture_rels("t", TextureKind::Cube);
        assert_eq!(cube, ["textures/t.dds"], "one file for a cube map too");
    }

    #[test]
    fn index_round_trips_and_foreign_indexes_are_discarded() {
        let dir = tempfile::tempdir().unwrap();
        let install = dir.path().join("inst");
        std::fs::create_dir_all(&install).unwrap();
        let fp = fingerprint(&profile(&install), TextureQuality::High, None).unwrap();
        let layout = CacheLayout::new(dir.path(), "k1-patched", &fp.id);
        let mut index = Index::load_or_new(&layout, &fp).unwrap();
        assert!(index.models.is_empty());
        index.failures.insert("mdl:x".into(), "boom".into());
        index.save(&layout, &fp).unwrap();
        let again = Index::load_or_new(&layout, &fp).unwrap();
        assert_eq!(again, index);
        assert_eq!(
            std::fs::read_to_string(layout.latest_path())
                .unwrap()
                .trim(),
            fp.id
        );
        // Another converter version: the old index is ignored.
        let mut foreign = index.clone();
        foreign.converter_version += 1;
        write_atomic(&layout.index_path(), &serde_json::to_vec(&foreign).unwrap()).unwrap();
        assert!(
            Index::load_or_new(&layout, &fp)
                .unwrap()
                .failures
                .is_empty()
        );
        // Garbage: also a fresh index, not an error.
        write_atomic(&layout.index_path(), b"{ not json").unwrap();
        assert!(
            Index::load_or_new(&layout, &fp)
                .unwrap()
                .failures
                .is_empty()
        );
    }
}
