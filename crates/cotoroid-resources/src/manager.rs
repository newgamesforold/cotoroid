// SPDX-License-Identifier: GPL-3.0-or-later

//! The resource manager: an ordered stack of layers, searched top to bottom
//! (`specs/resources.md` section 7.1, ADR-0007).
//!
//! The stack is a `BTreeMap<ProviderKind, Vec<Arc<dyn ResourceProvider>>>`.
//! The map key order is the layer order (highest first); the vector order is
//! the order of the members inside a layer (highest first). Nothing depends on
//! hash or filesystem order.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde::Serialize;

use crate::error::ResourceError;
use crate::game::GameId;
use crate::opener::FormatsArchiveOpener;
use crate::profile::ContentProfile;
use crate::provider::{ProviderId, ProviderKind, ResourceKey, ResourceProvider, Result};
use crate::resref::ResRef;
use crate::restype::ResourceType;
use crate::stack::{
    ArchiveOpener, BuildReport, LayerStackBuilder, ModuleProviders, ProfileSource, StackOptions,
    TextureQuality,
};

/// A shared provider handle.
pub type SharedProvider = Arc<dyn ResourceProvider>;

/// One provider that holds a key, as listed by [`ResourceManager::trace`].
/// Never carries content.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Candidate {
    /// The key (for texture lookups the type differs between candidates).
    pub key: ResourceKey,
    /// The provider holding it.
    pub provider: ProviderId,
    /// The provider's layer.
    pub kind: ProviderKind,
    /// Size of the entry in bytes.
    pub size: u64,
    /// Container-relative locations: the entry the provider serves first, then
    /// entries of the same key it shadows internally (RL16).
    pub locations: Vec<String>,
}

/// The outcome of a lookup that did not read bytes: see
/// [`ResourceManager::lookup`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Located {
    /// The key that matched.
    pub key: ResourceKey,
    /// The winning provider.
    pub provider: ProviderId,
    /// The winning provider's layer.
    pub kind: ProviderKind,
    /// Size of the winning entry in bytes.
    pub size: u64,
    /// Container-relative locations in the winning provider.
    pub locations: Vec<String>,
    /// Providers that also hold the key, in precedence order (RL17).
    pub shadowed: Vec<ProviderId>,
}

/// A resolved resource: bytes plus provenance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolved {
    /// The key that matched (for [`ResourceManager::open_texture`] this tells
    /// whether `tpc` or `tga` won).
    pub key: ResourceKey,
    /// The entry bytes.
    pub bytes: Vec<u8>,
    /// The winning provider.
    pub provider: ProviderId,
    /// The winning provider's layer.
    pub kind: ProviderKind,
    /// Providers that also hold the key, in precedence order.
    pub shadowed: Vec<ProviderId>,
}

/// Entry counts of one provider, from [`ResourceManager::list_counts`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProviderCounts {
    /// Provider id.
    pub provider: ProviderId,
    /// Provider layer.
    pub kind: ProviderKind,
    /// Number of distinct keys.
    pub total: usize,
    /// Distinct keys per resource type, ordered by type id.
    pub by_type: BTreeMap<ResourceType, usize>,
}

/// The layer stack and the current module.
#[derive(Debug)]
pub struct ResourceManager {
    layers: BTreeMap<ProviderKind, Vec<SharedProvider>>,
    source: Option<ProfileSource>,
    module: Option<ResRef>,
    quality: TextureQuality,
    /// Module capsules already opened, kept while [`ResourceManager::remember_modules`]
    /// is on (`None` when off).
    remembered: Option<BTreeMap<ResRef, (ModuleProviders, Vec<crate::error::Diagnostic>)>>,
    /// A game a synthetic manager (no profile source) answers as; tests only.
    game_for_test: Option<GameId>,
}

fn check_layer(kind: ProviderKind, providers: &[SharedProvider]) -> Result<()> {
    for p in providers {
        if p.kind() != kind {
            return Err(ResourceError::WrongLayer {
                id: p.id().to_string(),
                actual: p.kind(),
                expected: kind,
            });
        }
    }
    Ok(())
}

