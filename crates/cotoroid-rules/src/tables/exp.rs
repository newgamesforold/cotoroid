// SPDX-License-Identifier: GPL-3.0-or-later

//! `exptable.2da` (experience needed per level) and `xptable.2da` (experience
//! awarded for a challenge rating at a party level).

use std::collections::BTreeMap;

use crate::error::RulesError;
use crate::sheet::Sheet;

/// One row of `exptable`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct ExpEntry {
    /// The `level` column.
    pub level: i32,
    /// The `xp` column: experience needed to **reach** `level`. `i64` because
    /// the table may spell a sentinel in hex.
    pub xp: i64,
}

/// The `exptable` table, in row order.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct ExpTable {
    entries: Vec<ExpEntry>,
}

impl ExpTable {
    /// Builds a table from entries (tests, tools).
    #[must_use]
    pub fn from_entries(entries: Vec<ExpEntry>) -> Self {
        Self { entries }
    }

    /// The rows.
    #[must_use]
    pub fn entries(&self) -> &[ExpEntry] {
        &self.entries
    }

    /// Experience needed to reach `level`: the first row whose `level` column
    /// equals it.
    #[must_use]
    pub fn xp_for_level(&self, level: u32) -> Option<i64> {
        let level = i32::try_from(level).ok()?;
        self.entries.iter().find(|e| e.level == level).map(|e| e.xp)
    }

    /// The highest level named by the table (0 when empty).
    #[must_use]
    pub fn last_level(&self) -> u32 {
        self.entries
            .iter()
            .filter_map(|e| u32::try_from(e.level).ok())
            .max()
            .unwrap_or(0)
    }

    /// The first threshold above `xp` of a level in `1..=cap`, or `None` when
    /// `xp` has reached them all (a row past the cap is a
    /// sentinel).
    #[must_use]
    pub fn next_threshold(&self, xp: i64, cap: u32) -> Option<i64> {
        self.entries
            .iter()
            .filter(|e| u32::try_from(e.level).is_ok_and(|l| l >= 1 && l <= cap) && e.xp > xp)
            .map(|e| e.xp)
            .min()
    }

    /// The highest level in `1..=cap` whose threshold is at most `xp`. `None`
    /// when `xp` is below every threshold (including negative experience) or
    /// the table has no row at or below `cap`.
    #[must_use]
    pub fn level_for_xp(&self, xp: i64, cap: u32) -> Option<u32> {
        self.entries
            .iter()
            .filter_map(|e| u32::try_from(e.level).ok().map(|l| (l, e.xp)))
            .filter(|(level, threshold)| *level >= 1 && *level <= cap && *threshold <= xp)
            .map(|(level, _)| level)
            .max()
    }
}

#[cfg(test)]
mod next_threshold_tests {
    use super::*;

    #[test]
    fn the_first_threshold_above_stops_at_the_cap() {
        let table = ExpTable::from_entries(vec![
            ExpEntry { level: 1, xp: 0 },
            ExpEntry { level: 2, xp: 1000 },
            ExpEntry { level: 3, xp: 3000 },
            ExpEntry {
                level: 4,
                xp: 0xFFFF_FFFF,
            },
        ]);
        assert_eq!(table.next_threshold(0, 3), Some(1000));
        assert_eq!(table.next_threshold(1000, 3), Some(3000));
        assert_eq!(
            table.next_threshold(3000, 3),
            None,
            "the sentinel is past the cap"
        );
    }
}

pub(crate) fn load_exp(sheet: &Sheet<'_>) -> Result<ExpTable, RulesError> {
    sheet.need(&["level", "xp"])?;
    let mut entries = Vec::with_capacity(sheet.rows());
    for row in 0..sheet.rows() {
        let level = sheet.req_int(row, "level")?;
        let xp = sheet
            .int64(row, "xp")?
            .ok_or_else(|| RulesError::BlankCell {
                table: sheet.name.to_owned(),
                row,
                column: "xp".to_owned(),
            })?;
        entries.push(ExpEntry { level, xp });
    }
    Ok(ExpTable { entries })
}

/// The `xptable` table: experience awarded per challenge rating, by level.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct XpAwardTable {
    /// The `level` column of each row.
    pub levels: Vec<i32>,
    /// Challenge ratings that have a column (`c<N>`), ascending.
    pub challenge_ratings: Vec<u32>,
    /// `awards[row][i]` is the award at `challenge_ratings[i]` (`None` = blank).
    pub awards: Vec<Vec<Option<i32>>>,
}

