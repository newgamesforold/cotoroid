// SPDX-License-Identifier: GPL-3.0-or-later

//! A tolerant TSLPatcher-style INI parser.
//!
//! * `[Section]` headers, `key=value` lines, `;` comment lines;
//! * lookups are case-insensitive, the original spelling is kept;
//! * a repeated key keeps the last value (at the position of the first);
//! * a repeated section header continues the first section of that name;
//! * bytes are decoded as Windows-1252; CRLF and LF both work;
//! * parsing never fails and never panics (untrusted input).

/// Windows-1252 code points for bytes 0x80..=0x9F (undefined bytes map to the
/// C1 control character of the same value).
const CP1252_HIGH: [char; 32] = [
    '\u{20AC}', '\u{0081}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{02C6}', '\u{2030}', '\u{0160}', '\u{2039}', '\u{0152}', '\u{008D}', '\u{017D}', '\u{008F}',
    '\u{0090}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}',
    '\u{02DC}', '\u{2122}', '\u{0161}', '\u{203A}', '\u{0153}', '\u{009D}', '\u{017E}', '\u{0178}',
];

/// Decodes Windows-1252 bytes to a string.
#[must_use]
pub fn decode_cp1252(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|&b| match b {
            0x80..=0x9F => CP1252_HIGH[usize::from(b - 0x80)],
            _ => char::from(b),
        })
        .collect()
}

/// One `[Section]` with its keys in file order.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Section {
    /// The section name in its original spelling (empty for keys before any header).
    pub name: String,
    entries: Vec<(String, String)>,
}

impl Section {
    /// The `(key, value)` pairs in file order, original spelling.
    #[must_use]
    pub fn entries(&self) -> &[(String, String)] {
        &self.entries
    }

    /// The value of `key` (case-insensitive).
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v.as_str())
    }

    fn set(&mut self, key: &str, value: &str) {
        if let Some(entry) = self
            .entries
            .iter_mut()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
        {
            entry.1 = value.to_owned();
        } else {
            self.entries.push((key.to_owned(), value.to_owned()));
        }
    }
}

/// A parsed INI file: sections in file order.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Ini {
    sections: Vec<Section>,
}

impl Ini {
    /// Parses raw bytes (Windows-1252; a UTF-8 byte-order mark is skipped).
    #[must_use]
    pub fn parse_bytes(bytes: &[u8]) -> Self {
        let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
        Self::parse_str(&decode_cp1252(bytes))
    }