impl ResourceManager {
    /// Opens a content profile with the real archive readers
    /// ([`FormatsArchiveOpener`]) in one call: Override, streams, global lips,
    /// `patch.erf`, both texture packs, `rims/` and every BIF named by
    /// `chitin.key`. No module is loaded; call
    /// [`ResourceManager::set_module_by_name`] next. The profile id plays no
    /// role in precedence (ADR-0007 decision 5); it only selected the install
    /// root.
    ///
    /// # Errors
    ///
    /// As [`LayerStackBuilder::from_profile`]: I/O errors, a missing
    /// `chitin.key`, a BIF named by the KEY that is absent, a malformed
    /// container.
    pub fn open_profile(
        profile: &ContentProfile,
        options: StackOptions,
    ) -> Result<(Self, BuildReport)> {
        Self::open_profile_with(profile, options, Arc::new(FormatsArchiveOpener::new()))
    }

    /// [`ResourceManager::open_profile`] with a caller-supplied opener (tests,
    /// tools).
    ///
    /// # Errors
    ///
    /// As [`ResourceManager::open_profile`].
    pub fn open_profile_with(
        profile: &ContentProfile,
        options: StackOptions,
        opener: Arc<dyn ArchiveOpener>,
    ) -> Result<(Self, BuildReport)> {
        let (builder, report) = LayerStackBuilder::from_profile(profile, options, Some(opener))?;
        Ok((builder.build()?, report))
    }

    /// Builds a manager from explicit layers. Each provider must have the kind
    /// of the layer it is in. Layers not mentioned are empty.
    ///
    /// # Errors
    ///
    /// [`ResourceError::WrongLayer`] for a provider in the wrong layer.
    pub fn from_layers(layers: BTreeMap<ProviderKind, Vec<SharedProvider>>) -> Result<Self> {
        for (kind, providers) in &layers {
            check_layer(*kind, providers)?;
        }
        Ok(Self {
            layers,
            source: None,
            module: None,
            quality: TextureQuality::default(),
            remembered: None,
            game_for_test: None,
        })
    }

    /// A second manager over the same provider handles (they are `Arc`, `Send + Sync` and
    /// read-only), the same profile source, module and quality. The layer vectors are
    /// independent: switching module on one leaves the other unchanged. Use it where a
    /// second stack over one profile is wanted without opening the install again.
    #[must_use]
    pub fn share_layers(&self) -> Self {
        Self {
            layers: self.layers.clone(),
            source: self.source.clone(),
            module: self.module,
            quality: self.quality,
            remembered: None,
            game_for_test: self.game_for_test,
        }
    }

    pub(crate) fn with_source(mut self, source: ProfileSource, quality: TextureQuality) -> Self {
        self.source = Some(source);
        self.quality = quality;
        self
    }

    /// The providers of one layer, highest first.
    #[must_use]
    pub fn layer(&self, kind: ProviderKind) -> &[SharedProvider] {
        self.layers.get(&kind).map_or(&[], Vec::as_slice)
    }

    /// Every provider in precedence order.
    pub fn providers(&self) -> impl Iterator<Item = &SharedProvider> {
        self.layers.values().flatten()
    }

    /// Replaces one layer. Validates first, so a failure changes nothing.
    ///
    /// # Errors
    ///
    /// [`ResourceError::WrongLayer`] when a provider's kind is not `kind`.
    pub fn set_layer(&mut self, kind: ProviderKind, providers: Vec<SharedProvider>) -> Result<()> {
        check_layer(kind, &providers)?;
        if providers.is_empty() {
            self.layers.remove(&kind);
        } else {
            self.layers.insert(kind, providers);
        }
        Ok(())
    }

