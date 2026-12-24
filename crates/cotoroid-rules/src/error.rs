// SPDX-License-Identifier: GPL-3.0-or-later

//! Errors and validation findings.
//!
//! Two different things are reported:
//!
//! * [`RulesError`]: a table could not be used at all (missing, malformed, a
//!   required column absent, a cell that is not the type the column needs).
//!   It always names the table and, where it applies, the row and column.
//! * [`Issue`]: the table loaded, but a cross-reference or a convention check
//!   found something wrong (a feat that points past the end of `feat`, a class
//!   whose saving-throw table is too short). Issues never stop a load; they are
//!   what `rules check` counts.

use std::fmt;

use cotoroid_formats::twoda::TwoDaError;

/// A table-level failure. Never a panic.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum RulesError {
    /// No provider in the stack holds the table.
    #[error("table `{table}` is missing")]
    MissingTable {
        /// The table (resref without extension).
        table: String,
    },
    /// The resource layer failed while reading the table.
    #[error("table `{table}` could not be read: {message}")]
    Resource {
        /// The table.
        table: String,
        /// The resource error, rendered.
        message: String,
    },
    /// The bytes are not a 2DA.
    #[error("table `{table}` is not a valid 2DA: {source}")]
    Parse {
        /// The table.
        table: String,
        /// The 2DA reader's error.
        source: TwoDaError,
    },
    /// A column the loader requires is absent.
    #[error("table `{table}` has no column `{column}`")]
    MissingColumn {
        /// The table.
        table: String,
        /// The column (lowercase).
        column: String,
    },
    /// A cell is not a value of the type its column needs.
    #[error("table `{table}` row {row} column `{column}`: `{value}` is not {expected}")]
    BadCell {
        /// The table.
        table: String,
        /// Zero-based row index.
        row: usize,
        /// The column (lowercase).
        column: String,
        /// The cell text.
        value: String,
        /// What was expected, for example `an integer`.
        expected: &'static str,
    },
    /// A cell the loader requires is blank (`****`).
    #[error("table `{table}` row {row} column `{column}` is blank but a value is required")]
    BlankCell {
        /// The table.
        table: String,
        /// Zero-based row index.
        row: usize,
        /// The column (lowercase).
        column: String,
    },
}

impl RulesError {
    /// The table the error is about.
    #[must_use]
    pub fn table(&self) -> &str {
        match self {
            Self::MissingTable { table }
            | Self::Resource { table, .. }
            | Self::Parse { table, .. }
            | Self::MissingColumn { table, .. }
            | Self::BadCell { table, .. }
            | Self::BlankCell { table, .. } => table,
        }
    }

    /// A short stable class name for counting.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Self::MissingTable { .. } => "missing-table",
            Self::Resource { .. } => "resource-error",
            Self::Parse { .. } => "malformed-2da",
            Self::MissingColumn { .. } => "missing-column",
            Self::BadCell { .. } => "bad-cell",
            Self::BlankCell { .. } => "blank-cell",
        }
    }
}

/// How serious an [`Issue`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    /// Worth knowing, probably fine.
    Note,
    /// Suspicious; the calculation using it may be wrong.
    Warning,
    /// A broken reference or a missing piece: a calculation using it fails.
    Error,
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Note => "note",
            Self::Warning => "warning",
            Self::Error => "error",
        })
    }
}

/// What kind of check produced an [`Issue`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum IssueCode {
    /// A class's per-level table has fewer rows than the level cap.
    ClassTableShort,
    /// A class's code has no column in a shared table (`feat`, `skills`,
    /// `featgain`, `classpowergain`, `acbonus`).
    ClassColumnMissing,
    /// A row index in a cell is outside the table it refers to.
    UnresolvedReference,
    /// A row refers to itself.
    SelfReference,
    /// A per-level table is not in ascending level order.
    LevelOrder,
    /// The experience thresholds are not strictly ascending.
    ExperienceOrder,
    /// A value outside the range the formulas can use.
    ValueRange,
}

impl IssueCode {
    /// Stable lowercase name used in reports.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::ClassTableShort => "class-table-short",
            Self::ClassColumnMissing => "class-column-missing",
            Self::UnresolvedReference => "unresolved-reference",
            Self::SelfReference => "self-reference",
            Self::LevelOrder => "level-order",
            Self::ExperienceOrder => "experience-order",
            Self::ValueRange => "value-range",
        }
    }
}

impl fmt::Display for IssueCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// A validation finding. Content-free: it names tables, rows and columns, not
/// cell values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    /// How serious.
    pub severity: Severity,
    /// What kind of check.
    pub code: IssueCode,
    /// The table the finding is in.
    pub table: String,
    /// Zero-based row, when it is about one row.
    pub row: Option<usize>,
    /// The column, when it is about one column.
    pub column: Option<String>,
    /// Human-readable detail (no cell contents beyond numbers).
    pub message: String,
}

impl fmt::Display for Issue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {} in `{}`", self.severity, self.code, self.table)?;
        if let Some(row) = self.row {
            write!(f, " row {row}")?;
        }
        if let Some(column) = &self.column {
            write!(f, " column `{column}`")?;
        }
        write!(f, ": {}", self.message)
    }
}

/// Why a pure calculation could not be answered.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum CalcError {
    /// The class id is not a row of `classes`.
    #[error("class {0} is not a row of `classes`")]
    UnknownClass(u32),
    /// A table (or column) the class needs was not loaded.
    #[error("`{what}` needed by class {class} is not loaded")]
    NotLoaded {
        /// The class row.
        class: u32,
        /// The table or `table.column`.
        what: String,
    },
    /// A level is outside what a table covers.
    #[error("level {level} is outside `{table}` (covers 1..={max})")]
    LevelOutOfRange {
        /// The table.
        table: String,
        /// The requested level.
        level: u32,
        /// The highest level the table covers.
        max: u32,
    },
    /// The experience table has no usable rows.
    #[error("the experience table is empty")]
    NoExperienceTable,
    /// A value is not usable in the formula (for example a die of 0 sides).
    #[error("{0}")]
    Invalid(String),
}
