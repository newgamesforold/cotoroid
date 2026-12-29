// SPDX-License-Identifier: GPL-3.0-or-later

//! Converts KotOR models and textures from the resource stack into a cache of
//! glTF 2.0 binaries (`.glb`) and GPU-ready DDS textures that frontends load instead of the
//! original formats (ADR-0004, `docs/PLAN.md` Layer F).
//!
//! This crate is **not** a simulation crate: it uses floating-point math and
//! third-party image libraries, and nothing in the simulation depends on it.
//! Timing data (animation lengths and events) does not come from here; the core
//! reads it from the MDL with `cotoroid_formats::mdl::ModelTiming`.
//!
//! * [`model`]: a parsed [`cotoroid_formats::mdl::Mdl`] to a `.glb`.
//! * [`texture`]: TPC and TGA to DDS (BC1/BC3 copied through, BC7 or RGBA8
//!   encoded, full mip chains); [`dds`] writes and reads the container and
//!   [`bc`] holds the block flip, mip and encoder helpers.
//! * [`cache`]: the on-disk layout, fingerprint and provenance index.
//! * [`convert`]: resolving resources through a
//!   [`cotoroid_resources::ResourceManager`], converting them (with the
//!   textures and supermodels they reference) and writing the cache.
//! * [`live`]: assets made from the game's files when they are asked for,
//!   without a cache (ADR-0072).
//! * [`math`]: the KotOR to glTF coordinate mapping.
//! * [`smoke_bake`]: the offline smoke-flipbook baker (a small 3D smoke
//!   solver and six-way renderer; no game content, ADR-0004 section 30).
//!
//! Nothing converted is ever committed; the cache lives under
//! `private/caches/` (`AGENTS.md` hard rule 1).

pub mod audio;
pub mod bc;
#[cfg(feature = "gpu")]
pub mod bc_gpu;
pub mod cache;
pub mod convert;
pub mod dds;
#[doc(hidden)]
pub mod fixture;
mod glb;
pub mod live;
pub mod math;
pub mod model;
pub mod model_store;
pub mod saber;
pub mod smoke_bake;
pub mod store;
pub mod texture;
mod workers;

use cotoroid_formats::mdl::MdlError;
use cotoroid_formats::tga::TgaError;
use cotoroid_formats::tpc::TpcError;

/// Version of the converter. Any change that alters the bytes written to the
/// cache (geometry, materials, naming, texture encoding, index schema) bumps this
/// number, which changes the cache fingerprint and so invalidates every cached
/// asset (ADR-0004).
pub const CONVERTER_VERSION: u32 = 33;

/// Name written to glTF `asset.generator` and to the cache stamp.
pub const CONVERTER_NAME: &str = "cotoroid-assets";

/// Errors from converting an asset.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum AssetError {
    /// A model contains an animation using a reserved name.
    #[error("reserved animation name collision: `{0}`")]
    ReservedAnimationName(String),
    /// The model could not be parsed.
    #[error("model: {0}")]
    Mdl(#[from] MdlError),
    /// The TPC could not be parsed or decoded.
    #[error("tpc: {0}")]
    Tpc(#[from] TpcError),
    /// The TGA could not be parsed.
    #[error("tga: {0}")]
    Tga(#[from] TgaError),
    /// PNG encoding failed.
    #[error("png: {0}")]
    Png(String),
    /// A texture is over the size limits (16384 per side, 64 Mpx).
    #[error("texture {width}x{height} is over the size limits")]
    TooLargeTexture {
        /// Source width.
        width: u32,
        /// Source height.
        height: u32,
    },
    /// A DDS file could not be built or is not one this converter writes.
    #[error("dds: {0}")]
    Dds(String),
    /// The resource stack failed.
    #[error("resources: {0}")]
    Resource(String),
    /// A resource is not in the stack.
    #[error("not found: {0}")]
    NotFound(String),
    /// A name is not a valid resref.
    #[error("invalid resref `{0}`")]
    BadResRef(String),
    /// A file could not be read or written.
    #[error("{op} {path}: {message}")]
    Io {
        /// What was being done.
        op: &'static str,
        /// The path.
        path: String,
        /// The OS error.
        message: String,
    },
    /// The index or stamp file could not be read or written.
    #[error("cache index: {0}")]
    Index(String),
    /// A build was cancelled through its [`convert::Progress`]. Nothing is
    /// recorded in the index (the caller does not save it); files already
    /// written stay valid, because each is keyed by its source digest.
    #[error("the build was cancelled")]
    Cancelled,
    /// The worker threads of a build could not be started.
    #[error("the build's worker threads could not be started: {0}")]
    Workers(String),
    /// A model's supermodel chain is longer than the cap or loops.
    #[error("supermodel chain of `{model}`: {reason}")]
    Supermodel {
        /// The model whose chain was being followed.
        model: String,
        /// What is wrong.
        reason: String,
    },
    /// The converted model does not fit the glTF/GLB size limits.
    #[error("model too large for a GLB: {0}")]
    TooLarge(&'static str),
}

impl AssetError {
    pub(crate) fn io(op: &'static str, path: &std::path::Path, e: &std::io::Error) -> Self {
        Self::Io {
            op,
            path: path.display().to_string(),
            message: e.to_string(),
        }
    }
}

/// Lowercase hex SHA-256 of `bytes`.
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    use std::fmt::Write as _;
    Sha256::digest(bytes)
        .iter()
        .fold(String::with_capacity(64), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
}
