// SPDX-License-Identifier: GPL-3.0-or-later

//! Pazaak cards as content gives them (ADR-0043).
//!
//! * **The opponents' decks** are `pazaakdecks.2da`: ten cells `card0` to
//!   `card9` per row, each `+N`, `-N` or `*N` (a plus, a minus and a flip
//!   card of value N). `PlayPazaak`'s first argument is the row. KotOR II's
//!   table also names the five special cards ([`SPECIAL_CELLS`]).
//! * **The player's cards** are items whose base item row is labelled
//!   `pazaak_card`. The 18 card templates carry no item property; the card
//!   is told by the tag's trailing number `n` (1 to 18): kind `(n-1) / 6`
//!   (plus, minus, flip) and value `(n-1) % 6 + 1`. That reading is
//!   provisional: the order of the
//!   templates is the only evidence, together with the walkthrough's price
//!   of the dearest card, a flip card of value 1. KotOR II adds five
//!   templates, 19 to 23 ([`SPECIAL_TAGS`]); the special cards are read only
//!   where the game has them (`GameTraits::pazaak`).

use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::{PazaakCard, PazaakCardKind};

use super::SIDE_DECK_SIZE;

/// The label of the base item row of a side-deck card (lowercase).
pub const CARD_BASE_ITEM_LABEL: &str = "pazaak_card";

/// The highest value of a side-deck card.
pub const SIDE_CARD_MAX: u8 = 6;

/// How `pazaakdecks.2da` writes the special cards (KotOR II).
pub const SPECIAL_CELLS: [(&str, PazaakCardKind); 5] = [
    ("TT", PazaakCardKind::Tiebreaker),
    ("$$", PazaakCardKind::Double),
    ("F1", PazaakCardKind::FlipTwoFour),
    ("F2", PazaakCardKind::FlipThreeSix),
    ("VV", PazaakCardKind::Variable),
];

/// The trailing tag numbers of the special cards' items (KotOR II); the items'
/// model variation is the same number.
pub const SPECIAL_TAGS: [(u32, PazaakCardKind); 5] = [
    (19, PazaakCardKind::Variable),
    (20, PazaakCardKind::Double),
    (21, PazaakCardKind::Tiebreaker),
    (22, PazaakCardKind::FlipTwoFour),
    (23, PazaakCardKind::FlipThreeSix),
];

/// Parses a deck cell: `+3`, `-2`, `*6`.
#[must_use]
pub fn parse_cell(cell: &str) -> Option<PazaakCard> {
    let cell = cell.trim();
    let kind = match cell.chars().next()? {
        '+' => PazaakCardKind::Plus,
        '-' => PazaakCardKind::Minus,
        '*' => PazaakCardKind::Flip,
        _ => return None,
    };
    let value: u8 = cell[1..].trim().parse().ok()?;
    (1..=SIDE_CARD_MAX)
        .contains(&value)
        .then_some(PazaakCard { kind, value })
}

/// A special card with its fixed value ([`PazaakCard::value`]).
#[must_use]
pub const fn special_card(kind: PazaakCardKind) -> PazaakCard {
    PazaakCard {
        kind,
        value: match kind {
            PazaakCardKind::Double => 0,
            PazaakCardKind::Variable => 2,
            _ => 1,
        },
    }
}

/// The special card of a deck cell.
fn parse_special_cell(cell: &str) -> Option<PazaakCard> {
    let cell = cell.trim();
    SPECIAL_CELLS
        .iter()
        .find(|(c, _)| c.eq_ignore_ascii_case(cell))
        .map(|(_, kind)| special_card(*kind))
}

/// The card an item tag stands for (module docs), or `None`; `special` when
/// the game has the special cards.
#[must_use]
pub fn card_of_tag(tag: &str, special: bool) -> Option<PazaakCard> {
    let digits: String = tag
        .chars()
        .rev()
        .take_while(char::is_ascii_digit)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    let n: u32 = digits.parse().ok()?;
    if special && let Some((_, kind)) = SPECIAL_TAGS.iter().find(|(t, _)| *t == n) {
        return Some(special_card(*kind));
    }
    if !(1..=18).contains(&n) {
        return None;
    }
    let kind = match (n - 1) / 6 {
        0 => PazaakCardKind::Plus,
        1 => PazaakCardKind::Minus,
        _ => PazaakCardKind::Flip,
    };
    Some(PazaakCard {
        kind,
        value: u8::try_from((n - 1) % 6 + 1).unwrap_or(1),
    })
}

