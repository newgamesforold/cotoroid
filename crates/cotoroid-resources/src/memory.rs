// SPDX-License-Identifier: GPL-3.0-or-later

//! An in-memory provider, for tests and for synthetic stacks.

use crate::provider::{
    EntryIndex, ProviderId, ProviderKind, ResourceKey, ResourceProvider, Result,
};

/// A provider that holds entries in memory. Pushing the same key twice keeps
/// the **last** entry, like a capsule or KEY with a duplicate (O5, O15).
#[derive(Debug, Clone)]
pub struct MemoryProvider {
    id: ProviderId,
    kind: ProviderKind,
    entries: EntryIndex<Vec<u8>>,
}

impl MemoryProvider {
    /// An empty provider.
    #[must_use]
    pub fn new(id: impl Into<ProviderId>, kind: ProviderKind) -> Self {
        Self {
            id: id.into(),
            kind,
            entries: EntryIndex::new(),
        }
    }

    /// Adds an entry by key.
    pub fn push(&mut self, key: ResourceKey, bytes: impl Into<Vec<u8>>) {
        self.entries.insert(key, bytes.into());
    }

    /// Builder-style [`MemoryProvider::push`] taking `name.ext`.
    ///
    /// # Errors
    ///
    /// [`crate::ResourceError::KeyParse`] when `name_ext` is not a valid key.
    pub fn with(mut self, name_ext: &str, bytes: impl Into<Vec<u8>>) -> Result<Self> {
        self.push(ResourceKey::parse(name_ext)?, bytes);
        Ok(self)
    }

    /// Keys that were pushed more than once.
    #[must_use]
    pub fn duplicate_count(&self) -> usize {
        self.entries.duplicates().values().sum()
    }
}

impl ResourceProvider for MemoryProvider {
    fn id(&self) -> &ProviderId {
        &self.id
    }

    fn kind(&self) -> ProviderKind {
        self.kind
    }

    fn keys(&self) -> Result<Vec<ResourceKey>> {
        Ok(self.entries.keys())
    }

    fn size(&self, key: &ResourceKey) -> Result<Option<u64>> {
        Ok(self.entries.get(key).map(|b| b.len() as u64))
    }

    fn read(&self, key: &ResourceKey) -> Result<Option<Vec<u8>>> {
        Ok(self.entries.get(key).cloned())
    }

    fn locations(&self, key: &ResourceKey) -> Vec<String> {
        if self.entries.get(key).is_some() {
            vec![key.to_string()]
        } else {
            Vec::new()
        }
    }
}
