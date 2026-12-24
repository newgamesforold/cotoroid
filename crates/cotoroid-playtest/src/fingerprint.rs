// SPDX-License-Identifier: GPL-3.0-or-later

//! Content fingerprints of a recording (recording format v2).
//!
//! A recording replays only against the content it was made with. The header
//! therefore stores a small, fixed set of fingerprints, taken at tick 0 of the
//! run, and a replay computes the same set from the content it has loaded and
//! refuses (with the name of the key that differs) before it steps anything.
//!
//! Nothing here is a new hash of game content. Each value reuses a digest the
//! loader and the save format already compute:
//!
//! | key | what it is | where it comes from |
//! |---|---|---|
//! | `profile` | content profile id (`k1-patched`, `k1-vanilla`) | the profile the run opened |
//! | `world_content` | the Cotoroid save content fingerprint of the tick-0 world (`cotoroid-content-1`, ADR-0031): registry, scripts, dialogues, rules, talk table, templates, plot table | `ContentManifest::of(world).fingerprint(profile)` in `cotoroid-core` |
//! | `start_module_resources` | a digest of the loader's read trace for the start module: every resource key it read with the SHA-256 of the bytes that won | `LoadReport::reads` in `cotoroid-core` |
//!
//! Provider ids, layers and shadowed lists are left out of the resource digest
//! on purpose: they describe where bytes came from on one machine, not what the
//! simulation read. The asset cache and converter versions are not included
//! either, because the headless simulation never reads them.
//!
//! Limit: modules entered after the start module are loaded during the run
//! and are covered only by the checkpoint digests, not by a fingerprint.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use cotoroid_core::World;
use cotoroid_core::module::ReadRecord;
use cotoroid_core::world_save::ContentManifest;
use sha2::{Digest, Sha256};

use crate::error::PlaytestError;

/// Content profile id.
pub const FP_PROFILE: &str = "profile";
/// The save content fingerprint of the tick-0 world.
pub const FP_WORLD_CONTENT: &str = "world_content";
/// Digest of the start module's resource read trace.
pub const FP_START_MODULE_RESOURCES: &str = "start_module_resources";

/// Domain string of [`resource_reads_digest`].
const RESOURCES_DOMAIN: &str = "cotoroid-playtest-resources-v1";

fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(s, "{b:02x}");
    }
    s
}

/// Digest of a loader read trace: one line per distinct resource key, in
/// first-read order, with the SHA-256 of the winning bytes (`-` when no
/// provider holds the key).
#[must_use]
pub fn resource_reads_digest(reads: &[ReadRecord]) -> String {
    let mut h = Sha256::new();
    h.update(RESOURCES_DOMAIN.as_bytes());
    h.update(b"\n");
    for r in reads {
        h.update(r.key.as_bytes());
        h.update(b" ");
        h.update(r.sha256.as_deref().unwrap_or("-").as_bytes());
        h.update(b"\n");
    }
    hex(&h.finalize())
}

/// The fingerprints of the content a run starts from.
///
/// `world` is the world at tick 0 (module loaded, module source attached) and
/// `reads` the loader's read trace for it.
///
/// # Errors
/// [`PlaytestError::Engine`] when the world's content cannot be encoded.
pub fn content_fingerprints(
    world: &World,
    profile: &str,
    reads: &[ReadRecord],
) -> Result<BTreeMap<String, String>, PlaytestError> {
    let manifest = ContentManifest::of(world)
        .map_err(|e| PlaytestError::Engine(format!("cannot fingerprint content: {e}")))?;
    let mut out = BTreeMap::new();
    out.insert(FP_PROFILE.to_owned(), profile.to_owned());
    out.insert(FP_WORLD_CONTENT.to_owned(), manifest.fingerprint(profile));
    out.insert(
        FP_START_MODULE_RESOURCES.to_owned(),
        resource_reads_digest(reads),
    );
    Ok(out)
}

/// Compares the fingerprints recorded in a header with the current ones.
///
/// # Errors
/// [`PlaytestError::ContentMismatch`] naming the first key (in key order)
/// whose value differs or that only one side has.
pub fn verify_content_fingerprints(
    recorded: &BTreeMap<String, String>,
    current: &BTreeMap<String, String>,
) -> Result<(), PlaytestError> {
    let mut keys: Vec<&String> = recorded.keys().chain(current.keys()).collect();
    keys.sort();
    keys.dedup();
    for key in keys {
        let rec = recorded.get(key);
        let cur = current.get(key);
        if rec != cur {
            return Err(PlaytestError::ContentMismatch {
                key: key.clone(),
                recorded: rec.cloned().unwrap_or_else(|| "(absent)".to_owned()),
                current: cur.cloned().unwrap_or_else(|| "(absent)".to_owned()),
            });
        }
    }
    Ok(())
}
