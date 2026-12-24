// SPDX-License-Identifier: GPL-3.0-or-later

//! The data behind equip restrictions and item-property values (ADR-0030 amendment, `specs/items.md` section 14).
//!
//! * [`ItemRestrict`] is the part of a `baseitems.2da` row that says who may
//!   wield or wear a base item: the proficiency feats (`reqfeat0`..`reqfeat4`,
//!   all required), `droidorhuman` and `denysubrace`.
//! * [`PropCosts`] holds the cost tables an item property's `CostValue` is a
//!   row of (`iprp_costtable.2da` names them; each is a 2DA). A row gives a
//!   number: its `value` column, else its `amount` column (the resistance and
//!   soak tables), and the dice of the damage tables.
//!
//! Nothing here names a module, tag or resref of the game; unreadable cells
//! become absent values and nothing panics.

use std::collections::BTreeMap;

use cotoroid_formats::twoda::TwoDa;
use serde::{Deserialize, Serialize};

/// Who may wield or wear a base item (provisional where the field says so).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemRestrict {
    /// `reqfeat0`..`reqfeat4`: feats the wearer must all have (proficiency).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub req_feats: Vec<i32>,
    /// `droidorhuman`: 0 anyone, 1 the Human racial group, 2 the Droid racial
    /// group, any other value fails.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub droid_or_human: u8,
    /// `denysubrace`: a mask; bit `n` forbids sub-race `n`.
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub deny_subrace: u32,
}

#[allow(clippy::trivially_copy_pass_by_ref)]
const fn is_zero(v: &u8) -> bool {
    *v == 0
}
#[allow(clippy::trivially_copy_pass_by_ref)]
const fn is_zero_u32(v: &u32) -> bool {
    *v == 0
}

fn parse_mask(text: &str) -> Option<u32> {
    let t = text.trim();
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        u32::from_str_radix(hex, 16).ok()
    } else {
        t.parse::<u32>().ok()
    }
}

impl ItemRestrict {
    /// Whether nothing is restricted.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.req_feats.is_empty() && self.droid_or_human == 0 && self.deny_subrace == 0
    }

    /// Reads the columns of one row through `cell` (trimmed, `None` for a
    /// blank or `****` cell).
    #[must_use]
    pub fn from_row<'a>(cell: &dyn Fn(&str) -> Option<&'a str>) -> Self {
        let mut req_feats = Vec::new();
        for i in 0..5 {
            if let Some(f) = cell(&format!("reqfeat{i}")).and_then(|v| v.parse::<i32>().ok())
                && f >= 0
                && !req_feats.contains(&f)
            {
                req_feats.push(f);
            }
        }
        Self {
            req_feats,
            // A value that does not fit a byte, or is no number, is one the rule
            // does not know, and any such value fails: 255
            // keeps it out of 0, 1 and 2.
            droid_or_human: cell("droidorhuman").map_or(0, |v| v.parse::<u8>().unwrap_or(u8::MAX)),
            deny_subrace: cell("denysubrace").and_then(parse_mask).unwrap_or(0),
        }
    }
}

/// One row of a cost table.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CostRow {
    /// The `value` column, else the `amount` column.
    pub value: Option<i32>,
    /// `numdice` and `die` together (the damage tables).
    pub dice: Option<(u32, u32)>,
}

/// The cost tables of the profile, by their row in `iprp_costtable.2da`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PropCosts {
    tables: BTreeMap<i32, Vec<CostRow>>,
}

/// The most cost tables read (an odd table cannot make the load read
/// without bound).
const MAX_COST_TABLES: usize = 64;

