// SPDX-License-Identifier: GPL-3.0-or-later

//! What the subtype and parameter rows of the item properties mean (`specs/items.md` section 17):
//! the labels of `iprp_immunity.2da` and `iprp_onhit.2da`, the table each
//! on-hit row's parameter reads (`iprp_paramtable.2da`), the chance and
//! rounds of `iprp_onhitdur.2da`, and the duration of `poison.2da`.
//!
//! Only labels and numbers are kept (lowercase labels, no talk-table text).
//! Cells that are absent, `****` or unreadable give nothing and nothing
//! panics. The tables are content: read at the module load, carried with the
//! item table (a checkpoint that predates them has none, and the properties
//! that need them are counted and do nothing).

use cotoroid_formats::twoda::TwoDa;
use serde::{Deserialize, Serialize};

/// Most rows read from one table.
const MAX_ROWS: usize = 256;

/// One row of `iprp_onhit.2da`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OnHitRow {
    /// The lowercase label.
    pub label: String,
    /// The row of `iprp_paramtable.2da` the parameter reads (`param1resref`).
    pub param_table: Option<i32>,
}

/// One row of `iprp_onhitdur.2da`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OnHitDuration {
    /// Per cent chance the effect is tried (`effectchance`).
    pub chance: Option<i32>,
    /// Rounds it lasts (`durationrounds`).
    pub rounds: Option<i32>,
}

/// The meanings item properties read.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PropMeanings {
    /// The label of each row of `iprp_immunity.2da`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    immunity: Vec<String>,
    /// `iprp_onhit.2da`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    on_hit: Vec<OnHitRow>,
    /// `iprp_onhitdur.2da`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    on_hit_duration: Vec<OnHitDuration>,
    /// The table name (lowercase) of each row of `iprp_paramtable.2da`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    param_tables: Vec<String>,
    /// The `duration` column of `poison.2da`, in seconds.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    poison_seconds: Vec<Option<i32>>,
    /// The rows of `poison.2da` that say what the poison does.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    poison_rows: Vec<Option<PoisonRow>>,
    /// Whom each row of KotOR II's `iprp_pc.2da` stands for: the tag of a
    /// companion (lowercase), or `None` for the player's own character (a row
    /// without a tag). Not saved and not in the table digest, as the recipes
    /// are not: read again from the profile.
    #[serde(skip)]
    members: Vec<Option<String>>,
}

/// What a row of `poison.2da` does. The talk table's own descriptions of the
/// poison weapons and of two powers give the reading: "`dam_hp` points every
/// `period` seconds", "one point from each attribute every `period` seconds
/// over `duration` seconds".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PoisonRow {
    /// The Fortitude difficulty a script's poison is saved against
    /// (`dc_save`); `None` when the row gives none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dc: Option<i32>,
    /// Seconds it acts for.
    pub duration: i32,
    /// Seconds between two acts.
    pub period: i32,
    /// Hit points lost at each act.
    pub hit_points: i32,
    /// Force points lost at each act.
    pub force_points: i32,
    /// Points lost at each act from strength, dexterity, constitution,
    /// intelligence, wisdom and charisma.
    pub abilities: [i32; 6],
    /// The row's `abil_dur`, kept as read; the decrease does not use it.
    pub ability_seconds: i32,
}

impl PoisonRow {
    /// Ticks between two acts.
    #[must_use]
    pub fn period_ticks(&self) -> u64 {
        u64::try_from(self.period.max(1)).unwrap_or(1) * TICKS_PER_SECOND
    }

    /// Ticks it acts for.
    #[must_use]
    pub fn acting_ticks(&self) -> u64 {
        u64::try_from(self.duration.max(0)).unwrap_or(0) * TICKS_PER_SECOND
    }

    /// Ticks the effect stays on its holder: its `duration`.
    /// The expiry runs before the acts of a tick, so a poison of 21 s
    /// every 3 s acts 7 times (on arrival, then at 3 to 18 s), and its
    /// ability decrease ends with it; `abil_dur` is not used.
    #[must_use]
    pub fn total_ticks(&self) -> u64 {
        self.acting_ticks().max(1)
    }
}

/// Ticks to a second.
const TICKS_PER_SECOND: u64 = 60;

fn cell(table: &TwoDa, row: usize, column: &str) -> Option<String> {
    table
        .cell_by_name(row, column)
        .map(str::trim)
        .filter(|v| !v.is_empty() && *v != "****")
        .map(str::to_owned)
}

