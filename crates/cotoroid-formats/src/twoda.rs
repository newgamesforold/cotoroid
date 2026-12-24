// SPDX-License-Identifier: GPL-3.0-or-later

//! 2DA tables.
//!
//! Two on-disk shapes exist:
//!
//! * **Binary `2DA V2.b`** (what KotOR ships): read and write.
//! * **Text `2DA V2.0`**: read only. Only xoreos documents this shape, so it
//!   is implemented from that single reference; see `specs/formats/2da.md`.
//!
//! The in-memory model is shape independent: column names, row labels and
//! cells that are either a string or empty (`None`). In both shapes an empty
//! cell is spelled `****` (text) or as an empty string / `****` (binary); the
//! reader maps both to `None`.
//!
//! See `specs/formats/2da.md` for the byte layout and for the points where the
//! reference implementations disagree.

use std::collections::BTreeMap;

use crate::text;

/// Most columns accepted.
pub const MAX_COLUMNS: usize = 4096;
/// Most rows accepted.
pub const MAX_ROWS: usize = 1 << 20;
/// Largest cell-data segment a binary 2DA can address (offsets are `u16`).
pub const MAX_DATA_SIZE: usize = 0xFFFF;
/// Spelling of an empty cell in text 2DAs, also accepted in binary ones.
pub const EMPTY_CELL: &str = "****";

/// Fixed part of the memory budget: reading may materialise this many cell
/// bytes regardless of input size.
const BUDGET_BASE: usize = 1 << 20;
/// Per-input-byte part of the budget. Binary 2DAs deduplicate cell strings,
/// so the decoded size can legitimately exceed the file size.
const BUDGET_PER_INPUT_BYTE: usize = 64;

/// Errors from reading or writing a 2DA.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum TwoDaError {
    /// The input does not start with a 2DA signature.
    #[error("not a 2DA file (bad signature)")]
    BadSignature,
    /// The version tag is neither `V2.b` nor `V2.0`.
    #[error("unsupported 2DA version {0:?}")]
    UnsupportedVersion([u8; 4]),
    /// The input ends before the named part is complete.
    #[error("2DA truncated while reading {what} at offset {offset}")]
    Truncated {
        /// What was being read.
        what: &'static str,
        /// Byte offset where the data ran out.
        offset: usize,
    },
    /// A binary 2DA header is malformed.
    #[error("malformed 2DA: {0}")]
    Malformed(&'static str),
    /// More columns than [`MAX_COLUMNS`].
    #[error("too many columns (limit {MAX_COLUMNS})")]
    TooManyColumns,
    /// More rows than [`MAX_ROWS`], or a row count that cannot fit in the input.
    #[error("row count {0} is out of range for this input")]
    BadRowCount(u64),
    /// A cell offset points outside the data segment.
    #[error("cell {cell} has offset {offset} outside the data segment of {size} bytes")]
    CellOffsetOutOfRange {
        /// Row-major cell index.
        cell: usize,
        /// The offending offset.
        offset: usize,
        /// Size of the data segment.
        size: usize,
    },
    /// A cell string has no terminating NUL inside the data segment.
    #[error("cell {cell} is not NUL-terminated inside the data segment")]
    UnterminatedCell {
        /// Row-major cell index.
        cell: usize,
    },
    /// The decoded content would exceed the memory budget for this input.
    #[error("decoded content exceeds the memory budget for this input")]
    BudgetExceeded,
    /// A row in the model does not have one cell per column (writer).
    #[error("row {row} has {got} cells but there are {expected} columns")]
    RowWidthMismatch {
        /// Row index.
        row: usize,
        /// Number of columns.
        expected: usize,
        /// Number of cells in the row.
        got: usize,
    },
    /// A string cannot be represented in the file (writer).
    #[error("{what} cannot be written: {reason}")]
    Unwritable {
        /// Which string.
        what: &'static str,
        /// Why.
        reason: &'static str,
    },
    /// A cell is `Some("")` or `Some("****")`, which would re-read as empty (writer).
    #[error("cell in row {row}, column {column} is ambiguous with an empty cell")]
    AmbiguousCell {
        /// Row index.
        row: usize,
        /// Column index.
        column: usize,
    },
    /// The table does not fit the format's size fields (writer).
    #[error("table too large for the 2DA format: {0}")]
    TooLarge(&'static str),
}

/// One row of a [`TwoDa`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TwoDaRow {
    /// Row label as stored in the file (usually the decimal row index).
    pub label: String,
    /// One entry per column; `None` is an empty cell (`****`).
    pub cells: Vec<Option<String>>,
}

