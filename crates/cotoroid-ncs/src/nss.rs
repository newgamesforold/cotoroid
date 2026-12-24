// SPDX-License-Identifier: GPL-3.0-or-later

//! Parser for the declaration subset of `nwscript.nss`.
//!
//! The engine-action table of KotOR I is described by the game's own
//! `nwscript.nss`: a flat list of constants (`type NAME = literal;`) and
//! engine-function prototypes (`type Name(type a, type b = default);`). The
//! position of a prototype in the file is its routine id, which is what NCS
//! `ACTION` instructions refer to.
//!
//! This module reads exactly that subset and nothing else: no function
//! bodies, no structs, no expressions. Comments (`//` and `/* */`) and
//! preprocessor lines (a line whose first non-blank character is `#`) are
//! skipped without being interpreted. The source is treated as Latin-1: every
//! byte maps to the character with the same code point, so arbitrary bytes in
//! comments and string literals never cause a decoding failure.
//!
//! Nothing here ever panics on malformed input; every problem is reported as
//! an [`NssError`] carrying a 1-based line number.

use std::collections::BTreeSet;
use std::fmt;
use std::str::FromStr;

use serde::Serialize;

/// Largest source accepted, in bytes.
pub const MAX_INPUT_BYTES: usize = 8 * 1024 * 1024;
/// Most routines accepted (ids must fit in a `u16`).
pub const MAX_ROUTINES: usize = 65_535;
/// Most parameters accepted on one routine.
pub const MAX_PARAMS: usize = 64;
/// Longest identifier accepted, in bytes.
pub const MAX_IDENT_LEN: usize = 255;
/// Longest string literal accepted, in bytes (after escape processing).
pub const MAX_STRING_LEN: usize = 4096;
/// Longest numeric literal accepted, in bytes.
const MAX_NUMBER_LEN: usize = 64;

/// A script type as it appears in prototypes and constant declarations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum NssType {
    /// `void` (return type only).
    Void,
    /// `int`.
    Int,
    /// `float`.
    Float,
    /// `string`.
    String,
    /// `object`.
    Object,
    /// `vector`.
    Vector,
    /// `effect` (engine type).
    Effect,
    /// `event` (engine type).
    Event,
    /// `location` (engine type).
    Location,
    /// `talent` (engine type).
    Talent,
    /// `action` (a deferred script action, used by `DelayCommand` and kin).
    Action,
}

impl NssType {
    /// The type for a source keyword, or `None` if `keyword` is not a type.
    #[must_use]
    pub fn from_keyword(keyword: &str) -> Option<Self> {
        Some(match keyword {
            "void" => Self::Void,
            "int" => Self::Int,
            "float" => Self::Float,
            "string" => Self::String,
            "object" => Self::Object,
            "vector" => Self::Vector,
            "effect" => Self::Effect,
            "event" => Self::Event,
            "location" => Self::Location,
            "talent" => Self::Talent,
            "action" => Self::Action,
            _ => return None,
        })
    }

    /// The source keyword for this type.
    #[must_use]
    pub fn keyword(self) -> &'static str {
        match self {
            Self::Void => "void",
            Self::Int => "int",
            Self::Float => "float",
            Self::String => "string",
            Self::Object => "object",
            Self::Vector => "vector",
            Self::Effect => "effect",
            Self::Event => "event",
            Self::Location => "location",
            Self::Talent => "talent",
            Self::Action => "action",
        }
    }
}

impl fmt::Display for NssType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.keyword())
    }
}

/// Error from [`NssType::from_str`]: the text is not a type keyword.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("not an NWScript type keyword")]
pub struct ParseNssTypeError;

impl FromStr for NssType {
    type Err = ParseNssTypeError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::from_keyword(s).ok_or(ParseNssTypeError)
    }
}

/// The value of a constant.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "lowercase")]
pub enum ConstValue {
    /// An integer literal.
    Int(i32),
    /// A floating-point literal.
    Float(f32),
    /// A string literal.
    Str(String),
    /// A vector literal `[x,y,z]`.
    Vector([f32; 3]),
    /// A reference to another constant (for example `int NO = FALSE;`).
    Ident(String),
}

