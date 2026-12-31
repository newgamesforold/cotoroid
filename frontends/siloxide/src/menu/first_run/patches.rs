// SPDX-License-Identifier: GPL-3.0-or-later
//! The step with the patches of the community: which are there, where to get the others, and applying those whose
//! installers do not run here. The folders are looked at again every few seconds, so that an installer that has finished
//! is noticed.

use std::path::PathBuf;
use std::task::Poll;

use siloxide::app::{Answer, FileDialog, System};
use siloxide::prelude::*;
use siloxide::ui::file_chooser;

use super::pages::{first, frame, go_button, item, lines};
use super::sheet::Sheet;
use super::{FirstRun, Step, browse_to, change, copy, go, next, say, second, small};
use crate::menu::folder;
use crate::menu::setup::model::{self, Patch, PatchedGame, Patches, Progress};
use crate::menu::setup::{self, words, work};
use crate::ui::theme::{COLORS, SIZE};

/// The files that a patch is downloaded as.
const ARCHIVES: [&str; 3] = ["zip", "7z", "rar"];
/// How often the folders are looked at, in seconds.
const AGAIN: f32 = 3.0;

/// Files that the player is asked for.
#[derive(Debug)]
pub struct Asked(Answer<Vec<PathBuf>>);

/// Ask for one or more files: in the system's window, or in one that a gamepad can use for those who hold one. That one calls
/// `then` with the files.
pub fn ask_for_files(
    tree: &mut Tree,
    title: &str,
    then: fn(&mut Tree, Vec<PathBuf>),
) -> Option<Answer<Vec<PathBuf>>> {
    let dialog = archives(title);
    if folder::is_with_pad(tree) {
        let chooser = file_chooser(&dialog.title).kind("Archives", &ARCHIVES);
        let chooser = match dialog.folder {
            Some(folder) => chooser.folder(folder),
            None => chooser,
        };
        chooser
            .many()
            .on_choose(move |tree, _, files| then(tree, files.to_vec()))
            .open(tree);
        return None;
    }
    let system = tree.resource_mut::<System>()?;
    Some(system.pick_files(&dialog))
}

/// The kinds of files that a patch is downloaded as.
fn archives(title: &str) -> FileDialog {
    let kinds = ARCHIVES.map(str::to_owned).to_vec();
    FileDialog {
        title: format!("Choose the {title} download"),
        folder: downloads(),
        kinds: vec![("Archives".to_owned(), kinds)],
        ..FileDialog::default()
    }
}

/// Where browsers put what they download, on most computers.
fn downloads() -> Option<PathBuf> {
    let home = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    let folder = PathBuf::from(std::env::var_os(home)?).join("Downloads");
    folder.is_dir().then_some(folder)
}

/// Look at the folders. The page is only built again if something is different, or if it `has_to` be.
pub fn look(tree: &mut Tree, has_to: bool) {
    let only_second = tree
        .resource::<FirstRun>()
        .is_some_and(|run| run.only_second);
    let found = setup::with(tree, |setup| {
        if only_second {
            setup.setup_patches_for(Some(cotoroid_resources::GameId::K2))
        } else {
            setup.setup_patches()
        }
    });
    let found: Result<Patches, String> = found.map(model::read);
    let Some(run) = tree.resource_mut::<FirstRun>() else {
        return;
    };
    run.looked = 0.0;
    if has_to || run.patches != found {
        run.patches = found;
        run.changes += 1;
    }
}

pub fn process(tree: &mut Tree, delta: f32) {
    super::games::listen(tree);
    let is_working = work::goes_on(tree);
    let Some(run) = tree.resource_mut::<FirstRun>() else {
        return;
    };
    if run.step != Step::Patches || is_working {
        return;
    }
    run.looked += delta;
    let is_time = run.looked >= AGAIN;
    if let Some(Asked(answer)) = &mut run.asked {
        if let Poll::Ready(answer) = answer.poll() {
            run.asked = None;
            take(tree, answer);
        }
    } else if is_time {
        look(tree, false);
    }
}

fn ask_for_file(tree: &mut Tree, patch: (String, String)) {
    let title = patch.1.clone();
    if let Some(run) = tree.resource_mut::<FirstRun>() {
        run.patch = patch;
    }
    let answer = ask_for_files(tree, &title, take);
    if let Some(run) = tree.resource_mut::<FirstRun>() {
        run.asked = answer.map(Asked);
    }
}

fn take(tree: &mut Tree, answer: Vec<PathBuf>) {
    let Some(run) = tree.resource_mut::<FirstRun>() else {
        return;
    };
    run.downloads.extend(answer);
    let (count, title) = (run.downloads.len(), run.patch.1.clone());
    match count {
        0 => {}
        // A hotfix has to go in together with its patch, which not everybody knows.
        1 => ask_for_hotfix(tree, &title, apply, |tree| {
            let patch = tree.resource::<FirstRun>().map(|run| run.patch.clone());
            ask_for_file(tree, patch.unwrap_or_default());
        }),
        _ => apply(tree),
    }
}

/// Ask whether there is a second file. Either that is asked for, or it goes on without.
pub fn ask_for_hotfix(tree: &mut Tree, title: &str, go_on: fn(&mut Tree), ask: fn(&mut Tree)) {
    dialog(title)
        .text("If the patch's page lists a hotfix, add that file too, so that both are applied together.")
        .confirm("There is no hotfix")
        .action("Add the hotfix", "hotfix")
        .cancel("Cancel")
        .on_confirm(move |tree, _| go_on(tree))
        .on(move |tree, _, _: &siloxide::ui::DialogAction| ask(tree))
        .open(tree);
}

