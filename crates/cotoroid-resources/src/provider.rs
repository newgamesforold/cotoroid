// SPDX-License-Identifier: GPL-3.0-or-later

//! Providers: sources of resources that sit in one layer of the precedence
//! stack (`specs/resources.md` sections 6 and 7.1).
//!
//! A provider indexes its container **once, at construction**, and answers
//! lookups from that index. `read` returns the bytes of one entry (an archive
//! provider seeks to offset + size; it never loads the whole container).
//!
//! # Implementing a provider for an archive
//!
//! `cotoroid-formats` (which does not depend on this crate) supplies the KEY/BIF,
//! ERF/MOD/SAV and RIM readers with raw `u16` type ids and lowercased resref
//! strings. The archive providers live in this crate: build one with
//! [`crate::ArchiveProvider::new`] from `(resref, raw type id, offset, size)`
//! entries and an [`crate::EntrySource`] that reads byte ranges, then hand them
//! to the engine through [`crate::ArchiveOpener`]. Rules an adapter must keep:
//!
//! * [`ResourceProvider::keys`] is sorted by [`ResourceKey`] (type id, then
//!   resref) with no duplicates.
//! * A key listed more than once inside one container resolves to the **last**
//!   entry in key-table order (O5 for KEY, O15 for ERF/RIM). [`EntryIndex`] does
//!   exactly this; use it as the in-memory index.
//! * `size` and `read` must agree, and `size` must not read entry bytes.
//! * Resrefs are normalised through [`crate::ResRef`] at the load boundary.

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;

use serde::Serialize;

use crate::error::{Diagnostic, ResourceError};
use crate::resref::{ResRef, ResRefError};
use crate::restype::ResourceType;

/// Result alias for provider and manager operations.
pub type Result<T, E = ResourceError> = std::result::Result<T, E>;

/// Identity of a resource: `(type, resref)` (rule N5).
///
/// The derived order is `(type id, resref)`, the listing order required by
/// spec section 6.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct ResourceKey {
    /// The resource type. Declared first so the derived order is by type id.
    pub restype: ResourceType,
    /// The normalised resref.
    pub resref: ResRef,
}

impl ResourceKey {
    /// Builds a key.
    #[must_use]
    pub const fn new(resref: ResRef, restype: ResourceType) -> Self {
        Self { restype, resref }
    }

    /// Parses `name.ext` (split at the **last** dot; the extension is matched
    /// case-insensitively; the name is normalised per [`ResRef`]; it may be longer than 16 bytes, up to
    /// [`crate::resref::MAX_LOOSE_NAME_LEN`], so a loose file can be asked for by
    /// its full name, ADR-0007 am. 2).
    ///
    /// # Errors
    ///
    /// [`KeyParseError`] when there is no dot, the extension is not
    /// registered, or the name is not a valid resref.
    pub fn parse(name_ext: &str) -> Result<Self, KeyParseError> {
        let (stem, ext) = name_ext
            .rsplit_once('.')
            .ok_or(KeyParseError::NoExtension)?;
        let restype = ResourceType::from_extension(ext)
            .ok_or_else(|| KeyParseError::UnknownExtension(ext.to_owned()))?;
        Ok(Self::new(ResRef::new_loose(stem)?, restype))
    }
}

impl fmt::Display for ResourceKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.resref, self.restype)
    }
}

impl std::str::FromStr for ResourceKey {
    type Err = KeyParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

/// Why `name.ext` is not a resource key.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum KeyParseError {
    /// No `.` in the text.
    #[error("no extension (expected `name.ext`)")]
    NoExtension,
    /// The extension is not in the type registry.
    #[error("unknown resource extension `{0}`")]
    UnknownExtension(String),
    /// The name part is not a valid resref.
    #[error(transparent)]
    ResRef(#[from] ResRefError),
}

/// Stable provider id string (spec RL17), for example `override`,
/// `module:m01.mod`, `chitin:data/models.bif`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(transparent)]
pub struct ProviderId(String);

impl ProviderId {
    /// Wraps an id string.
    #[must_use]
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    /// The id text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ProviderId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<String> for ProviderId {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<&str> for ProviderId {
    fn from(value: &str) -> Self {
        Self::new(value)
    }
}

/// The layer a provider belongs to. **The declaration order is the precedence
/// order, highest first**, and the derived `Ord` relies on it: a smaller kind
/// beats a larger one. Numbers are the layer numbers of spec section 7.1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub enum ProviderKind {
    /// Layer 1: `Override/` loose files.
    Override,
    /// Layer 2: the current module's capsules (`.mod`, or `_s.rim` + `.rim`).
    ModuleCapsule,
    /// Layer 3: `lips/<module>_loc.mod`.
    ModuleLips,
    /// Layer 4: the global `lips/*.mod` archives.
    GlobalLips,
    /// Layer 5: `patch.erf`.
    PatchErf,
    /// Layer 6: the quality texture pack (`swpc_tex_tpa|tpb|tpc.erf`).
    TexturePackQuality,
    /// Layer 7: loose stream directories and movies.
    Stream,
    /// Layer 8: the GUI texture pack (`swpc_tex_gui.erf`).
    TexturePackGui,
    /// Layer 9: `rims/*.rim`.
    GlobalRim,
    /// Layer 10: `chitin.key` and its BIFs.
    Chitin,
}

