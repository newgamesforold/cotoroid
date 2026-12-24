// SPDX-License-Identifier: GPL-3.0-or-later

//! The 16-byte resource reference used by KEY, ERF and RIM key tables.
//!
//! A resref names a resource inside an archive (or a loose file stem). On
//! disk it is a fixed 16-byte field, NUL-padded, with **no terminator when
//! the name is exactly 16 bytes long** (xoreos `KEYFile::readResList`,
//! reone `kMaxResRefLength`, KotOR.js `readChars(16)`).
//!
//! [`ResRef16`] is the value type for such names:
//!
//! * at most [`MAX_RESREF_LEN`] bytes, no NUL byte inside;
//! * **ASCII-lowercased** at construction (`A`-`Z` only; bytes >= 0x80 are
//!   untouched, so the fold is independent of any locale);
//! * [`ResRef16::from_raw`] takes the bytes before the first NUL of a
//!   16-byte slot, which is what every reference does;
//! * `Copy`, `Ord` and `Hash` are derived over the zero-padded bytes, so the
//!   order is the byte-lexicographic order of the names.
//!
//! No character-set validation is applied: any byte except NUL is accepted,
//! because archives carry names we do not control. Non-ASCII bytes are shown
//! through the Windows-1252 table of [`crate::text`].

use std::fmt;

use crate::text;

/// Longest resref, in bytes.
pub const MAX_RESREF_LEN: usize = 16;

/// Why a name is not a valid resref.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ResRefError {
    /// The name is longer than [`MAX_RESREF_LEN`] bytes.
    #[error("resref is {0} bytes long; the maximum is {MAX_RESREF_LEN}")]
    TooLong(usize),
    /// The name contains a NUL byte.
    #[error("resref contains a NUL byte")]
    ContainsNul,
    /// The name has a character with no Windows-1252 byte.
    #[error("resref contains the character {0:?}, which has no single-byte encoding")]
    Unencodable(char),
}

/// A resource reference: at most 16 bytes, ASCII-lowercase.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct ResRef16 {
    bytes: [u8; MAX_RESREF_LEN],
}

impl ResRef16 {
    /// The empty resref.
    pub const EMPTY: Self = Self {
        bytes: [0; MAX_RESREF_LEN],
    };

    /// Read a 16-byte on-disk slot: the bytes before the first NUL, lowercased.
    /// Bytes after the first NUL are ignored.
    #[must_use]
    pub fn from_raw(raw: &[u8; MAX_RESREF_LEN]) -> Self {
        let mut bytes = [0u8; MAX_RESREF_LEN];
        for (dst, &src) in bytes.iter_mut().zip(raw.iter()) {
            if src == 0 {
                break;
            }
            *dst = src.to_ascii_lowercase();
        }
        Self { bytes }
    }

    /// Build from raw bytes (no NUL allowed), lowercasing them.
    ///
    /// # Errors
    ///
    /// [`ResRefError::TooLong`] above 16 bytes, [`ResRefError::ContainsNul`]
    /// if a byte is zero.
    pub fn from_bytes(name: &[u8]) -> Result<Self, ResRefError> {
        if name.len() > MAX_RESREF_LEN {
            return Err(ResRefError::TooLong(name.len()));
        }
        if name.contains(&0) {
            return Err(ResRefError::ContainsNul);
        }
        let mut bytes = [0u8; MAX_RESREF_LEN];
        for (dst, &src) in bytes.iter_mut().zip(name.iter()) {
            *dst = src.to_ascii_lowercase();
        }
        Ok(Self { bytes })
    }

    /// Build from text, encoded as Windows-1252 and lowercased.
    ///
    /// # Errors
    ///
    /// As [`ResRef16::from_bytes`], plus [`ResRefError::Unencodable`].
    pub fn new(name: &str) -> Result<Self, ResRefError> {
        let encoded = text::encode(name).map_err(ResRefError::Unencodable)?;
        Self::from_bytes(&encoded)
    }

    /// The name's bytes, without padding.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        let end = self
            .bytes
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(MAX_RESREF_LEN);
        &self.bytes[..end]
    }

    /// The 16-byte on-disk slot (NUL-padded).
    #[must_use]
    pub fn to_raw(&self) -> [u8; MAX_RESREF_LEN] {
        self.bytes
    }

    /// Length in bytes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.as_bytes().len()
    }

    /// True for the empty resref.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.bytes[0] == 0
    }

    /// The name decoded through the Windows-1252 table. Pure ASCII names
    /// (every name seen in practice) come back unchanged.
    #[must_use]
    pub fn to_text(&self) -> String {
        text::decode(self.as_bytes())
    }
}

impl fmt::Display for ResRef16 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_text())
    }
}

impl fmt::Debug for ResRef16 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ResRef16({:?})", self.to_text())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lowercases_ascii_only() {
        let r = ResRef16::new("N_Darth\u{c9}").unwrap();
        // 0xC9 is not touched by the ASCII fold.
        assert_eq!(r.as_bytes(), b"n_darth\xc9");
    }

    #[test]
    fn exactly_sixteen_bytes_has_no_terminator() {
        let r = ResRef16::from_bytes(b"ABCDEFGHIJKLMNOP").unwrap();
        assert_eq!(r.len(), 16);
        assert_eq!(&r.to_raw(), b"abcdefghijklmnop");
        assert_eq!(ResRef16::from_raw(&r.to_raw()), r);
    }

    #[test]
    fn too_long_and_nul_are_rejected() {
        assert_eq!(
            ResRef16::from_bytes(b"abcdefghijklmnopq"),
            Err(ResRefError::TooLong(17))
        );
        assert_eq!(
            ResRef16::from_bytes(b"ab\0c"),
            Err(ResRefError::ContainsNul)
        );
        assert_eq!(
            ResRef16::new("a\u{4e2d}"),
            Err(ResRefError::Unencodable('\u{4e2d}'))
        );
    }

    #[test]
    fn raw_slot_stops_at_first_nul() {
        let mut raw = [0u8; 16];
        raw[..3].copy_from_slice(b"AbC");
        raw[5] = b'x'; // junk after the NUL padding is dropped
        let r = ResRef16::from_raw(&raw);
        assert_eq!(r.as_bytes(), b"abc");
        assert_eq!(r.to_text(), "abc");
        assert!(!r.is_empty());
        assert!(ResRef16::from_raw(&[0; 16]).is_empty());
        assert_eq!(ResRef16::EMPTY, ResRef16::default());
    }

    #[test]
    fn order_is_bytewise_on_the_name() {
        let a = ResRef16::new("a").unwrap();
        let ab = ResRef16::new("ab").unwrap();
        let b = ResRef16::new("b").unwrap();
        assert!(a < ab && ab < b);
    }
}
