// SPDX-License-Identifier: GPL-3.0-or-later

//! The perception ranges of `ranges.2da` (ADR-0024 decision 3).
//!
//! A row of `ranges.2da` has a `primaryrange` (sight) and a
//! `secondaryrange` (hearing) in metres. A creature takes its row from, in
//! this order: the `PerceptionRange` field of its template (reone and
//! KotOR.js read it), the `perceptiondist` column of its `appearance.2da`
//! row, the row labelled [`DEFAULT_RANGE_LABEL`]. The player takes the row
//! labelled [`PLAYER_RANGE_LABEL`].

use cotoroid_formats::twoda::TwoDa;

/// Label of the row used when neither the template nor the appearance names
/// a row (KotOR.js falls back to the row of that number).
pub const DEFAULT_RANGE_LABEL: &str = "percepRngDefault";
/// Label of the row the player uses (**provisional**: no reference
/// engine gives the player its own row).
pub const PLAYER_RANGE_LABEL: &str = "percepRngPlayer";

/// Metres to millimetres, exactly: `[-]digits[.digits]`, extra decimals
/// beyond the third rounded half up. `None` for anything else, and for
/// values above 1000 km.
#[must_use]
pub fn parse_metres_mm(text: &str) -> Option<i64> {
    let t = text.trim();
    let (negative, t) = match t.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, t),
    };
    let (whole, frac) = t.split_once('.').unwrap_or((t, ""));
    if whole.is_empty() && frac.is_empty() {
        return None;
    }
    if !whole.bytes().all(|b| b.is_ascii_digit()) || !frac.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let whole: i64 = if whole.is_empty() {
        0
    } else {
        whole.parse().ok()?
    };
    if whole > 1_000_000 {
        return None;
    }
    let mut digits = frac.bytes().map(|b| i64::from(b - b'0'));
    let mut mm = 0;
    for _ in 0..3 {
        mm = mm * 10 + digits.next().unwrap_or(0);
    }
    if digits.next().is_some_and(|d| d >= 5) {
        mm += 1;
    }
    let total = whole * 1000 + mm;
    Some(if negative { -total } else { total })
}

/// One row of `ranges.2da`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RangeRow {
    /// Lowercase label.
    pub label: String,
    /// Sight range in millimetres (0 when the cell is empty).
    pub primary_mm: i64,
    /// Hearing range in millimetres (0 when the cell is empty).
    pub secondary_mm: i64,
}

/// `ranges.2da`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RangeTable {
    rows: Vec<RangeRow>,
}

impl RangeTable {
    /// Reads the table (`primaryrange`, `secondaryrange`, metres).
    #[must_use]
    pub fn from_twoda(table: &TwoDa) -> Self {
        let rows = (0..table.row_count())
            .map(|row| {
                let cell = |name: &str| {
                    table
                        .cell_by_name(row, name)
                        .and_then(parse_metres_mm)
                        .unwrap_or(0)
                };
                RangeRow {
                    label: table
                        .cell_by_name(row, "label")
                        .unwrap_or("")
                        .trim()
                        .to_ascii_lowercase(),
                    primary_mm: cell("primaryrange"),
                    secondary_mm: cell("secondaryrange"),
                }
            })
            .collect();
        Self { rows }
    }

    /// A table from explicit rows (tests).
    #[must_use]
    pub fn from_rows(rows: Vec<RangeRow>) -> Self {
        Self { rows }
    }

    /// The row `index`.
    #[must_use]
    pub fn get(&self, index: i64) -> Option<&RangeRow> {
        self.rows.get(usize::try_from(index).ok()?)
    }

    /// The index of the row with this label (ASCII case-insensitive).
    #[must_use]
    pub fn index_of(&self, label: &str) -> Option<usize> {
        self.rows
            .iter()
            .position(|r| r.label.eq_ignore_ascii_case(label))
    }

    /// Number of rows.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// No rows.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}

/// Where a creature's range row came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RangeSource {
    /// The template's `PerceptionRange`.
    Template,
    /// The appearance row's `perceptiondist`.
    Appearance,
    /// The default row.
    Default,
    /// The player's row.
    Player,
    /// No usable row: the creature perceives nothing.
    None,
}

impl RangeSource {
    /// A stable name for reports.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Template => "template",
            Self::Appearance => "appearance",
            Self::Default => "default",
            Self::Player => "player",
            Self::None => "none",
        }
    }
}

/// `ranges.2da` row of the party leader.
pub const LEADER_RANGE_ROW: i64 = 12;
/// Row of a party follower.
pub const FOLLOWER_RANGE_ROW: i64 = 11;
/// Row that replaces the ranges of a non-leader in combat.
pub const COMBAT_RANGE_ROW: i64 = 18;

/// The `(sight, hearing)` ranges the party rules use, in millimetres;
/// `None` where the table lacks the row (the creature keeps its own).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PartyRanges {
    /// Row 12: the party leader.
    pub leader: Option<(i64, i64)>,
    /// Row 11: the other party members.
    pub follower: Option<(i64, i64)>,
    /// Row 18: a non-leader in combat.
    pub combat: Option<(i64, i64)>,
}

impl PartyRanges {
    /// Nothing set.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.leader.is_none() && self.follower.is_none() && self.combat.is_none()
    }
}