impl ProviderKind {
    /// All kinds, highest precedence first.
    pub const ALL: [ProviderKind; 10] = [
        Self::Override,
        Self::ModuleCapsule,
        Self::ModuleLips,
        Self::GlobalLips,
        Self::PatchErf,
        Self::TexturePackQuality,
        Self::Stream,
        Self::TexturePackGui,
        Self::GlobalRim,
        Self::Chitin,
    ];

    /// The layer number of spec section 7.1 (1 is highest).
    #[must_use]
    pub const fn layer_number(self) -> u8 {
        match self {
            Self::Override => 1,
            Self::ModuleCapsule => 2,
            Self::ModuleLips => 3,
            Self::GlobalLips => 4,
            Self::PatchErf => 5,
            Self::TexturePackQuality => 6,
            Self::Stream => 7,
            Self::TexturePackGui => 8,
            Self::GlobalRim => 9,
            Self::Chitin => 10,
        }
    }
}

impl fmt::Display for ProviderKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Self::Override => "override",
            Self::ModuleCapsule => "module",
            Self::ModuleLips => "module-lips",
            Self::GlobalLips => "global-lips",
            Self::PatchErf => "patch-erf",
            Self::TexturePackQuality => "texture-quality",
            Self::Stream => "stream",
            Self::TexturePackGui => "texture-gui",
            Self::GlobalRim => "global-rim",
            Self::Chitin => "chitin",
        };
        write!(f, "{}:{name}", self.layer_number())
    }
}

/// A source of resources. Object-safe; held as `Arc<dyn ResourceProvider>`.
pub trait ResourceProvider: fmt::Debug + Send + Sync {
    /// Stable id (spec RL17).
    fn id(&self) -> &ProviderId;

    /// The layer this provider belongs in.
    fn kind(&self) -> ProviderKind;

    /// Every key the provider can serve, sorted by [`ResourceKey`] order with
    /// no duplicates. Deterministic.
    ///
    /// # Errors
    ///
    /// Provider specific; an indexed provider normally cannot fail here.
    fn keys(&self) -> Result<Vec<ResourceKey>>;

    /// The size in bytes of the entry that would be returned by
    /// [`ResourceProvider::read`], or `None` when the key is absent. Must not
    /// read entry bytes.
    ///
    /// # Errors
    ///
    /// Provider specific.
    fn size(&self, key: &ResourceKey) -> Result<Option<u64>>;

    /// The bytes of one entry, or `None` when the key is absent.
    ///
    /// # Errors
    ///
    /// I/O or container errors while reading the entry.
    fn read(&self, key: &ResourceKey) -> Result<Option<Vec<u8>>>;

    /// Human-readable, container-relative locations of the key: the winning
    /// entry first, then entries of the same key that this provider shadows
    /// itself (duplicate files in a directory tree, duplicate entries in a
    /// capsule). Used by `trace`. Default: nothing known.
    fn locations(&self, _key: &ResourceKey) -> Vec<String> {
        Vec::new()
    }

    /// For file-backed providers: the file that holds the key, so a caller can
    /// open it without loading bytes (movies, spec RL10). Default `None`.
    fn fs_path(&self, _key: &ResourceKey) -> Option<PathBuf> {
        None
    }

    /// Notes recorded while indexing (skipped files, duplicates, ...).
    fn diagnostics(&self) -> &[Diagnostic] {
        &[]
    }
}

/// An in-memory index with the "last entry wins" rule of O5 and O15, for
/// provider implementations to reuse.
///
/// `E` is whatever the provider needs to find an entry (an offset and size, a
/// byte vector, a path).
#[derive(Debug, Clone)]
pub struct EntryIndex<E> {
    map: BTreeMap<ResourceKey, E>,
    duplicates: BTreeMap<ResourceKey, usize>,
}

impl<E> Default for EntryIndex<E> {
    fn default() -> Self {
        Self {
            map: BTreeMap::new(),
            duplicates: BTreeMap::new(),
        }
    }
}

impl<E> EntryIndex<E> {
    /// An empty index.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts an entry in container order. A later entry for the same key
    /// replaces the earlier one (last wins); the replaced entry is returned and
    /// the duplicate is counted.
    pub fn insert(&mut self, key: ResourceKey, entry: E) -> Option<E> {
        let old = self.map.insert(key, entry);
        if old.is_some() {
            *self.duplicates.entry(key).or_insert(0) += 1;
        }
        old
    }

    /// The winning entry for a key.
    #[must_use]
    pub fn get(&self, key: &ResourceKey) -> Option<&E> {
        self.map.get(key)
    }

    /// Sorted keys.
    #[must_use]
    pub fn keys(&self) -> Vec<ResourceKey> {
        self.map.keys().copied().collect()
    }

    /// Number of distinct keys.
    #[must_use]
    pub fn len(&self) -> usize {
        self.map.len()
    }

    /// Whether the index is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// Keys that were inserted more than once, with the number of replaced
    /// entries (probes P-KEYDUP and P-CAPDUP).
    #[must_use]
    pub fn duplicates(&self) -> &BTreeMap<ResourceKey, usize> {
        &self.duplicates
    }

    /// Iterates entries in key order.
    pub fn iter(&self) -> impl Iterator<Item = (&ResourceKey, &E)> {
        self.map.iter()
    }
}
