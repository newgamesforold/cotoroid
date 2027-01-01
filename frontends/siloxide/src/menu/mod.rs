// SPDX-License-Identifier: GPL-3.0-or-later
//! What is there before and after a game: the title, the way into a game and out of it again.
//!
//! The program is always in one of three states: at the title ([`title::Title`] is a resource then), reading a game
//! ([`Reading`](crate::saving::Reading)), or playing one ([`Play`]). A game can also be read while another one goes on,
//! which it then takes the place of.

pub mod aim;
pub(crate) mod creation;
pub mod first_run;
mod folder;
mod game_files;
mod games;
pub mod job;
pub mod loading;
mod mods;
pub(crate) mod noise;
pub mod pad;
mod patch_page;
pub mod report;
pub mod settings_page;
pub mod setup;
pub mod title;

use cotoroid_core::PlayerSpec;
use cotoroid_frontend::session::SessionError;
use siloxide::prelude::*;

use crate::options::Options;
use crate::play::{Play, PlayConfig};
use crate::saving::Reading;
use crate::{leave_game, play_game, ui};

/// How the program was started, and what of it is there. A resource of the tree.
#[derive(Debug)]
pub struct Program {
    pub options: Options,
    /// The profile that was asked for. The options hold the one that is played, which may be that of the mods.
    asked_profile: String,
    /// The node that everything of the present game is under.
    pub(crate) game: Option<NodeId>,
}

impl Program {
    #[must_use]
    pub fn new(options: Options) -> Self {
        Self {
            asked_profile: options.profile.clone(),
            options,
            game: None,
        }
    }

    /// How a new game is played.
    #[must_use]
    pub fn play_config(&self) -> PlayConfig {
        PlayConfig {
            seed: self.options.seed,
            tick_limit: self.options.ticks,
            hold_clock: !self.options.no_hold_clock,
            record: false,
        }
    }
}

/// How the program was started. A tree without a [`Program`] has none of the options.
#[must_use]
pub fn options(tree: &Tree) -> Options {
    tree.resource::<Program>()
        .map(|program| program.options.clone())
        .unwrap_or_default()
}

/// End the game that is being played and show the title, with something it should say.
pub fn to_title(tree: &mut Tree, notice: &str) {
    tree.remove_resource::<Reading>();
    let notice = notice.to_owned();
    // Whoever asks may belong to the game.
    tree.defer(move |tree| {
        leave_game(tree);
        title::show(tree, &notice);
    });
}

/// Begin a new game with this character.
pub fn new_game(tree: &mut Tree, player: Option<PlayerSpec>) {
    let options = options(tree);
    match Reading::new_game(options, player) {
        Ok(reading) => read(tree, reading),
        Err(error) => failed(tree, &error),
    }
}

/// Go on once this has been read.
pub(crate) fn read(tree: &mut Tree, reading: Reading) {
    if tree.resource::<Reading>().is_none() {
        tree.insert_resource(reading);
        // The game that goes on until then waits, so that nothing happens to anyone behind the cover.
        if let Some(play) = tree.resource_mut::<Play>() {
            play.stepper.set_inventory_open(true);
        }
        title::fade_out(tree);
    }
}

/// Say why nothing was loaded: in the game that goes on, or at the title.
pub(crate) fn failed(tree: &mut Tree, error: &SessionError) {
    if tree.resource::<Play>().is_some() {
        let page = ui::page(tree);
        ui::open(tree, page);
        ui::complain(tree, error);
        if page.is_none() {
            ui::hud::tell(tree, &error.to_string());
        }
    } else {
        log::warn!("{error}");
        title::show(tree, &error.to_string());
    }
}

/// Play what was read.
pub(crate) fn begin(
    tree: &mut Tree,
    session: cotoroid_frontend::session::ModuleSession,
) -> Result<(), BoxError> {
    if let Some(play) = tree.resource_mut::<Play>() {
        play.replace(session);
        ui::journal::forget(tree);
        ui::open(tree, None);
        return Ok(());
    }
    title::hide(tree);
    let config = tree.resource::<Program>().map_or_else(
        || Program::new(Options::default()).play_config(),
        Program::play_config,
    );
    let mut play = Play::new(session, config);
    play.config_file = options(tree).config;
    play_game(tree, play)
}

/// Leave the page that is open: for the title, or for the menu of the game.
pub fn back(tree: &mut Tree) {
    if title::page(tree).is_some() {
        title::open(tree, title::Page::Menu);
        return;
    }
    // Who has died has no menu but the one that says so.
    let is_over = tree
        .resource::<Play>()
        .is_some_and(|play| play.stepper.player_dead() || play.stepper.game_ended());
    ui::open(tree, (!is_over).then_some(ui::Page::Pause));
}
