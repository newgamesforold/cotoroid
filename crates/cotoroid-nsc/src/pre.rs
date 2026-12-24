// SPDX-License-Identifier: GPL-3.0-or-later
//
// Include handling follows PyKotor's `IncludeScript`
// (`Libraries/PyKotor/src/pykotor/resource/formats/ncs/compiler/classes.py`, commit
// a1710587029c94d63d99897280b25eef4edee42f, LGPL-3.0-or-later; Copyright the PyKotor
// contributors): the included source is looked up by name (lowercased), and a missing file
// is an error. Cotoroid splices the text before lexing so every token keeps its own
// file and line, and expands each include at most once (nwnnsscomp semantics).
//! Preprocessor: `#include` expansion.
//!
//! The output is a list of [`Segment`]s: contiguous runs of one file's text, in the order
//! the compiler sees them. An `#include "name"` line ends the current segment, the included
//! file's segments follow (recursively), and a new segment of the including file starts on
//! the line after the directive. Line numbers are therefore the real line numbers of the
//! file each segment came from.
//!
//! * `name` is lowercased and a trailing `.nss` is stripped before it goes to the
//!   [`IncludeResolver`].
//! * Each file is expanded at most once per unit (the main script counts as already
//!   included), so include cycles and diamonds are harmless.
//! * `#include "nwscript"` is skipped without calling the resolver: the engine
//!   declarations are not part of the source, they reach `sema` as a parsed `NssFile`.
//! * `#define` / `#undef` lines are left in the text for the lexer, which applies them in
//!   order across segments. Directives inside block comments or strings are not seen.

use crate::{CompileError, IncludeResolver, Pos};
use std::collections::BTreeSet;

/// Deepest chain of nested includes.
pub const MAX_INCLUDE_DEPTH: usize = 32;
/// Most files (main script plus includes) in one unit.
pub const MAX_INCLUDE_FILES: usize = 1024;
/// Most source bytes in one unit, all files together.
pub const MAX_UNIT_BYTES: usize = 16 * 1024 * 1024;

/// A contiguous run of one file's text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    /// The file name (the main script's own name, or the include name), lowercase for
    /// includes.
    pub file: String,
    /// The 1-based line number of the first line of `text` in `file`.
    pub first_line: u32,
    /// Raw bytes (Latin-1), every line ending in `\n`; `#include` lines are removed.
    pub text: Vec<u8>,
}

/// A preprocessed compilation unit.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Unit {
    pub segments: Vec<Segment>,
}

struct Ctx<'a> {
    resolver: &'a dyn IncludeResolver,
    included: BTreeSet<String>,
    segments: Vec<Segment>,
    total: usize,
}

/// Expand the includes of `source` (the main script called `name`).
///
/// # Errors
/// [`CompileError::IncludeNotFound`], [`CompileError::Preprocess`] for a malformed
/// directive, [`CompileError::Limit`] for depth, file count or size.
pub fn preprocess(
    source: &[u8],
    name: &str,
    resolver: &dyn IncludeResolver,
) -> Result<Unit, CompileError> {
    let mut ctx = Ctx {
        resolver,
        included: BTreeSet::new(),
        segments: Vec::new(),
        total: 0,
    };
    let file = normalise_name(name);
    ctx.included.insert(file.clone());
    expand(&mut ctx, &file, source, 1)?;
    Ok(Unit {
        segments: ctx.segments,
    })
}

/// Lowercase and strip a trailing `.nss`.
fn normalise_name(name: &str) -> String {
    let lower = name.to_ascii_lowercase();
    match lower.strip_suffix(".nss") {
        Some(stem) => stem.to_string(),
        None => lower,
    }
}

#[derive(Default)]
struct ScanState {
    in_block: bool,
    in_string: bool,
}

impl ScanState {
    /// Advance over one line, tracking block comments and strings.
    fn scan(&mut self, line: &[u8]) {
        let mut i = 0;
        while i < line.len() {
            let c = line[i];
            if self.in_block {
                if c == b'*' && line.get(i + 1) == Some(&b'/') {
                    self.in_block = false;
                    i += 1;
                }
            } else if self.in_string {
                if c == b'\\' {
                    i += 1;
                } else if c == b'"' {
                    self.in_string = false;
                }
            } else if c == b'"' {
                self.in_string = true;
            } else if c == b'/' && line.get(i + 1) == Some(&b'/') {
                return;
            } else if c == b'/' && line.get(i + 1) == Some(&b'*') {
                self.in_block = true;
                i += 1;
            }
            i += 1;
        }
    }