impl PropCosts {
    /// Whether no table was read.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.tables.is_empty()
    }

    /// The number of tables.
    #[must_use]
    pub fn len(&self) -> usize {
        self.tables.len()
    }

    /// Reads the tables `iprp_costtable.2da` names through `read` (lowercase
    /// table names; `Ok(None)` for one the stack lacks).
    ///
    /// # Errors
    ///
    /// Whatever `read` reports.
    pub fn load<E>(read: &mut dyn FnMut(&str) -> Result<Option<TwoDa>, E>) -> Result<Self, E> {
        let Some(index) = read("iprp_costtable")? else {
            return Ok(Self::default());
        };
        let mut tables = BTreeMap::new();
        for row in 0..index.row_count().min(MAX_COST_TABLES) {
            let Some(name) = index
                .cell_by_name(row, "name")
                .map(|n| n.trim().to_ascii_lowercase())
                .filter(|n| !n.is_empty() && n != "****")
            else {
                continue;
            };
            let Some(table) = read(&name)? else {
                continue;
            };
            let Ok(key) = i32::try_from(row) else {
                continue;
            };
            tables.insert(key, Self::rows_of(&table));
        }
        Ok(Self { tables })
    }

    fn rows_of(table: &TwoDa) -> Vec<CostRow> {
        let cell = |row: usize, column: &str| {
            table
                .cell_by_name(row, column)
                .map(str::trim)
                .filter(|v| !v.is_empty() && *v != "****")
        };
        let int = |row: usize, column: &str| cell(row, column).and_then(|v| v.parse::<i32>().ok());
        (0..table.row_count())
            .map(|row| CostRow {
                value: int(row, "value").or_else(|| int(row, "amount")),
                dice: match (int(row, "numdice"), int(row, "die")) {
                    (Some(n), Some(d)) if n > 0 && d > 0 => {
                        Some((n.unsigned_abs(), d.unsigned_abs()))
                    }
                    _ => None,
                },
            })
            .collect()
    }

    /// Installs a table built from rows (tests and tools).
    pub fn insert(&mut self, table: i32, rows: Vec<CostRow>) {
        self.tables.insert(table, rows);
    }

    /// The row `value` of cost table `table`.
    #[must_use]
    pub fn row(&self, table: i32, value: i32) -> Option<&CostRow> {
        self.tables.get(&table)?.get(usize::try_from(value).ok()?)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn twoda(cols: &[&str], rows: &[&[&str]]) -> TwoDa {
        let mut t = TwoDa::new(cols.iter().map(|c| (*c).to_owned()).collect());
        for r in rows {
            t.push_row(
                r.iter()
                    .map(|c| (*c != "****").then(|| (*c).to_owned()))
                    .collect(),
            );
        }
        t
    }

    #[test]
    fn a_droid_or_human_value_that_does_not_fit_a_byte_fails_closed() {
        let t = twoda(
            &["droidorhuman"],
            &[&["256"], &["300"], &["-1"], &["x"], &["2"], &["****"]],
        );
        let get = |row: usize| {
            ItemRestrict::from_row(&|c| {
                t.cell_by_name(row, c)
                    .map(str::trim)
                    .filter(|v| !v.is_empty() && *v != "****")
            })
            .droid_or_human
        };
        // 0 is anyone; 1 and 2 are the groups; every other value fails.
        for row in 0..4 {
            assert!(
                ![0, 1, 2].contains(&get(row)),
                "row {row} must not grant access"
            );
        }
        assert_eq!(get(4), 2);
        assert_eq!(get(5), 0, "a blank cell is anyone");
    }

    #[test]
    fn restrictions_read_the_columns() {
        let t = twoda(
            &[
                "reqfeat0",
                "reqfeat1",
                "reqfeat2",
                "droidorhuman",
                "denysubrace",
            ],
            &[
                &["6", "5", "6", "2", "0x00000002"],
                &["****", "****", "****", "****", "****"],
            ],
        );
        let get = |row: usize| {
            ItemRestrict::from_row(&|c| {
                t.cell_by_name(row, c)
                    .map(str::trim)
                    .filter(|v| !v.is_empty() && *v != "****")
            })
        };
        let a = get(0);
        assert_eq!(a.req_feats, vec![6, 5], "repeats are dropped");
        assert_eq!((a.droid_or_human, a.deny_subrace), (2, 2));
        assert!(!a.is_empty());
        assert!(get(1).is_empty());
    }

    #[test]
    fn cost_tables_read_value_amount_and_dice() {
        let index = twoda(&["name"], &[&["T_A"], &["T_B"], &["T_C"]]);
        let a = twoda(
            &["label", "value"],
            &[&["Random", "0"], &["1", "1"], &["2", "2"]],
        );
        let b = twoda(&["label", "amount"], &[&["Random", "****"], &["R5", "5"]]);
        let c = twoda(
            &["label", "numdice", "die"],
            &[&["Random", "****", "****"], &["1d4", "1", "4"]],
        );
        let mut read = |n: &str| -> Result<Option<TwoDa>, ()> {
            Ok(match n {
                "iprp_costtable" => Some(index.clone()),
                "t_a" => Some(a.clone()),
                "t_b" => Some(b.clone()),
                "t_c" => Some(c.clone()),
                _ => None,
            })
        };
        let costs = PropCosts::load(&mut read).unwrap();
        assert_eq!(costs.len(), 3);
        assert_eq!(costs.row(0, 2).unwrap().value, Some(2));
        assert_eq!(costs.row(1, 1).unwrap().value, Some(5));
        assert_eq!(costs.row(2, 1).unwrap().dice, Some((1, 4)));
        assert!(
            costs.row(0, 9).is_none() && costs.row(7, 0).is_none() && costs.row(0, -1).is_none()
        );
    }

    #[test]
    fn a_missing_index_gives_no_tables() {
        let mut read = |_: &str| -> Result<Option<TwoDa>, ()> { Ok(None) };
        assert!(PropCosts::load(&mut read).unwrap().is_empty());
    }
}
