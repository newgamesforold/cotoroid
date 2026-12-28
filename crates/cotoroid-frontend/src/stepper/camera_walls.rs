// SPDX-License-Identifier: GPL-3.0-or-later

//! Whether the player's camera would leave the room. The rooms draw the glass
//! of their windows as they draw their glows, light added to what is behind
//! it, and nothing in a model says which is which. The walkmesh closes a
//! window like the rest of the wall, so a camera that is about to go through
//! that wall has to stop at the glowing surface in its way, and passes through
//! it otherwise. Read only; presentation only.

use cotoroid_protocol::Position;

use super::Stepper;
use crate::dialog_camera::frontend_to_game;

impl Stepper {
    /// Whether a wall or a closed door of the core is between `head`, that of
    /// the leader, and the player's camera at `camera`, in frontend metres (Y
    /// up). Both are taken at the height of `head`: a camera that looks down
    /// from above the top of a wall is outside all the same. `false` without
    /// a sight index.
    #[must_use]
    pub fn camera_leaves_room(&self, head: [f64; 3], camera: [f64; 3]) -> bool {
        let point = |p: [f64; 3]| {
            let mm = |m: f64| (m * 1000.0).round().clamp(-1.0e9, 1.0e9) as i64;
            let [x, y, z] = frontend_to_game(p);
            Position::new(mm(x), mm(y), mm(z))
        };
        let level = [camera[0], head[1], camera[2]];
        self.world.segment_blocked(point(head), point(level)) == Some(true)
    }
}

#[cfg(test)]
mod tests {
    use cotoroid_core::synthetic;

    use super::*;
    use crate::stepper::StepperConfig;

    fn stepper(more: Vec<(String, Vec<u8>)>) -> Stepper {
        let manager = synthetic::manager_with(more).unwrap();
        let loaded = cotoroid_core::load_module(&manager, synthetic::SYNTHETIC_MODULE, 0).unwrap();
        Stepper::with_world(loaded.world, StepperConfig::new(0))
    }

    #[test]
    fn a_camera_behind_a_wall_of_the_core_leaves_the_room() {
        let stepper = stepper(synthetic::undrawn_wall());
        let target = [2.5, 1.2, -1.5];
        assert!(stepper.camera_leaves_room(target, [4.5, 1.8, -1.5]));
        assert!(
            stepper.camera_leaves_room(target, [4.5, 6.0, -1.5]),
            "over the top of the wall as well"
        );
        assert!(
            !stepper.camera_leaves_room(target, [3.2, 1.4, -1.5]),
            "before it"
        );
        let beside = [2.5, 1.2, -3.5];
        assert!(!stepper.camera_leaves_room(beside, [4.5, 1.8, -3.5]));
    }

    #[test]
    fn without_walls_that_block_sight_no_camera_leaves_the_room() {
        let stepper = stepper(Vec::new());
        assert!(!stepper.camera_leaves_room([2.5, 1.2, -1.5], [4.5, 1.8, -1.5]));
        assert!(!stepper.camera_leaves_room([f64::NAN; 3], [f64::INFINITY; 3]));
    }
}
