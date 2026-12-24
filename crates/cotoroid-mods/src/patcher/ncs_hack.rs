// SPDX-License-Identifier: GPL-3.0-or-later
//
// Semantics ported from PyKotor tslpatcher/mods/ncs.py, LGPL-3.0, commit a17105870.
// PyKotor is Copyright (c) Nick Hugi and th3w1zard1, LGPL-3.0-or-later.

//! `[HACKList]` application: byte patches of a compiled script (`.ncs`).
//!
//! Every edit writes a big-endian value at a byte offset. PyKotor lets a
//! write past the end grow the buffer; here an offset whose write does not
//! fit inside the file is an error, so a mod made for another script cannot
//! quietly corrupt this one.

use super::PatchError;
use super::memory::{Memory2daValue, PatcherMemory};
use super::model::{HackEdit, HackKind, TokenValue};

/// Why a hack could not be applied.
#[derive(Debug, thiserror::Error)]
pub enum HackError {
    /// The write would run past the end of the file.
    #[error("offset {offset:#X} with {width} byte(s) is outside the {len}-byte script")]
    OutOfRange {
        /// The edit's offset.
        offset: u32,
        /// Bytes the edit writes.
        width: usize,
        /// The script's length.
        len: usize,
    },
    /// The value does not fit the edit's width.
    #[error("value {value} at offset {offset:#X} does not fit {kind:?}")]
    ValueOutOfRange {
        /// The edit's offset.
        offset: u32,
        /// The edit's kind.
        kind: HackKind,
        /// The value.
        value: i64,
    },
    /// A `2DAMEMORY#` holding a `!FieldPath` (not allowed in a HACKList).
    #[error("2DAMEMORY value at offset {offset:#X} is a !FieldPath; not allowed in [HACKList]")]
    FieldPath {
        /// The edit's offset.
        offset: u32,
    },
    /// A token not defined before use, or a `2DAMEMORY#` that is not an integer.
    #[error("offset {offset:#X}: {source}")]
    Token {
        /// The edit's offset.
        offset: u32,
        /// The memory's error.
        source: PatchError,
    },
}

impl From<HackError> for PatchError {
    fn from(e: HackError) -> Self {
        Self::Apply(e.to_string())
    }
}

/// Width in bytes of a write of `kind`.
#[must_use]
pub fn width(kind: HackKind) -> usize {
    match kind {
        HackKind::Uint8 => 1,
        HackKind::Uint16 | HackKind::StrRef16 | HackKind::Memory2da16 => 2,
        HackKind::Uint32 | HackKind::StrRef32 | HackKind::Memory2da32 => 4,
    }
}

fn value_of(edit: &HackEdit, memory: &PatcherMemory) -> Result<i64, HackError> {
    let token = |source| HackError::Token {
        offset: edit.offset,
        source,
    };
    match &edit.value {
        TokenValue::Literal(v) => Ok(*v),
        TokenValue::StrRef(t) => memory.get_str(*t).map(i64::from).map_err(token),
        TokenValue::Memory2da(t) => match memory.get_2da(*t).map_err(token)? {
            Memory2daValue::FieldPath(_) => Err(HackError::FieldPath {
                offset: edit.offset,
            }),
            Memory2daValue::Text(s) => s.trim().parse::<i64>().map_err(|_| {
                token(PatchError::Apply(format!(
                    "2DAMEMORY{t} value `{s}` is not an integer"
                )))
            }),
        },
    }
}

fn encode(edit: &HackEdit, value: i64) -> Result<Vec<u8>, HackError> {
    let bad = || HackError::ValueOutOfRange {
        offset: edit.offset,
        kind: edit.kind,
        value,
    };
    Ok(match edit.kind {
        HackKind::Uint8 => vec![u8::try_from(value).map_err(|_| bad())?],
        HackKind::Uint16 | HackKind::StrRef16 | HackKind::Memory2da16 => u16::try_from(value)
            .map_err(|_| bad())?
            .to_be_bytes()
            .to_vec(),
        HackKind::Uint32 => u32::try_from(value)
            .map_err(|_| bad())?
            .to_be_bytes()
            .to_vec(),
        HackKind::StrRef32 | HackKind::Memory2da32 => i32::try_from(value)
            .map_err(|_| bad())?
            .to_be_bytes()
            .to_vec(),
    })
}

