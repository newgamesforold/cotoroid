// SPDX-License-Identifier: GPL-3.0-or-later

//! The loops scripts leave running (ADR-0021's counterpart for our own saves:
//! ADR-0055 amendment 10, `specs/presentation.md` section 9c).
//!
//! A script gives a creature a looping clip with no end (`PlayAnimation` with a
//! duration of -1) or for a time, often an hour: a dancer dances, a sleeper
//! sleeps, someone lies hurt. The cue is one event, and a frontend plays it until
//! it runs out or something replaces it. A
//! frontend that starts from a save, or shows an area again that the party
//! left, never sees that event: everyone in such a loop stood up.
//!
//! The core therefore keeps the loop on the entity, by the rules a frontend
//! ends it with, and [`World::open_loop_cues`] gives the cues again:
//!
//! * a newer cue replaces it, death and destruction end it;
//! * it is over once the entity stands elsewhere than where it began
//!   ([`OpenLoop::at`]): walking ends it, and the record is dropped then or, for
//!   one that left the area, never shown;
//! * a new line and the end of a conversation end the loops of those who have
//!   spoken, listened or been given a clip by a line of it (ADR-0018 amendment
//!   49), but one with a time runs its time (amendment 34) and a creature shown
//!   lying stays down;
//! * a staged actor's clips are the scene's own, before and after;
//! * a `ClearAllActions` that stops a steer, an approach, an attack or a cast
//!   ends one with no time (ADR-0012); one that finds nothing to stop does not.
//!
//! The pose of a state effect is not kept here: it follows from the effect
//! (`effects::pose`). Only cues change, never an outcome.

use std::collections::BTreeSet;

use cotoroid_protocol::{
    AttackEndReason, CancelCause, CastFailure, CoreEvent, EntityId, EntityKind, InteractionFailure,
    Position, SteerStopReason, Tick,
};
use serde::{Deserialize, Serialize};

use crate::rise::rise_of;
use crate::world::World;

/// The placeable clips a model rests in once a script has looped them, whatever
/// the length the script gave (ADR-0012: the kolto pods' levels).
const MODEL_LOOPS: &str = "animloop";

/// A looping clip as a script started it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenLoop {
    /// The clip.
    pub clip: String,
    /// Its speed in thousandths.
    pub speed_milli: u32,
    /// Where the entity stood when it began.
    pub at: Position,
    /// When it runs out (`None`: with nothing but its end by the rules above).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<Tick>,
}

/// The entity a `ClearAllActions` stopped something of, if `event` says so.
fn cleared(event: &CoreEvent) -> Option<EntityId> {
    match event {
        CoreEvent::SteerStopped {
            actor,
            reason: SteerStopReason::ClearAllActions,
            ..
        }
        | CoreEvent::InteractionFailed {
            actor,
            reason: InteractionFailure::Cancelled(CancelCause::ClearAllActions),
            ..
        }
        | CoreEvent::AttackEnded {
            actor,
            reason: AttackEndReason::Cancelled(CancelCause::ClearAllActions),
            ..
        } => Some(*actor),
        CoreEvent::CastFailed {
            caster,
            reason: CastFailure::Cancelled(CancelCause::ClearAllActions),
            ..
        }
        | CoreEvent::CastCut {
            caster,
            reason: CastFailure::Cancelled(CancelCause::ClearAllActions),
            ..
        } => Some(*caster),
        _ => None,
    }
}

