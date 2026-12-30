// SPDX-License-Identifier: GPL-3.0-or-later
//! The models and textures of a profile, made from the game's own files when
//! they are asked for (ADR-0072).
//!
//! A frontend that uses [`LiveAssets`] needs no asset cache. It still knows
//! each asset by a path, `<folder>/models/<stem>.glb` and so on as in a cache
//! ([`CacheLayout`]), but no such file exists: [`LiveAssets::read`] gives its
//! bytes.
//!
//! * A **model** is converted each time. Its `.glb` is byte for byte the
//!   cache's.
//! * A **texture** with DXT blocks keeps them, also DXT1 with see-through
//!   texels. A smaller one without stays uncompressed ([`RAW_BELOW`]).
//! * A **large texture without blocks** is encoded to BC7 once, by
//!   [`LiveAssets::prepare`] when mods are applied or the game is set up, and
//!   kept in the texture store ([`TextureStore`]) that asset caches share. One
//!   that was not prepared is encoded when it is first asked for.
//!
//! What was encoded for a profile is listed in `<folder>/encoded.json`. The
//! folder is named by the content's fingerprint, so a list never outlives what
//! it was made for, and with the list no source has to be read to find its
//! encode. The list also keeps those entries when the store is pruned.

use std::collections::BTreeMap;
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use cotoroid_formats::mdl::{Mdl, ModelTiming};
use cotoroid_resources::{ResRef, Resolved, ResourceKey, ResourceManager, ResourceType};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::AssetError;
use crate::bc::{Bc7Large, BlockEncoder};
use crate::cache::{CacheLayout, Fingerprint, file_stem, write_atomic};
use crate::convert::{
    Progress, TextureTxi, TraitsMemo, all_targets, convert_found, convert_stunt, model_options,
    parse_resref, resolve_supermodel_chain, texture_txi,
};
use crate::model::convert_model;
use crate::sha256_hex;
use crate::store::{Lookup, SourceKind, TextureKeyInputs, TextureStore};
use crate::texture::{ConvertOptions, Direct, TextureKind, tpc_keeps_its_blocks};

/// A texture without blocks whose longer side is below this is used as it is.
///
/// Four times the memory of BC7 matters little for these: with a set of large
/// mod textures, the rooms of the worst area took 19 MB more. With 2048 it
/// would be 187 MB (ADR-0072).
pub const RAW_BELOW: u32 = 1024;

/// Below this many textures the processor encodes them sooner than it is known
/// whether the graphics card is quicker.
const WORTH_CHOOSING: usize = 16;

const LIST_FORMAT: &str = "cotoroid-encoded-textures/1";
const LIST_FILE: &str = "encoded.json";

/// One texture of a list: which entry of the store has it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Encoded {
    /// The key of the store's entry.
    pub key: String,
    /// The SHA-256 of the source, by which `prune` knows the entry.
    pub source_sha256: String,
    /// The preset of its large levels, as in the key.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub bc7_large: String,
}

impl Encoded {
    fn new(key: String, source: &Resolved, preset: Bc7Large) -> Self {
        Self {
            key,
            source_sha256: sha256_hex(&source.bytes),
            bc7_large: preset.key_label().to_owned(),
        }
    }
}

/// The large textures of one profile's content.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct EncodedList {
    format: String,
    pub converter_version: u32,
    pub texture_quality: String,
    /// Whether all of them are there. Otherwise only those that were asked for.
    pub complete: bool,
    pub textures: BTreeMap<String, Encoded>,
}

impl EncodedList {
    fn new(quality: &str) -> Self {
        Self {
            format: LIST_FORMAT.to_owned(),
            converter_version: crate::CONVERTER_VERSION,
            texture_quality: quality.to_owned(),
            complete: false,
            textures: BTreeMap::new(),
        }
    }

    /// The list in `folder`, if it is one.
    pub(crate) fn read(folder: &Path) -> Option<Self> {
        let bytes = std::fs::read(folder.join(LIST_FILE)).ok()?;
        let list: Self = serde_json::from_slice(&bytes).ok()?;
        (list.format == LIST_FORMAT).then_some(list)
    }

