// SPDX-License-Identifier: GPL-3.0-or-later

//! Resolving resources through a [`ResourceManager`], converting them and
//! writing the cache.
//!
//! [`Converter::build`] works in rounds: the requested models are converted in
//! parallel, the textures and supermodels they name join the work list, then
//! the textures are converted, and so on until nothing new appears. Each asset
//! is resolved through the stack (the winning provider's copy, exactly what the
//! game would load), hashed, and converted unless the index already holds an
//! entry with the same source hash and the files exist.
//!
//! [`module_targets`] lists what one module needs. The module capsules of
//! KotOR I hold scripts, templates and area data, not models (every model and
//! texture of the game is in the chitin BIFs, the texture packs and a few
//! global RIMs), so the targets are found through the data: the room models in
//! the module's `.lyt`, and the models of the creatures, doors and placeables
//! in its `.git` through their templates and appearance tables.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, OnceLock};

use crate::bc::BlockEncoder;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use cotoroid_formats::gff::{Gff, Struct};
use cotoroid_formats::lyt::{Lyt, LytRoom};
use cotoroid_formats::mdl::{Mdl, ModelTiming};
use cotoroid_formats::ncs::{Ncs, Operands};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_resources::{
    ContentProfile, ProviderKind, ResRef, Resolved, ResourceKey, ResourceManager, ResourceType,
    TextureQuality,
};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::AssetError;
use crate::cache::{
    CacheLayout, Fingerprint, Index, ModelEntry, SourceInfo, StuntEntry, TextureEntry, file_stem,
    fingerprint, write_atomic,
};
use crate::dds::StoredFormat;
use crate::model::{
    ModelOptions, ModelOutput, SupermodelLevel, convert_model, dress_unnamed_meshes,
    surface_bump_name, surface_texture_names, waits_for_texture,
};
use crate::model_store::{ModelKeyInputs, ModelLookup, ModelStore};
use crate::sha256_hex;
use crate::store::{Lookup, SourceKind, TextureKeyInputs, TextureStore, place};
use crate::texture::{
    ConvertOptions, Flipbook, TextureFacts, TextureKind, TextureOutput, convert_tga_with_txi,
    convert_tpc_with_txi, flipbook_of, loose_txi_entries, tga_facts_with_txi, tga_is_greyscale,
    tga_top_png, tpc_cycle_png, tpc_embedded_txi, tpc_facts_with_txi, tpc_is_greyscale,
    tpc_top_png,
};

/// Deepest supermodel chain followed.
pub use cotoroid_formats::mdl::MAX_SUPERMODEL_DEPTH;

/// Counters for one kind of asset.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counts {
    /// Assets asked for (explicitly or as a dependency).
    pub requested: usize,
    /// Converted in this run.
    pub converted: usize,
    /// Already in the cache with the same source (not converted again).
    pub cached: usize,
    /// Failed to convert (see the index).
    pub failed: usize,
    /// Not in the resource stack.
    pub missing: usize,
}

/// (v19) How the textures of a build are stored: counts over the textures
/// converted or found cached in this run.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextureStats {
    /// Stored as BC1.
    pub bc1: usize,
    /// Stored as BC3.
    pub bc3: usize,
    /// Stored as BC7.
    pub bc7: usize,
    /// Stored as uncompressed RGBA8.
    pub rgba8: usize,
    /// DXT levels copied through (at least one level taken from the source).
    pub passthrough: usize,
    /// Encoded by the converter into a block format (BC7, or BC1/BC3 with
    /// nothing copied).
    pub encoded: usize,
}

impl TextureStats {
    /// Counts one texture entry.
    pub fn add(&mut self, e: &TextureEntry) {
        match e.stored_format {
            StoredFormat::Bc1 => self.bc1 += 1,
            StoredFormat::Bc3 => self.bc3 += 1,
            StoredFormat::Bc7 => self.bc7 += 1,
            StoredFormat::Rgba8 => self.rgba8 += 1,
        }
        if e.passthrough_mips > 0 {
            self.passthrough += 1;
        } else if e.stored_format != StoredFormat::Rgba8 {
            self.encoded += 1;
        }
    }
}

/// How the content-addressed texture store was used by one build.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoreStats {
    /// Whether the store was in use.
    pub enabled: bool,
    /// Textures taken from the store instead of being converted (a part of
    /// `textures.converted`).
    pub from_store: usize,
    /// Textures converted and added to the store.
    pub stored: usize,
    /// Store entries that failed their checks, were discarded and re-encoded.
    pub corrupt_discarded: usize,
    /// Store writes that failed (the build is unaffected).
    pub write_errors: usize,
}

impl BuildSummary {
    /// Textures converted by the encoder in this run (not served by the store).
    #[must_use]
    pub fn textures_encoded(&self) -> usize {
        self.textures
            .converted
            .saturating_sub(self.texture_store.from_store)
    }

    /// Models converted in this run (not served by the model store).
    #[must_use]
    pub fn models_converted_fresh(&self) -> usize {
        self.models
            .converted
            .saturating_sub(self.model_store.from_store)
    }
}

#[derive(Debug, Default)]
struct StoreCounters {
    from_store: AtomicUsize,
    stored: AtomicUsize,
    corrupt: AtomicUsize,
    write_errors: AtomicUsize,
}

/// What [`Converter::build`] did.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildSummary {
    /// Model counters.
    pub models: Counts,
    /// Texture counters.
    pub textures: Counts,
    /// (v19) How the textures are stored.
    #[serde(default)]
    pub texture_stats: TextureStats,
    /// How the texture store was used (ADR-0004 section 26).
    #[serde(default)]
    pub texture_store: StoreStats,
    /// How the model store was used.
    #[serde(default)]
    pub model_store: StoreStats,
    /// Bytes written to the cache by this run.
    pub bytes_written: u64,
    /// Models added only because a model names them as its supermodel.
    pub supermodels_followed: usize,
    /// (v15, ADR-0033) Stunt variants converted.
    pub stunts_converted: usize,
    /// (v15, ADR-0033) Stunt variants already in cache.
    pub stunts_cached: usize,
}

/// The step of a prune that looks through the shared stores.
pub(crate) const STEP_CHECK_STORES: &str = "stored files";
/// The step that removes files no cache needs any more.
pub(crate) const STEP_REMOVE_OLD: &str = "old files";

/// Progress and cancellation of a build, shared with another thread (the mod
/// manager's Apply shows it). Counting it changes no output: a build with and
/// without one writes the same bytes.
///
/// `done` and `total` count the current step (`models`, `textures`,
/// `stunt variants`, then the steps of the tidying) and restart at each step. The textures and stunt totals
/// are fixed when their step begins, since every model is converted first; the
/// models total can grow once or twice as supermodels are found.
#[derive(Debug, Default)]
pub struct Progress {
    done: AtomicUsize,
    total: AtomicUsize,
    cancel: AtomicBool,
    step: Mutex<String>,
}

impl Progress {
    /// A fresh counter.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Assets finished so far.
    #[must_use]
    pub fn done(&self) -> usize {
        self.done.load(Ordering::Relaxed)
    }

    /// Assets known so far (a lower bound while the build runs).
    #[must_use]
    pub fn total(&self) -> usize {
        self.total.load(Ordering::Relaxed)
    }

    /// Asks the build to stop; it returns [`AssetError::Cancelled`] after the
    /// assets in flight finish.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// Whether [`Progress::cancel`] was called.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    /// What the build is doing now (`models`, `textures`, `stunt variants`).
    #[must_use]
    pub fn step(&self) -> String {
        self.step.lock().map(|s| s.clone()).unwrap_or_default()
    }

    /// Whether the build itself is over and what goes on is the tidying after
    /// it, which can be cancelled without losing anything.
    #[must_use]
    pub fn is_tidying(&self) -> bool {
        matches!(self.step().as_str(), STEP_CHECK_STORES | STEP_REMOVE_OLD)
    }

    /// The current step for the player, with its count when there is one:
    /// "Building textures: 3 of 9". `None` before the first step.
    #[must_use]
    pub fn describe(&self) -> Option<String> {
        let step = self.step();
        let text = match step.as_str() {
            "" => return None,
            STEP_CHECK_STORES => "Looking for files no longer needed".to_owned(),
            STEP_REMOVE_OLD => "Removing files no longer needed".to_owned(),
            what => format!("Building {what}"),
        };
        Some(match self.total() {
            0 => text,
            total => format!("{text}: {} of {total}", self.done()),
        })
    }

    /// Clears the counters, the cancel flag and the step, for the next job.
    pub fn reset(&self) {
        self.done.store(0, Ordering::Relaxed);
        self.total.store(0, Ordering::Relaxed);
        self.cancel.store(false, Ordering::Relaxed);
        self.set_step("");
    }

    fn set_step(&self, text: &str) {
        if let Ok(mut s) = self.step.lock() {
            text.clone_into(&mut *s);
        }
    }

    /// Starts step `text` with `total` assets and nothing done.
    pub(crate) fn begin_step(&self, text: &str, total: usize) {
        self.set_step(text);
        self.done.store(0, Ordering::Relaxed);
        self.total.store(total, Ordering::Relaxed);
    }

    fn add_total(&self, n: usize) {
        self.total.fetch_add(n, Ordering::Relaxed);
    }

    pub(crate) fn tick(&self) {
        self.done.fetch_add(1, Ordering::Relaxed);
    }
}

/// What to build.
#[derive(Debug, Default, Clone)]
pub struct BuildRequest {
    /// Model resrefs.
    pub models: BTreeSet<String>,
    /// Texture resrefs.
    pub textures: BTreeSet<String>,
    /// Also convert the textures and supermodels the models name.
    pub dependencies: bool,
    /// (v15, ADR-0033) Stunt variant pairs `(target_body, stunt_source)`.
    pub stunt_variants: BTreeSet<(String, String)>,
}

/// Converts assets from a resource stack into the cache.
#[derive(Debug)]
pub struct Converter<'a> {
    manager: &'a ResourceManager,
    layout: CacheLayout,
    fingerprint: Fingerprint,
    index: Index,
    store: Option<TextureStore>,
    model_store: Option<ModelStore>,
    /// Per-item timings, when asked for ([`Converter::with_timings`]).
    timings: Option<Mutex<Vec<ItemTiming>>>,
    /// The BC7 encoder, chosen when the first texture needs encoding.
    bc7: Bc7Choice,
}

/// The BC7 encoder of a build (ADR-0004 section 39): the CPU, or with
/// [`Converter::with_gpu_bc7`] whatever [`crate::bc_gpu::select_encoder`]
/// picks. The choice is made once, the first time a texture is not already in
/// the cache, so a build with nothing to convert never opens the GPU.
#[derive(Debug, Default)]
struct Bc7Choice {
    #[cfg_attr(not(feature = "gpu"), allow(dead_code))]
    auto: bool,
    chosen: OnceLock<(BlockEncoder, Option<String>)>,
}

impl Bc7Choice {
    fn get(&self) -> &BlockEncoder {
        &self.chosen.get_or_init(|| self.select()).0
    }

    fn select(&self) -> (BlockEncoder, Option<String>) {
        #[cfg(feature = "gpu")]
        if self.auto {
            let s = crate::bc_gpu::select_encoder();
            return (s.encoder, Some(s.report));
        }
        (BlockEncoder::default(), None)
    }
}

