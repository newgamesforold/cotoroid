// SPDX-License-Identifier: GPL-3.0-or-later

//! The content-addressed model store, the twin of the texture store
//! ([`crate::store`], ADR-0004 section 26).
//!
//! A cache is keyed by a fingerprint, so a change of the mod set starts a new
//! cache directory. Textures come back from the texture store, and so do
//! models here: the store, `<cache_root>/models/<key[0..2]>/<key>.glb` plus a
//! `<key>.json` sidecar, holds the exact bytes a conversion writes into
//! `models/` of a cache and the per-model facts of the index entry, keyed by
//! everything that decides them. A hit reproduces the cache file and the index
//! entry exactly, so a cache is byte-identical with or without the store and
//! no `CONVERTER_VERSION` bump is needed.
//!
//! [`convert_model`](crate::model::convert_model) is a pure function of the
//! parsed MDL (which is a function of the MDL and MDX bytes) and of
//! [`ModelOptions`]; it reads no resref and no resource manager.
//!
//! # What goes into the key
//!
//! [`ModelKeyInputs::key`] is the SHA-256 over these fields, each with a
//! label and a length prefix so that no two inputs can run together:
//!
//! 1. `MODEL_STORE_SCHEMA_VERSION`: the layout of the store and of the key.
//! 2. `CONVERTER_VERSION`.
//! 3. The MDL bytes.
//! 4. The MDX bytes; an absent MDX is a different label from an empty one.
//! 5. The number of supermodels, then each supermodel's MDL bytes in chain
//!    order (these decide [`ModelOptions::supermodel_chain`]).
//! 6. A canonical text of every other [`ModelOptions`] field: the URI prefix,
//!    the texture traits, the surface facts, the missing textures and the stunt
//!    animations, written with `{:?}` of values made only of ordered
//!    containers, strings, enums and numbers (an `f32` prints in its exact
//!    shortest form). The key function destructures `ModelOptions`
//!    exhaustively, so a new field fails to compile until it is keyed.
//!
//! Texture facts are in the key: a texture-only mod changes a model's material
//! while its MDL is unchanged. The resref is deliberately not.
//!
//! Safety properties are the texture store's: data first, sidecar last as the
//! commit marker, unique temporary names and renames, and a verified read
//! (schema, key, size, SHA-256) that discards a damaged entry.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::AssetError;
use crate::model::{ModelOptions, ModelReport};
use crate::sha256_hex;
use crate::store::{is_plain_ext, put, sha256_hex_of, write_unique};

/// Version of the model store layout and of the key recipe. Bump it when
/// either changes; old entries are then never hit (and `prune` removes them
/// once no cache refers to them).
pub const MODEL_STORE_SCHEMA_VERSION: u32 = 1;

/// Everything that can change the converted bytes or the entry facts of one
/// model (see the module documentation).
#[derive(Debug, Clone, Copy)]
pub struct ModelKeyInputs<'a> {
    /// The converter version the output is made by.
    pub converter_version: u32,
    /// The MDL file.
    pub mdl: &'a [u8],
    /// The MDX file, if the model has one.
    pub mdx: Option<&'a [u8]>,
    /// The MDL bytes of each supermodel, nearest first.
    pub supermodels: &'a [Vec<u8>],
    /// The options the conversion runs with.
    pub options: &'a ModelOptions,
}

/// The canonical text of the options other than the supermodel chain.
fn options_text(options: &ModelOptions) -> String {
    let ModelOptions {
        texture_uri_prefix,
        textures,
        surfaces,
        missing_textures,
        // Decided by the supermodel MDL bytes, which are keyed directly.
        supermodel_chain: _,
        stunt_animations,
    } = options;
    format!(
        "prefix={texture_uri_prefix:?}\ntextures={textures:?}\nsurfaces={surfaces:?}\nmissing={missing_textures:?}\nstunts={stunt_animations:?}"
    )
}

impl ModelKeyInputs<'_> {
    /// The store key: 64 lowercase hex digits.
    #[must_use]
    pub fn key(&self) -> String {
        self.key_with(MODEL_STORE_SCHEMA_VERSION)
    }

    /// [`ModelKeyInputs::key`] with the schema version given, so a test can
    /// show that it changes the key.
    #[must_use]
    pub fn key_with(&self, schema: u32) -> String {
        let mut h = Sha256::new();
        put(&mut h, "model-store", &schema.to_le_bytes());
        put(&mut h, "converter", &self.converter_version.to_le_bytes());
        put(&mut h, "mdl", self.mdl);
        match self.mdx {
            Some(m) => put(&mut h, "mdx", m),
            None => put(&mut h, "mdx-none", &[]),
        }
        put(
            &mut h,
            "supermodel-count",
            &(self.supermodels.len() as u64).to_le_bytes(),
        );
        for s in self.supermodels {
            put(&mut h, "supermodel", s);
        }
        put(&mut h, "options", options_text(self.options).as_bytes());
        sha256_hex_of(h)
    }
}

