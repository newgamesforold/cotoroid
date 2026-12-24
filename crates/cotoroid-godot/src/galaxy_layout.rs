// SPDX-License-Identifier: GPL-3.0-or-later

//! Engine-free display data of the galaxy map screen (ADR-0040 amendment 2):
//! each planet row's model and icon from the planet table (`planetary.2da`,
//! columns `model` and `icon`), and where the original layout (`galaxymap.gui`)
//! draws it, found by the row's `guitag` matching a control's `TAG`. Presentation
//! only: none of it reaches the core, and a planet the layout does not place is
//! left for the frontend to place.

use std::collections::BTreeMap;

use cotoroid_formats::gff::{Gff, Struct};
use cotoroid_formats::twoda::TwoDa;

/// One planet row's display data.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PlanetPlace {
    /// The row of the planet table.
    pub row: usize,
    /// The `model` resref, lowercased; empty when the cell is blank.
    pub model: String,
    /// The `icon` resref, lowercased; empty when the cell is blank.
    pub icon: String,
    /// The centre of the row's control in the layout, scaled to the box that
    /// holds every placed planet: 0 to 1 on each axis. `None` when the layout
    /// has no control with the row's tag (or the row has no tag).
    pub at: Option<[f32; 2]>,
}

/// The display data of every planet row, and the width-to-height ratio of the
/// box the placed planets span in the layout (1 when fewer than two are placed
/// or the box is flat).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct GalaxyLayout {
    /// One entry per planet table row, in row order.
    pub planets: Vec<PlanetPlace>,
    /// Width over height of the placed planets' box.
    pub aspect: f32,
}

fn cell(table: &TwoDa, row: usize, column: &str) -> String {
    table
        .cell_by_name(row, column)
        .map(str::trim)
        .filter(|c| !c.is_empty() && *c != "****")
        .map(str::to_ascii_lowercase)
        .unwrap_or_default()
}

/// Every control's tag (lowercased) and its extent's centre, in tree order. The
/// first control with a tag wins a duplicate.
fn centres(s: &Struct, out: &mut BTreeMap<String, [f32; 2]>) {
    for control in s.get_list("CONTROLS").unwrap_or(&[]) {
        if let (Some(tag), Some(extent)) = (control.get_string("TAG"), control.get_struct("EXTENT"))
        {
            let num = |label: &str| {
                extent
                    .get_integer(label)
                    .and_then(|v| i32::try_from(v).ok())
            };
            if let (Some(left), Some(top), Some(width), Some(height)) =
                (num("LEFT"), num("TOP"), num("WIDTH"), num("HEIGHT"))
            {
                #[allow(clippy::cast_precision_loss)]
                let centre = [
                    left as f32 + width as f32 / 2.0,
                    top as f32 + height as f32 / 2.0,
                ];
                if !tag.is_empty() {
                    out.entry(tag.to_ascii_lowercase()).or_insert(centre);
                }
            }
        }
        centres(control, out);
    }
}