/// How long one item of a build took on its worker thread, for
/// `assets build --timings`. Wall time, so it varies run to run; it is never
/// written to the cache and changes no output.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ItemTiming {
    /// `model`, `texture`, or `phase` (the wall time of a whole step).
    pub kind: &'static str,
    /// The resref.
    pub resref: String,
    /// Microseconds the item took.
    pub micros: u64,
    /// `converted`, `cached`, `missing` or `failed`.
    pub outcome: &'static str,
    /// Textures: the source format (`tpc:dxt1`, `tga`, ...); empty otherwise.
    pub source_format: String,
    /// Textures: how the texture is stored (`Bc1`, `Bc7`, ...); empty otherwise.
    pub stored_format: String,
    /// Textures: the source size in pixels; 0 otherwise.
    pub width: u32,
    /// See `width`.
    pub height: u32,
    /// Bytes written by this item (0 unless converted).
    pub bytes: u64,
}

fn elapsed_micros(start: Option<std::time::Instant>) -> u64 {
    start.map_or(0, |t| {
        u64::try_from(t.elapsed().as_micros()).unwrap_or(u64::MAX)
    })
}

fn outcome_name<T>(o: &Outcome<T>) -> &'static str {
    match o {
        Outcome::Converted(..) => "converted",
        Outcome::Cached(_) => "cached",
        Outcome::Missing => "missing",
        Outcome::Failed(_) => "failed",
    }
}

pub(crate) fn parse_resref(name: &str) -> Result<ResRef, AssetError> {
    ResRef::new(name).map_err(|_| AssetError::BadResRef(name.to_owned()))
}

fn source_info(r: &Resolved) -> SourceInfo {
    SourceInfo {
        key: r.key.to_string(),
        layer: r.kind.to_string(),
        provider: r.provider.to_string(),
        size: r.bytes.len() as u64,
        sha256: sha256_hex(&r.bytes),
        shadowed: r.shadowed.iter().map(ToString::to_string).collect(),
    }
}

/// The supermodel chain of `resref`: its supermodel, that model's supermodel
/// and so on, nearest first. Only headers are read.
///
/// # Errors
///
/// [`AssetError::Supermodel`] for a cycle or a chain longer than
/// [`MAX_SUPERMODEL_DEPTH`]; a supermodel that is not in the stack ends the
/// chain with an error naming it.
pub fn supermodel_chain(
    manager: &ResourceManager,
    resref: &str,
    first_super: Option<&str>,
) -> Result<Vec<String>, AssetError> {
    match supermodel_chain_partial(manager, resref, first_super) {
        (chain, None) => Ok(chain),
        (_, Some(e)) => Err(e),
    }
}

/// Like [`supermodel_chain`], but also returns the part of the chain found
/// before a problem (only models that exist in the stack), so the converter
/// can still follow it.
#[must_use]
pub fn supermodel_chain_partial(
    manager: &ResourceManager,
    resref: &str,
    first_super: Option<&str>,
) -> (Vec<String>, Option<AssetError>) {
    let res = resolve_supermodel_chain(manager, resref, first_super);
    let err = res.error.map(|reason| AssetError::Supermodel {
        model: resref.to_owned(),
        reason,
    });
    (res.chain, err)
}

/// The result of resolving the supermodel chain above a model.
#[derive(Debug, Clone, Default)]
pub struct SupermodelResolution {
    /// Names of supermodels in chain order, nearest first.
    pub chain: Vec<String>,
    /// Provenance of each resolved supermodel, in chain order.
    pub sources: Vec<SourceInfo>,
    /// Raw MDL bytes of each resolved supermodel, in chain order.
    pub mdl_bytes: Vec<Vec<u8>>,
    /// Why the chain could not be followed further, if a problem occurred.
    pub error: Option<String>,
}

/// Resolves the supermodel chain above `resref`, collecting names, provenance,
/// raw MDL bytes and any terminal error.
#[must_use]
pub fn resolve_supermodel_chain(
    manager: &ResourceManager,
    resref: &str,
    first_super: Option<&str>,
) -> SupermodelResolution {
    let mut out = SupermodelResolution::default();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    seen.insert(resref.to_ascii_lowercase());
    let mut next = first_super.map(str::to_ascii_lowercase);
    while let Some(name) = next {
        if out.chain.len() >= MAX_SUPERMODEL_DEPTH {
            out.error = Some(format!("chain longer than {MAX_SUPERMODEL_DEPTH}"));
            break;
        }
        if !seen.insert(name.clone()) {
            out.error = Some(format!("`{name}` appears twice (cycle)"));
            break;
        }
        let parsed_name = match parse_resref(&name) {
            Ok(n) => n,
            Err(_) => {
                out.error = Some(format!("invalid resref `{name}`"));
                break;
            }
        };
        let key = ResourceKey::new(parsed_name, ResourceType::Mdl);
        let found = match manager.resolve(&key) {
            Ok(Some(r)) => r,
            Ok(None) => {
                out.error = Some(format!("supermodel `{name}` is not in the resource stack"));
                break;
            }
            Err(e) => {
                out.error = Some(e.to_string());
                break;
            }
        };
        let timing = match ModelTiming::parse(&found.bytes) {
            Ok(t) => t,
            Err(e) => {
                out.error = Some(format!("supermodel `{name}`: {e}"));
                break;
            }
        };
        out.chain.push(name);
        out.sources.push(source_info(&found));
        next = timing.header.supermodel.map(|s| s.to_ascii_lowercase());
        out.mdl_bytes.push(found.bytes);
    }
    out
}

pub(crate) enum Outcome<T> {
    Converted(T, u64),
    Cached(T),
    Missing,
    Failed(String),
}

struct ModelResult {
    resref: String,
    outcome: Outcome<ModelEntry>,
}

struct TextureResult {
    resref: String,
    outcome: Outcome<TextureEntry>,
}

fn write_file(path: &std::path::Path, bytes: &[u8]) -> Result<(), AssetError> {
    write_atomic(path, bytes)
}

/// The TXI a texture uses when it is not its winner's own embedded one
/// (ADR-0004 section 28): the bytes and where they came from.
#[derive(Debug, Clone)]
pub struct TextureTxi {
    /// The directives' bytes: a loose `.txi` (even an empty one), or the
    /// embedded TXI of a TPC of the same resref.
    pub bytes: Vec<u8>,
    /// The `.txi` or the `.tpc` the bytes came from.
    pub source: Resolved,
}

/// The TXI of the texture `found` by [`ResourceManager::open_texture`],
/// independent of which file won the pixels:
///
/// 1. the loose `<resref>.txi` of the highest layer holding one; it replaces
///    any embedded TXI outright, never merged, an empty file included;
/// 2. else, when a TGA won the pixels, the embedded TXI of the highest
///    `<resref>.tpc` anywhere in the stack, so a TGA replacing a TPC inherits
///    the TPC's TXI;
/// 3. else `None`: a winning TPC keeps its own embedded TXI.
///
/// # Errors
///
/// Provider errors.
pub fn texture_txi(
    manager: &ResourceManager,
    found: &Resolved,
) -> Result<Option<TextureTxi>, AssetError> {
    let resource = |e: cotoroid_resources::ResourceError| AssetError::Resource(e.to_string());
    if let Some(txi) = manager
        .resolve(&ResourceKey::new(found.key.resref, ResourceType::Txi))
        .map_err(resource)?
    {
        return Ok(Some(TextureTxi {
            bytes: txi.bytes.clone(),
            source: txi,
        }));
    }
    if found.key.restype != ResourceType::Tga {
        return Ok(None);
    }
    let Some(tpc) = manager
        .resolve(&ResourceKey::new(found.key.resref, ResourceType::Tpc))
        .map_err(resource)?
    else {
        return Ok(None);
    };
    // An unreadable TPC has no TXI to inherit.
    Ok(tpc_embedded_txi(&tpc.bytes)
        .ok()
        .map(|bytes| TextureTxi { bytes, source: tpc }))
}

/// The facts of the textures seen so far in one build (`None`: not in the
/// stack or unreadable), shared by the parallel model tasks.
pub(crate) type TraitsMemo = Mutex<BTreeMap<String, Option<TextureFacts>>>;

/// What a model needs to know about texture `resref` (see [`TextureFacts`]);
/// `None` when the texture is not in the stack.
fn texture_facts(
    manager: &ResourceManager,
    memo: &TraitsMemo,
    resref: &str,
) -> Option<TextureFacts> {
    if let Some(t) = memo.lock().ok().and_then(|m| m.get(resref).cloned()) {
        return t;
    }
    let facts = ResRef::new(resref)
        .ok()
        .and_then(|name| manager.open_texture(&name).ok().flatten())
        .and_then(|found| match found.key.restype {
            ResourceType::Tga => {
                let txi = texture_txi(manager, &found).ok().flatten();
                tga_facts_with_txi(&found.bytes, txi.as_ref().map(|t| t.bytes.as_slice())).ok()
            }
            _ => {
                let txi = texture_txi(manager, &found).ok().flatten();
                tpc_facts_with_txi(&found.bytes, txi.as_ref().map(|t| t.bytes.as_slice())).ok()
            }
        });
    if let Ok(mut m) = memo.lock() {
        m.insert(resref.to_owned(), facts.clone());
    }
    facts
}

/// The facts of a texture a TXI names as a bump map: [`texture_facts`] plus
/// whether its pixels are grey (kept in the memo under `bump:<resref>`, which
/// is no resref).
fn bump_texture_facts(
    manager: &ResourceManager,
    memo: &TraitsMemo,
    resref: &str,
) -> Option<TextureFacts> {
    let key = format!("bump:{resref}");
    if let Some(t) = memo.lock().ok().and_then(|m| m.get(&key).cloned()) {
        return t;
    }
    let facts = texture_facts(manager, memo, resref).map(|mut f| {
        let grey = ResRef::new(resref)
            .ok()
            .and_then(|name| manager.open_texture(&name).ok().flatten())
            .and_then(|found| match found.key.restype {
                ResourceType::Tga => tga_is_greyscale(&found.bytes).ok(),
                _ => tpc_is_greyscale(&found.bytes).ok(),
            });
        f.surface.greyscale = grey;
        f
    });
    if let Ok(mut m) = memo.lock() {
        m.insert(key, facts.clone());
    }
    facts
}

/// Whether the resource stack can resolve texture `resref` (a TGA or TPC in any
/// layer; no bytes are read). A name that is no resref cannot be resolved. A
/// provider error counts as present, so a link is never dropped on a doubt.
fn texture_in_stack(manager: &ResourceManager, resref: &str) -> bool {
    let Ok(name) = ResRef::new(resref) else {
        return false;
    };
    manager
        .trace_texture(&name)
        .map_or(true, |found| !found.is_empty())
}

/// The names among `names` that the stack cannot resolve (converter version
/// 16: the model gets no link to them).
fn unavailable_textures<'a>(
    manager: &ResourceManager,
    names: impl IntoIterator<Item = &'a str>,
) -> BTreeSet<String> {
    names
        .into_iter()
        .filter(|n| !texture_in_stack(manager, n))
        .map(str::to_owned)
        .collect()
}

/// The textures `mdl` links to from the file itself: bitmaps, lightmaps and
/// emitter particle textures.
fn linked_texture_names(mdl: &Mdl) -> BTreeSet<&str> {
    let mut out = BTreeSet::new();
    for node in &mdl.nodes {
        if let Some(mesh) = &node.mesh {
            out.extend(mesh.bitmap_name());
            out.extend(mesh.lightmap_name());
        }
        if let Some(e) = &node.emitter {
            out.extend(e.texture_name());
        }
    }
    out
}

