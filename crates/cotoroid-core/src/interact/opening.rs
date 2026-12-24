// SPDX-License-Identifier: GPL-3.0-or-later

//! The opening stage of a placeable use (ADR-0020 amendment 8,
//! `specs/interaction.md`): a container whose model has an opening clip is
//! asked to open first, and the use (the contents, `OnOpen`, `OnUsed`) takes
//! effect when the clip's length has passed. Cancelling the use while the
//! stage is held closes the placeable again. The length is the model's own,
//! read headlessly at load: no frontend playback decides it.

use cotoroid_protocol::{DefaultAction, EntityId, EntityKind};

use super::InteractAction;
use crate::script::animation::scaled_ticks;
use crate::world::World;

/// The clip a placeable plays while it opens.
const OPENING_CLIP: &str = "close2open";

/// What a step of an interaction does about the opening stage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum OpeningStage {
    /// The stage is under way: the use waits.
    Hold,
    /// Go on to the use; `true` when a stage just ended, so the placeable is
    /// already open by this use's own request.
    Proceed(bool),
}

impl World {
    /// The ticks the opening of the closed container `target` takes, when a
    /// staged use applies: a useable, unlocked placeable with an inventory,
    /// not open, whose model has a positive-length opening clip.
    fn opening_ticks(&self, target: EntityId) -> Option<u64> {
        let e = self.entities.get(&target)?;
        let i = e.interact.as_deref()?;
        if e.kind != EntityKind::Placeable
            || !i.has_inventory
            || i.open
            || i.is_static
            || self.is_locked(target)
        {
            return None;
        }
        let ticks = self
            .script
            .as_deref()
            .and_then(|s| s.animations.get(&target))
            .and_then(|m| m.length(OPENING_CLIP))
            .map(|l| scaled_ticks(l, 1000))?;
        (ticks > 0).then_some(ticks)
    }

    /// One step of the staged use of `target` by `actor`, when in range:
    /// the first stage asks the placeable to open and starts the wait; the
    /// continuation after it ends the stage and lets the use act.
    pub(super) fn opening_stage(
        &mut self,
        actor: EntityId,
        target: EntityId,
        act: DefaultAction,
        a: &mut InteractAction,
    ) -> OpeningStage {
        let now = self.now();
        if let Some(until) = a.opening_until {
            if now < until {
                return OpeningStage::Hold;
            }
            a.opening_until = None;
            return OpeningStage::Proceed(true);
        }
        if act == DefaultAction::OpenContainer
            && actor != target
            && let Some(ticks) = self.opening_ticks(target)
        {
            self.set_open(target, actor, true);
            a.opening_until = Some(now.saturating_add(ticks));
            return OpeningStage::Hold;
        }
        OpeningStage::Proceed(false)
    }

    /// A use cancelled while its opening stage is held: the stage ends and
    /// the placeable, if open, is asked to close (no `OnClosed`).
    pub(super) fn cancel_opening_stage(&mut self, actor: EntityId, target: EntityId) {
        let open = self
            .entities
            .get(&target)
            .and_then(|e| e.interact.as_deref())
            .is_some_and(|i| i.open);
        if open {
            self.set_open(target, actor, false);
        }
    }
}