/// The layout of the planet table `table` over the original layout `gui` (none
/// when the content has no such file).
#[must_use]
pub fn galaxy_layout(table: &TwoDa, gui: Option<&Gff>) -> GalaxyLayout {
    let mut found = BTreeMap::new();
    if let Some(gui) = gui {
        centres(&gui.root, &mut found);
    }
    let mut planets: Vec<PlanetPlace> = (0..table.row_count())
        .map(|row| PlanetPlace {
            row,
            model: cell(table, row, "model"),
            icon: cell(table, row, "icon"),
            at: Some(cell(table, row, "guitag"))
                .filter(|t| !t.is_empty())
                .and_then(|t| found.get(&t).copied()),
        })
        .collect();
    let placed: Vec<[f32; 2]> = planets.iter().filter_map(|p| p.at).collect();
    let (mut min, mut max) = ([f32::MAX; 2], [f32::MIN; 2]);
    for c in &placed {
        for axis in 0..2 {
            min[axis] = min[axis].min(c[axis]);
            max[axis] = max[axis].max(c[axis]);
        }
    }
    let span = [max[0] - min[0], max[1] - min[1]];
    for p in &mut planets {
        if let Some(c) = p.at {
            p.at = Some([0, 1].map(|axis| {
                if span[axis] > 0.0 {
                    (c[axis] - min[axis]) / span[axis]
                } else {
                    0.5
                }
            }));
        }
    }
    let aspect = if placed.len() >= 2 && span[0] > 0.0 && span[1] > 0.0 {
        span[0] / span[1]
    } else {
        1.0
    };
    GalaxyLayout { planets, aspect }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_formats::gff::{FileType, Value};

    fn table(rows: &[[&str; 4]]) -> TwoDa {
        let mut t = TwoDa::new(
            ["label", "icon", "model", "guitag"]
                .map(String::from)
                .to_vec(),
        );
        for r in rows {
            t.push_row(r.iter().map(|c| Some((*c).to_owned())).collect());
        }
        t
    }

    fn control(tag: &str, extent: [i32; 4]) -> Struct {
        let mut e = Struct::new(0);
        for (label, v) in ["LEFT", "TOP", "WIDTH", "HEIGHT"].into_iter().zip(extent) {
            e.push(label, Value::Int(v));
        }
        let mut c = Struct::new(0);
        c.push("TAG", Value::ExoString(tag.to_owned()));
        c.push("EXTENT", Value::Struct(Box::new(e)));
        c
    }

    fn gui(controls: Vec<Struct>) -> Gff {
        let mut g = Gff::new(FileType(*b"GUI "));
        g.root.push("CONTROLS", Value::List(controls));
        g
    }

    #[test]
    fn planets_are_placed_by_tag_and_scaled_to_their_box() {
        let t = table(&[
            ["Syn_A", "Ico_A", "Mdl_A", "LBL_A"],
            ["Syn_B", "****", "****", "lbl_b"],
            ["Syn_C", "ico_c", "mdl_c", "LBL_NONE"],
            ["Syn_D", "", "", "****"],
        ]);
        let mut frame = control("Frame", [0, 0, 640, 480]);
        frame.push(
            "CONTROLS",
            Value::List(vec![control("lbl_b", [290, 140, 20, 20])]),
        );
        let g = gui(vec![control("LBL_A", [90, 40, 20, 20]), frame]);
        let l = galaxy_layout(&t, Some(&g));
        assert_eq!(l.planets.len(), 4);
        assert_eq!(l.planets[0].model, "mdl_a");
        assert_eq!(l.planets[0].icon, "ico_a");
        assert_eq!(l.planets[0].at, Some([0.0, 0.0]));
        assert_eq!(l.planets[1].model, "");
        assert_eq!(l.planets[1].icon, "");
        assert_eq!(l.planets[1].at, Some([1.0, 1.0]));
        assert_eq!(l.planets[2].at, None);
        assert_eq!(l.planets[3].at, None);
        assert!((l.aspect - 2.0).abs() < 1e-6);
    }

    #[test]
    fn no_layout_places_nothing() {
        let t = table(&[["Syn_A", "ico", "mdl", "LBL_A"]]);
        let l = galaxy_layout(&t, None);
        assert_eq!(l.planets[0].at, None);
        assert!((l.aspect - 1.0).abs() < 1e-6);
    }

    #[test]
    fn one_placed_planet_sits_in_the_middle() {
        let t = table(&[["Syn_A", "ico", "mdl", "LBL_A"]]);
        let l = galaxy_layout(&t, Some(&gui(vec![control("lbl_a", [5, 5, 10, 10])])));
        assert_eq!(l.planets[0].at, Some([0.5, 0.5]));
        assert!((l.aspect - 1.0).abs() < 1e-6);
    }

    #[test]
    fn a_control_without_a_full_extent_is_skipped() {
        let t = table(&[["Syn_A", "ico", "mdl", "LBL_A"]]);
        let mut c = Struct::new(0);
        c.push("TAG", Value::ExoString("LBL_A".into()));
        let l = galaxy_layout(&t, Some(&gui(vec![c])));
        assert_eq!(l.planets[0].at, None);
    }
}