/// The texture `appearance.2da` gives the body model `resref`, for a model that
/// names none itself: `tex<letter>` and `01` of the first split-body row
/// (`modeltype` `B`) whose `model<letter>` it is, or `racetex` of the first
/// other row whose `race` it is (`texa` and `01` when the row has none). Names
/// the stack does not hold are passed over.
fn appearance_texture(manager: &ResourceManager, resref: &str) -> Option<String> {
    let mut tables = Tables::new(manager);
    let rows = tables.table("appearance")?.row_count();
    (0..rows).find_map(|row| {
        let split = tables.cell("appearance", row, "modeltype").as_deref() == Some("b");
        let named: Vec<String> = if split {
            BODY_MODEL_COLUMNS
                .iter()
                .filter_map(|c| {
                    let model = tables.cell("appearance", row, c)?;
                    let letter = c.strip_prefix("model").filter(|_| model == resref)?;
                    let base = tables.cell("appearance", row, &format!("tex{letter}"))?;
                    Some(format!("{base}01"))
                })
                .collect()
        } else if tables.cell("appearance", row, "race").as_deref() == Some(resref) {
            let own = tables.cell("appearance", row, "racetex");
            let first = tables.cell("appearance", row, "texa");
            own.into_iter()
                .chain(first.map(|t| format!("{t}01")))
                .collect()
        } else {
            Vec::new()
        };
        named.into_iter().find(|t| holds_texture(manager, t))
    })
}

/// Gives the meshes of a body that names no texture the one the appearance
/// table has for it (converter version 33, ADR-0004 section 44).
fn dress_from_appearance(manager: &ResourceManager, resref: &str, mdl: &mut Mdl) {
    if waits_for_texture(mdl)
        && let Some(texture) = appearance_texture(manager, &resref.to_ascii_lowercase())
    {
        dress_unnamed_meshes(mdl, &texture);
    }
}

/// Fills [`ModelOptions::textures`] and [`ModelOptions::surfaces`] for the
/// bitmaps of `mdl`, and the surfaces for the environment and bump maps their
/// TXI names (converter version 14), and [`ModelOptions::missing_textures`]
/// for the textures the model links to that the stack does not hold (converter
/// version 16).
fn fill_texture_options(
    manager: &ResourceManager,
    memo: &TraitsMemo,
    mdl: &Mdl,
    options: &mut ModelOptions,
) {
    options.missing_textures = unavailable_textures(manager, linked_texture_names(mdl));
    for bitmap in mdl
        .nodes
        .iter()
        .filter_map(|n| n.mesh.as_ref()?.bitmap_name())
    {
        let Some(facts) = texture_facts(manager, memo, bitmap) else {
            continue;
        };
        let bump = surface_bump_name(&facts.surface.txi);
        for named in surface_texture_names(&facts.surface.txi) {
            // A bump map needs its pixels examined, so an entry made for the
            // same texture as a bitmap (or an environment map) is replaced.
            let is_bump = bump.as_deref() == Some(named.as_str());
            if options
                .surfaces
                .get(&named)
                .is_some_and(|t| !is_bump || t.greyscale.is_some())
            {
                continue;
            }
            let f = if is_bump {
                bump_texture_facts(manager, memo, &named)
            } else {
                texture_facts(manager, memo, &named)
            };
            if let Some(f) = f {
                options.surfaces.insert(named, f.surface);
            }
        }
        options.textures.insert(bitmap.to_owned(), facts.traits);
        options
            .surfaces
            .entry(bitmap.to_owned())
            .or_insert(facts.surface);
    }
}

/// What the resource stack adds to a model before it is converted: the texture
/// of a body that names none, the supermodels' animations and the facts of its
/// textures.
pub(crate) fn model_options(
    manager: &ResourceManager,
    memo: &TraitsMemo,
    resref: &str,
    mdl: &mut Mdl,
    supermodels: &[Vec<u8>],
) -> Result<ModelOptions, AssetError> {
    dress_from_appearance(manager, resref, mdl);
    let mut options = ModelOptions::default();
    for bytes in supermodels {
        let (header, animations) = Mdl::parse_animations(bytes)?;
        options.supermodel_chain.push(SupermodelLevel {
            animation_scale: header.animation_scale,
            animations,
        });
    }
    fill_texture_options(manager, memo, mdl, &mut options);
    Ok(options)
}

/// The body or head `mdl` with the clips of a staged scene that were made for
/// it. `None` when it is a head on its own that the clips do not move. A full
/// body that carries its head (a hologram figure) always has a variant: its
/// clip places it (ADR-0033 amendment 3).
pub(crate) fn convert_stunt(
    manager: &ResourceManager,
    memo: &TraitsMemo,
    body: &str,
    mdl: &mut Mdl,
    supermodels: &[Vec<u8>],
    stunt_animations: Vec<cotoroid_formats::mdl::Animation>,
) -> Result<Option<ModelOutput>, AssetError> {
    let is_head = crate::model::is_head_only_model(mdl);
    if is_head && !crate::model::head_needs_stunt_variant(mdl, &stunt_animations) {
        return Ok(None);
    }
    let mut options = model_options(manager, memo, body, mdl, supermodels)?;
    options.texture_uri_prefix = "../../textures/".to_owned();
    options.stunt_animations = stunt_animations;
    convert_model(mdl, &options).map(Some)
}

fn model_task(
    manager: &ResourceManager,
    layout: &CacheLayout,
    memo: &TraitsMemo,
    resref: &str,
    cached: Option<&ModelEntry>,
    store: Option<(&ModelStore, &StoreCounters)>,
) -> Outcome<ModelEntry> {
    let run = || -> Result<Outcome<ModelEntry>, AssetError> {
        let name = parse_resref(resref)?;
        let mdl_key = ResourceKey::new(name, ResourceType::Mdl);
        let mdx_key = ResourceKey::new(name, ResourceType::Mdx);
        let resolve = |k: &ResourceKey| {
            manager
                .resolve(k)
                .map_err(|e| AssetError::Resource(e.to_string()))
        };
        let Some(mdl_bytes) = resolve(&mdl_key)? else {
            return Ok(Outcome::Missing);
        };
        let mdx_bytes = resolve(&mdx_key)?;
        let source = source_info(&mdl_bytes);
        let mdx_source = mdx_bytes.as_ref().map(source_info);
        let timing = ModelTiming::parse(&mdl_bytes.bytes)?;
        let res = resolve_supermodel_chain(manager, resref, timing.header.supermodel.as_deref());
        let supermodel_chain = res.chain;
        let supermodel_sources = res.sources;
        let supermodel_mdl_bytes = res.mdl_bytes;
        let supermodel_error = res.error;

        if let Some(c) = cached {
            let sources_match = c.supermodel_sources.len() == supermodel_sources.len()
                && c.supermodel_sources
                    .iter()
                    .zip(&supermodel_sources)
                    .all(|(a, b)| a.sha256 == b.sha256);
            let same = c.source.sha256 == source.sha256
                && c.mdx.as_ref().map(|m| &m.sha256) == mdx_source.as_ref().map(|m| &m.sha256)
                && c.supermodel_chain == supermodel_chain
                && sources_match
                && layout.abs(&c.file).is_file()
                // (v16) The links depend on what the stack holds now.
                && unavailable_textures(manager, c.textures.iter().map(String::as_str))
                    .into_iter()
                    .eq(c.unavailable_textures.iter().cloned());
            if same {
                return Ok(Outcome::Cached(c.clone()));
            }
        }
        let mut mdl = Mdl::parse(
            &mdl_bytes.bytes,
            mdx_bytes.as_ref().map_or(&[], |m| m.bytes.as_slice()),
        )?;
        let options = model_options(manager, memo, resref, &mut mdl, &supermodel_mdl_bytes)?;
        let file = CacheLayout::model_rel(resref);
        // The model store: everything that decides the `.glb` and the entry
        // facts is in the key (see `crate::model_store`).
        let inputs = ModelKeyInputs {
            converter_version: crate::CONVERTER_VERSION,
            mdl: &mdl_bytes.bytes,
            mdx: mdx_bytes.as_ref().map(|m| m.bytes.as_slice()),
            supermodels: &supermodel_mdl_bytes,
            options: &options,
        };
        let key = store.map(|_| inputs.key());
        if let (Some((st, counters)), Some(key)) = (store, key.as_deref()) {
            match st.get(key) {
                ModelLookup::Hit(side, data) => {
                    let bytes = data.len() as u64;
                    place(&st.data_file(&side), &data, &layout.abs(&file))?;
                    counters.from_store.fetch_add(1, Ordering::Relaxed);
                    let side = *side;
                    let unavailable_textures =
                        unavailable_textures(manager, side.textures.iter().map(String::as_str))
                            .into_iter()
                            .collect();
                    return Ok(Outcome::Converted(
                        ModelEntry {
                            file,
                            bytes,
                            sha256: side.sha256,
                            source,
                            mdx: mdx_source,
                            textures: side.textures,
                            unavailable_textures,
                            supermodel: side.supermodel,
                            supermodel_chain,
                            supermodel_sources,
                            supermodel_error,
                            report: side.report,
                        },
                        bytes,
                    ));
                }
                ModelLookup::Corrupt => {
                    counters.corrupt.fetch_add(1, Ordering::Relaxed);
                }
                ModelLookup::Miss => {}
            }
        }
        let out = convert_model(&mdl, &options)?;
        // Stored first, so the cache file can be a hard link to the store's
        // copy: the store then costs no extra disk (a copy where the file
        // system cannot link).
        let mut stored_at = None;
        if let (Some((st, counters)), Some(key)) = (store, key.as_deref()) {
            if st.put(key, &inputs, &out).is_ok() {
                counters.stored.fetch_add(1, Ordering::Relaxed);
                stored_at = Some(st.data_path(key, "glb"));
            } else {
                counters.write_errors.fetch_add(1, Ordering::Relaxed);
            }
        }
        match stored_at {
            Some(src) => place(&src, &out.glb, &layout.abs(&file))?,
            None => write_file(&layout.abs(&file), &out.glb)?,
        }
        let bytes = out.glb.len() as u64;
        let unavailable_textures =
            unavailable_textures(manager, out.textures.iter().map(String::as_str))
                .into_iter()
                .collect();
        Ok(Outcome::Converted(
            ModelEntry {
                file,
                bytes,
                sha256: sha256_hex(&out.glb),
                source,
                mdx: mdx_source,
                textures: out.textures.into_iter().collect(),
                unavailable_textures,
                supermodel: out.supermodel,
                supermodel_chain,
                supermodel_sources,
                supermodel_error,
                report: out.report,
            },
            bytes,
        ))
    };
    run().unwrap_or_else(|e| Outcome::Failed(e.to_string()))
}

/// Converts a texture as the resource stack holds it.
pub(crate) fn convert_found(
    found: &Resolved,
    txi: Option<&TextureTxi>,
    options: ConvertOptions,
) -> Result<TextureOutput, AssetError> {
    let txi = txi.map(|t| t.bytes.as_slice());
    match found.key.restype {
        ResourceType::Tga => convert_tga_with_txi(&found.bytes, txi, options),
        _ => convert_tpc_with_txi(&found.bytes, txi, options),
    }
}

