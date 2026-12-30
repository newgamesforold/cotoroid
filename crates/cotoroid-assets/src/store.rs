// SPDX-License-Identifier: GPL-3.0-or-later

//! The content-addressed texture store (ADR-0004 section 26).
//!
//! A cache is keyed by a fingerprint, so any change of the mod set starts a
//! fresh cache. Encoding a texture (BC7 of a 4096x4096 TGA takes tens of
//! seconds) must not be repeated for a texture whose bytes did not change. The
//! store, `<cache_root>/textures/<key[0..2]>/<key>.<ext>` plus a
//! `<key>.json` sidecar, holds the exact bytes a conversion writes into
//! `textures/` of a cache and the per-texture facts of the index entry, keyed
//! by everything that decides those bytes. A hit reproduces the cache file and
//! the index entry exactly, so a cache is byte-identical with or without the
//! store and no `CONVERTER_VERSION` bump is needed.
//!
//! # What goes into the key (and why)
//!
//! [`TextureKeyInputs::key`] is the SHA-256 over these fields, each length
//! prefixed so that no two inputs can run together:
//!
//! 1. `STORE_SCHEMA_VERSION`: the layout of the store and of the key itself.
//! 2. `CONVERTER_VERSION`: any change of the bytes the converter writes bumps
//!    it (ADR-0004 section 3), so a new converter never reads old output.
//! 3. The source kind (`tpc` or `tga`): the two take different code paths and
//!    the same bytes could be parsed as either.
//! 4. The source bytes: pixels, mips, header, and for a TPC its embedded TXI.
//! 5. The companion TXI bytes, when a caller supplies any. Conversion today
//!    reads a TPC's TXI from inside the TPC and ignores a TGA's separate TXI,
//!    so callers pass `None`; the field exists so that a future conversion
//!    that reads a TXI cannot forget to key it.
//! 6. `bump_map` ([`crate::texture::ConvertOptions`]): decides the colour
//!    space, which is written into the DDS DXGI code and the index.
//! 7. The texture quality of the stack. The converter never reads it (the
//!    quality only selects which pack's bytes are resolved, and those bytes are
//!    input 4), but it is part of the cache fingerprint and keying on it costs
//!    nothing a profile would notice.
//! 8. The size and skip limits: `MAX_TEXTURE_SIDE`, `MAX_CUBE_SIDE`,
//!    `MAX_SOURCE_SIDE`, `MAX_SOURCE_PIXELS` and the TXI entry cap. The skip
//!    levels are a function of the source dimensions and these limits, so
//!    changing a limit without bumping the converter version still changes
//!    the key.
//!
//! The resref is deliberately **not** in the key: the converted bytes do not
//! depend on the name, so two names with the same bytes share an entry.
//!
//! Not in the key and not in the store: the entry's `source` provenance
//! (which layer and provider won) and its `files` (named by resref). Both are
//! rebuilt from the current resolution on every build. A dependency upgrade
//! that changes encoder output must bump `CONVERTER_VERSION`, as it must for
//! the cache itself.
//!
//! # Safety properties
//!
//! * Entries are written data first, sidecar last, each through a unique
//!   temporary name and a rename; the sidecar is the commit marker. Two
//!   writers of one key write identical bytes and both succeed.
//! * A read checks the sidecar's schema, the key, the file size and the
//!   SHA-256 of the data. Any mismatch discards the entry (counted) and the
//!   caller re-encodes; a damaged entry is never served.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::AssetError;
use crate::cache::Index;
use crate::convert::{Progress, STEP_CHECK_STORES, STEP_REMOVE_OLD};
use crate::dds::StoredFormat;
use crate::live::EncodedList;
use crate::sha256_hex;
use crate::texture::{ColourSpace, TextureKind, TextureOutput};

/// Version of the store layout and of the key recipe. Bump it when either
/// changes; old entries are then simply never hit (and `prune` removes them).
pub const STORE_SCHEMA_VERSION: u32 = 1;

/// The kind of source a texture was converted from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceKind {
    /// A TPC file.
    Tpc,
    /// A TGA file.
    Tga,
}

impl SourceKind {
    fn tag(self) -> &'static str {
        match self {
            Self::Tpc => "tpc",
            Self::Tga => "tga",
        }
    }
}

