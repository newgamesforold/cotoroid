// SPDX-License-Identifier: GPL-3.0-or-later

//! Reading a mod's readme as plain text.
//!
//! Readmes are shown, never interpreted (ADR-0054 decision 5). They are
//! untrusted input: the size read is capped, the text may be UTF-8, UTF-16 or
//! Windows-1252, and an `.rtf` file has its control words stripped. Nothing
//! here panics on malformed input.

use std::fs;
use std::io::Read;
use std::path::Path;

/// The most bytes read from a readme.
pub const MAX_README_BYTES: u64 = 512 * 1024;

/// A readme as text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadmeText {
    /// The text, with `\n` line ends.
    pub text: String,
    /// The file was longer than [`MAX_README_BYTES`] and was cut.
    pub truncated: bool,
}

/// Windows-1252 for 0x80..=0x9F (the rest equals Latin-1).
const CP1252_HIGH: [char; 32] = [
    '\u{20AC}', '\u{81}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{02C6}', '\u{2030}', '\u{0160}', '\u{2039}', '\u{0152}', '\u{8D}', '\u{017D}', '\u{8F}',
    '\u{90}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}',
    '\u{02DC}', '\u{2122}', '\u{0161}', '\u{203A}', '\u{0153}', '\u{9D}', '\u{017E}', '\u{0178}',
];

fn cp1252(b: u8) -> char {
    match b {
        0x80..=0x9F => CP1252_HIGH[usize::from(b - 0x80)],
        _ => char::from(b),
    }
}

/// Decodes bytes: a UTF-16 byte-order mark, else UTF-8 (with or without a
/// BOM) when valid, else Windows-1252.
#[must_use]
pub fn decode(bytes: &[u8]) -> String {
    let utf16 = |rest: &[u8], le: bool| -> String {
        let (pairs, _) = rest.as_chunks::<2>();
        let units: Vec<u16> = pairs
            .iter()
            .map(|c| {
                if le {
                    u16::from_le_bytes(*c)
                } else {
                    u16::from_be_bytes(*c)
                }
            })
            .collect();
        String::from_utf16_lossy(&units)
    };
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return utf16(rest, true);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return utf16(rest, false);
    }
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_owned(),
        Err(_) => bytes.iter().map(|&b| cp1252(b)).collect(),
    }
}

/// Groups whose content is not text.
const SKIPPED_DESTINATIONS: [&str; 12] = [
    "fonttbl",
    "colortbl",
    "stylesheet",
    "info",
    "pict",
    "object",
    "header",
    "footer",
    "themedata",
    "colorschememapping",
    "latentstyles",
    "datastore",
];

fn hex_val(c: char) -> Option<u8> {
    c.to_digit(16).and_then(|d| u8::try_from(d).ok())
}

