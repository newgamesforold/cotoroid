// SPDX-License-Identifier: GPL-3.0-or-later

//! The settings the player chose for the whole run.
//!
//! A module change builds or restores a world for the new module and then
//! carries the run's state across (`transition::World::carry_from`). A
//! player setting that was not carried silently went back to its default at
//! the first area change, so every such setting is a field of
//! [`PlayerSettings`], held once as `World::settings`, and `carry_from`
//! clones the whole set.
//!
//! The saved fields are written as one nested `settings` struct in the save,
//! left out while every saved field is at its default (protocol 40; saves of
//! protocol 39, which held the four fields flat on `World`, are converted by
//! the 39 -> 40 migration step, ADR-0055). The host options (the skip policy,
//! the minigame stand-in) are `#[serde(skip)]` fields: carried by the same
//! clone, but not saved, hashed or in a snapshot, so a frontend applies them
//! again after a load or a restore.
//!
//! **Convention.** A new player setting is a field of [`PlayerSettings`],
//! never a bare `World` field. A saved one keeps its own
//! `serde(default, skip_serializing_if = ...)` and is counted in
//! [`PlayerSettings::is_default`]; a host option is `#[serde(skip)]`. A new
//! saved setting needs a migration step only if it changes an existing key.

use std::collections::BTreeMap;

use cotoroid_protocol::{CompanionItems, Difficulty, EnemyTactics, PartyStance, PartyTactics};
use serde::{Deserialize, Serialize};

use crate::dialogue::SkipPolicy;
use crate::minigame::MinigameStandIn;

/// A setting the player chose for the whole run; it belongs to the run, not
/// to a module, and is carried across every module change.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct PlayerSettings {
    /// The game difficulty: it scales the damage the active party
    /// receives (`combat::damage`). Left out of a save while Normal.
    #[serde(default, skip_serializing_if = "Difficulty::is_normal")]
    pub(crate) difficulty: Difficulty,
    /// (ADR-0056) How the companions make their combat choices. Left out of
    /// a save while Classic, the core's own value.
    #[serde(default, skip_serializing_if = "PartyTactics::is_classic")]
    pub(crate) party_tactics: PartyTactics,
    /// (ADR-0056 decision 13) The stance of each companion that has one other
    /// than Balanced, by its party-table slot (NPC id; the player character
    /// as `NPC_PLAYER`), so it survives leaving and rejoining the party.
    /// Left out of a save while empty.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) party_stances: BTreeMap<i32, PartyStance>,
    /// (ADR-0056 decision 13) Whether hostile creatures use the tactician.
    /// Left out of a save while Classic.
    #[serde(default, skip_serializing_if = "EnemyTactics::is_classic")]
    pub(crate) enemy_tactics: EnemyTactics,
    /// (ADR-0056 decision 17) Which pack items companions may use of their
    /// own accord. Left out of a save while both are on.
    #[serde(default, skip_serializing_if = "CompanionItems::is_default")]
    pub(crate) companion_items: CompanionItems,
    /// Which conversations `SkipNode` is accepted for: a host option, not
    /// saved, hashed or in a snapshot (ADR-0018 amendment 5).
    #[serde(skip)]
    pub(crate) skip_policy: SkipPolicy,
    /// The minigame stand-in option: a host option, not saved, hashed or in
    /// a snapshot (ADR-0041). What the area declares stays in
    /// `World::minigame`.
    #[serde(skip)]
    pub(crate) minigame_stand_in: MinigameStandIn,
    /// (ADR-0059) What a save's debug section carries: a host option.
    #[serde(skip)]
    pub(crate) debug: crate::debug::DebugOptions,
}

impl PlayerSettings {
    /// True when every saved field is at its default, so the save leaves
    /// the whole struct out. The host options are not looked at: they are
    /// never saved, and must not change a save's bytes.
    #[must_use]
    pub(crate) fn is_default(&self) -> bool {
        // Exhaustive: a field added here must be placed as saved or not.
        let Self {
            difficulty,
            party_tactics,
            party_stances,
            enemy_tactics,
            companion_items,
            skip_policy: _,
            minigame_stand_in: _,
            debug: _,
        } = self;
        difficulty.is_normal()
            && party_tactics.is_classic()
            && party_stances.is_empty()
            && enemy_tactics.is_classic()
            && companion_items.is_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_is_the_core_s_own_values_and_saves_nothing() {
        let s = PlayerSettings::default();
        assert!(s.is_default());
        assert_eq!(s.difficulty, Difficulty::Normal);
        assert_eq!(s.party_tactics, PartyTactics::Classic);
        assert_eq!(s.enemy_tactics, EnemyTactics::Classic);
        assert_eq!(s.skip_policy, SkipPolicy::Content);
        assert_eq!(s.minigame_stand_in, MinigameStandIn::Off);
    }

    #[test]
    fn host_options_do_not_make_the_settings_saved() {
        let s = PlayerSettings {
            skip_policy: SkipPolicy::All,
            minigame_stand_in: MinigameStandIn::Win,
            ..PlayerSettings::default()
        };
        assert!(s.is_default(), "host options are never saved");
        let s = PlayerSettings {
            difficulty: Difficulty::Easy,
            ..PlayerSettings::default()
        };
        assert!(!s.is_default());
    }
}
