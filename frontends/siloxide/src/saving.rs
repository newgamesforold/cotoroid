// SPDX-License-Identifier: GPL-3.0-or-later
//! Saves: writing the game that is being played, and reading another one. What a save is, where it goes and whether it
//! can be read is `cotoroid_frontend::session_save`'s and the core's to say.

use std::path::Path;
use std::thread::JoinHandle;

use cotoroid_core::world_save::{HostStamp, SaveInfo, save_world};
use cotoroid_frontend::play_clock::{stamp_save, unix_seconds_now};
use cotoroid_frontend::session::{ModuleSession, SessionError};
use cotoroid_frontend::session_save::{self as saves, SaveListing};
use cotoroid_resources::{ProfileId, ResolvedConfig};
use cotoroid_save::native::runs;

use crate::play::Play;

/// The name that the key for quick saves writes to.
pub const QUICK: &str = "quicksave";

fn failed(error: impl std::fmt::Display) -> SessionError {
    SessionError(error.to_string())
}

/// Where the saves of this game are.
pub fn configuration(play: &Play) -> Result<ResolvedConfig, SessionError> {
    // The name that a tool gives to content of its own is no profile. Where saves go does not depend on it.
    let profile = &play.save_info.profile;
    let known = ProfileId::parse(profile).map_or("", |_| profile.as_str());
    saves::configuration(play.config_file.as_deref(), Path::new("."), known)
}

/// Write the game that is being played, under a name that the player gave. The first save of a game makes the folder
/// that all its saves go to.
pub fn save(play: &mut Play, name: &str) -> Result<(), SessionError> {
    let name = saves::save_name(name)?;
    play.wait_for_kept().map_err(SessionError)?;
    let config = configuration(play)?;
    let info = SaveInfo {
        driver: None,
        ..play.save_info.clone()
    };
    let mut save = save_world(&play.stepper.world, &info).map_err(failed)?;
    save.header.parent.clone_from(&play.save_origin.parent);
    let stamp = HostStamp {
        unix_seconds: unix_seconds_now(),
        play_seconds: Some(play.play_clock.seconds()),
        thumbnail: None,
    };
    if let Some(why) = stamp_save(&mut save, stamp) {
        log::warn!("the save lacks something: {why}");
    }
    let (run, is_new) = match &play.save_origin.run {
        Some(run) => {
            saves::run_folder(&config, run)?;
            (run.clone(), false)
        }
        None => (saves::new_run(&config, &save.header)?, true),
    };
    let written = saves::destination(&config, &runs::join(&run, &name)).and_then(|path| {
        save.write(&path)
            .map_err(|error| failed(format!("{}: {error}", error.code())))
    });
    if let Err(error) = written {
        if is_new {
            saves::drop_empty_run(&config, &run);
        }
        return Err(error);
    }
    play.save_origin.run = Some(run);
    play.save_origin.parent = Some(save.header.payload_sha256.clone());
    // The title of one of the games depends on how the story went.
    if let Some(value) = saves::title_sith_lord_of(&play.stepper.world)
        && let Err(error) = saves::write_title_sith_lord(&config.cotoroid_saves, value)
    {
        log::error!("the title's record was not written: {error}");
    }
    Ok(())
}

/// Whether this game has a save of that name already.
pub fn exists(play: &Play, name: &str) -> Result<bool, SessionError> {
    saves::save_exists(&configuration(play)?, play.save_origin.run.as_deref(), name)
}

/// All saves, the newest first.
pub fn list(play: &Play) -> Result<Vec<SaveListing>, SessionError> {
    let config = configuration(play)?;
    let profile = config.active_profile().id.to_string();
    Ok(saves::list_saves(&config.cotoroid_saves, &profile))
}

/// A save that is being read on a thread of its own. A resource of the tree.
#[derive(Debug)]
pub struct Reading(JoinHandle<Result<ModuleSession, SessionError>>);

impl Reading {
    /// Begin to read a save by its name in the list.
    pub fn start(play: &Play, file: &str) -> Result<Self, SessionError> {
        let file = saves::saved_file(file)?;
        let config = configuration(play)?;
        let read = move || saves::open_saved(&config, &file, false, 0);
        std::thread::Builder::new()
            .name("load".to_owned())
            .spawn(read)
            .map(Self)
            .map_err(failed)
    }

    #[must_use]
    pub fn is_done(&self) -> bool {
        self.0.is_finished()
    }

    /// Waits until it is done.
    pub fn finish(self) -> Result<ModuleSession, SessionError> {
        self.0
            .join()
            .unwrap_or_else(|_| Err(SessionError("reading the save failed".to_owned())))
    }
}
