// SPDX-License-Identifier: GPL-3.0-or-later

//! What KotOR II's engine keeps about the player's alignment for the scripts
//! (ADR-0027 amendment 45, `GameTraits::alignment_story`): three global
//! numbers, and a script that runs once the player has seen the notice of a
//! shift. No script writes the numbers; many conversations read them, and the
//! notice's script starts the part of the story that brings a companion
//! aboard.

use crate::alignment::Shift;
use crate::script::EventData;
use crate::world::World;
use cotoroid_protocol::{EntityId, PlayContext, ScriptObject, ScriptSource};

/// `now + by`, held at what a global number can hold: the totals of the
/// original saves grow with every shift and stay at 127 for good.
fn added(now: i8, by: i32) -> i8 {
    let sum = i32::from(now).saturating_add(by.saturating_abs());
    i8::try_from(sum).unwrap_or(i8::MAX)
}

impl World {
    /// A script shifted the alignment of `creature` to `to`. Only the main
    /// character's shifts count. The totals take the shift as it was asked
    /// for, though the alignment may be at its end already.
    pub(crate) fn alignment_story_shifted(
        &mut self,
        creature: EntityId,
        direction: Shift,
        amount: i32,
        to: i32,
    ) {
        let Some(story) = self.game.traits().alignment_story else {
            return;
        };
        if self.player() != Some(creature) || direction == Shift::None || amount == 0 {
            return;
        }
        let Some(state) = self.script.as_deref_mut() else {
            return;
        };
        let numbers = &mut state.globals.numbers;
        if let Some(value) = numbers.get_mut(story.value) {
            *value = i8::try_from(to).unwrap_or(i8::MAX);
        }
        let total = match direction {
            Shift::Light => Some(story.light_total),
            Shift::Dark => Some(story.dark_total),
            Shift::Neutral | Shift::None => None,
        };
        if let Some(total) = total.and_then(|name| numbers.get_mut(name)) {
            *total = added(*total, amount);
        }
        self.party.alignment_notice = true;
    }

    /// A new game starts with the main character's alignment in the global.
    pub(crate) fn alignment_story_begins(&mut self) {
        let Some(story) = self.game.traits().alignment_story else {
            return;
        };
        let now = self
            .player()
            .and_then(|p| self.sheet(p))
            .map_or(50, |s| s.good_evil);
        if let Some(value) = self
            .script
            .as_deref_mut()
            .and_then(|s| s.globals.numbers.get_mut(story.value))
        {
            *value = i8::try_from(now).unwrap_or(i8::MAX);
        }
    }

    /// Runs the notice's script on the first tick of free play after a shift:
    /// the original runs it when the player closes the notice, which comes up
    /// after the conversation.
    pub(crate) fn alignment_notice_phase(&mut self) {
        if !self.party.alignment_notice || self.control.context() != PlayContext::World {
            return;
        }
        self.party.alignment_notice = false;
        let Some(story) = self.game.traits().alignment_story else {
            return;
        };
        let Some(program) = self
            .script
            .as_deref()
            .and_then(|s| s.engine.program(story.notice_script).cloned())
        else {
            return;
        };
        let owner = self
            .control
            .leader()
            .map_or(ScriptObject::Module, ScriptObject::Entity);
        let _ = self.run_program(
            &program,
            None,
            owner,
            ScriptSource::Assign,
            EventData::default(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::added;

    #[test]
    fn a_total_grows_by_the_shift_and_stays_at_its_end() {
        assert_eq!(added(88, 10), 98);
        assert_eq!(added(88, -10), 98, "the magnitude");
        assert_eq!(added(126, 8), 127);
        assert_eq!(added(127, i32::MIN), 127);
    }
}