fn texture_task(
    manager: &ResourceManager,
    layout: &CacheLayout,
    resref: &str,
    cached: Option<&TextureEntry>,
    store: Option<(&TextureStore, &str, &StoreCounters)>,
    bc7: &Bc7Choice,
) -> Outcome<TextureEntry> {
    let run = || -> Result<Outcome<TextureEntry>, AssetError> {
        let name = parse_resref(resref)?;
        let Some(found) = manager
            .open_texture(&name)
            .map_err(|e| AssetError::Resource(e.to_string()))?
        else {
            return Ok(Outcome::Missing);
        };
        let source = source_info(&found);
        let txi = texture_txi(manager, &found)?;
        let txi_source = txi.as_ref().map(|t| source_info(&t.source));
        // (v19) The colour space comes from the texture alone (its own TXI
        // `isbumpmap`), never from which models a build happened to convert
        // first: the same source bytes always give the same DDS bytes.
        if let Some(c) = cached {
            let same = c.source.sha256 == source.sha256
                && c.source.key == source.key
                // (v20) The loose `.txi` appeared, changed or went away.
                && c.txi_source.as_ref().map(|t| (&t.key, &t.sha256))
                    == txi_source.as_ref().map(|t| (&t.key, &t.sha256))
                && c.files.iter().all(|f| layout.abs(f).is_file());
            if same {
                return Ok(Outcome::Cached(c.clone()));
            }
        }
        let options = ConvertOptions {
            encoder: bc7.get().clone(),
            ..ConvertOptions::default()
        };
        let bc7_large = options.encoder.large();
        let inputs = TextureKeyInputs {
            converter_version: crate::CONVERTER_VERSION,
            kind: match found.key.restype {
                ResourceType::Tga => SourceKind::Tga,
                _ => SourceKind::Tpc,
            },
            source: &found.bytes,
            txi: txi.as_ref().map(|t| t.bytes.as_slice()),
            bump_map: options.bump_map,
            quality: store.map_or("", |s| s.1),
            bc7_large: options.encoder.large().key_label(),
        };
        // (ADR-0004 section 26) A verified store entry is exactly what the
        // conversion below would write.
        let key = store.map(|_| inputs.key());
        if let (Some((st, _, counters)), Some(key)) = (store, key.as_deref()) {
            match st.get(key) {
                Lookup::Hit(side, data) => {
                    let out = side.clone().into_output(data);
                    let total = out.dds.len() as u64;
                    let files = CacheLayout::texture_rels(resref, out.kind);
                    if let Some(rel) = files.first() {
                        place(&st.data_file(&side), &out.dds, &layout.abs(rel))?;
                    }
                    counters.from_store.fetch_add(1, Ordering::Relaxed);
                    return Ok(Outcome::Converted(
                        texture_entry(out, files, source, txi_source, bc7_large),
                        total,
                    ));
                }
                Lookup::Corrupt => {
                    counters.corrupt.fetch_add(1, Ordering::Relaxed);
                }
                Lookup::Miss => {}
            }
        }
        let out = convert_found(&found, txi.as_ref(), options)?;
        // Stored first, so the cache file can be a hard link to the store's
        // copy (ADR-0004 section 29): the store then costs no extra disk.
        let mut stored_at = None;
        if let (Some((st, _, counters)), Some(key)) = (store, key.as_deref()) {
            if st.put(key, &inputs, &out).is_ok() {
                counters.stored.fetch_add(1, Ordering::Relaxed);
                stored_at = Some(st.data_path(key, "dds"));
            } else {
                counters.write_errors.fetch_add(1, Ordering::Relaxed);
            }
        }
        let files = CacheLayout::texture_rels(resref, out.kind);
        let total = out.dds.len() as u64;
        if let Some(rel) = files.first() {
            match stored_at {
                Some(src) => place(&src, &out.dds, &layout.abs(rel))?,
                None => write_file(&layout.abs(rel), &out.dds)?,
            }
        }
        Ok(Outcome::Converted(
            texture_entry(out, files, source, txi_source, bc7_large),
            total,
        ))
    };
    run().unwrap_or_else(|e| Outcome::Failed(e.to_string()))
}

fn texture_entry(
    out: TextureOutput,
    files: Vec<String>,
    source: SourceInfo,
    txi_source: Option<SourceInfo>,
    bc7_large: crate::bc::Bc7Large,
) -> TextureEntry {
    TextureEntry {
        bc7_large: bc7_large.key_label().to_owned(),
        files,
        kind: out.kind,
        width: out.width,
        height: out.height,
        format: out.format,
        has_alpha: out.has_alpha,
        source_mips: out.source_mips,
        bytes: out.dds.len() as u64,
        txi: out.txi,
        alpha_test: out.alpha_test,
        stored_format: out.stored_format,
        mips: out.mips,
        colour_space: out.colour_space,
        passthrough_mips: out.passthrough_mips,
        source_width: out.source_width,
        source_height: out.source_height,
        source,
        txi_source,
    }
}

impl<'a> Converter<'a> {
    /// Opens (or starts) the cache for `profile` under `cache_root`.
    ///
    /// # Errors
    ///
    /// I/O errors computing the fingerprint or reading an existing index.
    pub fn open(
        manager: &'a ResourceManager,
        profile: &ContentProfile,
        cache_root: &std::path::Path,
        manifest_root: Option<&std::path::Path>,
        quality: TextureQuality,
    ) -> Result<Self, AssetError> {
        let fp = fingerprint(profile, quality, manifest_root)?;
        let layout = CacheLayout::new(cache_root, &fp.profile, &fp.id);
        let index = Index::load_or_new(&layout, &fp)?;
        Ok(Self {
            manager,
            layout,
            fingerprint: fp,
            index,
            store: Some(TextureStore::new(cache_root)),
            model_store: Some(ModelStore::new(cache_root)),
            timings: None,
            bc7: Bc7Choice::default(),
        })
    }

    /// Turns the content-addressed texture store off (`--no-texture-store`):
    /// every texture is converted. The cache bytes are the same either way.
    #[must_use]
    pub fn without_texture_store(mut self) -> Self {
        self.store = None;
        self
    }

    /// Turns the content-addressed model store off (`--no-model-store`):
    /// every model is converted. The cache bytes are the same either way.
    #[must_use]
    pub fn without_model_store(mut self) -> Self {
        self.model_store = None;
        self
    }

    /// Lets the build encode BC7 on the graphics card when a quick test finds
    /// it faster than the CPU (ADR-0004 section 39). The test runs when the
    /// first texture needs encoding; [`Converter::bc7_report`] says what it
    /// chose.
    #[cfg(feature = "gpu")]
    #[must_use]
    pub fn with_gpu_bc7(mut self) -> Self {
        self.bc7.auto = true;
        self
    }

    /// One line on the BC7 encoder this build chose, once it has chosen
    /// (`None` before the first texture was encoded, and for a CPU-only
    /// build), with a note when the GPU failed during the build.
    #[must_use]
    pub fn bc7_report(&self) -> Option<String> {
        let (encoder, report) = self.bc7.chosen.get()?;
        let report = report.clone()?;
        Some(if encoder.gpu_failed() {
            format!("{report}; the GPU failed during the build, the CPU finished it")
        } else {
            report
        })
    }

    /// Records how long each model and texture takes (`assets build
    /// --timings`); [`Converter::take_timings`] returns them. Changes no output.
    #[must_use]
    pub fn with_timings(mut self) -> Self {
        self.timings = Some(Mutex::new(Vec::new()));
        self
    }

    /// The timings recorded since [`Converter::with_timings`], sorted by
    /// kind and resref; empty when not asked for.
    pub fn take_timings(&mut self) -> Vec<ItemTiming> {
        let mut v = self
            .timings
            .as_mut()
            .map(|m| {
                std::mem::take(
                    m.get_mut()
                        .unwrap_or_else(std::sync::PoisonError::into_inner),
                )
            })
            .unwrap_or_default();
        v.sort_by(|a, b| (a.kind, &a.resref).cmp(&(b.kind, &b.resref)));
        v
    }

    /// The time now, only when timings were asked for. Timings are a
    /// diagnostic of `assets build --timings`: never written to the cache and
    /// never read by the simulation, so the wall-clock ban does not reach them.
    #[allow(clippy::disallowed_methods)]
    fn clock(&self) -> Option<std::time::Instant> {
        self.timings.as_ref().map(|_| std::time::Instant::now())
    }

    fn record_phase(&self, name: &str, start: Option<std::time::Instant>) {
        if self.timings.is_some() {
            self.record(ItemTiming {
                kind: "phase",
                resref: name.to_owned(),
                micros: elapsed_micros(start),
                outcome: "converted",
                source_format: String::new(),
                stored_format: String::new(),
                width: 0,
                height: 0,
                bytes: 0,
            });
        }
    }

    fn record(&self, t: ItemTiming) {
        if let Some(m) = &self.timings {
            m.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(t);
        }
    }

    /// The model store in use, if any.
    #[must_use]
    pub fn model_store(&self) -> Option<&ModelStore> {
        self.model_store.as_ref()
    }

    /// The texture store in use, if any.
    #[must_use]
    pub fn texture_store(&self) -> Option<&TextureStore> {
        self.store.as_ref()
    }

    /// The cache layout.
    #[must_use]
    pub fn layout(&self) -> &CacheLayout {
        &self.layout
    }

    /// The cache fingerprint.
    #[must_use]
    pub fn fingerprint(&self) -> &Fingerprint {
        &self.fingerprint
    }

    /// The index as built so far.
    #[must_use]
    pub fn index(&self) -> &Index {
        &self.index
    }

    /// Writes the index, stamp and `LATEST` pointer.
    ///
    /// # Errors
    ///
    /// I/O errors.
    pub fn save_index(&self) -> Result<(), AssetError> {
        self.index.save(&self.layout, &self.fingerprint)
    }

    /// Converts what `request` asks for, and (with
    /// [`BuildRequest::dependencies`]) everything those assets name. Failures
    /// of single assets are recorded in the index and counted, not returned.
    ///
    /// # Errors
    ///
    /// Only for problems that stop the whole build (a bad resref in the
    /// request is a failure of that asset, not an error here).
    pub fn build(&mut self, request: &BuildRequest) -> Result<BuildSummary, AssetError> {
        self.build_with_progress(request, &Progress::new())
    }

    /// As [`Converter::build`], reporting through `progress` and stopping
    /// early when it is cancelled. The cache bytes are the same. The build runs
    /// on worker threads of its own, which have all ended when it returns, so
    /// the Godot extension can be unloaded after it.
    ///
    /// # Errors
    ///
    /// As [`Converter::build`]; [`AssetError::Cancelled`] after
    /// [`Progress::cancel`]. The caller does not save the index then.
    pub fn build_with_progress(
        &mut self,
        request: &BuildRequest,
        progress: &Progress,
    ) -> Result<BuildSummary, AssetError> {
        crate::workers::on_own_workers(|| self.build_on_workers(request, progress))?
    }