    fn write(&self, folder: &Path) -> Result<(), AssetError> {
        let bytes =
            serde_json::to_vec_pretty(self).map_err(|e| AssetError::Index(e.to_string()))?;
        write_atomic(&folder.join(LIST_FILE), &bytes)
    }
}

/// The folders with a list under `cache_root`, for all profiles.
pub(crate) fn folders(cache_root: &Path) -> Vec<PathBuf> {
    let inside = |folder: &Path| {
        let entries = std::fs::read_dir(folder).into_iter().flatten();
        entries.filter_map(Result::ok).map(|e| e.path())
    };
    inside(cache_root)
        .flat_map(|profile| inside(&profile.join("live")).collect::<Vec<_>>())
        .filter(|folder| folder.join(LIST_FILE).is_file())
        .collect()
}

/// The folder that stands for the assets of the content with this
/// fingerprint. It holds the list of encoded textures, and whatever small
/// files a frontend makes for itself.
#[must_use]
pub fn folder(cache_root: &Path, content: &Fingerprint) -> PathBuf {
    let live = cache_root.join(&content.profile).join("live");
    live.join(&content.id)
}

/// Whether [`LiveAssets::prepare`] has gone through all textures of the
/// content that `folder` stands for.
#[must_use]
pub fn is_prepared(folder: &Path) -> bool {
    EncodedList::read(folder)
        .is_some_and(|list| list.complete && list.converter_version == crate::CONVERTER_VERSION)
}

/// What [`LiveAssets::prepare`] did.
#[derive(Debug, Clone, Default)]
pub struct Prepared {
    /// Textures that are large and have no blocks.
    pub large: usize,
    /// How many of them were encoded now. The others were in the store.
    pub encoded: usize,
    /// How many could not be read or encoded.
    pub failed: usize,
    /// What encoded them, if any was.
    pub encoder: Option<BlockEncoder>,
}

impl Prepared {
    /// One line on what encoded the textures, if any was.
    #[must_use]
    pub fn encoder_report(&self) -> Option<String> {
        self.encoder.as_ref().map(|encoder| {
            let place = if encoder.has_gpu() { "GPU" } else { "CPU" };
            let large = encoder.large().name();
            format!("BC7 on the {place}, large levels {large}")
        })
    }
}

/// A model, and the `.mdl` files of the supermodels above it.
type WithSupermodels = (Mdl, Vec<Vec<u8>>);

/// What has to be done for a texture before it is used.
enum Need {
    Nothing,
    Encoding,
    Stored(Encoded),
}

/// The assets of one profile.
#[derive(Debug)]
pub struct LiveAssets {
    manager: ResourceManager,
    folder: PathBuf,
    store: TextureStore,
    /// Every model, and the path that stands for it.
    models: BTreeMap<String, PathBuf>,
    /// The name of the asset behind the stem of a path.
    names: BTreeMap<String, String>,
    quality: String,
    memo: TraitsMemo,
    list: Mutex<EncodedList>,
    /// Textures that were not prepared, each held while it is encoded, so that
    /// whoever asks for it meanwhile gets the same one.
    encoding: Mutex<BTreeMap<String, Arc<Mutex<()>>>>,
}