/// A constant declaration.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Constant {
    /// Constant name (case sensitive).
    pub name: String,
    /// Declared type.
    pub ty: NssType,
    /// Declared value.
    pub value: ConstValue,
}

/// A default argument value of a prototype parameter.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "lowercase")]
pub enum DefaultValue {
    /// An integer literal.
    Int(i32),
    /// A floating-point literal.
    Float(f32),
    /// A string literal.
    Str(String),
    /// A vector literal `[x,y,z]`.
    Vector([f32; 3]),
    /// A reference to a constant (for example `OBJECT_SELF`).
    Ident(String),
}

/// A prototype parameter.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Param {
    /// Declared type.
    pub ty: NssType,
    /// Parameter name.
    pub name: String,
    /// Default value, if the prototype gives one.
    pub default: Option<DefaultValue>,
}

/// An engine-routine prototype. Its [`id`](Routine::id) is its position among
/// the prototypes of the file, starting at zero.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Routine {
    /// Routine id as used by NCS `ACTION` instructions.
    pub id: u16,
    /// Routine name (case sensitive).
    pub name: String,
    /// Return type.
    pub ret: NssType,
    /// Parameters in declaration order.
    pub params: Vec<Param>,
}

impl Routine {
    /// The type signature (return and parameter types, no names).
    #[must_use]
    pub fn signature(&self) -> Signature {
        Signature {
            ret: self.ret,
            params: self.params.iter().map(|p| p.ty).collect(),
        }
    }

    /// Human-readable signature such as `int Name(object, int)`.
    #[must_use]
    pub fn signature_string(&self) -> String {
        let mut out = format!("{} {}(", self.ret, self.name);
        write_type_list(&mut out, self.params.iter().map(|p| p.ty));
        out.push(')');
        out
    }
}

/// A routine's type signature, ignoring names and defaults.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct Signature {
    /// Return type.
    pub ret: NssType,
    /// Parameter types in order.
    pub params: Vec<NssType>,
}

impl fmt::Display for Signature {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut list = String::new();
        write_type_list(&mut list, self.params.iter().copied());
        write!(f, "{} ({list})", self.ret)
    }
}

fn write_type_list(out: &mut String, types: impl Iterator<Item = NssType>) {
    for (i, ty) in types.enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        out.push_str(ty.keyword());
    }
}

/// The parsed declarations of one `nwscript.nss`.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct NssFile {
    /// Constants in declaration order.
    pub constants: Vec<Constant>,
    /// Routines in declaration order (index == id).
    pub routines: Vec<Routine>,
}

