// SPDX-License-Identifier: GPL-3.0-or-later
//! The screen that covers everything while a game is being read, and what happens once it has been.
//!
//! It goes away only when the first picture is the right one: when the content has taken the camera, or after a few
//! ticks without that. The bar follows the work, so it moves only when something is done. The numbers are those of
//! `frontends/godot/scripts/start_veil.gd`.

use cotoroid_core::world_save::UnsafeItem;
use cotoroid_frontend::session::SessionError;
use cotoroid_frontend::session_save::{
    self as saves, CheckedForward, LoadMode, SaveCheck, SaveFit,
};
use siloxide::prelude::*;

use super::{begin, failed, read, title, to_title};
use crate::area::View;
use crate::play::Play;
use crate::saving::{self, Checking, Reading, Wanted};
use crate::story::film;
use crate::ui;
use crate::ui::backdrop::{self, Bay};
use crate::ui::theme::SIZE;

/// For how many ticks a new game may have no camera of the content's, and any other.
const GRACE_NEW: u64 = 30;
const GRACE: u64 = 2;
/// The longest that the first picture is waited for, in seconds, and how many frames there have to be.
const LONGEST_WAIT: f32 = 2.0;
const FRAMES: u32 = 3;
const FADE: f32 = 0.3;
/// The longest frame that counts for that.
const LONGEST_FRAME: f32 = 0.05;
/// How fast the bar follows the work: `e` to the power of minus this is the share left of the way after a second.
const BAR_RATE: f32 = 12.0;
/// Reading an area takes about this long, in milliseconds, and beginning a new game this long before that.
const AREA_MS: f32 = 3000.0;
const NEW_GAME_MS: f32 = 1900.0;
/// How much of the bar is for the models. The rest is for the shaders.
const MODELS: f32 = 0.8;
/// Shaders that take longer than this, in seconds, are spoken of. Usually the driver or a file has them already.
const LONG_COMPILE: f32 = 1.0;
/// Above every screen, but below what the engine itself puts over them.
const LAYER: i32 = 90;

/// Whether the loading screen still hides the world, so that what is heard of it waits. It is let go when the screen begins to
/// fade. A resource of the tree.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Veiled(pub bool);

/// A film was shown over the loading screen. What is left of that is then only black: the page would flash up between the film
/// and the first picture, which many scripts let begin in black. A resource of the tree.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Blackened(bool);

/// What the screen waits for.
#[derive(Debug, Clone, Copy, PartialEq)]
enum State {
    /// It is not there.
    Away,
    /// There is work to do.
    Working,
    /// Everything is there, but the first picture may not be the right one.
    Settling {
        since: u64,
        seconds: f32,
        frames: u32,
    },
    /// How much of it can still be seen, from 1 to 0.
    Fading(f32),
}

/// Watches the threads that read a game, and shows how far they are.
#[derive(Debug)]
struct Loader {
    cover: NodeId,
    /// What is written on it.
    page: NodeId,
    bar: NodeId,
    note: NodeId,
    state: State,
    /// How much of the bar is filled, and how much of the work the reading of the save is.
    shown: f32,
    share: f32,
    /// The most models that there were still to be read.
    most: usize,
    /// The same for shaders, and for how many seconds they have been prepared.
    most_shaders: usize,
    compiled_for: f32,
    is_new: bool,
}

