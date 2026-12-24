// SPDX-License-Identifier: GPL-3.0-or-later

//! Experience for a kill (ADR-0026 amendment 5).
//!
//! When a creature dies ([`World::kill`](crate::world::World)) the player
//! gains the `xptable` cell at the row of the player's *experience level*
//! (the level the player's experience reaches in `exptable`, taken or still
//! pending) and the column of the dead creature's `ChallengeRating` rounded
//! down (KotOR II: of the level it was met at plus its multiplier set's
//! `crmod`), provided
//!
//! * the dead creature is **not** in the party and **is hostile** to the
//!   player (its faction's reputation towards the player's is 0 to 10, as
//!   `GetIsEnemy`);
//! * it has a rating above 0 and the table has a cell for it (a rating above
//!   the table's last column pays nothing).
//!
//! **Whatever killed it**: a party
//! member's blow, a grenade, a mine, a poison, a summoned droid, a hostile
//! that killed another hostile, or no killer at all. The first version
//! required the killer to be in the party; in the original
//! the origin of the lethal damage does not matter. The game has no
//! creature flag that suppresses experience (none is read from the
//! template or the save), so none is checked here.
//!
//! The player receives the whole award whoever of the party struck the
//! blow, and the other party members the usual 80 per cent of it
//! ([`World::change_experience`], ADR-0027 amendment 4): nothing is divided
//! by the size of the party. The award is paid at the moment of death, after
//! the `Died` event. Nothing here reads a clock, iterates a hash container
//! or draws a random number.
//!
//! Evidence and what is guessed: ADR-0026 amendment 5.

use cotoroid_protocol::EntityId;

use crate::faction::{Hostility, hostility};
use crate::world::World;

impl World {
    /// Pays the experience for `victim`'s death to the player when the
    /// conditions of the module docs hold. Called once per death.
    pub(crate) fn award_kill_experience(&mut self, victim: EntityId, killer: Option<EntityId>) {
        self.effects.stats.kill_xp_deaths += 1;
        // Counted for the tooling; neither stops the award.
        match killer {
            None => self.effects.stats.kill_xp_no_killer += 1,
            Some(k) if !self.control().party().contains(&k) => {
                self.effects.stats.kill_xp_killer_outside_party += 1;
            }
            Some(_) => {}
        }
        if self.control().party().contains(&victim) {
            self.effects.stats.kill_xp_party_victim += 1;
            return;
        }
        let (Some(player), Some(rules)) = (self.player(), self.rules.clone()) else {
            return;
        };
        if player == victim || hostility(self, victim, player) != Hostility::Hostile {
            self.effects.stats.kill_xp_not_hostile += 1;
            return;
        }
        let Some((rating, experience)) =
            self.sheet(victim)
                .zip(self.sheet(player))
                .map(|(dead, player)| {
                    // A creature KotOR II balanced is rated by the
                    // level it was met at, not by its template.
                    let balanced = dead
                        .balance
                        .filter(|b| !b.suspended)
                        .and_then(|b| rules.auto_balance.rating(b.set, b.level))
                        .map(|r| r.saturating_mul(100));
                    (
                        balanced.unwrap_or(dead.progression.challenge_rating),
                        i64::from(player.progression.experience),
                    )
                })
        else {
            return;
        };
        let Some(award) = rules.kill_experience(experience, rating) else {
            self.effects.stats.kill_xp_no_award += 1;
            return;
        };
        if award <= 0 {
            self.effects.stats.kill_xp_no_award += 1;
            return;
        }
        self.effects.stats.kill_xp_awards += 1;
        self.effects.stats.kill_xp_given += i64::from(award);
        self.earn_experience(player, award);
    }
}
