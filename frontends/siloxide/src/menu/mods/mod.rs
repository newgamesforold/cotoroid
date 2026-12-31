// SPDX-License-Identifier: GPL-3.0-or-later
//! The mods (ADR-0054): which there are, in which order they go over the game, and applying them. All of that is
//! `cotoroid_frontend::mods_ctl`'s, on threads of its own; the rules of the page and its texts are those of
//! `frontends/godot/scripts/mods_page.gd`.

mod detail;
mod list;
mod model;
mod page;

use std::path::{Path, PathBuf};
use std::task::Poll;

use cotoroid_frontend::mods_ctl::ModsCtl;
use siloxide::app::{Answer, FileDialog, System};
use siloxide::prelude::*;
use siloxide::settings::SettingsTree;

use super::folder;
use super::setup;
use super::setup::model::read;
use super::setup::words::Line;
use super::title::{self, Page, cards};
use crate::settings;
use crate::ui::theme::COLORS;
use model::{Job, Model, Plan};

pub use page::screen;

/// Whether what is applied is played with.
pub const USE: &str = "content.use_mods";

/// How long after a change the mods are checked against each other, so that several changes are checked once.
const CHECK_AFTER: f32 = 0.7;
/// Only a check that takes longer than this is worth a bar, in seconds.
const SHOW_CHECK_AFTER: f32 = 0.8;

/// What the manager is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Doing {
    /// Looking which mods there are.
    Looking,
    /// The same in another folder.
    Choosing,
    /// Checking them against each other.
    Checking,
    Applying,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Check {
    /// It is to begin after this many seconds.
    In(f32),
    Running,
    Done,
    /// There is nothing to check.
    Nothing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Mod,
    Conflicts,
}

/// The mods. A resource of the tree from the first title on.
#[derive(Debug)]
struct Mods {
    /// The configuration that the manager was made for.
    config: Option<PathBuf>,
    manager: ModsCtl,
    /// Nothing as long as nobody has looked.
    model: Option<Model>,
    plan: Option<Plan>,
    selected: String,
    tab: Tab,
    /// The name of a mod and the text of its that is shown.
    readme: Option<(String, String)>,
    doing: Option<Doing>,
    /// How long that has gone on, in seconds.
    seconds: f32,
    job: Job,
    is_cancelling: bool,
    check: Check,
    was_check_cancelled: bool,
    /// The folder to look at as soon as the manager is free.
    chosen: Option<PathBuf>,
    /// Look again as soon as the manager is free.
    looks_again: bool,
    /// Apply as soon as it is known what there is.
    applies_next: bool,
    /// What is applied is what a patch or its files need, so it is played with from then on.
    is_for_patch: bool,
    note: Option<Line>,
    asked: Option<Answer<Option<PathBuf>>>,
    /// Counts everything that changes what is to be seen.
    changes: u64,
}

impl Mods {
    fn new(config: Option<PathBuf>) -> Self {
        Self {
            manager: ModsCtl::new(config.as_deref(), Path::new(".")),
            config,
            model: None,
            plan: None,
            selected: String::new(),
            tab: Tab::Mod,
            readme: None,
            doing: None,
            seconds: 0.0,
            job: Job::default(),
            is_cancelling: false,
            check: Check::Nothing,
            was_check_cancelled: false,
            chosen: None,
            looks_again: true,
            applies_next: false,
            is_for_patch: false,
            note: None,
            asked: None,
            changes: 0,
        }
    }

    fn needs_folder(&self) -> bool {
        self.model.as_ref().is_some_and(|model| model.need_folder)
    }

    /// Whether nothing may be changed now.
    fn is_locked(&self) -> bool {
        self.doing.is_some_and(|doing| doing != Doing::Checking)
    }

    fn say(&mut self, text: impl Into<String>, color: Color) {
        self.note = Some((text.into(), color));
        self.changes += 1;
    }

    fn begin(&mut self, doing: Doing) {
        self.doing = Some(doing);
        self.seconds = 0.0;
        self.job = Job::default();
        self.is_cancelling = false;
        self.changes += 1;
    }

