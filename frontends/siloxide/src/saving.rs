// SPDX-License-Identifier: GPL-3.0-or-later
//! Saves: writing the game that is being played, and reading another one. What a save is, where it goes and whether it
//! can be read is `cotoroid_frontend::session_save`'s and the core's to say.

mod auto;
mod picture;

use std::path::Path;
use std::sync::Arc;

use cotoroid_core::PlayerSpec;
use cotoroid_core::debug::{DebugCapture, DebugOptions};
use cotoroid_core::world_save::{HostStamp, RestorePhases, SaveInfo, save_world};
use cotoroid_frontend::load_progress::{LoadProgress, RestoreProgress};
use cotoroid_frontend::play_clock::{stamp_save, unix_seconds_now};
use cotoroid_frontend::session::{ModuleSession, SessionError};
use cotoroid_frontend::session_save::{
    self as saves, AreaNames, CheckedForward, LoadMode, SaveCheck,
};
use cotoroid_resources::{ProfileId, ResolvedConfig};
use cotoroid_save::native::container::read_thumbnail;
use cotoroid_save::native::{NativeHeader, runs};
use siloxide::prelude::*;

use picture::Picture;

use crate::menu::job::{Job, Stop};
use crate::options::Options;
use crate::play::Play;
use crate::saved::Saved;

pub use auto::spawn;
pub use picture::shot;

/// The name that the key for quick saves writes to.
pub const QUICK: &str = "quicksave";

fn failed(error: impl std::fmt::Display) -> SessionError {
    SessionError(error.to_string())
}

