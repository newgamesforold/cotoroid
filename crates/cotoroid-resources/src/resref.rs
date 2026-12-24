// SPDX-License-Identifier: GPL-3.0-or-later

//! The resource reference: a short, ASCII-lowercased name (`specs/resources.md`
//! rules N1 to N5).
//!
//! A [`ResRef`] built by [`ResRef::new`] is at most 16 bytes. It is normalised with **ASCII-only**
//! lowercase folding (bytes `A` to `Z`; never locale-aware, never Unicode
//! case mapping) at construction, so equality, ordering and hashing are
//! case-insensitive by construction. Names longer than 16 bytes are rejected,
//! never truncated (rule N3). A loose file or a lookup by full file name may be
//! longer, up to [`MAX_LOOSE_NAME_LEN`] bytes ([`ResRef::new_loose`], rule N3
//! as amended by ADR-0007 am. 2): it is kept whole and is never equal to a name
//! of 16 bytes or fewer. No character-set validation is applied beyond
//! "not empty and no NUL byte" (rule N4): archives carry names we do not
//! control.

use std::borrow::Cow;
use std::fmt;

use serde::{Serialize, Serializer};

/// Maximum resref length in bytes (rule N1).
pub const MAX_RESREF_LEN: usize = 16;

/// Maximum length in bytes of a loose file stem or a looked-up full name
/// (rule N3 as amended: names longer than 16 bytes are accepted for loose
/// files, up to this storage limit).
pub const MAX_LOOSE_NAME_LEN: usize = 64;

/// Why a name is not a valid resref.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ResRefError {
    /// The name is empty. A blank resref in game data means "none"; callers
    /// handle that before constructing a [`ResRef`].
    #[error("resref is empty")]
    Empty,
    /// The name is longer than 16 bytes (rule N3: rejected, never truncated).
    #[error("resref is {len} bytes long; the maximum is 16")]
    TooLong {
        /// Length in bytes of the rejected name.
        len: usize,
    },
    /// The name contains a NUL byte.
    #[error("resref contains a NUL byte")]
    ContainsNul,
    /// The name is longer than [`MAX_LOOSE_NAME_LEN`] bytes (loose names only).
    #[error("name is {len} bytes long; the maximum for a loose file is 64")]
    NameTooLong {
        /// Length in bytes of the rejected name.
        len: usize,
    },
}

/// A normalised resource reference.
///
/// `Copy`, 65 bytes, ordered by byte value (which equals the order of the
/// lowercased names).
#[derive(Clone, Copy)]
pub struct ResRef {
    len: u8,
    bytes: [u8; MAX_LOOSE_NAME_LEN],
}

impl ResRef {
    /// Builds a resref from text, folding ASCII uppercase to lowercase.
    /// Non-ASCII characters are kept unchanged (they are not folded).
    ///
    /// # Errors
    ///
    /// [`ResRefError`] when empty, longer than 16 bytes, or containing NUL.
    pub fn new(name: &str) -> Result<Self, ResRefError> {
        Self::from_bytes(name.as_bytes())
    }

    /// Builds a resref from raw bytes (for example a name read from a
    /// directory entry or an archive), with the same rules as [`ResRef::new`].
    /// Use [`ResRef::from_fixed_field`] for a null-padded 16-byte archive
    /// field.
    ///
    /// # Errors
    ///
    /// [`ResRefError`] when empty, longer than 16 bytes, or containing NUL.
    pub fn from_bytes(name: &[u8]) -> Result<Self, ResRefError> {
        if name.len() > MAX_RESREF_LEN {
            return Err(ResRefError::TooLong { len: name.len() });
        }
        Self::build(name)
    }

    /// Builds a resref from the name of a loose file or from a full file name
    /// given to a lookup: like [`ResRef::new`] but up to
    /// [`MAX_LOOSE_NAME_LEN`] bytes (ADR-0007 am. 2). The name is never
    /// truncated, so a name over 16 bytes never equals a 16-byte one. Never
    /// use it for a value read from a 16-byte field or written to one.
    ///
    /// # Errors
    ///
    /// [`ResRefError`] when empty, longer than [`MAX_LOOSE_NAME_LEN`], or
    /// containing NUL.
    pub fn new_loose(name: &str) -> Result<Self, ResRefError> {
        Self::from_bytes_loose(name.as_bytes())
    }

    /// Bytes form of [`ResRef::new_loose`].
    ///
    /// # Errors
    ///
    /// As [`ResRef::new_loose`].
    pub fn from_bytes_loose(name: &[u8]) -> Result<Self, ResRefError> {
        if name.len() > MAX_LOOSE_NAME_LEN {
            return Err(ResRefError::NameTooLong { len: name.len() });
        }
        Self::build(name)
    }

    fn build(name: &[u8]) -> Result<Self, ResRefError> {
        if name.is_empty() {
            return Err(ResRefError::Empty);
        }
        if name.contains(&0) {
            return Err(ResRefError::ContainsNul);
        }
        let mut bytes = [0_u8; MAX_LOOSE_NAME_LEN];
        for (dst, src) in bytes.iter_mut().zip(name) {
            *dst = src.to_ascii_lowercase();
        }
        #[allow(clippy::cast_possible_truncation)] // len <= 64
        let len = name.len() as u8;
        Ok(Self { len, bytes })
    }

