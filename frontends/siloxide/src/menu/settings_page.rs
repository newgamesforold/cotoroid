// SPDX-License-Identifier: GPL-3.0-or-later
//! Where the player changes the settings, at the title and in a game. The engine makes the page of each section.

use siloxide::prelude::*;
use siloxide::settings::{SettingsList, settings_page};

use super::{back, game_files, title};
use crate::settings::keys::PREFIX;
use crate::ui::theme::SIZE;
use crate::ui::workspace;

/// How wide the list of the sections is.
const LIST_WIDTH: f32 = 11.0 * SIZE;

/// The page about the installed game, which is only there at the title.
const FILES: &str = "gamefiles";

/// The entry of all the sections of keys, and the group that is open there first.
const KEYS: &str = "keys";

/// The section that is open. A resource, so that it is the same the next time.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Section(String);

/// What is said at the top of a section.
fn intro(section: &str) -> &'static str {
    match section {
        "graphics" => "Changes apply at once and are kept. Turn the preset down for a slower PC.",
        "combat" => "Changes apply at once and are kept. The pauses work in the game window only.",
        section if section.starts_with(PREFIX) => {
            "Choose a key or button, then press the new one. Esc leaves it as it is."
        }
        _ => "Changes apply at once and are kept.",
    }
}

/// The order of the sections. What is not in it comes last.
const ORDER: [&str; 12] = [
    "gameplay",
    "display",
    "dialogue",
    "cutscenes",
    "minigames",
    "saves",
    "content",
    "comfort",
    "graphics",
    "audio",
    "combat",
    "controls",
];

fn sections(tree: &Tree) -> Vec<(String, String)> {
    let Some(list) = tree.resource::<SettingsList>() else {
        return Vec::new();
    };
    let sections = list.sections();
    let mut sections: Vec<_> = sections
        .filter(|(name, _)| *name != crate::settings::HIDDEN)
        .map(|(name, title)| (name.to_owned(), title.to_owned()))
        .collect();
    let place = |name: &str| ORDER.iter().position(|known| *known == name);
    sections.sort_by_key(|(name, _)| place(name).unwrap_or(ORDER.len()));
    sections
}

/// The settings over the whole window.
pub fn screen(tree: &mut Tree) -> Element<Panel> {
    let sections = sections(tree);
    if tree.resource::<Section>().is_none()
        && let Some((first, _)) = sections.first()
    {
        tree.insert_resource(Section(first.clone()));
    }
    let group = ButtonGroup::new();
    let is_at_title = title::page(tree).is_some();
    if !is_at_title
        && tree
            .resource::<Section>()
            .is_some_and(|open| open.0 == FILES)
    {
        tree.insert_resource(Section(ORDER[0].to_owned()));
    }
    let files = (FILES.to_owned(), "Game files".to_owned());
    let files = is_at_title.then_some(files);
    let open = tree.resource::<Section>().cloned();
    let open = open.map_or_else(String::new, |open| open.0);
    let of_keys = |name: &str| name.starts_with(PREFIX);
    let first_keys = sections.iter().find(|(name, _)| of_keys(name));
    let entries = sections
        .iter()
        .filter(|(name, _)| !of_keys(name))
        .map(|(name, title)| (name.as_str(), name, title.as_str()))
        .chain(first_keys.map(|(name, _)| (KEYS, name, "Keys")))
        .chain(
            files
                .iter()
                .map(|(name, title)| (name.as_str(), name, title.as_str())),
        );
    let names = entries.map(|(entry, name, title)| {
        let is_open = open == *name || entry == KEYS && of_keys(&open);
        let name = name.clone();
        button(title)
            .style("Entry")
            .toggle()
            .group(&group)
            .on_if(is_open)
            .name(&format!("section {entry}"))
            .text_align(Align::Start)
            .expand_x()
            .on_press(move |tree, _| {
                tree.insert_resource(Section(name.clone()));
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
        |tree| tree.resource::<Section>().cloned(),
        move |tree, open| {
            let open = open.as_ref().map_or("", |open| &open.0);
            if open == FILES {
                return game_files::page(tree);
            }
            let title = sections.iter().find(|(name, _)| name == open);
            let title = title.map_or("", |(_, title)| title);
            let mut page = column()
                .gap(8.0)
                .expand()
                .child(label(title).uppercase().style("Section"));
            if open.starts_with(PREFIX) {
                page = page.child(key_groups(&sections, open));
            }
            page.child(label(intro(open)).style("Faint"))
                .child(separator(Axis::X))
                .child(settings_page(open).name("settings page").expand())
        },
    );
    let content = row()
        .gap(16.0)
        .expand()
        .child(list)
        .child(panel().style("Card").expand().child(page.expand()));
    workspace("Settings", plain(), content).name("settings")
}

/// Buttons for the groups of keys.
fn key_groups(sections: &[(String, String)], open: &str) -> Element<Flow> {
    let group = ButtonGroup::new();
    let sections = sections.iter().filter(|(name, _)| name.starts_with(PREFIX));
    flow().gap(6.0, 6.0).children(sections.map(|(name, title)| {
        let is_open = name == open;
        let name = name.clone();
        button(title)
            .style("Entry")
            .toggle()
            .group(&group)
            .on_if(is_open)
            .on_press(move |tree, _| {
                tree.insert_resource(Section(name.clone()));
            })
    }))
}
