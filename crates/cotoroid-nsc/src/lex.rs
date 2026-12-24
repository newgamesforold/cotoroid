// SPDX-License-Identifier: GPL-3.0-or-later
//
// The token set and the literal rules follow PyKotor's NSS lexer:
//   PyKotor `Libraries/PyKotor/src/pykotor/resource/formats/ncs/compiler/lexer.py`
//   (commit a1710587029c94d63d99897280b25eef4edee42f, LGPL-3.0-or-later;
//   Copyright the PyKotor contributors),
// with KotOR.js `src/nwscript/compiler/NWScriptLexer.ts` (GPL-3.0) as a second opinion.
// Comment skipping, Latin-1 string reading and number parsing are adapted from the private
// lexer of `crates/cotoroid-ncs/src/nss.rs` (same repository).
//! Lexer. Turns a [`Unit`] into [`Token`]s carrying their file and line.
//!
//! * Source bytes are Latin-1; identifier characters are ASCII `[A-Za-z0-9_]`.
//! * Comments (`// ...`, `/* ... */`) are skipped. A string may contain a raw newline
//!   (PyKotor accepts it) and the escapes `\n \r \t \\ \"`; any other `\x` stays as two
//!   characters.
//! * Numbers: decimal ints (above `i32::MAX` up to `u32::MAX` wrap like hex), `0x` hex,
//!   floats `1.0`, `1.0f`, `1f`, `1.`, `.5`, `1e5`. A leading `-` is a separate operator.
//! * `#define NAME value` and `#undef NAME` at the start of a line define object-like
//!   macros, substituted (without further expansion) wherever the name appears as an
//!   identifier afterwards. Any other `#` directive is an error, as in PyKotor.
//! * `OBJECT_SELF`, `OBJECT_INVALID`, `TRUE` and `FALSE` are plain identifiers.

use crate::ast::Type;
use crate::pre::Unit;
use crate::{CompileError, Pos};
use std::collections::BTreeMap;

/// Longest string literal, in bytes.
pub const MAX_STRING_LEN: usize = 65_536;
/// Longest identifier, in bytes.
pub const MAX_IDENT_LEN: usize = 1024;

/// A reserved word that is not a type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keyword {
    Struct,
    If,
    Else,
    While,
    Do,
    For,
    Switch,
    Case,
    Default,
    Break,
    Continue,
    Return,
    Const,
}

/// Punctuators and operators.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Punct {
    LBrace,
    RBrace,
    LParen,
    RParen,
    LBracket,
    RBracket,
    Semi,
    Comma,
    Colon,
    Question,
    Dot,
    Assign,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    EqEq,
    NotEq,
    Lt,
    Gt,
    Le,
    Ge,
    AndAnd,
    OrOr,
    Bang,
    Amp,
    Pipe,
    Caret,
    Tilde,
    Shl,
    Shr,
    UShr,
    PlusPlus,
    MinusMinus,
    PlusAssign,
    MinusAssign,
    StarAssign,
    SlashAssign,
    PercentAssign,
    AmpAssign,
    PipeAssign,
    CaretAssign,
    ShlAssign,
    ShrAssign,
    UShrAssign,
}

/// What a token is.
#[derive(Debug, Clone, PartialEq)]
pub enum TokKind {
    Ident(String),
    Int(i32),
    Float(f32),
    /// A string literal, decoded (see the module docs).
    Str(String),
    /// A built-in type keyword (never [`Type::Struct`]).
    Type(Type),
    Kw(Keyword),
    Punct(Punct),
    /// End of input; always the last token.
    Eof,
}

/// A token with its source position.
#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    pub kind: TokKind,
    pub pos: Pos,
}

fn err(pos: &Pos, msg: impl Into<String>) -> CompileError {
    CompileError::Lex {
        pos: pos.clone(),
        msg: msg.into(),
    }
}

/// Tokenise a preprocessed unit. The result always ends with one [`TokKind::Eof`].
///
/// # Errors
/// [`CompileError::Lex`] for a bad character, number, string, comment or directive.
pub fn lex(unit: &Unit) -> Result<Vec<Token>, CompileError> {
    let mut out = Vec::new();
    let mut defines: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut last = Pos {
        file: String::new(),
        line: 1,
    };
    for seg in &unit.segments {
        let mut lx = Lexer {
            src: &seg.text,
            i: 0,
            line: seg.first_line,
            file: &seg.file,
            line_start: true,
            top: true,
        };
        lx.run(&mut out, &mut defines)?;
        last = Pos {
            file: seg.file.clone(),
            line: lx.line,
        };
    }
    out.push(Token {
        kind: TokKind::Eof,
        pos: last,
    });
    Ok(out)
}

struct Lexer<'a> {
    src: &'a [u8],
    i: usize,
    line: u32,
    file: &'a str,
    line_start: bool,
    /// False when lexing a macro body: no directives, no macro expansion.
    top: bool,
}

