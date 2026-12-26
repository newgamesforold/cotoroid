// SPDX-License-Identifier: GPL-3.0-or-later

//! Which sound a footstep plays (the animation events
//! deliver the event, this says what it sounds like). Presentation only:
//! nothing here reaches the core, the protocol or a save.
//!
//! The mapping is read from the profile's tables, no resref is written into
//! the code:
//!
//! * `appearance.2da` `footsteptype` is a row of `footstepsounds.2da`
//!   (`****` for no footsteps);
//! * `surfacemat.2da` `name` is the column stem of the walkmesh face the
//!   creature stands on (`Dirt` is the columns `dirt0`, `dirt1`, `dirt2`); a
//!   surface with no `name` has no sound;
//! * the row's `pitchoffset` is a pitch shift (provisional).
//!
//! A row can lack a surface's columns or leave their cells `****` (the droid
//! rows hold a `rolling` loop instead of steps): the answer is then empty and
//! the creature is silent there. The `rolling` loop is handed on;
//! `force1..3`, `rumblepattern` and `rumblecutoff` are still not read.

use std::collections::BTreeMap;

use cotoroid_formats::twoda::TwoDa;
use cotoroid_resources::{ResRef, ResourceKey, ResourceManager, ResourceType};

/// How many variant columns a surface has (`stem0`..`stem2`).
const VARIANTS: usize = 3;

/// The largest pitch shift taken from a table, so that a bad cell cannot make
/// a sound inaudible or shrill.
const MAX_PITCH_OFFSET: f64 = 0.5;

/// What one footstep may play.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FootstepSounds {
    /// Candidate WAV resrefs (lowercase, column order, no duplicates, no
    /// empty cells). The frontend picks one.
    pub sounds: Vec<String>,
    /// `pitchoffset` of the row, added to the pitch scale 1.0 (0 if none).
    pub pitch_offset: f64,
    /// The `footstepsounds.2da` row used, if the appearance has one.
    pub footstep_type: Option<usize>,
    /// The row's `rolling` loop (a lowercase WAV resref), for the droids that
    /// roll or float instead of stepping; `None` for a row
    /// without one. Independent of the surface.
    pub rolling: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default)]
struct SoundRow {
    /// Lowercase column name to lowercase resref.
    cells: BTreeMap<String, String>,
    pitch_offset: f64,
}

/// The footstep content of a profile.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Footsteps {
    /// `appearance.2da` row to `footstepsounds.2da` row.
    appearance_types: Vec<Option<usize>>,
    rows: Vec<SoundRow>,
    /// `surfacemat.2da` row to the column stem (lowercase `name`).
    surface_stems: Vec<Option<String>>,
}

fn text(table: &TwoDa, row: usize, column: &str) -> Option<String> {
    let v = table.cell_by_name(row, column)?.trim();
    (!v.is_empty() && v != "****").then(|| v.to_ascii_lowercase())
}

impl Footsteps {
    /// No tables: every query answers with an empty result.
    #[must_use]
    pub fn none() -> Self {
        Self::default()
    }

    /// Whether the resolver knows any `footstepsounds` row.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Builds the resolver from the three tables. Any missing table makes the
    /// resolver answer with empty results.
    #[must_use]
    pub fn from_tables(
        appearance: Option<&TwoDa>,
        footstepsounds: Option<&TwoDa>,
        surfacemat: Option<&TwoDa>,
    ) -> Self {
        let (Some(appearance), Some(footstepsounds), Some(surfacemat)) =
            (appearance, footstepsounds, surfacemat)
        else {
            return Self::none();
        };
        let rows: Vec<SoundRow> = (0..footstepsounds.row_count())
            .map(|r| SoundRow {
                cells: footstepsounds
                    .columns
                    .iter()
                    .filter(|c| c.as_str() != "label")
                    .filter_map(|c| Some((c.to_ascii_lowercase(), text(footstepsounds, r, c)?)))
                    .collect(),
                pitch_offset: footstepsounds
                    .cell_by_name(r, "pitchoffset")
                    .and_then(|v| v.trim().parse::<f64>().ok())
                    .filter(|v| v.is_finite())
                    .map_or(0.0, |v| v.clamp(-MAX_PITCH_OFFSET, MAX_PITCH_OFFSET)),
            })
            .collect();
        let appearance_types = (0..appearance.row_count())
            .map(|r| {
                text(appearance, r, "footsteptype")?
                    .parse::<usize>()
                    .ok()
                    .filter(|i| *i < rows.len())
            })
            .collect();
        let surface_stems = (0..surfacemat.row_count())
            .map(|r| text(surfacemat, r, "name"))
            .collect();
        Self {
            appearance_types,
            rows,
            surface_stems,
        }
    }

    /// Reads the three tables from the resource stack. Empty if one is missing
    /// or does not parse (a synthetic module has none).
    #[must_use]
    pub fn from_manager(manager: &ResourceManager) -> Self {
        let read = |name: &str| -> Option<TwoDa> {
            let key = ResourceKey::new(ResRef::new(name).ok()?, ResourceType::TwoDa);
            let found = manager.resolve(&key).ok()??;
            TwoDa::parse(&found.bytes).ok()
        };
        Self::from_tables(
            read("appearance").as_ref(),
            read("footstepsounds").as_ref(),
            read("surfacemat").as_ref(),
        )
    }

