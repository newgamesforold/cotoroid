// SPDX-License-Identifier: GPL-3.0-or-later

//! `autobalance.2da` (KotOR II): how a creature of a multiplier set grows with
//! the main character's level (`specs/creature.md` section "Creature
//! balance", register `AB-`).
//!
//! The formulas were fitted to the creatures of 388 original saves (vitality,
//! defence, saves, Force points and the effective level, all exact) and agree
//! with what players measured in the running game, which is also the source of
//! the attack and damage rules the saves do not show.
//!
//! The game multiplies a level by a **32-bit float** and drops the fraction,
//! and the difference from the decimal shows: `0.65 * 20` is 12.9999995. The
//! simulation holds no floats (ADR-0006), so a cell is read as the exact value
//! of that float in units of 2^-32 and every product is integer arithmetic.
//!
//! The table is optional: KotOR I has none, and a missing table, row or cell
//! balances nothing.

use crate::sheet::Sheet;

/// 2^32, the unit of a [`Factor`].
const UNIT: f64 = 4_294_967_296.0;

/// A multiplier: the exact value of the game's 32-bit float, in units of
/// 2^-32. A float of at least 2^-9 (0.002) is represented exactly; the
/// smallest in the table is 0.065.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Factor(i64);

impl Factor {
    /// The factor a cell names: a finite, non-negative decimal up to 1,000.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let v: f32 = text.trim_ascii().parse().ok()?;
        if !v.is_finite() || !(0.0..=1_000.0).contains(&v) {
            return None;
        }
        // Exact: an `f32` times a power of two fits an `f64`, and the bound
        // above keeps it far inside `i64`.
        #[allow(clippy::cast_possible_truncation)]
        Some(Self((f64::from(v) * UNIT) as i64))
    }

    /// `trunc(self * n)` for a count of levels (a negative one counts as 0).
    #[must_use]
    pub fn times(self, n: i32) -> i32 {
        let product = i128::from(self.0) * i128::from(n.max(0));
        i32::try_from(product >> 32).unwrap_or(i32::MAX)
    }
}

/// One multiplier set.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BalanceSet {
    /// `vpmult`.
    pub vitality: Factor,
    /// `tohitmult`.
    pub attack: Factor,
    /// `armormult`.
    pub defence: Factor,
    /// `damagemult`.
    pub damage: Factor,
    /// `savemult`.
    pub saves: Factor,
    /// `levelmult`.
    pub level: Factor,
    /// `crmod`: what is added to the main character's level for the
    /// challenge rating.
    pub rating: i32,
}

/// What a set gives a creature met at one level of the main character.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Balance {
    /// What the template's `HitPoints` are multiplied by, at least 1.
    pub vitality_factor: i32,
    /// Added to the attack bonus.
    pub attack: i32,
    /// Added to the defence.
    pub defence: i32,
    /// Added to each saving throw.
    pub saves: i32,
    /// What the weapon's damage dice are multiplied by, at least 1.
    pub damage_factor: i32,
    /// Added to the class levels: the effective level behind Constitution and
    /// Toughness, Force points and difficulty classes. -1 at level 1.
    pub levels: i32,
}

/// The sets of `autobalance.2da`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AutoBalance {
    rows: Vec<Option<BalanceSet>>,
}

impl AutoBalance {
    /// The table from its rows (tests and tools).
    #[must_use]
    pub fn from_rows(rows: Vec<Option<BalanceSet>>) -> Self {
        Self { rows }
    }

    /// Whether no table was read.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// What `set` gives a creature met when the main character is of `level`
    /// (at least 1). `None` for set 0 ("no auto balance"), a set the table
    /// does not have, and a row with no multiplier at all.
    #[must_use]
    pub fn at(&self, set: i32, level: i32) -> Option<Balance> {
        let row = (*self.rows.get(usize::try_from(set).ok()?)?)?;
        if set == 0 || row == BalanceSet::default() {
            return None;
        }
        let level = level.max(1);
        Some(Balance {
            vitality_factor: row.vitality.times(level - 2).saturating_add(1),
            attack: row.attack.times(level),
            defence: row.defence.times(level),
            saves: row.saves.times(level),
            damage_factor: row.damage.times(level - 1).saturating_add(1),
            levels: row.level.times(level) - 1,
        })
    }

    /// The challenge rating of a creature of `set` met when the
    /// main character was of `level`: the level plus `crmod`, at least 0. The
    /// template's own rating plays no part. `None` where [`Self::at`] gives
    /// nothing.
    #[must_use]
    pub fn rating(&self, set: i32, level: i32) -> Option<i32> {
        self.at(set, level)?;
        let row = (*self.rows.get(usize::try_from(set).ok()?)?)?;
        Some(level.max(1).saturating_add(row.rating).max(0))
    }
}