    /// Replaces the module layers (2 and 3) atomically and nothing else
    /// (RL2). `None` unloads the module. The current module name set by
    /// [`ResourceManager::set_module_by_name`] is cleared when `None` is given;
    /// when providers are given directly the name stays as it was.
    ///
    /// # Errors
    ///
    /// [`ResourceError::WrongLayer`]; the manager is unchanged on error.
    pub fn set_module(&mut self, module: Option<ModuleProviders>) -> Result<()> {
        let clear = module.is_none();
        let module_ref = module.as_ref();
        check_layer(
            ProviderKind::ModuleCapsule,
            module_ref.map_or(&[], |m| m.capsules.as_slice()),
        )?;
        check_layer(
            ProviderKind::ModuleLips,
            module_ref.map_or(&[], |m| m.lips.as_slice()),
        )?;
        let (capsules, lips) = module.map_or((Vec::new(), Vec::new()), |m| (m.capsules, m.lips));
        self.set_layer(ProviderKind::ModuleCapsule, capsules)?;
        self.set_layer(ProviderKind::ModuleLips, lips)?;
        if clear {
            self.module = None;
        }
        Ok(())
    }

    /// Replaces the quality texture pack layer (6) and nothing else (RL8).
    ///
    /// # Errors
    ///
    /// [`ResourceError::WrongLayer`].
    pub fn set_texture_quality(&mut self, packs: Vec<SharedProvider>) -> Result<()> {
        self.set_layer(ProviderKind::TexturePackQuality, packs)
    }

    /// The current module name, when set through
    /// [`ResourceManager::set_module_by_name`].
    #[must_use]
    pub fn current_module(&self) -> Option<ResRef> {
        self.module
    }

    /// The texture quality of the profile stack.
    #[must_use]
    pub fn texture_quality(&self) -> TextureQuality {
        self.quality
    }

    /// Switches module by name using the install the manager was built from:
    /// finds `X.mod` or `X_s.rim` + `X.rim`, plus `lips/X_loc.mod`, opens them
    /// through the [`crate::ArchiveOpener`], and swaps layers 2 and 3. On error
    /// nothing changes. Returns the notes recorded while choosing capsules (for
    /// example a missing `X_s.rim`).
    ///
    /// # Errors
    ///
    /// [`ResourceError::Unavailable`] when the manager was not built from a
    /// profile with an opener; [`ResourceError::ModuleNotFound`] when neither
    /// `X.mod` nor `X.rim` exists.
    pub fn set_module_by_name(
        &mut self,
        name: Option<&ResRef>,
    ) -> Result<Vec<crate::error::Diagnostic>> {
        let Some(name) = name else {
            self.set_module(None)?;
            self.module = None;
            return Ok(Vec::new());
        };
        let (providers, notes) = self.open_module(name)?;
        self.set_module(Some(providers))?;
        self.module = Some(*name);
        Ok(notes)
    }

    /// The capsules of module `name`, remembered or opened.
    fn open_module(
        &mut self,
        name: &ResRef,
    ) -> Result<(ModuleProviders, Vec<crate::error::Diagnostic>)> {
        let source = self
            .source
            .as_ref()
            .ok_or_else(|| ResourceError::Unavailable("manager has no profile source".into()))?;
        if let Some(known) = self.remembered.as_ref().and_then(|m| m.get(name)) {
            return Ok(known.clone());
        }
        let opened = source.module_providers(name)?;
        if let Some(memo) = self.remembered.as_mut() {
            memo.insert(*name, opened.clone());
        }
        Ok(opened)
    }