    fn idle(&self) -> bool {
        !self.in_block && !self.in_string
    }
}

fn limit(msg: &str) -> CompileError {
    CompileError::Limit(msg.to_string())
}

fn expand(ctx: &mut Ctx<'_>, file: &str, source: &[u8], depth: usize) -> Result<(), CompileError> {
    if depth > MAX_INCLUDE_DEPTH {
        return Err(limit("includes nested too deeply"));
    }
    ctx.total = ctx.total.saturating_add(source.len());
    if ctx.total > MAX_UNIT_BYTES {
        return Err(limit("script and includes are too large"));
    }
    let mut state = ScanState::default();
    let mut text: Vec<u8> = Vec::new();
    let mut seg_first: u32 = 1;
    let mut line_no: u32 = 0;
    let mut lines = source.split(|b| *b == b'\n').peekable();
    while let Some(line) = lines.next() {
        // A trailing newline leaves one empty final piece that is not a line.
        if line.is_empty() && lines.peek().is_none() {
            break;
        }
        line_no = line_no.saturating_add(1);
        if state.idle() {
            let trimmed = trim_start(line);
            if trimmed.first() == Some(&b'#') {
                let rest = &trimmed[1..];
                let word_len = rest.iter().take_while(|b| b.is_ascii_alphabetic()).count();
                if &rest[..word_len] == b"include" {
                    let pos = Pos {
                        file: file.to_string(),
                        line: line_no,
                    };
                    let name = parse_include(&rest[word_len..], &pos)?;
                    if !text.is_empty() {
                        ctx.segments.push(Segment {
                            file: file.to_string(),
                            first_line: seg_first,
                            text: std::mem::take(&mut text),
                        });
                    }
                    seg_first = line_no.saturating_add(1);
                    include(ctx, &name, &pos, depth)?;
                    continue;
                }
            }
        }
        state.scan(line);
        text.extend_from_slice(line);
        text.push(b'\n');
    }
    if !text.is_empty() {
        ctx.segments.push(Segment {
            file: file.to_string(),
            first_line: seg_first,
            text,
        });
    }
    Ok(())
}

fn include(ctx: &mut Ctx<'_>, name: &str, pos: &Pos, depth: usize) -> Result<(), CompileError> {
    if name == "nwscript" || ctx.included.contains(name) {
        return Ok(());
    }
    if ctx.included.len() >= MAX_INCLUDE_FILES {
        return Err(limit("too many included files"));
    }
    let Some(bytes) = ctx.resolver.resolve(name) else {
        return Err(CompileError::IncludeNotFound {
            pos: pos.clone(),
            name: name.to_string(),
        });
    };
    ctx.included.insert(name.to_string());
    expand(ctx, name, &bytes, depth + 1)
}

fn trim_start(line: &[u8]) -> &[u8] {
    let n = line
        .iter()
        .take_while(|b| matches!(b, b' ' | b'\t' | b'\r' | 0x0b | 0x0c))
        .count();
    &line[n..]
}

/// Parse the text after `#include`: `"name"` followed by nothing or a comment.
fn parse_include(rest: &[u8], pos: &Pos) -> Result<String, CompileError> {
    let bad = |msg: &str| CompileError::Preprocess {
        pos: pos.clone(),
        msg: msg.to_string(),
    };
    let rest = trim_start(rest);
    let Some(rest) = rest.strip_prefix(b"\"") else {
        return Err(bad("#include expects a quoted file name"));
    };
    let Some(end) = rest.iter().position(|b| *b == b'"') else {
        return Err(bad("unterminated #include file name"));
    };
    let name: String = rest[..end].iter().map(|b| char::from(*b)).collect();
    let tail = trim_start(&rest[end + 1..]);
    let tail_ok = tail.is_empty()
        || tail.iter().all(|b| matches!(b, b'\r' | b' ' | b'\t'))
        || tail.starts_with(b"//");
    if !tail_ok {
        return Err(bad("unexpected text after #include"));
    }
    let name = normalise_name(name.trim());
    if name.is_empty() {
        return Err(bad("#include with an empty name"));
    }
    Ok(name)
}