    /// Parses text.
    #[must_use]
    pub fn parse_str(text: &str) -> Self {
        let mut ini = Self::default();
        let mut current: Option<usize> = None;
        for raw in text.split('\n') {
            let line = raw.trim();
            if line.is_empty() || line.starts_with(';') {
                continue;
            }
            if let Some(rest) = line.strip_prefix('[') {
                let name = rest.rfind(']').map_or(rest, |end| &rest[..end]).trim();
                let index = match ini
                    .sections
                    .iter()
                    .position(|s| s.name.eq_ignore_ascii_case(name))
                {
                    Some(i) => i,
                    None => {
                        ini.sections.push(Section {
                            name: name.to_owned(),
                            entries: Vec::new(),
                        });
                        ini.sections.len() - 1
                    }
                };
                current = Some(index);
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let key = key.trim();
            if key.is_empty() {
                continue;
            }
            let index = match current {
                Some(i) => i,
                None => {
                    // Keys before any header live in an unnamed first section.
                    if let Some(i) = ini.sections.iter().position(|s| s.name.is_empty()) {
                        i
                    } else {
                        ini.sections.insert(0, Section::default());
                        0
                    }
                }
            };
            current = Some(index);
            ini.sections[index].set(key, value.trim());
        }
        ini
    }

    /// Parses a `changes.ini` the way HoloPatcher's `ConfigParser` reads it
    /// (PyKotor `tslpatcher/reader.py`, `inline_comment_prefixes=(";", "#")`):
    ///
    /// * UTF-8 when the bytes are valid UTF-8, else Windows-1252 (PyKotor
    ///   guesses the encoding with `charset_normalizer`; this is the
    ///   deterministic approximation);
    /// * lines whose first non-blank character is `;` or `#` are comments;
    /// * a `;` or `#` preceded by whitespace starts an inline comment, which
    ///   is cut off (so `Text=a ;b` is `a`, while `Text=a;b` is `a;b`).
    ///
    /// Never panics.
    #[must_use]
    pub fn parse_patcher_bytes(bytes: &[u8]) -> Self {
        let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
        let text = match std::str::from_utf8(bytes) {
            Ok(text) => text.to_owned(),
            Err(_) => decode_cp1252(bytes),
        };
        Self::parse_patcher_str(&text)
    }

    /// [`Ini::parse_patcher_bytes`] on text.
    #[must_use]
    pub fn parse_patcher_str(text: &str) -> Self {
        let mut cleaned = String::with_capacity(text.len());
        for raw in text.split('\n') {
            let line = raw.trim();
            if line.starts_with(';') || line.starts_with('#') {
                continue;
            }
            cleaned.push_str(strip_inline_comment(line));
            cleaned.push('\n');
        }
        Self::parse_str(&cleaned)
    }

    /// The sections in file order.
    #[must_use]
    pub fn sections(&self) -> &[Section] {
        &self.sections
    }

    /// The section named `name` (case-insensitive).
    #[must_use]
    pub fn section(&self, name: &str) -> Option<&Section> {
        self.sections
            .iter()
            .find(|s| s.name.eq_ignore_ascii_case(name))
    }

    /// A value by section and key (both case-insensitive).
    #[must_use]
    pub fn get(&self, section: &str, key: &str) -> Option<&str> {
        self.section(section)?.get(key)
    }
}

/// Cuts a line at the first `;` or `#` that follows whitespace.
fn strip_inline_comment(line: &str) -> &str {
    let mut prev_space = false;
    for (i, c) in line.char_indices() {
        if (c == ';' || c == '#') && prev_space {
            return line[..i].trim_end();
        }
        prev_space = c.is_whitespace();
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn patcher_dialect_strips_hash_lines_and_inline_comments() {
        let ini = Ini::parse_patcher_str(
            "# top\n[S] ; header comment\nA=1 ; note\nB=x;y\nC=item #3\nD=a\t# tab\n  # indented\n",
        );
        assert_eq!(ini.get("S", "A"), Some("1"));
        assert_eq!(ini.get("S", "B"), Some("x;y"));
        assert_eq!(ini.get("S", "C"), Some("item"));
        assert_eq!(ini.get("S", "D"), Some("a"));
        assert_eq!(ini.sections().len(), 1);
    }

    #[test]
    fn patcher_dialect_prefers_utf8() {
        let ini = Ini::parse_patcher_bytes("[S]\nT=caf\u{e9}\n".as_bytes());
        assert_eq!(ini.get("S", "T"), Some("caf\u{e9}"));
        let ini = Ini::parse_patcher_bytes(b"[S]\nT=caf\xE9\n");
        assert_eq!(ini.get("S", "T"), Some("caf\u{e9}"));
    }

    #[test]
    fn sections_keys_comments_and_case() {
        let ini = Ini::parse_str(
            "; comment\r\n[Settings]\r\nWindowCaption = My Mod \r\n;x=1\r\nfoo\r\n[Other]\nA=1\nb=2\n",
        );
        assert_eq!(ini.sections().len(), 2);
        assert_eq!(ini.sections()[0].name, "Settings");
        assert_eq!(ini.get("settings", "windowcaption"), Some("My Mod"));
        assert_eq!(ini.get("OTHER", "B"), Some("2"));
        let keys: Vec<_> = ini.sections()[1]
            .entries()
            .iter()
            .map(|(k, _)| k.as_str())
            .collect();
        assert_eq!(keys, ["A", "b"]);
        assert_eq!(ini.get("Settings", "x"), None);
    }

    #[test]
    fn duplicate_keys_keep_the_last_value_in_first_position() {
        let ini = Ini::parse_str("[S]\nA=1\nB=2\na=3\n[s]\nC=4\n");
        assert_eq!(ini.sections().len(), 1);
        let s = &ini.sections()[0];
        assert_eq!(s.entries()[0], ("A".to_owned(), "3".to_owned()));
        assert_eq!(s.get("c"), Some("4"));
    }

    #[test]
    fn keys_before_any_section_go_to_an_unnamed_section() {
        let ini = Ini::parse_str("a=1\n[S]\nb=2\n");
        assert_eq!(ini.sections()[0].name, "");
        assert_eq!(ini.get("", "a"), Some("1"));
        assert_eq!(ini.get("S", "b"), Some("2"));
    }

    #[test]
    fn values_may_contain_equals_and_semicolons() {
        let ini = Ini::parse_str("[S]\nDescription=a=b; c\n");
        assert_eq!(ini.get("S", "description"), Some("a=b; c"));
    }

    #[test]
    fn windows_1252_and_bom() {
        let ini = Ini::parse_bytes(b"\xEF\xBB\xBF[S]\nName=caf\xE9 \x93q\x94 \x80\n");
        assert_eq!(
            ini.get("S", "Name"),
            Some("caf\u{e9} \u{201c}q\u{201d} \u{20ac}")
        );
    }

    #[test]
    fn unterminated_header_is_tolerated() {
        let ini = Ini::parse_str("[Broken\nk=v\n");
        assert_eq!(ini.get("Broken", "k"), Some("v"));
    }

    proptest! {
        #[test]
        fn arbitrary_bytes_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..2048)) {
            let ini = Ini::parse_bytes(&bytes);
            for s in ini.sections() {
                for (k, _) in s.entries() {
                    prop_assert!(s.get(k).is_some());
                }
            }
        }

        #[test]
        fn arbitrary_text_never_panics(text in "\\PC{0,512}") {
            let _ = Ini::parse_str(&text);
            let _ = Ini::parse_patcher_str(&text);
        }

        #[test]
        fn patcher_dialect_never_panics(bytes in proptest::collection::vec(any::<u8>(), 0..2048)) {
            let _ = Ini::parse_patcher_bytes(&bytes);
        }
    }
}