impl LiveAssets {
    /// The assets of the stack `manager`, which has no module of its own and
    /// whose content is `content`. `cache_root` holds the store and, in
    /// [`folder()`], the list.
    ///
    /// # Errors
    ///
    /// [`AssetError::Resource`] when the stack cannot list its names.
    pub fn open(
        manager: ResourceManager,
        cache_root: &Path,
        content: &Fingerprint,
    ) -> Result<Self, AssetError> {
        let quality = &content.texture_quality;
        let folder = folder(cache_root, content);
        let (models, textures) = all_targets(&manager)?;
        let names = models.iter().chain(&textures);
        let names = names.map(|name| (file_stem(name), name.clone())).collect();
        let path = |name: &String| (name.clone(), folder.join(CacheLayout::model_rel(name)));
        let models = models.iter().map(path).collect();
        let list = EncodedList::read(&folder)
            .filter(|list| {
                list.converter_version == crate::CONVERTER_VERSION
                    && list.texture_quality == *quality
            })
            .unwrap_or_else(|| EncodedList::new(quality));
        Ok(Self {
            quality: quality.clone(),
            store: TextureStore::new(cache_root),
            manager,
            folder,
            models,
            names,
            memo: Mutex::new(BTreeMap::new()),
            list: Mutex::new(list),
            encoding: Mutex::new(BTreeMap::new()),
        })
    }

    /// The folder in which all paths of these assets are.
    #[must_use]
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Every model by its name, with the path that stands for it.
    #[must_use]
    pub fn models(&self) -> &BTreeMap<String, PathBuf> {
        &self.models
    }

    /// The path that stands for a texture, if there is one of that name.
    #[must_use]
    pub fn texture_file(&self, resref: &str) -> Option<PathBuf> {
        let name = ResRef::new(resref).ok()?;
        let found = self.manager.trace_texture(&name).ok()?;
        let name = resref.to_ascii_lowercase();
        let file = CacheLayout::texture_rels(&name, TextureKind::Flat).pop()?;
        (!found.is_empty()).then(|| self.folder.join(file))
    }

    /// The `alpha_test` threshold in the header of a texture.
    #[must_use]
    pub fn texture_alpha_test(&self, resref: &str) -> Option<f64> {
        let found = self.open_texture(resref).ok()??;
        if found.key.restype == ResourceType::Tga {
            return Some(0.0);
        }
        let tpc = cotoroid_formats::tpc::Tpc::parse(&found.bytes).ok()?;
        Some(f64::from(tpc.info().alpha_test))
    }

    /// The path that stands for the clips of a staged scene for a body or a
    /// head. Whether it needs clips of its own is known when it is read.
    #[must_use]
    pub fn stunt_file(&self, body: &str, stunt: &str) -> Option<PathBuf> {
        let (body, stunt) = (body.to_ascii_lowercase(), stunt.to_ascii_lowercase());
        let is_there = self.models.contains_key(&body) && self.models.contains_key(&stunt);
        is_there.then(|| self.folder.join(CacheLayout::stunt_rel(&body, &stunt)))
    }

