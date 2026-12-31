// SPDX-License-Identifier: GPL-3.0-or-later
//! The steps that find the games: the first, and the second for those who turn it on.

use std::path::{Path, PathBuf};
use std::task::Poll;

use siloxide::app::{Answer, FileDialog};
use siloxide::prelude::*;
use siloxide::ui::Style;

use super::pages::{buttons, first, frame, go_button, item, lines};
use super::sheet::Sheet;
use super::{FirstRun, Step, change, finish, go, installed, say, second, small};
use crate::menu::folder;
use crate::menu::setup::model::{self, Candidate, Scan};
use crate::menu::setup::{self, words};
use crate::ui::theme::{COLORS, SIZE};

/// A folder that the player is asked for. A resource of the tree.
#[derive(Debug)]
struct Folder {
    answer: Answer<Option<PathBuf>>,
    is_second: bool,
}

/// Look for the game of this step.
pub fn look(tree: &mut Tree) {
    let Some(is_second) = tree
        .resource::<FirstRun>()
        .map(|run| run.step == Step::Second)
    else {
        return;
    };
    let found = setup::with(tree, |setup| {
        if is_second {
            setup.scan_k2()
        } else {
            Ok(setup.scan())
        }
    });
    let (scan, problem) = match found {
        Ok(found) => (model::read(found), None),
        Err(error) => (
            Scan {
                suggested: -1,
                ..Scan::default()
            },
            Some((error, COLORS.worse)),
        ),
    };
    change(tree, |run| {
        run.found[usize::from(is_second)] = Some(scan);
        run.note = problem;
    });
}

/// Let the player show where the game is.
fn ask_for_folder(tree: &mut Tree, is_second: bool) {
    let game = if is_second { " II" } else { "" };
    let dialog = FileDialog {
        title: format!("Choose the Knights of the Old Republic{game} folder"),
        ..FileDialog::default()
    };
    let answer = folder::ask(tree, &dialog, move |tree, path| {
        take_folder(tree, path, is_second);
    });
    if let Some(answer) = answer {
        tree.insert_resource(Folder { answer, is_second });
    }
}

/// Take the answer, once it is there.
pub fn listen(tree: &mut Tree) {
    let Some(folder) = tree.resource_mut::<Folder>() else {
        return;
    };
    let is_second = folder.is_second;
    let Poll::Ready(answer) = folder.answer.poll() else {
        return;
    };
    tree.remove_resource::<Folder>();
    if let Some(path) = answer {
        take_folder(tree, &path, is_second);
    }
}

fn take_folder(tree: &mut Tree, path: &Path, is_second: bool) {
    let picked = setup::with(tree, |setup| {
        if is_second {
            setup.pick_folder_k2(path)
        } else {
            setup.pick_folder(path)
        }
    });
    match picked {
        Ok(picked) => {
            let candidate: Candidate = model::read(picked);
            let text = format!("Using {}.", candidate.path);
            change(tree, |run| {
                let found = &mut run.found[usize::from(is_second)];
                found.get_or_insert_default().add(candidate);
                run.note = Some((text, COLORS.better));
            });
        }
        Err(error) => say(tree, error, COLORS.worse),
    }
}

/// Play this one.
fn choose(tree: &mut Tree, path: &str, is_second: bool) {
    let chosen = setup::with(tree, |setup| {
        if is_second {
            setup.choose_k2(Path::new(path))
        } else {
            setup.choose(Path::new(path))
        }
    });
    if let Err(error) = chosen {
        say(tree, error, COLORS.worse);
        return;
    }
    change(tree, |run| {
        // Everything after this depends on it.
        if is_second {
            run.is_second_built = false;
        } else {
            run.returns = false;
            run.is_first_built = false;
            run.saves = None;
            run.ticked.clear();
        }
    });
    let next = if is_second {
        Step::Patches
    } else {
        Step::Second
    };
    go(tree, next);
}

/// A game that was found, with a button to take it.
fn game(candidate: &Candidate, is_suggested: bool, is_second: bool) -> Element<Panel> {
    let is_usable = candidate.check.ok && candidate.patch_problem.is_none();
    let mut texts = column()
        .gap(0.1 * SIZE)
        .expand_x()
        .child(
            label(&candidate.path)
                .wrap(Wrap::WordSmart)
                .look(Style::new().text(Color::WHITE)),
        )
        .child(small(
            &words::candidate(candidate, is_second),
            crate::ui::theme::COLORS.text_2,
        ));
    if let Some(problem) = &candidate.patch_problem {
        texts = texts.child(small(problem, COLORS.worse));
    } else if is_suggested {
        texts = texts.child(label("Suggested").style("SmallGold"));
    }
    let path = candidate.path.clone();
    let mut take = button(if is_usable { "Use this" } else { "Unusable" })
        .style(if is_suggested { "Primary" } else { "Choice" })
        .name("use")
        .label(&format!("Use {path}"))
        .align_y(Align::Center)
        .disabled(!is_usable)
        .on_press(move |tree, _| choose(tree, &path, is_second));
    if is_suggested && is_usable {
        take = first(take);
    }
    item(row().gap(0.8 * SIZE).child(texts).child(take), is_suggested)
}

fn list(scan: &Scan, is_second: bool) -> Element<Column> {
    let suggested = scan.suggested();
    let games = scan.candidates.iter().enumerate();
    let games = games.map(|(at, candidate)| game(candidate, suggested == Some(at), is_second));
    column()
        .name("games")
        .gap(0.4 * SIZE)
        .expand_x()
        .children(games)
}