/// Everything that can change the converted bytes of one texture (see the
/// module documentation for the reason each is here).
#[derive(Debug, Clone, Copy)]
pub struct TextureKeyInputs<'a> {
    /// The converter version the output is made by.
    pub converter_version: u32,
    /// TPC or TGA.
    pub kind: SourceKind,
    /// The source file.
    pub source: &'a [u8],
    /// Companion TXI bytes: (v20) the loose `.txi` of a TGA, when the stack
    /// holds one (ADR-0004 section 27); `None` for a TPC.
    pub txi: Option<&'a [u8]>,
    /// A model's TXI names this texture as a bump map.
    pub bump_map: bool,
    /// Texture quality label of the stack (`high`, `medium`, `low`).
    pub quality: &'a str,
    /// The BC7 large-level preset's key label
    /// ([`crate::bc::Bc7Large::key_label`]): empty for the CPU default,
    /// which then adds nothing to the key (ADR-0004 section 39).
    pub bc7_large: &'a str,
}

pub(crate) fn put(h: &mut Sha256, label: &str, bytes: &[u8]) {
    h.update((label.len() as u64).to_le_bytes());
    h.update(label.as_bytes());
    h.update((bytes.len() as u64).to_le_bytes());
    h.update(bytes);
}

/// The conversion limits that decide skip levels and refusals, in key order:
/// texture side, cube side, source side, source pixels, TXI entry cap.
fn current_limits() -> [u64; 5] {
    use crate::texture::{
        MAX_CUBE_SIDE, MAX_SOURCE_PIXELS, MAX_SOURCE_SIDE, MAX_TEXTURE_SIDE, MAX_TXI_ENTRIES,
    };
    [
        u64::from(MAX_TEXTURE_SIDE),
        u64::from(MAX_CUBE_SIDE),
        u64::from(MAX_SOURCE_SIDE),
        MAX_SOURCE_PIXELS,
        MAX_TXI_ENTRIES as u64,
    ]
}

impl TextureKeyInputs<'_> {
    /// The store key: 64 lowercase hex digits.
    #[must_use]
    pub fn key(&self) -> String {
        self.key_with(STORE_SCHEMA_VERSION, current_limits())
    }

    /// [`TextureKeyInputs::key`] with the schema version and limits given, so
    /// a test can show that each of them changes the key.
    #[must_use]
    pub fn key_with(&self, schema: u32, limits: [u64; 5]) -> String {
        let mut h = Sha256::new();
        put(&mut h, "store", &schema.to_le_bytes());
        put(&mut h, "converter", &self.converter_version.to_le_bytes());
        put(&mut h, "kind", self.kind.tag().as_bytes());
        put(&mut h, "source", self.source);
        match self.txi {
            Some(t) => put(&mut h, "txi", t),
            None => put(&mut h, "txi-none", &[]),
        }
        put(&mut h, "bump", &[u8::from(self.bump_map)]);
        put(&mut h, "quality", self.quality.as_bytes());
        if !self.bc7_large.is_empty() {
            put(&mut h, "bc7-large", self.bc7_large.as_bytes());
        }
        let limits: Vec<u8> = limits.iter().flat_map(|l| l.to_le_bytes()).collect();
        put(&mut h, "limits", &limits);
        sha256_hex_of(h)
    }
}

pub(crate) fn sha256_hex_of(h: Sha256) -> String {
    use std::fmt::Write as _;
    h.finalize()
        .iter()
        .fold(String::with_capacity(64), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
}

/// The per-texture facts the cache index records, as stored beside the data.
/// Everything of a [`crate::cache::TextureEntry`] except `files` and `source`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sidecar {
    /// Store schema the entry was written with.
    pub schema: u32,
    /// The key (repeated so a misplaced file is caught).
    pub key: String,
    /// File extension of the data file (`dds`).
    pub ext: String,
    /// Size of the data file.
    pub bytes: u64,
    /// SHA-256 of the data file.
    pub sha256: String,
    /// Converter version (for `prune`).
    pub converter_version: u32,
    /// Texture quality label (for `prune`).
    pub quality: String,
    /// SHA-256 of the source bytes (for `prune`).
    pub source_sha256: String,
    /// 2D or cube.
    pub kind: TextureKind,
    /// Stored top width.
    pub width: u32,
    /// Stored top height.
    pub height: u32,
    /// Source format name.
    pub format: String,
    /// Any alpha below 255.
    pub has_alpha: bool,
    /// Mips in the source.
    pub source_mips: u32,
    /// TXI directives.
    pub txi: Vec<(String, String)>,
    /// The alpha-test value as its IEEE bits (exact, also for NaN).
    pub alpha_test_bits: u32,
    /// How the pixels are stored.
    pub stored_format: StoredFormat,
    /// Mips written.
    pub mips: u32,
    /// Colour space.
    pub colour_space: ColourSpace,
    /// Levels copied from the source.
    pub passthrough_mips: u32,
    /// Source width.
    pub source_width: u32,
    /// Source height.
    pub source_height: u32,
    /// The BC7 large-level preset's key label (ADR-0004 section 39; empty for
    /// the default), so `prune` can tell a superseded preset from the one a
    /// cache uses.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub bc7_large: String,
}