/// A 2DA table.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TwoDa {
    /// Column names in file order.
    pub columns: Vec<String>,
    /// Rows in file order.
    pub rows: Vec<TwoDaRow>,
}

impl TwoDa {
    /// An empty table with the given columns.
    #[must_use]
    pub fn new(columns: Vec<String>) -> Self {
        Self {
            columns,
            rows: Vec::new(),
        }
    }

    /// Append a row labelled with its index.
    pub fn push_row(&mut self, cells: Vec<Option<String>>) {
        let label = self.rows.len().to_string();
        self.rows.push(TwoDaRow { label, cells });
    }

    /// Number of rows.
    #[must_use]
    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    /// Number of columns.
    #[must_use]
    pub fn column_count(&self) -> usize {
        self.columns.len()
    }

    /// Index of the first column whose name equals `name`, ignoring ASCII case.
    #[must_use]
    pub fn column_index(&self, name: &str) -> Option<usize> {
        self.columns
            .iter()
            .position(|c| c.eq_ignore_ascii_case(name))
    }

    /// The cell at `(row, column)`. `None` if empty or out of range.
    #[must_use]
    pub fn cell(&self, row: usize, column: usize) -> Option<&str> {
        self.rows.get(row)?.cells.get(column)?.as_deref()
    }

    /// The cell at `row` in the column called `column` (ASCII case-insensitive).
    #[must_use]
    pub fn cell_by_name(&self, row: usize, column: &str) -> Option<&str> {
        self.cell(row, self.column_index(column)?)
    }

    /// Parse either shape, chosen by the version tag.
    ///
    /// # Errors
    ///
    /// Returns a [`TwoDaError`] if the input is not a well-formed 2DA. Never
    /// panics.
    pub fn parse(data: &[u8]) -> Result<Self, TwoDaError> {
        if data.len() < 8 || !(data.starts_with(b"2DA ") || data.starts_with(b"2DA\t")) {
            return Err(TwoDaError::BadSignature);
        }
        match &data[4..8] {
            b"V2.b" => Self::parse_binary(data),
            b"V2.0" => Self::parse_text(data),
            other => Err(TwoDaError::UnsupportedVersion([
                other[0], other[1], other[2], other[3],
            ])),
        }
    }

