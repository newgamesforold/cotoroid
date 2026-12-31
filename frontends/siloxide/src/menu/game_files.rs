// SPDX-License-Identifier: GPL-3.0-or-later
//! The page about the installed game among the settings: where it is, what it is, the second game, the saves of the
//! original, and which files of the player's are not used. The texts are those of
//! `frontends/godot/scripts/game_files_page.gd`.

use std::path::PathBuf;

use siloxide::prelude::*;

use super::setup::model::{
    self, CacheSize, File, GameFiles, ImportReport, OriginalSaves, SecondGame, Unused,
};
use super::setup::words::{self, Line, bytes};
use super::setup::{self, work};
use super::title::cards;
use crate::ui::theme::{COLORS, SIZE};

/// How many files of a kind are listed.
const FILES: usize = 60;

/// What the page shows. A resource of the tree from the first time on.
#[derive(Debug)]
struct Known {
    game: Result<GameFiles, String>,
    saves: Result<OriginalSaves, String>,
    second: SecondGame,
    can_add: bool,
    size: Option<CacheSize>,
    note: Option<Line>,
    changes: u64,
}

fn look(tree: &mut Tree, note: Option<Line>) {
    let changes = tree
        .remove_resource::<Known>()
        .map_or(0, |known| known.changes + 1);
    let known = setup::with(tree, |setup| Known {
        game: setup.game_files().map(model::read),
        saves: setup.original_saves().map(model::read),
        second: model::read(setup.k2_setting()),
        can_add: setup.k2_addable(),
        size: setup.cache_size().ok().map(model::read),
        note,
        changes,
    });
    tree.insert_resource(known);
}

fn say(tree: &mut Tree, text: impl Into<String>, color: Color) {
    if let Some(known) = tree.resource_mut::<Known>() {
        known.note = Some((text.into(), color));
        known.changes += 1;
    }
}

/// The page, with what there is now.
pub fn page(tree: &mut Tree) -> Element<Column> {
    look(tree, None);
    let content = follow(
        |tree| tree.resource::<Known>().map(|known| known.changes),
        |tree, _| {
            let content = tree.resource::<Known>().map(content);
            content.unwrap_or_else(column)
        },
    );
    let note = follow(
        |tree| {
            let known = tree.resource::<Known>();
            let note = known.and_then(|known| known.note.clone());
            work::goes_on(tree)
                .then(|| ("Importing saves...".to_owned(), COLORS.label))
                .or(note)
        },
        |_, note| {
            note.as_ref()
                .map(|line| small(&line.0, line.1))
                .unwrap_or_else(|| label(""))
        },
    );
    let buttons = row()
        .gap(0.6 * SIZE)
        .align_x(Align::End)
        .child(
            button("Search again")
                .style("Choice")
                .on_press(|tree, _| search(tree)),
        )
        .child(
            button("Copy report")
                .style("Choice")
                .on_press(|tree, _| copy_report(tree)),
        );
    column()
        .gap(8.0)
        .expand()
        .child(label("Game files").style("Heading"))
        .child(separator(Axis::X))
        .child(
            scroll_down()
                .name("game files")
                .expand()
                // Clear of the bar that scrolls.
                .child(
                    margin(0.0)
                        .with(|margin| margin.0.right = SIZE)
                        .expand_x()
                        .child(content.expand_x()),
                ),
        )
        .child(note.name("note"))
        .child(buttons)
}

fn small(text: &str, color: Color) -> Element<Label> {
    label(text)
        .style("Faint")
        .look(siloxide::ui::Style::new().text(color))
        .wrap(Wrap::WordSmart)
}

fn heading(text: &str) -> Element<Label> {
    label(text).style("Subheading")
}

fn fact(name: &str, value: &str) -> Element<Row> {
    let value = label(value)
        .style("Ordinary")
        .wrap(Wrap::WordSmart)
        .text_align(Align::End)
        .stretch(3.0)
        .expand_x();
    let name = label(name).style("Second").expand_x();
    row().gap(SIZE).child(name).child(value)
}

/// A folder under what it is, broken only between its names.
fn path(name: &str, value: &str) -> Element<Column> {
    let parts = value.split_inclusive(['\\', '/']);
    let parts = parts.map(|part| label(part).style("Ordinary"));
    column()
        .gap(0.1 * SIZE)
        .expand_x()
        .child(label(name).style("Second"))
        .child(flow().gap(0.0, 0.0).expand_x().children(parts))
}

