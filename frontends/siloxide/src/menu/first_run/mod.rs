// SPDX-License-Identifier: GPL-3.0-or-later
//! The first setup (ADR-0061): it finds the player's games, waits while they install the patches of the community, and
//! converts the files of the games once. Everything it does is `cotoroid_frontend::setup_ctl`'s; the steps, the texts and
//! their order are those of `frontends/godot/scripts/first_run.gd`.
//!
//! The same pages can also only add the second game later: then there are just the step that finds it, its patches, its
//! files, and a last page.

mod games;
mod pages;
mod patches;
mod saves;

pub use patches::{ask_for_files, ask_for_hotfix};

use std::collections::BTreeSet;

use cotoroid_frontend::game_files::are_live;
use siloxide::prelude::*;

use super::setup::model::{self, Installed, OriginalSaves, Override, Patches, Progress, Scan};
use super::setup::words::Line;
use super::setup::{self, work};
use super::title;
use crate::ui::theme::{COLORS, SIZE};
use crate::ui::{backdrop, framed};

/// A page of the setup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Welcome,
    Find,
    /// The second game, which nobody needs.
    Second,
    Patches,
    Files,
    Saves,
    Space,
    Graphics,
    Done,
    /// The last page if only the second game was added.
    Added,
}

/// The setup while it is on the screen. A resource of the tree.
#[derive(Debug)]
struct FirstRun {
    step: Step,
    /// Counts everything that changes what is to be seen.
    changes: u64,
    /// The games that were found, first and second. Nothing as long as nobody has looked.
    found: [Option<Scan>; 2],
    /// Frames until the search for games begins, so that the page says before that it does.
    looks_in: Option<u32>,
    note: Option<Line>,
    patches: Result<Patches, String>,
    /// How long ago the folders were looked at, in seconds.
    looked: f32,
    /// The files that a patch is to be applied from.
    downloads: Vec<std::path::PathBuf>,
    /// The name and the title of that patch.
    patch: (String, String),
    asked: Option<patches::Asked>,
    files: Override,
    shows_skipped: bool,
    saves: Option<Result<OriginalSaves, String>>,
    ticked: BTreeSet<String>,
    after_import: Vec<Line>,
    /// Why the files were not converted.
    failure: String,
    is_first_built: bool,
    is_second_built: bool,
    builds_second: bool,
    /// The preset of the graphics, once it was offered.
    preset: Option<&'static str>,
    /// This step was opened from the last page and leads back there.
    returns: bool,
    only_second: bool,
}

/// Whether the setup has to run before there can be a title: only for a program that was started as it is.
pub fn is_needed(tree: &mut Tree) -> bool {
    let options = super::options(tree);
    if options.config.is_some() && !options.first_run {
        return false;
    }
    let (is_needed, why, note) = setup::with(tree, |setup| {
        let is_needed = setup.needs_setup();
        let note = setup.saves_note().map(str::to_owned);
        (is_needed, setup.reason().to_owned(), note)
    });
    log::info!("the setup is needed: {is_needed} ({why})");
    if let Some(note) = note {
        log::info!("saves: {note}");
    }
    is_needed
}

/// Begin with the first page.
pub fn begin(tree: &mut Tree) {
    start(tree, false);
}

/// Only add the second game.
pub fn add_second(tree: &mut Tree) {
    start(tree, true);
}

fn start(tree: &mut Tree, only_second: bool) {
    tree.insert_resource(FirstRun {
        step: Step::Welcome,
        changes: 0,
        found: [None, None],
        looks_in: None,
        note: None,
        patches: Ok(Patches::default()),
        looked: 0.0,
        downloads: Vec::new(),
        patch: (String::new(), String::new()),
        asked: None,
        files: Override::default(),
        shows_skipped: false,
        saves: None,
        ticked: BTreeSet::new(),
        after_import: Vec::new(),
        failure: String::new(),
        is_first_built: false,
        is_second_built: false,
        builds_second: false,
        preset: None,
        returns: false,
        only_second,
    });
    if only_second {
        go(tree, Step::Second);
    }
    title::open(tree, title::Page::FirstRun);
}

/// Leave the setup: the title begins again with what there is now.
fn finish(tree: &mut Tree) {
    tree.remove_resource::<FirstRun>();
    // A tool's own configuration goes on to be the one that counts.
    if super::options(tree).config.is_none()
        && let Ok(file) = setup::with(tree, |setup| setup.paths_file())
        && file.is_file()
        && let Some(program) = tree.resource_mut::<super::Program>()
    {
        program.options.config = Some(file);
        program.options.first_run = false;
    }
    title::reload(tree, "");
}

fn change(tree: &mut Tree, act: impl FnOnce(&mut FirstRun)) {
    if let Some(run) = tree.resource_mut::<FirstRun>() {
        act(run);
        run.changes += 1;
    }
}