pub fn find(tree: &mut Tree) -> Sheet {
    let run = tree.resource::<FirstRun>();
    let Some(scan) = run.and_then(|run| run.found[0].clone()) else {
        return looking(
            "Find the game",
            "Looking for Knights of the Old Republic on Steam, GOG, the retail install and the usual folders.",
        );
    };
    let mut page = frame(
        "Find the game",
        "Pick the copy you want to play. Cotoroid reads it and never changes it.",
    );
    page = if scan.candidates.is_empty() {
        let text = "No copy was found automatically. Choose the folder that holds chitin.key (or swkotor.exe).";
        page.child(small(text, COLORS.worse))
    } else {
        page.child(list(&scan, false))
    };
    page.children(lines(tree)).foot(buttons([
        go_button("Back", Step::Welcome),
        go_button("Search again", Step::Find),
        folder_button(false, scan.suggested().is_none()),
    ]))
}

fn looking(heading: &str, about: &str) -> Sheet {
    let text = label("Looking...").look(Style::new().text(COLORS.label));
    frame(heading, about).child(text.name("looking"))
}

fn folder_button(is_second: bool, is_first: bool) -> Element<Button> {
    let button = button("Choose folder...")
        .style("Choice")
        .on_press(move |tree, _| ask_for_folder(tree, is_second));
    if is_first { first(button) } else { button }
}

/// The tick that turns the second game on.
fn turn_on(second: &model::SecondGame) -> Element<Column> {
    let is_on = second.on;
    let tick = check_box("Turn on KotOR II")
        .on_if(is_on)
        .disabled(!second.can_change)
        .on_press(move |tree, _| {
            let turned = setup::with(tree, |setup| setup.set_k2_enabled(!is_on));
            tree.defer(move |tree| {
                go(tree, Step::Second);
                if let Err(error) = turned {
                    say(tree, error, COLORS.worse);
                }
            });
        });
    let why = (!second.can_change)
        .then(|| second.why.clone())
        .flatten()
        .map(|why| small(&why, crate::ui::theme::COLORS.text_2));
    column().gap(0.3 * SIZE).child(tick).children(why)
}

/// Go on without the second game, or with it.
fn leave(tree: &mut Tree) {
    let returns = tree.resource::<FirstRun>().is_some_and(|run| run.returns);
    let step = if returns && !super::has_second(tree) {
        Step::Done
    } else {
        Step::Patches
    };
    go(tree, step);
}

pub fn second_game(tree: &mut Tree) -> Sheet {
    let state = second(tree);
    let run = tree.resource::<FirstRun>();
    let only_second = run.is_some_and(|run| run.only_second);
    let scan = run.and_then(|run| run.found[1].clone());
    let heading = if only_second {
        "KotOR II"
    } else {
        "KotOR II (experimental)"
    };
    let go_on = |text: &str, is_ready: bool| {
        button(text)
            .style("Primary")
            .disabled(!is_ready)
            .on_press(|tree, _| leave(tree))
    };
    if !state.on {
        return frame(
            heading,
            "Optional. Cotoroid can also play Knights of the Old Republic II - The Sith Lords, if you own it. It is less \
             tested than KotOR I: expect bugs.",
        )
        .child(turn_on(&state))
        .child(small(
            "You can change this later in Settings, under Game files.",
            crate::ui::theme::COLORS.text_2,
        ))
        .children(lines(tree))
        .foot(buttons([
            go_button("Back", Step::Find),
            first(go_on("Continue", true)),
        ]));
    }
    let Some(scan) = scan else {
        return looking(
            heading,
            "Looking for Knights of the Old Republic II - The Sith Lords on Steam, GOG, the retail install and the usual \
             folders.",
        );
    };
    let about = if only_second {
        "Pick the copy you want to play. Cotoroid reads it and never changes it; the next page helps you install TSLRCM \
         and K2CP. KotOR I stays as it is."
    } else {
        "Optional. Pick the copy you want to play. Cotoroid reads it and never changes it; the next page helps you install \
         TSLRCM and K2CP."
    };
    let mut page = frame(heading, about);
    if !only_second {
        page = page.child(turn_on(&state));
    }
    let chosen = installed(tree, true);
    if chosen.chosen {
        page = page.child(super::pages::fact("Chosen", &chosen.root, &chosen.profile));
    }
    page = if scan.candidates.is_empty() {
        let or = if only_second {
            ""
        } else {
            ", or skip KotOR II"
        };
        let text = format!(
            "No copy was found automatically. Choose the folder that holds swkotor2.exe{or}."
        );
        page.child(small(&text, COLORS.worse))
    } else {
        page.child(list(&scan, true))
    };
    let back = if only_second {
        button("Cancel")
            .style("Choice")
            .on_press(|tree, _| finish(tree))
    } else {
        go_button("Back", Step::Find)
    };
    let go_on = if chosen.chosen || only_second {
        go_on("Continue", chosen.chosen)
    } else if scan.suggested().is_some() {
        // The game that was found is what the page is for.
        go_on("Skip KotOR II", true).style("Choice")
    } else {
        go_on("Skip KotOR II", true)
    };
    page.children(lines(tree)).foot(buttons([
        back,
        go_button("Search again", Step::Second),
        folder_button(true, scan.suggested().is_none()),
        go_on,
    ]))
}