impl XpAwardTable {
    /// The award for a challenge rating at a level.
    #[must_use]
    pub fn award(&self, level: u32, challenge_rating: u32) -> Option<i32> {
        let level = i32::try_from(level).ok()?;
        let row = self.levels.iter().position(|l| *l == level)?;
        let col = self
            .challenge_ratings
            .iter()
            .position(|c| *c == challenge_rating)?;
        *self.awards.get(row)?.get(col)?
    }

    /// The award for killing a creature of `challenge_rating` (the integer
    /// column: the rating rounded down) when the killer's experience level
    /// is `level` (ADR-0026 amendment 5), clamped to the table:
    /// a level above the last row reads the last row, a level below the
    /// first reads the first; a rating above the last column pays nothing
    /// (`None`: the column index is out of bounds). `None`
    /// also when the table is empty or the cell is blank.
    #[must_use]
    pub fn award_clamped(&self, level: u32, challenge_rating: u32) -> Option<i32> {
        let level = i32::try_from(level).unwrap_or(i32::MAX);
        let row = self
            .levels
            .iter()
            .enumerate()
            .filter(|(_, l)| **l <= level)
            .max_by_key(|(_, l)| **l)
            .or_else(|| self.levels.iter().enumerate().min_by_key(|(_, l)| **l))
            .map(|(i, _)| i)?;
        if self
            .challenge_ratings
            .iter()
            .max()
            .is_some_and(|last| challenge_rating > *last)
        {
            return None;
        }
        let col = self
            .challenge_ratings
            .iter()
            .enumerate()
            .filter(|(_, c)| **c <= challenge_rating)
            .max_by_key(|(_, c)| **c)
            .or_else(|| {
                self.challenge_ratings
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, c)| **c)
            })
            .map(|(i, _)| i)?;
        *self.awards.get(row)?.get(col)?
    }
}

pub(crate) fn load_xp_awards(sheet: &Sheet<'_>) -> Result<XpAwardTable, RulesError> {
    sheet.need(&["level"])?;
    // Columns named `c<N>` (KotOR I) or `<N>` (KotOR II): collect
    // (N -> column name), ascending by N.
    let mut by_cr: BTreeMap<u32, String> = BTreeMap::new();
    for column in &sheet.table.columns {
        let lower = column.to_ascii_lowercase();
        let digits = lower.strip_prefix('c').unwrap_or(&lower);
        if !digits.is_empty()
            && digits.bytes().all(|b| b.is_ascii_digit())
            && let Ok(n) = digits.parse::<u32>()
        {
            by_cr.entry(n).or_insert(lower);
        }
    }
    let mut levels = Vec::with_capacity(sheet.rows());
    let mut awards = Vec::with_capacity(sheet.rows());
    for row in 0..sheet.rows() {
        levels.push(sheet.req_int(row, "level")?);
        let mut cells = Vec::with_capacity(by_cr.len());
        for column in by_cr.values() {
            cells.push(sheet.int(row, column)?);
        }
        awards.push(cells);
    }
    Ok(XpAwardTable {
        levels,
        challenge_ratings: by_cr.keys().copied().collect(),
        awards,
    })
}

#[cfg(test)]
mod xp_award_column_tests {
    use super::*;
    use cotoroid_formats::twoda::{TwoDa, TwoDaRow};

    fn table(columns: &[&str], rows: &[&[&str]]) -> TwoDa {
        let mut t = TwoDa::new(columns.iter().map(|c| (*c).to_owned()).collect());
        for (i, cells) in rows.iter().enumerate() {
            t.rows.push(TwoDaRow {
                label: i.to_string(),
                cells: cells.iter().map(|c| Some((*c).to_owned())).collect(),
            });
        }
        t
    }

    #[test]
    fn kotor_two_names_the_rating_columns_by_number_alone() {
        // KotOR II's xptable: `level`, `0`, `1`, ... (KotOR I: `c0`, `c1`).
        let t = table(&["level", "0", "1", "2"], &[&["1", "100", "125", "150"]]);
        let awards = load_xp_awards(&Sheet::new("xptable", &t)).unwrap();
        assert_eq!(awards.challenge_ratings, vec![0, 1, 2]);
        assert_eq!(awards.award(1, 1), Some(125));
        let k1 = table(&["level", "c0", "c1"], &[&["1", "50", "75"]]);
        let awards = load_xp_awards(&Sheet::new("xptable", &k1)).unwrap();
        assert_eq!(awards.award(1, 1), Some(75));
        // `level` itself is no rating column.
        assert_eq!(awards.challenge_ratings, vec![0, 1]);
    }
}