impl Sidecar {
    /// The converter's output rebuilt from this sidecar and its data.
    #[must_use]
    pub fn into_output(self, dds: Vec<u8>) -> TextureOutput {
        TextureOutput {
            dds,
            kind: self.kind,
            width: self.width,
            height: self.height,
            format: self.format,
            has_alpha: self.has_alpha,
            source_mips: self.source_mips,
            txi: self.txi,
            alpha_test: f32::from_bits(self.alpha_test_bits),
            stored_format: self.stored_format,
            mips: self.mips,
            colour_space: self.colour_space,
            passthrough_mips: self.passthrough_mips,
            source_width: self.source_width,
            source_height: self.source_height,
        }
    }
}

/// What a lookup found.
#[derive(Debug)]
pub enum Lookup {
    /// A verified entry: the facts and the (verified) data.
    Hit(Box<Sidecar>, Vec<u8>),
    /// Nothing under this key.
    Miss,
    /// An entry existed but failed its checks; it was removed.
    Corrupt,
}

/// A store under `<cache_root>/textures`.
#[derive(Debug, Clone)]
pub struct TextureStore {
    root: PathBuf,
}

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

pub(crate) fn unique_tmp(path: &Path) -> PathBuf {
    let n = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut s = path.as_os_str().to_owned();
    s.push(format!(".{}.{n}.tmp", std::process::id()));
    PathBuf::from(s)
}

pub(crate) fn write_unique(path: &Path, bytes: &[u8]) -> Result<(), AssetError> {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(dir).map_err(|e| AssetError::io("create dir", dir, &e))?;
    let tmp = unique_tmp(path);
    std::fs::write(&tmp, bytes).map_err(|e| AssetError::io("write", &tmp, &e))?;
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        // Another writer of the same key got there first and has the file
        // open or in place (Windows refuses to replace an open file): the
        // bytes are identical, so this is success if the file is there.
        if !path.is_file() {
            return Err(AssetError::io("rename", path, &e));
        }
    }
    Ok(())
}

impl TextureStore {
    /// The store of `cache_root`.
    #[must_use]
    pub fn new(cache_root: &Path) -> Self {
        Self {
            root: cache_root.join("textures"),
        }
    }

    /// The store directory.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    pub(crate) fn data_path(&self, key: &str, ext: &str) -> PathBuf {
        self.root.join(&key[..2]).join(format!("{key}.{ext}"))
    }

    fn sidecar_path(&self, key: &str) -> PathBuf {
        self.root.join(&key[..2]).join(format!("{key}.json"))
    }

    /// Looks `key` up, verifying the entry.
    #[must_use]
    pub fn get(&self, key: &str) -> Lookup {
        if key.len() < 64 || !key.is_ascii() {
            return Lookup::Miss;
        }
        let side_path = self.sidecar_path(key);
        let Ok(side_bytes) = std::fs::read(&side_path) else {
            return Lookup::Miss;
        };
        let verified = serde_json::from_slice::<Sidecar>(&side_bytes)
            .ok()
            .filter(|s| s.schema == STORE_SCHEMA_VERSION && s.key == key && is_plain_ext(&s.ext))
            .and_then(|s| {
                let data = std::fs::read(self.data_path(key, &s.ext)).ok()?;
                (data.len() as u64 == s.bytes && sha256_hex(&data) == s.sha256).then_some((s, data))
            });
        match verified {
            Some((s, data)) => Lookup::Hit(Box::new(s), data),
            None => {
                self.remove(key);
                Lookup::Corrupt
            }
        }
    }

    /// Removes every file of `key`.
    pub fn remove(&self, key: &str) {
        let dir = self.root.join(&key[..2]);
        let Ok(rd) = std::fs::read_dir(&dir) else {
            return;
        };
        for e in rd.filter_map(Result::ok) {
            if e.file_name()
                .to_string_lossy()
                .starts_with(&format!("{key}."))
            {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }

    /// Stores a conversion under `key`. `inputs` supplies the facts `prune`
    /// matches on.
    ///
    /// # Errors
    ///
    /// I/O errors; the caller treats them as "not stored".
    pub fn put(
        &self,
        key: &str,
        inputs: &TextureKeyInputs<'_>,
        out: &TextureOutput,
    ) -> Result<(), AssetError> {
        let side = Sidecar {
            schema: STORE_SCHEMA_VERSION,
            key: key.to_owned(),
            ext: "dds".to_owned(),
            bytes: out.dds.len() as u64,
            sha256: sha256_hex(&out.dds),
            converter_version: inputs.converter_version,
            quality: inputs.quality.to_owned(),
            bc7_large: inputs.bc7_large.to_owned(),
            source_sha256: sha256_hex(inputs.source),
            kind: out.kind,
            width: out.width,
            height: out.height,
            format: out.format.clone(),
            has_alpha: out.has_alpha,
            source_mips: out.source_mips,
            txi: out.txi.clone(),
            alpha_test_bits: out.alpha_test.to_bits(),
            stored_format: out.stored_format,
            mips: out.mips,
            colour_space: out.colour_space,
            passthrough_mips: out.passthrough_mips,
            source_width: out.source_width,
            source_height: out.source_height,
        };
        write_unique(&self.data_path(key, &side.ext), &out.dds)?;
        let json =
            serde_json::to_vec_pretty(&side).map_err(|e| AssetError::Index(e.to_string()))?;
        write_unique(&self.sidecar_path(key), &json)
    }

    /// The path of the verified data of `key` (for a hard link), if any.
    #[must_use]
    pub fn data_file(&self, side: &Sidecar) -> PathBuf {
        self.data_path(&side.key, &side.ext)
    }
}

pub(crate) fn is_plain_ext(ext: &str) -> bool {
    !ext.is_empty() && ext.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// Places verified store bytes at `dest`: a hard link when the file system
/// allows it, else a copy. Both go through a unique temporary name and a
/// rename, so `dest` is replaced atomically.
///
/// # Errors
///
/// I/O errors.
pub fn place(store_file: &Path, bytes: &[u8], dest: &Path) -> Result<(), AssetError> {
    let dir = dest.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(dir).map_err(|e| AssetError::io("create dir", dir, &e))?;
    let tmp = unique_tmp(dest);
    if std::fs::hard_link(store_file, &tmp).is_ok() {
        if let Err(e) = std::fs::rename(&tmp, dest) {
            let _ = std::fs::remove_file(&tmp);
            return Err(AssetError::io("rename", dest, &e));
        }
        return Ok(());
    }
    std::fs::write(&tmp, bytes).map_err(|e| AssetError::io("write", &tmp, &e))?;
    std::fs::rename(&tmp, dest).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        AssetError::io("rename", dest, &e)
    })
}

