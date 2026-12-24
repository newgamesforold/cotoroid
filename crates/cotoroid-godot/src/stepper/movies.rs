// SPDX-License-Identifier: GPL-3.0-or-later

//! The movie queue and the clock hold while a movie shows (ADR-0029
//! amendment 3). Engine-free; `world/movie_api.rs` forwards to GDScript.
//!
//! * The core only announces movies (`PresentationChange::Movie`,
//!   `MovieQueued`, `MovieQueuePlayed`); it plays nothing, blocks nothing and
//!   `IsMoviePlaying` stays FALSE. This module keeps the list the frontend
//!   still has to show.
//! * `Movie { name }` (`PlayMovie`, and the movies of `StartNewModule`) goes
//!   to the list at once. `PlayMovie` has no skip argument; it counts as
//!   skippable.
//! * `MovieQueued` waits in a pending list. `MovieQueuePlayed` moves the
//!   whole pending list to the show list, in order. The core emptied its
//!   queue at the same moment, so the pending list is the same movies.
//! * **Skippable.** The core keeps `QueueMovie`'s per-movie flag and
//!   `PlayMovieQueue`'s `bAllowSkips` apart. A queued movie is skippable only
//!   when both are true: a movie the script marked unskippable stays so, and
//!   `bAllowSkips` FALSE makes the whole queue unskippable.
//! * **The hold.** With [`Stepper::set_movie_hold`] on, the clock stands
//!   still while the list is not empty (so the tick that emitted the event is
//!   the last of its batch). It advances nothing, not even the queued
//!   commands: they wait until the movie ends. Only a scene that shows movies
//!   turns it on; the screen hold (`set_hold_clock_for_screens`) alone does
//!   not, so a headless run or a scene with no movie screen never waits.
//! * **Reset.** A load or restore builds a new [`Stepper`], so the lists start
//!   empty and a load mid-movie does not replay it. A module transition keeps
//!   them: the movies of `StartNewModule` play over the loading screen.

use cotoroid_core::presentation::MAX_MOVIE_QUEUE;
use cotoroid_protocol::{CoreEvent, PresentationChange};

use super::Stepper;

/// The movies the frontend has still to show.
#[derive(Debug, Default)]
pub(super) struct MovieQueue {
    /// Queued by `QueueMovie`, not yet played: `(name, skippable)`.
    pending: Vec<(String, bool)>,
    /// To show, front first.
    show: Vec<(String, bool)>,
    /// Whether a waiting movie holds the clock (the scene shows movies).
    hold: bool,
}

