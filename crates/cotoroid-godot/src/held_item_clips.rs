// SPDX-License-Identifier: GPL-3.0-or-later

//! The animations that hide what a creature holds (ADR-0033 amendment 5).
//!
//! `animations.2da` has a column `hideequippeditems`: while an animation with
//! 1 there plays, the items in both hands are not drawn. The column is read by
//! the name of the clip the body really plays, so a model without the clip,
//! which plays its resting loop instead, keeps its weapon in hand, and a mod
//! that changes a row changes which clips hide. There is no rule for the end of
//! a clip: a creature stays empty-handed until another clip starts.
//!
//! Read once when a session opens, from the resource stack it already holds.
//! Presentation only: the core never knows.

use std::collections::BTreeSet;

use cotoroid_formats::twoda::TwoDa;
use cotoroid_resources::{ResRef, ResourceKey, ResourceManager, ResourceType};

/// The clip names whose row hides the held items, in lower case. Empty when
/// the stack has no `animations.2da`, which hides nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HeldItemClips {
    names: BTreeSet<String>,
}

impl HeldItemClips {
    /// From `animations.2da`. A blank or unreadable cell hides nothing; of
    /// several rows with one name, one that hides is enough.
    #[must_use]
    pub fn from_table(animations: &TwoDa) -> Self {
        let names = (0..animations.row_count())
            .filter(|row| {
                animations
                    .cell_by_name(*row, "hideequippeditems")
                    .and_then(|c| c.trim().parse::<i32>().ok())
                    .is_some_and(|v| v != 0)
            })
            .filter_map(|row| animations.cell_by_name(row, "name"))
            .map(|name| name.trim().to_ascii_lowercase())
            .filter(|name| !name.is_empty() && name != "****")
            .collect();
        Self { names }
    }

    /// Reads the table from the resource stack; empty when it is missing or
    /// does not parse (a synthetic module has none).
    #[must_use]
    pub fn from_manager(manager: &ResourceManager) -> Self {
        let read = || -> Option<TwoDa> {
            let key = ResourceKey::new(ResRef::new("animations").ok()?, ResourceType::TwoDa);
            let found = manager.resolve(&key).ok()??;
            TwoDa::parse(&found.bytes).ok()
        };
        read().map_or_else(Self::default, |table| Self::from_table(&table))
    }

    /// Whether the held items are hidden while the body plays `clip`.
    #[must_use]
    pub fn hides(&self, clip: &str) -> bool {
        self.names.contains(&clip.to_ascii_lowercase())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(rows: &[(Option<&str>, Option<&str>)]) -> TwoDa {
        let mut t = TwoDa::new(vec!["name".into(), "hideequippeditems".into()]);
        for (name, hide) in rows {
            t.push_row(vec![name.map(str::to_owned), hide.map(str::to_owned)]);
        }
        t
    }

    #[test]
    fn the_column_says_which_clips_hide_the_held_items() {
        let clips = HeldItemClips::from_table(&table(&[
            (Some("syn_idle"), Some("0")),
            (Some("Syn_Work"), Some("1")),
            (Some("syn_blank"), None),
            (Some("syn_text"), Some("x")),
            (None, Some("1")),
        ]));
        assert!(clips.hides("syn_work") && clips.hides("SYN_WORK"));
        for clip in ["syn_idle", "syn_blank", "syn_text", "syn_other", ""] {
            assert!(!clips.hides(clip), "{clip}");
        }
    }

    #[test]
    fn a_table_without_the_column_hides_nothing() {
        let mut t = TwoDa::new(vec!["name".into()]);
        t.push_row(vec![Some("syn_work".into())]);
        assert_eq!(HeldItemClips::from_table(&t), HeldItemClips::default());
    }
}
