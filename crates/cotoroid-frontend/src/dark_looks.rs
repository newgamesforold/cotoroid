// SPDX-License-Identifier: GPL-3.0-or-later

//! The face and the portrait of a creature on the dark side
//! (`specs/module-loading.md` "Alignment looks").
//!
//! `heads.2da` names up to four dark textures for a head (`headtexe`,
//! `headtexve`, `headtexvve`, `headtexvvve`) and `portraits.2da` four dark
//! pictures for a portrait (`baseresrefe` and so on), for both games. Which
//! one is due is the core's rule ([`cotoroid_core::alignment::dark_stage`]);
//! here are the tables. A cell the content leaves empty names nothing: the
//! usual face stays. Presentation only.

use std::collections::BTreeMap;

use cotoroid_core::alignment::DARK_STAGES;
use cotoroid_formats::twoda::TwoDa;

/// The suffix of the columns of each stage, from the mildest.
const SUFFIX: [&str; DARK_STAGES as usize] = ["e", "ve", "vve", "vvve"];

type Stages = [Option<String>; DARK_STAGES as usize];

/// The dark looks of a profile's tables.
#[derive(Debug, Default)]
pub struct DarkLooks {
    /// `appearance.2da` row -> its `heads.2da` row (`normalhead`, else
    /// `backuphead`, as the core picks the head model).
    head_of_appearance: Vec<Option<usize>>,
    /// `appearance.2da` rows whose bodies are partly another row's (a model
    /// cell of `&` and a number), with the row that has the bare split body.
    linked: BTreeMap<usize, usize>,
    /// `heads.2da`: the head model and its dark textures.
    heads: Vec<(Option<String>, Stages)>,
    /// `portraits.2da`: the usual picture and the dark ones.
    portraits: Vec<(Option<String>, Stages)>,
}

/// A cell as a resref: trimmed, lowercase, `None` when blank or `****`.
fn resref(table: &TwoDa, row: usize, column: &str) -> Option<String> {
    let v = table.cell_by_name(row, column)?.trim();
    (!v.is_empty() && v != "****").then(|| v.to_ascii_lowercase())
}

fn rows(table: Option<&TwoDa>, name: &str, prefix: &str) -> Vec<(Option<String>, Stages)> {
    let Some(table) = table else {
        return Vec::new();
    };
    (0..table.row_count())
        .map(|row| {
            let dark = SUFFIX.map(|s| resref(table, row, &format!("{prefix}{s}")));
            (resref(table, row, name), dark)
        })
        .collect()
}

/// The dark resref of `stage` (1 to 4) in `stages`.
fn at(stages: &Stages, stage: u8) -> Option<&str> {
    stages.get(usize::from(stage.checked_sub(1)?))?.as_deref()
}

impl DarkLooks {
    /// Reads the three tables; a missing one gives no dark looks.
    #[must_use]
    pub fn from_tables(
        appearance: Option<&TwoDa>,
        heads: Option<&TwoDa>,
        portraits: Option<&TwoDa>,
    ) -> Self {
        let head_of_appearance = appearance.map_or_else(Vec::new, |t| {
            (0..t.row_count())
                .map(|row| {
                    ["normalhead", "backuphead"]
                        .into_iter()
                        .find_map(|c| t.cell_by_name(row, c)?.trim().parse().ok())
                })
                .collect()
        });
        let mut linked = BTreeMap::new();
        for (t, row) in appearance
            .into_iter()
            .flat_map(|t| (0..t.row_count()).map(move |r| (t, r)))
        {
            let pointer = |letter: char| -> Option<usize> {
                let cell = t.cell_by_name(row, &format!("model{letter}"))?;
                cell.trim().strip_prefix('&')?.parse().ok()
            };
            if let Some(bare) = pointer('a') {
                linked.insert(row, bare);
            } else if ('b'..='n').any(|l| pointer(l).is_some()) {
                linked.insert(row, row);
            }
        }
        Self {
            head_of_appearance,
            linked,
            heads: rows(heads, "head", "headtex"),
            portraits: rows(portraits, "baseresref", "baseresref"),
        }
    }

    /// The texture the head model `head` of a creature with `appearance` shows
    /// at `stage`. The row is the appearance's own when it names that model,
    /// else the first row that does (a script changed the body and the head
    /// stayed). `None`: the model's own texture.
    #[must_use]
    pub fn head_texture(&self, appearance: i32, head: &str, stage: u8) -> Option<&str> {
        let is_head = |row: &&(Option<String>, Stages)| {
            row.0
                .as_deref()
                .is_some_and(|m| m.eq_ignore_ascii_case(head))
        };
        let own = usize::try_from(appearance)
            .ok()
            .and_then(|a| *self.head_of_appearance.get(a)?)
            .and_then(|h| self.heads.get(h))
            .filter(is_head);
        at(&own.or_else(|| self.heads.iter().find(is_head))?.1, stage)
    }