/// The per-model facts the cache index records, as stored beside the data:
/// everything of a [`crate::cache::ModelEntry`] that does not depend on the
/// current resolution (`source`, `mdx`, the chain and its sources and errors,
/// and `unavailable_textures` are rebuilt on every build).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelSidecar {
    /// Store schema the entry was written with.
    pub schema: u32,
    /// The key (repeated so a misplaced file is caught).
    pub key: String,
    /// File extension of the data file (`glb`).
    pub ext: String,
    /// Size of the data file.
    pub bytes: u64,
    /// SHA-256 of the data file.
    pub sha256: String,
    /// Converter version (for `prune`).
    pub converter_version: u32,
    /// SHA-256 of the MDL bytes (for `prune`).
    pub source_sha256: String,
    /// Texture resrefs the model uses.
    pub textures: Vec<String>,
    /// Supermodel resref, if any.
    pub supermodel: Option<String>,
    /// What was and was not converted.
    pub report: ModelReport,
}

/// What a lookup found.
#[derive(Debug)]
pub enum ModelLookup {
    /// A verified entry: the facts and the (verified) data.
    Hit(Box<ModelSidecar>, Vec<u8>),
    /// Nothing under this key.
    Miss,
    /// An entry existed but failed its checks; it was removed.
    Corrupt,
}

/// A store under `<cache_root>/models`.
#[derive(Debug, Clone)]
pub struct ModelStore {
    root: PathBuf,
}

