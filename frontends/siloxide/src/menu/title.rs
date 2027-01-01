// SPDX-License-Identifier: GPL-3.0-or-later
//! The title: where the program begins, and where a game that ends leads back to. The rules, the texts and the sizes are
//! those of `frontends/godot/scripts/title.gd`.

mod backdrop;
pub mod cards;
mod logo;
mod look;
mod smoke;

use std::path::Path;

use cotoroid_frontend::menu::new_game_module;
use cotoroid_frontend::session::{ProfileSession, open_profile_only};
use siloxide::audio::Voice;
use siloxide::input::MouseButton;
use siloxide::prelude::*;

use super::games::{self, Game};
use super::setup::{Other, work};
use super::{creation, first_run, loading, mods, noise, patch_page, setup};
use crate::saved::{self, Saved};
use crate::story::{film, shelf};
use crate::ui::{saves::browse, theme};
use crate::{saving, settings};
use cards::Cards;
use logo::Logo;

/// How long the title takes to come and to go, in seconds.
const FADE_IN: f32 = 0.3;
const FADE_OUT: f32 = 0.45;
/// The longest frame that counts for that.
const LONGEST_FRAME: f32 = 0.05;
/// While one of these is held, whatever led here may still be going on.
const HELD: [Key; 3] = [Key::Enter, Key::Space, Key::Escape];

/// Something to choose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    Continue,
    New,
    Load,
    Settings,
    Movies,
    Mods,
    SwitchGame,
    Quit,
}

/// In a window that is higher than this, the menu has room for the time of the last save too.
const ROOMY: f32 = 800.0;

/// A line of the menu.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Item {
    what: What,
    text: &'static str,
    /// The small line under it.
    below: String,
    is_enabled: bool,
}

/// What is open over the title.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Page {
    /// Nothing: the menu itself.
    #[default]
    Menu,
    Load,
    Settings,
    /// The films that were seen.
    Movies,
    /// Making a character for a new game.
    Creation,
    /// The first setup, or adding the second game.
    FirstRun,
    /// What there is to do about the patches of the community and the converted files.
    Patches,
    Mods,
}

/// The title that is shown. A resource of the tree, and only there while it is.
#[derive(Debug)]
pub struct Title {
    node: NodeId,
    backdrop: NodeId,
    has_world: bool,
    pub game: &'static Game,
    /// The content of the game, if it could be opened.
    pub profile: Option<ProfileSession>,
    /// Why it could not.
    problem: String,
    /// What the player should know about how they got here.
    notice: String,
    /// Whether that is good news.
    is_good: bool,
    can_begin: bool,
    pub saves: Vec<Saved>,
    other: Option<Other>,
    /// What there is to say beside the menu.
    pub cards: Cards,
    page: Page,
    /// What was chosen last, to come back to.
    chosen: What,
    logo: Option<Logo>,
    music: Option<Voice>,
    /// How much of it can be seen, from 0 to 1.
    seen: f32,
    is_leaving: bool,
    is_armed: bool,
}

impl Title {
    /// What the player should know about how they got here.
    #[must_use]
    pub fn notice(&self) -> &str {
        &self.notice
    }

    /// Whether it has come, and takes what the player chooses.
    #[must_use]
    pub fn can_be_used(&self) -> bool {
        self.is_armed
    }

    /// Whether there is something behind the menu that can be seen.
    #[must_use]
    pub fn has_world(&self) -> bool {
        self.has_world
    }

    /// Why no game can be played.
    #[must_use]
    pub fn problem(&self) -> &str {
        &self.problem
    }
}

/// Show the title, with something it should say. If it is there already it comes back.
pub fn show(tree: &mut Tree, notice: &str) {
    if let Some(title) = tree.resource_mut::<Title>() {
        title.is_leaving = false;
        title.is_armed = false;
        title.is_good = false;
        notice.clone_into(&mut title.notice);
        begin_music(tree);
        return;
    }
    settings::connect_sound(tree);
    mods::begin(tree);
    let profile = mods::profile(tree);
    if let Some(program) = tree.resource_mut::<super::Program>() {
        program.options.profile = profile;
    }
    let options = super::options(tree);
    let opened = open_profile_only(options.config.as_deref(), Path::new("."), &options.profile);
    let (mut profile, problem) = match opened {
        Ok(profile) => (Some(profile), String::new()),
        Err(error) => {
            log::warn!("no game can be begun: {error}");
            (None, error.to_string())
        }
    };
    if let Some(profile) = &mut profile {
        noise::install(tree, &mut profile.audio, &profile.audio_cache);
    }
    let game = games::of_profile(
        profile
            .as_ref()
            .map_or(options.profile.as_str(), |profile| &profile.profile),
    );
    theme::wear(tree, game.light);
    let logo = profile
        .as_ref()
        .and_then(|profile| Logo::read(tree, &profile.cache_dir, game.logo));
    let can_begin = !new_game_module(saving::place(tree).ok().as_ref()).is_empty();
    let root = tree.root();
    let backdrop = backdrop::spawn(tree, root);
    let node = tree.add(root, look::screen());
    tree.attach(node, Screen);
    let other = setup::other_game(tree);
    let cards = Cards::read(tree);
    // Nothing can be played before the converted files fit the game's folder again.
    let page = if cards.status.rebuild {
        Page::Patches
    } else {
        Page::Menu
    };
    tree.insert_resource(Title {
        node,
        backdrop,
        has_world: false,
        game,
        profile,
        problem,
        notice: notice.to_owned(),
        is_good: false,
        can_begin,
        saves: Vec::new(),
        other,
        cards,
        page,
        chosen: What::Continue,
        logo,
        music: None,
        seen: 0.0,
        is_leaving: false,
        is_armed: false,
    });
    read_saves(tree);
    begin_music(tree);
    shelf::before_title(tree);
    hush_under_films(tree);
    tree.shift(node, Vec2::ZERO, Color::TRANSPARENT);
    if let Some(control) = tree.control(node) {
        control.untouchable = true;
    }
}

