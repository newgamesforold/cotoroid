// SPDX-License-Identifier: GPL-3.0-or-later

//! The names of item properties (ADR-0030 amendment 6,
//! `specs/items.md` section 16): talk-table references read from
//! `itempropdef.2da` (a property's `name`), the subtype table each names
//! (`subtyperesref`, a row's `name`) and the cost tables
//! `iprp_costtable.2da` lists (a row's `name`, the label of a value).
//!
//! Only the references are kept; the text is resolved through the talk table
//! attached to the world when a query asks (`World::property_text`), so it is
//! presentation: never in an event, never hashed. Cells that are absent,
//! `****` or not a number give no reference and nothing panics.

use std::collections::BTreeMap;

use cotoroid_formats::twoda::TwoDa;
use serde::{Deserialize, Serialize};

use crate::world::World;

/// Most property rows read.
const MAX_PROPERTIES: usize = 256;
/// Most cost tables read.
const MAX_COST_TABLES: usize = 64;
/// Most rows kept of one subtype or cost table.
const MAX_TABLE_ROWS: usize = 1024;

/// The references of one property.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct PropertyNames {
    /// The property's own name.
    name: Option<u32>,
    /// The `name` of each row of its subtype table.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    subtypes: Vec<Option<u32>>,
}

/// The name references item properties read.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PropNames {
    /// By property id (the row of `itempropdef.2da`).
    properties: BTreeMap<i32, PropertyNames>,
    /// By cost table (the row of `iprp_costtable.2da`): the `name` of each
    /// value row.
    costs: BTreeMap<i32, Vec<Option<u32>>>,
}

/// What the game's own tables say about a property, part by part.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PropertyWords {
    /// What the property is called.
    pub name: String,
    /// What it is about, such as a skill or a type of damage.
    pub of: Option<String>,
    /// The label of its value.
    pub value: Option<String>,
}

impl PropertyWords {
    /// All of it in one line: the name, then `: ` and what it is about, then
    /// `, ` (or `: ` when it is about nothing) and the value.
    #[must_use]
    pub fn line(&self) -> String {
        let parts: Vec<&str> = [&self.of, &self.value]
            .into_iter()
            .flatten()
            .map(String::as_str)
            .collect();
        if parts.is_empty() {
            self.name.clone()
        } else {
            format!("{}: {}", self.name, parts.join(", "))
        }
    }
}

fn strref_column(table: &TwoDa) -> Vec<Option<u32>> {
    (0..table.row_count().min(MAX_TABLE_ROWS))
        .map(|row| strref_cell(table, row, "name"))
        .collect()
}

fn strref_cell(table: &TwoDa, row: usize, column: &str) -> Option<u32> {
    table
        .cell_by_name(row, column)
        .map(str::trim)
        .filter(|v| !v.is_empty() && *v != "****")
        .and_then(|v| v.parse::<u32>().ok())
        // The talk table's "no text" reference.
        .filter(|v| *v != u32::MAX)
}

fn table_name(table: &TwoDa, row: usize, column: &str) -> Option<String> {
    table
        .cell_by_name(row, column)
        .map(|n| n.trim().to_ascii_lowercase())
        .filter(|n| !n.is_empty() && n != "****")
}

impl PropNames {
    /// Whether nothing was read.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.properties.is_empty() && self.costs.is_empty()
    }

    /// Reads the tables through `read` (lowercase table names; `Ok(None)`
    /// for one the stack lacks).
    ///
    /// # Errors
    ///
    /// Whatever `read` reports.
    pub fn load<E>(read: &mut dyn FnMut(&str) -> Result<Option<TwoDa>, E>) -> Result<Self, E> {
        let mut out = Self::default();
        if let Some(defs) = read("itempropdef")? {
            for row in 0..defs.row_count().min(MAX_PROPERTIES) {
                let Ok(id) = i32::try_from(row) else { continue };
                let mut names = PropertyNames {
                    name: strref_cell(&defs, row, "name"),
                    subtypes: Vec::new(),
                };
                if let Some(sub) = table_name(&defs, row, "subtyperesref")
                    && let Some(table) = read(&sub)?
                {
                    names.subtypes = strref_column(&table);
                }
                if names.name.is_some() || !names.subtypes.is_empty() {
                    out.properties.insert(id, names);
                }
            }
        }
        if let Some(index) = read("iprp_costtable")? {
            for row in 0..index.row_count().min(MAX_COST_TABLES) {
                let (Some(name), Ok(key)) = (table_name(&index, row, "name"), i32::try_from(row))
                else {
                    continue;
                };
                if let Some(table) = read(&name)? {
                    let column = strref_column(&table);
                    if column.iter().any(Option::is_some) {
                        out.costs.insert(key, column);
                    }
                }
            }
        }
        Ok(out)
    }

    /// The name reference of a property.
    #[must_use]
    pub fn name(&self, property: i32) -> Option<u32> {
        self.properties.get(&property)?.name
    }

    /// The name reference of a subtype row of a property.
    #[must_use]
    pub fn subtype(&self, property: i32, subtype: i32) -> Option<u32> {
        let i = usize::try_from(subtype).ok()?;
        self.properties.get(&property)?.subtypes.get(i).copied()?
    }

    /// The label reference of a value row of a cost table.
    #[must_use]
    pub fn cost(&self, table: i32, value: i32) -> Option<u32> {
        let i = usize::try_from(value).ok()?;
        self.costs.get(&table)?.get(i).copied()?
    }
}

impl World {
    /// A property in words: its name, the kind it is about and its value, each
    /// left out when the tables or the talk table do not give it. `None`
    /// without a name (a frontend shows the ids). Query answers only.
    #[must_use]
    pub(crate) fn property_words(
        &self,
        property: i32,
        subtype: i32,
        cost_table: i32,
        cost_value: i32,
    ) -> Option<PropertyWords> {
        let names = self.items.stat.table.names();
        let talk = self.talk.as_deref()?;
        let say = |r: Option<u32>| {
            r.and_then(|r| talk.text(r))
                .map(|t| t.trim().to_owned())
                .filter(|t| !t.is_empty())
        };
        Some(PropertyWords {
            name: say(names.name(property))?,
            of: (subtype >= 0)
                .then(|| say(names.subtype(property, subtype)))
                .flatten(),
            value: (cost_table >= 0 && cost_value >= 0)
                .then(|| say(names.cost(cost_table, cost_value)))
                .flatten(),
        })
    }

    /// A property as one line of text ([`PropertyWords::line`]).
    #[must_use]
    pub(crate) fn property_text(
        &self,
        property: i32,
        subtype: i32,
        cost_table: i32,
        cost_value: i32,
    ) -> Option<String> {
        self.property_words(property, subtype, cost_table, cost_value)
            .map(|words| words.line())
    }
}