fn content(known: &Known) -> Element<Column> {
    let all = column().gap(0.4 * SIZE).expand_x();
    let game = match &known.game {
        Ok(game) => game,
        // The way out if the second game is the one that is played, but turned off.
        Err(error) => {
            return all
                .child(label(error).style("Warning").wrap(Wrap::WordSmart))
                .child(second(known));
        }
    };
    let or = |text: &Option<String>, or: &str| text.clone().unwrap_or_else(|| or.to_owned());
    let mut all = all
        .child(heading("This game"))
        .child(path("Folder", &game.root))
        .child(fact("Found by", &game.found_by_text));
    if !game.still_valid {
        let text = "This folder no longer passes the check. Search again to find the game.";
        all = all.child(small(text, COLORS.worse));
    }
    let size = match &known.size {
        Some(size) if size.exists => bytes(size.bytes),
        Some(_) => "Not built yet".to_owned(),
        None => "Unknown".to_owned(),
    };
    all.child(fact("Edition", &or(&game.edition, "Unknown edition")))
        .child(fact("Language", &or(&game.language, "Unknown")))
        .child(fact("K1CP", &words::installed_patch(&game.k1cp)))
        .child(fact("Content", &game.profile))
        .child(second(known))
        .child(heading("Caches"))
        .child(path("Folder", &game.cache_root))
        .child(fact("Size", &size))
        .child(saves(&known.saves))
        .child(files(game))
}

fn second(known: &Known) -> Element<Column> {
    let state = &known.second;
    let is_on = state.on;
    let tick = check_box("Turn on KotOR II")
        .on_if(is_on)
        .disabled(!state.can_change)
        .tooltip(
            "Play Knights of the Old Republic II with Cotoroid. It is less tested than KotOR I: expect bugs. Turning it \
             off keeps your saves.",
        )
        .on_press(move |tree, _| {
            let turned = setup::with(tree, |setup| setup.set_k2_enabled(!is_on));
            let note = match turned {
                Err(error) => (error, COLORS.worse),
                Ok(_) if is_on => ("KotOR II is off.".to_owned(), COLORS.better),
                Ok(_) => ("KotOR II is on.".to_owned(), COLORS.better),
            };
            // Not while the tick is still busy with being pressed.
            tree.defer(move |tree| {
                look(tree, Some(note));
                super::title::look_at_games(tree);
            });
        });
    let all = column()
        .gap(0.4 * SIZE)
        .child(heading("KotOR II (experimental)"))
        .child(tick)
        .children(
            (!state.can_change)
                .then(|| small(state.why.as_deref().unwrap_or_default(), COLORS.text_2)),
        );
    if !is_on {
        return all;
    }
    if state.ready {
        let text =
            "KotOR II is set up. Choose Switch game on the main menu to change between the games.";
        return all.child(small(text, COLORS.text_2));
    }
    if !known.can_add {
        return all.child(small(&state.problem, COLORS.worse));
    }
    let why = if state.lost.is_empty() {
        let text = "Not set up. Add your copy of Knights of the Old Republic II to play it from Cotoroid too; KotOR I stays \
                    as it is.";
        small(text, COLORS.text_2)
    } else {
        let text = format!(
            "KotOR II is no longer in {}. Add it again from where it is now; your saves are kept.",
            state.lost
        );
        small(&text, COLORS.worse)
    };
    let add = button("Add KotOR II")
        .style("Choice")
        .align_x(Align::Start)
        .on_press(|tree, _| cards::add_second(tree));
    all.child(why).child(add)
}

fn saves(found: &Result<OriginalSaves, String>) -> Element<Column> {
    let all = column()
        .gap(0.4 * SIZE)
        .child(heading("The original game's saves"));
    let saves = match found {
        Err(error) => return all.child(small(error, COLORS.text_2)),
        Ok(found) if found.saves.is_empty() => {
            return all.child(small(
                "None were found for this copy of the game.",
                COLORS.text_2,
            ));
        }
        Ok(found) => &found.saves,
    };
    let bad = saves.iter().filter(|save| !save.readable).map(|save| {
        let name = save.name.as_deref().unwrap_or(&save.folder_name);
        let why = save.reason.as_deref().unwrap_or_default();
        fact(name, &format!("cannot be read: {why}"))
    });
    let new = saves.iter().filter(|save| save.can_be_imported());
    let new: Vec<PathBuf> = new.map(|save| PathBuf::from(&save.path)).collect();
    let import = (!new.is_empty()).then(|| {
        let what = if new.len() == 1 { "save" } else { "saves" };
        button(&format!("Import {} new {what}", new.len()))
            .style("Choice")
            .align_x(Align::Start)
            .on_press(move |tree, _| import(tree, &new))
    });
    all.child(small(&words::saves_found(saves), COLORS.text_2))
        .children(bad)
        .children(import)
}

