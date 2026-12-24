// SPDX-License-Identifier: GPL-3.0-or-later

//! Where tables come from ([`TableSource`]) and a typed view over one parsed
//! 2DA ([`Sheet`]) whose accessors produce errors that name table, row and
//! column.

use std::collections::BTreeMap;

use cotoroid_formats::twoda::TwoDa;
use cotoroid_resources::{ResRef, ResourceKey, ResourceManager, ResourceType};

use crate::cell::{parse_int, parse_milli};
use crate::error::RulesError;

/// A parsed table together with the provider that supplied it.
#[derive(Debug, Clone)]
pub struct FetchedTable {
    /// The parsed table.
    pub table: TwoDa,
    /// The winning provider's id (`override`, `rims:global.rim`, ...).
    pub provider: String,
    /// The winning provider's layer name.
    pub layer: String,
    /// Providers that also held the table and lost, in precedence order.
    pub shadowed: Vec<String>,
}

/// Anything that can hand out 2DA tables by resref.
///
/// The real implementation is [`ResourceManager`], which resolves through the
/// profile's layer stack (ADR-0007) and so reports which provider won. Tests
/// use [`MapSource`].
pub trait TableSource {
    /// Fetches `name.2da` (the name is matched case-insensitively). `Ok(None)`
    /// when no provider holds it.
    ///
    /// # Errors
    ///
    /// [`RulesError::Resource`] when the resource layer fails and
    /// [`RulesError::Parse`] when the bytes are not a 2DA.
    fn fetch(&self, name: &str) -> Result<Option<FetchedTable>, RulesError>;
}

impl TableSource for ResourceManager {
    fn fetch(&self, name: &str) -> Result<Option<FetchedTable>, RulesError> {
        let table = name.to_ascii_lowercase();
        let resource_error = |message: String| RulesError::Resource {
            table: table.clone(),
            message,
        };
        let Ok(resref) = ResRef::new(&table) else {
            // A name that cannot be a resref cannot be in any provider.
            return Ok(None);
        };
        let key = ResourceKey::new(resref, ResourceType::TwoDa);
        let resolved = self
            .resolve(&key)
            .map_err(|e| resource_error(e.to_string()))?;
        let Some(resolved) = resolved else {
            return Ok(None);
        };
        let parsed = TwoDa::parse(&resolved.bytes).map_err(|source| RulesError::Parse {
            table: table.clone(),
            source,
        })?;
        Ok(Some(FetchedTable {
            table: parsed,
            provider: resolved.provider.to_string(),
            layer: resolved.kind.to_string(),
            shadowed: resolved.shadowed.iter().map(ToString::to_string).collect(),
        }))
    }
}

/// An in-memory [`TableSource`] keyed by lowercase table name. Deterministic
/// (a `BTreeMap`); used by tests and by anything that builds tables by hand.
#[derive(Debug, Clone, Default)]
pub struct MapSource {
    tables: BTreeMap<String, TwoDa>,
}

impl MapSource {
    /// An empty source.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds or replaces a table.
    pub fn insert(&mut self, name: &str, table: TwoDa) -> &mut Self {
        self.tables.insert(name.to_ascii_lowercase(), table);
        self
    }

    /// Removes a table.
    pub fn remove(&mut self, name: &str) -> Option<TwoDa> {
        self.tables.remove(&name.to_ascii_lowercase())
    }

    /// Mutable access to a table already inserted.
    pub fn get_mut(&mut self, name: &str) -> Option<&mut TwoDa> {
        self.tables.get_mut(&name.to_ascii_lowercase())
    }
}

impl TableSource for MapSource {
    fn fetch(&self, name: &str) -> Result<Option<FetchedTable>, RulesError> {
        let name = name.to_ascii_lowercase();
        Ok(self.tables.get(&name).map(|t| FetchedTable {
            table: t.clone(),
            provider: "memory".to_owned(),
            layer: "memory".to_owned(),
            shadowed: Vec::new(),
        }))
    }
}

/// A view of one table that knows its name, for error reporting.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Sheet<'a> {
    pub(crate) name: &'a str,
    pub(crate) table: &'a TwoDa,
}