/// What `assets prune` found.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PruneReport {
    /// Caches whose index was read.
    pub caches_scanned: usize,
    /// Indexes that could not be read (their references are unknown, so
    /// nothing is removed when there is any: see [`prune`]).
    pub unreadable_indexes: usize,
    /// Indexes whose full form could not be read but whose header could (a
    /// cache of an older converter version): they protect every store entry
    /// of their converter version instead of blocking the prune.
    pub header_only_indexes: usize,
    /// Texture entries kept.
    pub kept: usize,
    /// Bytes of the kept texture entries.
    pub kept_bytes: u64,
    /// Texture entries not referenced by any cache (removed with `apply`).
    pub orphans: usize,
    /// Bytes of the texture orphans.
    pub orphan_bytes: u64,
    /// Model store entries kept.
    pub model_kept: usize,
    /// Bytes of the kept model entries.
    pub model_kept_bytes: u64,
    /// Model store entries not referenced by any cache (removed with `apply`).
    pub model_orphans: usize,
    /// Bytes of the model orphans.
    pub model_orphan_bytes: u64,
    /// Whether the orphans were removed.
    pub applied: bool,
}

/// The part of an `index.json` every converter version has written.
#[derive(Deserialize)]
struct IndexHeader {
    converter_version: u32,
}

/// What `prune` needs to know of one store entry. Every field is an input of
/// the entry's key, so what is recorded for a key never goes out of date.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct EntryFacts {
    converter_version: u32,
    source_sha256: String,
    /// Textures only.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    quality: String,
    /// Textures only.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    bc7_large: String,
}

type FactsByKey = BTreeMap<String, EntryFacts>;

const FACTS_FORMAT: &str = "cotoroid-store-facts/1";

/// `<cache_root>/store-facts.json`: the facts of the store entries seen by
/// earlier prunes, so that a prune reads one file instead of one sidecar per
/// entry (ADR-0004 section 45). Only a shortcut: an entry it lacks is read from
/// its sidecar, and a missing or damaged file costs one slow prune.
#[derive(Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct StoreFacts {
    format: String,
    textures: FactsByKey,
    models: FactsByKey,
}

impl StoreFacts {
    fn path(cache_root: &Path) -> PathBuf {
        cache_root.join("store-facts.json")
    }

    fn load(cache_root: &Path) -> Self {
        std::fs::read(Self::path(cache_root))
            .ok()
            .and_then(|b| serde_json::from_slice::<Self>(&b).ok())
            .filter(|f| f.format == FACTS_FORMAT)
            .unwrap_or_default()
    }

    /// Best effort: without it the next prune reads the sidecars again.
    fn save(&self, cache_root: &Path) {
        if let Ok(json) = serde_json::to_vec(self) {
            let _ = write_unique(&Self::path(cache_root), &json);
        }
    }
}