    fn look(&mut self) {
        if self.doing.is_some() || self.manager.start_refresh().is_err() {
            self.looks_again = true;
            return;
        }
        self.looks_again = false;
        self.begin(Doing::Looking);
    }

    /// Whether another folder can be chosen now. What only looks at the mods is no reason against it.
    fn can_choose_folder(&self) -> bool {
        self.doing != Some(Doing::Applying)
    }

    /// Take another folder, as soon as the manager is free.
    fn choose_folder(&mut self, folder: &Path) {
        self.chosen = Some(folder.to_owned());
        // Nobody needs to know any more how the mods of the old one go together.
        if self.doing == Some(Doing::Checking) {
            self.cancel();
        }
    }

    fn begin_choosing(&mut self, folder: &Path) {
        match self.manager.start_set_folder(folder) {
            Ok(()) => {
                // That looks which mods there are, too.
                self.looks_again = false;
                self.note = None;
                self.begin(Doing::Choosing);
            }
            Err(error) => self.say(error, COLORS.worse),
        }
    }

    /// Begin what is to be done next. The manager is free.
    fn begin_next(&mut self, is_open: bool, delta: f32) {
        if let Some(folder) = self.chosen.take() {
            self.begin_choosing(&folder);
        } else if self.looks_again {
            self.look();
        } else if self.applies_next {
            self.applies_next = false;
            self.apply();
        } else if is_open && let Check::In(rest) = self.check {
            let has_some = self.model.as_ref().is_some_and(|model| model.enabled() > 0);
            if !has_some {
                self.plan = None;
                self.check = Check::Nothing;
                self.changes += 1;
            } else if rest > delta {
                self.check = Check::In(rest - delta);
            } else if self.manager.start_plan().is_ok() {
                self.was_check_cancelled = false;
                self.check = Check::Running;
                self.begin(Doing::Checking);
            }
        }
    }

    fn apply(&mut self) {
        if self.doing.is_some() {
            return;
        }
        match self.manager.start_apply(true) {
            Ok(()) => {
                self.note = None;
                self.begin(Doing::Applying);
            }
            Err(error) => self.say(error, COLORS.worse),
        }
    }

    fn cancel(&mut self) {
        if self.doing.is_some() {
            self.manager.cancel();
            self.is_cancelling = true;
            self.changes += 1;
        }
    }

    /// The manager has changed the list, or says why not.
    fn edited(&mut self, answer: Result<serde_json::Value, String>) {
        match answer {
            Ok(answer) => {
                self.model = Some(read(answer));
                self.was_check_cancelled = false;
                self.check = Check::In(CHECK_AFTER);
                self.say("Saved.", COLORS.better);
            }
            Err(error) => self.say(error, COLORS.worse),
        }
    }

    fn select(&mut self, name: &str) {
        name.clone_into(&mut self.selected);
        self.readme = None;
        self.tab = Tab::Mod;
        self.changes += 1;
    }

    fn move_mod(&mut self, name: &str, other: &str, after: bool) {
        if name != other && !self.is_locked() {
            let answer = self.manager.move_mod(name, other, after);
            self.edited(answer);
        }
    }

    /// Move a mod by a step, up or down.
    fn step(&mut self, name: &str, down: bool) {
        let Some(model) = &self.model else { return };
        let Some(at) = model.mods.iter().position(|own| own.name == name) else {
            return;
        };
        let other = if down {
            model.mods.get(at + 1)
        } else {
            at.checked_sub(1).and_then(|above| model.mods.get(above))
        };
        if let Some(other) = other.map(|other| other.name.clone()) {
            self.move_mod(name, &other, down);
        }
    }

    fn look_at_model(&mut self) {
        if let Ok(model) = self.manager.status() {
            self.model = Some(read(model));
        }
    }