/// Add it once, for as long as the program runs.
pub fn spawn(tree: &mut Tree, parent: NodeId) {
    let bar = progress(0.0)
        .style("LoadBar")
        .name("bar")
        .min_size(24.0 * SIZE, 0.28 * SIZE);
    let box_ = column()
        .gap(1.5 * SIZE)
        .child(label("Loading").style("Heading").align_x(Align::Center))
        .child(bar)
        .child(
            label("")
                .style("Faint")
                .name("note")
                .wrap(Wrap::WordSmart)
                .text_align(Align::Center)
                .min_width(24.0 * SIZE),
        );
    let cover = center()
        .name("loading")
        .fill()
        .layer(LAYER)
        .hidden()
        .mouse(MouseFilter::Stop)
        // The dark bay in the lit display, so that it is no flash between two dark pictures. It fades with the cover.
        .draw(|tree, _, painter| {
            if is_black(tree) {
                let everything = painter.rect();
                painter.canvas.fill_rect(everything, Color::BLACK);
            } else {
                backdrop::paint(tree, painter, Some(Bay::EMPTY));
            }
        })
        .child(box_.name("progress"));
    let cover = tree.add(parent, cover);
    let part = |tree: &Tree, name| tree.find_anywhere(cover, name).unwrap_or(cover);
    let (bar, note) = (part(tree, "bar"), part(tree, "note"));
    let page = part(tree, "progress");
    let node = tree.spawn(parent, "loader");
    let loader = Loader {
        cover,
        page,
        bar,
        note,
        state: State::Away,
        shown: 0.0,
        share: 0.0,
        most: 0,
        most_shaders: 0,
        compiled_for: 0.0,
        is_new: true,
    };
    tree.insert_resource(Veiled::default());
    tree.insert_resource(Blackened::default());
    tree.attach(node, loader);
}

/// Whether the loading screen is only black, as a film has been shown over it.
#[must_use]
pub fn is_black(tree: &Tree) -> bool {
    tree.resource::<Blackened>().is_some_and(|black| black.0)
}

/// Whether something of the loading screen can still be seen.
#[must_use]
pub fn is_covering(tree: &Tree) -> bool {
    let cover = tree.find_anywhere(tree.root(), "loading");
    cover.is_some_and(|cover| tree.visible(cover))
}

impl Behavior for Loader {
    fn process(&mut self, tree: &mut Tree, _: NodeId, delta: f32) {
        // Nothing covers the title until it has gone.
        if title::is_fading(tree) {
            return;
        }
        finish_reading(tree);
        finish_checking(tree);
        leave_what_cannot_go_on(tree);
        self.follow(tree, delta);
    }

    /// A check can be given up. It leads to nothing that is not still there without it.
    fn input(&mut self, tree: &mut Tree, _: NodeId, event: &InputEvent) -> bool {
        if !event.is_press(Key::Escape) {
            return false;
        }
        let Some(checking) = tree.remove_resource::<Checking>() else {
            return false;
        };
        match &checking.why {
            Some(why) => failed(tree, why),
            None => let_go(tree),
        }
        true
    }
}

impl Loader {
    fn follow(&mut self, tree: &mut Tree, delta: f32) {
        self.time_shaders(tree, delta);
        let delta = delta.min(LONGEST_FRAME);
        if let Some(done) = self.work(tree) {
            if !matches!(self.state, State::Working | State::Settling { .. }) {
                self.shown = 0.0;
            }
            self.state = State::Working;
            let step = 1.0 - (-BAR_RATE * delta).exp();
            // It never goes back.
            self.shown += (done - self.shown).max(0.0) * step;
        } else {
            self.settle(tree, delta);
        }
        let veiled = Veiled(matches!(
            self.state,
            State::Working | State::Settling { .. }
        ));
        if tree.resource::<Veiled>() != Some(&veiled) {
            tree.insert_resource(veiled);
        }
        self.blacken(tree);
        self.show(tree);
    }

    /// From a film on, until there is work again.
    fn blacken(&self, tree: &mut Tree) {
        let black = match self.state {
            State::Away | State::Working => false,
            State::Settling { .. } => is_black(tree) || film::is_showing(tree),
            State::Fading(_) => is_black(tree),
        };
        if is_black(tree) != black {
            tree.insert_resource(Blackened(black));
            tree.set_visible(self.page, !black);
        }
    }

    fn time_shaders(&mut self, tree: &Tree, delta: f32) {
        let left = tree.resource::<View>().map_or(0, |view| view.compiling);
        if left == 0 {
            (self.most_shaders, self.compiled_for) = (0, 0.0);
        } else {
            self.most_shaders = self.most_shaders.max(left);
            self.compiled_for += delta;
        }
    }

