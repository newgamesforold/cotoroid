// SPDX-License-Identifier: GPL-3.0-or-later
//! The pause menu, saving and loading, and what is shown when the game is over.

use siloxide::prelude::*;

use super::{Page, Screens, close_button, complain, hud, modal, open, with_play, workspace};
use crate::play::Play;
use crate::saving::{self, QUICK, Reading};

pub fn pause() -> Element<Center> {
    let continue_ = button("Resume")
        .style("Primary")
        .on_press(|tree, _| open(tree, None));
    let choices = column()
        .gap(8.0)
        .min_width(300.0)
        .child(
            label("Paused")
                .uppercase()
                .style("Heading")
                .align_x(Align::Center),
        )
        .child(continue_)
        .child(hud::page_button("Save", Page::Save))
        .child(hud::page_button("Load", Page::Load))
        .child(
            button("Quit")
                .style("Choice")
                .on_press(|tree, _| ask_to_quit(tree)),
        );
    modal("Frame", 340.0, choices).name("pause")
}

fn ask_to_quit(tree: &mut Tree) {
    let sure = dialog("Quit?")
        .text("What happened since the last save is lost.")
        .confirm("Quit")
        .cancel("Stay");
    sure.on_confirm(|tree, _| tree.exit()).open(tree);
}

/// The player has died, or a script has ended the game.
pub fn over() -> Element<Center> {
    let choices = follow(
        |tree| {
            tree.resource::<Play>()
                .is_some_and(|play| play.stepper.player_dead())
        },
        |_, is_dead| {
            let title = if *is_dead {
                "You have fallen"
            } else {
                "The end"
            };
            column()
                .gap(8.0)
                .min_width(300.0)
                .child(
                    label(title)
                        .uppercase()
                        .style("Heading")
                        .align_x(Align::Center),
                )
                .child(
                    button("Load last save")
                        .style("Primary")
                        .on_press(|tree, _| load_last(tree, |_| true)),
                )
                .child(hud::page_button("Load", Page::Load))
                .child(
                    button("Quit")
                        .style("Choice")
                        .on_press(|tree, _| tree.exit()),
                )
        },
    );
    modal("Alarm", 340.0, column().child(choices)).name("over")
}

