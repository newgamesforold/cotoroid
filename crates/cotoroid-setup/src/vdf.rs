// SPDX-License-Identifier: GPL-3.0-or-later
//! Valve KeyValues text, as in `libraryfolders.vdf` and `appmanifest_*.acf`.
//!
//! `"key" "value"` pairs and `"key" { ... }` blocks, `//` comments, the escapes
//! `\\`, `\"`, `\n` and `\t` (any other backslash is kept as written, as older
//! Steam files hold unescaped Windows paths). Never panics; nesting is limited.

use thiserror::Error;

/// Deepest nesting accepted.
pub const MAX_DEPTH: usize = 64;

/// A value: a string or a block of pairs in file order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    /// A text value.
    Str(String),
    /// A `{ ... }` block; keys may repeat.
    Object(Vec<(String, Value)>),
}

impl Value {
    /// The text, if this is a string.
    #[must_use]
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(s) => Some(s),
            Self::Object(_) => None,
        }
    }

    /// The pairs, if this is a block.
    #[must_use]
    pub fn entries(&self) -> &[(String, Value)] {
        match self {
            Self::Object(v) => v,
            Self::Str(_) => &[],
        }
    }

    /// The first child with this key, ignoring case.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.entries()
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v)
    }

    /// The text of the first child with this key.
    #[must_use]
    pub fn get_str(&self, key: &str) -> Option<&str> {
        self.get(key).and_then(Self::as_str)
    }
}

/// A malformed document.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum VdfError {
    /// The text ended inside a string or block, or after a key.
    #[error("unexpected end of text")]
    UnexpectedEof,
    /// A `}` with no open block, or a `{` where a key was expected.
    #[error("unexpected brace at byte {0}")]
    UnexpectedBrace(usize),
    /// Blocks nested deeper than [`MAX_DEPTH`].
    #[error("blocks nested too deeply")]
    TooDeep,
}

#[derive(Debug, PartialEq, Eq)]
enum Token {
    Str(String),
    Open(usize),
    Close(usize),
}

struct Lexer<'a> {
    chars: std::iter::Peekable<std::str::CharIndices<'a>>,
}

impl Lexer<'_> {
    fn next_token(&mut self) -> Result<Option<Token>, VdfError> {
        loop {
            let Some(&(i, c)) = self.chars.peek() else {
                return Ok(None);
            };
            match c {
                c if c.is_whitespace() || c == '\u{feff}' => {
                    self.chars.next();
                }
                '/' => {
                    self.chars.next();
                    if matches!(self.chars.peek(), Some(&(_, '/'))) {
                        for (_, c) in self.chars.by_ref() {
                            if c == '\n' {
                                break;
                            }
                        }
                    } else {
                        // A lone slash starts a bare word.
                        return Ok(Some(Token::Str(self.bare('/'))));
                    }
                }
                '{' => {
                    self.chars.next();
                    return Ok(Some(Token::Open(i)));
                }
                '}' => {
                    self.chars.next();
                    return Ok(Some(Token::Close(i)));
                }
                '"' => {
                    self.chars.next();
                    return self.quoted().map(|s| Some(Token::Str(s)));
                }
                c => {
                    self.chars.next();
                    return Ok(Some(Token::Str(self.bare(c))));
                }
            }
        }
    }

    fn bare(&mut self, first: char) -> String {
        let mut out = String::from(first);
        while let Some(&(_, c)) = self.chars.peek() {
            if c.is_whitespace() || matches!(c, '{' | '}' | '"') {
                break;
            }
            out.push(c);
            self.chars.next();
        }
        out
    }

    fn quoted(&mut self) -> Result<String, VdfError> {
        let mut out = String::new();
        loop {
            let Some((_, c)) = self.chars.next() else {
                return Err(VdfError::UnexpectedEof);
            };
            match c {
                '"' => return Ok(out),
                '\\' => match self.chars.peek().map(|&(_, n)| n) {
                    Some('\\') => {
                        out.push('\\');
                        self.chars.next();
                    }
                    Some('"') => {
                        out.push('"');
                        self.chars.next();
                    }
                    Some('n') => {
                        out.push('\n');
                        self.chars.next();
                    }
                    Some('t') => {
                        out.push('\t');
                        self.chars.next();
                    }
                    _ => out.push('\\'),
                },
                c => out.push(c),
            }
        }
    }
}

