// SPDX-License-Identifier: GPL-3.0-or-later
//! The steps of the setup that say or ask only a little, and what all of its pages are made of.

use siloxide::gpu::{AdapterKind, Gpu};
use siloxide::prelude::*;
use siloxide::settings::SettingsTree;

use super::{
    FirstRun, Step, change, finish, games, go, has_second, installed, next, patches, prepare,
    saves, second, small,
};
use crate::menu::setup;
use crate::menu::setup::model::{self, Requirements, Space};
use crate::menu::setup::words::{self, bytes};
use crate::settings::card::{self, PRESETS};
use crate::ui::theme::{COLORS, SIZE};

/// The page of the present step.
pub fn page(tree: &mut Tree) -> Element<Column> {
    let Some(step) = tree.resource::<FirstRun>().map(|run| run.step) else {
        return column();
    };
    match step {
        Step::Welcome => welcome(tree),
        Step::Find => games::find(tree),
        Step::Second => games::second_game(tree),
        Step::Patches => patches::page(tree),
        Step::Files => files(tree),
        Step::Saves => saves::page(tree),
        Step::Space => space(tree),
        Step::Graphics => graphics(tree),
        Step::Done => done(tree),
        Step::Added => added(tree),
    }
    .gap(0.6 * SIZE)
}

pub fn frame(heading: &str, about: &str) -> Element<Column> {
    column()
        .child(label(heading).style("SettingHelp").name("step"))
        .child(label(about).wrap(Wrap::WordSmart))
        .child(separator(Axis::X))
}

/// What the page has to say about what happened last.
pub fn lines(tree: &Tree) -> Option<Element<Label>> {
    let note = tree.resource::<FirstRun>()?.note.as_ref()?;
    Some(small(&note.0, note.1).name("note"))
}

/// The buttons at the foot of a page, the one to go on with last.
pub fn buttons<const N: usize>(all: [Element<Button>; N]) -> Element<Row> {
    row().gap(0.6 * SIZE).align_x(Align::End).children(all)
}

/// The button that has the focus at first.
pub fn first(button: Element<Button>) -> Element<Button> {
    button.then(|tree, node| tree.defer(move |tree| tree.grab_focus(node)))
}

pub fn go_button(text: &str, step: Step) -> Element<Button> {
    button(text)
        .style("Choice")
        .on_press(move |tree, _| go(tree, step))
}

fn go_on(text: &str, act: impl Fn(&mut Tree) + 'static) -> Element<Button> {
    first(
        button(text)
            .style("Primary")
            .on_press(move |tree, _| act(tree)),
    )
}

/// Something in a list, with a frame around it.
pub fn item(content: impl Into<Child>, is_chosen: bool) -> Element<Panel> {
    panel()
        .style(if is_chosen { "ChosenCard" } else { "Card" })
        .expand_x()
        .child(content)
}

/// Something and what is known of it.
pub fn fact(title: &str, small: &str, value: &str) -> Element<Row> {
    row()
        .gap(0.8 * SIZE)
        .child(label(title).expand_x())
        .child(
            label(small)
                .style("Faint")
                .align_y(Align::Center)
                .wrap(Wrap::WordSmart)
                .stretch(2.0)
                .expand_x(),
        )
        .child(label(value).style("Gold").align_y(Align::Center))
}

fn check(text: &str, is_good: bool) -> Element<Label> {
    let (sign, style) = if is_good {
        ("OK", "Good")
    } else {
        ("!", "Warning")
    };
    label(&format!("{sign}   {text}"))
        .style(style)
        .wrap(Wrap::WordSmart)
}

fn welcome(tree: &mut Tree) -> Element<Column> {
    let needs: Requirements = model::read(setup::with(tree, |setup| setup.requirements()));
    let system = match needs.os.as_str() {
        "windows" => "Windows",
        "linux" => "Linux",
        "macos" => "macOS",
        other => other,
    };
    let is_supported = needs.supported_os && needs.bits64;
    let card = tree
        .resource::<Gpu>()
        .map(|gpu| gpu.adapter().name.clone())
        .unwrap_or_default();
    let card = if card.is_empty() {
        "no graphics adapter reported"
    } else {
        &card
    };
    let folder = |what: &str, folder: Option<String>| {
        small(
            &format!("{what}: {}", folder.unwrap_or_default()),
            COLORS.text_2,
        )
    };
    let note = needs
        .identities_note
        .filter(|note| !note.is_empty())
        .map(|note| small(&note, COLORS.worse));
    frame(
        "Welcome",
        "Cotoroid plays Star Wars: Knights of the Old Republic from your own copy. It reads your game and never changes \
         it. First it needs to find that copy.",
    )
    .child(label("This computer").style("SettingHelp"))
    .child(check(&format!("{system}, 64-bit"), is_supported))
    .child(check(&format!("Graphics: {card}"), true))
    .child(label("Where things go").style("SettingHelp"))
    .child(folder("Settings, caches, mods and logs", needs.data_root))
    .child(folder("Your saves", needs.saves_dir))
    .children(note)
    .child(buttons([go_on("Find my game", |tree| go(tree, Step::Find)).disabled(!is_supported)]))
}

