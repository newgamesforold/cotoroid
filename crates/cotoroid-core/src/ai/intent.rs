// SPDX-License-Identifier: GPL-3.0-or-later

//! The party tactician, phase 5 (ADR-0056 decision 13): what each companion
//! is doing, for the combat hint's intent line.
//!
//! An intent is **read, not kept**: it is worked out from what the tactician
//! already saves, at the moment the snapshot is made, so it records the
//! decision being carried out and predicts nothing:
//!
//! * a retreat in progress (`AiState::safety`, decision 11.4) is
//!   [`PartyIntent::Retreat`];
//! * else the first attack or cast on the companion's queue: an attack is
//!   [`PartyIntent::Attack`] (with the mode of its first round), or
//!   [`PartyIntent::Join`] while its first round has not begun and the
//!   companion is not yet in combat (it is closing in on a fight); a cast of
//!   a hostile power is [`PartyIntent::Power`]; a cast of a non-hostile one
//!   is [`PartyIntent::Heal`] when the tactician's profile of that power for
//!   that companion restores hit points (or, with no profile made, when its
//!   target is hurt), else [`PartyIntent::Buff`].
//!
//! So an intent clears by itself when the action ends or is cancelled, a
//! restored world reports exactly what the world it was saved from did, and
//! nothing new is saved. Only companions the tactician decides for
//! (`smart_member`: Smart, not the leader, no order of the player's queued,
//! free play) have one. The snapshot carries the intents (`party_intents`);
//! `determinism_hash` leaves them out.

use cotoroid_protocol::{EntityId, PartyIntent, PartyIntentView, PartyTactics};

use super::safety::retreating;
use super::support::vitality;
use super::tactics::smart_member;
use crate::script::Action;
use crate::world::World;

/// Whether the tactician has found that `member`'s power `spell` heals: a
/// profile of it made on a member brought down to 1 hit point restores hit
/// points (`None` when no such profile was made).
fn known_heal(world: &World, member: EntityId, spell: i32) -> Option<bool> {
    let mut found = None;
    for (k, p) in &world.ai.profiles.0 {
        if k.member == member && k.spell == spell && k.hurt {
            let heals = p.is_some_and(|p| p.fail.gained > 0);
            if heals {
                return Some(true);
            }
            found = Some(false);
        }
    }
    found
}

/// What `member` is doing now (see the module docs); `None` when the
/// tactician does not decide for it or it does nothing it decided.
#[must_use]
pub fn intent_of(world: &World, member: EntityId) -> Option<PartyIntent> {
    if !smart_member(world, member) {
        return None;
    }
    if retreating(world, member) {
        return Some(PartyIntent::Retreat);
    }
    let queue = &world.script.as_deref()?.objects.get(&member)?.actions;
    queue.iter().find_map(|q| match &q.action {
        // An attack on a foe that has died is over, whenever the queue lets
        // it go.
        Action::Attack(a) if world.is_dead(a.target) => None,
        Action::Attack(a) => {
            let joining = a.rounds == 0 && a.round.is_none() && !world.in_combat(member);
            Some(if joining {
                PartyIntent::Join { target: a.target }
            } else {
                PartyIntent::Attack {
                    target: a.target,
                    feat: a.mode.map(|m| m.feat),
                }
            })
        }
        Action::Cast(c) => {
            let target = c.target.object();
            let (power, item) = (c.spell, c.item);
            if world.power(power).is_some_and(|p| p.hostile) {
                return Some(PartyIntent::Power {
                    power,
                    target,
                    item,
                });
            }
            let heals = known_heal(world, member, power).unwrap_or_else(|| {
                target
                    .and_then(|t| vitality(world, t))
                    .is_some_and(|(hp, max)| hp < max)
            });
            Some(if heals {
                PartyIntent::Heal {
                    power,
                    target,
                    item,
                }
            } else {
                PartyIntent::Buff {
                    power,
                    target,
                    item,
                }
            })
        }
        _ => None,
    })
}

impl World {
    /// (ADR-0056 decision 13) The intent of each companion the tactician
    /// decides for, in party order (the snapshot's `party_intents`). Empty
    /// unless the party tactics are Smart.
    #[must_use]
    pub fn party_intents(&self) -> Vec<PartyIntentView> {
        if self.settings.party_tactics != PartyTactics::Smart || self.script.is_none() {
            return Vec::new();
        }
        self.control
            .party()
            .iter()
            .filter_map(|m| {
                intent_of(self, *m).map(|intent| PartyIntentView { member: *m, intent })
            })
            .collect()
    }
}
