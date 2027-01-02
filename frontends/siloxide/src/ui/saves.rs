// SPDX-License-Identifier: GPL-3.0-or-later
//! The pause menu, saving, and what is shown when the game is over. The page for loading is in [`browse`].

use cotoroid_frontend::session_save::save_name;
use siloxide::prelude::*;
use siloxide::ui::DialogAction;

use super::chart::Chart;
use super::kit::fitted;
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
    label(text).style("Heading").align_x(Align::Center)
}

/// A line of a small page.
pub(crate) fn choice(text: &str, act: impl Fn(&mut Tree) + 'static) -> Element<Button> {
    button(text)
        .style("Choice")
        .expand_x()
        .on_press(move |tree, _| act(tree))
}

/// The area that the party is in, under the heading.
fn place(tree: &Tree) -> Option<Element<Label>> {
    let name = &tree.resource::<Chart>()?.name;
    (!name.is_empty()).then(|| label(name).style("Faint").align_x(Align::Center))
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
        .children(place(tree))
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

/// The save to go on with: the one last loaded or written, or else the newest of the run that is over, or of any if that
/// has none yet.
fn last(tree: &mut Tree) -> Option<Saved> {
    let saves = saving::list(tree).ok()?;
    let run = saving::present_run(tree);
    saved::last_used(&saves, run.as_deref()).cloned()
}

/// How large the picture of the save to go back to is, on the page for when a game is over.
fn over_picture(tree: &Tree) -> Vec2 {
    let is_tight = browse::is_tight(tree);
    let wide = if is_tight { 17.0 } else { 26.0 } * SIZE;
    Vec2::new(wide, wide * 9.0 / 16.0)
}

/// The player has died, or a script has ended the game. The save to go back to is shown with its picture.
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
            format!("{}\n{}  |  {when}", save.name, save.place())
        },
    );
    let focused = |is_first: bool| {
        move |tree: &mut Tree, node| {
            if is_first {
                tree.defer(move |tree| tree.grab_focus(node));
            }
        }
    };
    let title = label(title)
        .style("Heading")
        .look(siloxide::ui::Style::new().text(theme::COLORS.worse))
        .align_x(Align::Center);
    let mut choices = column().gap(8.0).child(title);
    if let Some(save) = &last {
        let shot = browse::shot(tree, Some(&save.file), over_picture);
        choices = choices.child(center().child(shot));
    }
    let words = label(&words)
        .wrap(Wrap::WordSmart)
        .style("Faint")
        .text_align(Align::Center)
        .expand_x();
    let load = button("Load last save")
        .style("Primary")
        .expand_x()
        .disabled(!is_there)
        .then(focused(is_there))
        .on_press(move |tree, _| {
            if let Some(save) = &last {
                loading::load(tree, &save.file);
            }
        });
    let choices = choices
        .child(words)
        .child(load)
        .child(choice("Load...", |tree| browse::open(tree, Page::Load)).then(focused(!is_there)))
        .child(choice("Quit", ask_to_quit))
        .child(message());
    modal("Frame", NARROW, choices).name("over")
}

pub fn save(tree: &mut Tree) -> Element<Center> {
    // A game that has no save yet is offered a name.
    let area = with_play(tree, |play| play.module().map(|module| module.area.clone()));
    let name = tree
        .resource::<LastName>()
        .map(|last| last.0.clone())
        .or(area)
        .unwrap_or_default();
    let run = saving::present_run(tree);
    let mut saves = saving::list(tree).unwrap_or_default();
    saves.retain(|save| Some(&save.run) == run.as_ref());
    let words = match (&run, saves.is_empty()) {
        (None, _) => "Your first save starts a new run.",
        (_, true) => "No saves in this run yet.",
        _ => "Saves in this run (choose one to use its name again)",
    };
    let page = column()
        .gap(8.0)
        .behavior(browse::Keys)
        .then(move |tree, box_| {
            tree.add(box_, browse::as_wide_as_the_page());
            tree.add(box_, label("Save").style("Heading"));
            let columns = tree.add(box_, row().gap(2.0 * SIZE));
            let tall = fitted(column().gap(8.0).expand_x(), |tree| {
                Vec2::new(0.0, browse::list_height(tree))
            });
            let left = tree.add(columns, tall);
            let faint = "Letters, digits, spaces, - and _. The game chooses where saves go.";
            tree.add(left, label(faint).style("Faint").wrap(Wrap::WordSmart));
            let name = tree.add(
                left,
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
            tree.add(left, super::section_title(words));
            tree.add(
                left,
                scroll_down()
                    .expand()
                    .child(rows_of(run.clone(), name).expand_x()),
            );
            tree.add(left, message());
            let back = browse::back_button(|tree| open(tree, Some(Page::Pause)));
            tree.add(left, row().expand_x().child(back));
            tree.add(columns, target(run.clone(), name, store));
            tree.defer(move |tree| tree.grab_focus(name));
        });
    modal("Frame", 0.0, page).name("save page")
}

/// The saves of this run. One that is pressed gives its name to the field.
fn rows_of(run: Option<String>, name: NodeId) -> Element<Follow> {
    // Looked at again after one was renamed or deleted.
    follow(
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
    )
}

/// What is saved over if the name in the field is that of a save of this run, and the button that saves.
fn target(
    run: Option<String>,
    name: NodeId,
    store: impl Fn(&mut Tree) + Clone + 'static,
) -> Element<Column> {
    let replaced = follow(
        move |tree| {
            let typed = tree.get::<LineEdit>(name).map(|edit| edit.text().trim());
            let typed = typed.unwrap_or_default().to_lowercase();
            let changes = tree
                .resource::<browse::Changes>()
                .map_or(0, |changes| changes.0);
            (typed, changes, browse::is_tight(tree))
        },
        move |tree, (typed, _, is_short)| {
            let saves = saving::list(tree).unwrap_or_default();
            let old = saves
                .into_iter()
                .find(|save| Some(&save.run) == run.as_ref() && save.name.to_lowercase() == *typed);
            let all = column().gap(SIZE * 0.6);
            let Some(old) = old else {
                let words = "A new save. Nothing is replaced.";
                return all
                    .child(label("New save").style("Item"))
                    .child(label(words).style("Faint").wrap(Wrap::WordSmart));
            };
            all.child(browse::shot(tree, Some(&old.file), browse::picture_size))
                .child(
                    label("Saving replaces this save")
                        .style("Subheading")
                        .ellipsis(),
                )
                .child(browse::facts(&old, *is_short))
        },
    );
    let as_wide = fitted(plain().untouchable(), |tree| {
        Vec2::new(browse::picture_size(tree).x, 0.0)
    });
    column()
        .gap(SIZE * 0.6)
        .child(as_wide)
        .child(replaced)
        .child(spacer().expand_y())
        .child(
            button("Save")
                .style("Primary")
                .name("save")
                .expand_x()
                .on_press(move |tree, _| store(tree)),
        )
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