/// The opponents' decks (`pazaakdecks.2da`), content.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeckTable {
    rows: Vec<Vec<PazaakCard>>,
}

impl DeckTable {
    /// The table from a parsed 2DA. A cell that is not a card is skipped;
    /// `special` when the game has the special cards.
    #[must_use]
    pub fn from_twoda(table: &TwoDa, special: bool) -> Self {
        let rows = (0..table.row_count())
            .map(|row| {
                (0..SIDE_DECK_SIZE)
                    .filter_map(|i| {
                        table.cell_by_name(row, &format!("card{i}")).and_then(|c| {
                            parse_cell(c).or_else(|| parse_special_cell(c).filter(|_| special))
                        })
                    })
                    .collect()
            })
            .collect();
        Self { rows }
    }

    /// The cards of a row, `None` for a number that is not a row.
    #[must_use]
    pub fn deck(&self, row: i32) -> Option<&[PazaakCard]> {
        usize::try_from(row)
            .ok()
            .and_then(|r| self.rows.get(r))
            .map(Vec::as_slice)
    }

    /// The row count.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether there are no rows.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_and_tags_decode() {
        assert_eq!(
            parse_cell("+3"),
            Some(PazaakCard {
                kind: PazaakCardKind::Plus,
                value: 3
            })
        );
        assert_eq!(parse_cell("*6").map(|c| c.kind), Some(PazaakCardKind::Flip));
        assert_eq!(parse_cell("-7"), None);
        assert_eq!(parse_cell("****"), None);
        assert_eq!(
            card_of_tag("x_i_card_013", false),
            Some(PazaakCard {
                kind: PazaakCardKind::Flip,
                value: 1
            })
        );
        assert_eq!(
            card_of_tag("card_012", false).map(|c| (c.kind, c.value)),
            Some((PazaakCardKind::Minus, 6))
        );
        assert_eq!(card_of_tag("card_019", false), None);
        assert_eq!(card_of_tag("card", false), None);
    }

    #[test]
    fn the_special_cards_are_read_only_where_the_game_has_them() {
        for (n, kind) in SPECIAL_TAGS {
            let tag = format!("card_{n:03}");
            assert_eq!(card_of_tag(&tag, true), Some(special_card(kind)));
            assert_eq!(card_of_tag(&tag, false), None);
        }
        // The cards both games have are read alike, and nothing follows 23.
        assert_eq!(
            card_of_tag("card_013", true),
            card_of_tag("card_013", false)
        );
        for tag in [
            "card_000",
            "card_024",
            "card_99999999999999999999",
            "",
            "é19é",
        ] {
            assert_eq!(card_of_tag(tag, true), None, "{tag}");
        }
    }

    #[test]
    fn a_deck_table_reads_the_special_cells_and_skips_what_is_no_card() {
        let mut t = TwoDa::new((0..10).map(|i| format!("card{i}")).collect());
        let cells = ["TT", "$$", "F1", "F2", "VV", "+3", "F3", "$", "é", "+é"];
        t.push_row(cells.iter().map(|c| Some((*c).to_owned())).collect());
        let kinds = |special| -> Vec<PazaakCardKind> {
            let table = DeckTable::from_twoda(&t, special);
            table.deck(0).unwrap().iter().map(|c| c.kind).collect()
        };
        assert_eq!(
            kinds(true),
            [
                PazaakCardKind::Tiebreaker,
                PazaakCardKind::Double,
                PazaakCardKind::FlipTwoFour,
                PazaakCardKind::FlipThreeSix,
                PazaakCardKind::Variable,
                PazaakCardKind::Plus,
            ]
        );
        assert_eq!(kinds(false), [PazaakCardKind::Plus]);
    }
}