    /// The head model of a creature of row `appearance` that has none by its
    /// template because its body is a full model, when other armour makes it
    /// another row's split body (KotOR II's Handmaiden).
    /// `None` for every other row.
    #[must_use]
    pub fn linked_head(&self, appearance: i32) -> Option<&str> {
        let row = self.linked.get(&usize::try_from(appearance).ok()?)?;
        let head = (*self.head_of_appearance.get(*row)?)?;
        self.heads.get(head)?.0.as_deref()
    }

    /// The picture that stands for the portrait `base` at `stage`. `None`: the
    /// usual one.
    #[must_use]
    pub fn portrait(&self, base: &str, stage: u8) -> Option<&str> {
        let row = self.portraits.iter().find(|(b, _)| {
            b.as_deref()
                .is_some_and(|b| b.eq_ignore_ascii_case(base.trim()))
        })?;
        at(&row.1, stage)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(columns: &[&str], rows: &[&[&str]]) -> TwoDa {
        let mut t = TwoDa::new(columns.iter().map(|c| (*c).to_owned()).collect());
        for row in rows {
            t.push_row(row.iter().map(|c| Some((*c).to_owned())).collect());
        }
        t
    }

    fn looks() -> DarkLooks {
        let appearance = table(
            &["normalhead", "backuphead"],
            &[
                &["1", "****"],
                &["****", "0"],
                &["****", "****"],
                &["2", ""],
            ],
        );
        let heads = table(
            &["head", "headtexvvve", "headtexvve", "headtexve", "headtexe"],
            &[
                &["SYN_H0", "****", "****", "****", "****"],
                &["SYN_H1", "Syn_H1D", "Syn_H1D3", "Syn_H1D2", "Syn_H1D1"],
                // The same model as row 1 with one dark look only.
                &["syn_h1", "syn_x", "", "", ""],
            ],
        );
        let portraits = table(
            &[
                "baseresref",
                "baseresrefe",
                "baseresrefve",
                "baseresrefvve",
                "baseresrefvvve",
            ],
            &[
                &["****", "a", "b", "c", "d"],
                &["PO_Syn", "PO_Syn1", "PO_Syn2", "PO_Syn3", "PO_Syn4"],
                &["po_plain", "****", "****", "****", "****"],
            ],
        );
        DarkLooks::from_tables(Some(&appearance), Some(&heads), Some(&portraits))
    }

    #[test]
    fn a_head_takes_the_texture_of_its_row_and_stage() {
        let l = looks();
        let shown: Vec<_> = (0..=5).map(|s| l.head_texture(0, "syn_h1", s)).collect();
        assert_eq!(
            shown,
            [
                None,
                Some("syn_h1d1"),
                Some("syn_h1d2"),
                Some("syn_h1d3"),
                Some("syn_h1d"),
                None
            ]
        );
        // The appearance's own row goes before another row of the same model.
        assert_eq!(l.head_texture(3, "SYN_H1", 4), Some("syn_x"));
        assert_eq!(l.head_texture(3, "SYN_H1", 1), None);
        // No dark textures, an unknown model.
        assert_eq!(l.head_texture(1, "syn_h0", 4), None);
        assert_eq!(l.head_texture(0, "syn_h9", 4), None);
        // The body changed and the head stayed: the model's first row.
        assert_eq!(l.head_texture(2, "syn_h1", 1), Some("syn_h1d1"));
        assert_eq!(l.head_texture(-1, "syn_h1", 1), Some("syn_h1d1"));
    }

    #[test]
    fn a_portrait_takes_the_picture_of_its_stage() {
        let l = looks();
        assert_eq!(l.portrait("po_syn", 0), None);
        assert_eq!(l.portrait("po_syn", 1), Some("po_syn1"));
        assert_eq!(l.portrait("PO_SYN", 4), Some("po_syn4"));
        assert_eq!(l.portrait("po_plain", 4), None);
        assert_eq!(l.portrait("no_such", 4), None);
    }

    #[test]
    fn a_row_that_points_at_another_has_its_head() {
        let appearance = table(
            &["normalhead", "modela", "modelb", "modelc"],
            &[
                &["****", "&1", "syn_clothes", "&1"],
                &["1", "syn_bare", "&0", "syn_c"],
                &["1", "syn_bare", "syn_b", "syn_c"],
            ],
        );
        let heads = table(&["head"], &[&["syn_h0"], &["SYN_H1"]]);
        let l = DarkLooks::from_tables(Some(&appearance), Some(&heads), None);
        assert_eq!(l.linked_head(0), Some("syn_h1"));
        assert_eq!(l.linked_head(1), Some("syn_h1"));
        assert_eq!(l.linked_head(2), None, "it points at nothing");
        assert_eq!(l.linked_head(-1), None);
    }

    #[test]
    fn without_tables_nothing_is_dark() {
        let l = DarkLooks::from_tables(None, None, None);
        assert_eq!(l.head_texture(0, "syn_h1", 4), None);
        assert_eq!(l.portrait("po_syn", 4), None);
    }
}
