// SPDX-License-Identifier: GPL-3.0-or-later

//! The natural ground speed of a creature's walk and run clips, for the stride
//! rate of the animation driver (reference changed after a
//! stride measurement).
//!
//! The measurement showed that the authored walk and run clips travel at the speeds of
//! `creaturespeed.2da` `walkrate` and `runrate` (the row `appearance.2da`
//! `moverate` names) within about 3%: 1.70 and 5.40 m/s for the "normal" row
//! that 455 of the 510 appearance rows use. The core moves everyone at the
//! provisional 1.8 and 4.5 m/s, so playing a clip at `measured / the core's
//! speed` leaves the run about 20% too fast for the ground covered. The rate
//! `measured / natural` removes that.
//!
//! The adapter reads the two tables once when a session opens, from the
//! resource stack it already holds, and looks a creature up by the appearance
//! row of its sheet (`World::sheet`, public). Nothing in the core, the
//! protocol or the assets changes. Presentation only.
//!
//! Not read (open, as in 37b): a creature template's own movement-rate
//! override and the haste and slow effects (the measured ground speed already
//! carries those).
//!
//! **Stride per appearance.** The walk and run
//! clips of an appearance play at `measured ground speed * clip length /
//! walkdist` (or `rundist`), `appearance.2da` `walkdist` and `rundist` being
//! the ground distance of one clip cycle (the reading `stride-measurement.md`
//! confirmed: cycle distance over `walkdist` has median 1.00). The two
//! columns are read next to the rates and kept per appearance row
//! ([`CycleDistances`]); a cell that is missing or not positive leaves the
//! `creaturespeed.2da` scaling in force.

use cotoroid_formats::twoda::TwoDa;
use cotoroid_resources::{ResRef, ResourceKey, ResourceManager, ResourceType};

/// Natural walk and run speeds in metres per second.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NaturalSpeeds {
    /// `walkrate` of the creature's `creaturespeed.2da` row.
    pub walk_mps: f64,
    /// `runrate` of that row.
    pub run_mps: f64,
}

/// The ground distance of one walk and one run clip cycle, in metres
/// (`appearance.2da` `walkdist` and `rundist`; a missing or non-positive cell
/// is `None`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CycleDistances {
    /// `walkdist`.
    pub walk_m: Option<f64>,
    /// `rundist`.
    pub run_m: Option<f64>,
}

/// What the table knows about one appearance row.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Row {
    natural: Option<NaturalSpeeds>,
    cycle: Option<CycleDistances>,
}

/// The natural speeds per `appearance.2da` row. Empty when either table is
/// missing, which makes every lookup fall back to the core's gait speeds.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GaitSpeeds {
    rows: Vec<Row>,
}

impl GaitSpeeds {
    /// No table: every creature falls back to the core's gait speed.
    #[must_use]
    pub fn none() -> Self {
        Self::default()
    }

    /// Builds the table from `appearance.2da` and `creaturespeed.2da`. A row
    /// whose `moverate` names no `creaturespeed` row, or a row with a rate that
    /// is not positive (the immobile ones are 0 / 0), has no natural speed.
    #[must_use]
    pub fn from_tables(appearance: &TwoDa, creaturespeed: &TwoDa) -> Self {
        let positive = |cell: Option<&str>| {
            cell.and_then(|c| c.trim().parse::<f64>().ok())
                .filter(|v| v.is_finite() && *v > 0.0)
        };
        let rows = (0..appearance.row_count())
            .map(|row| {
                let natural = speed_row(creaturespeed, appearance.cell_by_name(row, "moverate"))
                    .and_then(|speed_row| {
                        let rate =
                            |column: &str| positive(creaturespeed.cell_by_name(speed_row, column));
                        Some(NaturalSpeeds {
                            walk_mps: rate("walkrate")?,
                            run_mps: rate("runrate")?,
                        })
                    });
                let walk_m = positive(appearance.cell_by_name(row, "walkdist"));
                let run_m = positive(appearance.cell_by_name(row, "rundist"));
                Row {
                    natural,
                    cycle: (walk_m.is_some() || run_m.is_some())
                        .then_some(CycleDistances { walk_m, run_m }),
                }
            })
            .collect();
        Self { rows }
    }

    /// Reads the two tables from the resource stack. Empty if either is
    /// missing or does not parse (a synthetic module has none).
    #[must_use]
    pub fn from_manager(manager: &ResourceManager) -> Self {
        let read = |name: &str| -> Option<TwoDa> {
            let key = ResourceKey::new(ResRef::new(name).ok()?, ResourceType::TwoDa);
            let found = manager.resolve(&key).ok()??;
            TwoDa::parse(&found.bytes).ok()
        };
        match (read("appearance"), read("creaturespeed")) {
            (Some(appearance), Some(speeds)) => Self::from_tables(&appearance, &speeds),
            _ => Self::none(),
        }
    }

    /// The natural speeds of `appearance` (a row of `appearance.2da`), if the
    /// table knows them.
    #[must_use]
    pub fn natural(&self, appearance: i32) -> Option<NaturalSpeeds> {
        self.rows
            .get(usize::try_from(appearance).ok()?)
            .and_then(|r| r.natural)
    }

