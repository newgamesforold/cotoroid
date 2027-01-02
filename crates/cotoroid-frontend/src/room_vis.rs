// SPDX-License-Identifier: GPL-3.0-or-later

//! Which layout rooms are drawn from each room, from the area's VIS file.
//! Presentation only: `scripts/room_culling.gd`
//! hides the rooms, and the objects in them, that the room the camera is in
//! does not list. Nothing here reaches the core, a snapshot or a save.
//!
//! Matching is by room model name, ASCII case-insensitive, as the layout
//! names them (`specs/formats/lyt-vis.md`). A room always sees itself. A
//! layout room the VIS file has no block for sees every room (it is never
//! the reason something disappears), and a name the layout does not have is
//! counted and skipped.
//!
//! The relation is made symmetric: when room A lists room B, B draws A too.
//! Some VIS files list a pair one way only (the Sandral estate, `danm16`:
//! `m16aa_01a2` lists `m16aa_01c2` but not the reverse), and with the camera
//! in the room that does not list its neighbour, the neighbour's walls and the
//! doors set in them were hidden in play. Whether
//! the original does the same is not known (provisional);
//! drawing a room too many costs little, hiding a wall in view is a fault.

use cotoroid_formats::vis::Vis;

/// The rooms visible from each layout room, by layout index.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RoomVisibility {
    /// `sets[i]`: the layout indices drawn while the camera is in room `i`,
    /// ascending, `i` included.
    pub sets: Vec<Vec<u32>>,
    /// Names under a VIS block that match no layout room.
    pub unknown_names: usize,
    /// Layout rooms with no VIS block (they see every room).
    pub rooms_without_block: usize,
    /// Entries added to make the relation symmetric (B draws A because A
    /// lists B, and B does not list A).
    pub one_way_added: usize,
    /// Entries added for rooms that only rooms without a floor list.
    pub scenery_added: usize,
    /// The rooms the VIS file leaves out altogether, by layout index: no block
    /// of their own, and no block lists them. Such rooms are sets of their own
    /// (the ship's rooms a scene of another area plays in).
    pub apart: Vec<u32>,
}

impl RoomVisibility {
    /// Builds the table for the layout's room models (in layout order).
    /// `has_floor` says of each room whether anyone can stand in it.
    #[must_use]
    pub fn build(room_models: &[String], vis: &Vis, has_floor: &[bool]) -> Self {
        let n = room_models.len();
        let all: Vec<u32> = (0..n).filter_map(|i| u32::try_from(i).ok()).collect();
        let mut out = Self::default();
        let mut has_block = vec![false; n];
        for (i, model) in room_models.iter().enumerate() {
            let Ok(own) = u32::try_from(i) else { break };
            let Some(names) = vis.visible_from(model) else {
                out.rooms_without_block += 1;
                out.sets.push(all.clone());
                continue;
            };
            if let Some(b) = has_block.get_mut(i) {
                *b = true;
            }
            let mut set = vec![own];
            for name in names {
                let mut found = false;
                for (j, other) in room_models.iter().enumerate() {
                    if other.eq_ignore_ascii_case(name) {
                        found = true;
                        if let Ok(j) = u32::try_from(j) {
                            set.push(j);
                        }
                    }
                }
                if !found {
                    out.unknown_names += 1;
                }
            }
            set.sort_unstable();
            set.dedup();
            out.sets.push(set);
        }
        out.apart = all
            .iter()
            .zip(&has_block)
            .filter(|(i, own)| {
                !**own
                    && !out
                        .sets
                        .iter()
                        .zip(&has_block)
                        .any(|(set, block)| *block && set.binary_search(i).is_ok())
            })
            .map(|(i, _)| *i)
            .collect();
        // Symmetric closure: every room a VIS block lists from A draws A as
        // well (a room with no block sees every room only as a fallback, and
        // makes no one draw it).
        let listed = out.sets.clone();
        for (a, set) in listed.iter().enumerate() {
            if !has_block.get(a).copied().unwrap_or(false) {
                continue;
            }
            let Ok(a32) = u32::try_from(a) else { break };
            for &b in set {
                let Some(back) = usize::try_from(b).ok().and_then(|b| out.sets.get_mut(b)) else {
                    continue;
                };
                if let Err(at) = back.binary_search(&a32) {
                    back.insert(at, a32);
                    out.one_way_added += 1;
                }
            }
        }
        out.draw_what_only_scenery_lists(&has_block, has_floor);
        out
    }

