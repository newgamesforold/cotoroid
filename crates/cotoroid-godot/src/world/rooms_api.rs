// SPDX-License-Identifier: GPL-3.0-or-later

//! The calls of `CotoroidWorld` behind room culling:
//! the rooms visible from each room, from the area's VIS file, and the room
//! an entity stands in. A secondary `#[godot_api]` block; glue only.
//! `scripts/room_culling.gd` decides what is hidden. Presentation only.

use godot::prelude::*;

use super::CotoroidWorld;
use crate::room_vis::RoomVisibility;
use cotoroid_formats::vis::Vis;
use cotoroid_resources::ResourceType;

#[godot_api(secondary)]
impl CotoroidWorld {
    /// The rooms visible from each layout room. `ok` is true when the area
    /// has a VIS file that parses; then `sets` is an Array of
    /// PackedInt32Array, one per layout room in layout order (the layout
    /// indices drawn while the camera is in that room, itself included), and
    /// `unknown_names` and `rooms_without_block` count what did not match;
    /// `one_way_added` the entries added to make the table symmetric; `apart`
    /// holds the rooms the file leaves out altogether.
    /// Otherwise `ok` is false and `reason` says why: `no_world`,
    /// `no_resources`, `no_vis` (the area has none) or `bad_vis` (it does not
    /// parse; `error` holds the message). Without it nothing is culled.
    #[func]
    fn room_visibility(&self) -> VarDictionary {
        let mut out = VarDictionary::new();
        out.set("ok", false);
        let Some((area, models)) = self.view().map(|v| {
            (
                v.area.clone(),
                v.rooms.iter().map(|r| r.model.clone()).collect::<Vec<_>>(),
            )
        }) else {
            out.set("reason", "no_world");
            return out;
        };
        let Some(resources) = self.audio_resources.as_ref() else {
            out.set("reason", "no_resources");
            return out;
        };
        let Some(bytes) = resources.read(&area, ResourceType::Vis).ok().flatten() else {
            out.set("reason", "no_vis");
            return out;
        };
        let vis = match Vis::parse(&bytes) {
            Ok((vis, _notes)) => vis,
            Err(e) => {
                out.set("reason", "bad_vis");
                out.set("error", e.to_string());
                return out;
            }
        };
        let floors = self
            .stepper
            .as_ref()
            .map(|stepper| stepper.rooms_with_floor(models.len()))
            .unwrap_or_default();
        let table = RoomVisibility::build(&models, &vis, &floors);
        let mut sets = VarArray::new();
        for set in &table.sets {
            let packed: PackedInt32Array =
                set.iter().filter_map(|&r| i32::try_from(r).ok()).collect();
            sets.push(&packed.to_variant());
        }
        out.set("ok", true);
        out.set("sets", &sets);
        out.set(
            "unknown_names",
            i64::try_from(table.unknown_names).unwrap_or(i64::MAX),
        );
        out.set(
            "rooms_without_block",
            i64::try_from(table.rooms_without_block).unwrap_or(i64::MAX),
        );
        out.set(
            "one_way_added",
            i64::try_from(table.one_way_added).unwrap_or(i64::MAX),
        );
        let apart: PackedInt32Array = table
            .apart
            .iter()
            .filter_map(|&r| i32::try_from(r).ok())
            .collect();
        out.set("apart", &apart);
        out
    }

    /// The layout room whose walkmesh holds the face under entity `i`, or -1
    /// (no world, no such entity, or not over a walkable face).
    #[func]
    fn entity_room(&self, i: i64) -> i64 {
        let (Ok(index), Some(stepper)) = (usize::try_from(i), self.stepper.as_ref()) else {
            return -1;
        };
        stepper.footstep_room(index).map_or(-1, i64::from)
    }
}