/// Strips RTF control words and groups, leaving the visible text. The
/// result is approximate (tables and lists lose their layout) but readable.
#[must_use]
pub fn strip_rtf(rtf: &str) -> String {
    let chars: Vec<char> = rtf.chars().collect();
    let mut out = String::new();
    // For each open group: whether its text is skipped.
    let mut skip: Vec<bool> = vec![false];
    // How many characters follow a `\uN` (the ANSI fallback to drop).
    let mut uc_skip = 0usize;
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars[i];
        let skipping = skip.last().copied().unwrap_or(false);
        match c {
            '{' => {
                skip.push(skipping);
                i += 1;
            }
            '}' => {
                if skip.len() > 1 {
                    skip.pop();
                }
                i += 1;
            }
            '\\' => {
                i += 1;
                let Some(&n) = chars.get(i) else { break };
                if n.is_ascii_alphabetic() {
                    let start = i;
                    while chars.get(i).is_some_and(char::is_ascii_alphabetic) {
                        i += 1;
                    }
                    let word: String = chars[start..i].iter().collect();
                    let mut sign = 1i64;
                    if chars.get(i) == Some(&'-') {
                        sign = -1;
                        i += 1;
                    }
                    let mut value: Option<i64> = None;
                    while let Some(d) = chars.get(i).and_then(|c| c.to_digit(10)) {
                        value = Some(
                            value
                                .unwrap_or(0)
                                .saturating_mul(10)
                                .saturating_add(i64::from(d))
                                .min(1 << 40),
                        );
                        i += 1;
                    }
                    if chars.get(i) == Some(&' ') {
                        i += 1;
                    }
                    if SKIPPED_DESTINATIONS.contains(&word.as_str())
                        && let Some(top) = skip.last_mut()
                    {
                        *top = true;
                    }
                    if skipping {
                        continue;
                    }
                    match word.as_str() {
                        "par" | "line" | "row" | "sect" | "page" => out.push('\n'),
                        "tab" | "cell" => out.push('\t'),
                        "emdash" => out.push('\u{2014}'),
                        "endash" => out.push('\u{2013}'),
                        "lquote" => out.push('\u{2018}'),
                        "rquote" => out.push('\u{2019}'),
                        "ldblquote" => out.push('\u{201C}'),
                        "rdblquote" => out.push('\u{201D}'),
                        "bullet" => out.push('\u{2022}'),
                        "u" => {
                            if let Some(v) = value {
                                let code = (sign * v).rem_euclid(65536);
                                if let Some(ch) = u32::try_from(code).ok().and_then(char::from_u32)
                                {
                                    out.push(ch);
                                }
                                uc_skip = 1;
                            }
                        }
                        _ => {}
                    }
                } else {
                    i += 1;
                    match n {
                        '\\' | '{' | '}' => {
                            if !skipping {
                                out.push(n);
                            }
                        }
                        '\'' => {
                            let hi = chars.get(i).copied().and_then(hex_val);
                            let lo = chars.get(i + 1).copied().and_then(hex_val);
                            if let (Some(h), Some(l)) = (hi, lo) {
                                i += 2;
                                if uc_skip > 0 {
                                    uc_skip -= 1;
                                } else if !skipping {
                                    out.push(cp1252(h * 16 + l));
                                }
                            }
                        }
                        '*' => {
                            // An ignorable destination: skip the group.
                            if let Some(top) = skip.last_mut() {
                                *top = true;
                            }
                        }
                        '~' if !skipping => out.push('\u{a0}'),
                        _ => {}
                    }
                }
            }
            '\r' | '\n' => i += 1,
            _ => {
                i += 1;
                if uc_skip > 0 {
                    uc_skip -= 1;
                } else if !skipping {
                    out.push(c);
                }
            }
        }
    }
    // A carriage return can also come from an escape (`\'0d`, `\u13`): any
    // that survive become line breaks, so the text never holds a bare one.
    let out = out.replace("\r\n", "\n").replace('\r', "\n");
    let mut cleaned = String::with_capacity(out.len());
    let mut blank = 0usize;
    for line in out.lines() {
        let line = line.trim_end();
        if line.is_empty() {
            blank += 1;
            if blank > 1 {
                continue;
            }
        } else {
            blank = 0;
        }
        cleaned.push_str(line);
        cleaned.push('\n');
    }
    cleaned.trim_matches('\n').to_owned()
}

