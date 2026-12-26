// SPDX-License-Identifier: GPL-3.0-or-later
//! What the player has decided about the interface over the world.

/// The player's choices, with the values that the Godot frontend starts with. A resource of the tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choices {
    /// The chance to hit and the damage beside the target.
    pub shows_odds: bool,
    /// Whether an attack is wasted on the target.
    pub shows_hints: bool,
    pub shows_enemy_health: bool,
    /// The effects on the party below their names.
    pub shows_party_effects: bool,
    pub shows_small_map: bool,
    /// Go on with the nearest enemy when the target dies.
    pub goes_on: bool,
    /// In a fight, things that help are used at once and not when it is their turn.
    pub items_are_free: bool,
    pub pauses: Pauses,
}

/// When the game stops by itself in a fight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pauses {
    pub enemy_seen: bool,
    pub order_failed: bool,
    pub member_low: bool,
    pub target_dead: bool,
    pub nothing_to_do: bool,
    pub every_round: bool,
}

impl Default for Choices {
    fn default() -> Self {
        Self {
            shows_odds: true,
            shows_hints: true,
            shows_enemy_health: true,
            shows_party_effects: true,
            shows_small_map: true,
            goes_on: true,
            items_are_free: true,
            pauses: Pauses {
                enemy_seen: true,
                order_failed: false,
                member_low: false,
                target_dead: false,
                nothing_to_do: false,
                every_round: false,
            },
        }
    }
}
