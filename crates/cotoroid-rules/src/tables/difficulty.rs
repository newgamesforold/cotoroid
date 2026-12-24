// SPDX-License-Identifier: GPL-3.0-or-later

//! `difficultyopt.2da`: the damage multiplier of
//! each difficulty setting. Row 0 is Easy, 1 Normal, 2 Difficult, 3 the
//! default; the `multiplier` column is a decimal such as `0.5`.
//!
//! The multiplier is held as an integer per-mille (`500`, `1000`, `1500`) so
//! the simulation never touches a float (ADR-0006). The table is optional: a
//! missing table, a missing row or a cell that is not a non-negative decimal
//! reads as `1.0`, and a malformed table is never a load error.

use crate::cell::parse_milli;
use crate::sheet::Sheet;

/// The multiplier a setting takes when the table gives none, per-mille.
pub const NEUTRAL_PERMILLE: i32 = 1000;

/// A `multiplier` cell as an exact per-mille value: a non-negative decimal.
/// `None` for anything else (garbage, a negative number, an overflow); never
/// panics.
#[must_use]
pub fn parse_permille(text: &str) -> Option<i32> {
    parse_milli(text).filter(|v| *v >= 0)
}

/// The per-mille multiplier of each row of `difficultyopt.2da`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DifficultyOptions {
    rows: Vec<Option<i32>>,
}

impl DifficultyOptions {
    /// The options from rows of per-mille values (`None` for a row without
    /// one); tests and tools.
    #[must_use]
    pub fn from_rows(rows: Vec<Option<i32>>) -> Self {
        Self { rows }
    }

    /// Whether no table was read.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// The multiplier of `row` in per-mille; [`NEUTRAL_PERMILLE`] when the
    /// table or the row is missing or the cell does not parse.
    #[must_use]
    pub fn permille(&self, row: usize) -> i32 {
        self.rows
            .get(row)
            .copied()
            .flatten()
            .unwrap_or(NEUTRAL_PERMILLE)
    }
}

/// Reads the table leniently (never fails).
pub(crate) fn load(sheet: &Sheet<'_>) -> DifficultyOptions {
    let rows = (0..sheet.rows())
        .map(|row| sheet.text(row, "multiplier").and_then(parse_permille))
        .collect();
    DifficultyOptions { rows }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::table;

    #[test]
    fn permille_parser_accepts_decimals() {
        assert_eq!(parse_permille("0.5"), Some(500));
        assert_eq!(parse_permille("1.0"), Some(1000));
        assert_eq!(parse_permille("1.5"), Some(1500));
        assert_eq!(parse_permille("1"), Some(1000));
        assert_eq!(parse_permille(" 1.5 "), Some(1500));
    }

    #[test]
    fn permille_parser_rejects_garbage() {
        for bad in [
            "",
            "abc",
            "-0.5",
            "1e3",
            "nan",
            "1.2.3",
            "0x10",
            "99999999999999",
        ] {
            assert_eq!(parse_permille(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn rows_read_and_missing_rows_are_neutral() {
        let t = table(
            &["name", "desc", "multiplier"],
            &[
                &["1", "2", "0.5"],
                &["1", "2", "1.0"],
                &["1", "2", "1.5"],
                &["1", "2", "junk"],
            ],
        );
        let options = load(&Sheet::new("difficultyopt", &t));
        assert_eq!(options.permille(0), 500);
        assert_eq!(options.permille(1), 1000);
        assert_eq!(options.permille(2), 1500);
        assert_eq!(options.permille(3), NEUTRAL_PERMILLE);
        assert_eq!(options.permille(9), NEUTRAL_PERMILLE);
        assert_eq!(DifficultyOptions::default().permille(0), NEUTRAL_PERMILLE);
    }
}