pub fn save(tree: &mut Tree) -> Element<Center> {
    // A game that has no save yet is offered a name.
    let name = tree
        .resource::<Play>()
        .and_then(Play::module)
        .map(|module| module.area.clone())
        .unwrap_or_default();
    let choices = column().gap(8.0).min_width(420.0).then(move |tree, box_| {
        tree.add(
            box_,
            label("Save")
                .uppercase()
                .style("Heading")
                .align_x(Align::Center),
        );
        let name = tree.add(
            box_,
            line_edit()
                .name("name")
                .label("Name of the save")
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
        let deeds = row()
            .gap(8.0)
            .child(spacer())
            .child(hud::page_button("Back", Page::Pause))
            .child(
                button("Save")
                    .style("Primary")
                    .name("save")
                    .on_press(move |tree, _| store(tree)),
            );
        tree.add(box_, message());
        tree.add(box_, deeds);
    });
    modal("Frame", 460.0, choices).name("save page")
}

fn message() -> Element<Follow> {
    follow(
        |tree| {
            tree.resource::<Screens>()
                .map(|screens| screens.message.clone())
                .unwrap_or_default()
        },
        |_, text| {
            label(text)
                .wrap(Wrap::WordSmart)
                .min_width(400.0)
                .style("Error")
        },
    )
}

fn ask_to_save(tree: &mut Tree, name: String) {
    match with_play(tree, |play| Some(saving::exists(play, &name))) {
        Some(Ok(true)) => {
            let text = format!("There is a save called “{name}”.");
            let sure = dialog("Replace it?")
                .text(&text)
                .confirm("Replace")
                .cancel("Keep");
            sure.on_confirm(move |tree, _| write(tree, &name))
                .open(tree);
        }
        Some(Ok(false)) => write(tree, &name),
        Some(Err(error)) => complain(tree, error),
        None => {}
    }
}

fn write(tree: &mut Tree, name: &str) {
    match with_play(tree, |play| Some(saving::save(play, name))) {
        Some(Err(error)) => complain(tree, error),
        _ => {
            hud::tell(tree, "Game saved");
            open(tree, None);
        }
    }
}

/// Save without asking for anything.
pub fn quick_save(tree: &mut Tree) {
    let text = match with_play(tree, |play| Some(saving::save(play, QUICK))) {
        Some(Err(error)) => format!("Not saved: {error}"),
        _ => "Game saved".to_owned(),
    };
    hud::tell(tree, &text);
}

pub fn quick_load(tree: &mut Tree) {
    load_last(tree, |name| name == QUICK);
}

/// Load the newest save that this program can read and whose name is wanted.
fn load_last(tree: &mut Tree, is_wanted: impl Fn(&str) -> bool) {
    let found = with_play(tree, |play| Some(saving::list(play)));
    match found {
        Some(Ok(saves)) => {
            match saves
                .iter()
                .find(|save| save.refusal.is_empty() && is_wanted(&save.name))
            {
                Some(save) => start(tree, &save.file),
                None => hud::tell(tree, "There is no such save"),
            }
        }
        Some(Err(error)) => hud::tell(tree, &error.to_string()),
        None => {}
    }
}

/// Begin to read a save. The game goes on with it once that is done.
fn start(tree: &mut Tree, file: &str) {
    if tree.resource::<Reading>().is_some() {
        return;
    }
    match with_play(tree, |play| Some(Reading::start(play, file))) {
        Some(Ok(reading)) => _ = tree.insert_resource(reading),
        Some(Err(error)) => complain(tree, error),
        None => {}
    }
}

/// Go on with a save that has been read.
pub fn finish(tree: &mut Tree) {
    if !tree.resource::<Reading>().is_some_and(Reading::is_done) {
        return;
    }
    let Some(reading) = tree.remove_resource::<Reading>() else {
        return;
    };
    match reading.finish() {
        Ok(session) => {
            with_play(tree, |play| play.replace(session));
            open(tree, None);
        }
        // The game that is being played stays as it is.
        Err(error) => complain(tree, error),
    }
}

pub fn load(tree: &mut Tree) -> Element<Panel> {
    let beside = row()
        .expand_x()
        .child(spacer())
        .child(hud::page_button("Back", Page::Pause))
        .child(close_button());
    let saves = with_play(tree, |play| Some(saving::list(play)));
    let list: Child = match saves {
        Some(Ok(saves)) if saves.is_empty() => {
            label("There are no saves yet.").style("Faint").into()
        }
        Some(Ok(saves)) => {
            let rows = saves.into_iter().map(|save| {
                let header = save.header.as_ref();
                let when = header
                    .and_then(|header| header.saved_at.clone())
                    .unwrap_or_default();
                let place = header.map(|header| header.area.clone()).unwrap_or_default();
                let mut words = column().expand_x().child(
                    row()
                        .gap(12.0)
                        .child(label(&save.name).expand_x())
                        .child(label(&place).style("Faint"))
                        .child(label(&when.replace(['T', 'Z'], " ")).style("Faint")),
                );
                if !save.refusal.is_empty() {
                    words = words.child(
                        label(&save.refusal)
                            .wrap(Wrap::WordSmart)
                            .style("Error")
                            .expand_x(),
                    );
                }
                button_box(words)
                    .style("Line")
                    .name(&save.file)
                    .label(&save.name)
                    .expand_x()
                    .disabled(!save.refusal.is_empty())
                    .on_press(move |tree, _| start(tree, &save.file))
            });
            scroll_down()
                .expand()
                .child(column().gap(4.0).expand_x().children(rows))
                .into()
        }
        Some(Err(error)) => label(&error.to_string())
            .wrap(Wrap::WordSmart)
            .style("Error")
            .into(),
        None => plain().into(),
    };
    workspace("Load", beside, list).name("load page")
}