    /// How much of the work is done, from 0 to 1. `None` if there is none.
    fn work(&mut self, tree: &Tree) -> Option<f32> {
        if let Some(checking) = tree.resource::<Checking>() {
            return Some(checking.fraction() as f32);
        }
        if let Some(reading) = tree.resource::<Reading>() {
            self.is_new = reading.wanted == Wanted::NewGame;
            let expected = match reading.progress.expected_ms() {
                0 => NEW_GAME_MS,
                milliseconds => milliseconds as f32,
            };
            self.share = expected / (expected + AREA_MS);
            return Some(self.share * reading.progress.fraction() as f32);
        }
        tree.resource::<Play>()?;
        let view = tree.resource::<View>()?;
        if view.ready {
            self.most = 0;
            // A race has models of its own.
            return crate::minigame::is_loading(tree).then_some(1.0);
        }
        self.most = self.most.max(view.waiting);
        let done = done(view, self.most, self.most_shaders);
        Some(self.share + (1.0 - self.share) * done)
    }

    fn settle(&mut self, tree: &Tree, delta: f32) {
        let play = tree.resource::<Play>();
        let tick = play.map_or(0, |play| play.stepper.tick().0);
        // A film holds the world and covers the screen. The wait for the first picture begins after it.
        let is_film = film::is_showing(tree)
            || play.is_some_and(|play| play.stepper.movie_current().is_some());
        self.state = match self.state {
            State::Away => State::Away,
            State::Working => {
                self.shown = 1.0;
                State::Settling {
                    since: tick,
                    seconds: 0.0,
                    frames: 0,
                }
            }
            State::Settling { .. } if is_film => State::Settling {
                since: tick,
                seconds: 0.0,
                frames: 0,
            },
            State::Settling {
                since,
                seconds,
                frames,
            } => {
                let grace = if self.is_new { GRACE_NEW } else { GRACE };
                let is_right = play.is_none_or(|play| {
                    play.stepper.dialogue_active()
                        || play.stepper.minigame_open()
                        || tick.saturating_sub(since) >= grace
                });
                if (is_right || seconds >= LONGEST_WAIT) && frames >= FRAMES {
                    // The next area of the same game has no opening to wait for.
                    (self.is_new, self.share) = (false, 0.0);
                    State::Fading(1.0)
                } else {
                    State::Settling {
                        since,
                        seconds: seconds + delta,
                        frames: frames + 1,
                    }
                }
            }
            State::Fading(left) if left > delta / FADE => State::Fading(left - delta / FADE),
            State::Fading(_) => State::Away,
        };
    }

    fn show(&self, tree: &mut Tree) {
        let is_there = self.state != State::Away;
        if tree.visible(self.cover) != is_there {
            tree.set_visible(self.cover, is_there);
        }
        if !is_there {
            return;
        }
        let left = match self.state {
            State::Fading(left) => left,
            _ => 1.0,
        };
        let tint = Color::WHITE.with_alpha((left * 255.0) as u8);
        tree.shift(self.cover, Vec2::ZERO, tint);
        let filter = if left < 1.0 {
            MouseFilter::Ignore
        } else {
            MouseFilter::Stop
        };
        if let Some(control) = tree.control(self.cover)
            && control.mouse != filter
        {
            control.mouse = filter;
        }
        let shown = f64::from(self.shown);
        if tree
            .get::<Progress>(self.bar)
            .is_some_and(|bar| bar.range.value != shown)
            && let Some(bar) = tree.get_mut::<Progress>(self.bar)
        {
            bar.range.value = shown;
        }
        let note = if tree.resource::<Checking>().is_some() {
            "Checking how the save fits your content. Esc to cancel.".to_owned()
        } else if self.compiled_for > LONG_COMPILE {
            let left = tree.resource::<View>().map_or(0, |view| view.compiling);
            shader_note(left, self.most_shaders)
        } else {
            String::new()
        };
        if tree
            .get::<Label>(self.note)
            .is_some_and(|label| label.text != note)
            && let Some(label) = tree.get_mut::<Label>(self.note)
        {
            label.text = note;
        }
    }
}

/// How much of an area is there, from 0 to 1, if there were at most so many models and shaders to wait for.
fn done(view: &View, most_models: usize, most_shaders: usize) -> f32 {
    let part = |left: usize, most: usize| match most {
        0 => 0.0,
        most => 1.0 - left as f32 / most as f32,
    };
    MODELS * part(view.waiting, most_models) + (1.0 - MODELS) * part(view.compiling, most_shaders)
}