impl ModelStore {
    /// The store of `cache_root`.
    #[must_use]
    pub fn new(cache_root: &Path) -> Self {
        Self {
            root: cache_root.join("models"),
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
    pub fn get(&self, key: &str) -> ModelLookup {
        if key.len() < 64 || !key.is_ascii() {
            return ModelLookup::Miss;
        }
        let Ok(side_bytes) = std::fs::read(self.sidecar_path(key)) else {
            return ModelLookup::Miss;
        };
        let verified = serde_json::from_slice::<ModelSidecar>(&side_bytes)
            .ok()
            .filter(|s| {
                s.schema == MODEL_STORE_SCHEMA_VERSION && s.key == key && is_plain_ext(&s.ext)
            })
            .and_then(|s| {
                let data = std::fs::read(self.data_path(key, &s.ext)).ok()?;
                (data.len() as u64 == s.bytes && sha256_hex(&data) == s.sha256).then_some((s, data))
            });
        match verified {
            Some((s, data)) => ModelLookup::Hit(Box::new(s), data),
            None => {
                self.remove(key);
                ModelLookup::Corrupt
            }
        }
    }

    /// Removes every file of `key`.
    pub fn remove(&self, key: &str) {
        let Some(bucket) = key.get(..2) else {
            return;
        };
        let Ok(rd) = std::fs::read_dir(self.root.join(bucket)) else {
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

    /// Stores a conversion under `key`.
    ///
    /// # Errors
    ///
    /// I/O errors; the caller treats them as "not stored".
    pub fn put(
        &self,
        key: &str,
        inputs: &ModelKeyInputs<'_>,
        out: &crate::model::ModelOutput,
    ) -> Result<(), AssetError> {
        let side = ModelSidecar {
            schema: MODEL_STORE_SCHEMA_VERSION,
            key: key.to_owned(),
            ext: "glb".to_owned(),
            bytes: out.glb.len() as u64,
            sha256: sha256_hex(&out.glb),
            converter_version: inputs.converter_version,
            source_sha256: sha256_hex(inputs.mdl),
            textures: out.textures.iter().cloned().collect(),
            supermodel: out.supermodel.clone(),
            report: out.report.clone(),
        };
        write_unique(&self.data_path(key, &side.ext), &out.glb)?;
        let json =
            serde_json::to_vec_pretty(&side).map_err(|e| AssetError::Index(e.to_string()))?;
        write_unique(&self.sidecar_path(key), &json)
    }

    /// The path of the data file of a verified entry (for a hard link).
    #[must_use]
    pub fn data_file(&self, side: &ModelSidecar) -> PathBuf {
        self.data_path(&side.key, &side.ext)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ModelOutput;
    use crate::texture::{Blending, TextureTraits};
    use std::collections::BTreeSet;

    fn base_inputs<'a>(options: &'a ModelOptions, supers: &'a [Vec<u8>]) -> ModelKeyInputs<'a> {
        ModelKeyInputs {
            converter_version: 21,
            mdl: b"mdl",
            mdx: Some(b"mdx"),
            supermodels: supers,
            options,
        }
    }

    #[test]
    fn every_key_input_changes_the_key() {
        let opts = ModelOptions::default();
        let supers = vec![b"s1".to_vec()];
        let k = base_inputs(&opts, &supers).key();
        assert_eq!(k.len(), 64);
        assert_eq!(k, base_inputs(&opts, &supers).key(), "stable");

        let mut keys = vec![k];
        keys.push(base_inputs(&opts, &supers).key_with(MODEL_STORE_SCHEMA_VERSION + 1));
        keys.push(
            ModelKeyInputs {
                converter_version: 22,
                ..base_inputs(&opts, &supers)
            }
            .key(),
        );
        keys.push(
            ModelKeyInputs {
                mdl: b"mdz",
                ..base_inputs(&opts, &supers)
            }
            .key(),
        );
        for mdx in [None, Some(&b""[..]), Some(&b"mdy"[..])] {
            keys.push(
                ModelKeyInputs {
                    mdx,
                    ..base_inputs(&opts, &supers)
                }
                .key(),
            );
        }
        for s in [
            vec![],
            vec![b"s2".to_vec()],
            vec![b"s1".to_vec(), vec![]],
            vec![b"s1".to_vec(), b"s2".to_vec()],
        ] {
            keys.push(base_inputs(&opts, &s).key());
        }
        type Edit = Box<dyn Fn(&mut ModelOptions)>;
        let variants: [Edit; 6] = [
            Box::new(|o| o.texture_uri_prefix = "../../textures/".into()),
            Box::new(|o| {
                o.textures.insert(
                    "wall".into(),
                    TextureTraits {
                        alpha_channel: true,
                        ..Default::default()
                    },
                );
            }),
            Box::new(|o| {
                o.textures.insert(
                    "wall".into(),
                    TextureTraits {
                        blending: Blending::Additive,
                        ..Default::default()
                    },
                );
            }),
            Box::new(|o| {
                o.surfaces.insert(
                    "wall".into(),
                    crate::texture::SurfaceTexture {
                        kind: crate::texture::TextureKind::Flat,
                        txi: vec![("a".into(), "b".into())],
                        greyscale: None,
                    },
                );
            }),
            Box::new(|o| {
                o.missing_textures = BTreeSet::from(["gone".to_owned()]);
            }),
            Box::new(|o| {
                o.texture_uri_prefix.push('x');
            }),
        ];
        for f in &variants {
            let mut o = ModelOptions::default();
            f(&mut o);
            keys.push(base_inputs(&o, &supers).key());
        }
        let distinct: BTreeSet<&String> = keys.iter().collect();
        assert_eq!(distinct.len(), keys.len(), "each input must move the key");
    }

    #[test]
    fn fields_cannot_run_together() {
        let opts = ModelOptions::default();
        let a = ModelKeyInputs {
            mdl: b"ab",
            mdx: Some(b"c"),
            ..base_inputs(&opts, &[])
        };
        let b = ModelKeyInputs {
            mdl: b"a",
            mdx: Some(b"bc"),
            ..base_inputs(&opts, &[])
        };
        assert_ne!(a.key(), b.key());
    }

    fn output(glb: &[u8]) -> ModelOutput {
        ModelOutput {
            glb: glb.to_vec(),
            textures: BTreeSet::from(["a".to_owned(), "b".to_owned()]),
            supermodel: Some("s_base".into()),
            report: ModelReport {
                nodes: 3,
                ..Default::default()
            },
        }
    }

    #[test]
    fn put_then_get_round_trips_and_damage_is_discarded() {
        let dir = tempfile::tempdir().unwrap();
        let store = ModelStore::new(dir.path());
        let opts = ModelOptions::default();
        let inputs = base_inputs(&opts, &[]);
        let key = inputs.key();
        assert!(matches!(store.get(&key), ModelLookup::Miss));
        store.put(&key, &inputs, &output(b"glTF")).unwrap();
        let ModelLookup::Hit(side, data) = store.get(&key) else {
            panic!("expected a hit");
        };
        assert_eq!(data, b"glTF");
        assert_eq!(side.textures, ["a", "b"]);
        assert_eq!(side.supermodel.as_deref(), Some("s_base"));
        assert_eq!(side.report.nodes, 3);
        assert_eq!(side.source_sha256, sha256_hex(b"mdl"));
        assert!(store.data_file(&side).is_file());
        // Flip a byte: discarded, then a plain miss.
        let p = store.data_path(&key, "glb");
        std::fs::write(&p, b"glTX").unwrap();
        assert!(matches!(store.get(&key), ModelLookup::Corrupt));
        assert!(matches!(store.get(&key), ModelLookup::Miss));
        assert!(!p.exists());
    }
}