    /// Parse a binary `2DA V2.b`.
    ///
    /// # Errors
    ///
    /// Returns a [`TwoDaError`] on any malformed input. Never panics.
    pub fn parse_binary(data: &[u8]) -> Result<Self, TwoDaError> {
        let mut r = Cursor::new(data);
        let head = r.take(9, "header")?;
        if !(head.starts_with(b"2DA ") || head.starts_with(b"2DA\t")) {
            return Err(TwoDaError::BadSignature);
        }
        if &head[4..8] != b"V2.b" {
            return Err(TwoDaError::UnsupportedVersion([
                head[4], head[5], head[6], head[7],
            ]));
        }
        if head[8] != b'\n' {
            return Err(TwoDaError::Malformed(
                "header is not terminated by a newline",
            ));
        }

        let mut budget = Budget::new(data.len());

        // Column names: each terminated by a tab (or, in some shipped files, by
        // a NUL, which xoreos accepts: see specs/formats/2da.md); the list ends
        // with one more NUL.
        let mut columns = Vec::new();
        loop {
            if r.peek("column list")? == 0 {
                r.advance(1);
                break;
            }
            if columns.len() >= MAX_COLUMNS {
                return Err(TwoDaError::TooManyColumns);
            }
            let raw = r.take_until_tab_or_nul("column name")?;
            budget.spend(raw.len())?;
            columns.push(text::decode(raw));
        }

        let row_count_raw = r.u32("row count")?;
        let bad_rows = TwoDaError::BadRowCount(u64::from(row_count_raw));
        let row_count = usize::try_from(row_count_raw).map_err(|_| bad_rows.clone())?;
        // Every row label occupies at least its tab byte.
        if row_count > MAX_ROWS || row_count > r.remaining() {
            return Err(bad_rows);
        }
        let cell_count = row_count
            .checked_mul(columns.len())
            .ok_or_else(|| bad_rows.clone())?;

        let mut labels = Vec::with_capacity(row_count);
        for _ in 0..row_count {
            let raw = r.take_until_tab_or_nul("row label")?;
            budget.spend(raw.len())?;
            labels.push(text::decode(raw));
        }

        // Cell offsets, then the data size, then the data segment.
        let offsets_len = cell_count.checked_mul(2).ok_or(bad_rows)?;
        let offset_bytes = r.take(offsets_len, "cell offsets")?;

        // The stored size is not trusted: released mods write 0, a size too
        // small (TSLPatcher appends text and keeps the old size) or one too
        // large. The cell data is the rest of the file, and each offset is
        // checked against it. Some writers omit the field for tables without
        // cells.
        if cell_count > 0 || r.remaining() > 0 {
            r.u16("data size")?;
        }
        let segment = r.take(r.remaining(), "cell data")?;

        let mut rows = Vec::with_capacity(row_count);
        for (row_index, label) in labels.into_iter().enumerate() {
            let mut cells = Vec::with_capacity(columns.len());
            for column in 0..columns.len() {
                let cell = row_index * columns.len() + column;
                let at = cell * 2;
                let offset =
                    usize::from(u16::from_le_bytes([offset_bytes[at], offset_bytes[at + 1]]));
                if offset >= segment.len() {
                    return Err(TwoDaError::CellOffsetOutOfRange {
                        cell,
                        offset,
                        size: segment.len(),
                    });
                }
                let tail = &segment[offset..];
                let end = tail
                    .iter()
                    .position(|&b| b == 0)
                    .ok_or(TwoDaError::UnterminatedCell { cell })?;
                budget.spend(end)?;
                cells.push(cell_from_bytes(&tail[..end]));
            }
            rows.push(TwoDaRow { label, cells });
        }

        Ok(Self { columns, rows })
    }