/// Errors from [`parse`]. Line numbers are 1-based.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum NssError {
    /// The source is larger than [`MAX_INPUT_BYTES`].
    #[error("nwscript source is {len} bytes, over the {limit} byte limit")]
    InputTooLarge {
        /// Actual size.
        len: usize,
        /// The limit.
        limit: usize,
    },
    /// A byte that cannot start any token.
    #[error("line {line}: unexpected byte 0x{byte:02x}")]
    UnexpectedChar {
        /// Line of the byte.
        line: usize,
        /// The byte.
        byte: u8,
    },
    /// A string literal with no closing quote on its line.
    #[error("line {line}: unterminated string literal")]
    UnterminatedString {
        /// Line where the string starts.
        line: usize,
    },
    /// A string literal longer than [`MAX_STRING_LEN`].
    #[error("line {line}: string literal longer than {MAX_STRING_LEN} bytes")]
    StringTooLong {
        /// Line where the string starts.
        line: usize,
    },
    /// A `/*` comment with no closing `*/`.
    #[error("line {line}: unterminated block comment")]
    UnterminatedComment {
        /// Line where the comment starts.
        line: usize,
    },
    /// An identifier longer than [`MAX_IDENT_LEN`].
    #[error("line {line}: identifier longer than {MAX_IDENT_LEN} bytes")]
    IdentifierTooLong {
        /// Line of the identifier.
        line: usize,
    },
    /// A numeric literal that is malformed or out of range.
    #[error("line {line}: malformed or out-of-range number")]
    BadNumber {
        /// Line of the number.
        line: usize,
    },
    /// A token that does not fit the grammar at this point.
    #[error("line {line}: unexpected {found}, expected {expected}")]
    UnexpectedToken {
        /// Line of the token.
        line: usize,
        /// Kind of token found (never the token text).
        found: &'static str,
        /// What the grammar allows here.
        expected: &'static str,
    },
    /// The input ended in the middle of a declaration.
    #[error("line {line}: unexpected end of input, expected {expected}")]
    UnexpectedEof {
        /// Last line of the input.
        line: usize,
        /// What the grammar allows here.
        expected: &'static str,
    },
    /// A type keyword used where it is not allowed.
    #[error("line {line}: type `{ty}` is not allowed {context}")]
    InvalidType {
        /// Line of the type keyword.
        line: usize,
        /// The offending type.
        ty: NssType,
        /// Where it was used.
        context: &'static str,
    },
    /// Two prototypes with the same name.
    #[error("line {line}: duplicate routine `{name}`")]
    DuplicateRoutine {
        /// Line of the second prototype.
        line: usize,
        /// The routine name.
        name: String,
    },
    /// Two constants with the same name.
    #[error("line {line}: duplicate constant `{name}`")]
    DuplicateConstant {
        /// Line of the second declaration.
        line: usize,
        /// The constant name.
        name: String,
    },
    /// More prototypes than fit in a `u16` id.
    #[error("line {line}: more than {MAX_ROUTINES} routines")]
    TooManyRoutines {
        /// Line of the prototype that exceeds the limit.
        line: usize,
    },
    /// A prototype with more than [`MAX_PARAMS`] parameters.
    #[error("line {line}: routine `{name}` has more than {MAX_PARAMS} parameters")]
    TooManyParams {
        /// Line of the offending parameter.
        line: usize,
        /// The routine name.
        name: String,
    },
}

impl NssError {
    /// The 1-based source line of the error, if it has one.
    #[must_use]
    pub fn line(&self) -> Option<usize> {
        match self {
            Self::InputTooLarge { .. } => None,
            Self::UnexpectedChar { line, .. }
            | Self::UnterminatedString { line }
            | Self::StringTooLong { line }
            | Self::UnterminatedComment { line }
            | Self::IdentifierTooLong { line }
            | Self::BadNumber { line }
            | Self::UnexpectedToken { line, .. }
            | Self::UnexpectedEof { line, .. }
            | Self::InvalidType { line, .. }
            | Self::DuplicateRoutine { line, .. }
            | Self::DuplicateConstant { line, .. }
            | Self::TooManyRoutines { line }
            | Self::TooManyParams { line, .. } => Some(*line),
        }
    }

    /// A short stable name for the error kind (never includes source text).
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Self::InputTooLarge { .. } => "InputTooLarge",
            Self::UnexpectedChar { .. } => "UnexpectedChar",
            Self::UnterminatedString { .. } => "UnterminatedString",
            Self::StringTooLong { .. } => "StringTooLong",
            Self::UnterminatedComment { .. } => "UnterminatedComment",
            Self::IdentifierTooLong { .. } => "IdentifierTooLong",
            Self::BadNumber { .. } => "BadNumber",
            Self::UnexpectedToken { .. } => "UnexpectedToken",
            Self::UnexpectedEof { .. } => "UnexpectedEof",
            Self::InvalidType { .. } => "InvalidType",
            Self::DuplicateRoutine { .. } => "DuplicateRoutine",
            Self::DuplicateConstant { .. } => "DuplicateConstant",
            Self::TooManyRoutines { .. } => "TooManyRoutines",
            Self::TooManyParams { .. } => "TooManyParams",
        }
    }
}

// ---------------------------------------------------------------------------
// Lexer
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Ident(String),
    /// Raw numeric text, including a leading `-` if present.
    Number(String),
    Str(String),
    Punct(u8),
}

