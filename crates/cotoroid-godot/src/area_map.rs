// SPDX-License-Identifier: GPL-3.0-or-later

//! The area map as the frontend draws it (ADR-0048, `specs/area-map.md`): the
//! picture's placement and the map notes, read from the area's `.are` and
//! `.git`, and the explored grid, worked out from where the party has stood
//! and what `RevealMap` revealed. Nothing here decides anything in the world.
//! The transform is the one reone computes (`docs/THIRD_PARTY.md`).

use std::collections::BTreeSet;

use cotoroid_core::EXPLORED_CELL_MM;
use cotoroid_formats::are::{Are, AreMap};
use cotoroid_formats::gff::{Gff, LocString, Struct, Value};
use cotoroid_protocol::MapView;

/// Grid cells around a place the party has stood that count as explored.
/// Provisional: the original's reach is not yet confirmed.
pub const WALK_REVEAL_CELLS: i32 = 1;

/// The most horizontal grid intervals.
const MAX_RES_X: i32 = 88;

/// A map note of the area's `.git`.
#[derive(Debug, Clone, PartialEq)]
pub struct MapNote {
    /// The waypoint's tag, as stored.
    pub tag: String,
    /// The note's text reference.
    pub strref: Option<u32>,
    /// The note's embedded text.
    pub text: Option<String>,
    /// World position in metres.
    pub position: (f32, f32),
    /// `MapNoteEnabled`.
    pub enabled: bool,
}

/// What an area's files say about its map.
#[derive(Debug, Clone, PartialEq)]
pub struct AreaMap {
    /// The placement of the picture.
    pub map: AreMap,
    /// The area's name.
    pub name: LocString,
    /// The notes, in file order.
    pub notes: Vec<MapNote>,
    /// The marker domain's width and height in map units
    /// (`GameTraits::map_domain`): the grid's rows follow its proportions.
    pub domain: (i32, i32),
}

impl AreaMap {
    /// Reads an area's map; `None` when the `.are` is unreadable, has no map
    /// or its reference points coincide. A missing or unreadable `.git` only
    /// leaves no notes.
    #[must_use]
    pub fn read(are: &[u8], git: Option<&[u8]>, domain: (i32, i32)) -> Option<Self> {
        let are = Are::from_gff(&Gff::parse(are).ok()?).ok()?;
        let map = are.map?;
        if map.world_pt1.0 == map.world_pt2.0 || map.world_pt1.1 == map.world_pt2.1 {
            return None;
        }
        let notes = git
            .and_then(|bytes| Gff::parse(bytes).ok())
            .map_or_else(Vec::new, |gff| {
                gff.root
                    .get_list("WaypointList")
                    .unwrap_or_default()
                    .iter()
                    .filter_map(map_note)
                    .collect()
            });
        Some(Self {
            map,
            name: are.name,
            notes,
            domain,
        })
    }

    /// Horizontal grid intervals: `MapResX`, but `0` or above 88 is 88. A
    /// negative value, which the research does not cover, is read as 88 too.
    #[must_use]
    pub fn intervals(&self) -> i32 {
        match self.map.res_x {
            1..=MAX_RES_X => self.map.res_x,
            _ => MAX_RES_X,
        }
    }

    /// Grid columns.
    #[must_use]
    pub fn columns(&self) -> i32 {
        self.intervals() + 1
    }

    /// Grid rows, in the domain's proportions: `max(1, trunc(X * height / width))`
    /// intervals with the float ratio of the research, plus one.
    #[must_use]
    pub fn rows(&self) -> i32 {
        #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
        let intervals = (self.intervals() as f32 * (self.domain.1 as f32 / self.domain.0 as f32))
            .trunc() as i32;
        intervals.max(1) + 1
    }

    /// A world position in metres on the map, 0..1 across the marker domain
    /// (outside for a place off the map).
    #[must_use]
    pub fn to_map(&self, x: f32, y: f32) -> (f32, f32) {
        let m = &self.map;
        let (dx, dy) = (m.world_pt1.0 - m.world_pt2.0, m.world_pt1.1 - m.world_pt2.1);
        if m.north_axis == 2 || m.north_axis == 3 {
            let scale_x = (m.map_pt1.1 - m.map_pt2.1) / dx;
            let scale_y = (m.map_pt1.0 - m.map_pt2.0) / dy;
            (
                (y - m.world_pt1.1) * scale_y + m.map_pt1.0,
                (x - m.world_pt1.0) * scale_x + m.map_pt1.1,
            )
        } else {
            let scale_x = (m.map_pt1.0 - m.map_pt2.0) / dx;
            let scale_y = (m.map_pt1.1 - m.map_pt2.1) / dy;
            (
                (x - m.world_pt1.0) * scale_x + m.map_pt1.0,
                (y - m.world_pt1.1) * scale_y + m.map_pt1.1,
            )
        }
    }

