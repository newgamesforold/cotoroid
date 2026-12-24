// SPDX-License-Identifier: GPL-3.0-or-later
//! NWScript (NSS) to NCS compiler.
//!
//! Used by the mod manager to run TSLPatcher `[CompileList]` entries (ADR-0054, phase M5).
//! The pipeline is `pre` (includes) → `lex` → `parse` (AST in `ast`) → `sema` → `codegen`.
//! Engine routines and constants come from the `nwscript.nss` in force, parsed by
//! [`cotoroid_ncs::nss::parse`].
//!
//! The compiler never panics on malformed input: every failure is a [`CompileError`].

pub mod ast;
pub mod codegen;
pub mod lex;
pub mod parse;
pub mod pre;
pub mod sema;

use cotoroid_ncs::nss::NssFile;

/// Where `#include "name"` sources come from.
///
/// `name` is the include name as written, without the `.nss` extension, already lowercased.
/// Implementations return the raw (Latin-1) bytes of `name.nss`, or `None` if it does not exist.
/// The mod manager resolves the mod folder first, then the virtual install, then the base game.
pub trait IncludeResolver {
    fn resolve(&self, name: &str) -> Option<Vec<u8>>;
}

/// A resolver with no includes at all.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoIncludes;

impl IncludeResolver for NoIncludes {
    fn resolve(&self, _name: &str) -> Option<Vec<u8>> {
        None
    }
}

/// A resolver backed by an ordered map (tests and tools).
impl IncludeResolver for std::collections::BTreeMap<String, Vec<u8>> {
    fn resolve(&self, name: &str) -> Option<Vec<u8>> {
        self.get(name).cloned()
    }
}

/// Compiler options.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// The source's own name (without extension), used in error messages.
    pub name: String,
}

/// Position in a source file: the file (top-level name or include name) and a 1-based line.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Pos {
    pub file: String,
    pub line: u32,
}

impl std::fmt::Display for Pos {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.nss:{}", self.file, self.line)
    }
}

/// A compile failure.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CompileError {
    #[error("{pos}: include \"{name}\" not found")]
    IncludeNotFound { pos: Pos, name: String },
    #[error("{pos}: {msg}")]
    Preprocess { pos: Pos, msg: String },
    #[error("{pos}: {msg}")]
    Lex { pos: Pos, msg: String },
    #[error("{pos}: {msg}")]
    Parse { pos: Pos, msg: String },
    #[error("{pos}: {msg}")]
    Semantic { pos: Pos, msg: String },
    #[error("{pos}: {msg}")]
    Codegen { pos: Pos, msg: String },
    #[error("script has no main() or StartingConditional()")]
    NoEntryPoint,
    #[error("{0}")]
    Limit(String),
}

/// Compile one NSS source to NCS bytes.
///
/// `nwscript` is the parsed engine declaration file in force for this compile.
pub fn compile(
    source: &[u8],
    resolver: &dyn IncludeResolver,
    nwscript: &NssFile,
    options: &Options,
) -> Result<Vec<u8>, CompileError> {
    let unit = pre::preprocess(source, &options.name, resolver)?;
    let tokens = lex::lex(&unit)?;
    let program = parse::parse(&tokens)?;
    let checked = sema::check(&program, nwscript)?;
    codegen::generate(&checked)
}