impl Tok {
    fn describe(&self) -> &'static str {
        match self {
            Self::Ident(_) => "identifier",
            Self::Number(_) => "number",
            Self::Str(_) => "string literal",
            Self::Punct(b'=') => "`=`",
            Self::Punct(b'(') => "`(`",
            Self::Punct(b')') => "`)`",
            Self::Punct(b',') => "`,`",
            Self::Punct(b';') => "`;`",
            Self::Punct(b'[') => "`[`",
            Self::Punct(b']') => "`]`",
            Self::Punct(_) => "punctuation",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Token {
    tok: Tok,
    line: usize,
}

#[derive(Debug)]
struct Lexer<'a> {
    src: &'a [u8],
    pos: usize,
    line: usize,
    /// Only blanks have been seen since the last newline.
    line_start: bool,
}

impl<'a> Lexer<'a> {
    fn new(src: &'a [u8]) -> Self {
        Self {
            src,
            pos: 0,
            line: 1,
            line_start: true,
        }
    }

    fn peek(&self) -> Option<u8> {
        self.src.get(self.pos).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<u8> {
        self.src.get(self.pos.saturating_add(offset)).copied()
    }

    fn skip_to_eol(&mut self) {
        while let Some(c) = self.peek() {
            if c == b'\n' {
                break;
            }
            self.pos += 1;
        }
    }

    fn skip_block_comment(&mut self) -> Result<(), NssError> {
        let start_line = self.line;
        // Skip the opening `/*`.
        self.pos += 2;
        loop {
            match self.peek() {
                None => return Err(NssError::UnterminatedComment { line: start_line }),
                Some(b'*') if self.peek_at(1) == Some(b'/') => {
                    self.pos += 2;
                    return Ok(());
                }
                Some(b'\n') => {
                    self.line += 1;
                    self.pos += 1;
                }
                Some(_) => self.pos += 1,
            }
        }
    }

    fn lex_string(&mut self) -> Result<Token, NssError> {
        let line = self.line;
        // Skip the opening quote.
        self.pos += 1;
        let mut out = String::new();
        loop {
            let Some(c) = self.peek() else {
                return Err(NssError::UnterminatedString { line });
            };
            self.pos += 1;
            match c {
                b'"' => break,
                b'\n' | b'\r' => return Err(NssError::UnterminatedString { line }),
                b'\\' => {
                    let Some(e) = self.peek() else {
                        return Err(NssError::UnterminatedString { line });
                    };
                    if e == b'\n' || e == b'\r' {
                        return Err(NssError::UnterminatedString { line });
                    }
                    self.pos += 1;
                    match e {
                        b'n' => out.push('\n'),
                        b't' => out.push('\t'),
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        other => {
                            out.push('\\');
                            out.push(char::from(other));
                        }
                    }
                }
                other => out.push(char::from(other)),
            }
            if out.len() > MAX_STRING_LEN {
                return Err(NssError::StringTooLong { line });
            }
        }
        Ok(Token {
            tok: Tok::Str(out),
            line,
        })
    }

    fn lex_ident(&mut self) -> Result<Token, NssError> {
        let line = self.line;
        let mut out = String::new();
        while let Some(c) = self.peek() {
            if c.is_ascii_alphanumeric() || c == b'_' {
                out.push(char::from(c));
                self.pos += 1;
                if out.len() > MAX_IDENT_LEN {
                    return Err(NssError::IdentifierTooLong { line });
                }
            } else {
                break;
            }
        }
        Ok(Token {
            tok: Tok::Ident(out),
            line,
        })
    }

    fn lex_number(&mut self) -> Result<Token, NssError> {
        let line = self.line;
        let mut out = String::new();
        if self.peek() == Some(b'-') {
            out.push('-');
            self.pos += 1;
        }
        let mut prev = 0u8;
        while let Some(c) = self.peek() {
            let body = out.trim_start_matches('-');
            let hex = body.starts_with("0x") || body.starts_with("0X");
            let take = c.is_ascii_alphanumeric()
                || c == b'.'
                || c == b'_'
                || ((c == b'+' || c == b'-') && !hex && (prev == b'e' || prev == b'E'));
            if !take {
                break;
            }
            out.push(char::from(c));
            self.pos += 1;
            prev = c;
            if out.len() > MAX_NUMBER_LEN {
                return Err(NssError::BadNumber { line });
            }
        }
        Ok(Token {
            tok: Tok::Number(out),
            line,
        })
    }

    fn next(&mut self) -> Result<Option<Token>, NssError> {
        loop {
            let Some(c) = self.peek() else {
                return Ok(None);
            };
            match c {
                b'\n' => {
                    self.pos += 1;
                    self.line += 1;
                    self.line_start = true;
                }
                b' ' | b'\t' | b'\r' | 0x0b | 0x0c => self.pos += 1,
                b'#' if self.line_start => self.skip_to_eol(),
                b'/' if self.peek_at(1) == Some(b'/') => self.skip_to_eol(),
                b'/' if self.peek_at(1) == Some(b'*') => {
                    self.line_start = false;
                    self.skip_block_comment()?;
                }
                _ => {
                    self.line_start = false;
                    return self.lex_token(c).map(Some);
                }
            }
        }
    }

    fn lex_token(&mut self, c: u8) -> Result<Token, NssError> {
        let is_digit = |b: Option<u8>| b.is_some_and(|b| b.is_ascii_digit());
        match c {
            b'"' => self.lex_string(),
            b'A'..=b'Z' | b'a'..=b'z' | b'_' => self.lex_ident(),
            b'0'..=b'9' => self.lex_number(),
            b'.' if is_digit(self.peek_at(1)) => self.lex_number(),
            b'-' if is_digit(self.peek_at(1))
                || (self.peek_at(1) == Some(b'.') && is_digit(self.peek_at(2))) =>
            {
                self.lex_number()
            }
            b'=' | b'(' | b')' | b',' | b';' | b'[' | b']' => {
                let line = self.line;
                self.pos += 1;
                Ok(Token {
                    tok: Tok::Punct(c),
                    line,
                })
            }
            other => Err(NssError::UnexpectedChar {
                line: self.line,
                byte: other,
            }),
        }
    }
}

// ---------------------------------------------------------------------------
// Literals
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
enum Num {
    Int(i32),
    Float(f32),
}

impl Num {
    fn as_f32(self) -> f32 {
        match self {
            // Vector components may be written as integers; the conversion is
            // intentionally lossy for huge values.
            Self::Int(i) => i as f32,
            Self::Float(f) => f,
        }
    }
}

fn parse_number(text: &str, line: usize) -> Result<Num, NssError> {
    let bad = || NssError::BadNumber { line };
    let (negative, body) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    if body.is_empty() {
        return Err(bad());
    }
    if let Some(hex) = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) {
        if hex.is_empty() || hex.len() > 8 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(bad());
        }
        let v = u32::from_str_radix(hex, 16).map_err(|_| bad())?;
        let v = i32::from_ne_bytes(v.to_ne_bytes());
        return if negative {
            v.checked_neg().map(Num::Int).ok_or_else(bad)
        } else {
            Ok(Num::Int(v))
        };
    }
    let is_float = body.contains('.')
        || body.contains('e')
        || body.contains('E')
        || body.ends_with('f')
        || body.ends_with('F');
    if is_float {
        let digits = body
            .strip_suffix('f')
            .or_else(|| body.strip_suffix('F'))
            .unwrap_or(body);
        if digits.is_empty()
            || !digits
                .bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'e' | b'E' | b'+' | b'-'))
        {
            return Err(bad());
        }
        let v: f32 = digits.parse().map_err(|_| bad())?;
        if !v.is_finite() {
            return Err(bad());
        }
        return Ok(Num::Float(if negative { -v } else { v }));
    }
    if !body.bytes().all(|b| b.is_ascii_digit()) {
        return Err(bad());
    }
    let v: i64 = body.parse().map_err(|_| bad())?;
    let v = if negative { -v } else { v };
    i32::try_from(v).map(Num::Int).map_err(|_| bad())
}