    /// A job has ended.
    fn end(&mut self, doing: Doing, job: Job) {
        self.doing = None;
        self.changes += 1;
        let is_done = job.state == "done";
        let color = if job.state == "cancelled" {
            COLORS.better
        } else {
            COLORS.worse
        };
        match doing {
            Doing::Looking | Doing::Choosing => {
                if is_done {
                    self.model = Some(read(job.result));
                    self.check = Check::In(0.0);
                    self.note = None;
                } else {
                    self.say(job.message, color);
                }
            }
            Doing::Checking => {
                self.check = Check::Done;
                if is_done {
                    self.plan = Some(read(job.result));
                } else {
                    self.plan = None;
                    self.was_check_cancelled = job.state == "cancelled";
                    self.say(job.message, color);
                }
            }
            Doing::Applying => {
                if let Some(encoder) = job.result.get("encoder").and_then(|name| name.as_str()) {
                    log::info!("the pictures were converted with {encoder}");
                }
                let plan = (!job.result.is_null()).then(|| read::<Plan>(job.result));
                if is_done {
                    let plan = plan.clone().unwrap_or_default();
                    let mut parts = vec!["Applied.".to_owned()];
                    if plan.conflict_count > 0 {
                        parts.push(format!("{} conflicts.", plan.conflict_count));
                    }
                    parts.extend(job.notes);
                    self.say(parts.join(" "), COLORS.better);
                } else {
                    if plan.is_some() {
                        self.tab = Tab::Conflicts;
                    }
                    self.say(job.message, color);
                }
                if plan.is_some() {
                    self.plan = plan;
                    self.check = Check::Done;
                }
                self.look_at_model();
            }
        }
    }
}

fn act(tree: &mut Tree, act: impl FnOnce(&mut Mods)) {
    if let Some(mods) = tree.resource_mut::<Mods>() {
        act(mods);
    }
}

/// Look which mods there are, at the first title and at each with another configuration.
pub fn begin(tree: &mut Tree) {
    let config = super::options(tree).config;
    let is_there = tree
        .resource::<Mods>()
        .is_some_and(|mods| mods.config == config);
    if !is_there {
        tree.insert_resource(Mods::new(config));
    }
}

/// The profile to play: the one that was asked for, or that of the mods if they are to be used and can be.
pub fn profile(tree: &Tree) -> String {
    let asked = tree
        .resource::<super::Program>()
        .map(|program| program.asked_profile.clone())
        .unwrap_or_default();
    if !asked.is_empty() || !settings::is_on(tree, USE) {
        return asked;
    }
    let ready = tree
        .resource::<Mods>()
        .and_then(|mods| mods.manager.modded_ready().ok());
    let Some(ready) = ready.filter(|ready| ready["ready"] == true) else {
        return asked;
    };
    ready["profile"].as_str().unwrap_or("k1-modded").to_owned()
}

/// Whether the profile of the title is the one with the mods.
pub fn is_in_use(tree: &Tree) -> bool {
    super::options(tree).profile.ends_with("-modded")
}

/// Whether mods are being applied, so that nothing can be played.
pub fn is_applying(tree: &Tree) -> bool {
    tree.resource::<Mods>()
        .is_some_and(|mods| mods.doing == Some(Doing::Applying))
}

/// The small line under "Mods" in the menu.
pub fn in_short(tree: &Tree) -> &'static str {
    let Some(mods) = tree.resource::<Mods>() else {
        return "";
    };
    match (&mods.model, mods.doing) {
        (None, Some(Doing::Looking)) => "Checking",
        (_, Some(Doing::Applying)) => "Applying",
        (Some(model), _) if model.stale => "Apply needed",
        _ => "",
    }
}

/// What the title has to say if the mods are to be used and cannot be.
pub fn warning(tree: &Tree, profile: &str) -> Option<String> {
    let asked = tree
        .resource::<super::Program>()
        .is_some_and(|program| !program.asked_profile.is_empty());
    let is_wanted = !asked && settings::is_on(tree, USE) && !is_in_use(tree);
    is_wanted.then(|| {
        format!(
            "Play with mods is on, but no mod set is applied with its assets built: using the {profile} content."
        )
    })
}