impl World {
    /// The last look at a step's cues (after `rise_phase`, which may hold one
    /// back): keeps the open loops they start and forgets those they end.
    pub(crate) fn open_loops_phase(&mut self) {
        let events = std::mem::take(&mut self.out);
        // A line's own clips come right after it, before anything a script does.
        let mut line_clips = false;
        for event in &events {
            line_clips = match event {
                CoreEvent::DialogueNodeEntered { .. } => true,
                CoreEvent::DialogueCamera { .. } | CoreEvent::AnimationStarted { .. } => line_clips,
                _ => false,
            };
            match event {
                CoreEvent::AnimationStarted {
                    tick,
                    entity,
                    animation,
                    looping,
                    speed_milli,
                    ticks,
                } => {
                    if line_clips {
                        self.line_cast.insert(*entity);
                    }
                    let until = ticks.map(|t| Tick(tick.0.saturating_add(t)));
                    self.note_cue(*entity, animation, *looping, *speed_milli, until);
                }
                CoreEvent::Died { entity, .. } => self.end_loop(*entity),
                CoreEvent::DialogueNodeEntered {
                    speaker, listener, ..
                } => {
                    self.line_cast.extend(speaker.iter().chain(listener));
                    self.end_loops_of_the_cast();
                }
                CoreEvent::DialogueEnded { .. } => {
                    self.end_loops_of_the_cast();
                    self.line_cast.clear();
                }
                _ => {
                    if let Some(id) = cleared(event) {
                        self.end_untimed_loop(id);
                    }
                }
            }
        }
        self.out = events;
        for id in self.staged_actors() {
            self.end_loop(id);
        }
    }

    fn note_cue(
        &mut self,
        id: EntityId,
        clip: &str,
        looping: bool,
        speed_milli: u32,
        until: Option<Tick>,
    ) {
        if self.is_staged_actor(id) {
            return;
        }
        let held = self.held_pose(id) == Some(clip);
        let Some(e) = self.entities.get_mut(&id) else {
            return;
        };
        let (kept, until) = match e.kind {
            EntityKind::Creature | EntityKind::Player => (!held, until),
            EntityKind::Placeable if clip.starts_with(MODEL_LOOPS) => (true, None),
            EntityKind::Placeable => (true, until),
            _ => (false, None),
        };
        e.open_loop = (looping && kept).then(|| {
            Box::new(OpenLoop {
                clip: clip.to_owned(),
                speed_milli,
                at: e.position,
                until,
            })
        });
    }

    fn end_loop(&mut self, id: EntityId) {
        if let Some(e) = self.entities.get_mut(&id) {
            e.open_loop = None;
        }
    }

    fn end_untimed_loop(&mut self, id: EntityId) {
        if let Some(e) = self.entities.get_mut(&id)
            && e.open_loop.as_ref().is_some_and(|l| l.until.is_none())
        {
            e.open_loop = None;
        }
    }

    fn end_loops_of_the_cast(&mut self) {
        let cast: BTreeSet<EntityId> = std::mem::take(&mut self.line_cast);
        for id in &cast {
            let lies = self.rise_state().is_lying(*id)
                && self
                    .entities
                    .get(id)
                    .and_then(|e| e.open_loop.as_ref())
                    .is_some_and(|l| rise_of(&l.clip).is_some());
            if !lies {
                self.end_untimed_loop(*id);
            }
        }
        self.line_cast = cast;
    }

    /// Leaves `id` in a loop, as a script's cue does (tests only).
    #[doc(hidden)]
    pub fn test_start_loop(&mut self, id: EntityId, clip: &str, ticks: Option<u64>) {
        let until = ticks.map(|t| Tick(self.tick().0.saturating_add(t)));
        self.note_cue(id, clip, true, 1000, until);
    }

    /// The cues of the loops scripts left running on the entities of this
    /// module, in entity order, for a frontend that did not see them start: one
    /// that begins from a save, or shows the area again.
    #[must_use]
    pub fn open_loop_cues(&self) -> Vec<CoreEvent> {
        self.entities
            .iter()
            .filter_map(|(id, e)| {
                let l = e.open_loop.as_ref()?;
                let left = l.until.map(|u| u.0.saturating_sub(self.tick().0));
                (l.at == e.position && left != Some(0) && !self.is_dead(*id)).then(|| {
                    CoreEvent::AnimationStarted {
                        tick: self.tick(),
                        entity: *id,
                        animation: l.clip.clone(),
                        looping: true,
                        speed_milli: l.speed_milli,
                        ticks: left,
                    }
                })
            })
            .collect()
    }
}
