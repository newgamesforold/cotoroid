// SPDX-License-Identifier: GPL-3.0-or-later
//! The step that brings over the saves of the original game, which are only read.

use std::path::PathBuf;

use siloxide::prelude::*;

use super::pages::{first, frame, item, lines};
use super::{FirstRun, Step, change, go, next, say, small};
use crate::menu::setup::model::{self, OriginalSave, Progress};
use crate::menu::setup::{self, words, work};
use crate::ui::theme::{COLORS, SIZE};

/// How high the list is at the most.
const LIST: f32 = 16.0 * SIZE;

/// Look which saves there are, unless that is known.
pub fn look(tree: &mut Tree) {
    let is_known = tree
        .resource::<FirstRun>()
        .is_none_or(|run| run.saves.is_some());
    if is_known {
        return;
    }
    let found = setup::with(tree, |setup| setup.original_saves()).map(model::read);
    if let Some(run) = tree.resource_mut::<FirstRun>() {
        run.saves = Some(found);
    }
}

fn line(save: &OriginalSave, is_ticked: bool) -> Element<Panel> {
    let name = save.name.as_deref().unwrap_or(&save.folder_name);
    let mut texts = column().gap(0.1 * SIZE).expand_x().child(label(name));
    if save.readable {
        let area = save.area.as_deref().filter(|area| !area.is_empty());
        let place = area.or(save.module.as_deref()).unwrap_or_default();
        let played = words::played(save.time_played_seconds.unwrap_or_default());
        texts = texts.child(small(&format!("{place} | {played} played"), COLORS.text_2));
        if save.imported {
            let name = save.import_name.as_deref().unwrap_or_default();
            texts = texts.child(small(
                &format!("Already imported as \"{name}\""),
                COLORS.better,
            ));
        }
    } else {
        let why = save.reason.as_deref().unwrap_or_default();
        texts = texts.child(small(&format!("Cannot be read: {why}"), COLORS.worse));
    }
    let tick = save.can_be_imported().then(|| {
        let path = save.path.clone();
        check_box("Import")
            .label(&format!("Import {name}"))
            .name(&format!("pick {}", save.folder_name))
            .align_y(Align::Center)
            .on_if(is_ticked)
            .on_press(move |tree, _| {
                let path = path.clone();
                change(tree, |run| {
                    if !run.ticked.remove(&path) {
                        run.ticked.insert(path);
                    }
                });
            })
    });
    item(row().gap(0.8 * SIZE).child(texts).children(tick), is_ticked)
}

pub fn page(tree: &mut Tree) -> Element<Column> {
    let Some(run) = tree.resource::<FirstRun>() else {
        return column();
    };
    let mut page = frame(
        "Your saved games",
        "Cotoroid can bring over your saves from the original game. It only reads them: they stay where they are, and the \
         copies go into Cotoroid's own saves.",
    );
    let (mut all, mut ticked) = (Vec::new(), Vec::new());
    match &run.saves {
        Some(Ok(found)) => {
            for save in found.saves.iter().filter(|save| save.can_be_imported()) {
                all.push(save.path.clone());
                if run.ticked.contains(&save.path) {
                    ticked.push(save.path.clone());
                }
            }
            let rows = found.saves.iter();
            let rows = rows.map(|save| line(save, run.ticked.contains(&save.path)));
            let height = LIST.min(4.4 * SIZE * found.saves.len() as f32);
            page = page
                .child(small(&words::saves_found(&found.saves), COLORS.text_2))
                .child(
                    scroll_down()
                        .name("original saves")
                        .min_height(height)
                        .expand_x()
                        .child(column().gap(0.3 * SIZE).expand_x().children(rows)),
                )
                .children(found.notes.iter().map(|note| small(note, COLORS.text_2)));
        }
        Some(Err(error)) => page = page.child(small(error, COLORS.worse)),
        None => {}
    }
    page = page
        .children(run.after_import.iter().map(|line| small(&line.0, line.1)))
        .children(lines(tree));

    // Those with a tick are brought over, or all if none has one.
    let import = |text: String, paths: &[String], style: &str| {
        let paths = paths.to_vec();
        button(&text)
            .style(style)
            .on_press(move |tree, _| import(tree, &paths))
    };
    let saves = |count| if count == 1 { "save" } else { "saves" };
    let skip = |text: &str, style: &str| {
        button(text).style(style).on_press(|tree, _| {
            change(tree, |run| run.after_import.clear());
            let step = next(tree, Step::Space);
            go(tree, step);
        })
    };
    let foot = row().gap(0.6 * SIZE).align_x(Align::End);
    let (count, most) = (ticked.len(), all.len());
    page.child(if most == 0 {
        foot.child(first(skip("Continue", "Primary")))
    } else if count > 0 {
        let every = (most > count).then(|| import(format!("Import all {most}"), &all, "Choice"));
        let text = format!("Import {count} {}", saves(count));
        foot.children(every)
            .child(skip("Skip", "Choice"))
            .child(first(import(text, &ticked, "Primary")))
    } else {
        let text = format!("Import all {most} {}", saves(most));
        foot.child(skip("Skip", "Choice"))
            .child(first(import(text, &all, "Primary")))
    })
}

fn import(tree: &mut Tree, paths: &[String]) {
    let paths: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
    change(tree, |run| run.after_import.clear());
    match setup::with(tree, |setup| setup.start_import(&paths)) {
        Ok(()) => work::begin(
            tree,
            "Importing saves",
            "Reading each save and writing it as a Cotoroid save. The originals are not changed.",
            imported,
        ),
        Err(error) => say(tree, format!("Cannot import: {error}"), COLORS.worse),
    }
}

fn imported(tree: &mut Tree, progress: &Progress) {
    let report = match &progress.result {
        serde_json::Value::Null => model::ImportReport::default(),
        report => model::read(report.clone()),
    };
    let lines = words::after_import(&progress.state, &progress.message, &report);
    change(tree, |run| {
        run.after_import = lines;
        run.ticked.clear();
        run.saves = None;
    });
    look(tree);
}
