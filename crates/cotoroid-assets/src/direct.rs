// SPDX-License-Identifier: GPL-3.0-or-later
//! Converting single models and textures in memory, without a cache.
//!
//! The bytes are those the cache build ([`crate::convert::Converter`]) writes
//! for the same resource stack and BC7 encoder. Nothing is written to disk.
//! It exists to measure what loading without a cache would cost.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

use cotoroid_formats::mdl::{Mdl, ModelTiming};
use cotoroid_resources::{Resolved, ResourceKey, ResourceManager, ResourceType};

use crate::AssetError;
use crate::bc::{Bc7Large, BlockEncoder};
use crate::convert::{
    TextureTxi, TraitsMemo, convert_found, model_options, parse_resref, resolve_supermodel_chain,
    texture_txi,
};
use crate::dds::StoredFormat;
use crate::model::convert_model;
use crate::store::{SourceKind, TextureKeyInputs};
use crate::texture::ConvertOptions;

/// Where a TPC header says how the blocks are stored; 2 is DXT1.
const TPC_ENCODING: usize = 12;
/// From this many bytes on, encoding a texture again takes far longer than
/// looking for an earlier encode.
const LARGE: usize = 256 * 1024;

/// Where encoded textures are kept: the folder of a texture store
/// ([`crate::store::TextureStore`]), which is only read.
#[derive(Debug, Clone)]
pub struct KeptTextures {
    /// The store's folder.
    pub root: PathBuf,
    /// The stack's texture quality label, which is part of the key.
    pub quality: String,
}

/// How the bytes of a texture came about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Origin {
    /// Copied from the source's own blocks, or stored uncompressed.
    Copied,
    /// Encoded to BC7 now.
    Encoded,
    /// Encoded earlier and read from [`KeptTextures`].
    Kept,
}

/// A texture as a DDS file in memory.
#[derive(Debug, Clone)]
pub struct DirectTexture {
    /// The file.
    pub dds: Vec<u8>,
    /// How it came about.
    pub origin: Origin,
}

/// Converts what a resource stack holds, one asset at a time and from any
/// thread.
#[derive(Debug)]
pub struct DirectConverter {
    manager: ResourceManager,
    memo: TraitsMemo,
    encoder: BlockEncoder,
    kept: Option<KeptTextures>,
}

impl DirectConverter {
    /// `kept` names earlier encodes to use where there are some.
    #[must_use]
    pub fn new(
        manager: ResourceManager,
        encoder: BlockEncoder,
        kept: Option<KeptTextures>,
    ) -> Self {
        Self {
            manager,
            memo: Mutex::new(BTreeMap::new()),
            encoder,
            kept,
        }
    }

    fn resolve(&self, resref: &str, kind: ResourceType) -> Result<Option<Resolved>, AssetError> {
        self.manager
            .resolve(&ResourceKey::new(parse_resref(resref)?, kind))
            .map_err(|e| AssetError::Resource(e.to_string()))
    }

    /// The `.glb` of a model; `None` when the stack has no such model.
    ///
    /// # Errors
    ///
    /// A bad name, or a source that cannot be read or converted.
    pub fn model(&self, resref: &str) -> Result<Option<Vec<u8>>, AssetError> {
        let Some(mdl_bytes) = self.resolve(resref, ResourceType::Mdl)? else {
            return Ok(None);
        };
        let mdx_bytes = self.resolve(resref, ResourceType::Mdx)?;
        let timing = ModelTiming::parse(&mdl_bytes.bytes)?;
        let supermodels =
            resolve_supermodel_chain(&self.manager, resref, timing.header.supermodel.as_deref());
        let mut mdl = Mdl::parse(
            &mdl_bytes.bytes,
            mdx_bytes.as_ref().map_or(&[], |m| m.bytes.as_slice()),
        )?;
        let options = model_options(
            &self.manager,
            &self.memo,
            resref,
            &mut mdl,
            &supermodels.mdl_bytes,
        )?;
        Ok(Some(convert_model(&mdl, &options)?.glb))
    }

    /// The `.dds` of a texture; `None` when the stack has no such texture.
    ///
    /// # Errors
    ///
    /// A bad name, or a source that cannot be read or converted.
    pub fn texture(&self, resref: &str) -> Result<Option<DirectTexture>, AssetError> {
        let Some(found) = self
            .manager
            .open_texture(&parse_resref(resref)?)
            .map_err(|e| AssetError::Resource(e.to_string()))?
        else {
            return Ok(None);
        };
        let txi = texture_txi(&self.manager, &found)?;
        if let Some(dds) = self.kept(&found, txi.as_ref()) {
            return Ok(Some(DirectTexture {
                dds,
                origin: Origin::Kept,
            }));
        }
        let options = ConvertOptions {
            encoder: self.encoder.clone(),
            ..ConvertOptions::default()
        };
        let out = convert_found(&found, txi.as_ref(), options)?;
        let is_copy = out.stored_format != StoredFormat::Bc7;
        Ok(Some(DirectTexture {
            dds: out.dds,
            origin: if is_copy {
                Origin::Copied
            } else {
                Origin::Encoded
            },
        }))
    }

    /// An earlier encode of a texture. It is not looked for when the source
    /// has blocks of its own, which are copied sooner than a file is found,
    /// except for large DXT1: with a see-through texel that is encoded too
    /// (ADR-0004 section 24), and only its pixels tell.
    fn kept(&self, found: &Resolved, txi: Option<&TextureTxi>) -> Option<Vec<u8>> {
        let kept = self.kept.as_ref()?;
        let kind = match found.key.restype {
            ResourceType::Tga => SourceKind::Tga,
            // The header begins with the size of the blocks, or 0 without any.
            _ if found.bytes.first_chunk::<4>() == Some(&[0; 4]) => SourceKind::Tpc,
            _ if found.bytes.get(TPC_ENCODING) == Some(&2) && found.bytes.len() >= LARGE => {
                SourceKind::Tpc
            }
            _ => return None,
        };
        // Which preset an earlier build used for large levels depends on the
        // graphics card it had.
        [Bc7Large::Fast, Bc7Large::UltraFast]
            .into_iter()
            .find_map(|large| {
                let key = TextureKeyInputs {
                    converter_version: crate::CONVERTER_VERSION,
                    kind,
                    source: &found.bytes,
                    txi: txi.map(|t| t.bytes.as_slice()),
                    bump_map: false,
                    quality: &kept.quality,
                    bc7_large: large.key_label(),
                }
                .key();
                let file = kept.root.join(&key[..2]).join(format!("{key}.dds"));
                std::fs::read(file).ok()
            })
    }
}
