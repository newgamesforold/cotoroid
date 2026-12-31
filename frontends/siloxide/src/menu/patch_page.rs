// SPDX-License-Identifier: GPL-3.0-or-later
//! What there is to do about the patches of the community and the converted files (ADR-0064), one thing at a time. The
//! texts are those of `frontends/godot/scripts/patch_page.gd`. Cotoroid never goes online for a patch: the player
//! downloads it from its own page.

use std::path::PathBuf;
use std::task::Poll;

use siloxide::app::{Answer, System};
use siloxide::prelude::*;

use super::first_run::ask_for_files;
use super::setup::model::{Notice, PatchStatus, Progress};
use super::setup::words::Line;
use super::setup::{self, work};
use super::title::{self, Page, Title, cards};
use crate::ui::theme::{COLORS, SIZE};

const WIDTH: f32 = 40.0 * SIZE;

/// What the page knows besides what the title does. A resource of the tree, once it is needed.
#[derive(Debug, Default)]
struct State {
    note: Option<Line>,
    files: Vec<PathBuf>,
    asked: Option<Answer<Vec<PathBuf>>>,
}

fn state<R>(tree: &mut Tree, act: impl FnOnce(&mut State) -> R) -> R {
    let mut state = tree.remove_resource::<State>().unwrap_or_default();
    let result = act(&mut state);
    tree.insert_resource(state);
    result
}

fn say(tree: &mut Tree, text: impl Into<String>, color: Color) {
    let line = (text.into(), color);
    state(tree, |state| state.note = Some(line));
}

fn status(tree: &Tree) -> PatchStatus {
    tree.resource::<Title>()
        .map(|title| title.cards.status.clone())
        .unwrap_or_default()
}

/// The page over the title.
pub fn screen(tree: &mut Tree) -> Element<Center> {
    state(tree, |state| state.note = None);
    let content = follow(
        |tree| {
            let note = tree
                .resource::<State>()
                .and_then(|state| state.note.clone());
            (status(tree), note, work::goes_on(tree))
        },
        |_, (status, note, works)| {
            if *works {
                work::page()
            } else {
                page(status, note.as_ref())
            }
        },
    );
    center().fill().child(
        panel()
            .style("Frame")
            .name("patch page")
            .min_width(WIDTH)
            .child(content),
    )
}

fn frame(heading: &str) -> Element<Column> {
    column()
        .gap(0.5 * SIZE)
        .child(label(heading).style("Heading").wrap(Wrap::WordSmart))
        .child(separator(Axis::X))
}

fn text(text: &str) -> Element<Label> {
    label(text).wrap(Wrap::WordSmart)
}

fn small(words: &str, color: Color) -> Element<Label> {
    text(words)
        .style("Faint")
        .look(siloxide::ui::Style::new().text(color))
}

fn later(text: &str) -> Element<Button> {
    button(text)
        .style("Choice")
        .on_press(|tree, _| title::open(tree, Page::Menu))
}

fn primary(text: &str, act: impl Fn(&mut Tree) + 'static) -> Element<Button> {
    button(text)
        .style("Primary")
        .on_press(move |tree, _| act(tree))
        .then(|tree, node| tree.defer(move |tree| tree.grab_focus(node)))
}

fn foot(buttons: Vec<Element<Button>>) -> Element<Flow> {
    flow()
        .gap(0.5 * SIZE, 0.4 * SIZE)
        .align_x(Align::End)
        .children(buttons)
}

fn page(status: &PatchStatus, note: Option<&Line>) -> Element<Column> {
    let note = note.map(|line| small(&line.0, line.1).name("note"));
    if status.rebuild && status.unbuilt {
        return frame("Build the game data")
            .child(text(
                "Cotoroid's game data is not built yet, and it has to be before you can play.",
            ))
            .child(small(
                "Cotoroid converts the game's models, textures and sounds once, into its own folder. This is the long \
                 step. You can cancel; building again continues where it stopped.",
                COLORS.text_2,
            ))
            .children(note)
            .child(foot(vec![later("Later"), primary("Build now", build)]));
    }
    if status.rebuild {
        let found = status.patches.iter().map(|patch| {
            let version = match &patch.version {
                _ if !patch.in_folder && !patch.in_mod_list => "Not installed",
                Some(version) => version,
                None => "Installed, version unknown",
            };
            row()
                .child(label(&patch.title).expand_x())
                .child(label(version).style("Ordinary"))
        });
        return frame("Update game data")
            .child(text(
                "The patches changed since Cotoroid last prepared its data. Found now:",
            ))
            .children(found)
            .child(small(
                "Cotoroid prepares the changed files before you play. Your saves are kept, but a game begun before the \
                 change may not load with it: start a new one.",
                COLORS.text_2,
            ))
            .children(note)
            .child(foot(vec![later("Later"), primary("Update now", build)]));
    }
    match &status.notice {
        Some(notice) => about(status, notice, note),
        None => frame("The community patches")
            .child(text("Nothing to do."))
            .child(foot(vec![later("Close")])),
    }
}

