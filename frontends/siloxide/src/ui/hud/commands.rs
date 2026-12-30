// SPDX-License-Identifier: GPL-3.0-or-later
//! What the player asks for in a fight, and what is said if the core refuses it (`combat_commands.gd`,
//! `actions_panel.gd`).

use cotoroid_frontend::stepper::{ActionUiError, Stepper};
use cotoroid_protocol::{AttackMode, CommandId, CommandOutcome, ItemId, QueueMode};

/// A command is watched for this many frames.
const PATIENCE: u32 = 180;

/// Something that waits until the player has shown on whom.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Armed {
    pub what: Use,
    /// How it is called in "Click a target for …".
    pub label: String,
    /// It is put into the queue, whether or not Shift is held.
    pub is_order: bool,
}

/// What can be done to someone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Use {
    Attack,
    Mode(AttackMode),
    Power(i32),
    /// A skill that is used on something.
    Skill(i32),
    /// Something thrown or hostile, and the power that is in it.
    Throw(ItemId, i32),
    /// Something that is given to a member of the party.
    Give(ItemId),
}

impl Use {
    /// It goes to a place on the floor, and never to someone.
    #[must_use]
    pub fn takes_floor(self) -> bool {
        matches!(self, Self::Throw(..))
    }

    /// The power whose reach is shown while one aims.
    #[must_use]
    pub fn power(self) -> Option<i32> {
        match self {
            Self::Power(power) | Self::Throw(_, power) => Some(power),
            _ => None,
        }
    }

    /// Hand it to the core.
    pub fn send(
        self,
        stepper: &mut Stepper,
        target: Option<usize>,
        queue: QueueMode,
    ) -> Result<CommandId, ActionUiError> {
        let someone = target.ok_or(ActionUiError::UnknownEntity);
        match self {
            Self::Attack => stepper.attack_queued(someone?, queue),
            Self::Mode(mode) => stepper.mode_attack_queued(mode, someone?, queue),
            Self::Power(power) => stepper.cast_power_queued(power, target, queue),
            Self::Skill(skill) => stepper.use_skill(skill, Some(someone?)),
            Self::Throw(item, _) => stepper.use_item_queued(item, Some(someone?), queue),
            Self::Give(item) => stepper.use_item_queued(item, target, queue),
        }
    }
}

/// Commands that the core has not answered yet.
#[derive(Debug, Default)]
pub struct Watched(Vec<(CommandId, u32, Kind)>);

/// Which words a refusal gets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Fight,
    /// A trap or a lock.
    Lock,
}

impl Watched {
    pub fn add(&mut self, id: CommandId, kind: Kind) {
        self.0.push((id, 0, kind));
    }

    /// What is to be said about those that were refused.
    pub fn update(&mut self, stepper: &Stepper) -> Vec<String> {
        let mut words = Vec::new();
        self.0.retain_mut(|(id, frames, kind)| {
            *frames += 1;
            match stepper.result(*id) {
                Some((_, CommandOutcome::Rejected(_))) => {
                    let reason = stepper.command_reject_reason(*id);
                    let text = match kind {
                        Kind::Fight => refusal(&reason).unwrap_or_default(),
                        Kind::Lock => lock_refusal(&reason),
                    };
                    words.extend((!text.is_empty()).then(|| text.to_owned()));
                    false
                }
                Some(_) => false,
                None => *frames <= PATIENCE,
            }
        });
        words
    }
}

const REFUSALS: [(&str, &str); 16] = [
    ("NotOnFloor", "Can't throw there"),
    ("ItemThisRound", "One item each round"),
    ("NotFree", "That item cannot be used on the spot"),
    ("OrdersFull", "Four orders are queued already"),
    ("NotPossessed", "No such item left"),
    ("NotUsable", "That item cannot be used"),
    (
        "DroidOnly",
        "Only a droid can use that; switch to the droid",
    ),
    ("NotForDroids", "A droid cannot use that"),
    ("SelfOnly", "That can only be used on yourself"),
    ("Dead", "Cannot do that now"),
    ("NotHostile", "Not an enemy"),
    ("ModeUnavailable", "Not with this weapon"),
    ("NotEnoughForcePoints", "Not enough Force points"),
    ("ForbiddenEquipment", "Can't be used in armour"),
    ("MissingEquipment", "Needs a lightsaber"),
    ("DroidsOnly", "That power works on droids only"),
];
const LOCK_REFUSALS: [(&str, &str); 9] = [
    ("NotATrap", "There is no trap there"),
    ("NotDetected", "That trap has not been found yet"),
    ("NotDisarmable", "That trap cannot be disarmed"),
    ("NotRecoverable", "That trap has nothing to recover"),
    ("Untrained", "You are not trained for that"),
    ("AlreadyMined", "There is already a mine on it"),
    ("WrongItem", "You no longer have that mine"),
    ("NotLocked", "It is no longer locked"),
    ("KeyRequired", "Only its key opens that lock"),
];

/// Why the core refused something in a fight, in words. Some reasons are for programmers only.
#[must_use]
pub fn refusal(reason: &str) -> Option<&'static str> {
    if reason.contains("NotOnDroids") {
        return Some("That power does not work on droids");
    }
    let known = REFUSALS.iter().find(|(name, _)| reason.contains(name));
    known.map(|(_, text)| *text)
}

/// Why it refused something with a trap or a lock.
#[must_use]
pub fn lock_refusal(reason: &str) -> &'static str {
    let known = LOCK_REFUSALS.iter().find(|(name, _)| reason.contains(name));
    known.map_or("Cannot do that now", |(_, text)| text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refusals_are_said_in_words() {
        assert_eq!(refusal("DroidOnly"), Some(REFUSALS[6].1));
        assert_eq!(refusal("DroidsOnly"), Some(REFUSALS[15].1));
        assert_eq!(refusal("SomethingElse"), None);
        assert_eq!(lock_refusal("Lock(KeyRequired)"), LOCK_REFUSALS[8].1);
        assert_eq!(lock_refusal("SomethingElse"), "Cannot do that now");
    }
}
