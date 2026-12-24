// SPDX-License-Identifier: GPL-3.0-or-later

//! Which creatures may turn their head in a conversation: the `headtrack`,
//! `head_arc_h`, `head_arc_v` and `modeltype` columns of `appearance.2da`
//! (effects-gaps head turning, PROVISIONAL until confirmed against the original game).
//!
//! How the table sets the value, counted over the K1CP profile: `headtrack`
//! is a number on every row, 1 on 111 of 510 and 0 on the rest; there is no
//! `****`. The 111 are the party members, the player bodies and a few
//! creatures; most ordinary non-player characters are 0. The arcs are 30 and
//! 15 degrees on all rows but one; `headbone` is `****` everywhere, so the
//! bone cannot come from the table (the head model's `hturn_g` is used,
//! `scripts/head_turn.gd`). A cell that is not a number counts as 0 and is
//! reported (`why`), never silently.
//!
//! The values are read by the adapter and drawn by Godot; nothing here
//! reaches the core, the protocol or a save.

use cotoroid_formats::twoda::TwoDa;
use cotoroid_resources::{ResRef, ResourceKey, ResourceManager, ResourceType};

/// What `appearance.2da` says about one row's head.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeadTrack {
    /// `headtrack` is a non-zero number.
    pub track: bool,
    /// `modeltype` (a body with a separate head is `B`), empty when unset.
    pub model_type: String,
    /// `head_arc_h`, degrees (0 when unset). Informational: the turn range is
    /// the provisional human one in `scripts/head_turn.gd`.
    pub arc_h: i32,
    /// `head_arc_v`, degrees (0 when unset). Informational as above.
    pub arc_v: i32,
    /// Why the head cannot turn, empty when it can: `off` (`headtrack` 0),
    /// `unset` (no usable number).
    pub why: &'static str,
}

fn cell<'a>(table: &'a TwoDa, row: usize, column: &str) -> Option<&'a str> {
    let v = table.cell_by_name(row, column)?.trim();
    (!v.is_empty() && v != "****").then_some(v)
}

/// The head facts of `appearance.2da` row `row`; `None` when the row does not
/// exist.
#[must_use]
pub fn head_track(table: &TwoDa, row: usize) -> Option<HeadTrack> {
    if row >= table.row_count() {
        return None;
    }
    let number = |column: &str| cell(table, row, column).and_then(|v| v.parse::<i64>().ok());
    let track = number("headtrack");
    let clamp = |v: Option<i64>| i32::try_from(v.unwrap_or(0)).unwrap_or(0);
    Some(HeadTrack {
        track: track.is_some_and(|v| v != 0),
        model_type: cell(table, row, "modeltype")
            .unwrap_or_default()
            .to_ascii_uppercase(),
        arc_h: clamp(number("head_arc_h")),
        arc_v: clamp(number("head_arc_v")),
        why: match track {
            Some(0) => "off",
            None => "unset",
            Some(_) => "",
        },
    })
}

/// The head facts of row `appearance` read through the resource stack; `None`
/// when the table or the row is missing (a synthetic module has none).
#[must_use]
pub fn resolve(manager: &ResourceManager, appearance: i64) -> Option<HeadTrack> {
    let key = ResourceKey::new(ResRef::new("appearance").ok()?, ResourceType::TwoDa);
    let table = TwoDa::parse(&manager.resolve(&key).ok()??.bytes).ok()?;
    head_track(&table, usize::try_from(appearance).ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> TwoDa {
        let mut t = TwoDa::new(
            [
                "label",
                "modeltype",
                "headtrack",
                "head_arc_h",
                "head_arc_v",
            ]
            .map(str::to_owned)
            .to_vec(),
        );
        for row in [
            ["a", "B", "1", "30", "15"],
            ["b", "B", "0", "30", "15"],
            ["c", "F", "1", "40", "10"],
            ["d", "S", "****", "****", "****"],
            ["e", "B", "x", "30", "15"],
        ] {
            t.push_row(
                row.iter()
                    .map(|c| (*c != "****").then(|| (*c).to_owned()))
                    .collect(),
            );
        }
        t
    }

    #[test]
    fn headtrack_is_a_number_and_non_zero_means_yes() {
        let t = table();
        let a = head_track(&t, 0).expect("row");
        assert!(a.track && a.why.is_empty());
        assert_eq!((a.model_type.as_str(), a.arc_h, a.arc_v), ("B", 30, 15));
        let b = head_track(&t, 1).expect("row");
        assert!(!b.track);
        assert_eq!(b.why, "off");
    }

    #[test]
    fn an_unset_or_unreadable_cell_is_no_turn_and_says_so() {
        let t = table();
        for row in [3, 4] {
            let h = head_track(&t, row).expect("row");
            assert!(!h.track, "row {row}");
            assert_eq!(h.why, "unset", "row {row}");
        }
        assert_eq!(head_track(&t, 3).expect("row").arc_h, 0);
    }

    #[test]
    fn a_row_out_of_range_is_none() {
        assert!(head_track(&table(), 5).is_none());
    }

    #[test]
    fn a_non_biped_row_is_not_marked_as_one() {
        // `headtrack` 1 on a model type that is not `B`: the table allows it,
        // the frontend leaves the rig alone (it has no separate head).
        let c = head_track(&table(), 2).expect("row");
        assert!(c.track);
        assert_ne!(c.model_type, "B");
    }
}
