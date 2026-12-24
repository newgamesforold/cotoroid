// SPDX-License-Identifier: GPL-3.0-or-later

//! The main character's level as a global number (ADR-0027 amendment 49,
//! `GameTraits::level_global`). KotOR II's engine keeps it; no script writes
//! it, and the scripts that stock the stores, choose rewards and treasure and
//! place enemies read it.

use crate::world::World;

impl World {
    /// Writes the levels the main character has taken to the global number.
    /// A level that waits to be taken does not count, nor does the companion
    /// who plays while the main character is set aside.
    pub(crate) fn keep_player_level(&mut self) {
        let Some(name) = self.game.traits().level_global else {
            return;
        };
        if self.main_character_aside() {
            return;
        }
        let Some(level) = self
            .player()
            .and_then(|p| self.sheet(p))
            .map(crate::creature::CreatureSheet::hit_dice)
        else {
            return;
        };
        if let Some(value) = self
            .script
            .as_deref_mut()
            .and_then(|s| s.globals.numbers.get_mut(name))
        {
            *value = i8::try_from(level).unwrap_or(i8::MAX);
        }
    }
}