fn shader_note(left: usize, most: usize) -> String {
    let done = most.saturating_sub(left);
    format!("Preparing shaders, {done} of {most}. This takes longer the first time.")
}

/// Play what has been read, or find out why it could not be.
fn finish_reading(tree: &mut Tree) {
    if !tree.resource::<Reading>().is_some_and(Reading::is_done) {
        return;
    }
    let Some(reading) = tree.remove_resource::<Reading>() else {
        return;
    };
    let wanted = reading.wanted.clone();
    let result = reading.finish();
    match (result, wanted) {
        (Ok(session), wanted) => {
            if let Err(error) = begin(tree, session) {
                to_title(tree, &format!("The game could not begin: {error}"));
                return;
            }
            if let Wanted::Save(file, LoadMode::BringForward) = wanted {
                let note = saving::save_forward_copy(tree, &file);
                log::info!("content: {note}");
                if let Some(play) = tree.resource_mut::<Play>() {
                    let known = &mut play.content_note;
                    if !known.is_empty() {
                        known.push(' ');
                    }
                    known.push_str(&note);
                }
            }
        }
        (Err(error), Wanted::Save(file, LoadMode::Exact)) => check(tree, &file, Some(error)),
        (Err(error), _) => failed(tree, &error),
    }
}

/// Load a save by its name in the list. What was made with other content is checked before.
pub fn load(tree: &mut Tree, file: &str) {
    if tree.resource::<Reading>().is_some() || tree.resource::<Checking>().is_some() {
        return;
    }
    let is_other =
        saving::place(tree).and_then(|config| saves::made_with_other_content(&config, file));
    match is_other {
        Ok(true) => check(tree, file, None),
        // What is wrong with it is said when it is read.
        _ => load_as(tree, file, LoadMode::Exact, None),
    }
}

fn load_as(tree: &mut Tree, file: &str, mode: LoadMode, checked: Option<CheckedForward>) {
    let reading = saving::place(tree).and_then(|config| Reading::save(config, file, mode, checked));
    match reading {
        Ok(reading) => read(tree, reading),
        Err(error) => failed(tree, &error),
    }
}

/// Find out how a save fits the content that is there now. `why` is said if that leaves nothing to choose.
fn check(tree: &mut Tree, file: &str, why: Option<SessionError>) {
    match saving::place(tree).and_then(|config| Checking::start(config, file, why)) {
        Ok(checking) => {
            tree.insert_resource(checking);
            // The game that goes on waits, as it does while a save is read.
            if let Some(play) = tree.resource_mut::<Play>() {
                play.stepper.set_inventory_open(true);
            }
        }
        Err(error) => failed(tree, &error),
    }
}

/// Nothing was loaded after all: the game that waited goes on, unless a page is open over it.
fn let_go(tree: &mut Tree) {
    let is_page = ui::page(tree).is_some();
    if let Some(play) = tree.resource_mut::<Play>() {
        play.stepper.set_inventory_open(is_page);
    }
}

fn finish_checking(tree: &mut Tree) {
    if !tree.resource::<Checking>().is_some_and(Checking::is_done) {
        return;
    }
    let Some(checking) = tree.remove_resource::<Checking>() else {
        return;
    };
    let (file, why) = (checking.file.clone(), checking.why.clone());
    match (checking.finish(), why) {
        (Ok((check, checked)), why) if needs_choice(&check) => {
            // Something has to be there behind the question.
            if why.is_some() && tree.resource::<Play>().is_none() {
                title::show(tree, "");
            }
            ask(tree, file, &check, checked);
        }
        (_, Some(why)) => failed(tree, &why),
        (Ok(_), None) => load_as(tree, &file, LoadMode::Exact, None),
        (Err(error), None) => failed(tree, &error),
    }
}

/// Whether the save was made with other content, so that the player has to say what to do.
fn needs_choice(check: &SaveCheck) -> bool {
    matches!(check.fit, SaveFit::Forward(_) | SaveFit::Unsafe(_))
}

