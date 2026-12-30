// SPDX-License-Identifier: GPL-3.0-or-later
//! The pause menu, saving, and what is shown when the game is over. The page for loading is in [`browse`].

use cotoroid_frontend::session_save::save_name;
use siloxide::prelude::*;
use siloxide::ui::DialogAction;

use super::{Page, Screens, complain, hud, modal, open, with_play};
use crate::menu::{loading, report, to_title};
use crate::play::Play;
use crate::saved::{self, Saved};
use crate::saving::{self, QUICK};
use theme::SIZE;

pub mod browse;

pub use browse::page as load;

use super::theme;

/// How wide the small pages are.
const NARROW: f32 = 28.0 * SIZE;

/// What the player has typed on the page for saving, for the next time.
#[derive(Debug, Default)]
struct LastName(String);

pub(crate) fn heading(text: &str) -> Element<Label> {
    label(text)
        .uppercase()
        .style("Heading")
        .align_x(Align::Center)
}

/// A line of a small page.
pub(crate) fn choice(text: &str, act: impl Fn(&mut Tree) + 'static) -> Element<Button> {
    button(text)
        .style("Choice")
        .expand_x()
        .on_press(move |tree, _| act(tree))
}

pub fn pause(tree: &Tree) -> Element<Center> {
    // A race or a turret cannot be saved.
    let in_minigame = tree
        .resource::<Play>()
        .is_some_and(|play| play.stepper.minigame_open());
    let first = button("Resume")
        .style("Primary")
        .expand_x()
        .on_press(|tree, _| open(tree, None))
        .then(|tree, node| tree.defer(move |tree| tree.grab_focus(node)));
    let choices = column()
        .gap(8.0)
        .child(heading("Paused"))
        .child(first)
        .child(choice("Save", |tree| open(tree, Some(Page::Save))).disabled(in_minigame))
        .child(choice("Load", |tree| browse::open(tree, Page::Load)))
        .child(choice("Settings", |tree| open(tree, Some(Page::Settings))))
        .child(choice("Report a problem", report::open))
        .child(choice("Quit", ask_to_quit));
    modal("Frame", NARROW, choices).name("pause")
}

/// Leave the game, for the title or altogether.
pub fn ask_to_quit(tree: &mut Tree) {
    dialog("Quit")
        .text("Return to the main menu? Progress since the last save is lost.")
        .confirm("Main menu")
        .action("Quit to desktop", "desktop")
        .cancel("Back")
        .width(NARROW)
        .on_confirm(|tree, _| to_title(tree, ""))
        .on(|tree, _, _: &DialogAction| tree.exit())
        .open(tree);
}

/// The newest save to go on with: one of the run that is over, or of any if that has none yet.
fn last(tree: &mut Tree) -> Option<Saved> {
    let saves = saving::list(tree).ok()?;
    let run = saving::present_run(tree);
    saved::newest(&saves, run.as_deref()).cloned()
}

/// The player has died, or a script has ended the game.
pub fn over(tree: &mut Tree) -> Element<Center> {
    let is_dead = with_play(tree, |play| play.stepper.player_dead());
    let title = if is_dead {
        "You have fallen."
    } else {
        "The game is over."
    };
    let last = last(tree);
    let is_there = last.is_some();
    let words = last.as_ref().map_or_else(
        || "(no save to load)".to_owned(),
        |save| {
            let when = saved::when(save.modified);
            format!("{}  |  {}  |  {when}", save.name, save.place())
        },
    );
    let focused = |is_first: bool| {
        move |tree: &mut Tree, node| {
            if is_first {
                tree.defer(move |tree| tree.grab_focus(node));
            }
        }
    };
    let choices = column()
        .gap(8.0)
        .child(
            label(title)
                .style("Heading")
                .look(siloxide::ui::Style::new().text(theme::ERROR))
                .align_x(Align::Center),
        )
        .child(
            button("Load last save")
                .style("Primary")
                .expand_x()
                .disabled(!is_there)
                .then(focused(is_there))
                .on_press(move |tree, _| {
                    if let Some(save) = &last {
                        loading::load(tree, &save.file);
                    }
                }),
        )
        .child(
            label(&words)
                .wrap(Wrap::WordSmart)
                .style("Faint")
                .expand_x(),
        )
        .child(choice("Load...", |tree| browse::open(tree, Page::Load)).then(focused(!is_there)))
        .child(choice("Quit", ask_to_quit))
        .child(message());
    modal("Alarm", NARROW, choices).name("over")
}

