// SPDX-License-Identifier: GPL-3.0-or-later

//! The TSLPatcher/HoloPatcher model (phase M2): reading a `changes.ini`
//! ([`reader`]) into typed modifications ([`model`]), the token memory
//! ([`memory`]), the patch log ([`log`]) and the per-format patchers.
//!
//! [`tlk_patch`] and [`ssf_patch`] are complete. [`twoda_patch::apply_2da`]
//! and [`gff_patch::apply_gff`] are the boundary the next stage fills in;
//! today they return [`PatchError::NotYetImplemented`].
//!
//! The semantics follow PyKotor's `tslpatcher` package (LGPL-3.0, commit
//! `a17105870`); see `docs/THIRD_PARTY.md`.

pub mod gff_patch;
pub mod log;
pub mod memory;
pub mod model;
pub mod ncs_hack;
pub mod reader;
pub mod ssf_patch;
pub mod tlk_patch;
pub mod twoda_patch;

pub use log::{ListKind, LogLevel, PatchLog};
pub use memory::{Memory2daValue, PatcherMemory};

/// An error while patching one file. The apply engine logs it against the
/// operation and carries on with the next one, as HoloPatcher does.
#[derive(Debug, thiserror::Error)]
pub enum PatchError {
    /// A patch list the engine cannot run yet.
    #[error("{0} is not implemented yet")]
    NotYetImplemented(&'static str),
    /// A `2DAMEMORY#` or `StrRef#` token used before it was set.
    #[error("{0} was not defined before use")]
    UndefinedToken(String),
    /// The file being patched (or a source file) could not be parsed.
    #[error("cannot read {what}: {message}")]
    Parse {
        /// The format or file.
        what: String,
        /// The parser's message.
        message: String,
    },
    /// The patch could not be applied.
    #[error("{0}")]
    Apply(String),
    /// The patched file could not be serialised.
    #[error("cannot write {what}: {message}")]
    Write {
        /// The format or file.
        what: String,
        /// The writer's message.
        message: String,
    },
}