    /// A room without a floor that only rooms without a floor list, such as a
    /// building that the sky's room alone names, would never be drawn: nobody
    /// is ever in a room that lists it. It is drawn with the rooms that list it.
    fn draw_what_only_scenery_lists(&mut self, has_block: &[bool], has_floor: &[bool]) {
        let floor = |room: usize| has_floor.get(room).copied().unwrap_or(false);
        if !has_floor.contains(&true) {
            return;
        }
        let listed = self.sets.clone();
        for room in (0..listed.len()).filter(|room| !floor(*room)) {
            let Ok(own) = u32::try_from(room) else { break };
            let by: Vec<u32> = (0u32..)
                .zip(&listed)
                .zip(has_block)
                .filter(|((other, set), block)| {
                    **block && *other != own && set.binary_search(&own).is_ok()
                })
                .map(|((other, _), _)| other)
                .collect();
            if by.is_empty() || by.iter().any(|other| floor(*other as usize)) {
                continue;
            }
            for (set, seen) in self.sets.iter_mut().zip(&listed) {
                if by.iter().any(|other| seen.binary_search(other).is_ok())
                    && let Err(at) = set.binary_search(&own)
                {
                    set.insert(at, own);
                    self.scenery_added += 1;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_room_the_file_leaves_out_is_apart() {
        let t = build(
            &models(&["room_a", "room_b", "ship", "forgotten"]),
            &vis("room_a 2\n  room_b\n  forgotten\nroom_b 1\n  room_a\n"),
        );
        assert_eq!(t.apart, [2]);
        assert_eq!(t.rooms_without_block, 2);
    }

    fn build(models: &[String], vis: &Vis) -> RoomVisibility {
        RoomVisibility::build(models, vis, &vec![true; models.len()])
    }

    #[test]
    fn a_building_that_only_the_sky_lists_is_drawn_with_the_sky() {
        let names = models(&["yard", "hall", "sky", "roof", "cellar"]);
        let lists = vis(
            "yard 2\n  hall\n  sky\nhall 2\n  yard\n  cellar\nsky 2\n  yard\n  roof\nroof 1\n  sky\ncellar 1\n  hall\n",
        );
        let floors = [true, true, false, false, false];
        let t = RoomVisibility::build(&names, &lists, &floors);
        assert_eq!(
            t.sets[0],
            [0, 1, 2, 3],
            "the yard sees the sky, and so the roof"
        );
        assert_eq!(t.sets[1], [0, 1, 4], "the hall does not see the sky");
        assert_eq!(t.sets[2], [0, 2, 3]);
        assert_eq!(
            t.scenery_added, 1,
            "what a room with a floor lists is left alone"
        );
        // Without a walkmesh nothing is known about floors.
        let t = RoomVisibility::build(&names, &lists, &[false; 5]);
        assert_eq!((t.scenery_added, &t.sets[0][..]), (0, &[0, 1, 2][..]));
    }

    fn models(names: &[&str]) -> Vec<String> {
        names.iter().map(|s| (*s).to_owned()).collect()
    }

    fn vis(text: &str) -> Vis {
        Vis::parse(text.as_bytes()).expect("synthetic VIS parses").0
    }

    #[test]
    fn each_room_sees_itself_and_the_rooms_its_block_names() {
        let table = build(
            &models(&["room_a", "room_b", "room_c"]),
            &vis("room_a 1\n  room_b\nroom_b 2\n  room_a\n  room_c\nroom_c 0\n"),
        );
        assert_eq!(table.sets, vec![vec![0, 1], vec![0, 1, 2], vec![1, 2]]);
        assert_eq!(table.unknown_names, 0);
        assert_eq!(table.rooms_without_block, 0);
    }

    #[test]
    fn names_match_without_case_and_unknown_names_are_counted() {
        let table = build(
            &models(&["Room_A", "room_b"]),
            &vis("ROOM_A 2\n  ROOM_B\n  nowhere\nroom_b 1\n  room_a\n"),
        );
        assert_eq!(table.sets, vec![vec![0, 1], vec![0, 1]]);
        assert_eq!(table.unknown_names, 1);
    }

    #[test]
    fn a_room_listed_one_way_draws_the_room_that_lists_it_pt67_1() {
        // The Sandral estate shape: the hall lists the front room, the front
        // room does not list the hall, whose wall holds the doors seen from it.
        let table = build(
            &models(&["front", "hall", "far"]),
            &vis("front 1
  far
hall 1
  front
far 1
  front
"),
        );
        assert_eq!(table.sets, vec![vec![0, 1, 2], vec![0, 1], vec![0, 2]]);
        assert_eq!(table.one_way_added, 1);
    }

    #[test]
    fn a_room_without_a_block_sees_every_room() {
        let table = build(&models(&["room_a", "room_b", "room_c"]), &vis("room_a 0\n"));
        assert_eq!(table.sets[0], vec![0]);
        assert_eq!(table.sets[1], vec![0, 1, 2]);
        assert_eq!(table.sets[2], vec![0, 1, 2]);
        assert_eq!(table.rooms_without_block, 2);
    }

    #[test]
    fn a_model_placed_twice_is_visible_at_both_places() {
        let table = build(
            &models(&["hall", "door", "door"]),
            &vis("hall 1\n  door\ndoor 1\n  hall\n"),
        );
        assert_eq!(table.sets[0], vec![0, 1, 2]);
        assert_eq!(table.sets[1], vec![0, 1]);
        assert_eq!(table.sets[2], vec![0, 2]);
    }
}