fn files(game: &GameFiles) -> Element<Column> {
    let all = column()
        .gap(0.4 * SIZE)
        .child(heading("The game's override folder"));
    if !game.files.present {
        return all.child(small("There is no override folder.", COLORS.text_2));
    }
    let Unused {
        unsupported,
        in_subfolders,
        long_names,
        case_duplicates,
    } = &game.unused;
    let is_fine = unsupported.is_empty()
        && in_subfolders.is_empty()
        && long_names.is_empty()
        && case_duplicates.is_empty();
    let doubled = (!case_duplicates.is_empty()).then(|| {
        let count = case_duplicates.len();
        let title = format!("Names that differ only in case ({count})");
        let names = case_duplicates
            .iter()
            .map(|names| label(&names.join(" | ")));
        column().child(heading(&title)).children(names)
    });
    let fine = is_fine.then(|| {
        let text = "Every file there was read or is ignored by the original game too.";
        small(text, COLORS.better)
    });
    all.child(fact("Read by Cotoroid", &game.files.used.to_string()))
        .child(fact(
            "Ignored by the original game too",
            &game.files.ignored_by_game.to_string(),
        ))
        .children(group("Types Cotoroid does not read", unsupported))
        .children(group("In subfolders (not read)", in_subfolders))
        .children(group(
            "Names over 16 characters (read; the original game shortens them)",
            long_names,
        ))
        .children(doubled)
        .children(fine)
}

fn group(title: &str, files: &[File]) -> Option<Element<Column>> {
    if files.is_empty() {
        return None;
    }
    let rows = files.iter().take(FILES).map(|file| {
        let kind = if file.kind.is_empty() {
            "no type"
        } else {
            &file.kind
        };
        fact(&file.name, &format!("{kind}  |  {}", bytes(file.size)))
    });
    let more = files.len().saturating_sub(FILES);
    let more =
        (more > 0).then(|| small(&format!("...and {more} more in the report."), COLORS.text_2));
    let title = format!("{title} ({})", files.len());
    Some(
        column()
            .gap(0.2 * SIZE)
            .child(heading(&title))
            .children(rows)
            .children(more),
    )
}

/// Look for the game again, which may have moved.
fn search(tree: &mut Tree) {
    let found = setup::with(tree, |setup| setup.rescan());
    let note = match found {
        Ok(_) => ("Searched again.".to_owned(), COLORS.better),
        Err(error) => (error, COLORS.worse),
    };
    look(tree, Some(note));
}

fn copy_report(tree: &mut Tree) {
    let known = tree.resource::<Known>();
    let Some(report) = known.and_then(|known| Some(known.game.as_ref().ok()?.report.clone()))
    else {
        return;
    };
    let system = tree.resource::<siloxide::app::System>();
    match system.map(|system| system.clipboard().set_text(&report)) {
        Some(Err(error)) => say(tree, format!("It cannot be copied: {error}"), COLORS.worse),
        _ => say(tree, "Report copied.", COLORS.better),
    }
}

fn import(tree: &mut Tree, paths: &[PathBuf]) {
    if work::goes_on(tree) {
        return;
    }
    if let Err(error) = setup::with(tree, |setup| setup.start_import(paths)) {
        say(tree, format!("Cannot import: {error}"), COLORS.worse);
        return;
    }
    work::begin(tree, "Importing saves", "", |tree, progress| {
        let report = match &progress.result {
            serde_json::Value::Null => ImportReport::default(),
            report => model::read(report.clone()),
        };
        let lines = words::after_import(&progress.state, &progress.message, &report);
        let note = lines.first().map(|(text, color)| {
            let text = match lines.len() - 1 {
                0 => text.clone(),
                more => {
                    format!("{text} {more} could not be imported; their reasons are listed above.")
                }
            };
            (text, *color)
        });
        look(tree, note);
        super::title::read_saves(tree);
    });
}