    /// The bytes that a path stands for: a `.glb` or a `.dds`.
    ///
    /// # Errors
    ///
    /// [`io::ErrorKind::NotFound`] when there is no such asset, and any other
    /// when it cannot be converted.
    pub fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        let made = self.make(path).map_err(io::Error::other)?;
        made.ok_or_else(|| {
            let text = format!("the game has no {}", path.display());
            io::Error::new(io::ErrorKind::NotFound, text)
        })
    }

    fn make(&self, path: &Path) -> Result<Option<Vec<u8>>, AssetError> {
        let Ok(inside) = path.strip_prefix(&self.folder) else {
            return Ok(None);
        };
        let stem = path.file_stem().and_then(|stem| stem.to_str());
        let stem = stem.unwrap_or_default();
        let name = |stem: &str| self.names.get(stem).cloned();
        if inside.starts_with("textures") {
            let Some(name) = name(stem) else {
                return Ok(None);
            };
            return self.texture(&name);
        }
        if inside.starts_with("models") {
            let Some(name) = name(stem) else {
                return Ok(None);
            };
            return self.model(&name);
        }
        if inside.starts_with("stunts") {
            // Either name can have two underscores itself.
            let pairs = stem.match_indices("__");
            let pair = pairs
                .filter_map(|(at, _)| Some((name(&stem[..at])?, name(&stem[at + 2..])?)))
                .next();
            let Some((body, stunt)) = pair else {
                return Ok(None);
            };
            return self.stunt(&body, &stunt);
        }
        Ok(None)
    }

    fn resolve(&self, resref: &str, kind: ResourceType) -> Result<Option<Resolved>, AssetError> {
        self.manager
            .resolve(&ResourceKey::new(parse_resref(resref)?, kind))
            .map_err(|e| AssetError::Resource(e.to_string()))
    }

    fn open_texture(&self, resref: &str) -> Result<Option<Resolved>, AssetError> {
        self.manager
            .open_texture(&parse_resref(resref)?)
            .map_err(|e| AssetError::Resource(e.to_string()))
    }

    fn parse(&self, resref: &str) -> Result<Option<WithSupermodels>, AssetError> {
        let Some(mdl) = self.resolve(resref, ResourceType::Mdl)? else {
            return Ok(None);
        };
        let mdx = self.resolve(resref, ResourceType::Mdx)?;
        let timing = ModelTiming::parse(&mdl.bytes)?;
        let first = timing.header.supermodel.as_deref();
        let supermodels = resolve_supermodel_chain(&self.manager, resref, first);
        let mdx = mdx.as_ref().map_or(&[][..], |mdx| mdx.bytes.as_slice());
        Ok(Some((Mdl::parse(&mdl.bytes, mdx)?, supermodels.mdl_bytes)))
    }

    fn model(&self, resref: &str) -> Result<Option<Vec<u8>>, AssetError> {
        let Some((mut mdl, supermodels)) = self.parse(resref)? else {
            return Ok(None);
        };
        let options = model_options(&self.manager, &self.memo, resref, &mut mdl, &supermodels)?;
        Ok(Some(convert_model(&mdl, &options)?.glb))
    }

    fn stunt(&self, body: &str, stunt: &str) -> Result<Option<Vec<u8>>, AssetError> {
        let (Some((mut mdl, supermodels)), Some(scene)) =
            (self.parse(body)?, self.resolve(stunt, ResourceType::Mdl)?)
        else {
            return Ok(None);
        };
        let (_, clips) = Mdl::parse_animations(&scene.bytes)?;
        let made = convert_stunt(
            &self.manager,
            &self.memo,
            body,
            &mut mdl,
            &supermodels,
            clips,
        )?;
        Ok(made.map(|made| made.glb))
    }

    fn texture(&self, resref: &str) -> Result<Option<Vec<u8>>, AssetError> {
        if let Some(dds) = self.kept(resref) {
            return Ok(Some(dds));
        }
        let Some(found) = self.open_texture(resref)? else {
            return Ok(None);
        };
        let txi = texture_txi(&self.manager, &found)?;
        if !is_large_without_blocks(&found, txi.as_ref()) {
            let options = ConvertOptions {
                direct: Some(Direct {
                    raw_below: RAW_BELOW,
                }),
                ..ConvertOptions::default()
            };
            return Ok(Some(convert_found(&found, txi.as_ref(), options)?.dds));
        }
        let own = Arc::clone(lock(&self.encoding).entry(resref.to_owned()).or_default());
        let _alone = lock(&own);
        if let Some(dds) = self.kept(resref) {
            return Ok(Some(dds));
        }
        let (own, dds) = match self.stored(&found, txi.as_ref()) {
            Some(stored) => stored,
            // To find out whether the graphics card is quicker takes longer.
            None => self.encode(&found, txi.as_ref(), &BlockEncoder::default())?,
        };
        let mut list = lock(&self.list);
        list.textures.insert(resref.to_owned(), own);
        // Without the list it is encoded, or looked for, once more.
        let _ = list.write(&self.folder);
        Ok(Some(dds))
    }

    /// A texture that the list names, if the store still has it.
    fn kept(&self, resref: &str) -> Option<Vec<u8>> {
        let key = lock(&self.list).textures.get(resref)?.key.clone();
        match self.store.get(&key) {
            Lookup::Hit(_, dds) => Some(dds),
            Lookup::Miss | Lookup::Corrupt => None,
        }
    }

    /// What names the store's entry for a texture, by the preset of its large
    /// levels.
    fn inputs<'a>(
        &'a self,
        found: &'a Resolved,
        txi: Option<&'a TextureTxi>,
        preset: Bc7Large,
    ) -> TextureKeyInputs<'a> {
        TextureKeyInputs {
            converter_version: crate::CONVERTER_VERSION,
            kind: match found.key.restype {
                ResourceType::Tga => SourceKind::Tga,
                _ => SourceKind::Tpc,
            },
            source: &found.bytes,
            txi: txi.map(|t| t.bytes.as_slice()),
            bump_map: false,
            quality: &self.quality,
            bc7_large: preset.key_label(),
        }
    }

    /// A texture that anyone has encoded before, on whichever processor.
    fn stored(&self, found: &Resolved, txi: Option<&TextureTxi>) -> Option<(Encoded, Vec<u8>)> {
        Bc7Large::ALL.into_iter().find_map(|preset| {
            let key = self.inputs(found, txi, preset).key();
            match self.store.get(&key) {
                Lookup::Hit(_, dds) => Some((Encoded::new(key, found, preset), dds)),
                Lookup::Miss | Lookup::Corrupt => None,
            }
        })
    }

    fn encode(
        &self,
        found: &Resolved,
        txi: Option<&TextureTxi>,
        encoder: &BlockEncoder,
    ) -> Result<(Encoded, Vec<u8>), AssetError> {
        let options = ConvertOptions {
            encoder: encoder.clone(),
            ..ConvertOptions::default()
        };
        let out = convert_found(found, txi, options)?;
        let preset = encoder.large();
        let inputs = self.inputs(found, txi, preset);
        let key = inputs.key();
        self.store.put(&key, &inputs, &out)?;
        Ok((Encoded::new(key, found, preset), out.dds))
    }

    /// Encode every large texture without blocks that the store does not have
    /// yet, and write the list. Afterwards no texture is encoded in the game.
    ///
    /// # Errors
    ///
    /// [`AssetError::Cancelled`] after [`Progress::cancel`]; what was encoded
    /// until then stays in the store. I/O errors writing the list.
    pub fn prepare(&self, progress: &Progress) -> Result<Prepared, AssetError> {
        crate::workers::on_own_workers(|| self.prepare_on_workers(progress))?
    }

    fn prepare_on_workers(&self, progress: &Progress) -> Result<Prepared, AssetError> {
        let (_, textures) = all_targets(&self.manager)?;
        let textures: Vec<String> = textures.into_iter().collect();
        progress.begin_step("textures", textures.len());
        let look = |name: &String| {
            let found = (!progress.is_cancelled()).then(|| self.look_at(name))?;
            progress.tick();
            Some((name.clone(), found))
        };
        let seen: Vec<_> = textures.par_iter().filter_map(look).collect();

        let mut report = Prepared::default();
        let mut next = EncodedList::new(&self.quality);
        let mut missing = Vec::new();
        for (name, need) in seen {
            match need {
                Ok(Need::Nothing) => {}
                Ok(Need::Stored(own)) => {
                    next.textures.insert(name, own);
                }
                Ok(Need::Encoding) => missing.push(name),
                Err(_) => report.failed += 1,
            }
        }
        let encoder = if missing.len() < WORTH_CHOOSING || progress.is_cancelled() {
            BlockEncoder::default()
        } else {
            choose_encoder()
        };
        progress.begin_step("large textures", missing.len());
        let encode = |name: &String| {
            let own = (!progress.is_cancelled()).then(|| self.encode_named(name, &encoder))?;
            progress.tick();
            Some((name.clone(), own))
        };
        let encoded: Vec<_> = missing.par_iter().filter_map(encode).collect();
        if progress.is_cancelled() {
            return Err(AssetError::Cancelled);
        }
        for (name, own) in encoded {
            match own {
                Ok(own) => {
                    next.textures.insert(name, own);
                    report.encoded += 1;
                }
                Err(_) => report.failed += 1,
            }
        }
        if report.encoded > 0 {
            report.encoder = Some(encoder);
        }
        report.large = next.textures.len();
        next.complete = true;
        let mut list = lock(&self.list);
        next.write(&self.folder)?;
        *list = next;
        Ok(report)
    }

    fn look_at(&self, resref: &str) -> Result<Need, AssetError> {
        // Names that cannot be asked for, such as those of files that a mod
        // left behind.
        let Ok(name) = parse_resref(resref) else {
            return Ok(Need::Nothing);
        };
        if self.is_small(&name) {
            return Ok(Need::Nothing);
        }
        let Some(found) = self.open_texture(resref)? else {
            return Ok(Need::Nothing);
        };
        let txi = texture_txi(&self.manager, &found)?;
        if !is_large_without_blocks(&found, txi.as_ref()) {
            return Ok(Need::Nothing);
        }
        let stored = self.stored(&found, txi.as_ref());
        Ok(stored.map_or(Need::Encoding, |(own, _)| Need::Stored(own)))
    }

    fn encode_named(&self, resref: &str, encoder: &BlockEncoder) -> Result<Encoded, AssetError> {
        let found = self
            .open_texture(resref)?
            .ok_or_else(|| AssetError::Resource(format!("`{resref}` is gone")))?;
        let txi = texture_txi(&self.manager, &found)?;
        let (own, _) = self.encode(&found, txi.as_ref(), encoder)?;
        Ok(own)
    }

    /// Whether the header of a loose file already says that the texture is
    /// small, so that not all of it has to be read.
    fn is_small(&self, name: &ResRef) -> bool {
        let Some(first) = self
            .manager
            .trace_texture(name)
            .ok()
            .and_then(|found| found.into_iter().next())
        else {
            return true;
        };
        let mut providers = self.manager.providers();
        let file = providers
            .find(|provider| *provider.id() == first.provider)
            .and_then(|provider| provider.fs_path(&first.key));
        let mut header = Vec::new();
        file.and_then(|file| std::fs::File::open(file).ok())
            .and_then(|file| file.take(HEADER).read_to_end(&mut header).ok())
            .and_then(|_| longer_side(first.key.restype, &header))
            .is_some_and(|side| side < RAW_BELOW)
    }
}

