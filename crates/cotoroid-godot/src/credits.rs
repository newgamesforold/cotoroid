// SPDX-License-Identifier: GPL-3.0-or-later

//! The rows of the credits table, for the ending screen (ADR-0050).
//!
//! The campaign's end rolls the credits. The core runs no sequence
//! (`StartCreditSequence` only notes that it was called); what is rolled is
//! content: the `name` column of the profile's `credits.2da`, a talk-table
//! reference per row, in row order. The adapter reads the table once when a
//! session opens, as it does the other presentation tables, and resolves the
//! text from the attached talk table when the screen asks. Nothing is stored
//! or committed: a profile without the table, or a synthetic module, has no
//! rows and the screen shows only its fixed words. Presentation only.

use cotoroid_formats::twoda::TwoDa;
use cotoroid_resources::{GameId, ResRef, ResourceKey, ResourceManager, ResourceType};

/// The talk-table references of the credits rows, in row order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CreditRows {
    strrefs: Vec<u32>,
}

impl CreditRows {
    /// No rows.
    #[must_use]
    pub fn none() -> Self {
        Self::default()
    }

    /// The rows of `credits.2da`: the `name` cell of each row that holds a
    /// whole non-negative number (an empty, `****` or malformed cell is
    /// left out).
    #[must_use]
    pub fn from_table(table: &TwoDa) -> Self {
        let strrefs = (0..table.row_count())
            .filter_map(|row| table.cell_by_name(row, "name")?.trim().parse::<u32>().ok())
            .collect();
        Self { strrefs }
    }

    /// Reads `credits.2da` from the resource stack; no rows if it is missing
    /// or does not parse, or if the game's credits are a film (ADR-0050
    /// amendment 1: KotOR II still ships the first game's table).
    #[must_use]
    pub fn from_manager(manager: &ResourceManager) -> Self {
        let table = ResRef::new("credits")
            .ok()
            .map(|r| ResourceKey::new(r, ResourceType::TwoDa))
            .and_then(|key| manager.resolve(&key).ok()?)
            .and_then(|found| TwoDa::parse(&found.bytes).ok());
        table
            .as_ref()
            .map_or_else(Self::none, |t| Self::rolled(manager.game(), t))
    }

    /// What `game` rolls of its table: nothing where the credits are a film.
    fn rolled(game: GameId, table: &TwoDa) -> Self {
        if game.traits().credits_are_a_film {
            Self::none()
        } else {
            Self::from_table(table)
        }
    }

    /// The references, in order.
    #[must_use]
    pub fn strrefs(&self) -> &[u32] {
        &self.strrefs
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(rows: &[&str]) -> TwoDa {
        let mut t = TwoDa::new(vec!["label".to_owned(), "name".to_owned()]);
        for (i, cell) in rows.iter().enumerate() {
            t.push_row(vec![Some(format!("row{i}")), Some((*cell).to_owned())]);
        }
        t
    }

    #[test]
    fn rows_come_in_order_and_unusable_cells_are_left_out() {
        let rows = CreditRows::from_table(&table(&["7", "****", "-1", "x", " 12 ", ""]));
        assert_eq!(rows.strrefs(), &[7, 12]);
    }

    #[test]
    fn a_table_without_the_column_has_no_rows() {
        let mut t = TwoDa::new(vec!["label".to_owned()]);
        t.push_row(vec![Some("a".to_owned())]);
        assert!(CreditRows::from_table(&t).strrefs().is_empty());
        assert!(CreditRows::none().strrefs().is_empty());
    }

    #[test]
    fn a_game_whose_credits_are_a_film_has_no_rows() {
        let t = table(&["5", "6"]);
        assert_eq!(CreditRows::rolled(GameId::K1, &t).strrefs(), [5, 6]);
        assert!(CreditRows::rolled(GameId::K2, &t).strrefs().is_empty());
    }

    #[test]
    fn the_synthetic_stack_has_no_credits_table() {
        let manager = cotoroid_core::synthetic::manager().unwrap();
        assert!(CreditRows::from_manager(&manager).strrefs().is_empty());
    }
}