fn say(tree: &mut Tree, text: impl Into<String>, color: Color) {
    let line = (text.into(), color);
    change(tree, |run| run.note = Some(line));
}

/// Whether the second game is turned on, and whether that can be changed here.
fn second(tree: &mut Tree) -> model::SecondGame {
    model::read(setup::with(tree, |setup| setup.k2_setting()))
}

fn installed(tree: &mut Tree, is_second: bool) -> Installed {
    model::read(setup::with(tree, |setup| {
        if is_second {
            setup.install_k2()
        } else {
            setup.install()
        }
    }))
}

fn has_second(tree: &mut Tree) -> bool {
    second(tree).on && installed(tree, true).chosen
}

/// Open a page. One that has nothing to say leads on to the next.
fn go(tree: &mut Tree, step: Step) {
    let mut step = step;
    loop {
        let has_something = match step {
            Step::Second => {
                let second = second(tree);
                second.on || second.can_change
            }
            Step::Files => {
                let files = setup::with(tree, |setup| setup.override_summary());
                let files: Override = files.map(model::read).unwrap_or_default();
                let is_there = !files.is_empty();
                change(tree, |run| run.files = files);
                is_there
            }
            Step::Saves => {
                saves::look(tree);
                let run = tree.resource::<FirstRun>();
                match run.and_then(|run| run.saves.as_ref()) {
                    Some(Ok(found)) => !found.saves.is_empty(),
                    _ => true,
                }
            }
            _ => true,
        };
        if has_something {
            break;
        }
        step = match step {
            Step::Second => Step::Patches,
            Step::Files => next(tree, Step::Saves),
            _ => next(tree, Step::Space),
        };
    }
    change(tree, |run| {
        run.step = step;
        run.note = None;
        run.looks_in = None;
        if step == Step::Done {
            run.returns = false;
        }
    });
    match step {
        Step::Find => search(tree),
        Step::Second if second(tree).on => search(tree),
        Step::Patches => patches::look(tree, true),
        // It takes seconds, so nobody has to be asked. If it fails, the page says so.
        Step::Space if are_live() => prepare(tree),
        _ => {}
    }
}

/// The step after this one, or the last page if that is where the player came from.
fn next(tree: &Tree, step: Step) -> Step {
    let returns = tree.resource::<FirstRun>().is_some_and(|run| run.returns);
    if returns { Step::Done } else { step }
}

/// Look for games, once the page says so.
fn search(tree: &mut Tree) {
    change(tree, |run| {
        let is_second = run.step == Step::Second;
        run.found[usize::from(is_second)] = None;
        run.looks_in = Some(2);
    });
}

/// Whether the program can be left from here.
pub fn can_quit(tree: &Tree) -> bool {
    tree.resource::<FirstRun>()
        .is_some_and(|run| !run.only_second)
}

/// Go back a page, or ask whether to leave.
pub fn step_back(tree: &mut Tree) {
    let only_second = tree
        .resource::<FirstRun>()
        .is_some_and(|run| run.only_second);
    // Adding a game has its own ways back to the title.
    if !only_second {
        ask_to_quit(tree);
    }
}

fn ask_to_quit(tree: &mut Tree) {
    let is_chosen = installed(tree, false).chosen;
    let run = tree.resource::<FirstRun>();
    let is_built = run.is_some_and(|run| run.is_first_built);
    let is_importing = run.is_some_and(|run| run.step == Step::Saves);
    let text = match () {
        () if work::goes_on(tree) && is_importing => {
            "The import stops. Saves already imported are kept."
        }
        () if work::goes_on(tree) => {
            "The preparation stops. What is missing then is prepared while you play."
        }
        () if is_built => "Your game is ready to play the next time you open Cotoroid.",
        () if is_chosen => {
            "Your game folder is remembered. Your saved games and graphics are under Settings."
        }
        () => "Setup is not finished. It starts again the next time you open Cotoroid.",
    };
    dialog("Quit Cotoroid?")
        .text(text)
        .confirm("Continue setup")
        .action("Quit", "quit")
        .on(|tree, _, _: &siloxide::ui::DialogAction| {
            work::cancel(tree);
            tree.exit();
        })
        .open(tree);
}

/// What the setup does by itself in every frame.
pub fn process(tree: &mut Tree, delta: f32) {
    let Some(run) = tree.resource_mut::<FirstRun>() else {
        return;
    };
    match run.looks_in {
        Some(0) => {
            run.looks_in = None;
            games::look(tree);
        }
        Some(frames) => run.looks_in = Some(frames - 1),
        None => {}
    }
    patches::process(tree, delta);
}

