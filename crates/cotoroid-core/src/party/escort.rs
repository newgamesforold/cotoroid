// SPDX-License-Identifier: GPL-3.0-or-later

//! The main character enters triggers with the leader (ADR-0027 amendment
//! 32): **our rule**, not evidence about the original.
//!
//! Content asks two things of the creature that enters a trigger: whether the
//! player controls it (`GetIsPC`, KotOR II's `GetIsPartyLeader`), or whether
//! it is the main character (`GetFirstPC`). With the main character leading,
//! one creature is both. With a companion leading, the main character trails
//! a few metres behind and to one side, so it misses a small trigger or one
//! the leader stops in, and the scene there never starts.
//!
//! So when the leader walks into an ordinary trigger and the main character
//! is with it, the main character enters as well, right after it. It then
//! counts as inside until it has walked through itself, or until
//! [`ESCORT_GRACE_TICKS`] after the leader left: following through the same
//! trigger does not run the script a second time.
//!
//! Triggers that lead to another module, traps and encounters keep to who
//! really stands in them.

use cotoroid_protocol::{EntityId, EntityKind, Position};

use super::follow::FOLLOW_START_MM;
use crate::world::World;

/// How long the main character still counts as inside a trigger it entered
/// with the leader, once the leader has left it (three seconds): a follower
/// is past the place by then.
pub const ESCORT_GRACE_TICKS: u64 = 180;

impl World {
    /// The leader and the main character, when a companion leads and the main
    /// character is with it: alive, in the party, and not told to stay behind
    /// (solo mode), unless it stands next to the leader all the same.
    pub(crate) fn escorted_main(&self) -> Option<(EntityId, EntityId)> {
        let control = self.control();
        let main = self.player()?;
        let leader = control.leader().filter(|l| *l != main)?;
        if !control.in_party(main) || self.is_dead(main) {
            return None;
        }
        let beside = || {
            let at = |id| self.entities.get(&id).map(|e| e.position);
            at(main).zip(at(leader)).is_some_and(|(a, b)| near(a, b))
        };
        (!control.solo() || beside()).then_some((leader, main))
    }

    /// Whether the main character enters `trigger` with the leader: a trigger
    /// that only runs scripts.
    pub(crate) fn scene_trigger(&self, trigger: EntityId) -> bool {
        self.entities
            .get(&trigger)
            .is_some_and(|e| e.kind == EntityKind::Trigger)
            && !self.traps.traps.contains_key(&trigger)
            && !self
                .transit
                .links
                .get(&trigger)
                .is_some_and(crate::transition::Link::leaves)
    }
}

fn near(a: Position, b: Position) -> bool {
    let d = |p: i64, q: i64| i128::from(p) - i128::from(q);
    let (dx, dy) = (d(a.x_mm, b.x_mm), d(a.y_mm, b.y_mm));
    let reach = i128::from(FOLLOW_START_MM);
    dx * dx + dy * dy <= reach * reach
}
