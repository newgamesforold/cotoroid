// SPDX-License-Identifier: GPL-3.0-or-later
//! The settings that are the simulation's to follow. No save has them, so every game that begins or is loaded is told
//! again.

use cotoroid_core::SkipPolicy;
use cotoroid_frontend::stepper::minigame_mode_for;
use cotoroid_protocol::{CompanionItems, Difficulty, EnemyTactics, PartyTactics};
use siloxide::prelude::*;

use super::{choice, is_on};
use crate::play::Play;

/// Whether the races and the turrets can be played. As long as they cannot, someone stands in for the player.
const HAS_MINIGAMES: bool = false;

#[derive(Debug, Clone, Copy, PartialEq)]
struct Rules {
    difficulty: Difficulty,
    party: PartyTactics,
    enemies: EnemyTactics,
    items: CompanionItems,
    skips_all: bool,
    stands_in: bool,
}

impl Rules {
    fn of(tree: &Tree) -> Self {
        Self {
            difficulty: Difficulty::from_name(&choice(tree, "gameplay.difficulty"))
                .unwrap_or(Difficulty::Normal),
            party: PartyTactics::from_name(&choice(tree, "gameplay.party_tactics"))
                .unwrap_or(PartyTactics::Classic),
            enemies: EnemyTactics::from_name(&choice(tree, "gameplay.enemy_tactics"))
                .unwrap_or(EnemyTactics::Classic),
            items: CompanionItems {
                healing: is_on(tree, "gameplay.companion_healing_items"),
                buffs: is_on(tree, "gameplay.companion_buff_items"),
            },
            skips_all: is_on(tree, "cutscenes.skip_all"),
            stands_in: !HAS_MINIGAMES || is_on(tree, "minigames.stand_in"),
        }
    }

    /// The core is asked for only what is not so already.
    fn tell(self, play: &mut Play) {
        let stepper = &mut play.stepper;
        if stepper.difficulty() != self.difficulty {
            stepper.set_difficulty(self.difficulty);
        }
        if stepper.party_tactics() != self.party {
            stepper.set_party_tactics(self.party);
        }
        if stepper.enemy_tactics() != self.enemies {
            stepper.set_enemy_tactics(self.enemies);
        }
        if stepper.companion_items() != self.items {
            stepper.set_companion_items(self.items);
        }
        stepper.set_skip_policy(if self.skips_all {
            SkipPolicy::All
        } else {
            SkipPolicy::Content
        });
        stepper.set_minigame_stand_in(minigame_mode_for(self.stands_in));
    }
}

/// Tells the core when a game begins, and when a setting changes.
#[derive(Debug, Default)]
struct Teller {
    told: Option<(u64, Rules)>,
}

impl Behavior for Teller {
    fn process(&mut self, tree: &mut Tree, _: NodeId, _: f32) {
        let Some(game) = tree.resource::<Play>().map(|play| play.game) else {
            return;
        };
        let now = (game, Rules::of(tree));
        if self.told == Some(now) {
            return;
        }
        self.told = Some(now);
        if let Some(play) = tree.resource_mut::<Play>() {
            now.1.tell(play);
        }
    }
}

/// Keep the game that is being played to the settings, before the area moves it on.
pub fn spawn(tree: &mut Tree, parent: NodeId) {
    let node = tree.spawn(parent, "rules");
    tree.attach(node, Teller::default());
}