/// Remove the folders of `profile` under `cache_root` that stand for other
/// content than `keep`.
pub fn remove_superseded(cache_root: &Path, profile: &str, keep: &Path) {
    let all = std::fs::read_dir(cache_root.join(profile).join("live"));
    let others = all.into_iter().flatten().filter_map(Result::ok);
    for other in others.map(|entry| entry.path()).filter(|own| own != keep) {
        // One that stays costs a few megabytes, and is tried again next time.
        let _ = std::fs::remove_dir_all(other);
    }
}

/// Enough for the header of a TPC and that of a TGA.
const HEADER: u64 = 128;

fn longer_side(kind: ResourceType, header: &[u8]) -> Option<u32> {
    let number = |at: usize| {
        let bytes = header.get(at..at + 2)?;
        Some(u32::from(u16::from_le_bytes(bytes.try_into().ok()?)))
    };
    let at = if kind == ResourceType::Tga { 12 } else { 8 };
    let (width, height) = (number(at)?, number(at + 2)?);
    Some(width.max(height))
}

/// Whether a texture has to be encoded before it is used.
fn is_large_without_blocks(found: &Resolved, txi: Option<&TextureTxi>) -> bool {
    let side = longer_side(found.key.restype, &found.bytes);
    // The converter makes the largest ones smaller, but never small.
    if side.is_none_or(|side| side < RAW_BELOW) {
        return false;
    }
    found.key.restype == ResourceType::Tga
        || !tpc_keeps_its_blocks(&found.bytes, txi.map(|t| t.bytes.as_slice()))
}

fn choose_encoder() -> BlockEncoder {
    #[cfg(feature = "gpu")]
    {
        crate::bc_gpu::select_encoder().encoder
    }
    #[cfg(not(feature = "gpu"))]
    {
        BlockEncoder::default()
    }
}

fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}