impl Lexer<'_> {
    fn pos(&self) -> Pos {
        Pos {
            file: self.file.to_string(),
            line: self.line,
        }
    }

    fn peek(&self) -> Option<u8> {
        self.src.get(self.i).copied()
    }

    fn peek_at(&self, n: usize) -> Option<u8> {
        self.src.get(self.i + n).copied()
    }

    fn run(
        &mut self,
        out: &mut Vec<Token>,
        defines: &mut BTreeMap<String, Vec<u8>>,
    ) -> Result<(), CompileError> {
        while let Some(c) = self.peek() {
            match c {
                b'\n' => {
                    self.i += 1;
                    self.line = self.line.saturating_add(1);
                    self.line_start = true;
                }
                b' ' | b'\t' | b'\r' | 0x0b | 0x0c => self.i += 1,
                b'/' if self.peek_at(1) == Some(b'/') => {
                    while self.peek().is_some_and(|b| b != b'\n') {
                        self.i += 1;
                    }
                }
                b'/' if self.peek_at(1) == Some(b'*') => self.block_comment()?,
                b'#' if self.top && self.line_start => self.directive(defines)?,
                _ => {
                    self.line_start = false;
                    self.token(c, out, defines)?;
                }
            }
        }
        Ok(())
    }

    fn block_comment(&mut self) -> Result<(), CompileError> {
        let start = self.pos();
        self.i += 2;
        loop {
            match self.peek() {
                None => return Err(err(&start, "unterminated block comment")),
                Some(b'*') if self.peek_at(1) == Some(b'/') => {
                    self.i += 2;
                    return Ok(());
                }
                Some(b'\n') => {
                    self.line = self.line.saturating_add(1);
                    self.i += 1;
                }
                Some(_) => self.i += 1,
            }
        }
    }

    fn directive(&mut self, defines: &mut BTreeMap<String, Vec<u8>>) -> Result<(), CompileError> {
        let pos = self.pos();
        self.i += 1; // '#'
        let rest_of_line = |lx: &mut Self| -> Vec<u8> {
            let start = lx.i;
            while lx.peek().is_some_and(|b| b != b'\n') {
                lx.i += 1;
            }
            lx.src[start..lx.i].to_vec()
        };
        let line = rest_of_line(self);
        let line = trim(&line);
        let word_len = line.iter().take_while(|b| b.is_ascii_alphabetic()).count();
        let word = &line[..word_len];
        let args = trim(&line[word_len..]);
        match word {
            b"define" => {
                let name_len = args
                    .iter()
                    .take_while(|b| b.is_ascii_alphanumeric() || **b == b'_')
                    .count();
                let name = &args[..name_len];
                if name.is_empty() || name[0].is_ascii_digit() {
                    return Err(err(&pos, "#define expects a name"));
                }
                if args.get(name_len) == Some(&b'(') {
                    return Err(err(&pos, "function-like #define is not supported"));
                }
                let value = strip_line_comment(&args[name_len..]);
                let name: String = name.iter().map(|b| char::from(*b)).collect();
                defines.insert(name, trim(value).to_vec());
            }
            b"undef" => {
                let name: String = args.iter().map(|b| char::from(*b)).collect();
                defines.remove(name.trim());
            }
            _ => {
                let shown: String = word.iter().map(|b| char::from(*b)).collect();
                return Err(err(
                    &pos,
                    format!("unsupported preprocessor directive `#{shown}`"),
                ));
            }
        }
        Ok(())
    }

    fn token(
        &mut self,
        c: u8,
        out: &mut Vec<Token>,
        defines: &BTreeMap<String, Vec<u8>>,
    ) -> Result<(), CompileError> {
        let pos = self.pos();
        let digit_next = self.peek_at(1).is_some_and(|b| b.is_ascii_digit());
        let kind = match c {
            b'"' => TokKind::Str(self.string()?),
            b'A'..=b'Z' | b'a'..=b'z' | b'_' => {
                let word = self.ident()?;
                if self.top
                    && let Some(body) = defines.get(&word)
                {
                    let mut sub = Lexer {
                        src: body,
                        i: 0,
                        line: self.line,
                        file: self.file,
                        line_start: false,
                        top: false,
                    };
                    let before = out.len();
                    sub.run(out, &mut BTreeMap::new())?;
                    // Macro tokens report the use site.
                    for t in &mut out[before..] {
                        t.pos = pos.clone();
                    }
                    return Ok(());
                }
                keyword_or_ident(word)
            }
            b'0'..=b'9' => self.number(&pos)?,
            b'.' if digit_next => self.number(&pos)?,
            _ => TokKind::Punct(self.punct(&pos)?),
        };
        out.push(Token { kind, pos });
        Ok(())
    }

    fn ident(&mut self) -> Result<String, CompileError> {
        let start = self.i;
        while self
            .peek()
            .is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            self.i += 1;
        }
        if self.i - start > MAX_IDENT_LEN {
            return Err(err(&self.pos(), "identifier too long"));
        }
        Ok(self.src[start..self.i]
            .iter()
            .map(|b| char::from(*b))
            .collect())
    }

    fn string(&mut self) -> Result<String, CompileError> {
        let start = self.pos();
        self.i += 1;
        let mut s = String::new();
        loop {
            let Some(c) = self.peek() else {
                return Err(err(&start, "unterminated string"));
            };
            self.i += 1;
            match c {
                b'"' => return Ok(s),
                b'\\' => {
                    let Some(e) = self.peek() else {
                        return Err(err(&start, "unterminated string"));
                    };
                    self.i += 1;
                    match e {
                        b'n' => s.push('\n'),
                        b'r' => s.push('\r'),
                        b't' => s.push('\t'),
                        b'"' => s.push('"'),
                        b'\\' => s.push('\\'),
                        b'\n' => {
                            self.line = self.line.saturating_add(1);
                            s.push('\\');
                            s.push('\n');
                        }
                        other => {
                            s.push('\\');
                            s.push(char::from(other));
                        }
                    }
                }
                b'\n' => {
                    self.line = self.line.saturating_add(1);
                    s.push('\n');
                }
                other => s.push(char::from(other)),
            }
            if s.len() > MAX_STRING_LEN * 2 {
                return Err(err(&start, "string too long"));
            }
        }
    }

    fn number(&mut self, pos: &Pos) -> Result<TokKind, CompileError> {
        let bad = || err(pos, "malformed number");
        let digits = |lx: &mut Self| {
            let s = lx.i;
            while lx.peek().is_some_and(|b| b.is_ascii_digit()) {
                lx.i += 1;
            }
            lx.i - s
        };
        if self.peek() == Some(b'0') && matches!(self.peek_at(1), Some(b'x' | b'X')) {
            self.i += 2;
            let s = self.i;
            while self.peek().is_some_and(|b| b.is_ascii_hexdigit()) {
                self.i += 1;
            }
            let hex = &self.src[s..self.i];
            if hex.is_empty() || hex.len() > 8 || self.at_ident_char() {
                return Err(bad());
            }
            let text: String = hex.iter().map(|b| char::from(*b)).collect();
            let v = u32::from_str_radix(&text, 16).map_err(|_| bad())?;
            return Ok(TokKind::Int(i32::from_ne_bytes(v.to_ne_bytes())));
        }
        let start = self.i;
        let int_digits = digits(self);
        let mut is_float = false;
        if self.peek() == Some(b'.') {
            is_float = true;
            self.i += 1;
            digits(self);
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            let sign = usize::from(matches!(self.peek_at(1), Some(b'+' | b'-')));
            if self.peek_at(1 + sign).is_some_and(|b| b.is_ascii_digit()) {
                is_float = true;
                self.i += 1 + sign;
                digits(self);
            }
        }
        let text: String = self.src[start..self.i]
            .iter()
            .map(|b| char::from(*b))
            .collect();
        if matches!(self.peek(), Some(b'f' | b'F')) {
            is_float = true;
            self.i += 1;
        }
        if self.at_ident_char() {
            return Err(bad());
        }
        if is_float {
            let v: f32 = text.parse().map_err(|_| bad())?;
            if !v.is_finite() {
                return Err(bad());
            }
            Ok(TokKind::Float(v))
        } else {
            if int_digits == 0 || text.len() > 20 {
                return Err(bad());
            }
            let v: u64 = text.parse().map_err(|_| bad())?;
            let v = u32::try_from(v).map_err(|_| bad())?;
            Ok(TokKind::Int(i32::from_ne_bytes(v.to_ne_bytes())))
        }
    }

    fn at_ident_char(&self) -> bool {
        self.peek()
            .is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_')
    }

    fn punct(&mut self, pos: &Pos) -> Result<Punct, CompileError> {
        use Punct as P;
        let c = self.src[self.i];
        let n1 = self.peek_at(1);
        let n2 = self.peek_at(2);
        let n3 = self.peek_at(3);
        let (p, len) = match (c, n1, n2, n3) {
            (b'>', Some(b'>'), Some(b'>'), Some(b'=')) => (P::UShrAssign, 4),
            (b'>', Some(b'>'), Some(b'>'), _) => (P::UShr, 3),
            (b'>', Some(b'>'), Some(b'='), _) => (P::ShrAssign, 3),
            (b'<', Some(b'<'), Some(b'='), _) => (P::ShlAssign, 3),
            (b'>', Some(b'>'), _, _) => (P::Shr, 2),
            (b'<', Some(b'<'), _, _) => (P::Shl, 2),
            (b'>', Some(b'='), _, _) => (P::Ge, 2),
            (b'<', Some(b'='), _, _) => (P::Le, 2),
            (b'=', Some(b'='), _, _) => (P::EqEq, 2),
            (b'!', Some(b'='), _, _) => (P::NotEq, 2),
            (b'&', Some(b'&'), _, _) => (P::AndAnd, 2),
            (b'|', Some(b'|'), _, _) => (P::OrOr, 2),
            (b'+', Some(b'+'), _, _) => (P::PlusPlus, 2),
            (b'-', Some(b'-'), _, _) => (P::MinusMinus, 2),
            (b'+', Some(b'='), _, _) => (P::PlusAssign, 2),
            (b'-', Some(b'='), _, _) => (P::MinusAssign, 2),
            (b'*', Some(b'='), _, _) => (P::StarAssign, 2),
            (b'/', Some(b'='), _, _) => (P::SlashAssign, 2),
            (b'%', Some(b'='), _, _) => (P::PercentAssign, 2),
            (b'&', Some(b'='), _, _) => (P::AmpAssign, 2),
            (b'|', Some(b'='), _, _) => (P::PipeAssign, 2),
            (b'^', Some(b'='), _, _) => (P::CaretAssign, 2),
            (b'{', ..) => (P::LBrace, 1),
            (b'}', ..) => (P::RBrace, 1),
            (b'(', ..) => (P::LParen, 1),
            (b')', ..) => (P::RParen, 1),
            (b'[', ..) => (P::LBracket, 1),
            (b']', ..) => (P::RBracket, 1),
            (b';', ..) => (P::Semi, 1),
            (b',', ..) => (P::Comma, 1),
            (b':', ..) => (P::Colon, 1),
            (b'?', ..) => (P::Question, 1),
            (b'.', ..) => (P::Dot, 1),
            (b'=', ..) => (P::Assign, 1),
            (b'+', ..) => (P::Plus, 1),
            (b'-', ..) => (P::Minus, 1),
            (b'*', ..) => (P::Star, 1),
            (b'/', ..) => (P::Slash, 1),
            (b'%', ..) => (P::Percent, 1),
            (b'<', ..) => (P::Lt, 1),
            (b'>', ..) => (P::Gt, 1),
            (b'!', ..) => (P::Bang, 1),
            (b'&', ..) => (P::Amp, 1),
            (b'|', ..) => (P::Pipe, 1),
            (b'^', ..) => (P::Caret, 1),
            (b'~', ..) => (P::Tilde, 1),
            (other, ..) => {
                return Err(err(pos, format!("unexpected character 0x{other:02x}")));
            }
        };
        self.i += len;
        Ok(p)
    }
}