/// Where the saves are: those of the game that is being played, or else those that the title is for.
pub fn place(tree: &Tree) -> Result<ResolvedConfig, SessionError> {
    if let Some(play) = tree.resource::<Play>() {
        return configuration(play);
    }
    let options = crate::menu::options(tree);
    saves::configuration(options.config.as_deref(), Path::new("."), &options.profile)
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
pub fn save(tree: &mut Tree, name: &str) -> Result<(), SessionError> {
    // Whatever is wrong with the name is said before there is work for the picture.
    let name = saves::save_name(name)?;
    let picture = picture::take(tree);
    let play = tree.resource_mut::<Play>();
    write(play.ok_or_else(nobody_plays)?, &name, picture)
}

fn nobody_plays() -> SessionError {
    failed("no game is being played")
}

/// Write the next of the saves that the game makes by itself, and return its name.
fn autosave(tree: &mut Tree) -> Result<String, SessionError> {
    let play = tree.resource::<Play>().ok_or_else(nobody_plays)?;
    let name = match &play.save_origin.run {
        Some(run) => saves::autosave_name(&saves::run_folder(&configuration(play)?, run)?),
        None => "autosave 1".to_owned(),
    };
    save(tree, &name).map(|()| name)
}

/// Write a save that was brought forward at once as a save of the present content, so that it need not be brought forward
/// again. Returns what the player should know of it.
pub fn save_forward_copy(tree: &mut Tree, file: &str) -> String {
    let Some(play) = tree.resource::<Play>() else {
        return String::new();
    };
    let name = saves::forward_copy_name(file, &play.save_info.profile);
    match save(tree, &name) {
        Ok(()) => format!("Saved as \"{name}\", which loads without bringing it forward."),
        Err(error) => format!("Could not save a copy as \"{name}\": {error}"),
    }
}

fn write(play: &mut Play, name: &str, picture: Option<Picture>) -> Result<(), SessionError> {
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
        thumbnail: picture,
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
    let written = saves::destination(&config, &runs::join(&run, name)).and_then(|path| {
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

/// The present game as the save of a report: with everything that helps to find out what is wrong. It is written nowhere
/// here, and changes nothing of the game.
pub fn for_report(play: &mut Play) -> Result<Vec<u8>, SessionError> {
    let info = SaveInfo {
        driver: None,
        ..play.save_info.clone()
    };
    let before = play.stepper.world.debug_options().clone();
    play.stepper.world.set_debug_options(DebugOptions {
        capture: DebugCapture::Full,
        ..before.clone()
    });
    let made = save_world(&play.stepper.world, &info);
    play.stepper.world.set_debug_options(before);
    let mut save = made.map_err(failed)?;
    let stamp = HostStamp {
        unix_seconds: unix_seconds_now(),
        play_seconds: Some(play.play_clock.seconds()),
        thumbnail: None,
    };
    if let Some(why) = stamp_save(&mut save, stamp) {
        log::warn!("the save lacks something: {why}");
    }
    save.to_bytes()
        .map_err(|error| failed(format!("{}: {error}", error.code())))
}

/// Keep the last commands from now on, so that the save of a report can play what came before it.
pub fn keep_commands(play: &mut Play) {
    let options = play.stepper.world.debug_options().clone();
    play.stepper.world.set_debug_options(DebugOptions {
        recent_commands: true,
        ..options
    });
}

/// Whether this game has a save of that name already.
pub fn exists(play: &Play, name: &str) -> Result<bool, SessionError> {
    saves::save_exists(&configuration(play)?, play.save_origin.run.as_deref(), name)
}

/// The names of areas and classes. A resource, because the content has to be opened for them.
#[derive(Debug)]
struct Names(Option<AreaNames>);

/// All saves, the newest first.
pub fn list(tree: &mut Tree) -> Result<Vec<Saved>, SessionError> {
    let config = place(tree)?;
    let profile = config.active_profile().id.to_string();
    let known = tree.resource::<Names>().and_then(|names| names.0.as_ref());
    if known.is_none_or(|names| names.profile() != profile) {
        // Without them, the saves are still there.
        let names = AreaNames::open(&config)
            .inspect_err(|error| log::warn!("the areas of the saves have no names: {error}"));
        tree.insert_resource(Names(names.ok()));
    }
    let listed = saves::list_saves(&config.cotoroid_saves, &profile);
    let origin = tree
        .resource::<Play>()
        .map(|play| play.save_origin.clone())
        .unwrap_or_default();
    let mut names = tree.resource_mut::<Names>().map(|names| &mut names.0);
    let named = listed.into_iter().map(|save| {
        let names = names.as_mut().and_then(|names| names.as_mut());
        let is_current = origin.is_at(&save);
        Saved {
            is_current,
            ..Saved::of(save, names)
        }
    });
    Ok(named.collect())
}

/// The run that the present game saves into, if it has one.
#[must_use]
pub fn present_run(tree: &Tree) -> Option<String> {
    tree.resource::<Play>()?.save_origin.run.clone()
}

/// The picture that belongs to a save, as the bytes of a PNG file.
pub fn picture(tree: &Tree, file: &str) -> Option<Vec<u8>> {
    let config = place(tree).ok()?;
    let path = saves::destination(&config, &saves::saved_file(file).ok()?).ok()?;
    read_thumbnail(&path).ok().flatten()
}

/// What to do with a save or a run in the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Rename(String),
    Delete,
}

/// Rename or delete a save by its name in the list.
pub fn change_save(tree: &Tree, file: &str, change: &Change) -> Result<(), SessionError> {
    let config = place(tree)?;
    match change {
        Change::Rename(name) => saves::rename_save(&config, file, name).map(drop),
        Change::Delete => saves::delete_save(&config, file),
    }
}

/// Rename or delete a run with all its saves. The present game goes on in a renamed one.
pub fn change_run(tree: &mut Tree, run: &str, change: &Change) -> Result<(), SessionError> {
    let config = place(tree)?;
    let now = match change {
        Change::Rename(name) => Some(saves::rename_run(&config, run, name)?),
        Change::Delete => {
            saves::delete_run(&config, run)?;
            None
        }
    };
    if let Some(play) = tree.resource_mut::<Play>()
        && play.save_origin.run.as_deref() == Some(run)
    {
        play.save_origin.run = now;
    }
    Ok(())
}

/// What was asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wanted {
    NewGame,
    /// A save by its name in the list, and how to read it.
    Save(String, LoadMode),
}

/// A game that is being read on a thread of its own. A resource of the tree.
#[derive(Debug)]
pub struct Reading {
    job: Job<ModuleSession>,
    pub wanted: Wanted,
    pub progress: Arc<LoadProgress>,
}

impl Reading {
    /// Begin to read a save by its name in the list. `checked` is what an earlier [`Checking`] has made of it.
    pub fn save(
        config: ResolvedConfig,
        file: &str,
        mode: LoadMode,
        checked: Option<CheckedForward>,
    ) -> Result<Self, SessionError> {
        let path = saves::saved_file(file)?;
        let progress = Arc::new(LoadProgress::default());
        let shared = Arc::clone(&progress);
        let job = Job::start("load", move |_| {
            let mut observe = move |header: Option<&NativeHeader>, is_checked: bool| {
                let (worlds, kept) = if is_checked {
                    (1, 0)
                } else {
                    saves::worlds_to_build(header, mode)
                };
                let is_forward = mode == LoadMode::BringForward;
                let shared = Arc::clone(&shared);
                Box::new(RestoreProgress::new(shared, worlds, kept, is_forward))
                    as Box<dyn RestorePhases>
            };
            saves::open_saved_observed(&config, &path, false, 0, mode, checked, &mut observe)
        })?;
        Ok(Self {
            job,
            wanted: Wanted::Save(file.to_owned(), mode),
            progress,
        })
    }

    /// Begin a new game as the options have it, or with this character.
    pub fn new_game(options: Options, player: Option<PlayerSpec>) -> Result<Self, SessionError> {
        Ok(Self {
            job: Job::start("begin a game", move |_| {
                let player = player.map_or_else(|| options.player(), Ok)?;
                options.open_with(&player)
            })?,
            wanted: Wanted::NewGame,
            progress: Arc::default(),
        })
    }

    #[must_use]
    pub fn is_done(&self) -> bool {
        self.job.is_done()
    }

    /// Waits until it is done.
    pub fn finish(self) -> Result<ModuleSession, SessionError> {
        self.job.finish()
    }
}

/// How much of the time the first of the two trials of a [`Checking`] takes.
const EXACT_SHARE: f64 = 0.15;

/// Finding out on a thread of its own how a save fits the content that is there now. A resource of the tree.
#[derive(Debug)]
pub struct Checking {
    job: Job<(SaveCheck, Option<CheckedForward>)>,
    pub file: String,
    /// What to say if there is nothing to choose: why it could not be read.
    pub why: Option<SessionError>,
    exact: Arc<LoadProgress>,
    forward: Arc<LoadProgress>,
}

/// Tells how far a trial is, and stops it when nobody wants it any more.
#[derive(Debug)]
struct Stoppable(RestoreProgress, Stop);

impl RestorePhases for Stoppable {
    fn mark(&mut self, phase: &'static str) {
        self.0.mark(phase);
    }

    fn world(&mut self, module: Option<&str>) {
        self.0.world(module);
    }

    fn part(&mut self, done: usize, total: usize) {
        self.0.part(done, total);
    }

    fn stop(&self) -> bool {
        self.1.is_wanted()
    }
}

impl Checking {
    pub fn start(
        config: ResolvedConfig,
        file: &str,
        why: Option<SessionError>,
    ) -> Result<Self, SessionError> {
        let path = saves::saved_file(file)?;
        let (exact, forward) = (Arc::default(), Arc::default());
        let shared = (Arc::clone(&exact), Arc::clone(&forward));
        let job = Job::start("check a save", move |stop| {
            saves::check_saved_observed(&config, &path, &mut |header| {
                let kept = header.kept_modules.len();
                let follow = |to: &Arc<LoadProgress>, is_forward| {
                    let told = RestoreProgress::new(Arc::clone(to), kept + 1, kept, is_forward);
                    Box::new(Stoppable(told, stop.clone()))
                };
                (follow(&shared.0, false), follow(&shared.1, true))
            })
        })?;
        Ok(Self {
            job,
            file: file.to_owned(),
            why,
            exact,
            forward,
        })
    }

    /// How much of it is done, from 0 to 1. The second trial begins only when the first has ended.
    #[must_use]
    pub fn fraction(&self) -> f64 {
        let forward = self.forward.fraction();
        if forward > 0.0 {
            EXACT_SHARE + (1.0 - EXACT_SHARE) * forward
        } else {
            EXACT_SHARE * self.exact.fraction()
        }
    }

    #[must_use]
    pub fn is_done(&self) -> bool {
        self.job.is_done()
    }

    /// Waits until it is done.
    pub fn finish(self) -> Result<(SaveCheck, Option<CheckedForward>), SessionError> {
        self.job.finish()
    }
}