/// One entry of a store directory: its files, which share the key as stem.
struct StoreEntry {
    key: String,
    sidecar: Option<PathBuf>,
    files: Vec<PathBuf>,
    bytes: u64,
}

/// Lists the entries of the store directory `root` (`<bucket>/<key>.<ext>`
/// files), sorted by key.
fn list_store(root: &Path) -> Vec<StoreEntry> {
    let Ok(buckets) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let buckets: Vec<PathBuf> = buckets
        .filter_map(Result::ok)
        .map(|b| b.path())
        .filter(|p| p.is_dir())
        .collect();
    let mut entries: Vec<StoreEntry> = buckets
        .par_iter()
        .flat_map_iter(|bucket| {
            let mut by_key: BTreeMap<String, StoreEntry> = BTreeMap::new();
            for f in std::fs::read_dir(bucket)
                .into_iter()
                .flatten()
                .filter_map(Result::ok)
            {
                let name = f.file_name().to_string_lossy().into_owned();
                let key = name.split('.').next().unwrap_or("").to_owned();
                let entry = by_key.entry(key.clone()).or_insert_with(|| StoreEntry {
                    key: key.clone(),
                    sidecar: None,
                    files: Vec::new(),
                    bytes: 0,
                });
                if name.strip_prefix(&key) == Some(".json") {
                    entry.sidecar = Some(f.path());
                }
                entry.bytes += f.metadata().map_or(0, |m| m.len());
                entry.files.push(f.path());
            }
            by_key.into_values()
        })
        .collect();
    entries.sort_by(|a, b| a.key.cmp(&b.key));
    entries
}

/// The facts of each of `entries`, in order: from `known`, else from the
/// sidecar through `read`. `None` for an entry without a usable sidecar, and
/// for one not reached before `progress` was cancelled.
fn facts_of(
    entries: &[StoreEntry],
    known: &FactsByKey,
    read: impl Fn(&str, &[u8]) -> Option<EntryFacts> + Sync,
    progress: &Progress,
) -> Vec<Option<EntryFacts>> {
    entries
        .par_iter()
        .map(|e| {
            if progress.is_cancelled() {
                return None;
            }
            let facts = e.sidecar.as_ref().and_then(|side| {
                known
                    .get(&e.key)
                    .cloned()
                    .or_else(|| read(&e.key, &std::fs::read(side).ok()?))
            });
            progress.tick();
            facts
        })
        .collect()
}

fn texture_facts(key: &str, sidecar: &[u8]) -> Option<EntryFacts> {
    let s: Sidecar = serde_json::from_slice(sidecar).ok()?;
    (s.key == key).then_some(EntryFacts {
        converter_version: s.converter_version,
        source_sha256: s.source_sha256,
        quality: s.quality,
        bc7_large: s.bc7_large,
    })
}

fn model_facts(key: &str, sidecar: &[u8]) -> Option<EntryFacts> {
    let s: crate::model_store::ModelSidecar = serde_json::from_slice(sidecar).ok()?;
    (s.key == key).then_some(EntryFacts {
        converter_version: s.converter_version,
        source_sha256: s.source_sha256,
        quality: String::new(),
        bc7_large: String::new(),
    })
}

fn by_key(entries: &[StoreEntry], facts: &[Option<EntryFacts>]) -> FactsByKey {
    entries
        .iter()
        .zip(facts)
        .filter_map(|(e, f)| Some((e.key.clone(), f.clone()?)))
        .collect()
}

/// What one store directory held, sorted by the caller's keep rule.
#[derive(Default)]
struct Scan {
    kept: usize,
    kept_bytes: u64,
    orphans: usize,
    orphan_bytes: u64,
    doomed: Vec<PathBuf>,
}

impl Scan {
    fn sort(
        entries: Vec<StoreEntry>,
        facts: &[Option<EntryFacts>],
        keep: impl Fn(&EntryFacts) -> bool,
    ) -> Self {
        let mut scan = Self::default();
        for (e, f) in entries.into_iter().zip(facts) {
            if f.as_ref().is_some_and(&keep) {
                scan.kept += 1;
                scan.kept_bytes += e.bytes;
            } else {
                scan.orphans += 1;
                scan.orphan_bytes += e.bytes;
                scan.doomed.extend(e.files);
            }
        }
        scan
    }
}

