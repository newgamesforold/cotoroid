// SPDX-License-Identifier: GPL-3.0-or-later
//
// Semantics ported from PyKotor tslpatcher/memory.py, LGPL-3.0, commit a17105870.
// PyKotor is Copyright (c) Nick Hugi and th3w1zard1, LGPL-3.0-or-later.

//! Patcher memory: the `2DAMEMORY#` and `StrRef#` tokens of one namespace run.
//!
//! A fresh [`PatcherMemory`] is made for every namespace, as HoloPatcher makes
//! a new `ModInstaller` per namespace. Tokens are keyed by their number, so
//! `2DAMEMORY01` and `2DAMEMORY1` are the same token (PyKotor uses `int()`).

use std::collections::BTreeMap;

use serde::Serialize;

use super::PatchError;
use super::model::{GffPath, TokenValue};

/// A `2DAMEMORY#` value: text, or a GFF field path stored by `!FieldPath`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum Memory2daValue {
    /// A cell value, row index, label, ...
    Text(String),
    /// A field path (`2DAMEMORY#=!FieldPath`).
    FieldPath(GffPath),
}

impl Memory2daValue {
    /// The value as text (a path is shown as `a\b`).
    #[must_use]
    pub fn as_text(&self) -> String {
        match self {
            Self::Text(t) => t.clone(),
            Self::FieldPath(p) => p.display(),
        }
    }
}

/// The token memory of one namespace run.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct PatcherMemory {
    /// `2DAMEMORY#` → value.
    pub memory_2da: BTreeMap<u32, Memory2daValue>,
    /// `StrRef#` → `dialog.tlk` index.
    pub memory_str: BTreeMap<u32, u32>,
}

impl PatcherMemory {
    /// The value of `2DAMEMORY<token>`.
    ///
    /// # Errors
    ///
    /// [`PatchError::UndefinedToken`] when it was never set.
    pub fn get_2da(&self, token: u32) -> Result<&Memory2daValue, PatchError> {
        self.memory_2da
            .get(&token)
            .ok_or_else(|| PatchError::UndefinedToken(format!("2DAMEMORY{token}")))
    }

    /// The value of `StrRef<token>`.
    ///
    /// # Errors
    ///
    /// [`PatchError::UndefinedToken`] when it was never set.
    pub fn get_str(&self, token: u32) -> Result<u32, PatchError> {
        self.memory_str
            .get(&token)
            .copied()
            .ok_or_else(|| PatchError::UndefinedToken(format!("StrRef{token}")))
    }

    /// Resolves a [`TokenValue`] to text, as PyKotor's `TokenUsage.value`.
    ///
    /// # Errors
    ///
    /// An undefined token.
    pub fn resolve_text(&self, value: &TokenValue) -> Result<String, PatchError> {
        match value {
            TokenValue::Literal(v) => Ok(v.to_string()),
            TokenValue::Memory2da(t) => Ok(self.get_2da(*t)?.as_text()),
            TokenValue::StrRef(t) => Ok(self.get_str(*t)?.to_string()),
        }
    }

    /// Resolves a [`TokenValue`] to an integer (`int(token.value(memory))`).
    ///
    /// # Errors
    ///
    /// An undefined token, or a `2DAMEMORY` value that is not an integer.
    pub fn resolve_int(&self, value: &TokenValue) -> Result<i64, PatchError> {
        let text = self.resolve_text(value)?;
        text.trim()
            .parse::<i64>()
            .map_err(|_| PatchError::Apply(format!("token value `{text}` is not an integer")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_resolve_or_fail_clearly() {
        let mut m = PatcherMemory::default();
        m.memory_str.insert(3, 42_000);
        m.memory_2da.insert(1, Memory2daValue::Text("17".into()));
        m.memory_2da
            .insert(2, Memory2daValue::FieldPath(GffPath::parse("A\\B")));
        assert_eq!(m.resolve_int(&TokenValue::StrRef(3)).unwrap(), 42_000);
        assert_eq!(m.resolve_int(&TokenValue::Memory2da(1)).unwrap(), 17);
        assert_eq!(m.resolve_text(&TokenValue::Memory2da(2)).unwrap(), "A\\B");
        assert_eq!(m.resolve_int(&TokenValue::Literal(-1)).unwrap(), -1);
        let err = m.resolve_int(&TokenValue::StrRef(9)).unwrap_err();
        assert!(err.to_string().contains("StrRef9"), "{err}");
        assert!(m.resolve_int(&TokenValue::Memory2da(2)).is_err());
    }
}