    /// Whether the capsules of module `name` hold `key` themselves. With any
    /// module that does not hold it current, `key` resolves the same (to the
    /// layers every module shares), so a search across modules needs only
    /// those that do. Reads no resource and changes no layer.
    ///
    /// # Errors
    ///
    /// As [`ResourceManager::set_module_by_name`].
    pub fn module_holds(&mut self, name: &ResRef, key: &ResourceKey) -> Result<bool> {
        let (providers, _) = self.open_module(name)?;
        for p in providers.capsules.iter().chain(&providers.lips) {
            if p.size(key)?.is_some() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// While on, [`ResourceManager::set_module_by_name`] keeps the capsules
    /// it opens and takes them again for a module it has opened before, in
    /// place of reading the capsule files' indexes again. For a pass that
    /// switches between many modules (a save restore searching every module
    /// of the run); the capsules hold only their indexes and file names.
    /// Turning it off forgets them. Returns whether it was on.
    pub fn remember_modules(&mut self, on: bool) -> bool {
        let was = self.remembered.is_some();
        if on {
            self.remembered.get_or_insert_with(BTreeMap::new);
        } else {
            self.remembered = None;
        }
        was
    }

    /// Makes a synthetic manager (one with no profile source) answer as
    /// `game`, for tests of a game difference; a manager of a profile keeps
    /// its own.
    #[doc(hidden)]
    pub fn set_game_for_test(&mut self, game: GameId) {
        self.game_for_test = Some(game);
    }

    /// The game of the profile the manager was built from; KotOR I for a
    /// manager with no profile source (a synthetic one).
    #[must_use]
    pub fn game(&self) -> GameId {
        self.source.as_ref().map_or(
            self.game_for_test.unwrap_or(GameId::K1),
            ProfileSource::game,
        )
    }

    /// The valid module names of the install: the union of the stems of
    /// `modules/*.mod` and `modules/*.rim`, excluding `_s` RIM stems, sorted
    /// (RL2).
    ///
    /// # Errors
    ///
    /// [`ResourceError::Unavailable`] without a profile source.
    pub fn module_names(&self) -> Result<Vec<ResRef>> {
        self.source
            .as_ref()
            .ok_or_else(|| ResourceError::Unavailable("manager has no profile source".into()))
            .map(ProfileSource::module_names)
    }

    /// Switches the texture quality using the install the manager was built
    /// from, replacing layer 6 only.
    ///
    /// # Errors
    ///
    /// [`ResourceError::Unavailable`] without a profile source and opener;
    /// other errors from opening the pack. The manager is unchanged on error.
    pub fn set_texture_quality_level(&mut self, quality: TextureQuality) -> Result<()> {
        let source = self
            .source
            .as_ref()
            .ok_or_else(|| ResourceError::Unavailable("manager has no profile source".into()))?;
        let packs = source.quality_pack(quality)?;
        self.set_texture_quality(packs)?;
        self.quality = quality;
        Ok(())
    }

    /// Every provider that holds `key`, in precedence order, with sizes.
    /// Never reads entry bytes and never returns content.
    ///
    /// # Errors
    ///
    /// Errors from providers.
    pub fn trace(&self, key: &ResourceKey) -> Result<Vec<Candidate>> {
        let mut out = Vec::new();
        for p in self.providers() {
            if let Some(size) = p.size(key)? {
                out.push(candidate(p, *key, size));
            }
        }
        Ok(out)
    }

    /// Finds the winner without reading bytes.
    ///
    /// # Errors
    ///
    /// Errors from providers.
    pub fn lookup(&self, key: &ResourceKey) -> Result<Option<Located>> {
        Ok(located(self.trace(key)?))
    }

    /// The provider that wins `key`, without reading it or listing what it
    /// shadows: the provider [`ResourceManager::resolve`] would read from.
    ///
    /// # Errors
    ///
    /// Errors from providers.
    pub fn winner(&self, key: &ResourceKey) -> Result<Option<ProviderId>> {
        for p in self.providers() {
            if p.size(key)?.is_some() {
                return Ok(Some(p.id().clone()));
            }
        }
        Ok(None)
    }

    /// Resolves a key to bytes. The winner is the first provider in precedence
    /// order that holds the key; this equals the first entry of
    /// [`ResourceManager::trace`].
    ///
    /// # Errors
    ///
    /// Errors from providers (I/O while reading the winning entry).
    pub fn resolve(&self, key: &ResourceKey) -> Result<Option<Resolved>> {
        let mut winner: Option<(Vec<u8>, &SharedProvider)> = None;
        let mut shadowed = Vec::new();
        for p in self.providers() {
            if winner.is_none() {
                if let Some(bytes) = p.read(key)? {
                    winner = Some((bytes, p));
                }
            } else if p.size(key)?.is_some() {
                shadowed.push(p.id().clone());
            }
        }
        Ok(winner.map(|(bytes, p)| Resolved {
            key: *key,
            bytes,
            provider: p.id().clone(),
            kind: p.kind(),
            shadowed,
        }))
    }

    /// Reads a key from one specific provider (for hashing a shadowed
    /// candidate in `trace` output). The first provider with that id wins.
    ///
    /// # Errors
    ///
    /// Errors from the provider.
    pub fn read_from(&self, provider: &ProviderId, key: &ResourceKey) -> Result<Option<Vec<u8>>> {
        for p in self.providers() {
            if p.id() == provider {
                return p.read(key);
            }
        }
        Ok(None)
    }

    /// Texture candidates for `resref` in precedence order: layer first; inside
    /// a layer every `tpc` candidate before any `tga` candidate (O7). Never
    /// reads bytes.
    ///
    /// # Errors
    ///
    /// Errors from providers.
    pub fn trace_texture(&self, resref: &ResRef) -> Result<Vec<Candidate>> {
        let mut out = Vec::new();
        for providers in self.layers.values() {
            for restype in [ResourceType::Tpc, ResourceType::Tga] {
                let key = ResourceKey::new(*resref, restype);
                for p in providers {
                    if let Some(size) = p.size(&key)? {
                        out.push(candidate(p, key, size));
                    }
                }
            }
        }
        Ok(out)
    }

    /// Opens a texture by resref: the first layer containing either `tpc` or
    /// `tga` wins, and inside one layer `tpc` wins (O7).
    ///
    /// # Errors
    ///
    /// Errors from providers.
    pub fn open_texture(&self, resref: &ResRef) -> Result<Option<Resolved>> {
        let mut candidates = self.trace_texture(resref)?.into_iter();
        for c in candidates.by_ref() {
            if let Some(bytes) = self.read_from(&c.provider, &c.key)? {
                return Ok(Some(Resolved {
                    key: c.key,
                    bytes,
                    provider: c.provider,
                    kind: c.kind,
                    shadowed: candidates.map(|s| s.provider).collect(),
                }));
            }
        }
        Ok(None)
    }

    /// The names any provider holds a resource of `restype` under, sorted.
    /// A listing: nothing is read.
    ///
    /// # Errors
    ///
    /// Errors from providers.
    pub fn names_of(&self, restype: ResourceType) -> Result<BTreeSet<ResRef>> {
        let mut out = BTreeSet::new();
        for p in self.providers() {
            out.extend(
                p.keys()?
                    .iter()
                    .filter(|k| k.restype == restype)
                    .map(|k| k.resref),
            );
        }
        Ok(out)
    }

    /// Entry counts per provider and type, in precedence order.
    ///
    /// # Errors
    ///
    /// Errors from providers.
    pub fn list_counts(&self) -> Result<Vec<ProviderCounts>> {
        let mut out = Vec::new();
        for p in self.providers() {
            let mut by_type: BTreeMap<ResourceType, usize> = BTreeMap::new();
            let keys = p.keys()?;
            for k in &keys {
                *by_type.entry(k.restype).or_insert(0) += 1;
            }
            out.push(ProviderCounts {
                provider: p.id().clone(),
                kind: p.kind(),
                total: keys.len(),
                by_type,
            });
        }
        Ok(out)
    }
}

fn candidate(p: &SharedProvider, key: ResourceKey, size: u64) -> Candidate {
    Candidate {
        key,
        provider: p.id().clone(),
        kind: p.kind(),
        size,
        locations: p.locations(&key),
    }
}

fn located(candidates: Vec<Candidate>) -> Option<Located> {
    let mut it = candidates.into_iter();
    let first = it.next()?;
    Some(Located {
        key: first.key,
        provider: first.provider,
        kind: first.kind,
        size: first.size,
        locations: first.locations,
        shadowed: it.map(|c| c.provider).collect(),
    })
}