/// Removes (with `apply`) the store entries that no cache index under
/// `<cache_root>/*/assets/*/index.json` refers to; without `apply` only
/// reports. Never touches a cache. Covers the texture store
/// (`<cache_root>/textures`) and the model store (`<cache_root>/models`).
///
/// An index does not hold store keys (that would change cache bytes), so a
/// texture entry refers to a store entry when the converter version and
/// texture quality of the index and the SHA-256 of the entry's source equal
/// the sidecar's. This can keep an entry another input variant (a bump-map
/// flag) made, never remove one a cache still wants. A model entry is kept
/// when an index of the same converter version has a model whose MDL SHA-256
/// equals the sidecar's `source_sha256` (conservative in the same way: the
/// supermodels and texture facts that also decide the key are not compared).
/// An index of an older converter version that no longer parses as [`Index`]
/// is read for its header only and keeps every entry of its converter version.
/// If an index cannot be read even so, nothing is removed: its references are
/// unknown.
/// The lists of encoded textures of [`crate::live`] count as indexes.
///
/// What the sidecars say is remembered in `<cache_root>/store-facts.json`
/// (written with `apply` only), so the next prune reads only new entries.
///
/// # Errors
///
/// I/O errors removing an entry.
pub fn prune(cache_root: &Path, apply: bool) -> Result<PruneReport, AssetError> {
    prune_with_progress(cache_root, apply, &Progress::new())
}

/// As [`prune`], reporting through `progress` and stopping early when it is
/// cancelled. Runs on worker threads of its own, which have all ended when it
/// returns.
///
/// # Errors
///
/// As [`prune`]; [`AssetError::Cancelled`] after [`Progress::cancel`]. The
/// stores are sound then, and the next prune goes on from there.
pub fn prune_with_progress(
    cache_root: &Path,
    apply: bool,
    progress: &Progress,
) -> Result<PruneReport, AssetError> {
    crate::workers::on_own_workers(|| prune_on_workers(cache_root, apply, progress))?
}