/// Reads the table leniently (never fails): a row with a cell that is missing
/// or no usable number balances nothing.
pub(crate) fn load(sheet: &Sheet<'_>) -> AutoBalance {
    let rows = (0..sheet.rows())
        .map(|row| {
            let cell = |name: &str| sheet.text(row, name).and_then(Factor::parse);
            Some(BalanceSet {
                vitality: cell("vpmult")?,
                attack: cell("tohitmult")?,
                defence: cell("armormult")?,
                damage: cell("damagemult")?,
                saves: cell("savemult")?,
                level: cell("levelmult")?,
                rating: sheet
                    .text(row, "crmod")
                    .and_then(|t| t.trim_ascii().parse().ok())
                    .unwrap_or(0),
            })
        })
        .collect();
    AutoBalance { rows }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(cells: [&str; 6]) -> BalanceSet {
        let f = |i: usize| Factor::parse(cells[i]).expect("a number");
        BalanceSet {
            vitality: f(0),
            attack: f(1),
            defence: f(2),
            damage: f(3),
            saves: f(4),
            level: f(5),
            rating: -2,
        }
    }

    fn table() -> AutoBalance {
        AutoBalance::from_rows(vec![
            Some(set(["0.0", "0", "0.0", "0", "0", "0.00"])),
            Some(set(["0.65", "0.95", "0.8", "0.11", "1.0", "0.75"])),
            Some(set(["0.7", "0.9", "0.9", "0.175", "1.05", "0.75"])),
            None,
        ])
    }

    #[test]
    fn products_drop_the_fraction_of_the_32_bit_float() {
        // 0.65f is below 0.65 and 0.7f below 0.7, so a product the decimal
        // makes whole falls one short; 0.8f is above 0.8.
        assert_eq!(Factor::parse("0.65").map(|f| f.times(20)), Some(12));
        assert_eq!(Factor::parse("0.7").map(|f| f.times(10)), Some(6));
        assert_eq!(Factor::parse("0.8").map(|f| f.times(10)), Some(8));
        assert_eq!(Factor::parse("0.75").map(|f| f.times(4)), Some(3));
        assert_eq!(Factor::parse("0.5").map(|f| f.times(-3)), Some(0));
        for bad in ["", "x", "-1", "nan", "inf", "1e9"] {
            assert_eq!(Factor::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_set_grows_with_the_level_as_the_saves_show() {
        let t = table();
        // Vitality per level 1, 2, 4, 6, 8, 9, 13, 18, 22, 29 (set "0.65").
        let k: Vec<i32> = [1, 2, 4, 6, 8, 9, 13, 18, 22, 29]
            .iter()
            .map(|l| t.at(1, *l).expect("balanced").vitality_factor)
            .collect();
        assert_eq!(k, [1, 1, 2, 3, 4, 5, 8, 11, 13, 18]);
        // The 0.7 set at 12 and 22.
        assert_eq!(t.at(2, 12).map(|b| b.vitality_factor), Some(7));
        assert_eq!(t.at(2, 22).map(|b| b.vitality_factor), Some(14));
        let b = t.at(1, 18).expect("balanced");
        assert_eq!((b.defence, b.saves, b.attack, b.levels), (14, 18, 17, 12));
        // Damage: 1 + trunc(0.11 * 17) = 2; the 0.175 set at 41 is 7, not 8.
        assert_eq!(b.damage_factor, 2);
        assert_eq!(t.at(2, 41).map(|b| b.damage_factor), Some(7));
        // Level 1 takes a level away; nothing grows.
        let first = t.at(1, 1).expect("balanced");
        assert_eq!(
            (first.vitality_factor, first.damage_factor, first.levels),
            (1, 1, -1)
        );
        assert_eq!(t.at(1, -5), Some(first));
    }

    #[test]
    fn the_rating_is_the_level_met_plus_crmod() {
        let t = table();
        assert_eq!(t.rating(1, 6), Some(4));
        assert_eq!(t.rating(1, 1), Some(0), "never below 0");
        assert_eq!(t.rating(0, 6), None);
        assert_eq!(t.rating(9, 6), None);
    }

    #[test]
    fn set_zero_a_missing_row_and_no_table_balance_nothing() {
        let t = table();
        for s in [-1, 0, 3, 4, 99] {
            assert_eq!(t.at(s, 20), None, "{s}");
        }
        assert!(AutoBalance::default().is_empty());
        assert_eq!(AutoBalance::default().at(1, 20), None);
    }
}
