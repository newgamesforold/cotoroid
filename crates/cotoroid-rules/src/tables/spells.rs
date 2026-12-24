// SPDX-License-Identifier: GPL-3.0-or-later

//! `spells.2da`: Force powers. Only the table-driven Force point cost and the
//! master-spell link are typed; the presentation columns stay in `extra`.

use std::collections::BTreeMap;

use crate::error::RulesError;
use crate::ids::SpellId;
use crate::sheet::Sheet;

/// One row of `spells`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct SpellRow {
    /// The row index.
    pub id: SpellId,
    /// `label`.
    pub label: Option<String>,
    /// `forcepoints`: the Force point cost of casting.
    pub force_points: Option<i32>,
    /// `masterspell`: the power this one upgrades.
    pub master_spell: Option<SpellId>,
    /// `usertype`.
    pub user_type: Option<i32>,
    /// Every other column.
    pub extra: BTreeMap<String, Option<String>>,
}

/// The `spells` table.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct Spells {
    rows: Vec<SpellRow>,
}

impl Spells {
    /// Number of rows.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether there are no rows.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// The row for an id.
    #[must_use]
    pub fn get(&self, id: SpellId) -> Option<&SpellRow> {
        self.rows.get(id.index())
    }

    /// All rows in table order.
    pub fn iter(&self) -> impl Iterator<Item = &SpellRow> {
        self.rows.iter()
    }
}

pub(crate) fn load(sheet: &Sheet<'_>) -> Result<Spells, RulesError> {
    const KNOWN: &[&str] = &["label", "forcepoints", "masterspell", "usertype"];
    sheet.need(&["label"])?;
    let mut rows = Vec::with_capacity(sheet.rows());
    for row in 0..sheet.rows() {
        let Some(id) = SpellId::from_index(row) else {
            break;
        };
        rows.push(SpellRow {
            id,
            label: sheet.text(row, "label").map(str::to_owned),
            force_points: sheet.int(row, "forcepoints")?,
            master_spell: sheet.int(row, "masterspell")?.and_then(SpellId::from_cell),
            user_type: sheet.int(row, "usertype")?,
            extra: sheet.extras(row, KNOWN),
        });
    }
    Ok(Spells { rows })
}
