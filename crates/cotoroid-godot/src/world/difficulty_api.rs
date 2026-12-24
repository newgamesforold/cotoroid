// SPDX-License-Identifier: GPL-3.0-or-later

//! The game difficulty calls of `CotoroidWorld`. A secondary
//! `#[godot_api]` block; glue only. The Settings screen is GDScript.

use godot::prelude::*;

use super::{CotoroidWorld, saturating_i64};
use cotoroid_protocol::Difficulty;

#[godot_api(secondary)]
impl CotoroidWorld {
    /// Queues `SetDifficulty` with `name` (`easy`, `normal` or `difficult`, any
    /// case). Returns the command's id, or -1 when no module is loaded or the
    /// name is none of the three. The core accepts it at any time.
    #[func]
    fn set_difficulty(&mut self, name: GString) -> i64 {
        let Some(difficulty) = Difficulty::from_name(&name.to_string()) else {
            return -1;
        };
        self.stepper
            .as_mut()
            .map_or(-1, |s| saturating_i64(s.set_difficulty(difficulty).0))
    }

    /// The difficulty in the latest snapshot: `easy`, `normal` or `difficult`
    /// (`normal` when no module is loaded).
    #[func]
    fn difficulty(&self) -> GString {
        let difficulty = self
            .stepper
            .as_ref()
            .map_or(Difficulty::Normal, crate::stepper::Stepper::difficulty);
        GString::from(difficulty.name())
    }
}