pub fn save(tree: &mut Tree) -> Element<Center> {
    // A game that has no save yet is offered a name.
    let place = with_play(tree, |play| play.module().map(|module| module.area.clone()));
    let name = tree
        .resource::<LastName>()
        .map(|last| last.0.clone())
        .or(place)
        .unwrap_or_default();
    let run = saving::present_run(tree);
    let mut saves = saving::list(tree).unwrap_or_default();
    saves.retain(|save| Some(&save.run) == run.as_ref());
    let words = match (&run, saves.is_empty()) {
        (None, _) => "Your first save starts a new run.",
        (_, true) => "No saves in this run yet.",
        _ => "Saves in this run (choose one to use its name again)",
    };
    let choices = column()
        .gap(8.0)
        .behavior(browse::Keys)
        .then(move |tree, box_| {
            tree.add(box_, heading("Save"));
            let faint = "Letters, digits, spaces, - and _. The game chooses where saves go.";
            tree.add(box_, label(faint).style("Faint"));
            let name = tree.add(
                box_,
                line_edit()
                    .name("name")
                    .label("Name of the save")
                    .placeholder("save name")
                    .text(&name)
                    .max_length(64)
                    .expand_x(),
            );
            let store = move |tree: &mut Tree| {
                let name = tree
                    .get::<LineEdit>(name)
                    .map(|edit| edit.text().to_owned())
                    .unwrap_or_default();
                ask_to_save(tree, name);
            };
            tree.on(name, move |tree, _, _: &TextSubmitted| store(tree));
            tree.add(box_, super::section_title(words));
            // Looked at again after one was renamed or deleted.
            let run = run.clone();
            let rows = follow(
                |tree| {
                    tree.resource::<browse::Changes>()
                        .map_or(0, |changes| changes.0)
                },
                move |tree, _| {
                    let mut saves = saving::list(tree).unwrap_or_default();
                    saves.retain(|save| Some(&save.run) == run.as_ref());
                    let rows = saves.into_iter().map(|save| {
                        let again = save.name.clone();
                        let line = browse::line(&save)
                            .name(&save.file)
                            .on_press(move |tree, _| {
                                if let Some(edit) = tree.get_mut::<LineEdit>(name) {
                                    edit.set_text(&again);
                                }
                            });
                        browse::save_row(line, &save)
                    });
                    column().gap(4.0).expand_x().children(rows)
                },
            );
            tree.add(
                box_,
                scroll_down()
                    .min_height(browse::list_height(tree))
                    .child(rows.expand_x()),
            );
            tree.add(box_, message());
            let deeds = row()
                .gap(8.0)
                .child(
                    button("Save")
                        .style("Primary")
                        .name("save")
                        .expand_x()
                        .on_press(move |tree, _| store(tree)),
                )
                .child(choice("Back", |tree| open(tree, Some(Page::Pause))));
            tree.add(box_, deeds);
            tree.defer(move |tree| tree.grab_focus(name));
        });
    modal("Frame", browse::width(tree, 0.0), choices).name("save page")
}

/// What did not work.
pub(super) fn message() -> Element<Follow> {
    follow(
        |tree| {
            tree.resource::<Screens>()
                .map(|screens| screens.message.clone())
                .unwrap_or_default()
        },
        |_, text| -> Child {
            if text.is_empty() {
                return plain().into();
            }
            label(text)
                .wrap(Wrap::WordSmart)
                .style("Error")
                .expand_x()
                .into()
        },
    )
}

fn ask_to_save(tree: &mut Tree, name: String) {
    match with_play(tree, |play| Some(saving::exists(play, &name))) {
        Some(Ok(true)) => {
            let text = format!("A save named '{}' already exists.", name.trim());
            let sure = dialog("Overwrite save?")
                .text(&text)
                .confirm("Overwrite")
                .cancel("Cancel");
            sure.on_confirm(move |tree, _| write(tree, &name))
                .open(tree);
        }
        Some(Ok(false)) => write(tree, &name),
        Some(Err(error)) => complain(tree, error),
        None => {}
    }
}

fn write(tree: &mut Tree, name: &str) {
    match saving::save(tree, name) {
        Err(error) => complain(tree, error),
        Ok(()) => {
            hud::tell(tree, "Game saved");
            tree.insert_resource(LastName(save_name(name).unwrap_or_default()));
            open(tree, None);
        }
    }
}

/// Save without asking for anything.
pub fn quick_save(tree: &mut Tree) {
    let text = match saving::save(tree, QUICK) {
        Err(error) => format!("Not saved: {error}"),
        Ok(()) => "Game saved".to_owned(),
    };
    hud::tell(tree, &text);
}

/// Load the quick save of this run.
pub fn quick_load(tree: &mut Tree) {
    let run = tree
        .resource::<Play>()
        .and_then(|play| play.save_origin.run.clone())
        .unwrap_or_default();
    let found = saving::list(tree).map(|saves| {
        let is_it = |save: &&Saved| save.name == QUICK && save.run == run && save.can_load();
        saves.iter().find(is_it).map(|save| save.file.clone())
    });
    match found {
        Ok(Some(file)) => loading::load(tree, &file),
        Ok(None) => hud::tell(tree, "This run has no quick save"),
        Err(error) => hud::tell(tree, &error.to_string()),
    }
}