    /// How far, in degrees counter-clockwise, the player arrow turns from the
    /// creature's facing on the north-up map (ADR-0048 amendment 4): `0` for
    /// `NorthAxis` 0, `180` for 1, `90` for 2, `270` for 3 and `0` for any
    /// other value. The picture itself never turns.
    #[must_use]
    pub fn arrow_turn_degrees(&self) -> i32 {
        match self.map.north_axis {
            1 => 180,
            2 => 90,
            3 => 270,
            _ => 0,
        }
    }

    /// The grid cell of a world position, when it is on the map.
    #[must_use]
    pub fn cell(&self, x: f32, y: f32) -> Option<(i32, i32)> {
        let (u, v) = self.to_map(x, y);
        if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
            return None;
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
        Some((
            (u * self.columns() as f32) as i32,
            (v * self.rows() as f32) as i32,
        ))
    }

    /// The explored grid, row by row, 1 for explored: around where the party
    /// has stood (`ground`, cells of [`EXPLORED_CELL_MM`]) and what `RevealMap`
    /// revealed.
    #[must_use]
    pub fn explored(&self, ground: &BTreeSet<(i32, i32)>, revealed: &MapView) -> Vec<u8> {
        let (columns, rows) = (self.columns(), self.rows());
        let size = usize::try_from(columns * rows).unwrap_or(0);
        if revealed.all {
            return vec![1; size];
        }
        let mut grid = vec![0; size];
        let mut whole = false;
        let mut mark = |at: (i32, i32), reach: i32| {
            for row in (at.1 - reach).max(0)..=(at.1 + reach).min(rows - 1) {
                for column in (at.0 - reach).max(0)..=(at.0 + reach).min(columns - 1) {
                    let (a, b) = (column - at.0, row - at.1);
                    // The diamond |a| + |b| <= r around the cell.
                    if a.abs() + b.abs() <= reach
                        && let Ok(i) = usize::try_from(row * columns + column)
                    {
                        grid[i] = 1;
                    }
                }
            }
        };
        #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
        let metres =
            |cell: i32| (i64::from(cell) * EXPLORED_CELL_MM + EXPLORED_CELL_MM / 2) as f32 / 1000.0;
        for (x, y) in ground {
            if let Some(at) = self.cell(metres(*x), metres(*y)) {
                mark(at, WALK_REVEAL_CELLS);
            }
        }
        for reveal in &revealed.reveals {
            #[allow(clippy::cast_precision_loss)]
            let at = self.cell(
                reveal.position.x_mm as f32 / 1000.0,
                reveal.position.y_mm as f32 / 1000.0,
            );
            // Radius -1 reveals every cell, below -1 none, 0 and up a diamond.
            match (at, reveal.radius) {
                (_, -1) => whole = true,
                (Some(at), r) if r >= 0 => mark(at, r),
                _ => {}
            }
        }
        if whole {
            grid.fill(1);
        }
        grid
    }
}