#[derive(Debug, Clone)]
enum Literal {
    Int(i32),
    Float(f32),
    Str(String),
    Vector([f32; 3]),
    Ident(String),
}

impl From<Literal> for ConstValue {
    fn from(l: Literal) -> Self {
        match l {
            Literal::Int(v) => Self::Int(v),
            Literal::Float(v) => Self::Float(v),
            Literal::Str(v) => Self::Str(v),
            Literal::Vector(v) => Self::Vector(v),
            Literal::Ident(v) => Self::Ident(v),
        }
    }
}

impl From<Literal> for DefaultValue {
    fn from(l: Literal) -> Self {
        match l {
            Literal::Int(v) => Self::Int(v),
            Literal::Float(v) => Self::Float(v),
            Literal::Str(v) => Self::Str(v),
            Literal::Vector(v) => Self::Vector(v),
            Literal::Ident(v) => Self::Ident(v),
        }
    }
}

// ---------------------------------------------------------------------------
// Parser
// ---------------------------------------------------------------------------

#[derive(Debug)]
struct Parser<'a> {
    lexer: Lexer<'a>,
    peeked: Option<Token>,
}

impl<'a> Parser<'a> {
    fn new(src: &'a [u8]) -> Self {
        Self {
            lexer: Lexer::new(src),
            peeked: None,
        }
    }