    fn build_on_workers(
        &mut self,
        request: &BuildRequest,
        progress: &Progress,
    ) -> Result<BuildSummary, AssetError> {
        let mut summary = BuildSummary::default();
        let counters = StoreCounters::default();
        summary.texture_store.enabled = self.store.is_some();
        let model_counters = StoreCounters::default();
        summary.model_store.enabled = self.model_store.is_some();
        let mut models_todo = request.models.clone();
        let mut textures_todo = request.textures.clone();
        let mut models_done: BTreeSet<String> = BTreeSet::new();
        let explicit_models = request.models.clone();
        let memo: TraitsMemo = Mutex::new(BTreeMap::new());
        let phase_start = self.clock();
        loop {
            let model_batch: Vec<String> = models_todo
                .iter()
                .filter(|m| !models_done.contains(*m))
                .cloned()
                .collect();
            if model_batch.is_empty() {
                break;
            }
            if progress.is_cancelled() {
                return Err(AssetError::Cancelled);
            }
            // Supermodels found by one wave are a later wave of this step, so
            // only the models total can grow.
            if models_done.is_empty() {
                progress.begin_step("models", model_batch.len());
            } else {
                progress.add_total(model_batch.len());
            }

            let results: Vec<ModelResult> = model_batch
                .par_iter()
                .map(|r| {
                    let t0 = self.clock();
                    let outcome = if progress.is_cancelled() {
                        Outcome::Missing
                    } else {
                        model_task(
                            self.manager,
                            &self.layout,
                            &memo,
                            r,
                            self.index.models.get(r),
                            self.model_store.as_ref().map(|s| (s, &model_counters)),
                        )
                    };
                    progress.tick();
                    if self.timings.is_some() {
                        self.record(ItemTiming {
                            kind: "model",
                            resref: r.clone(),
                            micros: elapsed_micros(t0),
                            outcome: outcome_name(&outcome),
                            source_format: String::new(),
                            stored_format: String::new(),
                            width: 0,
                            height: 0,
                            bytes: match &outcome {
                                Outcome::Converted(_, b) => *b,
                                _ => 0,
                            },
                        });
                    }
                    ModelResult {
                        resref: r.clone(),
                        outcome,
                    }
                })
                .collect();
            if progress.is_cancelled() {
                return Err(AssetError::Cancelled);
            }
            for r in results {
                models_done.insert(r.resref.clone());
                summary.models.requested += 1;
                if !explicit_models.contains(&r.resref) {
                    summary.supermodels_followed += 1;
                }
                match r.outcome {
                    Outcome::Converted(entry, bytes) => {
                        summary.models.converted += 1;
                        summary.bytes_written += bytes;
                        self.accept_model(
                            request,
                            &r.resref,
                            entry,
                            &mut models_todo,
                            &mut textures_todo,
                        );
                    }
                    Outcome::Cached(entry) => {
                        summary.models.cached += 1;
                        self.accept_model(
                            request,
                            &r.resref,
                            entry,
                            &mut models_todo,
                            &mut textures_todo,
                        );
                    }
                    Outcome::Missing => {
                        summary.models.missing += 1;
                        self.index.failures.insert(
                            format!("mdl:{}", r.resref),
                            "not in the resource stack".into(),
                        );
                    }
                    Outcome::Failed(e) => {
                        summary.models.failed += 1;
                        self.index.failures.insert(format!("mdl:{}", r.resref), e);
                    }
                }
            }
        }

        self.record_phase("models", phase_start);
        let phase_start = self.clock();
        // Every model is in, so every texture is known: one pass with a fixed
        // total. Models never read a texture's result (they keep their own
        // facts in `memo`), so converting textures last changes no output.
        {
            let batch: Vec<String> = textures_todo.iter().cloned().collect();
            progress.begin_step("textures", batch.len());
            // Choose the BC7 encoder before the workers start, so its CPU
            // timing is not taken on a machine busy with other textures (in
            // a modded build that made the CPU look nine times slower). A
            // texture whose source changed still chooses lazily.
            if self.bc7.auto
                && !progress.is_cancelled()
                && batch.iter().any(|r| !self.index.textures.contains_key(r))
            {
                let _ = self.bc7.get();
            }
            let results: Vec<TextureResult> = batch
                .par_iter()
                .map(|r| {
                    let t0 = self.clock();
                    let outcome = if progress.is_cancelled() {
                        Outcome::Missing
                    } else {
                        texture_task(
                            self.manager,
                            &self.layout,
                            r,
                            self.index.textures.get(r),
                            self.store
                                .as_ref()
                                .map(|s| (s, self.fingerprint.texture_quality.as_str(), &counters)),
                            &self.bc7,
                        )
                    };
                    progress.tick();
                    if self.timings.is_some() {
                        let entry = match &outcome {
                            Outcome::Converted(e, _) | Outcome::Cached(e) => Some(e),
                            _ => None,
                        };
                        self.record(ItemTiming {
                            kind: "texture",
                            resref: r.clone(),
                            micros: elapsed_micros(t0),
                            outcome: outcome_name(&outcome),
                            source_format: entry.map(|e| e.format.clone()).unwrap_or_default(),
                            stored_format: entry
                                .map(|e| format!("{:?}", e.stored_format))
                                .unwrap_or_default(),
                            width: entry.map_or(0, |e| e.source_width),
                            height: entry.map_or(0, |e| e.source_height),
                            bytes: match &outcome {
                                Outcome::Converted(_, b) => *b,
                                _ => 0,
                            },
                        });
                    }
                    TextureResult {
                        resref: r.clone(),
                        outcome,
                    }
                })
                .collect();
            if progress.is_cancelled() {
                return Err(AssetError::Cancelled);
            }
            for r in results {
                summary.textures.requested += 1;
                let key = format!("tex:{}", r.resref);
                match r.outcome {
                    Outcome::Converted(entry, bytes) => {
                        summary.textures.converted += 1;
                        summary.texture_stats.add(&entry);
                        summary.bytes_written += bytes;
                        self.index.failures.remove(&key);
                        self.index.textures.insert(r.resref, entry);
                    }
                    Outcome::Cached(entry) => {
                        summary.textures.cached += 1;
                        summary.texture_stats.add(&entry);
                        self.index.failures.remove(&key);
                        self.index.textures.insert(r.resref, entry);
                    }
                    Outcome::Missing => {
                        summary.textures.missing += 1;
                        self.index.textures.remove(&r.resref);
                        self.index
                            .failures
                            .insert(key, "not in the resource stack".into());
                    }
                    Outcome::Failed(e) => {
                        summary.textures.failed += 1;
                        self.index.failures.insert(key, e);
                    }
                }
            }
        }
        self.record_phase("textures", phase_start);
        if !request.stunt_variants.is_empty() {
            progress.begin_step("stunt variants", request.stunt_variants.len());
        }
        for (body, stunt) in &request.stunt_variants {
            if progress.is_cancelled() {
                return Err(AssetError::Cancelled);
            }
            let converted = self.convert_stunt_variant(body, stunt);
            progress.tick();
            match converted {
                Ok(Outcome::Converted(_, bytes)) => {
                    summary.stunts_converted += 1;
                    summary.bytes_written += bytes;
                }
                Ok(Outcome::Cached(_)) => {
                    summary.stunts_cached += 1;
                }
                Ok(Outcome::Missing) => {}
                Ok(Outcome::Failed(e)) => {
                    let key = format!("stunt:{body}:{stunt}");
                    self.index.failures.insert(key, e);
                }
                Err(e) => {
                    let key = format!("stunt:{body}:{stunt}");
                    self.index.failures.insert(key, e.to_string());
                }
            }
        }
        summary.texture_store.from_store = counters.from_store.load(Ordering::Relaxed);
        summary.texture_store.stored = counters.stored.load(Ordering::Relaxed);
        summary.texture_store.corrupt_discarded = counters.corrupt.load(Ordering::Relaxed);
        summary.texture_store.write_errors = counters.write_errors.load(Ordering::Relaxed);
        summary.model_store.from_store = model_counters.from_store.load(Ordering::Relaxed);
        summary.model_store.stored = model_counters.stored.load(Ordering::Relaxed);
        summary.model_store.corrupt_discarded = model_counters.corrupt.load(Ordering::Relaxed);
        summary.model_store.write_errors = model_counters.write_errors.load(Ordering::Relaxed);
        self.refresh_missing_textures();
        Ok(summary)
    }

    /// (ADR-0033) Converts or reuses from cache a stunt animation variant for `(body, stunt)`.
    pub(crate) fn convert_stunt_variant(
        &mut self,
        body: &str,
        stunt: &str,
    ) -> Result<Outcome<StuntEntry>, AssetError> {
        let body_resref = parse_resref(body)?;
        let stunt_resref = parse_resref(stunt)?;
        let body_mdl_key = ResourceKey::new(body_resref, ResourceType::Mdl);
        let body_mdx_key = ResourceKey::new(body_resref, ResourceType::Mdx);
        let stunt_mdl_key = ResourceKey::new(stunt_resref, ResourceType::Mdl);

        let Some(body_mdl_bytes) = self
            .manager
            .resolve(&body_mdl_key)
            .map_err(|e| AssetError::Resource(e.to_string()))?
        else {
            return Ok(Outcome::Missing);
        };
        let body_mdx_bytes = self
            .manager
            .resolve(&body_mdx_key)
            .map_err(|e| AssetError::Resource(e.to_string()))?;
        let Some(stunt_mdl_bytes) = self
            .manager
            .resolve(&stunt_mdl_key)
            .map_err(|e| AssetError::Resource(e.to_string()))?
        else {
            return Ok(Outcome::Missing);
        };

        let body_source = source_info(&body_mdl_bytes);
        let stunt_source = source_info(&stunt_mdl_bytes);

        let timing = ModelTiming::parse(&body_mdl_bytes.bytes)?;
        let res = resolve_supermodel_chain(self.manager, body, timing.header.supermodel.as_deref());
        let supermodel_sources = res.sources;
        let supermodel_mdl_bytes = res.mdl_bytes;

        let mut body_mdl = Mdl::parse(
            &body_mdl_bytes.bytes,
            body_mdx_bytes.as_ref().map_or(&[], |m| m.bytes.as_slice()),
        )?;
        dress_from_appearance(self.manager, body, &mut body_mdl);
        // (v16) The links to missing textures depend on what the stack holds.
        let unavailable = unavailable_textures(self.manager, linked_texture_names(&body_mdl));

        let mut digest_input = format!(
            "{}:{}:{}:{}",
            crate::CONVERTER_VERSION,
            body,
            body_source.sha256,
            stunt_source.sha256
        );
        for s in &supermodel_sources {
            digest_input.push(':');
            digest_input.push_str(&s.sha256);
        }
        for t in &unavailable {
            digest_input.push_str(":missing:");
            digest_input.push_str(t);
        }
        let digest = sha256_hex(digest_input.as_bytes());

        let variant_key = format!("{}__{}", file_stem(body), file_stem(stunt));
        if let Some(cached) = self.index.stunts.get(&variant_key)
            && cached.digest == digest
            && self.layout.abs(&cached.file).is_file()
        {
            return Ok(Outcome::Cached(cached.clone()));
        }

        let (_, stunt_anims) = Mdl::parse_animations(&stunt_mdl_bytes.bytes)?;

        let memo: TraitsMemo = Mutex::new(BTreeMap::new());
        let Some(out) = convert_stunt(
            self.manager,
            &memo,
            body,
            &mut body_mdl,
            &supermodel_mdl_bytes,
            stunt_anims,
        )?
        else {
            return Ok(Outcome::Missing);
        };
        let file = CacheLayout::stunt_rel(body, stunt);
        let abs_path = self.layout.abs(&file);
        write_file(&abs_path, &out.glb)?;
        let bytes = out.glb.len() as u64;
        let entry = StuntEntry {
            file,
            bytes,
            sha256: sha256_hex(&out.glb),
            body: body.to_ascii_lowercase(),
            stunt: stunt.to_ascii_lowercase(),
            digest,
        };
        self.index.stunts.insert(variant_key, entry.clone());
        Ok(Outcome::Converted(entry, bytes))
    }

    fn accept_model(
        &mut self,
        request: &BuildRequest,
        resref: &str,
        mut entry: ModelEntry,
        models_todo: &mut BTreeSet<String>,
        textures_todo: &mut BTreeSet<String>,
    ) {
        self.index.failures.remove(&format!("mdl:{resref}"));
        if request.dependencies {
            models_todo.extend(entry.supermodel_chain.iter().cloned());
            textures_todo.extend(entry.textures.iter().cloned());
        }
        entry.textures.sort();
        self.index.models.insert(resref.to_owned(), entry);
    }

    /// Recomputes which textures the indexed models name that are not in the
    /// stack.
    fn refresh_missing_textures(&mut self) {
        let mut missing: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (name, m) in &self.index.models {
            let gone: Vec<String> = m
                .textures
                .iter()
                .filter(|t| !self.index.textures.contains_key(*t))
                .cloned()
                .collect();
            if !gone.is_empty() {
                missing.insert(name.clone(), gone);
            }
        }
        self.index.missing_textures = missing;
    }
}