fn files(tree: &mut Tree) -> Element<Column> {
    let Some(run) = tree.resource::<FirstRun>() else {
        return column();
    };
    let (files, shows_skipped) = (run.files.clone(), run.shows_skipped);
    let from = words::files_from(run.patches.as_ref().unwrap_or(&model::Patches::default()));
    let mut page = frame(
        "Patches and mods in your game folder",
        "Everything already in your game folder comes with you: Cotoroid uses it as the original game does. You have \
         nothing to do here.",
    )
    .child(
        label(&words::files_in_use(files.used))
            .style("Name")
            .wrap(Wrap::WordSmart),
    )
    .child(small(&from, COLORS.text_2));
    let mut all = row().gap(0.6 * SIZE).align_x(Align::End);
    let skipped = files.skipped();
    if skipped > 0 {
        let what = if skipped == 1 { "file is" } else { "files are" };
        page = page.child(small(&format!("{skipped} {what} skipped."), COLORS.worse));
        if shows_skipped {
            let count =
                |what: &str, count: u64| (count > 0).then(|| fact(what, "", &count.to_string()));
            let text =
                "Settings, then Game files, lists each skipped file, with a report you can copy.";
            page = page
                .children(count("Types Cotoroid does not read", files.unsupported))
                .children(count("In subfolders (not read)", files.in_subfolders))
                .child(small(text, COLORS.text_2));
        } else {
            all = all.child(
                button("Show what was skipped")
                    .style("Choice")
                    .on_press(|tree, _| change(tree, |run| run.shows_skipped = true)),
            );
        }
    }
    page.child(all.child(go_on("Continue", |tree| {
        let step = next(tree, Step::Saves);
        go(tree, step);
    })))
}

fn space(tree: &mut Tree) -> Element<Column> {
    let Some(run) = tree.resource::<FirstRun>() else {
        return column();
    };
    let (only_second, is_first_built) = (run.only_second, run.is_first_built);
    let failure = run.failure.clone();
    let space = setup::with(tree, |setup| {
        if only_second {
            setup.space_k2()
        } else {
            setup.space()
        }
    });
    let heading = if only_second {
        "Prepare KotOR II's game data"
    } else {
        "Prepare the game data"
    };
    let mut page = frame(
        heading,
        "Cotoroid reads the game's own files. It only prepares the largest textures now, and converts sounds while you \
         play, into its own folder.",
    );
    page = match space {
        Err(error) => page.child(small(&error, COLORS.worse)),
        Ok(space) => {
            let space: Space = model::read(space);
            let mut page = page.child(fact(
                "Needed (an estimate)",
                "",
                &bytes(space.estimate_bytes),
            ));
            if space.known {
                let free = bytes(space.free_bytes.unwrap_or_default());
                page = page.child(fact("Free on that drive", "", &free));
                if !space.enough {
                    let text = "There may not be enough room. Free some space, or go on and risk that it stops.";
                    page = page.child(small(text, COLORS.worse));
                }
            }
            page.child(small(
                &format!("Folder: {}", space.cache_root),
                COLORS.text_2,
            ))
        }
    };
    if !failure.is_empty() {
        page = page.child(small(&failure, COLORS.worse).name("note"));
    }
    let now = go_on("Prepare it now", prepare);
    // As long as one of the games can be played the other may wait.
    if only_second {
        page.child(buttons([go_button("Later", Step::Added), now]))
    } else if is_first_built {
        let later = go_button("KotOR II later", Step::Graphics);
        page.child(buttons([later, now]))
    } else {
        page.child(buttons([go_button("Back", Step::Patches), now]))
    }
}

