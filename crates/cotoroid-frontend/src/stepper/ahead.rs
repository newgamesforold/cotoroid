// SPDX-License-Identifier: GPL-3.0-or-later

//! Voices worth listening to before they are heard, so that lips know their line from its first sound (ADR-0071
//! amendment 1).
//!
//! The lines that may follow in the running conversation come first, then those with which people nearby may begin one.
//! A frontend asks for the next whenever it has nothing else to listen to, so one voice at a time is worked on.

use std::collections::{BTreeSet, VecDeque};

use cotoroid_core::TICK_RATE_HZ;
use cotoroid_core::dialogue::ahead::LineAhead;
use cotoroid_protocol::{DialogueNodeId, EntityId};

use super::Stepper;

/// How often people are looked at again, in ticks: whoever the player walks up to comes first, and others appear.
const REST: u64 = 2 * TICK_RATE_HZ as u64;

/// What was asked for already. It belongs to one module: start anew in the next.
#[derive(Debug, Default)]
pub struct VoicesAhead {
    asked: BTreeSet<(String, EntityId)>,
    /// The lines that may follow in the conversation, and those that may begin one.
    next: VecDeque<LineAhead>,
    openings: VecDeque<LineAhead>,
    node: Option<DialogueNodeId>,
    rests_until: u64,
}

impl VoicesAhead {
    /// The next voice to listen to, which is not named again. `None` when there is none for now.
    pub fn next(&mut self, stepper: &Stepper) -> Option<LineAhead> {
        self.choose(
            stepper.dialogue().map(|talk| talk.node),
            stepper.tick().0,
            || stepper.world.lines_after_this(),
            || stepper.world.opening_lines(),
        )
    }

    /// Name a voice again, when people are looked at the next time: who says it is not there yet.
    pub fn later(&mut self, line: LineAhead) {
        self.asked.remove(&(line.voice, line.speaker));
    }

    fn choose(
        &mut self,
        node: Option<DialogueNodeId>,
        tick: u64,
        after_this: impl FnOnce() -> Vec<LineAhead>,
        openings: impl FnOnce() -> Vec<LineAhead>,
    ) -> Option<LineAhead> {
        if node != self.node {
            self.node = node;
            self.next = after_this().into();
        }
        if tick >= self.rests_until {
            self.rests_until = tick + REST;
            self.openings = openings().into();
        }
        while let Some(line) = self.next.pop_front().or_else(|| self.openings.pop_front()) {
            if self.asked.insert((line.voice.clone(), line.speaker)) {
                return Some(line);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_protocol::DialogueText;

    fn lines(names: &[&str]) -> Vec<LineAhead> {
        let line = |name: &&str| LineAhead {
            voice: (*name).to_owned(),
            text: DialogueText::default(),
            speaker: EntityId::new(1, 0),
        };
        names.iter().map(line).collect()
    }

    #[test]
    fn whoever_is_near_now_comes_first_and_a_conversation_before_all() {
        let mut own = VoicesAhead::default();
        let mut next = |node: Option<u64>, tick, after: &[&str], near: &[&str]| {
            let node = node.map(DialogueNodeId);
            let line = own.choose(node, tick, || lines(after), || lines(near));
            line.map(|line| line.voice)
        };
        let at_first = ["a", "b", "c", "d"];
        assert_eq!(next(None, 0, &[], &at_first).as_deref(), Some("a"));
        // The player walks to the other end, which is seen after a while.
        let later = ["d", "c", "b", "a"];
        assert_eq!(next(None, 1, &[], &later).as_deref(), Some("b"));
        assert_eq!(next(None, REST, &[], &later).as_deref(), Some("d"));
        assert_eq!(next(Some(1), REST, &["x"], &later).as_deref(), Some("x"));
        assert_eq!(next(Some(1), REST, &["x"], &later).as_deref(), Some("c"));
        assert_eq!(next(Some(1), REST, &[], &later), None, "each only once");
        assert_eq!(next(None, 2 * REST, &[], &["a", "e"]).as_deref(), Some("e"));
    }

    #[test]
    fn a_voice_put_off_is_named_again_after_a_while() {
        let mut own = VoicesAhead::default();
        let next = |own: &mut VoicesAhead, tick| own.choose(None, tick, Vec::new, || lines(&["a"]));
        let line = next(&mut own, 0).expect("a line");
        own.later(line.clone());
        assert_eq!(next(&mut own, 1), None);
        assert_eq!(next(&mut own, REST), Some(line));
        assert_eq!(next(&mut own, 2 * REST), None);
    }
}