/// Every model and every texture (`.tpc` or `.tga`) in the stack, as the
/// `assets build --all` command asks for them: `(models, textures)`.
///
/// # Errors
///
/// [`AssetError::Resource`] when a provider cannot list its keys.
pub fn all_targets(
    manager: &ResourceManager,
) -> Result<(BTreeSet<String>, BTreeSet<String>), AssetError> {
    let mut models = BTreeSet::new();
    let mut textures = BTreeSet::new();
    for p in manager.providers() {
        let keys = p.keys().map_err(|e| AssetError::Resource(e.to_string()))?;
        for k in keys {
            match k.restype {
                ResourceType::Mdl => {
                    models.insert(k.resref.to_string());
                }
                ResourceType::Tpc | ResourceType::Tga => {
                    textures.insert(k.resref.to_string());
                }
                _ => {}
            }
        }
    }
    Ok((models, textures))
}

/// What a module needs, found through its data.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ModuleTargets {
    /// Model resrefs.
    pub models: BTreeSet<String>,
    /// Texture resrefs that module capsules hold themselves.
    pub textures: BTreeSet<String>,
    /// (v15, ADR-0033) Stunt variant pairs `(target_body, stunt_source)` needed by animated cutscenes.
    pub stunt_variants: BTreeSet<(String, String)>,
    /// (v15, ADR-0033) Stunt model sources found in module dialogues.
    pub stunts: BTreeSet<String>,
    /// The body textures a humanoid of the module can show:
    /// `tex<letter>` of each creature and player appearance row with the
    /// two-digit variations of the module's armour (and `01`), that exist in
    /// the stack. They are also in `textures`.
    pub body_textures: BTreeSet<String>,
    /// Body texture names the appearance rows and armour imply
    /// that the stack does not hold.
    pub body_textures_missing: BTreeSet<String>,
    /// Observations (what was and was not found).
    pub notes: Vec<String>,
}

/// The room names of a layout (`.lyt`), lowercased, in layout order, read
/// with `cotoroid_formats::lyt` (placeholder names such as `****` are kept,
/// as the room index counts them). `None` when the layout does not parse.
#[must_use]
pub fn lyt_rooms(bytes: &[u8]) -> Option<Vec<String>> {
    let (lyt, _notes) = Lyt::parse(bytes).ok()?;
    Some(lyt.rooms.iter().map(LytRoom::key).collect())
}

struct Tables<'a> {
    manager: &'a ResourceManager,
    cache: BTreeMap<String, Option<TwoDa>>,
    /// Appearance rows of the creatures and players found (body textures).
    body_rows: BTreeSet<usize>,
    /// `(letter, variation)` of every armour item found: the `bodyvar` of its
    /// base item and its `TextureVar` (at least 1).
    body_variants: BTreeSet<(char, u8)>,
    /// The groups of `appearance.2da` rows whose model cells point at one
    /// another (`&` and a number; KotOR II's Handmaiden), once looked for.
    linked_rows: Option<Vec<BTreeSet<usize>>>,
}

impl<'a> Tables<'a> {
    fn new(manager: &'a ResourceManager) -> Self {
        Self {
            manager,
            cache: BTreeMap::new(),
            body_rows: BTreeSet::new(),
            body_variants: BTreeSet::new(),
            linked_rows: None,
        }
    }

    fn table(&mut self, table: &str) -> Option<&TwoDa> {
        if !self.cache.contains_key(table) {
            let parsed = ResRef::new(table)
                .ok()
                .map(|r| ResourceKey::new(r, ResourceType::TwoDa))
                .and_then(|k| self.manager.resolve(&k).ok().flatten())
                .and_then(|r| TwoDa::parse(&r.bytes).ok());
            self.cache.insert(table.to_owned(), parsed);
        }
        self.cache.get(table)?.as_ref()
    }

    fn cell(&mut self, table: &str, row: usize, column: &str) -> Option<String> {
        let t = self.table(table)?;
        let v = t.cell_by_name(row, column)?;
        let v = v.trim().to_ascii_lowercase();
        (!v.is_empty() && v != "****" && v != "null").then_some(v)
    }

    /// `row` and every row it can show the body of: those its model cells
    /// point at, and those that point at the same.
    fn body_family(&mut self, row: usize) -> Vec<usize> {
        if self.linked_rows.is_none() {
            let mut groups: Vec<BTreeSet<usize>> = Vec::new();
            if let Some(t) = self.table("appearance") {
                for from in 0..t.row_count() {
                    let mut group: BTreeSet<usize> = BODY_MODEL_COLUMNS
                        .iter()
                        .filter_map(|c| {
                            t.cell_by_name(from, c)?
                                .trim()
                                .strip_prefix('&')?
                                .parse()
                                .ok()
                        })
                        .collect();
                    if group.is_empty() {
                        continue;
                    }
                    group.insert(from);
                    groups.retain(|g| {
                        let shared = !g.is_disjoint(&group);
                        if shared {
                            group.extend(g);
                        }
                        !shared
                    });
                    groups.push(group);
                }
            }
            self.linked_rows = Some(groups);
        }
        let group = self.linked_rows.iter().flatten().find(|g| g.contains(&row));
        group.map_or_else(|| vec![row], |g| g.iter().copied().collect())
    }
}

fn template_gff(manager: &ResourceManager, resref: &str, ty: ResourceType) -> Option<Gff> {
    let key = ResourceKey::new(ResRef::new(resref).ok()?, ty);
    let found = manager.resolve(&key).ok()??;
    Gff::parse(&found.bytes).ok()
}

fn index_of(s: &Struct, label: &str) -> Option<usize> {
    s.get_integer(label).and_then(|v| usize::try_from(v).ok())
}

fn item_model_candidate(s: &Struct, tables: &mut Tables<'_>) -> Option<String> {
    let base_item = index_of(s, "BaseItem")?;
    let item_class = tables.cell("baseitems", base_item, "itemclass")?;
    let variation = s
        .get_integer("ModelVariation")
        .or_else(|| s.get_integer("BodyVariation"))
        .and_then(|v| u8::try_from(v).ok())
        .filter(|v| *v > 0)
        .unwrap_or(1);
    Some(format!("{item_class}_{variation:03}"))
}

/// Notes the body letter and texture variation of an armour item (a base item
/// whose `bodyvar` names a letter).
fn note_body_item(s: &Struct, tables: &mut Tables<'_>) {
    let Some(base_item) = index_of(s, "BaseItem") else {
        return;
    };
    let Some(letter) = tables
        .cell("baseitems", base_item, "bodyvar")
        .and_then(|v| single_body_letter(&v))
    else {
        return;
    };
    let variation = s
        .get_integer("TextureVar")
        .and_then(|v| u8::try_from(v).ok())
        .filter(|v| *v > 0)
        .unwrap_or(1);
    tables.body_variants.insert((letter, variation));
}

/// The body models of an `appearance.2da` row; KotOR I has the first ten.
const BODY_MODEL_COLUMNS: [&str; 14] = [
    "modela", "modelb", "modelc", "modeld", "modele", "modelf", "modelg", "modelh", "modeli",
    "modelj", "modelk", "modell", "modelm", "modeln",
];

/// The letter a lowercase `bodyvar` cell names (KotOR I has `a` to `j`, KotOR II
/// `a` to `n`).
fn single_body_letter(cell: &str) -> Option<char> {
    let mut chars = cell.chars();
    let c = chars.next()?;
    (chars.next().is_none() && c.is_ascii_lowercase()).then_some(c)
}

fn collect_items_from_struct(
    s: &Struct,
    tables: &mut Tables<'_>,
    candidates: &mut BTreeSet<String>,
    uti_resrefs: &mut BTreeSet<String>,
) {
    if let Some(c) = item_model_candidate(s, tables) {
        candidates.insert(c);
    }
    note_body_item(s, tables);
    for list_name in ["Equip_ItemList", "ItemList"] {
        if let Some(list) = s.get_list(list_name) {
            for item in list {
                if let Some(c) = item_model_candidate(item, tables) {
                    candidates.insert(c);
                }
                note_body_item(item, tables);
                if let Some(r) = item.get_resref("EquippedRes") {
                    uti_resrefs.insert(r.as_str().trim().to_ascii_lowercase());
                }
                if let Some(r) = item.get_resref("InventoryRes") {
                    uti_resrefs.insert(r.as_str().trim().to_ascii_lowercase());
                }
            }
        }
    }
}

fn collect_creature_models(
    s: &Struct,
    tables: &mut Tables<'_>,
    candidates: &mut BTreeSet<String>,
    uti_resrefs: &mut BTreeSet<String>,
) {
    let own = index_of(s, "Appearance_Type");
    for row in own.map(|r| tables.body_family(r)).unwrap_or_default() {
        tables.body_rows.insert(row);
        candidates.extend(tables.cell("appearance", row, "race"));
        for col in BODY_MODEL_COLUMNS {
            candidates.extend(tables.cell("appearance", row, col));
        }
        for col in ["normalhead", "backuphead"] {
            if let Some(h) = tables
                .cell("appearance", row, col)
                .and_then(|v| v.parse::<usize>().ok())
            {
                candidates.extend(tables.cell("heads", h, "head"));
            }
        }
    }
    collect_items_from_struct(s, tables, candidates, uti_resrefs);
}

/// The item template the character creator dresses its preview body in (ADR-0044): the converter notes its body letter and texture variation
/// so the cache holds the bodies the creator shows.
pub const PREVIEW_CLOTHES: &str = "g_a_clothes01";

/// Adds the models of every body and head the character creator can show: for
/// each `portraits.2da` row with `forpc` set, the three builds
/// (`appearancenumber`, `appearance_s`, `appearance_l`) in every body letter,
/// and their heads; and notes the body variant of [`PREVIEW_CLOTHES`] for the
/// textures. It does not depend on the module.
fn collect_player_models(tables: &mut Tables<'_>, candidates: &mut BTreeSet<String>) {
    if let Some(clothes) = template_gff(tables.manager, PREVIEW_CLOTHES, ResourceType::Uti) {
        note_body_item(&clothes.root, tables);
    }
    let Some(portraits) = tables.table("portraits") else {
        return;
    };
    let row_count = portraits.row_count();
    let mut app_rows = BTreeSet::new();
    for row in 0..row_count {
        let for_pc = portraits
            .cell_by_name(row, "forpc")
            .map(str::trim)
            .is_some_and(|v| v != "0" && v != "****" && !v.is_empty());
        if for_pc {
            for col in ["appearancenumber", "appearance_s", "appearance_l"] {
                if let Some(app_str) = portraits.cell_by_name(row, col).map(str::trim)
                    && let Ok(app_row) = app_str.parse::<usize>()
                {
                    app_rows.insert(app_row);
                }
            }
        }
    }
    for app_row in app_rows {
        tables.body_rows.insert(app_row);
        candidates.extend(tables.cell("appearance", app_row, "race"));
        for col in BODY_MODEL_COLUMNS {
            candidates.extend(tables.cell("appearance", app_row, col));
        }
        for col in ["normalhead", "backuphead"] {
            if let Some(h) = tables
                .cell("appearance", app_row, col)
                .and_then(|v| v.parse::<usize>().ok())
            {
                candidates.extend(tables.cell("heads", h, "head"));
            }
        }
    }
}

fn collect_placeable_models(
    s: &Struct,
    tables: &mut Tables<'_>,
    candidates: &mut BTreeSet<String>,
    uti_resrefs: &mut BTreeSet<String>,
) {
    if let Some(row) = index_of(s, "Appearance") {
        candidates.extend(tables.cell("placeables", row, "modelname"));
    }
    collect_items_from_struct(s, tables, candidates, uti_resrefs);
}

fn collect_door_models(s: &Struct, tables: &mut Tables<'_>, candidates: &mut BTreeSet<String>) {
    if let Some(row) = index_of(s, "GenericType") {
        candidates.extend(tables.cell("genericdoors", row, "modelname"));
    }
}