fn keyword_or_ident(word: String) -> TokKind {
    let kw = match word.as_str() {
        "int" => return TokKind::Type(Type::Int),
        "float" => return TokKind::Type(Type::Float),
        "string" => return TokKind::Type(Type::String),
        "object" => return TokKind::Type(Type::Object),
        "void" => return TokKind::Type(Type::Void),
        "vector" => return TokKind::Type(Type::Vector),
        "effect" => return TokKind::Type(Type::Effect),
        "event" => return TokKind::Type(Type::Event),
        "location" => return TokKind::Type(Type::Location),
        "talent" => return TokKind::Type(Type::Talent),
        "itemproperty" => return TokKind::Type(Type::ItemProperty),
        "action" => return TokKind::Type(Type::Action),
        "struct" => Keyword::Struct,
        "if" => Keyword::If,
        "else" => Keyword::Else,
        "while" => Keyword::While,
        "do" => Keyword::Do,
        "for" => Keyword::For,
        "switch" => Keyword::Switch,
        "case" => Keyword::Case,
        "default" => Keyword::Default,
        "break" => Keyword::Break,
        "continue" => Keyword::Continue,
        "return" => Keyword::Return,
        "const" => Keyword::Const,
        _ => return TokKind::Ident(word),
    };
    TokKind::Kw(kw)
}

fn trim(s: &[u8]) -> &[u8] {
    let is_ws = |b: &u8| matches!(b, b' ' | b'\t' | b'\r' | 0x0b | 0x0c);
    let start = s.iter().take_while(|b| is_ws(b)).count();
    let end = s.len() - s[start..].iter().rev().take_while(|b| is_ws(b)).count();
    &s[start..end]
}

/// Cut a trailing `//` comment that is not inside a string.
fn strip_line_comment(s: &[u8]) -> &[u8] {
    let mut in_str = false;
    let mut i = 0;
    while i < s.len() {
        match s[i] {
            b'\\' if in_str => i += 1,
            b'"' => in_str = !in_str,
            b'/' if !in_str && s.get(i + 1) == Some(&b'/') => return &s[..i],
            _ => {}
        }
        i += 1;
    }
    s
}
