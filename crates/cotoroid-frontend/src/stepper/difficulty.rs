// SPDX-License-Identifier: GPL-3.0-or-later

//! The game difficulty in the stepper. Engine-free; the setting is
//! the core's: [`CoreCommand::SetDifficulty`] sets it and the snapshot reports
//! it. Nothing here scales damage.

use cotoroid_protocol::{CommandId, CoreCommand, Difficulty};

use super::Stepper;

impl Stepper {
    /// Queues `SetDifficulty`. The core accepts it at any time; it takes
    /// effect for damage applied after the step that carries it.
    pub fn set_difficulty(&mut self, difficulty: Difficulty) -> CommandId {
        self.queue(CoreCommand::SetDifficulty { difficulty })
    }

    /// The difficulty in the latest snapshot.
    #[must_use]
    pub fn difficulty(&self) -> Difficulty {
        self.snapshot().difficulty
    }
}