fn resolve_candidates_and_utis(
    manager: &ResourceManager,
    tables: &mut Tables<'_>,
    mut candidates: BTreeSet<String>,
    mut uti_resrefs: BTreeSet<String>,
    out: &mut ModuleTargets,
) -> usize {
    let mut processed_utis = BTreeSet::new();
    while let Some(uti_name) = uti_resrefs.pop_first() {
        if !processed_utis.insert(uti_name.clone()) {
            continue;
        }
        if let Some(uti) = template_gff(manager, &uti_name, ResourceType::Uti) {
            if let Some(c) = item_model_candidate(&uti.root, tables) {
                candidates.insert(c);
            }
            note_body_item(&uti.root, tables);
            collect_items_from_struct(&uti.root, tables, &mut candidates, &mut uti_resrefs);
        }
    }
    let mut found = 0_usize;
    for name in candidates {
        let exists = ResRef::new(&name)
            .ok()
            .map(|r| ResourceKey::new(r, ResourceType::Mdl))
            .and_then(|k| manager.lookup(&k).ok().flatten())
            .is_some();
        if exists {
            out.models.insert(name);
            found += 1;
        }
    }
    found
}

/// Whether the stunt model `name` (lowercase) resolves and has its clips in
/// area space (ADR-0033 amendment 2), the core's test for staging a
/// conversation with neither `AnimatedCut` nor a camera model.
fn stunt_model_in_area_space(manager: &ResourceManager, name: &str) -> bool {
    ResRef::new(name)
        .ok()
        .map(|r| ResourceKey::new(r, ResourceType::Mdl))
        .and_then(|k| manager.resolve(&k).ok().flatten())
        .is_some_and(|found| cotoroid_formats::mdl::stunt_clips_in_area_space(&found.bytes))
}

