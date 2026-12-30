// SPDX-License-Identifier: GPL-3.0-or-later
//! Where the player changes the settings, at the title and in a game. The engine makes the pages from the list of settings.

use siloxide::prelude::*;
use siloxide::settings::{SettingsList, settings_page_of};

use super::{back, game_files, pad, title};
use crate::settings::keys::PREFIX;
use crate::ui::theme::SIZE;
use crate::ui::workspace;

/// How wide the list of the pages is.
const LIST_WIDTH: f32 = 11.0 * SIZE;

/// The page about the installed game, which is only there at the title.
const FILES: &str = "gamefiles";

/// The page about the gamepad's buttons.
const GAMEPAD: &str = "gamepad";

/// The page that is open. A resource, so that it is the same the next time.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Open(&'static str);

/// The pages, with their titles and the sections of settings on them. Those of the keys are all whose names begin so.
const PAGES: [(&str, &str, &[&str]); 8] = [
    (
        "general",
        "General",
        &[
            "gameplay",
            "dialogue",
            "cutscenes",
            "minigames",
            "saves",
            "content",
            "display",
            "comfort",
        ],
    ),
    ("graphics", "Graphics", &["graphics"]),
    ("audio", "Audio", &["audio"]),
    ("combat", "Combat", &["combat"]),
    ("controls", "Controls", &["controls"]),
    ("keys", "Keys", &[PREFIX]),
    (GAMEPAD, "Gamepad", &[]),
    (FILES, "Game files", &[]),
];

/// What is said at the top of a page.
fn intro(page: &str) -> &'static str {
    match page {
        "graphics" => "Changes apply at once and are kept. Turn the preset down for a slower PC.",
        "combat" => "Changes apply at once and are kept. The pauses work in the game window only.",
        "keys" => {
            "Choose a key, then press the new one. Esc leaves it as it is. A gamepad's buttons are on the Gamepad page."
        }
        _ => "Changes apply at once and are kept.",
    }
}

/// The sections that a page shows.
fn sections<'a>(tree: &'a Tree, page: &[&str]) -> Vec<&'a str> {
    let list = tree.resource::<SettingsList>();
    let all = list.into_iter().flat_map(SettingsList::sections);
    let all: Vec<&str> = all.map(|(name, _)| name).collect();
    let is_named = |name: &str, own: &str| name == own || own == PREFIX && name.starts_with(own);
    // In the order of the page.
    page.iter()
        .flat_map(|own| all.iter().copied().filter(|name| is_named(name, own)))
        .collect()
}

/// The settings over the whole window.
pub fn screen(tree: &mut Tree) -> Element<Plain> {
    let group = ButtonGroup::new();
    let is_at_title = title::page(tree).is_some();
    let pages = PAGES
        .iter()
        .filter(move |(name, ..)| is_at_title || *name != FILES);
    let open = tree.resource::<Open>().map(|open| open.0);
    let is_there = |open: &&str| pages.clone().any(|(name, ..)| name == open);
    let open = open.filter(is_there).unwrap_or(PAGES[0].0);
    tree.insert_resource(Open(open));
    let names = pages.map(|(name, title, _)| {
        let is_open = open == *name;
        button(title)
            .style("Line")
            .toggle()
            .group(&group)
            .on_if(is_open)
            .name(&format!("section {name}"))
            .text_align(Align::Start)
            .expand_x()
            .on_press(move |tree, _| {
                tree.insert_resource(Open(name));
            })
            .then(move |tree, node| {
                if is_open {
                    tree.defer(move |tree| tree.grab_focus(node));
                }
            })
    });
    let list = column()
        .gap(4.0)
        .min_width(LIST_WIDTH)
        .children(names)
        .child(spacer())
        .child(
            button("Back")
                .style("Choice")
                .expand_x()
                .on_press(|tree, _| back(tree)),
        );
    let page = follow(
        |tree| tree.resource::<Open>().cloned(),
        |tree, open| {
            let open = open.as_ref().map_or("", |open| open.0);
            if open == FILES {
                return game_files::page(tree);
            }
            if open == GAMEPAD {
                return pad::page::page(tree);
            }
            let page = PAGES.iter().find(|(name, ..)| *name == open);
            let (_, title, own) = page.unwrap_or(&PAGES[0]);
            column()
                .gap(8.0)
                .expand()
                .child(label(title).uppercase().style("Subheading"))
                .child(label(intro(open)).style("Faint"))
                .child(separator(Axis::X))
                .child(
                    settings_page_of(&sections(tree, own))
                        .name("settings page")
                        .expand(),
                )
        },
    );
    let content = row()
        .gap(16.0)
        .expand()
        .child(list)
        .child(panel().style("Card").expand().child(page.expand()));
    workspace("Settings", plain(), content).name("settings")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_section_is_on_one_page() -> Result<(), BoxError> {
        siloxide::testing::Robot::new(crate::config(), |tree, _| {
            crate::settings::install(tree)?;
            let list = tree.resource::<SettingsList>().ok_or("no settings")?;
            let shown = list.sections().map(|(name, _)| name);
            let shown: Vec<&str> = shown
                .filter(|name| *name != crate::settings::HIDDEN)
                .collect();
            let of_pages = PAGES.iter().map(|(_, _, own)| sections(tree, own));
            let of_pages: Vec<&str> = of_pages.flatten().collect();
            assert_eq!(of_pages.len(), shown.len());
            assert!(shown.iter().all(|name| of_pages.contains(name)));
            Ok(())
        })?;
        Ok(())
    }
}