    fn next(&mut self) -> Result<Option<Token>, NssError> {
        match self.peeked.take() {
            Some(t) => Ok(Some(t)),
            None => self.lexer.next(),
        }
    }

    fn expect(&mut self, expected: &'static str) -> Result<Token, NssError> {
        self.next()?.ok_or(NssError::UnexpectedEof {
            line: self.lexer.line,
            expected,
        })
    }

    fn peek_punct(&mut self) -> Result<Option<u8>, NssError> {
        if self.peeked.is_none() {
            self.peeked = self.lexer.next()?;
        }
        Ok(match &self.peeked {
            Some(Token {
                tok: Tok::Punct(c), ..
            }) => Some(*c),
            _ => None,
        })
    }

    fn expect_punct(&mut self, c: u8, expected: &'static str) -> Result<(), NssError> {
        let t = self.expect(expected)?;
        if t.tok == Tok::Punct(c) {
            Ok(())
        } else {
            Err(unexpected(&t, expected))
        }
    }

    fn expect_ident(&mut self, expected: &'static str) -> Result<(String, usize), NssError> {
        let t = self.expect(expected)?;
        match t.tok {
            Tok::Ident(s) => Ok((s, t.line)),
            _ => Err(unexpected(&t, expected)),
        }
    }

    fn expect_type(&mut self, expected: &'static str) -> Result<(NssType, usize), NssError> {
        let (word, line) = self.expect_ident(expected)?;
        declared_type(&word)
            .map(|ty| (ty, line))
            .ok_or(NssError::UnexpectedToken {
                line,
                found: "identifier",
                expected,
            })
    }

    fn literal(&mut self) -> Result<Literal, NssError> {
        const EXPECTED: &str = "a literal value";
        let t = self.expect(EXPECTED)?;
        match t.tok {
            Tok::Number(text) => Ok(match parse_number(&text, t.line)? {
                Num::Int(v) => Literal::Int(v),
                Num::Float(v) => Literal::Float(v),
            }),
            Tok::Str(s) => Ok(Literal::Str(s)),
            Tok::Ident(s) => Ok(Literal::Ident(s)),
            Tok::Punct(b'[') => {
                let mut v = [0.0f32; 3];
                for (i, slot) in v.iter_mut().enumerate() {
                    if i > 0 {
                        self.expect_punct(b',', "`,`")?;
                    }
                    *slot = self.component()?;
                }
                self.expect_punct(b']', "`]`")?;
                Ok(Literal::Vector(v))
            }
            Tok::Punct(_) => Err(unexpected(&t, EXPECTED)),
        }
    }

    fn component(&mut self) -> Result<f32, NssError> {
        const EXPECTED: &str = "a vector component";
        let t = self.expect(EXPECTED)?;
        match &t.tok {
            Tok::Number(text) => Ok(parse_number(text, t.line)?.as_f32()),
            _ => Err(unexpected(&t, EXPECTED)),
        }
    }
}

/// The type named by a word in a declaration.
///
/// Besides the lowercase keywords, two uppercase spellings are accepted as
/// aliases: `INT` for `int` and `OBJECT_ID` for `object`. The shipped
/// `nwscript.nss` spells the types of one prototype that way, and the engine's
/// own compiler evidently accepts it, so the registry must too.
fn declared_type(word: &str) -> Option<NssType> {
    NssType::from_keyword(word).or(match word {
        "INT" => Some(NssType::Int),
        "OBJECT_ID" => Some(NssType::Object),
        _ => None,
    })
}

