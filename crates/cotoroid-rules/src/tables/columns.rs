// SPDX-License-Identifier: GPL-3.0-or-later

//! Integer matrices keyed by column name: `featgain`, `classpowergain` and
//! `acbonus`. Each column belongs to a class code, each row is a level.

use std::collections::BTreeMap;

use crate::error::RulesError;
use crate::sheet::Sheet;

/// A table of integer columns, one row per level.
///
/// Which row is which level is a property of the *table* (`featgain` and
/// `classpowergain` start at level 1 in row 0; `acbonus` starts at level 0), so
/// the table keeps rows by position and the caller applies the offset.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct ColumnTable {
    /// The table's name (lowercase).
    pub name: String,
    /// The `label` column of each row, when the table has one.
    pub labels: Vec<Option<i32>>,
    rows: usize,
    columns: BTreeMap<String, Vec<Option<i32>>>,
}

impl ColumnTable {
    /// Number of rows.
    #[must_use]
    pub fn rows(&self) -> usize {
        self.rows
    }

    /// Whether the table has a column called `column` (lowercase).
    #[must_use]
    pub fn has_column(&self, column: &str) -> bool {
        self.columns.contains_key(column)
    }

    /// The column names, ascending.
    pub fn column_names(&self) -> impl Iterator<Item = &str> {
        self.columns.keys().map(String::as_str)
    }

    /// The cell at `(row, column)`; `None` when blank, or the row or column
    /// does not exist.
    #[must_use]
    pub fn value(&self, column: &str, row: usize) -> Option<i32> {
        *self.columns.get(column)?.get(row)?
    }

    /// Builds a table by hand (tests, tools).
    #[must_use]
    pub fn from_columns(
        name: &str,
        labels: Vec<Option<i32>>,
        columns: BTreeMap<String, Vec<Option<i32>>>,
    ) -> Self {
        let rows = columns
            .values()
            .map(Vec::len)
            .chain(std::iter::once(labels.len()))
            .max()
            .unwrap_or(0);
        Self {
            name: name.to_owned(),
            labels,
            rows,
            columns,
        }
    }
}

pub(crate) fn load(sheet: &Sheet<'_>) -> Result<ColumnTable, RulesError> {
    let rows = sheet.rows();
    let mut labels = Vec::new();
    if sheet.has_column("label") {
        for row in 0..rows {
            labels.push(sheet.int(row, "label")?);
        }
    }
    let mut columns: BTreeMap<String, Vec<Option<i32>>> = BTreeMap::new();
    for column in &sheet.table.columns {
        let lower = column.to_ascii_lowercase();
        if lower == "label" || columns.contains_key(&lower) {
            continue;
        }
        let mut values = Vec::with_capacity(rows);
        for row in 0..rows {
            values.push(sheet.int(row, &lower)?);
        }
        columns.insert(lower, values);
    }
    Ok(ColumnTable {
        name: sheet.name.to_owned(),
        labels,
        rows,
        columns,
    })
}