/// Finds the models and textures `module` needs. The module must already be
/// the manager's current module (so its capsules are in the stack).
///
/// # Errors
///
/// Resource-stack errors listing the capsules.
pub fn module_targets(
    manager: &ResourceManager,
    module: &ResRef,
) -> Result<ModuleTargets, AssetError> {
    let mut out = ModuleTargets::default();
    let mut candidates: BTreeSet<String> = BTreeSet::new();
    let mut uti_resrefs: BTreeSet<String> = BTreeSet::new();
    let mut utc_resrefs: BTreeSet<String> = BTreeSet::new();
    let mut utp_resrefs: BTreeSet<String> = BTreeSet::new();
    let mut utd_resrefs: BTreeSet<String> = BTreeSet::new();
    let mut module_stunts: BTreeSet<String> = BTreeSet::new();

    // 1. Whatever the module's own capsules hold.
    for kind in [ProviderKind::ModuleCapsule, ProviderKind::ModuleLips] {
        for p in manager.layer(kind) {
            for k in p.keys().map_err(|e| AssetError::Resource(e.to_string()))? {
                match k.restype {
                    ResourceType::Mdl => {
                        out.models.insert(k.resref.to_string());
                    }
                    ResourceType::Tpc | ResourceType::Tga => {
                        out.textures.insert(k.resref.to_string());
                    }
                    ResourceType::Dlg => {
                        if let Ok(Some(found)) = manager.resolve(&k)
                            && let Ok(dlg) = cotoroid_formats::dlg::Dlg::parse(&found.bytes)
                            && dlg
                                .stages_stunt_actors_with(|m| stunt_model_in_area_space(manager, m))
                        {
                            for stunt in &dlg.stunts {
                                if let Some(stunt_model) = &stunt.stunt_model {
                                    let sm = stunt_model.as_str().trim().to_ascii_lowercase();
                                    out.models.insert(sm.clone());
                                    module_stunts.insert(sm);
                                }
                            }
                        }
                    }
                    ResourceType::Uti => {
                        uti_resrefs.insert(k.resref.to_string());
                    }
                    ResourceType::Utc => {
                        utc_resrefs.insert(k.resref.to_string());
                    }
                    ResourceType::Utp => {
                        utp_resrefs.insert(k.resref.to_string());
                    }
                    ResourceType::Utd => {
                        utd_resrefs.insert(k.resref.to_string());
                    }
                    ResourceType::Ncs => {
                        if let Ok(Some(found)) = manager.resolve(&k)
                            && let Ok(ncs) = Ncs::parse(&found.bytes)
                        {
                            for instr in &ncs.instructions {
                                if let Operands::Str(bytes) = &instr.operands
                                    && let Ok(s) = std::str::from_utf8(bytes)
                                {
                                    let s = s.trim().to_ascii_lowercase();
                                    if let Ok(r) = ResRef::new(&s) {
                                        if manager
                                            .lookup(&ResourceKey::new(r, ResourceType::Uti))
                                            .ok()
                                            .flatten()
                                            .is_some()
                                        {
                                            uti_resrefs.insert(s.clone());
                                        }
                                        if manager
                                            .lookup(&ResourceKey::new(r, ResourceType::Utc))
                                            .ok()
                                            .flatten()
                                            .is_some()
                                        {
                                            utc_resrefs.insert(s);
                                        }
                                    }
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    let literal = out.models.len() + out.textures.len();
    out.notes.push(format!(
        "module capsules hold {literal} models and textures themselves"
    ));

    let mut tables = Tables::new(manager);
    let mut creature_models: BTreeSet<String> = BTreeSet::new();

    for name in utc_resrefs {
        if let Some(t) = template_gff(manager, &name, ResourceType::Utc) {
            collect_creature_models(&t.root, &mut tables, &mut creature_models, &mut uti_resrefs);
        }
    }
    collect_player_models(&mut tables, &mut creature_models);
    candidates.extend(creature_models.clone());
    for name in utp_resrefs {
        if let Some(t) = template_gff(manager, &name, ResourceType::Utp) {
            collect_placeable_models(&t.root, &mut tables, &mut candidates, &mut uti_resrefs);
        }
    }
    for name in utd_resrefs {
        if let Some(t) = template_gff(manager, &name, ResourceType::Utd) {
            collect_door_models(&t.root, &mut tables, &mut candidates);
        }
    }
    let capsule_found =
        resolve_candidates_and_utis(manager, &mut tables, candidates, uti_resrefs, &mut out);
    if capsule_found > 0 {
        out.notes.push(format!(
            "{capsule_found} candidate models resolved from module capsule templates, items and scripts"
        ));
    }

    // 2. The areas of the module (its `.ifo` names them; the area resref is
    // usually not the module name).
    // The module's .ifo is always called `module`.
    let ifo_key = ResourceKey::new(
        ResRef::new("module").map_err(|_| AssetError::BadResRef("module".into()))?,
        ResourceType::Ifo,
    );
    let mut areas: Vec<ResRef> = manager
        .resolve(&ifo_key)
        .map_err(|e| AssetError::Resource(e.to_string()))?
        .and_then(|r| Gff::parse(&r.bytes).ok())
        .map(|g| {
            g.root
                .get_list("Mod_Area_list")
                .unwrap_or(&[])
                .iter()
                .filter_map(|s| s.get_resref("Area_Name"))
                .filter_map(|n| ResRef::new(n.as_str()).ok())
                .collect()
        })
        .unwrap_or_default();
    if areas.is_empty() {
        out.notes
            .push("no areas named by the .ifo; trying the module name".to_owned());
        areas.push(*module);
    }
    out.notes.push(format!("{} area(s)", areas.len()));
    for area in areas {
        area_targets(manager, &mut tables, &area, &mut creature_models, &mut out)?;
    }
    add_body_textures(manager, &mut tables, &mut out);
    add_dark_faces(manager, &mut tables, &mut out);
    for stunt in &module_stunts {
        for model in &creature_models {
            if out.models.contains(model) {
                out.stunt_variants.insert((model.clone(), stunt.clone()));
            }
        }
    }
    out.stunts = module_stunts;
    Ok(out)
}

/// Adds the body textures the module's humanoids can show: for
/// each creature and player appearance row, `tex<letter>` with the variation
/// `01` for the default body (letter `a`), and, for every armour found, its
/// letter with its variation and with `01` (the fallback of the rule), and the
/// same of the dark side (`tex<letter>evil`). Only
/// names the stack holds are added to `out.textures`; the rest are listed.
fn add_body_textures(manager: &ResourceManager, tables: &mut Tables<'_>, out: &mut ModuleTargets) {
    let rows: Vec<usize> = tables.body_rows.iter().copied().collect();
    let variants: Vec<(char, u8)> = tables.body_variants.iter().copied().collect();
    let mut named: BTreeSet<String> = BTreeSet::new();
    for row in rows {
        // A full model's own colours.
        named.extend(tables.cell("appearance", row, "racetex"));
        // The usual texture and the dark side's.
        for side in ["", "evil"] {
            if let Some(base) = tables.cell("appearance", row, &format!("texa{side}")) {
                named.insert(format!("{base}01"));
            }
            for (letter, variation) in &variants {
                let Some(base) = tables.cell("appearance", row, &format!("tex{letter}{side}"))
                else {
                    continue;
                };
                named.insert(format!("{base}01"));
                named.insert(format!("{base}{variation:02}"));
            }
        }
    }
    for name in named {
        if holds_texture(manager, &name) {
            out.textures.insert(name.clone());
            out.body_textures.insert(name);
        } else {
            out.body_textures_missing.insert(name);
        }
    }
    out.notes.push(format!(
        "{} armour variants; {} body textures held (added), {} named but not in the stack",
        tables.body_variants.len(),
        out.body_textures.len(),
        out.body_textures_missing.len()
    ));
}

/// Adds the dark-side faces of the heads the module's creatures and the player
/// can have (`heads.2da` `headtexe` to `headtexvvve`) that the stack holds.
/// A whole build converts every texture anyway.
fn add_dark_faces(manager: &ResourceManager, tables: &mut Tables<'_>, out: &mut ModuleTargets) {
    let rows: Vec<usize> = tables.body_rows.iter().copied().collect();
    let mut named: BTreeSet<String> = BTreeSet::new();
    for row in rows {
        for col in ["normalhead", "backuphead"] {
            let Some(head) = tables
                .cell("appearance", row, col)
                .and_then(|v| v.parse::<usize>().ok())
            else {
                continue;
            };
            for dark in ["headtexe", "headtexve", "headtexvve", "headtexvvve"] {
                named.extend(tables.cell("heads", head, dark));
            }
        }
    }
    let before = out.textures.len();
    out.textures
        .extend(named.into_iter().filter(|n| holds_texture(manager, n)));
    out.notes.push(format!(
        "{} dark-side faces added",
        out.textures.len() - before
    ));
}

/// Whether the stack holds the texture `name`.
fn holds_texture(manager: &ResourceManager, name: &str) -> bool {
    ResRef::new(name).ok().is_some_and(|r| {
        [ResourceType::Tpc, ResourceType::Tga]
            .into_iter()
            .any(|ty| {
                manager
                    .lookup(&ResourceKey::new(r, ty))
                    .ok()
                    .flatten()
                    .is_some()
            })
    })
}

fn area_targets(
    manager: &ResourceManager,
    tables: &mut Tables<'_>,
    area: &ResRef,
    creature_models: &mut BTreeSet<String>,
    out: &mut ModuleTargets,
) -> Result<(), AssetError> {
    // The rooms of the layout.
    let lyt_key = ResourceKey::new(*area, ResourceType::Lyt);
    match manager
        .resolve(&lyt_key)
        .map_err(|e| AssetError::Resource(e.to_string()))?
    {
        Some(found) => {
            if let Some(rooms) = lyt_rooms(&found.bytes) {
                out.notes
                    .push(format!("layout lists {} rooms", rooms.len()));
                out.models.extend(rooms);
            } else {
                out.notes
                    .push("the layout (.lyt) does not parse".to_owned());
            }
        }
        None => out.notes.push("no layout (.lyt) in the stack".to_owned()),
    }

    // The area's objects.
    let git_key = ResourceKey::new(*area, ResourceType::Git);
    let Some(git) = manager
        .resolve(&git_key)
        .map_err(|e| AssetError::Resource(e.to_string()))?
        .and_then(|r| Gff::parse(&r.bytes).ok())
    else {
        out.notes.push("no readable .git in the stack".to_owned());
        return Ok(());
    };
    let mut candidates: BTreeSet<String> = BTreeSet::new();
    let mut uti_resrefs: BTreeSet<String> = BTreeSet::new();
    let mut object_count = 0_usize;

    if let Some(list) = git.root.get_list("Door List") {
        for entry in list {
            collect_door_models(entry, tables, &mut candidates);
            if let Some(template) = entry.get_resref("TemplateResRef")
                && let Some(t) = template_gff(manager, template.as_str(), ResourceType::Utd)
            {
                object_count += 1;
                collect_door_models(&t.root, tables, &mut candidates);
            }
        }
    }
    if let Some(list) = git.root.get_list("Placeable List") {
        for entry in list {
            collect_placeable_models(entry, tables, &mut candidates, &mut uti_resrefs);
            if let Some(template) = entry.get_resref("TemplateResRef")
                && let Some(t) = template_gff(manager, template.as_str(), ResourceType::Utp)
            {
                object_count += 1;
                collect_placeable_models(&t.root, tables, &mut candidates, &mut uti_resrefs);
            }
        }
    }
    if let Some(list) = git.root.get_list("Creature List") {
        for entry in list {
            collect_creature_models(entry, tables, creature_models, &mut uti_resrefs);
            if let Some(template) = entry.get_resref("TemplateResRef")
                && let Some(t) = template_gff(manager, template.as_str(), ResourceType::Utc)
            {
                object_count += 1;
                collect_creature_models(&t.root, tables, creature_models, &mut uti_resrefs);
            }
        }
    }
    candidates.extend(creature_models.clone());

    let found = resolve_candidates_and_utis(manager, tables, candidates, uti_resrefs, out);
    out.notes.push(format!(
        "{object_count} door, placeable and creature templates resolved; {found} candidate models exist"
    ));
    Ok(())
}

/// Converts the single 2D texture `resref` (a GUI image such as an item icon)
/// to `<cache_dir>/icons/<stem>.png` and returns that path, converting only
/// the first time. The file is outside the model/texture index (ADR-0004
/// layout is unchanged: no index entry, no converter version bump); a cache
/// rebuild may delete or ignore it and the next call writes it again.
/// `Ok(None)` when the stack has no such texture or it is a cube map.
///
/// # Errors
///
/// A bad resref, an unreadable or malformed texture, or an I/O error.
pub fn convert_icon(
    manager: &ResourceManager,
    cache_dir: &std::path::Path,
    resref: &str,
) -> Result<Option<std::path::PathBuf>, AssetError> {
    let resref = resref.to_ascii_lowercase();
    let path = cache_dir
        .join("icons")
        .join(format!("{}.png", crate::cache::file_stem(&resref)));
    if path.is_file() {
        return Ok(Some(path));
    }
    let name = parse_resref(&resref)?;
    let Some(found) = manager
        .open_texture(&name)
        .map_err(|e| AssetError::Resource(e.to_string()))?
    else {
        return Ok(None);
    };
    let out = match found.key.restype {
        ResourceType::Tga => tga_top_png(&found.bytes)?,
        _ => tpc_top_png(&found.bytes)?,
    };
    if out.kind != TextureKind::Flat {
        return Ok(None);
    }
    write_file(&path, &out.png)?;
    Ok(Some(path))
}

/// A `cycle` texture (a flipbook: `proceduretype cycle` in its TXI) as one PNG
/// with the frames in their grid, `<cache_dir>/icons/<stem>.cycle.png`,
/// converted only the first time, and how to play it. Outside the index like
/// [`convert_icon`], whose PNG of the same texture is not a flipbook.
/// `Ok(None)` when the stack has no such texture or it is not a cycle.
///
/// # Errors
///
/// As [`convert_icon`].
pub fn convert_flipbook(
    manager: &ResourceManager,
    cache_dir: &std::path::Path,
    resref: &str,
) -> Result<Option<(std::path::PathBuf, Flipbook)>, AssetError> {
    let resref = resref.to_ascii_lowercase();
    let name = parse_resref(&resref)?;
    let Some(found) = manager
        .open_texture(&name)
        .map_err(|e| AssetError::Resource(e.to_string()))?
    else {
        return Ok(None);
    };
    let is_tga = found.key.restype == ResourceType::Tga;
    let txi = match texture_txi(manager, &found)? {
        Some(t) => t.bytes,
        None if is_tga => return Ok(None),
        None => tpc_embedded_txi(&found.bytes)?,
    };
    let txi = loose_txi_entries(&txi);
    let Some(flipbook) = flipbook_of(&txi) else {
        return Ok(None);
    };
    let path = cache_dir
        .join("icons")
        .join(format!("{}.cycle.png", crate::cache::file_stem(&resref)));
    if !path.is_file() {
        // A TGA is stored as the grid itself.
        let out = if is_tga {
            Some(tga_top_png(&found.bytes)?)
        } else {
            tpc_cycle_png(&found.bytes, &txi)?
        };
        let Some(out) = out else {
            return Ok(None);
        };
        write_file(&path, &out.png)?;
    }
    Ok(Some((path, flipbook)))
}

/// (ADR-0033 amendment 1) The stunt variant `(body, stunt)` in the cache at
/// fingerprint directory `dir`, converted on first use when the cache does
/// not hold it yet (a cache made by `assets build --all`, which builds no
/// stunt variants, or a module that was never built with `--module`). Only
/// `index.json` is rewritten, with the new entry added; `stamp.json` and
/// `LATEST` are left alone.
///
/// `Ok(None)` when the cache cannot take it (no `stamp.json`, or an index
/// of another converter version or fingerprint: it would be replaced, not
/// extended), when either model is not in `manager`'s stack, or when `body`
/// is a head the stunt clips do not move.
///
/// # Errors
///
/// Resource-stack, model and I/O errors of the conversion.
pub fn convert_stunt_variant_on_demand(
    manager: &ResourceManager,
    dir: &std::path::Path,
    body: &str,
    stunt: &str,
) -> Result<Option<std::path::PathBuf>, AssetError> {
    match StuntVariants::open(dir)? {
        Some(mut variants) => variants.path(manager, body, stunt),
        None => Ok(None),
    }
}

/// [`convert_stunt_variant_on_demand`] for many pairs: the cache's
/// `index.json` (tens of megabytes for a full cache) is read once, when
/// opened, not once per pair (measured). A frontend keeps
/// one for the cache it shows.
///
/// A conversion reads the index on disk again, adds its entry and writes it,
/// so what another writer added meanwhile is kept, as with the one-off call.
#[derive(Debug)]
pub struct StuntVariants {
    layout: CacheLayout,
    fingerprint: Fingerprint,
    index: Index,
}

impl StuntVariants {
    /// The stunt variants of the cache at fingerprint directory `dir`.
    /// `Ok(None)` when the cache cannot take conversions (no `stamp.json`, a
    /// stamp of another converter version, or an index of another converter
    /// version or fingerprint).
    ///
    /// # Errors
    ///
    /// I/O errors reading the index.
    pub fn open(dir: &std::path::Path) -> Result<Option<Self>, AssetError> {
        let Some(layout) = CacheLayout::from_fingerprint_dir(dir) else {
            return Ok(None);
        };
        let Ok(stamp) = std::fs::read(layout.stamp_path()) else {
            return Ok(None);
        };
        let Ok(fingerprint) = serde_json::from_slice::<Fingerprint>(&stamp) else {
            return Ok(None);
        };
        // A cache of another converter version takes no conversions: its index
        // could never match. Decided from the small stamp, without reading the
        // index (tens of megabytes; about 0.4 s cold on an end-game load with a
        // cache left at the previous version).
        if fingerprint.converter_version != crate::CONVERTER_VERSION {
            return Ok(None);
        }
        let index = Index::load_or_new(&layout, &fingerprint)?;
        // A fresh index means the one on disk is not this converter's: never
        // overwrite a cache with an index holding only one stunt variant.
        if index.models.is_empty() || fingerprint.id != index.fingerprint {
            return Ok(None);
        }
        Ok(Some(Self {
            layout,
            fingerprint,
            index,
        }))
    }

    /// The stunt variant `(body, stunt)`, converted when the cache does not
    /// hold it yet (see [`convert_stunt_variant_on_demand`]).
    ///
    /// # Errors
    ///
    /// Resource-stack, model and I/O errors of the conversion.
    pub fn path(
        &mut self,
        manager: &ResourceManager,
        body: &str,
        stunt: &str,
    ) -> Result<Option<std::path::PathBuf>, AssetError> {
        let index = std::mem::replace(&mut self.index, Index::new(&self.fingerprint));
        let mut converter = Converter {
            manager,
            layout: self.layout.clone(),
            fingerprint: self.fingerprint.clone(),
            index,
            store: None,
            model_store: None,
            timings: None,
            bc7: Bc7Choice::default(),
        };
        let outcome = converter
            .convert_stunt_variant(&body.to_ascii_lowercase(), &stunt.to_ascii_lowercase());
        self.index = converter.index;
        match outcome? {
            Outcome::Converted(entry, _) => {
                // The index on disk now, with this entry added.
                let mut on_disk = Index::load_or_new(&self.layout, &self.fingerprint)?;
                if on_disk.models.is_empty() || on_disk.fingerprint != self.fingerprint.id {
                    return Ok(None);
                }
                let key = format!("{}__{}", file_stem(&entry.body), file_stem(&entry.stunt));
                on_disk.stunts.insert(key, entry.clone());
                let json = serde_json::to_vec_pretty(&on_disk)
                    .map_err(|e| AssetError::Index(e.to_string()))?;
                write_atomic(&self.layout.index_path(), &json)?;
                self.index = on_disk;
                Ok(Some(self.layout.abs(&entry.file)))
            }
            Outcome::Cached(entry) => Ok(Some(self.layout.abs(&entry.file))),
            Outcome::Missing => Ok(None),
            Outcome::Failed(e) => Err(AssetError::Index(e)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_describes_each_step_in_words_with_its_count() {
        let p = Progress::new();
        assert_eq!(p.describe(), None);
        p.begin_step("textures", 9);
        p.tick();
        assert_eq!(p.describe().as_deref(), Some("Building textures: 1 of 9"));
        assert!(!p.is_tidying());
        p.begin_step(STEP_CHECK_STORES, 0);
        assert_eq!(
            p.describe().as_deref(),
            Some("Looking for files no longer needed")
        );
        assert!(p.is_tidying());
        p.begin_step(STEP_REMOVE_OLD, 4);
        assert_eq!(
            p.describe().as_deref(),
            Some("Removing files no longer needed: 0 of 4")
        );
    }

    #[test]
    fn lyt_rooms_parses_the_room_lines() {
        let text = b"beginlayout\n  roomcount 3\n    Room_01a 0.0 0.0 0.0\n    room_02b 1 2 3\n    **** 0 0 0\n  doorhookcount 0\ndonelayout\n";
        assert_eq!(lyt_rooms(text).unwrap(), ["room_01a", "room_02b", "****"]);
        assert_eq!(lyt_rooms(b"").unwrap(), Vec::<String>::new());
        // A count outside `beginlayout` and a non-decimal count are errors.
        assert!(lyt_rooms(b"roomcount 5\nonly 0 0 0\n").is_none());
        assert!(lyt_rooms(b"beginlayout\nroomcount lots\n").is_none());
    }
}