impl MovieQueue {
    /// Reads the movie changes of one tick's events, in order.
    pub(super) fn note(&mut self, events: &[CoreEvent]) {
        for event in events {
            let CoreEvent::Presentation { change, .. } = event else {
                continue;
            };
            match change {
                PresentationChange::Movie { name } => {
                    if self.show.len() < MAX_MOVIE_QUEUE {
                        self.show.push((name.clone(), true));
                    }
                }
                PresentationChange::MovieQueued { name, skippable } => {
                    if self.pending.len() < MAX_MOVIE_QUEUE {
                        self.pending.push((name.clone(), *skippable));
                    }
                }
                PresentationChange::MovieQueuePlayed { skippable, .. } => {
                    for (name, own) in std::mem::take(&mut self.pending) {
                        if self.show.len() < MAX_MOVIE_QUEUE {
                            self.show.push((name, own && *skippable));
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// Whether a movie is waiting to show.
    pub(super) fn showing(&self) -> bool {
        !self.show.is_empty()
    }

    /// Whether a waiting movie holds the clock now.
    pub(super) fn holds(&self) -> bool {
        self.hold && self.showing()
    }
}

impl Stepper {
    /// The movie to show now and whether the player may skip it; `None` when
    /// there is none.
    #[must_use]
    pub fn movie_current(&self) -> Option<(&str, bool)> {
        self.movies
            .show
            .first()
            .map(|(name, skippable)| (name.as_str(), *skippable))
    }

    /// The front movie ended or was skipped: drops it. When the list is empty
    /// the clock hold ends.
    pub fn movie_done(&mut self) {
        if !self.movies.show.is_empty() {
            self.movies.show.remove(0);
        }
    }

    /// Turns the movie hold on or off: on, the clock stands still while a
    /// movie waits. Only a scene that shows movies turns it on; a stepper made
    /// by a later load starts with it off.
    pub fn set_movie_hold(&mut self, hold: bool) {
        self.movies.hold = hold;
    }

    /// Reads the movie events of a tick.
    pub(super) fn note_movie_events(&mut self, events: &[CoreEvent]) {
        self.movies.note(events);
    }
}

#[cfg(test)]
mod tests {
    use cotoroid_protocol::Tick;

    use super::super::StepperConfig;
    use super::*;

    const DT: f64 = 1.0 / 60.0;

    fn stepper(hold: bool) -> Stepper {
        let manager = cotoroid_core::synthetic::manager().unwrap();
        let loaded =
            cotoroid_core::load_module(&manager, cotoroid_core::synthetic::SYNTHETIC_MODULE, 0)
                .unwrap();
        let mut s = Stepper::with_world(loaded.world, StepperConfig::new(0));
        s.set_hold_clock_for_screens(hold);
        s.set_movie_hold(hold);
        s
    }

    #[test]
    fn the_screen_hold_alone_does_not_wait_for_movies() {
        let mut s = stepper(true);
        s.set_movie_hold(false);
        s.note_movie_events(&[movie("a")]);
        assert!(!s.clock_is_held());
        assert!(
            s.advance(DT * 5.0).ticks > 0,
            "a scene with no movie screen runs on"
        );
    }

    fn change(change: PresentationChange) -> CoreEvent {
        CoreEvent::Presentation {
            tick: Tick(1),
            change,
        }
    }

    fn movie(name: &str) -> CoreEvent {
        change(PresentationChange::Movie { name: name.into() })
    }

    fn queued(name: &str, skippable: bool) -> CoreEvent {
        change(PresentationChange::MovieQueued {
            name: name.into(),
            skippable,
        })
    }

    fn played(skippable: bool, movies: u32) -> CoreEvent {
        change(PresentationChange::MovieQueuePlayed { skippable, movies })
    }

    #[test]
    fn a_played_movie_shows_at_once_and_is_skippable() {
        let mut s = stepper(true);
        assert!(s.movie_current().is_none());
        s.note_movie_events(&[movie("a"), movie("b")]);
        assert_eq!(s.movie_current(), Some(("a", true)));
        s.movie_done();
        assert_eq!(s.movie_current(), Some(("b", true)));
        s.movie_done();
        assert!(s.movie_current().is_none());
        s.movie_done();
    }

    #[test]
    fn queued_movies_wait_until_the_queue_is_played() {
        let mut s = stepper(true);
        s.note_movie_events(&[queued("a", true), queued("b", false)]);
        assert!(s.movie_current().is_none() && !s.clock_is_held());
        s.note_movie_events(&[played(true, 2)]);
        assert_eq!(s.movie_current(), Some(("a", true)));
        s.movie_done();
        assert_eq!(s.movie_current(), Some(("b", false)));
        // The queue was emptied: playing it again shows nothing new.
        s.movie_done();
        s.note_movie_events(&[played(true, 0)]);
        assert!(s.movie_current().is_none());
    }

    #[test]
    fn allow_skips_false_makes_every_queued_movie_unskippable() {
        let mut s = stepper(true);
        s.note_movie_events(&[queued("a", true), played(false, 1)]);
        assert_eq!(s.movie_current(), Some(("a", false)));
    }

    #[test]
    fn the_lists_are_bounded() {
        let mut s = stepper(true);
        let many: Vec<CoreEvent> = (0..MAX_MOVIE_QUEUE + 10)
            .map(|i| movie(&format!("m{i}")))
            .collect();
        s.note_movie_events(&many);
        assert_eq!(s.movies.show.len(), MAX_MOVIE_QUEUE);
    }

    #[test]
    fn a_showing_movie_holds_the_clock_only_with_the_flag() {
        let mut headless = stepper(false);
        headless.note_movie_events(&[movie("a")]);
        assert!(!headless.clock_is_held());
        assert!(headless.advance(DT * 5.0).ticks > 0);

        let mut s = stepper(true);
        assert!(!s.clock_is_held());
        s.note_movie_events(&[movie("a")]);
        assert!(s.clock_is_held());
        let before = s.tick();
        assert_eq!(s.advance(DT * 5.0).ticks, 0);
        assert_eq!(s.tick(), before);
        s.movie_done();
        assert!(!s.clock_is_held());
        assert!(s.advance(DT * 5.0).ticks > 0, "time runs again");
    }

    #[test]
    fn a_movie_hold_advances_nothing_and_keeps_commands_queued() {
        let mut s = stepper(true);
        s.note_movie_events(&[movie("a")]);
        s.cancel_party_selection();
        let queued_before = s.queued_commands().len();
        assert_eq!(queued_before, 1);
        let before = s.tick();
        let batch = s.advance(DT * 5.0);
        assert_eq!((batch.ticks, s.tick()), (0, before));
        assert!(batch.events.is_empty());
        assert_eq!(s.queued_commands().len(), queued_before);
        s.movie_done();
        assert!(s.advance(DT).ticks > 0);
        assert!(s.queued_commands().is_empty(), "the tick took them");
    }

    #[test]
    fn a_new_stepper_after_a_load_starts_with_no_movie() {
        let mut s = stepper(true);
        s.note_movie_events(&[movie("a"), queued("b", true)]);
        assert!(s.clock_is_held());
        let fresh = stepper(true);
        assert!(fresh.movie_current().is_none() && !fresh.clock_is_held());
    }

    #[test]
    fn a_module_change_keeps_the_movies() {
        let mut s = stepper(true);
        s.note_movie_events(&[movie("a")]);
        s.follow_module_change();
        assert_eq!(s.movie_current(), Some(("a", true)));
    }
}