fn graphics(tree: &mut Tree) -> Element<Column> {
    let card = tree.resource::<Gpu>().map(|gpu| gpu.adapter().clone());
    let card = card.unwrap_or_default();
    let (suggested, why) = card::suggest(&card.name, card.kind);
    let Some(run) = tree.resource_mut::<FirstRun>() else {
        return column();
    };
    let chosen = *run.preset.get_or_insert(suggested);
    let kind = match card.kind {
        AdapterKind::Discrete => "graphics card",
        AdapterKind::Integrated => "built into the processor",
        AdapterKind::Software => "drawn by the processor",
        AdapterKind::Other => "",
    };
    let name = if card.name.is_empty() {
        "Not reported"
    } else {
        &card.name
    };
    let group = ButtonGroup::new();
    let presets = PRESETS.map(|preset| {
        button(preset)
            .style("Choice")
            .toggle()
            .group(&group)
            .on_if(preset == chosen)
            .expand_x()
            .on_press(move |tree, _| change(tree, |run| run.preset = Some(preset)))
    });
    let advice = if chosen == suggested {
        small(
            &format!("{chosen} is recommended for this card."),
            COLORS.better,
        )
    } else {
        let text = format!(
            "Recommended for this card: {suggested}. {chosen} may run slower or look plainer than it could."
        );
        small(&text, COLORS.worse)
    };
    frame(
        "Graphics",
        "A starting point picked from your graphics card. Settings, then Graphics, changes it or any single option \
         later.",
    )
    .child(fact("Graphics card", kind, name))
    .child(small(why, COLORS.text_2))
    .child(row().gap(0.4 * SIZE).children(presets))
    .child(advice)
    .child(buttons([go_on(&format!("Use {chosen}"), move |tree| {
        tree.use_preset("graphics", chosen);
        go(tree, Step::Done);
    })]))
}

/// A line of the last page. With a step it leads back there.
fn summary(title: &str, below: &str, value: &str, step: Option<Step>) -> Element<ButtonBox> {
    let content = fact(title, below, value).expand_x();
    let own = button_box(content).style("Choice").label(title).expand_x();
    match step {
        None => own.focus(FocusMode::None).disabled(true),
        Some(step) => own
            .tooltip("Go back to this step")
            .on_press(move |tree, _| {
                change(tree, |run| run.returns = true);
                go(tree, step);
            }),
    }
}

fn done(tree: &mut Tree) -> Element<Column> {
    saves::look(tree);
    let game = installed(tree, false);
    let (state, other) = (second(tree), installed(tree, true));
    let has_second = has_second(tree);
    let files = setup::with(tree, |setup| setup.override_summary());
    let files: model::Override = files.map(model::read).unwrap_or_default();
    let Some(run) = tree.resource::<FirstRun>() else {
        return column();
    };
    let edition = game.edition.as_deref().unwrap_or("Unknown edition");
    let mut page = frame(
        "Ready",
        "Cotoroid is set up. Select a line to go back to that step.",
    )
    .child(summary(
        "Game",
        &game.found_by_text,
        edition,
        Some(Step::Find),
    ))
    .child(summary("Folder", "", &game.root, Some(Step::Find)))
    .child(summary("Content", "", &game.profile, Some(Step::Patches)));
    if state.on || state.can_change {
        let value = if state.on && other.chosen {
            format!("{} ({})", other.root, other.profile)
        } else if state.on {
            "Not set up".to_owned()
        } else {
            "Off".to_owned()
        };
        page = page.child(summary("KotOR II", "", &value, Some(Step::Second)));
    }
    let step = (!files.is_empty()).then_some(Step::Files);
    let title = "Patches and mods in your game folder";
    page = page.child(summary(title, "", &words::files(&files), step));
    let (value, step) = match &run.saves {
        Some(Ok(found)) => (
            words::saves_imported(&found.saves),
            (!found.saves.is_empty()).then_some(Step::Saves),
        ),
        _ => ("Could not be listed".to_owned(), Some(Step::Saves)),
    };
    page = page.child(summary("Saved games", "", &value, step));
    if let Some(preset) = run.preset {
        page = page.child(summary("Graphics", "", preset, Some(Step::Graphics)));
    }
    if game.profile == "k1-vanilla" {
        let text = "K1CP is not installed. The main menu helps you install it later; the game data is prepared again then.";
        page = page.child(small(text, COLORS.worse));
    }
    if has_second && !run.is_second_built {
        let text = "KotOR II's game data is not prepared yet. Once you switch to KotOR II, the main menu offers to prepare \
                    it before you play.";
        page = page.child(small(text, COLORS.worse));
    }
    page.child(small(
            "Settings, then Game files, shows all of this again and can search again if the game moves.",
            COLORS.text_2,
        ))
        .child(buttons([go_on("Go to the main menu", finish)]))
        .gap(0.3 * SIZE)
}

fn added(tree: &mut Tree) -> Element<Column> {
    let game = installed(tree, true);
    let is_built = tree
        .resource::<FirstRun>()
        .is_some_and(|run| run.is_second_built);
    let later = (!is_built).then(|| {
        small(
            "Its game data is not prepared yet. Once you switch to KotOR II, the main menu offers to prepare it before you \
             play.",
            COLORS.worse,
        )
    });
    frame(
        "KotOR II is set up",
        "Choose Switch game on the main menu to play it. KotOR I is as it was.",
    )
    .child(fact("Folder", "", &game.root))
    .child(fact("Content", "", &game.profile))
    .children(later)
    .child(buttons([go_on("Back to the main menu", finish)]))
}