    /// Parse a text `2DA V2.0`.
    ///
    /// Shape (from xoreos): the signature line; a default-value line (may be
    /// empty; its content is ignored); a header line of column names; then one
    /// line per row whose first token is a label and whose remaining tokens are
    /// the cells. Tokens are separated by spaces or tabs and may be quoted with
    /// `"`. `\r` is ignored and blank lines are skipped. Missing cells are
    /// empty; surplus cells are ignored.
    ///
    /// # Errors
    ///
    /// Returns a [`TwoDaError`] on any malformed input. Never panics.
    pub fn parse_text(data: &[u8]) -> Result<Self, TwoDaError> {
        if data.len() < 8 || !(data.starts_with(b"2DA ") || data.starts_with(b"2DA\t")) {
            return Err(TwoDaError::BadSignature);
        }
        if &data[4..8] != b"V2.0" {
            return Err(TwoDaError::UnsupportedVersion([
                data[4], data[5], data[6], data[7],
            ]));
        }
        let mut budget = Budget::new(data.len());
        let mut lines = data.split(|&b| b == b'\n');
        // Signature line: the rest of it is garbage by convention.
        lines.next();
        // Default line: always consumed, content ignored.
        lines.next();

        let mut columns: Option<Vec<String>> = None;
        let mut rows: Vec<TwoDaRow> = Vec::new();
        for line in lines {
            let tokens = tokenize_line(line);
            if tokens.is_empty() {
                continue;
            }
            if let Some(cols) = &columns {
                if rows.len() >= MAX_ROWS {
                    return Err(TwoDaError::BadRowCount(
                        u64::try_from(rows.len()).unwrap_or(u64::MAX),
                    ));
                }
                let mut iter = tokens.into_iter();
                let label_bytes = iter.next().unwrap_or_default();
                budget.spend(label_bytes.len())?;
                let label = text::decode(&label_bytes);
                let mut cells = Vec::with_capacity(cols.len());
                for _ in 0..cols.len() {
                    if let Some(t) = iter.next() {
                        budget.spend(t.len())?;
                        cells.push(cell_from_bytes(&t));
                    } else {
                        cells.push(None);
                    }
                }
                rows.push(TwoDaRow { label, cells });
            } else {
                if tokens.len() > MAX_COLUMNS {
                    return Err(TwoDaError::TooManyColumns);
                }
                let mut names = Vec::with_capacity(tokens.len());
                for t in tokens {
                    budget.spend(t.len())?;
                    names.push(text::decode(&t));
                }
                columns = Some(names);
            }
        }
        Ok(Self {
            columns: columns.unwrap_or_default(),
            rows,
        })
    }

    /// Serialise as binary `2DA V2.b`.
    ///
    /// Layout: header, tab-terminated column names plus a NUL, row count,
    /// tab-terminated row labels, `u16` cell offsets, `u16` data size, then the
    /// NUL-terminated cell strings, deduplicated and stored in order of first
    /// use (row-major). Empty cells are stored as the empty string.
    ///
    /// # Errors
    ///
    /// Returns a [`TwoDaError`] if a row has the wrong width, a string cannot be
    /// encoded or contains a separator, a cell is ambiguous with an empty cell,
    /// or the table exceeds the format's size fields.
    pub fn to_binary(&self) -> Result<Vec<u8>, TwoDaError> {
        let mut out = Vec::new();
        out.extend_from_slice(b"2DA V2.b\n");
        for name in &self.columns {
            out.extend_from_slice(&encode_checked(name, "column name", &[b'\t', 0])?);
            out.push(b'\t');
        }
        out.push(0);
        let row_count =
            u32::try_from(self.rows.len()).map_err(|_| TwoDaError::TooLarge("row count"))?;
        out.extend_from_slice(&row_count.to_le_bytes());
        for row in &self.rows {
            out.extend_from_slice(&encode_checked(&row.label, "row label", &[b'\t', 0])?);
            out.push(b'\t');
        }

        let mut seen: BTreeMap<Vec<u8>, u16> = BTreeMap::new();
        let mut segment: Vec<u8> = Vec::new();
        let mut offsets: Vec<u16> = Vec::with_capacity(self.rows.len() * self.columns.len());
        for (r, row) in self.rows.iter().enumerate() {
            if row.cells.len() != self.columns.len() {
                return Err(TwoDaError::RowWidthMismatch {
                    row: r,
                    expected: self.columns.len(),
                    got: row.cells.len(),
                });
            }
            for (c, cell) in row.cells.iter().enumerate() {
                let bytes = match cell {
                    None => Vec::new(),
                    Some(s) if s.is_empty() || s == EMPTY_CELL => {
                        return Err(TwoDaError::AmbiguousCell { row: r, column: c });
                    }
                    Some(s) => encode_checked(s, "cell", &[0])?,
                };
                let offset = if let Some(&o) = seen.get(&bytes) {
                    o
                } else {
                    let o = u16::try_from(segment.len())
                        .map_err(|_| TwoDaError::TooLarge("cell data exceeds 65535 bytes"))?;
                    segment.extend_from_slice(&bytes);
                    segment.push(0);
                    seen.insert(bytes, o);
                    o
                };
                offsets.push(offset);
            }
        }
        for o in offsets {
            out.extend_from_slice(&o.to_le_bytes());
        }
        let size = u16::try_from(segment.len())
            .map_err(|_| TwoDaError::TooLarge("cell data exceeds 65535 bytes"))?;
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&segment);
        Ok(out)
    }
}