/// Convert the files of the game that has not been.
fn prepare(tree: &mut Tree) {
    let run = tree.resource::<FirstRun>();
    let is_second = run.is_some_and(|run| run.only_second || run.is_first_built);
    build(tree, is_second);
}

/// Convert the files of a game.
fn build(tree: &mut Tree, is_second: bool) {
    let begun = setup::with(tree, |setup| {
        if is_second {
            setup.start_build_k2()
        } else {
            setup.start_build()
        }
    });
    if let Err(error) = begun {
        let what = if is_second { "KotOR II build" } else { "build" };
        change(tree, |run| {
            run.failure = format!("Cannot start the {what}: {error}");
            run.step = Step::Space;
        });
        return;
    }
    change(tree, |run| {
        run.failure.clear();
        run.builds_second = is_second;
    });
    let (heading, about) = if is_second {
        (
            "Preparing KotOR II",
            "The largest textures of KotOR II are converted once.",
        )
    } else {
        (
            "Preparing the game",
            "The largest textures are converted once. Everything else is read from the game's own files.",
        )
    };
    work::begin(tree, heading, about, built);
}

fn built(tree: &mut Tree, progress: &Progress) {
    let Some(run) = tree.resource::<FirstRun>() else {
        return;
    };
    let (is_second, only_second) = (run.builds_second, run.only_second);
    if progress.state != "done" {
        let failure = match progress.state.as_str() {
            "cancelled" => "Cancelled. Preparing it again continues where this stopped.",
            _ if progress.message.is_empty() => "It failed.",
            _ => &progress.message,
        };
        change(tree, |run| failure.clone_into(&mut run.failure));
        return;
    }
    if let Some(encoder) = progress
        .result
        .get("encoder")
        .and_then(|name| name.as_str())
    {
        log::info!("the pictures were converted with {encoder}");
    }
    // The title must not ask for the same again.
    let game = if is_second { "k2" } else { "k1" };
    if let Err(error) = setup::with(tree, |setup| setup.built(game)) {
        log::warn!("that the files were converted is not written down: {error}");
    }
    change(tree, |run| {
        run.is_first_built |= !is_second;
        run.is_second_built |= is_second;
    });
    if only_second {
        go(tree, Step::Added);
    } else if !is_second && has_second(tree) {
        build(tree, true);
    } else {
        go(tree, Step::Graphics);
    }
}

/// The page that is open, or the work that goes on.
pub fn screen(tree: &mut Tree) -> Element<Plain> {
    let only_second = tree
        .resource::<FirstRun>()
        .is_some_and(|run| run.only_second);
    let heading = if only_second {
        "Add KotOR II"
    } else {
        "Set up Cotoroid"
    };
    let mut top = row().child(label(heading).style("Heading").expand_x());
    if !only_second {
        top = top.child(
            button("Quit")
                .style("Choice")
                .name("quit setup")
                .on_press(|tree, _| ask_to_quit(tree)),
        );
    }
    let content = follow(
        |tree| {
            let changes = tree.resource::<FirstRun>().map(|run| run.changes);
            (changes, work::goes_on(tree))
        },
        |tree, (_, works)| {
            if *works {
                work::page()
            } else {
                pages::page(tree)
            }
        },
    );
    plain()
        .name("setup")
        .hold_focus()
        .mouse(MouseFilter::Stop)
        .draw(|tree, _, painter| {
            // The title is not to shine through.
            let everything = painter.rect();
            painter.canvas.fill_rect(everything, Color::BLACK);
            backdrop::paint(tree, painter, None);
        })
        .child(
            framed(column(), 1.5 * SIZE)
                .child(top)
                .child(
                    center()
                        .expand()
                        .child(panel().style("Frame").min_width(40.0 * SIZE).child(content)),
                )
                .child(crate::ui::hints::foot()),
        )
}

/// A line in small letters, over as many lines as it needs.
fn small(text: &str, color: Color) -> Element<Label> {
    label(text)
        .style("Faint")
        .look(siloxide::ui::Style::new().text(color))
        .wrap(Wrap::WordSmart)
        .expand_x()
}

/// Copy a text and say so.
fn copy(tree: &mut Tree, text: &str) {
    let system = tree.resource::<siloxide::app::System>();
    let copied = system.map(|system| system.clipboard().set_text(text));
    if let Some(Err(error)) = copied {
        say(tree, format!("It cannot be copied: {error}"), COLORS.worse);
    }
}

/// Show an address in the browser.
pub fn browse_to(tree: &mut Tree, address: &str) {
    if let Some(system) = tree.resource_mut::<siloxide::app::System>()
        && let Err(error) = system.open_address(address)
    {
        log::warn!("the browser does not open: {error}");
        say(
            tree,
            format!("Open {address} in your browser."),
            COLORS.text_2,
        );
    }
}