    /// The ground distance of one walk and one run cycle of `appearance`
    /// (`walkdist` and `rundist`), if the table has either.
    #[must_use]
    pub fn cycle_distances(&self, appearance: i32) -> Option<CycleDistances> {
        self.rows
            .get(usize::try_from(appearance).ok()?)
            .and_then(|r| r.cycle)
    }

    /// Whether the table has any row at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}

/// The `creaturespeed.2da` row a `moverate` cell names: a row number, else the
/// `2daname` column, else the `label` column (as `cotoroid-cli stride` matches
/// them; every cell of the K1CP profile matches by `2daname`).
fn speed_row(speeds: &TwoDa, cell: Option<&str>) -> Option<usize> {
    let v = cell?.trim();
    if v.is_empty() || v == "****" {
        return None;
    }
    if let Ok(i) = v.parse::<usize>()
        && i < speeds.row_count()
    {
        return Some(i);
    }
    ["2daname", "label"].into_iter().find_map(|column| {
        speeds.column_index(column)?;
        (0..speeds.row_count()).find(|&r| {
            speeds
                .cell_by_name(r, column)
                .is_some_and(|c| c.trim().eq_ignore_ascii_case(v))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(columns: &[&str], rows: &[&[&str]]) -> TwoDa {
        let mut t = TwoDa::new(columns.iter().map(|c| (*c).to_owned()).collect());
        for row in rows {
            t.push_row(
                row.iter()
                    .map(|c| (*c != "****").then(|| (*c).to_owned()))
                    .collect(),
            );
        }
        t
    }

    fn speeds() -> TwoDa {
        table(
            &["label", "2daname", "walkrate", "runrate"],
            &[
                &["Normal", "normal", "1.70", "5.40"],
                &["Fast", "fast", "2.00", "6.00"],
                &["Immobile", "immobile", "0", "0"],
            ],
        )
    }

    #[test]
    fn a_moverate_is_matched_by_row_number_2daname_or_label() {
        let appearance = table(
            &["label", "moverate"],
            &[
                &["a", "1"],
                &["b", "NORMAL"],
                &["c", "Fast"],
                &["d", "nothing"],
                &["e", "****"],
            ],
        );
        let g = GaitSpeeds::from_tables(&appearance, &speeds());
        assert_eq!(
            g.natural(0),
            Some(NaturalSpeeds {
                walk_mps: 2.0,
                run_mps: 6.0
            })
        );
        assert_eq!(
            g.natural(1),
            Some(NaturalSpeeds {
                walk_mps: 1.7,
                run_mps: 5.4
            })
        );
        assert_eq!(g.natural(2).map(|n| n.run_mps), Some(6.0));
        // No such speed row, an empty cell: no natural speed.
        assert_eq!(g.natural(3), None);
        assert_eq!(g.natural(4), None);
    }

    #[test]
    fn rows_that_cannot_move_and_unknown_appearances_have_no_natural_speed() {
        let appearance = table(
            &["label", "moverate"],
            &[&["a", "immobile"], &["b", "normal"]],
        );
        let g = GaitSpeeds::from_tables(&appearance, &speeds());
        assert_eq!(g.natural(0), None, "0 / 0 is not a speed");
        assert!(g.natural(1).is_some());
        assert_eq!(g.natural(2), None, "past the table");
        assert_eq!(g.natural(-1), None, "negative");
        assert!(!g.is_empty());
    }

    #[test]
    fn cycle_distances_come_from_walkdist_and_rundist_and_ignore_bad_cells() {
        let appearance = table(
            &["label", "moverate", "walkdist", "rundist"],
            &[
                &["a", "normal", "1.80", "3.96"],
                &["b", "normal", "0", "4.00"],
                &["c", "normal", "****", "-2"],
                &["d", "immobile", "1.20", "2.30"],
            ],
        );
        let g = GaitSpeeds::from_tables(&appearance, &speeds());
        assert_eq!(
            g.cycle_distances(0),
            Some(CycleDistances {
                walk_m: Some(1.8),
                run_m: Some(3.96)
            })
        );
        // A cell that is not positive is missing; the other one stays.
        assert_eq!(
            g.cycle_distances(1),
            Some(CycleDistances {
                walk_m: None,
                run_m: Some(4.0)
            })
        );
        // Neither: no distances, the rates carry on alone.
        assert_eq!(g.cycle_distances(2), None);
        assert!(g.natural(2).is_some());
        // The distances do not need a speed row.
        assert_eq!(g.natural(3), None);
        assert_eq!(g.cycle_distances(3).and_then(|c| c.walk_m), Some(1.2));
        assert_eq!(g.cycle_distances(4), None);
        assert_eq!(g.cycle_distances(-1), None);
    }

    #[test]
    fn a_missing_table_is_an_empty_table() {
        assert!(GaitSpeeds::none().is_empty());
        assert_eq!(GaitSpeeds::none().natural(0), None);
        // A table without the columns is as good as none.
        let appearance = table(&["label"], &[&["a"]]);
        assert_eq!(
            GaitSpeeds::from_tables(&appearance, &speeds()).natural(0),
            None
        );
        // A synthetic resource stack has neither table.
        let manager = cotoroid_core::synthetic::manager().unwrap();
        let g = GaitSpeeds::from_manager(&manager);
        assert_eq!(g.natural(0), None);
    }
}