fn int(table: &TwoDa, row: usize, column: &str) -> Option<i32> {
    cell(table, row, column).and_then(|v| v.parse().ok())
}

impl PropMeanings {
    /// Whether nothing was read.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.immunity.is_empty()
            && self.on_hit.is_empty()
            && self.on_hit_duration.is_empty()
            && self.param_tables.is_empty()
            && self.poison_seconds.is_empty()
            && self.poison_rows.is_empty()
            && self.members.is_empty()
    }

    /// Reads the tables through `read` (lowercase names; `Ok(None)` for one
    /// the stack lacks).
    ///
    /// # Errors
    ///
    /// Whatever `read` reports.
    pub fn load<E>(read: &mut dyn FnMut(&str) -> Result<Option<TwoDa>, E>) -> Result<Self, E> {
        let mut out = Self::default();
        if let Some(t) = read("iprp_immunity")? {
            out.immunity = (0..t.row_count().min(MAX_ROWS))
                .map(|r| {
                    cell(&t, r, "label")
                        .map(|l| l.to_ascii_lowercase())
                        .unwrap_or_default()
                })
                .collect();
        }
        if let Some(t) = read("iprp_onhit")? {
            out.on_hit = (0..t.row_count().min(MAX_ROWS))
                .map(|r| OnHitRow {
                    label: cell(&t, r, "label")
                        .map(|l| l.to_ascii_lowercase())
                        .unwrap_or_default(),
                    param_table: int(&t, r, "param1resref"),
                })
                .collect();
        }
        if let Some(t) = read("iprp_onhitdur")? {
            out.on_hit_duration = (0..t.row_count().min(MAX_ROWS))
                .map(|r| OnHitDuration {
                    chance: int(&t, r, "effectchance"),
                    rounds: int(&t, r, "durationrounds"),
                })
                .collect();
        }
        if let Some(t) = read("iprp_paramtable")? {
            out.param_tables = (0..t.row_count().min(MAX_ROWS))
                .map(|r| {
                    cell(&t, r, "tableresref")
                        .map(|l| l.to_ascii_lowercase())
                        .unwrap_or_default()
                })
                .collect();
        }
        if let Some(t) = read("iprp_pc")? {
            out.members = (0..t.row_count().min(MAX_ROWS))
                .map(|r| cell(&t, r, "expectedtag").map(|l| l.to_ascii_lowercase()))
                .collect();
        }
        if let Some(t) = read("poison")? {
            out.poison_seconds = (0..t.row_count().min(MAX_ROWS))
                .map(|r| int(&t, r, "duration"))
                .collect();
            out.poison_rows = (0..t.row_count().min(MAX_ROWS))
                .map(|r| {
                    let duration = int(&t, r, "duration")?;
                    let period = int(&t, r, "period").filter(|p| *p > 0)?;
                    let at = |c: &str| int(&t, r, c).unwrap_or(0).max(0);
                    Some(PoisonRow {
                        dc: int(&t, r, "dc_save").filter(|d| *d > 0),
                        duration,
                        period,
                        hit_points: at("dam_hp"),
                        force_points: at("dam_fp"),
                        abilities: [
                            at("dam_str"),
                            at("dam_dex"),
                            at("dam_con"),
                            at("dam_int"),
                            at("dam_wis"),
                            at("dam_chr"),
                        ],
                        ability_seconds: at("abil_dur"),
                    })
                })
                .collect();
        }
        Ok(out)
    }

    /// Whom a row of `iprp_pc.2da` stands for: `Some(None)` is the player's
    /// own character, `Some(Some(tag))` a companion; `None` for no row.
    #[must_use]
    pub fn member(&self, row: i32) -> Option<Option<&str>> {
        let row = self.members.get(usize::try_from(row).ok()?)?;
        Some(row.as_deref())
    }

    /// The label of a row of `iprp_immunity.2da`.
    #[must_use]
    pub fn immunity_label(&self, row: i32) -> Option<&str> {
        self.immunity
            .get(usize::try_from(row).ok()?)
            .map(String::as_str)
            .filter(|l| !l.is_empty())
    }

    /// A row of `iprp_onhit.2da`.
    #[must_use]
    pub fn on_hit(&self, row: i32) -> Option<&OnHitRow> {
        self.on_hit
            .get(usize::try_from(row).ok()?)
            .filter(|r| !r.label.is_empty())
    }

    /// A row of `iprp_onhitdur.2da`.
    #[must_use]
    pub fn on_hit_duration(&self, row: i32) -> Option<OnHitDuration> {
        self.on_hit_duration
            .get(usize::try_from(row).ok()?)
            .copied()
    }

    /// The name of the table a row of `iprp_paramtable.2da` reads.
    #[must_use]
    pub fn param_table(&self, row: i32) -> Option<&str> {
        self.param_tables
            .get(usize::try_from(row).ok()?)
            .map(String::as_str)
            .filter(|l| !l.is_empty())
    }

    /// The seconds a row of `poison.2da` lasts.
    #[must_use]
    pub fn poison_seconds(&self, row: i32) -> Option<i32> {
        self.poison_seconds
            .get(usize::try_from(row).ok()?)
            .copied()
            .flatten()
    }

    /// What a row of `poison.2da` does, when the table says.
    #[must_use]
    pub fn poison_row(&self, row: i32) -> Option<&PoisonRow> {
        self.poison_rows
            .get(usize::try_from(row).ok()?)
            .and_then(Option::as_ref)
    }

    /// Installs a row of each table (tests and tools).
    #[must_use]
    pub fn with_rows(
        immunity: &[&str],
        on_hit: &[(&str, Option<i32>)],
        on_hit_duration: &[(Option<i32>, Option<i32>)],
        param_tables: &[&str],
        poison_seconds: &[Option<i32>],
    ) -> Self {
        Self {
            immunity: immunity.iter().map(|l| l.to_ascii_lowercase()).collect(),
            on_hit: on_hit
                .iter()
                .map(|(l, p)| OnHitRow {
                    label: l.to_ascii_lowercase(),
                    param_table: *p,
                })
                .collect(),
            on_hit_duration: on_hit_duration
                .iter()
                .map(|(chance, rounds)| OnHitDuration {
                    chance: *chance,
                    rounds: *rounds,
                })
                .collect(),
            param_tables: param_tables
                .iter()
                .map(|l| l.to_ascii_lowercase())
                .collect(),
            poison_seconds: poison_seconds.to_vec(),
            poison_rows: Vec::new(),
            members: Vec::new(),
        }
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
    fn the_tables_are_read_by_column_and_odd_cells_give_nothing() {
        let mut read = |name: &str| -> Result<Option<TwoDa>, ()> {
            Ok(match name {
                "iprp_immunity" => Some(twoda(&["label"], &[&["Poison"], &["****"]])),
                "iprp_onhit" => Some(twoda(
                    &["label", "param1resref"],
                    &[&["Stun", "1"], &["Odd", "x"]],
                )),
                "iprp_onhitdur" => Some(twoda(
                    &["effectchance", "durationrounds"],
                    &[&["25", "2"], &["****", "x"]],
                )),
                "iprp_paramtable" => Some(twoda(&["tableresref"], &[&["A"], &["IPRP_ONHITDUR"]])),
                "poison" => Some(twoda(&["duration"], &[&["30"], &["****"]])),
                _ => None,
            })
        };
        let m = PropMeanings::load(&mut read).unwrap();
        assert_eq!(m.immunity_label(0), Some("poison"));
        assert_eq!(m.immunity_label(1), None);
        assert_eq!(m.immunity_label(9), None);
        assert_eq!(m.immunity_label(-1), None);
        assert_eq!(m.on_hit(0).unwrap().param_table, Some(1));
        assert_eq!(m.on_hit(1).unwrap().param_table, None);
        assert_eq!(
            m.on_hit_duration(0),
            Some(OnHitDuration {
                chance: Some(25),
                rounds: Some(2)
            })
        );
        assert_eq!(m.on_hit_duration(1).unwrap().chance, None);
        assert_eq!(m.param_table(1), Some("iprp_onhitdur"));
        assert_eq!(m.poison_seconds(0), Some(30));
        assert_eq!(m.poison_seconds(1), None);
        assert!(!m.is_empty());
        assert!(PropMeanings::default().is_empty());
    }

    #[test]
    fn the_meanings_survive_a_round_trip_and_an_empty_set_writes_nothing() {
        let m = PropMeanings::with_rows(
            &["Poison"],
            &[("Stun", Some(1))],
            &[(Some(50), Some(3))],
            &["a", "IPRP_ONHITDUR"],
            &[Some(30)],
        );
        let json = serde_json::to_string(&m).unwrap();
        assert_eq!(serde_json::from_str::<PropMeanings>(&json).unwrap(), m);
        assert_eq!(m.on_hit(0).unwrap().label, "stun");
        assert_eq!(m.param_table(1), Some("iprp_onhitdur"));
        assert_eq!(
            serde_json::to_string(&PropMeanings::default()).unwrap(),
            "{}"
        );
    }
}