/// Parses a document. The result is a [`Value::Object`] of the top-level pairs.
///
/// # Errors
///
/// [`VdfError`] for an unterminated string or block, a stray brace, or nesting
/// deeper than [`MAX_DEPTH`].
pub fn parse(text: &str) -> Result<Value, VdfError> {
    let mut lexer = Lexer {
        chars: text.char_indices().peekable(),
    };
    parse_block(&mut lexer, 0, true).map(Value::Object)
}

fn parse_block(
    lexer: &mut Lexer<'_>,
    depth: usize,
    top: bool,
) -> Result<Vec<(String, Value)>, VdfError> {
    if depth > MAX_DEPTH {
        return Err(VdfError::TooDeep);
    }
    let mut pairs = Vec::new();
    loop {
        let key = match lexer.next_token()? {
            None if top => return Ok(pairs),
            None => return Err(VdfError::UnexpectedEof),
            Some(Token::Close(_)) if !top => return Ok(pairs),
            Some(Token::Close(at) | Token::Open(at)) => return Err(VdfError::UnexpectedBrace(at)),
            Some(Token::Str(k)) => k,
        };
        let value = match lexer.next_token()? {
            None => return Err(VdfError::UnexpectedEof),
            Some(Token::Str(v)) => Value::Str(v),
            Some(Token::Open(_)) => Value::Object(parse_block(lexer, depth + 1, false)?),
            Some(Token::Close(at)) => return Err(VdfError::UnexpectedBrace(at)),
        };
        pairs.push((key, value));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn parses_nested_blocks_comments_and_escapes() {
        let text = r#"
            // a comment
            "libraryfolders"
            {
                "0" { "path" "C:\\Program Files (x86)\\Steam" "label" "" }
                "1" { "path" "D:\\Lib \"x\"" } // trailing
            }
        "#;
        let v = parse(text).unwrap();
        let lf = v.get("libraryfolders").unwrap();
        assert_eq!(
            lf.get("0").unwrap().get_str("path"),
            Some(r"C:\Program Files (x86)\Steam")
        );
        assert_eq!(lf.get("1").unwrap().get_str("path"), Some(r#"D:\Lib "x""#));
        assert_eq!(lf.entries().len(), 2);
    }

    #[test]
    fn unknown_escape_keeps_backslash_and_keys_are_case_insensitive() {
        let v = parse(r#""AppState" { "InstallDir" "C:\games" }"#).unwrap();
        assert_eq!(
            v.get("appstate").unwrap().get_str("installdir"),
            Some(r"C:\games")
        );
    }

    #[test]
    fn malformed_text_is_an_error() {
        assert_eq!(parse("\"a\" {"), Err(VdfError::UnexpectedEof));
        assert_eq!(parse("\"a"), Err(VdfError::UnexpectedEof));
        assert_eq!(parse("}"), Err(VdfError::UnexpectedBrace(0)));
        assert_eq!(parse("\"a\""), Err(VdfError::UnexpectedEof));
        let deep = "\"a\" {".repeat(200);
        assert_eq!(parse(&deep), Err(VdfError::TooDeep));
    }

    proptest! {
        #[test]
        fn never_panics(text in "\\PC{0,300}") {
            let _ = parse(&text);
        }

        #[test]
        fn never_panics_on_structural_noise(text in "[\"{}/\\\\a \n]{0,200}") {
            let _ = parse(&text);
        }
    }
}
