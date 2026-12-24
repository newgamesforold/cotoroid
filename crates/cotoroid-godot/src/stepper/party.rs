// SPDX-License-Identifier: GPL-3.0-or-later

//! The party in the stepper (ADR-0027): which entity the frontend treats as
//! the leader, and the leader switch. Presentation only: a switch is a
//! `SetLeader` command and the core validates it (a dead creature, a
//! creature outside the party and a conversation are refused there). The
//! camera follows [`Stepper::leader_index`] in the scene script; nothing
//! about it enters the core.

use cotoroid_protocol::{CommandId, CoreCommand, EntityId};

use super::Stepper;

/// Why a leader switch could not be queued.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum LeaderError {
    /// No entity at that index.
    #[error("no entity at that index")]
    UnknownEntity,
    /// The latest snapshot names no party leader.
    #[error("no party leader")]
    NoLeader,
    /// The party is the leader alone: there is nobody to switch to.
    #[error("the party has one member")]
    AlonePartyOfOne,
}

impl Stepper {
    /// Index of the party leader (see [`Stepper::entity_count`]), if the
    /// latest snapshot names one that has an index. A member that joined
    /// after the scene was built has none; the scene then keeps following the
    /// player.
    #[must_use]
    pub fn leader_index(&self) -> Option<usize> {
        let leader = self.current.control.leader?;
        self.slots.iter().position(|id| *id == leader)
    }

    /// The member after the leader in the party's join order (the first
    /// after the last), the target of [`Stepper::cycle_leader`].
    #[must_use]
    pub fn next_leader(&self) -> Option<EntityId> {
        let control = &self.current.control;
        let leader = control.leader?;
        let at = control.party.iter().position(|m| *m == leader)?;
        let next = control.party.get((at + 1) % control.party.len())?;
        (*next != leader).then_some(*next)
    }

    /// Queues `SetLeader` for the entity at `index` (the portrait click).
    ///
    /// # Errors
    ///
    /// [`LeaderError::UnknownEntity`] when there is no entity at `index`.
    pub fn set_leader(&mut self, index: usize) -> Result<CommandId, LeaderError> {
        let actor = *self.slots.get(index).ok_or(LeaderError::UnknownEntity)?;
        Ok(self.queue(CoreCommand::SetLeader { actor }))
    }

    /// Queues `SetLeader` for the next member in join order (the cycling
    /// key).
    ///
    /// # Errors
    ///
    /// [`LeaderError::NoLeader`] without a leader,
    /// [`LeaderError::AlonePartyOfOne`] when nobody else is in the party.
    pub fn cycle_leader(&mut self) -> Result<CommandId, LeaderError> {
        if self.current.control.leader.is_none() {
            return Err(LeaderError::NoLeader);
        }
        let actor = self.next_leader().ok_or(LeaderError::AlonePartyOfOne)?;
        Ok(self.queue(CoreCommand::SetLeader { actor }))
    }

    /// Schedules `SetLeader` for the entity at `index` at core tick `tick`
    /// (verification scripts; same meaning as `cotoroid-cli module run
    /// --set-leader TICK:#INDEX`). Ids continue in call order.
    ///
    /// # Errors
    ///
    /// [`LeaderError::UnknownEntity`] when there is no entity at `index`.
    pub fn schedule_set_leader(
        &mut self,
        tick: u64,
        index: usize,
    ) -> Result<CommandId, LeaderError> {
        let actor = *self.slots.get(index).ok_or(LeaderError::UnknownEntity)?;
        Ok(self.schedule_command(tick, CoreCommand::SetLeader { actor }))
    }
}