/// Begin with the title again, after something has changed that it depends on.
pub fn reload(tree: &mut Tree, notice: &str) {
    let notice = notice.to_owned();
    // Whoever asks may belong to it.
    tree.defer(move |tree| {
        hide(tree);
        show(tree, &notice);
    });
}

/// The same after something has gone well, which is what it says.
pub fn reload_after(tree: &mut Tree, news: &str) {
    reload(tree, news);
    tree.defer(|tree| {
        if let Some(title) = tree.resource_mut::<Title>() {
            title.is_good = true;
        }
    });
}

/// Look again which games there are, once that may have changed.
pub fn look_at_games(tree: &mut Tree) {
    let other = setup::other_game(tree);
    if let Some(title) = tree.resource_mut::<Title>() {
        title.other = other;
    }
    cards::refresh(tree);
}

/// Say something under the menu.
pub fn say(tree: &mut Tree, text: &str) {
    if let Some(title) = tree.resource_mut::<Title>() {
        title.is_good = false;
        text.clone_into(&mut title.notice);
    }
}

/// Take the title away.
pub fn hide(tree: &mut Tree) {
    creation::close(tree);
    if let Some(title) = tree.remove_resource::<Title>() {
        if let Some(music) = &title.music {
            music.fade_out(0.1);
        }
        tree.free(title.node);
        tree.free(title.backdrop);
    }
}

/// Let the title go slowly, because something else is about to come.
pub fn fade_out(tree: &mut Tree) {
    let Some(title) = tree.resource_mut::<Title>() else {
        return;
    };
    title.is_leaving = true;
    title.is_armed = false;
    if let Some(music) = title.music.take() {
        music.fade_out(f64::from(FADE_OUT));
    }
    let node = title.node;
    if let Some(control) = tree.control(node) {
        control.untouchable = true;
    }
}

/// Whether the title is about to go but can still be seen.
#[must_use]
pub fn is_fading(tree: &Tree) -> bool {
    tree.resource::<Title>()
        .is_some_and(|title| title.is_leaving && title.seen > 0.0)
}

/// Open a page over the title, or none.
pub fn open(tree: &mut Tree, page: Page) {
    if let Some(title) = tree.resource_mut::<Title>() {
        title.page = page;
        title.notice.clear();
    }
}

/// Whether the title and what is over it can be used: not while it comes or goes.
#[must_use]
pub fn is_armed(tree: &Tree) -> bool {
    tree.resource::<Title>().is_some_and(|title| title.is_armed)
}

/// The page that is open over the title.
#[must_use]
pub fn page(tree: &Tree) -> Option<Page> {
    tree.resource::<Title>().map(|title| title.page)
}

/// Look again which saves there are.
pub fn read_saves(tree: &mut Tree) {
    let is_there = tree
        .resource::<Title>()
        .is_some_and(|title| title.profile.is_some());
    // Without the content none of them could be loaded.
    let saves = if is_there {
        saving::list(tree).unwrap_or_default()
    } else {
        Vec::new()
    };
    if let Some(title) = tree.resource_mut::<Title>() {
        title.saves = saves;
    }
}

/// Only a film is heard while one is shown. The music goes on where it was.
fn hush_under_films(tree: &Tree) {
    let Some(music) = tree
        .resource::<Title>()
        .and_then(|title| title.music.as_ref())
    else {
        return;
    };
    if film::is_showing(tree) {
        music.pause();
    } else {
        music.resume();
    }
}

fn begin_music(tree: &mut Tree) {
    let Some(mut title) = tree.remove_resource::<Title>() else {
        return;
    };
    if title.music.is_none()
        && let Some(profile) = &mut title.profile
    {
        title.music = noise::music(
            tree,
            &mut profile.audio,
            &profile.audio_cache,
            title.game.music,
        );
    }
    tree.insert_resource(title);
}