/// Go on with what the manager is doing. Once in every frame of the title.
pub fn process(tree: &mut Tree, delta: f32) {
    let is_open = title::page(tree) == Some(Page::Mods);
    let Some(mods) = tree.resource_mut::<Mods>() else {
        return;
    };
    if let Some(Poll::Ready(answer)) = mods.asked.as_mut().map(Answer::poll) {
        mods.asked = None;
        if let Some(folder) = answer {
            mods.choose_folder(&folder);
        }
    }
    let Some(doing) = mods.doing else {
        mods.begin_next(is_open, delta);
        return;
    };
    let had_bar = mods.shows_bar();
    mods.seconds += delta;
    let job: Job = read(mods.manager.poll());
    if job.is_running() {
        mods.job = job;
        if had_bar != mods.shows_bar() {
            mods.changes += 1;
        }
        return;
    }
    let is_done = job.state == "done";
    // It may have been changed since the check began.
    let is_old = doing == Doing::Checking && mods.check != Check::Running;
    if is_old {
        mods.doing = None;
        mods.changes += 1;
        return;
    }
    mods.end(doing, job);
    let has_applied = doing == Doing::Applying && is_done;
    let is_for_patch = doing == Doing::Applying && std::mem::take(&mut mods.is_for_patch);
    if is_for_patch && is_done {
        applied_for_patch(tree);
    }
    if has_applied && is_open && leave_applied(tree) {
        return;
    }
    if doing != Doing::Checking {
        // A patch may have come into the list or left it. Whatever is open meanwhile stays so.
        if !is_open && super::options(tree).profile != profile(tree) {
            title::reload(tree, "");
        } else if !is_open {
            cards::refresh(tree);
        }
    }
}

impl Mods {
    fn shows_bar(&self) -> bool {
        match self.doing {
            None => false,
            Some(Doing::Checking) => self.seconds > SHOW_CHECK_AFTER,
            Some(_) => true,
        }
    }
}

/// Open the page and apply everything there, because the files under the mods have changed.
pub fn apply_over_patches(tree: &mut Tree) {
    act(tree, |mods| {
        mods.applies_next = true;
        mods.is_for_patch = true;
    });
    open(tree);
}

/// That is what the player asked for, so it is played with from now on.
fn applied_for_patch(tree: &mut Tree) {
    tree.set_setting(USE, true);
    if let Err(error) = setup::with(tree, |setup| setup.rebuild_done()) {
        log::warn!("that the files were converted is not written down: {error}");
    }
}

/// Open the page, which looks at the folder again.
pub fn open(tree: &mut Tree) {
    act(tree, |mods| {
        mods.note = None;
        mods.look();
    });
    title::open(tree, Page::Mods);
}

/// Back to the menu, with another title if something else is played now.
pub fn leave(tree: &mut Tree) {
    if super::options(tree).profile == profile(tree) {
        cards::refresh(tree);
        title::open(tree, Page::Menu);
    } else {
        title::reload(tree, "");
    }
}

/// Back to the menu after everything was applied, which says so there. It is not left if the mods would not be played with:
/// the switch for that is on the page.
fn leave_applied(tree: &mut Tree) -> bool {
    let Some(mods) = tree.resource_mut::<Mods>() else {
        return false;
    };
    let has_some = mods.model.as_ref().is_some_and(|model| model.enabled() > 0);
    let note = mods.note.as_ref().map(|line| line.0.clone());
    let note = note.unwrap_or_default();
    let conflicts = mods.plan.as_ref().map_or(0, |plan| plan.conflict_count);
    if has_some && !settings::is_on(tree, USE) {
        let text = format!("{note} Turn on Play with mods to use them.");
        act(tree, |mods| mods.say(text, COLORS.better));
        return false;
    }
    // The menu has room only for what matters most.
    log::info!("the mods: {note}");
    let news = if conflicts > 0 {
        format!("Mods applied. {conflicts} conflicts.")
    } else {
        "Mods applied.".to_owned()
    };
    // What the title has read is of what was applied before.
    title::reload_after(tree, &news);
    true
}