fn encode_checked(s: &str, what: &'static str, forbidden: &[u8]) -> Result<Vec<u8>, TwoDaError> {
    let bytes = text::encode(s).map_err(|_| TwoDaError::Unwritable {
        what,
        reason: "not representable in Windows-1252",
    })?;
    if bytes.iter().any(|b| forbidden.contains(b)) {
        return Err(TwoDaError::Unwritable {
            what,
            reason: "contains a separator byte",
        });
    }
    Ok(bytes)
}

fn cell_from_bytes(raw: &[u8]) -> Option<String> {
    if raw.is_empty() || raw == EMPTY_CELL.as_bytes() {
        None
    } else {
        Some(text::decode(raw))
    }
}

/// Split a text-2DA line into tokens. Space and tab separate tokens, `"`
/// toggles quoting, `\r` is dropped.
fn tokenize_line(line: &[u8]) -> Vec<Vec<u8>> {
    let mut tokens = Vec::new();
    let mut current: Vec<u8> = Vec::new();
    let mut in_token = false;
    let mut quoted = false;
    for &b in line {
        match b {
            b'\r' => {}
            b'"' => {
                quoted = !quoted;
                in_token = true;
            }
            b' ' | b'\t' if !quoted => {
                if in_token {
                    tokens.push(std::mem::take(&mut current));
                    in_token = false;
                }
            }
            _ => {
                current.push(b);
                in_token = true;
            }
        }
    }
    if in_token {
        tokens.push(current);
    }
    tokens
}

/// Bounds the total decoded size relative to the input.
struct Budget {
    left: usize,
}

impl Budget {
    fn new(input_len: usize) -> Self {
        Self {
            left: BUDGET_BASE.saturating_add(input_len.saturating_mul(BUDGET_PER_INPUT_BYTE)),
        }
    }

    fn spend(&mut self, n: usize) -> Result<(), TwoDaError> {
        // Count a per-item overhead too so millions of empty items are bounded.
        let cost = n.saturating_add(8);
        self.left = self
            .left
            .checked_sub(cost)
            .ok_or(TwoDaError::BudgetExceeded)?;
        Ok(())
    }
}

/// A bounds-checked byte cursor.
struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn remaining(&self) -> usize {
        self.data.len() - self.pos
    }

    fn advance(&mut self, n: usize) {
        self.pos = self.pos.saturating_add(n).min(self.data.len());
    }

    fn peek(&self, what: &'static str) -> Result<u8, TwoDaError> {
        self.data
            .get(self.pos)
            .copied()
            .ok_or(TwoDaError::Truncated {
                what,
                offset: self.pos,
            })
    }

    fn take(&mut self, n: usize, what: &'static str) -> Result<&'a [u8], TwoDaError> {
        if n > self.remaining() {
            return Err(TwoDaError::Truncated {
                what,
                offset: self.data.len(),
            });
        }
        let s = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }

    /// Take bytes up to (and consume) the first TAB or NUL; the separator is
    /// not returned. Column names and row labels may end in either.
    fn take_until_tab_or_nul(&mut self, what: &'static str) -> Result<&'a [u8], TwoDaError> {
        let rest = &self.data[self.pos..];
        let end = rest
            .iter()
            .position(|&b| b == b'\t' || b == 0)
            .ok_or(TwoDaError::Truncated {
                what,
                offset: self.data.len(),
            })?;
        self.pos += end + 1;
        Ok(&rest[..end])
    }

    fn u32(&mut self, what: &'static str) -> Result<u32, TwoDaError> {
        let b = self.take(4, what)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn u16(&mut self, what: &'static str) -> Result<u16, TwoDaError> {
        let b = self.take(2, what)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }
}
