// SPDX-License-Identifier: GPL-3.0-or-later

//! The movie calls of `CotoroidWorld` (ADR-0029 amendment 3): while a movie
//! the core announced is waiting, the scene plays it and calls `movie_done`.
//! Glue only: the queue and the clock hold are in `stepper/movies.rs`.

use godot::prelude::*;

use super::CotoroidWorld;
use crate::stepper::Stepper;

#[godot_api(secondary)]
impl CotoroidWorld {
    /// True while a movie waits to be shown.
    #[func]
    fn movie_pending(&self) -> bool {
        self.stepper
            .as_ref()
            .is_some_and(|s| s.movie_current().is_some())
    }

    /// The name of the movie to show now (lowercase, no extension as the
    /// script gave it); empty when none.
    #[func]
    fn movie_current_name(&self) -> GString {
        self.stepper
            .as_ref()
            .and_then(Stepper::movie_current)
            .map_or_else(GString::new, |(name, _)| GString::from(name))
    }

    /// Whether the player may skip the movie to show now.
    #[func]
    fn movie_current_skippable(&self) -> bool {
        self.stepper
            .as_ref()
            .and_then(Stepper::movie_current)
            .is_some_and(|(_, skippable)| skippable)
    }

    /// Turns the movie hold on or off: on, the world waits while a movie
    /// shows. Only a scene with a movie screen turns it on; a world made by a
    /// later load starts with it off.
    #[func]
    fn set_movie_hold(&mut self, hold: bool) {
        if let Some(s) = self.stepper.as_mut() {
            s.set_movie_hold(hold);
        }
    }

    /// The movie to show now ended or was skipped.
    #[func]
    fn movie_done(&mut self) {
        if let Some(s) = self.stepper.as_mut() {
            s.movie_done();
        }
    }
}