/// Reads `path` as readme text: at most [`MAX_README_BYTES`], decoded, with
/// `.rtf` (or text that starts with `{\rtf`) stripped and line ends
/// normalised to `\n`.
///
/// # Errors
///
/// I/O errors opening or reading the file.
pub fn read(path: &Path) -> std::io::Result<ReadmeText> {
    let file = fs::File::open(path)?;
    let len = file.metadata().map_or(0, |m| m.len());
    let mut bytes = Vec::new();
    file.take(MAX_README_BYTES).read_to_end(&mut bytes)?;
    let mut text = decode(&bytes);
    let is_rtf = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("rtf"))
        || text.trim_start().starts_with("{\\rtf");
    if is_rtf {
        text = strip_rtf(&text);
    }
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    Ok(ReadmeText {
        text,
        truncated: len > MAX_README_BYTES,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escaped_carriage_returns_become_line_breaks() {
        // `\u13` is followed by one fallback character (`?`), which is skipped.
        let out = strip_rtf(r"{\rtf1 one\'0dtwo\u13 ?three}");
        assert!(!out.contains('\r'), "{out:?}");
        assert_eq!(out.lines().collect::<Vec<_>>(), ["one", "two", "three"]);
    }

    #[test]
    fn utf8_with_bom_utf16_and_cp1252_decode() {
        assert_eq!(decode(b"\xEF\xBB\xBFcaf\xC3\xA9"), "caf\u{e9}");
        assert_eq!(decode(&[0xFF, 0xFE, b'h', 0, b'i', 0]), "hi");
        assert_eq!(decode(&[0xFE, 0xFF, 0, b'h', 0, b'i']), "hi");
        // 0x93 0x94 are curly quotes in cp1252 and invalid UTF-8 here.
        assert_eq!(
            decode(b"\x93hi\x94 caf\xE9"),
            "\u{201C}hi\u{201D} caf\u{e9}"
        );
    }

    #[test]
    fn rtf_loses_its_control_words_and_keeps_the_text() {
        let rtf = r"{\rtf1\ansi\deff0{\fonttbl{\f0 Arial;}}{\colortbl;\red0\green0\blue0;}\f0\fs20 Hello \b world\b0\par Second\tab line \'e9"
            .to_owned()
            + "\\u8212?"
            + r"\par}";
        let text = strip_rtf(&rtf);
        assert_eq!(text, "Hello world\nSecond\tline \u{e9}\u{2014}");
    }

    #[test]
    fn rtf_skips_ignorable_groups_and_keeps_escaped_braces() {
        let rtf = r"{\rtf1{\*\generator Word;}{\info{\title T}}a \{b\} c\\d}";
        assert_eq!(strip_rtf(rtf), r"a {b} c\d");
    }

    #[test]
    fn malformed_rtf_never_panics() {
        for s in [
            "{",
            "}",
            "\\",
            "\\u",
            "\\'",
            "\\'z",
            "{\\*",
            "\\u99999999999999999999 x",
        ] {
            let _ = strip_rtf(s);
        }
    }

    #[test]
    fn a_long_readme_is_cut_and_marked() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("big.txt");
        let cap = usize::try_from(MAX_README_BYTES).unwrap();
        fs::write(&path, vec![b'a'; cap + 10]).unwrap();
        let r = read(&path).unwrap();
        assert!(r.truncated);
        assert_eq!(r.text.len(), cap);
    }

    #[test]
    fn an_rtf_file_and_crlf_text_are_read() {
        let dir = tempfile::tempdir().unwrap();
        let rtf = dir.path().join("a.rtf");
        fs::write(&rtf, r"{\rtf1 One\par Two}").unwrap();
        assert_eq!(read(&rtf).unwrap().text, "One\nTwo");
        let txt = dir.path().join("b.txt");
        fs::write(&txt, b"x\r\ny\rz").unwrap();
        assert_eq!(read(&txt).unwrap().text, "x\ny\nz");
    }

    mod props {
        use super::*;
        use proptest::prelude::*;

        proptest! {
            #[test]
            fn arbitrary_bytes_decode_without_panicking(bytes in proptest::collection::vec(any::<u8>(), 0..512)) {
                let _ = decode(&bytes);
            }

            #[test]
            fn arbitrary_rtf_like_text_never_panics(text in r"[\\{}'a-z0-9 \-*~\n]{0,300}") {
                let out = strip_rtf(&text);
                prop_assert!(!out.contains('\r'));
            }
        }
    }
}