/// The folder to offer if none is chosen: beside the program, as it is installed for the players.
fn suggested_folder(model: &Model) -> Option<PathBuf> {
    if cfg!(debug_assertions) {
        let own = &model.suggested_dev;
        return (!own.is_empty()).then(|| PathBuf::from(own));
    }
    if let Some(folder) = &model.suggested_shipped {
        return Some(PathBuf::from(folder));
    }
    let program = std::env::current_exe().ok()?;
    let game = if model.game.is_empty() {
        "k1"
    } else {
        &model.game
    };
    Some(program.parent()?.join("mods").join(game))
}

/// Take the folder that was offered, and make it if it is not there.
fn use_suggested(tree: &mut Tree) {
    act(tree, |mods| {
        let Some(folder) = mods.model.as_ref().and_then(suggested_folder) else {
            return;
        };
        match std::fs::create_dir_all(&folder) {
            Ok(()) => mods.choose_folder(&folder),
            Err(error) => {
                let folder = folder.display();
                let text = format!("Cannot create {folder} ({error}). Choose another folder.");
                mods.say(text, COLORS.worse);
            }
        }
    });
}

fn ask_for_folder(tree: &mut Tree) {
    let Some(mods) = tree
        .resource::<Mods>()
        .filter(|mods| mods.can_choose_folder())
    else {
        return;
    };
    // Begin where the player probably wants it, or as near to that as there is something.
    let folder = mods.model.as_ref().and_then(|model| {
        let chosen = model.folder.as_ref().map(PathBuf::from);
        let folder = chosen.or_else(|| suggested_folder(model))?;
        let there = folder.ancestors().find(|folder| folder.is_dir())?;
        Some(there.to_owned())
    });
    let dialog = FileDialog {
        title: "Choose the mods folder".to_owned(),
        folder,
        ..FileDialog::default()
    };
    let answer = folder::ask(tree, &dialog, |tree, folder| {
        act(tree, |mods| mods.choose_folder(folder));
    });
    act(tree, |mods| mods.asked = answer);
}

/// Show the folder in the program that the system has for it.
fn open_folder(tree: &mut Tree) {
    let model = tree.resource::<Mods>().and_then(|mods| mods.model.as_ref());
    let Some(folder) = model.and_then(|model| model.folder.clone()) else {
        return;
    };
    let shown = if Path::new(&folder).is_dir() {
        match tree.resource_mut::<System>() {
            Some(system) => system.open_path(&folder).map_err(|error| error.to_string()),
            None => Ok(()),
        }
    } else {
        Err(format!("The mods folder is not there: {folder}"))
    };
    if let Err(error) = shown {
        act(tree, |mods| mods.say(error, COLORS.worse));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Wait for what the manager is doing.
    fn finish(mods: &mut Mods) {
        let doing = mods.doing.expect("it is doing something");
        let job = loop {
            let job: Job = read(mods.manager.poll());
            if !job.is_running() {
                break job;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        };
        mods.end(doing, job);
    }

    #[test]
    fn a_folder_chosen_while_the_manager_looks_is_taken_afterwards() -> Result<(), BoxError> {
        let dir = tempfile::tempdir()?;
        let folder = dir.path().join("mods");
        std::fs::create_dir_all(folder.join("001 First/Override"))?;
        let place = |name: &str| serde_json::json!(dir.path().join(name));
        let config = dir.path().join("paths.toml");
        let lines = [
            format!("lab_root = {}", place("lab")),
            format!("private_root = {}", place("private")),
            format!("cache_root = {}", place("caches")),
            format!("mod_list = {}", place("mods.toml")),
        ];
        std::fs::write(&config, lines.join("\n"))?;

        let mut mods = Mods::new(Some(config));
        mods.look();
        assert_eq!(mods.doing, Some(Doing::Looking));
        // The page asks to look again when it is opened.
        mods.look();
        assert!(mods.can_choose_folder());
        mods.choose_folder(&folder);
        finish(&mut mods);
        mods.begin_next(true, 0.0);
        assert_eq!(mods.doing, Some(Doing::Choosing));
        finish(&mut mods);
        let model = mods.model.as_ref().ok_or("nothing was found")?;
        assert_eq!(model.folder.as_deref().map(Path::new), Some(&*folder));
        assert_eq!(model.mods.len(), 1);
        assert!(!mods.looks_again, "it would look twice");
        Ok(())
    }
}