/// Apply the patch from what was chosen.
fn apply(tree: &mut Tree) {
    let Some(run) = tree.resource_mut::<FirstRun>() else {
        return;
    };
    let files = std::mem::take(&mut run.downloads);
    let (patch, title) = run.patch.clone();
    match setup::with(tree, |setup| setup.add_patch(&patch, &files)) {
        Ok(()) => work::begin(
            tree,
            &format!("Applying {title}"),
            "Cotoroid applies it to its own copy. Your game folder stays as it is.",
            applied,
        ),
        Err(error) => say(
            tree,
            format!("{title} was not added: {error}."),
            COLORS.worse,
        ),
    }
}

fn applied(tree: &mut Tree, progress: &Progress) {
    look(tree, true);
    let title = tree.resource::<FirstRun>().map(|run| run.patch.1.clone());
    match progress.state.as_str() {
        "done" => {}
        "cancelled" => say(tree, progress.message.clone(), COLORS.text_2),
        _ if progress.message.is_empty() => {
            let title = title.unwrap_or_default();
            say(tree, format!("{title} was not applied."), COLORS.worse);
        }
        _ => say(tree, progress.message.clone(), COLORS.worse),
    }
}

fn line(patch: &Patch) -> Element<Panel> {
    let color = if patch.is_in() {
        COLORS.better
    } else {
        COLORS.worse
    };
    let text = format!("{}: {}", patch.title, words::patch(patch));
    let texts = column()
        .gap(0.1 * SIZE)
        .expand_x()
        .child(
            label(&text)
                .wrap(Wrap::WordSmart)
                .look(siloxide::ui::Style::new().text(color)),
        )
        .child(small(&patch.why, COLORS.text_2));
    let mut all = row().gap(0.8 * SIZE).child(texts);
    if patch.state == "missing" {
        let url = patch.url.clone();
        all = all.child(
            button(&format!("Get {}", patch.title))
                .style("Choice")
                .align_y(Align::Center)
                .on_press(move |tree, _| browse_to(tree, &url)),
        );
        if patch.add {
            let own = (patch.patch.clone(), patch.title.clone());
            all = all.child(
                button("Add the download")
                    .style("Choice")
                    .align_y(Align::Center)
                    .on_press(move |tree, _| {
                        change(tree, |run| run.downloads.clear());
                        ask_for_file(tree, own.clone());
                    }),
            );
        }
    }
    item(all, false)
}

/// The folder of a game, with a button to copy it as long as an installer has to be told.
fn folder(game: &PatchedGame) -> Element<Panel> {
    let is_wanted = game.problem.is_some()
        || (game.patches.iter()).any(|patch| !patch.is_in() && !patch.by_download);
    let copies = is_wanted.then(|| {
        let folder = game.installer_root.clone();
        button("Copy KotOR path")
            .style("Choice")
            .align_y(Align::Center)
            .on_press(move |tree, _| {
                let text = "KotOR path copied. Paste it into the patch's installer.";
                say(tree, text, COLORS.better);
                copy(tree, &folder);
            })
    });
    let text = small(&game.root, COLORS.text_2).align_y(Align::Center);
    item(row().gap(0.8 * SIZE).child(text).children(copies), false)
}

pub fn page(tree: &mut Tree) -> Sheet {
    let back = {
        let second = second(tree);
        let has_second = second.on || second.can_change;
        go_button("Back", if has_second { Step::Second } else { Step::Find })
    };
    let Some(run) = tree.resource::<FirstRun>() else {
        return Sheet::new("", "");
    };
    let heading = "Community patches";
    let foot = row().gap(0.6 * SIZE).align_x(Align::End);
    let patches = match &run.patches {
        Ok(patches) => patches.clone(),
        Err(error) => {
            let go_on = button("Continue")
                .style("Primary")
                .on_press(|tree, _| leave(tree));
            return frame(heading, "")
                .child(small(error, COLORS.worse))
                .foot(foot.child(back).child(first(go_on)));
        }
    };
    let mut page = frame(heading, &words::about_patches(&patches));
    let all_in = words::patches_are_in(&patches);
    if !all_in.is_empty() {
        page = page.child(label(&all_in).style("Name").name("patches are in"));
    }
    for game in &patches.games {
        let problem = game
            .problem
            .as_ref()
            .map(|problem| small(problem, COLORS.worse));
        page = page
            .child(label(&game.title).style("Subheading"))
            .child(folder(game))
            .children(problem)
            .children(game.patches.iter().map(line));
    }
    let to_do = words::patches_to_do(&patches);
    page = page
        .children(lines(tree))
        .children(to_do.iter().map(|line| small(&line.0, line.1)));
    let looks = words::by_hand(&patches) > 0 || patches.blocked;
    let again = looks.then(|| {
        let again = button("I have installed it")
            .style("Choice")
            .on_press(|tree, _| {
                change(tree, |run| run.note = None);
                look(tree, true);
            });
        if patches.blocked { first(again) } else { again }
    });
    let text = match patches.missing {
        0 => "Continue",
        1 => "Continue without it",
        _ => "Continue without them",
    };
    let go_on = button(text)
        .style("Primary")
        .disabled(patches.blocked)
        .on_press(|tree, _| leave(tree));
    let go_on = if patches.blocked { go_on } else { first(go_on) };
    page.foot(foot.child(back).children(again).child(go_on))
}

fn leave(tree: &mut Tree) {
    let only_second = tree
        .resource::<FirstRun>()
        .is_some_and(|run| run.only_second);
    // The files and the saves of a second game are looked at once it is played.
    let step = if only_second {
        Step::Space
    } else {
        next(tree, Step::Files)
    };
    go(tree, step);
}