/// The menu, from its first line to the last.
fn items(tree: &Tree) -> Vec<Item> {
    let Some(title) = tree.resource::<Title>() else {
        return Vec::new();
    };
    let is_applying = mods::is_applying(tree);
    let is_usable = title.profile.is_some() && !is_applying && !title.cards.status.rebuild;
    let item = |what, text, below: &str, is_enabled| Item {
        what,
        text,
        below: below.to_owned(),
        is_enabled,
    };
    let mut items = Vec::new();
    if let Some(save) = saved::newest(&title.saves, None) {
        let below = save.in_short(tree.ui_size().y > ROOMY);
        items.push(item(What::Continue, "Continue", &below, is_usable));
    }
    let can_begin = is_usable && title.can_begin;
    items.push(item(What::New, "New Game", "", can_begin));
    let has_saves = !title.saves.is_empty();
    let below = if has_saves { "" } else { "No saves yet" };
    items.push(item(What::Load, "Load", below, is_usable && has_saves));
    items.push(item(What::Settings, "Settings", "", true));
    items.push(item(What::Movies, "Movies", "", is_usable));
    items.push(item(What::Mods, "Mods", mods::in_short(tree), true));
    if let Some(other) = &title.other {
        items.push(item(
            What::SwitchGame,
            "Switch game",
            &other.title,
            !is_applying,
        ));
    }
    items.push(item(What::Quit, "Quit", "", true));
    items
}

/// Do what was chosen.
fn choose(tree: &mut Tree, what: What) {
    let Some(title) = tree.resource_mut::<Title>().filter(|title| title.is_armed) else {
        return;
    };
    title.chosen = what;
    match what {
        What::Continue => {
            let newest = saved::newest(&title.saves, None).map(|save| save.file.clone());
            if let Some(file) = newest {
                loading::load(tree, &file);
            }
        }
        What::New => {
            // Without the tables for it the game's usual character plays.
            if !creation::open(tree) {
                super::new_game(tree, None);
            }
        }
        What::Load => open(tree, Page::Load),
        What::Settings => open(tree, Page::Settings),
        What::Movies => open(tree, Page::Movies),
        What::Mods => mods::open(tree),
        What::SwitchGame => switch_game(tree),
        What::Quit => tree.exit(),
    }
}

fn switch_game(tree: &mut Tree) {
    let Some(other) = setup::other_game(tree) else {
        return;
    };
    match setup::with(tree, |setup| setup.switch_game(&other.game)) {
        Ok(_) => {
            // The configuration file says now which game it is.
            if let Some(program) = tree.resource_mut::<super::Program>() {
                program.options.profile.clear();
                program.asked_profile.clear();
            }
            reload(tree, "");
        }
        Err(error) => say(tree, &error),
    }
}

/// What a page and the menu do with time and keys.
#[derive(Debug)]
struct Screen;

impl Behavior for Screen {
    fn process(&mut self, tree: &mut Tree, node: NodeId, delta: f32) {
        hush_under_films(tree);
        // The title comes only after the films before it.
        if film::is_showing(tree) {
            return;
        }
        let is_held = tree.resource::<Input>().is_some_and(|input| {
            HELD.iter().any(|key| input.key_down(*key)) || input.button_down(MouseButton::Left)
        });
        work::watch(tree, delta);
        first_run::process(tree, delta);
        mods::process(tree, delta);
        patch_page::process(tree);
        let Some(title) = tree.resource_mut::<Title>() else {
            return;
        };
        let delta = delta.min(LONGEST_FRAME);
        let seen = title.seen;
        title.seen = if title.is_leaving {
            (seen - delta / FADE_OUT).max(0.0)
        } else {
            (seen + delta / FADE_IN).min(1.0)
        };
        let seen = title.seen;
        let becomes_armed = seen >= 1.0 && !title.is_armed && !is_held;
        title.is_armed |= becomes_armed;
        tree.shift(
            node,
            Vec2::ZERO,
            Color::WHITE.with_alpha((seen * 255.0) as u8),
        );
        if becomes_armed && let Some(control) = tree.control(node) {
            control.untouchable = false;
        }
    }

    /// Leaving a page leads to the menu. Leaving the menu leads nowhere.
    fn unhandled_input(&mut self, tree: &mut Tree, _: NodeId, event: &InputEvent) -> bool {
        let title_page = page(tree);
        let is_open = tree
            .resource::<Title>()
            .is_some_and(|title| title.page != Page::Menu && title.is_armed);
        // The event itself is asked, so an Escape that a dialog has used does not leave the page.
        if is_open && event.is_press(Key::Escape) {
            match title_page {
                Some(Page::Load) => browse::step_back(tree),
                Some(Page::Creation) => creation::step_back(tree),
                Some(Page::Mods) => mods::leave(tree),
                Some(Page::FirstRun) => first_run::step_back(tree),
                // What goes on there is stopped with its own button.
                Some(Page::Patches) if work::goes_on(tree) => {}
                _ => super::back(tree),
            }
            return true;
        }
        false
    }
}
