// SPDX-License-Identifier: GPL-3.0-or-later

//! The engine-action registry.
//!
//! The registry is built at run time from the profile's own `nwscript.nss`
//! bytes; nothing derived from that file is ever stored in the repository. It
//! is a plain, deterministic data structure (`Vec` plus `BTreeMap` indexes)
//! identified by the SHA-256 [`Fingerprint`] of the source it was built from.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Serialize, Serializer};
use sha2::{Digest, Sha256};

use crate::nss::{self, ConstValue, Constant, NssError, Routine};

/// Longest chain of constant-to-constant references followed by
/// [`ActionRegistry::resolve_const`].
const MAX_CONST_DEPTH: usize = 32;

/// SHA-256 of the `nwscript.nss` bytes a registry was built from.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Fingerprint([u8; 32]);

impl Fingerprint {
    /// Fingerprint of `bytes`.
    #[must_use]
    pub fn of(bytes: &[u8]) -> Self {
        Self(Sha256::digest(bytes).into())
    }

    /// Wrap raw digest bytes.
    #[must_use]
    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// The raw digest bytes.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// Lowercase hex spelling (64 characters).
    #[must_use]
    pub fn to_hex(&self) -> String {
        let mut out = String::with_capacity(64);
        for b in self.0 {
            out.push(hex_digit(b >> 4));
            out.push(hex_digit(b & 0x0f));
        }
        out
    }

    /// Parse a 64-character hex string (either case); `None` if malformed.
    #[must_use]
    pub fn from_hex(text: &str) -> Option<Self> {
        let bytes = text.as_bytes();
        if bytes.len() != 64 {
            return None;
        }
        let mut out = [0u8; 32];
        let (pairs, _) = bytes.as_chunks::<2>();
        for (slot, [hi, lo]) in out.iter_mut().zip(pairs) {
            *slot = (hex_value(*hi)? << 4) | hex_value(*lo)?;
        }
        Some(Self(out))
    }
}

fn hex_digit(nibble: u8) -> char {
    char::from(
        b"0123456789abcdef"
            .get(usize::from(nibble & 0x0f))
            .copied()
            .unwrap_or(b'0'),
    )
}

fn hex_value(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

impl fmt::Display for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

impl fmt::Debug for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Fingerprint({})", self.to_hex())
    }
}

impl Serialize for Fingerprint {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_hex())
    }
}

/// The registry was built from a different `nwscript.nss` than expected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("nwscript fingerprint mismatch: expected {expected}, found {actual}")]
pub struct FingerprintMismatch {
    /// The fingerprint that was required.
    pub expected: Fingerprint,
    /// The fingerprint of the registry.
    pub actual: Fingerprint,
}

/// Counts describing a registry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RegistrySummary {
    /// Number of constants.
    pub constants: usize,
    /// Number of routines.
    pub routines: usize,
    /// Constants per declared type keyword.
    pub constants_by_type: BTreeMap<String, usize>,
    /// Routines per return type keyword.
    pub routines_by_return_type: BTreeMap<String, usize>,
    /// Largest parameter count of any routine.
    pub max_params: usize,
}

/// Constants and routines of one `nwscript.nss`, indexed by id and by name.
#[derive(Debug, Clone, Serialize)]
pub struct ActionRegistry {
    fingerprint: Fingerprint,
    constants: Vec<Constant>,
    routines: Vec<Routine>,
    #[serde(skip)]
    constant_index: BTreeMap<String, usize>,
    #[serde(skip)]
    routine_index: BTreeMap<String, usize>,
}

impl ActionRegistry {
    /// A registry with no constants and no routines, fingerprinted as the
    /// empty file (a placeholder a restored world holds until its engine is
    /// rebuilt from the profile; ADR-0031).
    #[must_use]
    pub fn empty() -> Self {
        Self {
            fingerprint: Fingerprint::of(b""),
            constants: Vec::new(),
            routines: Vec::new(),
            constant_index: BTreeMap::new(),
            routine_index: BTreeMap::new(),
        }
    }

    /// Parse `bytes` as an `nwscript.nss` and fingerprint them.
    ///
    /// # Errors
    ///
    /// Returns the [`NssError`] from the parser.
    pub fn from_nss_bytes(bytes: &[u8]) -> Result<Self, NssError> {
        let file = nss::parse(bytes)?;
        let constant_index = file
            .constants
            .iter()
            .enumerate()
            .map(|(i, c)| (c.name.clone(), i))
            .collect();
        let routine_index = file
            .routines
            .iter()
            .enumerate()
            .map(|(i, r)| (r.name.clone(), i))
            .collect();
        Ok(Self {
            fingerprint: Fingerprint::of(bytes),
            constants: file.constants,
            routines: file.routines,
            constant_index,
            routine_index,
        })
    }

    /// Fingerprint of the source this registry was built from.
    #[must_use]
    pub fn fingerprint(&self) -> Fingerprint {
        self.fingerprint
    }

    /// All routines; the index of a routine is its id.
    #[must_use]
    pub fn routines(&self) -> &[Routine] {
        &self.routines
    }

    /// The routine with the given id.
    #[must_use]
    pub fn routine(&self, id: u16) -> Option<&Routine> {
        self.routines.get(usize::from(id))
    }

    /// The routine with the given (case sensitive) name.
    #[must_use]
    pub fn routine_by_name(&self, name: &str) -> Option<&Routine> {
        self.routine_index
            .get(name)
            .and_then(|&i| self.routines.get(i))
    }

    /// All constants in declaration order.
    #[must_use]
    pub fn constants(&self) -> &[Constant] {
        &self.constants
    }

    /// The constant with the given (case sensitive) name.
    #[must_use]
    pub fn constant(&self, name: &str) -> Option<&Constant> {
        self.constant_index
            .get(name)
            .and_then(|&i| self.constants.get(i))
    }

    /// The value of a constant, following references to other constants.
    ///
    /// Returns `None` for an unknown name, a reference to an unknown name, or
    /// a reference chain that is cyclic or longer than a fixed limit.
    #[must_use]
    pub fn resolve_const(&self, name: &str) -> Option<&ConstValue> {
        let mut current = self.constant(name)?;
        for _ in 0..MAX_CONST_DEPTH {
            match &current.value {
                ConstValue::Ident(next) => current = self.constant(next)?,
                other => return Some(other),
            }
        }
        None
    }

    /// Counts for display and diagnostics.
    #[must_use]
    pub fn summary(&self) -> RegistrySummary {
        let mut constants_by_type = BTreeMap::new();
        for c in &self.constants {
            *constants_by_type.entry(c.ty.to_string()).or_insert(0) += 1;
        }
        let mut routines_by_return_type = BTreeMap::new();
        for r in &self.routines {
            *routines_by_return_type
                .entry(r.ret.to_string())
                .or_insert(0) += 1;
        }
        RegistrySummary {
            constants: self.constants.len(),
            routines: self.routines.len(),
            constants_by_type,
            routines_by_return_type,
            max_params: self
                .routines
                .iter()
                .map(|r| r.params.len())
                .max()
                .unwrap_or(0),
        }
    }

    /// Check that this registry was built from the source with fingerprint
    /// `expected`.
    ///
    /// # Errors
    ///
    /// Returns [`FingerprintMismatch`] if the fingerprints differ.
    pub fn verify_fingerprint(&self, expected: &Fingerprint) -> Result<(), FingerprintMismatch> {
        if self.fingerprint == *expected {
            Ok(())
        } else {
            Err(FingerprintMismatch {
                expected: *expected,
                actual: self.fingerprint,
            })
        }
    }
}
