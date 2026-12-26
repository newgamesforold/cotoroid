// SPDX-License-Identifier: GPL-3.0-or-later
//! What the player is told when a trap is found, and when something is done with one.

use cotoroid_frontend::stepper::Stepper;
use cotoroid_protocol::{CoreEvent, EntityId, EntityKind, SkillEffect, UnlockMethod};

use crate::ui::hud::name_at;

/// The row of Demolitions in `skills.2da`.
const DEMOLITIONS: i32 = 1;

/// The line for something that happened, if it needs one. `names` has the traps that the party knew of before and knows of now.
#[must_use]
pub fn line(event: &CoreEvent, stepper: &Stepper, names: &[(EntityId, String)]) -> Option<String> {
    let known = |id: &EntityId| {
        names
            .iter()
            .find(|(trap, _)| trap == id)
            .map(|(_, name)| name.to_lowercase())
    };
    let named = |id| known(id).unwrap_or_else(|| "mine".to_owned());
    match event {
        CoreEvent::TrapDetected { trap, detector, .. } => {
            let index = stepper.index_of(*detector);
            let name = index.and_then(|index| name_at(stepper, index));
            let who = name.unwrap_or_else(|| "Someone".to_owned());
            Some(format!("{who} found a {}.", named(trap)))
        }
        CoreEvent::SkillUsed {
            skill,
            target,
            effect,
            ..
        } => match effect {
            SkillEffect::TrapDisarmed => Some(format!("The {} is disarmed.", named(target))),
            SkillEffect::TrapRecovered => {
                Some(format!("The {} is disarmed and recovered.", named(target)))
            }
            SkillEffect::MineAttached => Some("The mine goes off in three seconds.".to_owned()),
            SkillEffect::TrapSetOff => Some(format!("The {} went off.", named(target))),
            SkillEffect::Failed => {
                if let Some(name) = known(target) {
                    return Some(format!("Could not disarm the {name}."));
                }
                let kind = stepper
                    .index_of(*target)
                    .and_then(|index| stepper.entity_kind(index));
                let is_lock = matches!(kind, Some(EntityKind::Door | EntityKind::Placeable));
                (*skill == DEMOLITIONS && is_lock)
                    .then(|| "The mine could not be attached.".to_owned())
            }
            _ => None,
        },
        CoreEvent::UnlockAttempted {
            method: UnlockMethod::Mine { strength },
            roll,
            bonus,
            dc,
            success,
            ..
        } => Some(if *success {
            "The lock is blasted open.".to_owned()
        } else {
            let blast = i64::from(roll.unwrap_or_default()) + i64::from(*bonus + strength);
            format!("The lock holds: the blast was {blast} against {dc}.")
        }),
        _ => None,
    }
}