/// Applies the edits to a copy of `bytes`, in order.
///
/// # Errors
///
/// The first edit that is out of range, has a value too large for its
/// width, or uses an undefined token. Nothing is returned on error.
pub fn apply_hack(
    bytes: &[u8],
    edits: &[HackEdit],
    memory: &PatcherMemory,
) -> Result<Vec<u8>, HackError> {
    let mut out = bytes.to_vec();
    for edit in edits {
        let value = value_of(edit, memory)?;
        let data = encode(edit, value)?;
        let start = edit.offset as usize;
        let end = start.checked_add(data.len()).filter(|e| *e <= out.len());
        let Some(end) = end else {
            return Err(HackError::OutOfRange {
                offset: edit.offset,
                width: data.len(),
                len: out.len(),
            });
        };
        out[start..end].copy_from_slice(&data);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::patcher::model::GffPath;
    use proptest::prelude::*;

    fn edit(offset: u32, kind: HackKind, value: TokenValue) -> HackEdit {
        HackEdit {
            offset,
            kind,
            value,
        }
    }

    fn lit(offset: u32, kind: HackKind, v: i64) -> HackEdit {
        edit(offset, kind, TokenValue::Literal(v))
    }

    #[test]
    fn every_kind_writes_big_endian() {
        let mut m = PatcherMemory::default();
        m.memory_str.insert(1, 0x0001_0203);
        m.memory_str.insert(2, 0x1234);
        m.memory_2da.insert(7, Memory2daValue::Text("258".into()));
        let edits = [
            lit(0, HackKind::Uint8, 0xAB),
            lit(1, HackKind::Uint16, 0x0102),
            lit(3, HackKind::Uint32, 0xDEAD_BEEF),
            edit(7, HackKind::StrRef16, TokenValue::StrRef(2)),
            edit(9, HackKind::StrRef32, TokenValue::StrRef(1)),
            edit(13, HackKind::Memory2da16, TokenValue::Memory2da(7)),
            edit(15, HackKind::Memory2da32, TokenValue::Memory2da(7)),
        ];
        let out = apply_hack(&[0; 20], &edits, &m).unwrap();
        assert_eq!(
            out,
            [
                0xAB, 1, 2, 0xDE, 0xAD, 0xBE, 0xEF, 0x12, 0x34, 0, 1, 2, 3, 1, 2, 0, 0, 1, 2, 0
            ]
        );
    }

    #[test]
    fn signed_32_accepts_minus_one_and_unsigned_does_not() {
        let m = PatcherMemory::default();
        assert!(apply_hack(&[0; 4], &[lit(0, HackKind::Uint32, -1)], &m).is_err());
        let mut mem = PatcherMemory::default();
        mem.memory_2da.insert(1, Memory2daValue::Text("-1".into()));
        let e = edit(0, HackKind::Memory2da32, TokenValue::Memory2da(1));
        assert_eq!(apply_hack(&[0; 4], &[e], &mem).unwrap(), [0xFF; 4]);
    }

    #[test]
    fn range_and_token_errors() {
        let m = PatcherMemory::default();
        assert!(matches!(
            apply_hack(&[0; 4], &[lit(3, HackKind::Uint16, 1)], &m),
            Err(HackError::OutOfRange { .. })
        ));
        assert!(matches!(
            apply_hack(&[0; 4], &[lit(u32::MAX, HackKind::Uint8, 1)], &m),
            Err(HackError::OutOfRange { .. })
        ));
        assert!(matches!(
            apply_hack(&[0; 4], &[lit(0, HackKind::Uint8, 256)], &m),
            Err(HackError::ValueOutOfRange { .. })
        ));
        assert!(matches!(
            apply_hack(&[0; 4], &[lit(0, HackKind::Uint16, 65_536)], &m),
            Err(HackError::ValueOutOfRange { .. })
        ));
        let undefined = edit(0, HackKind::StrRef32, TokenValue::StrRef(9));
        assert!(matches!(
            apply_hack(&[0; 4], &[undefined], &m),
            Err(HackError::Token { .. })
        ));
        let mut mem = PatcherMemory::default();
        mem.memory_2da
            .insert(1, Memory2daValue::FieldPath(GffPath::parse("A")));
        let fp = edit(0, HackKind::Memory2da32, TokenValue::Memory2da(1));
        assert!(matches!(
            apply_hack(&[0; 4], &[fp], &mem),
            Err(HackError::FieldPath { .. })
        ));
    }

    proptest! {
        #[test]
        fn random_edits_never_panic(
            bytes in proptest::collection::vec(any::<u8>(), 0..64),
            raw in proptest::collection::vec((any::<u32>(), 0u8..7, any::<i64>(), 0u8..3), 0..8),
        ) {
            let mut m = PatcherMemory::default();
            m.memory_str.insert(0, 5);
            m.memory_2da.insert(0, Memory2daValue::Text("12".into()));
            let edits: Vec<HackEdit> = raw
                .into_iter()
                .map(|(offset, k, v, t)| {
                    let kind = [
                        HackKind::Uint8,
                        HackKind::Uint16,
                        HackKind::Uint32,
                        HackKind::StrRef16,
                        HackKind::StrRef32,
                        HackKind::Memory2da16,
                        HackKind::Memory2da32,
                    ][k as usize];
                    let value = match t {
                        0 => TokenValue::Literal(v),
                        1 => TokenValue::StrRef(u32::try_from(v & 3).unwrap_or(0)),
                        _ => TokenValue::Memory2da(u32::try_from(v & 3).unwrap_or(0)),
                    };
                    HackEdit { offset: offset % 80, kind, value }
                })
                .collect();
            if let Ok(out) = apply_hack(&bytes, &edits, &m) {
                prop_assert_eq!(out.len(), bytes.len());
            }
        }
    }
}