fn map_note(waypoint: &Struct) -> Option<MapNote> {
    let number = |label: &str| waypoint.get(label).and_then(Value::as_integer);
    let float = |label: &str| match waypoint.get(label) {
        Some(Value::Float(v)) => Some(*v),
        _ => None,
    };
    if number("HasMapNote").unwrap_or(0) == 0 {
        return None;
    }
    let note = waypoint.get_locstring("MapNote");
    Some(MapNote {
        tag: waypoint.get_string("Tag").unwrap_or_default().to_owned(),
        strref: note.and_then(|n| n.strref),
        text: note
            .and_then(|n| n.substrings.first())
            .map(|s| s.text.trim().to_owned())
            .filter(|t| !t.is_empty()),
        position: (float("XPosition")?, float("YPosition")?),
        enabled: number("MapNoteEnabled").unwrap_or(0) != 0,
    })
}
/// The marker under the pointer on the map: the index of
/// the point of `points` nearest to `at` within `radius` (compared as squares), all in the same
/// units (the view's pixels, since the map's domain is stretched). The first
/// of two equally near points wins, so the caller lists the party before the
/// notes. `None` when nothing is that close.
#[must_use]
pub fn marker_at(points: &[(f32, f32)], at: (f32, f32), radius: f32) -> Option<usize> {
    let mut best: Option<(usize, f32)> = None;
    for (i, &(x, y)) in points.iter().enumerate() {
        let d = (x - at.0) * (x - at.0) + (y - at.1) * (y - at.1);
        if d <= radius * radius && best.is_none_or(|(_, b)| d < b) {
            best = Some((i, d));
        }
    }
    best.map(|(i, _)| i)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_protocol::{MapRevealView, Position};

    #[test]
    fn the_nearest_marker_within_reach_is_the_one_under_the_pointer() {
        let points = [(10.0, 10.0), (14.0, 10.0), (100.0, 100.0)];
        assert_eq!(marker_at(&points, (11.0, 10.0), 8.0), Some(0));
        assert_eq!(marker_at(&points, (13.0, 10.0), 8.0), Some(1));
        assert_eq!(
            marker_at(&points, (12.0, 10.0), 8.0),
            Some(0),
            "a tie: first"
        );
        assert_eq!(marker_at(&points, (100.0, 90.0), 8.0), None, "out of reach");
        assert_eq!(marker_at(&points, (100.0, 92.0), 8.0), Some(2));
        assert_eq!(marker_at(&[], (0.0, 0.0), 8.0), None);
    }

    fn map(north_axis: i32) -> AreaMap {
        AreaMap {
            map: AreMap {
                res_x: 19,
                north_axis,
                map_zoom: 1,
                map_pt1: (0.25, 0.25),
                map_pt2: (0.75, 0.75),
                world_pt1: (0.0, 40.0),
                world_pt2: (40.0, 0.0),
            },
            name: LocString {
                strref: None,
                substrings: Vec::new(),
            },
            notes: Vec::new(),
            domain: (440, 256),
        }
    }

    #[test]
    fn the_reference_points_land_on_their_map_points() {
        let m = map(0);
        assert_eq!(m.to_map(0.0, 40.0), (0.25, 0.25));
        assert_eq!(m.to_map(40.0, 0.0), (0.75, 0.75));
        assert_eq!(m.to_map(20.0, 20.0), (0.5, 0.5));
    }

    #[test]
    fn north_axes_two_and_three_swap_the_axes() {
        let (u, v) = map(0).to_map(10.0, 20.0);
        assert_eq!((u, v), (0.375, 0.5));
        assert_eq!(map(2).to_map(10.0, 20.0), (v, u));
        assert_eq!(map(3).to_map(10.0, 20.0), (v, u));
        assert_eq!(map(1).to_map(10.0, 20.0), (u, v));
    }

    #[test]
    fn the_arrow_turns_by_the_north_axis_and_the_picture_stays_north_up() {
        let turns: Vec<i32> = (0..4).map(|a| map(a).arrow_turn_degrees()).collect();
        assert_eq!(turns, [0, 180, 90, 270]);
        assert_eq!(map(7).arrow_turn_degrees(), 0);
    }

    #[test]
    fn the_grid_keeps_the_domains_proportions_and_refuses_what_is_off_the_map() {
        let m = map(0);
        assert_eq!((m.columns(), m.rows()), (20, 12));
        assert_eq!(m.cell(20.0, 20.0), Some((10, 6)));
        assert_eq!(m.cell(-100.0, 20.0), None);
        assert_eq!(m.cell(20.0, 200.0), None);
    }

    #[test]
    fn the_kotor_ii_domain_gives_its_own_rows_and_keeps_the_cells_on_the_picture() {
        let mut m = map(0);
        m.domain = (588, 294);
        // The picture is the whole domain: the middle of the area is its middle.
        assert_eq!((m.columns(), m.rows()), (20, 10));
        assert_eq!(m.cell(20.0, 20.0), Some((10, 5)));
        for (res, rows) in [(88, 45), (1, 2), (2, 2), (3, 2), (19, 10)] {
            m.map.res_x = res;
            assert_eq!(m.rows(), rows, "MapResX {res}");
        }
        m.map.res_x = 0;
        assert_eq!((m.columns(), m.rows()), (89, 45));
        // KotOR I's grid does not move.
        let mut k1 = map(0);
        k1.map.res_x = 88;
        assert_eq!(k1.rows(), 52);
    }

    #[test]
    fn standing_somewhere_explores_around_it_and_nothing_else() {
        let m = map(0);
        let cell = i32::try_from(20_000 / EXPLORED_CELL_MM).unwrap();
        let grid = m.explored(&BTreeSet::from([(cell, cell)]), &MapView::default());
        let at = |c: i32, r: i32| grid[usize::try_from(r * m.columns() + c).unwrap()];
        assert_eq!(grid.len(), 240);
        assert_eq!(at(10, 5), 1);
        assert_eq!(at(10, 5 + WALK_REVEAL_CELLS), 1);
        assert_eq!(at(0, 0), 0);
        assert_eq!(at(19, 11), 0);
        assert!(
            m.explored(&BTreeSet::new(), &MapView::default())
                .iter()
                .all(|c| *c == 0)
        );
    }

    #[test]
    fn reveal_map_counts_whole_and_in_part() {
        let m = map(0);
        let all = MapView {
            all: true,
            ..MapView::default()
        };
        assert!(m.explored(&BTreeSet::new(), &all).iter().all(|c| *c == 1));
        let part = MapView {
            reveals: vec![MapRevealView {
                position: Position::new(20_000, 20_000, 0),
                radius: 3,
            }],
            ..MapView::default()
        };
        let grid = m.explored(&BTreeSet::new(), &part);
        assert_eq!(grid[usize::try_from(6 * m.columns() + 13).unwrap()], 1);
        assert_eq!(grid[usize::try_from(6 * m.columns() + 15).unwrap()], 0);
    }

    #[test]
    fn a_walk_reveals_a_diamond_not_a_square() {
        let m = map(0);
        let cell = i32::try_from(20_000 / EXPLORED_CELL_MM).unwrap();
        let grid = m.explored(&BTreeSet::from([(cell, cell)]), &MapView::default());
        let at = |c: i32, r: i32| grid[usize::try_from(r * m.columns() + c).unwrap()];
        // With r = 1: the cell and its four neighbours, not the corners.
        assert_eq!(grid.iter().filter(|c| **c == 1).count(), 5);
        let centre = grid.iter().position(|c| *c == 1).unwrap();
        let (cc, cr) = (
            i32::try_from(centre).unwrap() % m.columns(),
            i32::try_from(centre).unwrap() / m.columns() + 1,
        );
        for (c, r) in [
            (cc, cr),
            (cc + 1, cr),
            (cc - 1, cr),
            (cc, cr + 1),
            (cc, cr - 1),
        ] {
            assert_eq!(at(c, r), 1, "{c},{r}");
        }
        for (c, r) in [
            (cc + 1, cr + 1),
            (cc - 1, cr - 1),
            (cc + 1, cr - 1),
            (cc - 1, cr + 1),
        ] {
            assert_eq!(at(c, r), 0, "{c},{r}");
        }
    }

    #[test]
    fn the_resolution_clamps_to_88_and_reveal_map_below_minus_one_reveals_nothing() {
        let mut m = map(0);
        for res in [0, 89, 512, -3] {
            m.map.res_x = res;
            assert_eq!((m.columns(), m.rows()), (89, 52), "MapResX {res}");
        }
        m.map.res_x = 88;
        assert_eq!((m.columns(), m.rows()), (89, 52));
        m.map.res_x = 19;
        assert_eq!((m.columns(), m.rows()), (20, 12));
        let at = Position::new(20_000, 20_000, 0);
        let reveal = |radius| MapView {
            reveals: vec![MapRevealView {
                position: at,
                radius,
            }],
            ..MapView::default()
        };
        assert!(
            m.explored(&BTreeSet::new(), &reveal(-2))
                .iter()
                .all(|c| *c == 0)
        );
        assert!(
            m.explored(&BTreeSet::new(), &reveal(-9))
                .iter()
                .all(|c| *c == 0)
        );
        assert!(
            m.explored(&BTreeSet::new(), &reveal(-1))
                .iter()
                .all(|c| *c == 1)
        );
        let zero = m.explored(&BTreeSet::new(), &reveal(0));
        assert_eq!(zero.iter().filter(|c| **c == 1).count(), 1);
    }

    #[test]
    fn coinciding_reference_points_and_garbage_are_no_map() {
        assert_eq!(AreaMap::read(b"not a gff", None, (440, 256)), None);
    }
}