/// A patch that is missing, or there twice.
fn about(status: &PatchStatus, notice: &Notice, note: Option<Element<Label>>) -> Element<Column> {
    let page = frame(&notice.heading).child(text(&notice.text));
    let mut buttons = vec![later("Later")];
    if !notice.key.is_empty() {
        buttons.push(
            button("Don't show again")
                .style("Choice")
                .on_press(|tree, _| {
                    cards::dismiss(tree);
                    let is_gone = status_is_silent(tree);
                    if is_gone {
                        title::open(tree, Page::Menu);
                    }
                }),
        );
    }
    let get = format!("Get {}", notice.title);
    let url = notice.url.clone();
    let browse = move |tree: &mut Tree| super::first_run::browse_to(tree, &url);
    if notice.kind == "double" {
        buttons.push(primary("Open Mods", super::mods::open));
        return page.children(note).child(foot(buttons));
    }
    if notice.add {
        let title = notice.title.clone();
        buttons.push(
            button(&get)
                .style("Choice")
                .on_press(move |tree, _| browse(tree)),
        );
        buttons.push(primary("Add the download", move |tree| {
            state(tree, |state| state.files.clear());
            ask(tree, &title);
        }));
        return page.children(note).child(foot(buttons));
    }
    let game = if status.game == "k2" {
        "KotOR II"
    } else {
        "KotOR I"
    };
    let folder = if status.installer_root.is_empty() {
        &status.root
    } else {
        &status.installer_root
    };
    let wine = status.wine.then(|| {
        let text = "That is how Windows programs write your folder. A copy from the Steam Workshop is not used.";
        small(text, COLORS.text_2)
    });
    let copied = folder.clone();
    buttons.push(
        button("Copy KotOR path")
            .style("Choice")
            .on_press(move |tree, _| {
                let system = tree.resource::<System>();
                match system.map(|system| system.clipboard().set_text(&copied)) {
                    Some(Err(error)) => {
                        say(tree, format!("It cannot be copied: {error}"), COLORS.worse)
                    }
                    _ => say(tree, "The KotOR path is copied.", COLORS.better),
                }
            }),
    );
    buttons.push(
        button("I have installed it")
            .style("Choice")
            .on_press(|tree, _| title::reload(tree, "")),
    );
    buttons.push(primary(&get, browse));
    page.child(small(
        &format!("Run its installer on your {game} folder:"),
        COLORS.text_2,
    ))
    .child(small(folder, COLORS.label).name("folder"))
    .children(wine)
    .child(small(
        "When it has finished, choose I have installed it.",
        COLORS.text_2,
    ))
    .children(note)
    .child(foot(buttons))
}

fn status_is_silent(tree: &Tree) -> bool {
    let status = status(tree);
    status.notice.is_none() && !status.rebuild
}

fn ask(tree: &mut Tree, title: &str) {
    let answer = ask_for_files(tree, title, take);
    state(tree, |state| state.asked = answer);
}

/// Take the files that the player chose, once there are any.
pub fn process(tree: &mut Tree) {
    let Some(state) = tree.resource_mut::<State>() else {
        return;
    };
    let Some(Poll::Ready(answer)) = state.asked.as_mut().map(Answer::poll) else {
        return;
    };
    state.asked = None;
    take(tree, answer);
}

fn take(tree: &mut Tree, answer: Vec<PathBuf>) {
    let count = state(tree, |state| {
        state.files.extend(answer);
        state.files.len()
    });
    let title = status(tree).notice.unwrap_or_default().title;
    match count {
        0 => {}
        1 => super::first_run::ask_for_hotfix(tree, &title, apply, |tree| {
            let title = status(tree).notice.unwrap_or_default().title;
            ask(tree, &title);
        }),
        _ => apply(tree),
    }
}

/// Apply the patch from what was chosen.
fn apply(tree: &mut Tree) {
    let files = state(tree, |state| std::mem::take(&mut state.files));
    let notice = status(tree).notice.unwrap_or_default();
    let title = &notice.title;
    match setup::with(tree, |setup| setup.add_patch(&notice.patch, &files)) {
        Ok(()) => work::begin(tree, &format!("Applying {title}"), "", |tree, progress| {
            if went_well(tree, progress) {
                title::reload(tree, "");
            }
        }),
        Err(error) => say(
            tree,
            format!("{title} was not added: {error}."),
            COLORS.worse,
        ),
    }
}

/// Convert the files that have changed, or all if there are none yet.
pub fn build(tree: &mut Tree) {
    if work::goes_on(tree) {
        return;
    }
    state(tree, |state| state.note = None);
    let heading = if status(tree).unbuilt {
        "Building the game data"
    } else {
        "Updating game data"
    };
    match setup::with(tree, |setup| setup.start_rebuild()) {
        Ok(()) => work::begin(tree, heading, "", |tree, progress| {
            if !went_well(tree, progress) {
                return;
            }
            // With mods the changed files are no more than what these are applied to.
            if super::mods::is_in_use(tree) {
                super::mods::apply_over_patches(tree);
                return;
            }
            match setup::with(tree, |setup| setup.rebuild_done()) {
                Ok(_) => title::reload(tree, ""),
                Err(error) => say(tree, error, COLORS.worse),
            }
        }),
        Err(error) => say(
            tree,
            format!("The build could not start: {error}"),
            COLORS.worse,
        ),
    }
}

/// Whether that ended as it should. If not, it is said why.
fn went_well(tree: &mut Tree, progress: &Progress) -> bool {
    match progress.state.as_str() {
        "done" => return true,
        "failed" => say(tree, progress.message.clone(), COLORS.worse),
        _ => say(tree, "Cancelled.", COLORS.text_2),
    }
    false
}
