// SPDX-License-Identifier: GPL-3.0-or-later
//! Saving without being asked (ADR-0057): when an area is entered, when the content wants it, and before a journey over
//! the galaxy map.
//!
//! What asks for it is only remembered. The save is written once the area has settled and nothing is going on, into the
//! next of three files, of which the oldest is replaced. Going to a race and coming back from it does not count as entering
//! an area.

use cotoroid_protocol::{CameraOwner, CoreEvent};
use siloxide::prelude::*;

use crate::play::Play;
use crate::ui::{self, Shown, hud};
use crate::{menu, settings};

/// How many ticks the scripts of an area have to do what they do when somebody arrives.
const SETTLE: u64 = 2;

/// Why there is to be a save.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Why {
    Area,
    Script,
    Travel,
}

/// Remembers that there is to be a save, and writes it.
#[derive(Debug)]
struct Autosave {
    /// What is waiting, and the tick at which it was asked for. Only the last counts.
    waiting: Option<(Why, u64)>,
    /// The present area is a race track.
    in_race: bool,
    /// Which game this is about. One that was loaded has asked for nothing.
    game: u64,
}

pub fn spawn(tree: &mut Tree, parent: NodeId) {
    let play = tree.resource::<Play>();
    let autosave = Autosave {
        waiting: None,
        in_race: play.is_some_and(is_race),
        game: play.map_or(0, |play| play.game),
    };
    let node = tree.spawn(parent, "autosave");
    tree.attach(node, autosave);
}

fn is_race(play: &Play) -> bool {
    play.stepper.world.minigame_decl().is_some()
}

/// The option for it, or else the setting.
fn is_wanted(tree: &Tree) -> bool {
    let forced = menu::options(tree).autosave;
    forced.unwrap_or_else(|| settings::is_on(tree, "saves.autosave"))
}

impl Autosave {
    fn listen(&mut self, play: &Play) {
        if self.game != play.game {
            self.game = play.game;
            self.waiting = None;
            self.in_race = is_race(play);
            return;
        }
        let now = play.stepper.tick().0;
        for event in &play.events {
            match event {
                CoreEvent::ModuleChanged { .. } => {
                    let is_race = is_race(play);
                    let is_outing = is_race || self.in_race;
                    self.in_race = is_race;
                    // Whatever was waiting would be written on the way to the race or back.
                    self.waiting = (!is_outing).then_some((Why::Area, now));
                }
                CoreEvent::AutoSaveRequested { .. } => self.waiting = Some((Why::Script, now)),
                CoreEvent::GalaxyMapOpened { .. } => self.waiting = Some((Why::Travel, now)),
                _ => {}
            }
        }
    }
}

impl Behavior for Autosave {
    fn process(&mut self, tree: &mut Tree, _: NodeId, _: f32) {
        let Some(play) = tree.resource::<Play>() else {
            return;
        };
        self.listen(play);
        let Some((why, since)) = self.waiting else {
            return;
        };
        if play.stepper.tick().0.saturating_sub(since) < SETTLE {
            return;
        }
        if why == Why::Travel && !play.stepper.galaxy_map_open() {
            // Nobody travels, or the area at the other end has asked already.
            self.waiting = None;
            return;
        }
        if !is_wanted(tree) {
            self.waiting = None;
            return;
        }
        if !has_settled(tree, play, why) {
            return;
        }
        self.waiting = None;
        match super::autosave(tree) {
            Ok(name) => {
                log::info!("{name} was written ({why:?})");
                hud::tell(tree, "Autosaved");
            }
            Err(error) => {
                // The next one that is asked for tries again.
                log::warn!("no autosave was written ({why:?}): {error}");
                if error.0.contains("folder of this run") {
                    let text =
                        "Autosave failed: this run's folder is missing. Try saving to see why.";
                    hud::tell(tree, text);
                }
            }
        }
    }
}

/// Whether nothing is going on that a save would tear apart.
fn has_settled(tree: &Tree, play: &Play, why: Why) -> bool {
    let shown = match why {
        Why::Travel => Shown::GalaxyMap,
        Why::Area | Why::Script => Shown::World,
    };
    let stepper = &play.stepper;
    let is_fighting = (play.focus()).is_some_and(|leader| stepper.entity_in_combat(leader));
    let is_idle = stepper.control().camera != CameraOwner::Content
        && stepper.movie_current().is_none()
        && !stepper.minigame_open()
        && !is_fighting
        && (why == Why::Travel || play.takes_world_input());
    is_idle && ui::shown(tree) == shown && !menu::loading::is_covering(tree)
}
