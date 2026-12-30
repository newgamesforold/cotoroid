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

/// How long to wait before people are looked at again once every line is known, in ticks.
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
        let node = stepper.dialogue().map(|talk| talk.node);
        let tick = stepper.tick().0;
        if node != self.node {
            self.node = node;
            self.next = stepper.world.lines_after_this().into();
        }
        if self.openings.is_empty() && tick >= self.rests_until {
            self.rests_until = tick + REST;
            self.openings = stepper.world.opening_lines().into();
        }
        while let Some(line) = self.next.pop_front().or_else(|| self.openings.pop_front()) {
            if self.asked.insert((line.voice.clone(), line.speaker)) {
                return Some(line);
            }
        }
        None
    }
}
