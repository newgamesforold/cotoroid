// SPDX-License-Identifier: GPL-3.0-or-later

//! A decoded script ready to run, identified by name and content digest.

use std::fmt;

use cotoroid_formats::ncs::{Instruction, Ncs, NcsError};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use sha2::{Digest, Sha256};

/// SHA-256 of a script's encoded bytes.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ScriptDigest([u8; 32]);

impl ScriptDigest {
    /// Digest of `bytes`.
    #[must_use]
    pub fn of(bytes: &[u8]) -> Self {
        Self(Sha256::digest(bytes).into())
    }

    /// The raw digest.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// Lowercase hex (64 characters).
    #[must_use]
    pub fn to_hex(&self) -> String {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut out = String::with_capacity(64);
        for b in self.0 {
            for nibble in [b >> 4, b & 0x0f] {
                out.push(char::from(
                    HEX.get(usize::from(nibble)).copied().unwrap_or(b'0'),
                ));
            }
        }
        out
    }

    /// Parse 64 hex digits (either case).
    #[must_use]
    pub fn from_hex(text: &str) -> Option<Self> {
        let bytes = text.as_bytes();
        if bytes.len() != 64 {
            return None;
        }
        let digit = |c: u8| -> Option<u8> {
            match c {
                b'0'..=b'9' => Some(c - b'0'),
                b'a'..=b'f' => Some(c - b'a' + 10),
                b'A'..=b'F' => Some(c - b'A' + 10),
                _ => None,
            }
        };
        let mut out = [0u8; 32];
        for (i, slot) in out.iter_mut().enumerate() {
            let hi = digit(*bytes.get(2 * i)?)?;
            let lo = digit(*bytes.get(2 * i + 1)?)?;
            *slot = (hi << 4) | lo;
        }
        Some(Self(out))
    }
}

impl fmt::Debug for ScriptDigest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ScriptDigest({})", self.to_hex())
    }
}

impl fmt::Display for ScriptDigest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

impl Serialize for ScriptDigest {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_hex())
    }
}

impl<'de> Deserialize<'de> for ScriptDigest {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        Self::from_hex(&text).ok_or_else(|| serde::de::Error::custom("bad script digest"))
    }
}

/// Which script a continuation belongs to: the name the loader used (a
/// lowercase resref for content) and the digest of the exact bytes.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ScriptRef {
    /// Loader-supplied name (for content: the resref, lowercase).
    pub name: String,
    /// SHA-256 of the encoded script.
    pub digest: ScriptDigest,
}

/// A decoded script plus its identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    script: ScriptRef,
    ncs: Ncs,
}

impl Program {
    /// Decode `bytes` and name the result `name`.
    ///
    /// # Errors
    ///
    /// The bytes do not decode as NCS.
    pub fn from_bytes(name: &str, bytes: &[u8]) -> Result<Self, NcsError> {
        let ncs = Ncs::parse(bytes)?;
        Ok(Self {
            script: ScriptRef {
                name: name.to_owned(),
                digest: ScriptDigest::of(bytes),
            },
            ncs,
        })
    }

    /// Wrap an already decoded script (the digest is taken over its
    /// encoding).
    ///
    /// # Errors
    ///
    /// The script cannot be encoded ([`Ncs::to_bytes`]).
    pub fn from_ncs(name: &str, ncs: Ncs) -> Result<Self, NcsError> {
        let bytes = ncs.to_bytes()?;
        Ok(Self {
            script: ScriptRef {
                name: name.to_owned(),
                digest: ScriptDigest::of(&bytes),
            },
            ncs,
        })
    }

    /// Name and digest.
    #[must_use]
    pub fn script(&self) -> &ScriptRef {
        &self.script
    }

    /// The decoded script.
    #[must_use]
    pub fn ncs(&self) -> &Ncs {
        &self.ncs
    }

    /// The instructions in file order.
    #[must_use]
    pub fn instructions(&self) -> &[Instruction] {
        &self.ncs.instructions
    }

    /// Index of the instruction starting at byte `offset`.
    #[must_use]
    pub fn index_at(&self, offset: u32) -> Option<usize> {
        self.ncs.index_at(offset)
    }
}