    /// The sounds of a creature with `appearance` (a row of `appearance.2da`)
    /// standing on `surface` (a row of `surfacemat.2da`).
    #[must_use]
    pub fn resolve(&self, appearance: i32, surface: u32) -> FootstepSounds {
        let footstep_type = usize::try_from(appearance)
            .ok()
            .and_then(|a| self.appearance_types.get(a).copied().flatten());
        let mut out = FootstepSounds {
            footstep_type,
            ..FootstepSounds::default()
        };
        let Some(row) = footstep_type.and_then(|t| self.rows.get(t)) else {
            return out;
        };
        out.pitch_offset = row.pitch_offset;
        out.rolling = row.cells.get("rolling").cloned();
        let stem = self
            .surface_stems
            .get(surface as usize)
            .and_then(Option::as_ref);
        if let Some(stem) = stem {
            for n in 0..VARIANTS {
                if let Some(resref) = row.cells.get(&format!("{stem}{n}"))
                    && !out.sounds.contains(resref)
                {
                    out.sounds.push(resref.clone());
                }
            }
        }
        out
    }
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

    /// Appearances 0 and 1 use sound row 0; 2 uses the droid-like row 1; 3
    /// uses row 2 (pitch shifted); 4 has none; 5 names a row past the table.
    fn footsteps() -> Footsteps {
        let appearance = table(
            &["label", "footsteptype"],
            &[
                &["a", "0"],
                &["b", "0"],
                &["c", "1"],
                &["d", "2"],
                &["e", "****"],
                &["f", "9"],
            ],
        );
        let sounds = table(
            &[
                "label",
                "pitchoffset",
                "rolling",
                "dirt0",
                "dirt1",
                "dirt2",
                "stone0",
                "stone1",
                "stone2",
            ],
            &[
                &["r0", "****", "****", "D0", "D1", "D1", "S0", "****", "****"],
                &[
                    "r1", "0.3", "Roll", "****", "****", "****", "****", "****", "****",
                ],
                &["r2", "-9", "****", "D0", "****", "****", "S0", "S1", "S2"],
            ],
        );
        let surface = table(
            &["label", "name"],
            &[
                &["NotDefined", "Dirt"],
                &["Dirt", "Dirt"],
                &["Obscuring", "****"],
                &["Stone", "Stone"],
                &["Grass", "Grass"],
            ],
        );
        Footsteps::from_tables(Some(&appearance), Some(&sounds), Some(&surface))
    }

    #[test]
    fn a_creature_and_a_surface_pick_a_set_of_lowercase_variants() {
        let f = footsteps();
        let dirt = f.resolve(0, 1);
        // Column order, lowercase, the repeated cell once, `****` dropped.
        assert_eq!(dirt.sounds, vec!["d0".to_owned(), "d1".to_owned()]);
        assert_eq!(dirt.footstep_type, Some(0));
        assert!(dirt.pitch_offset.abs() < f64::EPSILON);
        assert_eq!(f.resolve(1, 3).sounds, vec!["s0".to_owned()]);
        // Another creature of the same type sounds the same.
        assert_eq!(f.resolve(0, 3), f.resolve(1, 3));
    }

    #[test]
    fn the_pitch_offset_is_the_rows_and_is_bounded() {
        let f = footsteps();
        assert!((f.resolve(2, 1).pitch_offset - 0.3).abs() < 1e-9);
        assert!((f.resolve(3, 3).pitch_offset + MAX_PITCH_OFFSET).abs() < 1e-9);
        assert_eq!(f.resolve(3, 3).sounds.len(), 3);
    }

    #[test]
    fn a_droid_row_hands_on_its_rolling_loop_whatever_the_surface() {
        let f = footsteps();
        // Appearance 2 uses the rolling row: lowercase, any surface, even none.
        assert_eq!(f.resolve(2, 1).rolling.as_deref(), Some("roll"));
        assert_eq!(f.resolve(2, 3).rolling.as_deref(), Some("roll"));
        assert_eq!(f.resolve(2, 99).rolling.as_deref(), Some("roll"));
        // Rows without the cell, no row and no table have none.
        assert_eq!(f.resolve(0, 1).rolling, None);
        assert_eq!(f.resolve(4, 1).rolling, None);
        assert_eq!(Footsteps::none().resolve(0, 1).rolling, None);
    }

    #[test]
    fn a_missing_set_surface_or_table_is_silent() {
        let f = footsteps();
        // A row with no cell for the surface (a droid row, or no `grass` column).
        assert!(f.resolve(2, 1).sounds.is_empty());
        assert!(f.resolve(0, 4).sounds.is_empty());
        // A surface with no `name`, or past the table.
        assert!(f.resolve(0, 2).sounds.is_empty());
        assert!(f.resolve(0, 99).sounds.is_empty());
        // An appearance with `****`, past the table, past the sound rows or negative.
        for appearance in [4, 5, 50, -1] {
            let r = f.resolve(appearance, 1);
            assert!(
                r.sounds.is_empty() && r.footstep_type.is_none(),
                "{appearance}"
            );
        }
        assert!(Footsteps::none().resolve(0, 1).sounds.is_empty());
        assert!(Footsteps::none().is_empty());
        assert!(!f.is_empty());
        // One missing table loses everything.
        let t = table(&["label"], &[&["x"]]);
        assert!(Footsteps::from_tables(Some(&t), None, Some(&t)).is_empty());
    }
}
