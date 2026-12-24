// SPDX-License-Identifier: GPL-3.0-or-later

//! Windows-1252 text handling.
//!
//! KotOR stores all strings (2DA cells, GFF labels, `CExoString`, `CResRef`
//! and the substrings of `CExoLocString`) as single-byte text. For the English
//! release the code page is Windows-1252.
//!
//! We use a small built-in table instead of a dependency. The mapping is a
//! **bijection between all 256 byte values and 256 Unicode scalar values**:
//! the five bytes that Windows-1252 leaves undefined (`0x81`, `0x8D`, `0x8F`,
//! `0x90`, `0x9D`) map to the C1 control characters with the same numeric
//! value, exactly as the WHATWG `windows-1252` decoder does. This makes
//! `encode(decode(bytes)) == bytes` for every byte string, which is what the
//! readers and writers rely on for byte-preserving round trips.
//!
//! The same table is applied to substrings of other languages. For those the
//! decoded text is not linguistically meaningful (for example Cyrillic or CJK
//! text is stored in other code pages) but the bytes are still preserved
//! exactly.

/// The 32 code points for bytes `0x80..=0x9F`.
const HIGH_TABLE: [char; 32] = [
    '\u{20AC}', '\u{0081}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{02C6}', '\u{2030}', '\u{0160}', '\u{2039}', '\u{0152}', '\u{008D}', '\u{017D}', '\u{008F}',
    '\u{0090}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}',
    '\u{02DC}', '\u{2122}', '\u{0161}', '\u{203A}', '\u{0153}', '\u{009D}', '\u{017E}', '\u{0178}',
];

/// Decode one byte.
#[must_use]
pub fn decode_byte(byte: u8) -> char {
    match byte {
        0x80..=0x9F => HIGH_TABLE[usize::from(byte - 0x80)],
        _ => char::from(byte),
    }
}

/// Decode a byte string. Never fails; every byte maps to one `char`.
#[must_use]
pub fn decode(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| decode_byte(b)).collect()
}

/// Encode one character, or `None` if it has no single-byte representation.
#[must_use]
pub fn encode_char(c: char) -> Option<u8> {
    let code = u32::from(c);
    match code {
        0x00..=0x7F | 0xA0..=0xFF => u8::try_from(code).ok(),
        _ => HIGH_TABLE
            .iter()
            .position(|&h| h == c)
            .and_then(|i| u8::try_from(0x80 + i).ok()),
    }
}

/// Encode a string. Returns the first unencodable character on failure.
///
/// # Errors
///
/// Returns the offending character if the string contains a character that
/// has no Windows-1252 byte.
pub fn encode(text: &str) -> Result<Vec<u8>, char> {
    text.chars().map(|c| encode_char(c).ok_or(c)).collect()
}

/// ASCII-lowercase a string. Characters outside ASCII are left alone, which
/// keeps the operation independent of any locale.
#[must_use]
pub fn ascii_lowercase(text: &str) -> String {
    text.to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_bytes_round_trip() {
        let all: Vec<u8> = (0..=255).collect();
        let text = decode(&all);
        assert_eq!(text.chars().count(), 256);
        assert_eq!(encode(&text), Ok(all));
    }

    #[test]
    fn known_points() {
        assert_eq!(decode_byte(0x80), '€');
        assert_eq!(decode_byte(0x92), '\u{2019}');
        assert_eq!(decode_byte(0xE9), 'é');
        assert_eq!(decode_byte(0x81), '\u{81}');
        assert_eq!(encode_char('€'), Some(0x80));
    }

    #[test]
    fn unencodable_is_reported() {
        assert_eq!(encode("a\u{4E2D}"), Err('\u{4E2D}'));
        // C1 controls that cp1252 gives a different meaning to are not encodable.
        assert_eq!(encode_char('\u{0080}'), None);
        assert_eq!(encode_char('\u{0082}'), None);
    }
}