fn unexpected(t: &Token, expected: &'static str) -> NssError {
    NssError::UnexpectedToken {
        line: t.line,
        found: t.tok.describe(),
        expected,
    }
}

/// Parse the constants and prototypes of an `nwscript.nss`.
///
/// # Errors
///
/// Returns an [`NssError`] for malformed input, duplicate names or input that
/// exceeds the limits of this module.
pub fn parse(bytes: &[u8]) -> Result<NssFile, NssError> {
    if bytes.len() > MAX_INPUT_BYTES {
        return Err(NssError::InputTooLarge {
            len: bytes.len(),
            limit: MAX_INPUT_BYTES,
        });
    }
    let mut p = Parser::new(bytes);
    let mut file = NssFile::default();
    let mut constant_names: BTreeSet<String> = BTreeSet::new();
    let mut routine_names: BTreeSet<String> = BTreeSet::new();

    while let Some(first) = p.next()? {
        let line = first.line;
        let ty = match &first.tok {
            Tok::Ident(word) => declared_type(word).ok_or(NssError::UnexpectedToken {
                line,
                found: "identifier",
                expected: "a type keyword",
            })?,
            _ => return Err(unexpected(&first, "a type keyword")),
        };
        let (name, name_line) = p.expect_ident("a name")?;
        let op = p.expect("`=` or `(`")?;
        match op.tok {
            Tok::Punct(b'=') => {
                if !matches!(
                    ty,
                    NssType::Int
                        | NssType::Float
                        | NssType::String
                        | NssType::Object
                        | NssType::Vector
                ) {
                    return Err(NssError::InvalidType {
                        line,
                        ty,
                        context: "for a constant",
                    });
                }
                let value = p.literal()?;
                p.expect_punct(b';', "`;`")?;
                if !constant_names.insert(name.clone()) {
                    return Err(NssError::DuplicateConstant {
                        line: name_line,
                        name,
                    });
                }
                file.constants.push(Constant {
                    name,
                    ty,
                    value: value.into(),
                });
            }
            Tok::Punct(b'(') => {
                let params = parse_params(&mut p, &name)?;
                p.expect_punct(b';', "`;`")?;
                if file.routines.len() >= MAX_ROUTINES {
                    return Err(NssError::TooManyRoutines { line });
                }
                if !routine_names.insert(name.clone()) {
                    return Err(NssError::DuplicateRoutine {
                        line: name_line,
                        name,
                    });
                }
                let id = u16::try_from(file.routines.len())
                    .map_err(|_| NssError::TooManyRoutines { line })?;
                file.routines.push(Routine {
                    id,
                    name,
                    ret: ty,
                    params,
                });
            }
            _ => return Err(unexpected(&op, "`=` or `(`")),
        }
    }
    Ok(file)
}

/// Parse a parameter list; the opening `(` has been consumed, the closing `)`
/// is consumed here.
fn parse_params(p: &mut Parser<'_>, routine: &str) -> Result<Vec<Param>, NssError> {
    let mut params = Vec::new();
    if p.peek_punct()? == Some(b')') {
        p.next()?;
        return Ok(params);
    }
    loop {
        let (ty, ty_line) = p.expect_type("a parameter type")?;
        if ty == NssType::Void {
            return Err(NssError::InvalidType {
                line: ty_line,
                ty,
                context: "for a parameter",
            });
        }
        let (name, _) = p.expect_ident("a parameter name")?;
        let default = if p.peek_punct()? == Some(b'=') {
            p.next()?;
            Some(DefaultValue::from(p.literal()?))
        } else {
            None
        };
        if params.len() >= MAX_PARAMS {
            return Err(NssError::TooManyParams {
                line: ty_line,
                name: routine.to_owned(),
            });
        }
        params.push(Param { ty, name, default });
        let sep = p.expect("`,` or `)`")?;
        match sep.tok {
            Tok::Punct(b',') => {}
            Tok::Punct(b')') => break,
            _ => return Err(unexpected(&sep, "`,` or `)`")),
        }
    }
    Ok(params)
}

#[cfg(test)]
mod tests;