fn prune_on_workers(
    cache_root: &Path,
    apply: bool,
    progress: &Progress,
) -> Result<PruneReport, AssetError> {
    progress.begin_step(STEP_CHECK_STORES, 0);
    let mut report = PruneReport::default();
    let mut refs: BTreeSet<(u32, String, String, String)> = BTreeSet::new();
    let mut model_refs: BTreeSet<(u32, String)> = BTreeSet::new();
    let mut protected_versions: BTreeSet<u32> = BTreeSet::new();
    if let Ok(profiles) = std::fs::read_dir(cache_root) {
        for p in profiles.filter_map(Result::ok) {
            if p.file_name() == "textures" || p.file_name() == "models" {
                continue;
            }
            let Ok(fps) = std::fs::read_dir(p.path().join("assets")) else {
                continue;
            };
            for fp in fps.filter_map(Result::ok) {
                let idx = fp.path().join("index.json");
                if !idx.is_file() {
                    continue;
                }
                let bytes = std::fs::read(&idx).ok();
                let full = bytes
                    .as_deref()
                    .and_then(|b| serde_json::from_slice::<Index>(b).ok());
                if full.is_none() {
                    // An index of an older converter version no longer parses
                    // as `Index`, but its header still names its version: it
                    // keeps every entry of that version (it cannot refer to
                    // any other), and does not block the prune.
                    if let Some(h) = bytes
                        .as_deref()
                        .and_then(|b| serde_json::from_slice::<IndexHeader>(b).ok())
                    {
                        report.header_only_indexes += 1;
                        protected_versions.insert(h.converter_version);
                        continue;
                    }
                }
                match full {
                    Some(index) => {
                        report.caches_scanned += 1;
                        for t in index.textures.values() {
                            refs.insert((
                                index.converter_version,
                                index.texture_quality.clone(),
                                t.source.sha256.clone(),
                                t.bc7_large.clone(),
                            ));
                        }
                        for m in index.models.values() {
                            model_refs.insert((index.converter_version, m.source.sha256.clone()));
                        }
                    }
                    None => report.unreadable_indexes += 1,
                }
            }
        }
    }
    // What a frontend without an asset cache uses (ADR-0072).
    for folder in crate::live::folders(cache_root) {
        let Some(list) = EncodedList::read(&folder) else {
            report.unreadable_indexes += 1;
            continue;
        };
        report.caches_scanned += 1;
        refs.extend(list.textures.into_values().map(|own| {
            let quality = list.texture_quality.clone();
            (
                list.converter_version,
                quality,
                own.source_sha256,
                own.bc7_large,
            )
        }));
    }
    let textures = list_store(TextureStore::new(cache_root).root());
    let models = list_store(crate::model_store::ModelStore::new(cache_root).root());
    progress.begin_step(STEP_CHECK_STORES, textures.len() + models.len());
    let known = StoreFacts::load(cache_root);
    let texture_facts = facts_of(&textures, &known.textures, texture_facts, progress);
    let model_facts = facts_of(&models, &known.models, model_facts, progress);
    let cancelled = progress.is_cancelled();
    if apply {
        let mut seen = StoreFacts {
            format: FACTS_FORMAT.to_owned(),
            textures: by_key(&textures, &texture_facts),
            models: by_key(&models, &model_facts),
        };
        if cancelled {
            // Not every entry was reached: what was known stays known.
            for (k, f) in &known.textures {
                seen.textures.entry(k.clone()).or_insert_with(|| f.clone());
            }
            for (k, f) in &known.models {
                seen.models.entry(k.clone()).or_insert_with(|| f.clone());
            }
        }
        if (&seen.textures, &seen.models) != (&known.textures, &known.models) {
            seen.save(cache_root);
        }
    }
    if cancelled {
        return Err(AssetError::Cancelled);
    }
    let tex = Scan::sort(textures, &texture_facts, |f| {
        protected_versions.contains(&f.converter_version)
            || refs.contains(&(
                f.converter_version,
                f.quality.clone(),
                f.source_sha256.clone(),
                f.bc7_large.clone(),
            ))
    });
    let mdl = Scan::sort(models, &model_facts, |f| {
        protected_versions.contains(&f.converter_version)
            || model_refs.contains(&(f.converter_version, f.source_sha256.clone()))
    });
    report.kept = tex.kept;
    report.kept_bytes = tex.kept_bytes;
    report.orphans = tex.orphans;
    report.orphan_bytes = tex.orphan_bytes;
    report.model_kept = mdl.kept;
    report.model_kept_bytes = mdl.kept_bytes;
    report.model_orphans = mdl.orphans;
    report.model_orphan_bytes = mdl.orphan_bytes;
    if apply && report.unreadable_indexes == 0 {
        let doomed: Vec<PathBuf> = tex.doomed.into_iter().chain(mdl.doomed).collect();
        if !doomed.is_empty() {
            progress.begin_step(STEP_REMOVE_OLD, doomed.len());
        }
        doomed.par_iter().try_for_each(|p| {
            if progress.is_cancelled() {
                return Err(AssetError::Cancelled);
            }
            std::fs::remove_file(p).map_err(|e| AssetError::io("remove", p, &e))?;
            progress.tick();
            Ok(())
        })?;
        report.applied = true;
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::texture::{ColourSpace, TextureKind, TextureOutput};

    const SRC: &[u8] = b"source bytes";

    fn base() -> TextureKeyInputs<'static> {
        TextureKeyInputs {
            converter_version: 19,
            kind: SourceKind::Tga,
            source: SRC,
            txi: None,
            bump_map: false,
            quality: "high",
            bc7_large: "",
        }
    }

    fn output(dds: &[u8]) -> TextureOutput {
        TextureOutput {
            dds: dds.to_vec(),
            kind: TextureKind::Flat,
            width: 4,
            height: 4,
            format: "tga".into(),
            has_alpha: true,
            source_mips: 1,
            txi: vec![("k".into(), "v".into())],
            alpha_test: f32::NAN,
            stored_format: StoredFormat::Bc7,
            mips: 3,
            colour_space: ColourSpace::Linear,
            passthrough_mips: 0,
            source_width: 4,
            source_height: 4,
        }
    }

    #[test]
    fn every_key_input_changes_the_key() {
        let k = base().key();
        assert_eq!(k.len(), 64);
        assert_eq!(k, base().key(), "stable");
        let limits = current_limits();
        let mut keys = vec![k.clone()];
        keys.push(base().key_with(STORE_SCHEMA_VERSION + 1, limits));
        for i in 0..5 {
            let mut l = limits;
            l[i] += 1;
            keys.push(base().key_with(STORE_SCHEMA_VERSION, l));
        }
        let variants = [
            TextureKeyInputs {
                converter_version: 20,
                ..base()
            },
            TextureKeyInputs {
                kind: SourceKind::Tpc,
                ..base()
            },
            TextureKeyInputs {
                source: b"source bytez",
                ..base()
            },
            TextureKeyInputs {
                txi: Some(b""),
                ..base()
            },
            TextureKeyInputs {
                txi: Some(b"isbumpmap 1"),
                ..base()
            },
            TextureKeyInputs {
                bump_map: true,
                ..base()
            },
            TextureKeyInputs {
                quality: "low",
                ..base()
            },
            TextureKeyInputs {
                bc7_large: "fast",
                ..base()
            },
        ];
        keys.extend(variants.iter().map(TextureKeyInputs::key));
        let distinct: BTreeSet<&String> = keys.iter().collect();
        assert_eq!(distinct.len(), keys.len(), "each input must move the key");
    }

    #[test]
    fn the_default_bc7_preset_keeps_the_keys_made_before_it() {
        // ADR-0004 section 39: the CPU preset adds nothing, so store entries
        // written before the GPU encoder stay valid. Pinned from the key
        // function as it was before `bc7_large` existed.
        assert_eq!(
            base().key(),
            "ac0b8d53a4abdb1e36959bbe94ed137d24e2087d9294f27fc8d920935430ed9f"
        );
    }

    #[test]
    fn fields_cannot_run_together() {
        let a = TextureKeyInputs {
            source: b"ab",
            quality: "c",
            ..base()
        };
        let b = TextureKeyInputs {
            source: b"a",
            quality: "bc",
            ..base()
        };
        assert_ne!(a.key(), b.key());
    }

    #[test]
    fn put_then_get_round_trips_every_fact() {
        let dir = tempfile::tempdir().unwrap();
        let store = TextureStore::new(dir.path());
        let inputs = base();
        let key = inputs.key();
        assert!(matches!(store.get(&key), Lookup::Miss));
        let out = output(b"DDS bytes");
        store.put(&key, &inputs, &out).unwrap();
        let Lookup::Hit(side, data) = store.get(&key) else {
            panic!("expected a hit");
        };
        assert_eq!(data, b"DDS bytes");
        let back = side.into_output(data);
        assert_eq!(back.dds, out.dds);
        assert_eq!(back.txi, out.txi);
        assert_eq!(back.alpha_test.to_bits(), out.alpha_test.to_bits());
        assert_eq!(back.colour_space, ColourSpace::Linear);
        assert_eq!(
            (back.mips, back.width, back.stored_format),
            (3, 4, StoredFormat::Bc7)
        );
    }

    #[test]
    fn damaged_entries_are_discarded_not_served() {
        type Damage = fn(&Path, &Path);
        let damage: [(&str, Damage); 5] = [
            ("truncated data", |d, _| {
                let b = std::fs::read(d).unwrap();
                std::fs::write(d, &b[..b.len() - 1]).unwrap();
            }),
            ("flipped byte", |d, _| {
                let mut b = std::fs::read(d).unwrap();
                b[0] ^= 1;
                std::fs::write(d, b).unwrap();
            }),
            ("missing data", |d, _| std::fs::remove_file(d).unwrap()),
            ("garbage sidecar", |_, s| {
                std::fs::write(s, b"{ no").unwrap();
            }),
            ("sidecar of another key", |_, s| {
                let side: Sidecar = serde_json::from_slice(&std::fs::read(s).unwrap()).unwrap();
                let other = Sidecar {
                    key: "0".repeat(64),
                    ..side
                };
                std::fs::write(s, serde_json::to_vec(&other).unwrap()).unwrap();
            }),
        ];
        for (what, f) in damage {
            let dir = tempfile::tempdir().unwrap();
            let store = TextureStore::new(dir.path());
            let inputs = base();
            let key = inputs.key();
            store.put(&key, &inputs, &output(b"DDS bytes")).unwrap();
            f(&store.data_path(&key, "dds"), &store.sidecar_path(&key));
            assert!(matches!(store.get(&key), Lookup::Corrupt), "{what}");
            assert!(matches!(store.get(&key), Lookup::Miss), "{what}: removed");
            assert!(!store.data_path(&key, "dds").exists(), "{what}");
        }
    }

    #[test]
    fn concurrent_writers_of_one_key_all_succeed() {
        let dir = tempfile::tempdir().unwrap();
        let store = TextureStore::new(dir.path());
        let inputs = base();
        let key = inputs.key();
        let out = output(&vec![7_u8; 200_000]);
        std::thread::scope(|s| {
            let hs: Vec<_> = (0..8)
                .map(|_| {
                    s.spawn(|| {
                        for _ in 0..20 {
                            store.put(&key, &inputs, &out).unwrap();
                        }
                    })
                })
                .collect();
            for h in hs {
                h.join().unwrap();
            }
        });
        assert!(matches!(store.get(&key), Lookup::Hit(..)));
        let leftovers = std::fs::read_dir(store.root().join(&key[..2]))
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .count();
        assert_eq!(leftovers, 0);
    }

    #[test]
    fn place_links_or_copies_and_replaces() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("s.dds");
        std::fs::write(&src, b"abc").unwrap();
        let dst = dir.path().join("c").join("t.dds");
        std::fs::create_dir_all(dst.parent().unwrap()).unwrap();
        std::fs::write(&dst, b"old").unwrap();
        place(&src, b"abc", &dst).unwrap();
        assert_eq!(std::fs::read(&dst).unwrap(), b"abc");
        assert_eq!(std::fs::read(&src).unwrap(), b"abc");
        // The store file is gone: a copy of the verified bytes is used.
        let dst2 = dir.path().join("c").join("u.dds");
        place(&dir.path().join("missing"), b"xyz", &dst2).unwrap();
        assert_eq!(std::fs::read(&dst2).unwrap(), b"xyz");
    }
}