    /// Builds a resref from a fixed 16-byte archive field: the name ends at
    /// the first NUL byte, or fills the whole field (no terminator is needed
    /// for a 16-byte name, rule N1). Bytes after the first NUL are ignored.
    ///
    /// # Errors
    ///
    /// [`ResRefError::Empty`] when the field starts with NUL.
    pub fn from_fixed_field(field: &[u8; MAX_RESREF_LEN]) -> Result<Self, ResRefError> {
        let end = field.iter().position(|b| *b == 0).unwrap_or(field.len());
        Self::from_bytes(&field[..end])
    }

    /// The normalised name as bytes.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes[..usize::from(self.len)]
    }

    /// The normalised name as text, replacing invalid UTF-8 (only possible for
    /// names read from archives) with U+FFFD. Do not use the result as an
    /// identity; compare [`ResRef`] values.
    #[must_use]
    pub fn to_string_lossy(&self) -> Cow<'_, str> {
        String::from_utf8_lossy(self.as_bytes())
    }

    /// Length in bytes (1 to 16, up to 64 for a loose name).
    #[must_use]
    pub fn len(&self) -> usize {
        usize::from(self.len)
    }

    /// Always `false`: a resref is never empty. Provided for API symmetry.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        false
    }
}

impl PartialEq for ResRef {
    fn eq(&self, other: &Self) -> bool {
        self.as_bytes() == other.as_bytes()
    }
}

impl Eq for ResRef {}

impl PartialOrd for ResRef {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for ResRef {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.as_bytes().cmp(other.as_bytes())
    }
}

impl std::hash::Hash for ResRef {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.as_bytes().hash(state);
    }
}

impl fmt::Display for ResRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_string_lossy())
    }
}

impl fmt::Debug for ResRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ResRef({:?})", self.to_string_lossy())
    }
}

impl std::str::FromStr for ResRef {
    type Err = ResRefError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::new(s)
    }
}

impl Serialize for ResRef {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string_lossy())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folds_ascii_only() {
        assert_eq!(ResRef::new("M12AB").unwrap().to_string_lossy(), "m12ab");
        // Non-ASCII is kept as is: 'É' is not folded to 'é'.
        let upper = ResRef::new("\u{c9}A").unwrap();
        let lower = ResRef::new("\u{e9}a").unwrap();
        assert_ne!(upper, lower);
        assert_eq!(upper.to_string_lossy(), "\u{c9}a");
    }

    #[test]
    fn length_limit_is_bytes_and_inclusive() {
        assert!(ResRef::new("abcdefghijklmnop").is_ok()); // 16
        assert_eq!(
            ResRef::new("abcdefghijklmnopq"),
            Err(ResRefError::TooLong { len: 17 })
        );
        // 8 two-byte characters = 16 bytes OK, 9 = 18 bytes rejected.
        assert!(ResRef::new(&"\u{e9}".repeat(8)).is_ok());
        assert!(ResRef::new(&"\u{e9}".repeat(9)).is_err());
    }

    #[test]
    fn loose_names_may_be_longer_and_are_never_truncated() {
        let long = "abcdefghijklmnopq_EXTRA";
        let r = ResRef::new_loose(long).unwrap();
        assert_eq!(r.len(), long.len());
        assert_eq!(r.to_string_lossy(), "abcdefghijklmnopq_extra");
        assert_ne!(r, ResRef::new("abcdefghijklmnop").unwrap());
        assert_eq!(r, ResRef::new_loose("ABCDEFGHIJKLMNOPQ_extra").unwrap());
        assert!(ResRef::new(long).is_err());
        assert!(ResRef::new_loose(&"a".repeat(64)).is_ok());
        assert_eq!(
            ResRef::new_loose(&"a".repeat(65)),
            Err(ResRefError::NameTooLong { len: 65 })
        );
        assert_eq!(ResRef::new_loose(""), Err(ResRefError::Empty));
        assert_eq!(
            ResRef::from_bytes_loose(b"a b"),
            Err(ResRefError::ContainsNul)
        );
    }

    #[test]
    fn empty_and_nul_are_rejected() {
        assert_eq!(ResRef::new(""), Err(ResRefError::Empty));
        assert_eq!(ResRef::from_bytes(b"a\0b"), Err(ResRefError::ContainsNul));
    }

    #[test]
    fn fixed_field_stops_at_first_nul_and_may_fill_all_sixteen() {
        let mut field = [0_u8; 16];
        field[..3].copy_from_slice(b"ABC");
        field[5] = b'z'; // garbage after the terminator is ignored
        assert_eq!(
            ResRef::from_fixed_field(&field).unwrap().to_string_lossy(),
            "abc"
        );
        let full = *b"ABCDEFGHIJKLMNOP";
        assert_eq!(ResRef::from_fixed_field(&full).unwrap().len(), 16);
        assert_eq!(ResRef::from_fixed_field(&[0; 16]), Err(ResRefError::Empty));
    }

    #[test]
    fn ordering_follows_bytes() {
        let mut v = [
            ResRef::new("b").unwrap(),
            ResRef::new("A_").unwrap(),
            ResRef::new("a").unwrap(),
        ];
        v.sort();
        let names: Vec<_> = v.iter().map(ToString::to_string).collect();
        assert_eq!(names, ["a", "a_", "b"]);
    }
}