impl<'a> Sheet<'a> {
    pub(crate) fn new(name: &'a str, table: &'a TwoDa) -> Self {
        Self { name, table }
    }

    pub(crate) fn rows(&self) -> usize {
        self.table.row_count()
    }

    pub(crate) fn has_column(&self, column: &str) -> bool {
        self.table.column_index(column).is_some()
    }

    /// Errors with [`RulesError::MissingColumn`] for the first absent column.
    pub(crate) fn need(&self, columns: &[&str]) -> Result<(), RulesError> {
        for column in columns {
            if !self.has_column(column) {
                return Err(RulesError::MissingColumn {
                    table: self.name.to_owned(),
                    column: (*column).to_ascii_lowercase(),
                });
            }
        }
        Ok(())
    }

    /// The cell text; `None` when blank or the column does not exist.
    pub(crate) fn text(&self, row: usize, column: &str) -> Option<&'a str> {
        self.table
            .cell_by_name(row, column)
            .map(str::trim_ascii)
            .filter(|s| !s.is_empty())
    }

    /// Text lowercased (resrefs and codes are normalised at the load boundary).
    pub(crate) fn lower(&self, row: usize, column: &str) -> Option<String> {
        self.text(row, column).map(str::to_ascii_lowercase)
    }

    fn bad(&self, row: usize, column: &str, value: &str, expected: &'static str) -> RulesError {
        RulesError::BadCell {
            table: self.name.to_owned(),
            row,
            column: column.to_ascii_lowercase(),
            value: value.to_owned(),
            expected,
        }
    }

    /// An integer cell. `Ok(None)` when blank or the column does not exist.
    pub(crate) fn int64(&self, row: usize, column: &str) -> Result<Option<i64>, RulesError> {
        match self.text(row, column) {
            None => Ok(None),
            Some(text) => parse_int(text)
                .map(Some)
                .ok_or_else(|| self.bad(row, column, text, "an integer")),
        }
    }

    /// An integer cell that fits `i32`.
    pub(crate) fn int(&self, row: usize, column: &str) -> Result<Option<i32>, RulesError> {
        match self.int64(row, column)? {
            None => Ok(None),
            Some(v) => i32::try_from(v).map(Some).map_err(|_| {
                self.bad(
                    row,
                    column,
                    self.text(row, column).unwrap_or_default(),
                    "an integer that fits 32 bits",
                )
            }),
        }
    }

    /// Like [`Sheet::int`] but a blank cell is an error.
    pub(crate) fn req_int(&self, row: usize, column: &str) -> Result<i32, RulesError> {
        self.int(row, column)?.ok_or_else(|| RulesError::BlankCell {
            table: self.name.to_owned(),
            row,
            column: column.to_ascii_lowercase(),
        })
    }

    pub(crate) fn int_or(&self, row: usize, column: &str, default: i32) -> Result<i32, RulesError> {
        Ok(self.int(row, column)?.unwrap_or(default))
    }

    /// A 0/1 flag (any non-zero integer is true); blank is false.
    pub(crate) fn flag(&self, row: usize, column: &str) -> Result<bool, RulesError> {
        Ok(self.int64(row, column)?.is_some_and(|v| v != 0))
    }

    /// A decimal fraction as integer thousandths. `Ok(None)` when blank.
    pub(crate) fn milli(&self, row: usize, column: &str) -> Result<Option<i32>, RulesError> {
        match self.text(row, column) {
            None => Ok(None),
            Some(text) => parse_milli(text)
                .map(Some)
                .ok_or_else(|| self.bad(row, column, text, "a decimal number")),
        }
    }

    /// Every column of the row not in `known`, keyed by lowercase column name
    /// (first column of a given name wins). Blank cells are kept as `None`.
    pub(crate) fn extras(&self, row: usize, known: &[&str]) -> BTreeMap<String, Option<String>> {
        let mut out = BTreeMap::new();
        for (index, column) in self.table.columns.iter().enumerate() {
            let lower = column.to_ascii_lowercase();
            if known.iter().any(|k| k.eq_ignore_ascii_case(&lower)) || out.contains_key(&lower) {
                continue;
            }
            out.insert(lower, self.table.cell(row, index).map(str::to_owned));
        }
        out
    }
}
