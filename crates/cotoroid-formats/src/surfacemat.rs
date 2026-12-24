// SPDX-License-Identifier: GPL-3.0-or-later

//! The walkable flags of the installation's `surfacemat.2da`.
//!
//! A walkmesh face stores a surface-material id (`specs/formats/walkmesh.md`,
//! "Surface materials"); whether the face can be walked on comes from the
//! `Walk` column of `surfacemat.2da` in the content, never from code (xoreos
//! `Module::loadSurfaceTypes`, reone `Surfaces::init`, KotOR.js
//! `SurfaceMaterial.From2DA` all read it from the table). Moved here from
//! `cotoroid-cli` so the core walkmesh can use it.

use crate::twoda::TwoDa;

/// Which surface materials are walkable, from the installation's
/// `surfacemat.2da` (column `Walk`), indexed by material id.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SurfaceTable {
    walkable: Vec<Option<bool>>,
    grass: Vec<bool>,
}

impl SurfaceTable {
    /// Build from the parsed 2DA. A row whose `Walk` cell is `1` is walkable,
    /// `0` is not, anything else (including an empty cell) is unknown.
    #[must_use]
    pub fn from_twoda(table: &TwoDa) -> Self {
        let col = table.column_index("Walk");
        let walkable = (0..table.row_count())
            .map(|row| match col.and_then(|c| table.cell(row, c)) {
                Some("1") => Some(true),
                Some("0") => Some(false),
                _ => None,
            })
            .collect();
        let grass_col = table.column_index("Grass");
        let grass = (0..table.row_count())
            .map(|row| grass_col.and_then(|c| table.cell(row, c)) == Some("1"))
            .collect();
        Self { walkable, grass }
    }

    /// A table from explicit flags (tests and synthetic content).
    #[must_use]
    pub fn from_flags(walkable: Vec<Option<bool>>) -> Self {
        Self {
            walkable,
            grass: Vec::new(),
        }
    }

    /// Number of rows.
    #[must_use]
    pub fn len(&self) -> usize {
        self.walkable.len()
    }

    /// True if the table has no rows.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.walkable.is_empty()
    }

    /// The material ids whose `Grass` cell is `1`, ascending (grass grows on
    /// them; reone `Surfaces::getGrassSurfaces`).
    #[must_use]
    pub fn grass_materials(&self) -> Vec<u32> {
        self.grass
            .iter()
            .enumerate()
            .filter(|(_, g)| **g)
            .filter_map(|(i, _)| u32::try_from(i).ok())
            .collect()
    }

    /// Walkable flag of a material id; `None` when unknown or out of range.
    #[must_use]
    pub fn walkable(&self, material: u32) -> Option<bool> {
        self.walkable
            .get(usize::try_from(material).ok()?)
            .copied()
            .flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surface_table_reads_the_walk_column() {
        let mut t = TwoDa::new(vec!["Label".into(), "Walk".into(), "Grass".into()]);
        t.push_row(vec![Some("x".into()), Some("0".into()), None]);
        t.push_row(vec![Some("y".into()), Some("1".into()), Some("1".into())]);
        t.push_row(vec![Some("z".into()), None, Some("0".into())]);
        let s = SurfaceTable::from_twoda(&t);
        assert_eq!(s.len(), 3);
        assert_eq!(s.walkable(0), Some(false));
        assert_eq!(s.walkable(1), Some(true));
        assert_eq!(s.walkable(2), None);
        assert_eq!(s.walkable(99), None);
        assert_eq!(s.walkable(u32::MAX), None);
        assert_eq!(s.grass_materials(), vec![1]);
        assert!(
            SurfaceTable::from_flags(vec![Some(true)])
                .grass_materials()
                .is_empty()
        );
        assert!(SurfaceTable::from_twoda(&TwoDa::new(vec!["A".into()])).is_empty());
        assert_eq!(
            SurfaceTable::from_flags(vec![Some(true)]).walkable(0),
            Some(true)
        );
    }
}
