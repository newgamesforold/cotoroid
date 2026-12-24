// SPDX-License-Identifier: GPL-3.0-or-later

//! Errors and indexing diagnostics for the resolver.

use std::fmt;
use std::io;

use serde::Serialize;

use crate::provider::{KeyParseError, ProviderKind};
use crate::resref::{ResRef, ResRefError};

/// Errors from providers, the manager and the stack builder.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ResourceError {
    /// An I/O failure, with the path or action that failed.
    #[error("I/O error on {context}: {source}")]
    Io {
        /// Path or action description.
        context: String,
        /// The underlying error.
        #[source]
        source: io::Error,
    },
    /// An invalid resref.
    #[error(transparent)]
    ResRef(#[from] ResRefError),
    /// Invalid `name.ext` text.
    #[error(transparent)]
    KeyParse(#[from] KeyParseError),
    /// A provider was put into a layer that does not match its kind.
    #[error("provider `{id}` has kind {actual} but was placed in layer {expected}")]
    WrongLayer {
        /// Provider id.
        id: String,
        /// The provider's own kind.
        actual: ProviderKind,
        /// The layer it was placed in.
        expected: ProviderKind,
    },
    /// A required container is missing (for example `chitin.key`, or `X.rim`
    /// when no `X.mod` exists).
    #[error("required resource container missing: {0}")]
    MissingRequired(String),
    /// `set_module` named a module with neither `X.mod` nor `X.rim`.
    #[error("module `{0}` has neither a .mod nor a .rim in modules/")]
    ModuleNotFound(ResRef),
    /// A name-based operation was used on a manager that was not built from a
    /// profile, or without an archive opener.
    #[error("operation unavailable: {0}")]
    Unavailable(String),
    /// A container is malformed or unreadable (for archive providers).
    #[error("container error in {container}: {message}")]
    Container {
        /// Container name.
        container: String,
        /// What is wrong.
        message: String,
    },
    /// The `k1-modded` profile's mod set is not applied, or its overlay index
    /// is missing, invalid or stale (ADR-0054).
    #[error("mod set: {0}")]
    ModSet(String),
    /// The built-in Cotoroid Fixes recipe is malformed (ADR-0063).
    #[error("{0}")]
    Fixes(String),
}

impl ResourceError {
    /// Wraps an I/O error with context.
    #[must_use]
    pub fn io(context: impl Into<String>, source: io::Error) -> Self {
        Self::Io {
            context: context.into(),
            source,
        }
    }
}

/// What a [`Diagnostic`] is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[non_exhaustive]
pub enum DiagnosticCode {
    /// A loose file stem is longer than the loose-name limit (64 bytes) and was
    /// skipped (N3, O12). Stems of 17 to 64 bytes are indexed whole.
    StemTooLong,
    /// A loose file name is not valid UTF-8 and was skipped.
    NonUtf8Name,
    /// A symbolic link was not followed.
    SymlinkSkipped,
    /// Two loose files fold to the same key; one is shadowed (RL16).
    DuplicateFile,
    /// Two directory entries fold to the same name.
    AmbiguousName,
    /// An optional sidecar is absent (for example `X_s.rim`).
    MissingOptional,
    /// An archive entry has an invalid resref and was skipped.
    InvalidEntryName,
    /// A layer could not be built (no archive opener, absent container).
    LayerSkipped,
    /// A KEY entry and its BIF row disagree about the resource type; the BIF's
    /// type was used (RL11).
    KeyTypeMismatch,
    /// An overlay file of the `k1-modded` profile lies where no layer reads
    /// (ADR-0054); it is listed, not loaded.
    OverlayUnread,
    /// A Cotoroid fix was not applied: its guard did not hold or its target
    /// is missing (ADR-0063).
    FixSkipped,
}

/// A note recorded while indexing. Diagnostics never fail a build.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Diagnostic {
    /// Category.
    pub code: DiagnosticCode,
    /// Details (paths relative to the container, counts; never content).
    pub detail: String,
}

impl Diagnostic {
    /// Builds a diagnostic.
    #[must_use]
    pub fn new(code: DiagnosticCode, detail: impl Into<String>) -> Self {
        Self {
            code,
            detail: detail.into(),
        }
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}: {}", self.code, self.detail)
    }
}