impl RangeTable {
    /// The party rows of the table.
    #[must_use]
    pub fn party_ranges(&self) -> PartyRanges {
        let row = |i: i64| self.get(i).map(|r| (r.primary_mm, r.secondary_mm));
        PartyRanges {
            leader: row(LEADER_RANGE_ROW),
            follower: row(FOLLOWER_RANGE_ROW),
            combat: row(COMBAT_RANGE_ROW),
        }
    }

    /// The `(sight, hearing)` ranges in millimetres of a creature and where
    /// they came from. `template` and `appearance` are the row numbers the
    /// content gives (if any); a number the table does not have falls
    /// through to the next source.
    #[must_use]
    pub fn for_creature(
        &self,
        template: Option<i64>,
        appearance: Option<i64>,
    ) -> (i64, i64, RangeSource) {
        let pick = |index: i64, source: RangeSource| {
            self.get(index)
                .map(|r| (r.primary_mm, r.secondary_mm, source))
        };
        template
            .and_then(|i| pick(i, RangeSource::Template))
            .or_else(|| appearance.and_then(|i| pick(i, RangeSource::Appearance)))
            .or_else(|| {
                let i = i64::try_from(self.index_of(DEFAULT_RANGE_LABEL)?).ok()?;
                pick(i, RangeSource::Default)
            })
            .unwrap_or((0, 0, RangeSource::None))
    }

    /// The `(sight, hearing)` ranges of the player.
    #[must_use]
    pub fn for_player(&self) -> (i64, i64, RangeSource) {
        self.index_of(PLAYER_RANGE_LABEL)
            .and_then(|i| self.rows.get(i))
            .map_or((0, 0, RangeSource::None), |r| {
                (r.primary_mm, r.secondary_mm, RangeSource::Player)
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metres_parse_exactly() {
        assert_eq!(parse_metres_mm("10"), Some(10_000));
        assert_eq!(parse_metres_mm("2.25"), Some(2_250));
        assert_eq!(parse_metres_mm("30.0"), Some(30_000));
        assert_eq!(parse_metres_mm("0.5"), Some(500));
        assert_eq!(parse_metres_mm(".5"), Some(500));
        assert_eq!(parse_metres_mm("1.0005"), Some(1_001));
        assert_eq!(parse_metres_mm("1.0004"), Some(1_000));
        assert_eq!(parse_metres_mm("-1.5"), Some(-1_500));
        assert_eq!(parse_metres_mm(" 7 "), Some(7_000));
        for bad in ["", ".", "abc", "1,5", "1.x", "--1", "9999999999999", "****"] {
            assert_eq!(parse_metres_mm(bad), None, "{bad:?}");
        }
    }

    fn table() -> RangeTable {
        RangeTable::from_rows(vec![
            RangeRow {
                label: "short".into(),
                primary_mm: 10_000,
                secondary_mm: 5_000,
            },
            RangeRow {
                label: "percepRngDefault".to_ascii_lowercase(),
                primary_mm: 20_000,
                secondary_mm: 20_000,
            },
            RangeRow {
                label: "percepRngPlayer".to_ascii_lowercase(),
                primary_mm: 250_000,
                secondary_mm: 20_000,
            },
        ])
    }

    #[test]
    fn the_row_comes_from_the_template_then_the_appearance_then_the_default() {
        let t = table();
        assert_eq!(
            t.for_creature(Some(0), Some(1)),
            (10_000, 5_000, RangeSource::Template)
        );
        assert_eq!(
            t.for_creature(None, Some(0)),
            (10_000, 5_000, RangeSource::Appearance)
        );
        assert_eq!(
            t.for_creature(None, None),
            (20_000, 20_000, RangeSource::Default)
        );
        // A row the table lacks falls through.
        assert_eq!(
            t.for_creature(Some(99), Some(0)),
            (10_000, 5_000, RangeSource::Appearance)
        );
        assert_eq!(
            t.for_creature(Some(-1), Some(99)),
            (20_000, 20_000, RangeSource::Default)
        );
        assert_eq!(t.for_player(), (250_000, 20_000, RangeSource::Player));
    }

    #[test]
    fn a_table_without_the_labels_perceives_nothing() {
        let t = RangeTable::from_rows(vec![RangeRow {
            label: "x".into(),
            primary_mm: 1,
            secondary_mm: 1,
        }]);
        assert_eq!(t.for_creature(None, None), (0, 0, RangeSource::None));
        assert_eq!(t.for_player(), (0, 0, RangeSource::None));
        assert_eq!(
            RangeTable::default().for_creature(Some(0), None).2,
            RangeSource::None
        );
    }

    #[test]
    fn the_table_reads_the_columns_and_empty_cells_are_zero() {
        let mut t = TwoDa::new(vec![
            "label".into(),
            "primaryrange".into(),
            "secondaryrange".into(),
        ]);
        t.push_row(vec![Some("A".into()), Some("2.25".into()), None]);
        let r = RangeTable::from_twoda(&t);
        assert_eq!(
            r.get(0).map(|x| (x.primary_mm, x.secondary_mm)),
            Some((2_250, 0))
        );
        assert_eq!(r.index_of("a"), Some(0));
        assert!(r.get(1).is_none());
    }
}