/// Why a save cannot be brought forward, for the player.
fn in_words(item: &UnsafeItem) -> String {
    let UnsafeItem { kind, name, why } = item;
    match kind.as_str() {
        "dialogue" => {
            "You saved during a conversation that the current content changes.".to_owned()
        }
        "program" => format!(
            "A script that was waiting to resume when you saved ({name}) is different in the current content."
        ),
        "nwscript" => {
            "The current content changes the game's engine-action table (nwscript.nss).".to_owned()
        }
        "module" => {
            format!("It needs the area {name}, which is not in the current content.")
        }
        "spawn kit" => {
            format!("A party member's template ({name}) is missing from the current content.")
        }
        _ => format!("{kind} `{name}`: {why}"),
    }
}

/// What the player is asked, and what each button does.
fn question(check: &SaveCheck) -> (String, Vec<(&'static str, LoadMode)>) {
    let (saved, current) = (&check.saved_with, &check.current);
    let mut choices = Vec::new();
    let mut text = match &check.fit {
        SaveFit::Forward(report) => {
            choices.push(("Bring forward", LoadMode::BringForward));
            let count = report.changed.len();
            let items = if count == 1 { "item" } else { "items" };
            format!(
                "This save was made with other content ({saved}). Bring it forward onto your current content ({current})? \
                 {count} {items} changed: {}.",
                report.summary()
            )
        }
        SaveFit::Unsafe(items) => {
            let why = items.first().map(in_words).unwrap_or_default();
            format!(
                "This save was made with other content ({saved}) and cannot be brought forward onto your current content \
                 ({current}). {why}"
            )
        }
        _ => String::new(),
    };
    match &check.own {
        Ok(_) => {
            let profile = saved.split(',').next().unwrap_or_default();
            let own = if profile.ends_with("-modded") {
                "Load with its mods"
            } else {
                "Load without mods"
            };
            choices.push((own, LoadMode::OwnContent));
        }
        Err(why) if matches!(check.fit, SaveFit::Unsafe(_)) => {
            text += &format!(" It cannot be loaded on its own content either: {why}");
        }
        Err(_) => {}
    }
    (text, choices)
}

/// Ask the player what to do with a save that was made with other content.
fn ask(tree: &mut Tree, file: String, check: &SaveCheck, checked: Option<CheckedForward>) {
    let (text, choices) = question(check);
    let mut asked = dialog("Other content").text(&text).cancel("Cancel");
    let mut names = choices.into_iter();
    let first = names.next();
    if let Some((name, _)) = first {
        asked = asked.confirm(name);
    }
    let own = names.next().map(|(name, mode)| {
        asked = std::mem::replace(&mut asked, dialog("")).action(name, "own");
        mode
    });
    let other = file.clone();
    let mut checked = checked;
    asked
        .on_confirm(move |tree, _| {
            if let Some((_, mode)) = first {
                load_as(tree, &file, mode, checked.take());
            }
        })
        .on(|tree, _, _: &Canceled| let_go(tree))
        .on(move |tree, _, _: &DialogAction| {
            if let Some(mode) = own {
                load_as(tree, &other, mode, None);
            }
        })
        .open(tree);
}

/// A game whose earlier modules cannot be read can neither be saved nor go back there, so it ends as if the save could
/// not be read at all.
fn leave_what_cannot_go_on(tree: &mut Tree) {
    let failure = tree.resource::<Play>().and_then(|play| {
        play.kept_failure()
            .map(|(file, why)| (file.to_owned(), why.to_owned()))
    });
    let Some((file, why)) = failure else { return };
    let why = format!("Load failed: {why}");
    crate::leave_game(tree);
    if file.is_empty() {
        title::show(tree, &why);
    } else {
        title::show(tree, "");
        check(tree, &file, Some(SessionError(why)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bar_goes_on_while_shaders_are_prepared() {
        let at = |waiting, compiling| {
            let view = View {
                waiting,
                compiling,
                ..View::default()
            };
            done(&view, 10, if waiting == 0 { 40 } else { 0 })
        };
        let steps = [at(10, 0), at(5, 0), at(0, 40), at(0, 20), at(0, 1)];
        assert!(steps.is_sorted_by(|a, b| a < b), "{steps:?}");
        assert!((steps[2] - MODELS).abs() < 1e-6 && steps[4] < 1.0);
    }

    #[test]
    fn the_note_counts_what_is_prepared() {
        let note = shader_note(28, 40);
        assert!(note.starts_with("Preparing shaders, 12 of 40."), "{note}");
    }
}
