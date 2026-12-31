// SPDX-License-Identifier: GPL-3.0-or-later
//! Where the player changes the settings, at the title and in a game. The engine makes the pages from the list of settings.

use siloxide::prelude::*;
use siloxide::settings::{SettingsList, SettingsTree, settings_page_of};

use super::{back, game_files, pad, title};
use crate::settings::help;
use crate::settings::keys::PREFIX;
use crate::ui::backdrop;
use crate::ui::bay::{Frame, GAP, Put, Spot, around};
use crate::ui::kit::u;
use crate::ui::page::column_of;

/// How wide the list of the pages is, the panel that explains, and how high that is below the settings where there is
/// little room.
const LIST_WIDTH: f32 = 13.0;
const HELP_WIDTH: f32 = 24.0;
const HELP_HEIGHT: f32 = 7.5;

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

/// What is said about a page while nothing in it is looked at.
fn intro(page: &str) -> &'static str {
    match page {
        "graphics" => "Changes apply at once and are kept. Turn the preset down for a slower PC.",
        "combat" => "Changes apply at once and are kept. The pauses work in the game window only.",
        FILES => "The copy of the game Cotoroid reads. It is never changed.",
        GAMEPAD => pad::page::NOTE,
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

/// Whether what is said about a setting has to stand below the settings: beside them it would leave no room for the
/// lines in a narrow or tight window, and never for the pages whose lines end in several buttons.
fn stands_below(window: Vec2, open: &str) -> bool {
    let frame = Frame::of(window);
    let is_narrow = frame.right - frame.left < 1.7 * frame.height();
    frame.is_tight() || is_narrow || open == "keys" || open == GAMEPAD
}

/// Where the list of the pages is.
fn list_spot() -> Spot {
    column_of(
        |_, [left, _]| [left, left + u(LIST_WIDTH)],
        [true, false, false, true],
    )
}

/// Where the settings are, and what is said about the one looked at.
fn spots(below: bool) -> [Spot; 2] {
    let edges = |frame: &Frame| [frame.left + frame.margin(), frame.right - frame.margin()];
    let middle = Spot::straight(move |frame| {
        let [left, right] = edges(frame);
        let (beside, under) = if below {
            (0.0, u(HELP_HEIGHT + GAP))
        } else {
            (u(HELP_WIDTH + GAP), 0.0)
        };
        Rect {
            min: Vec2::new(left + u(LIST_WIDTH + GAP), frame.top()),
            max: Vec2::new(right - beside, frame.foot() - under),
        }
    });
    let help = Spot::straight(move |frame| {
        let [left, right] = edges(frame);
        let min = if below {
            Vec2::new(left + u(LIST_WIDTH + GAP), frame.foot() - u(HELP_HEIGHT))
        } else {
            Vec2::new(right - u(HELP_WIDTH), frame.top())
        };
        Rect {
            min,
            max: Vec2::new(right, frame.foot()),
        }
    });
    let middle = if below {
        middle.broad([false, true, false, false])
    } else {
        middle
    };
    [middle, help.broad([false, !below, true, false])]
}

/// The two panels at the right of the list, where they go on this page in this window.
fn panels(tree: &mut Tree, (open, below): &(Option<Open>, bool)) -> Element<Plain> {
    let [at_middle, at_help] = spots(*below);
    let page = settings_of(tree, open);
    let body = around()
        .put(&at_middle, at_middle.panel("Sheet", u(1.2), page.expand()))
        .put(
            &at_help,
            at_help
                .panel("Sheet", u(1.0), explanation())
                .name("explanation"),
        );
    plain()
        .expand()
        .mouse(MouseFilter::Ignore)
        .child(body.fill())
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
        .gap(u(0.25))
        .expand()
        .children(names)
        .child(spacer().expand_y())
        .child(
            button("Back")
                .style("Choice")
                .expand_x()
                .on_press(|tree, _| back(tree)),
        );
    let panels = follow(
        |tree| {
            let open = tree.resource::<Open>().cloned();
            let below = stands_below(tree.ui_size(), open.as_ref().map_or("", |open| open.0));
            (open, below)
        },
        panels,
    );
    let everything = Spot::straight(|frame| Rect {
        min: Vec2::ZERO,
        max: frame.window,
    });
    let at_list = list_spot();
    let body = around()
        .put(&everything, panels.mouse(MouseFilter::Ignore))
        .put(&at_list, at_list.panel("Sheet", u(0.8), list));
    crate::ui::page::page("Settings", plain(), backdrop::plainly(), body).name("settings")
}

/// The least width of the panel in which a line of keys stands in one piece: the lines of the races and turrets have
/// four places for keys each.
const KEYS_NEED: f32 = 1180.0;

/// Whether the panel of the settings is too narrow for that.
fn breaks_keys(window: Vec2) -> bool {
    let frame = Frame::of(window);
    let panel = frame.right - frame.left - 2.0 * frame.margin() - u(LIST_WIDTH + GAP);
    panel < KEYS_NEED
}

/// Where the panel is narrow, lets the titles and the keys of the lines go on in a second line, so that all of a line
/// is in view. The lines are built anew when a key changes, so this looks again each frame.
#[derive(Debug)]
struct Snug;

impl Behavior for Snug {
    fn process(&mut self, tree: &mut Tree, node: NodeId, _: f32) {
        let wrap = if breaks_keys(tree.ui_size()) {
            Wrap::WordSmart
        } else {
            Wrap::None
        };
        let mut nodes = vec![(node, false)];
        while let Some((node, in_line)) = nodes.pop() {
            let name = tree.name(node);
            let in_line = in_line || name.starts_with(PREFIX);
            // The mark that takes a key away is one letter, and the warning below a title breaks as it is.
            let is_left = name.ends_with("_clear") || name == "warning";
            nodes.extend(tree.children(node).iter().map(|child| (*child, in_line)));
            if !in_line || is_left {
                continue;
            }
            // To change a widget costs a new layout, even if it is as it was.
            if tree
                .get::<Label>(node)
                .is_some_and(|label| label.wrap != wrap)
                && let Some(label) = tree.get_mut::<Label>(node)
            {
                label.wrap = wrap;
            }
            if tree
                .get::<Button>(node)
                .is_some_and(|button| button.wrap != wrap)
                && let Some(button) = tree.get_mut::<Button>(node)
            {
                button.wrap = wrap;
            }
        }
    }
}

/// The settings of the page that is open.
fn settings_of(tree: &mut Tree, open: &Option<Open>) -> Element<Column> {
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
        .gap(u(0.5))
        .expand()
        .behavior(Snug)
        .child(label(title).style("Heading"))
        .child(separator(Axis::X))
        .child(
            settings_page_of(&sections(tree, own))
                .name("settings page")
                .expand(),
        )
}

/// The setting that the node is in, if it is in the line of one.
fn setting_at(tree: &Tree, node: Option<NodeId>) -> Option<NodeId> {
    let mut node = node?;
    loop {
        let name = tree.name(node);
        if name.contains('.') && tree.find_setting(name).is_some() {
            return Some(node);
        }
        node = tree.parent(node)?;
    }
}

/// What the line of a setting is called.
fn title_of(tree: &Tree, line: NodeId) -> String {
    let labels = tree.descendants(line).into_iter();
    let mut texts = labels.filter_map(|node| tree.get::<Label>(node));
    texts
        .next()
        .map_or_else(String::new, |label| label.text.to_string())
}

/// What is looked at, under the mouse or else with the focus: its title and what it does. With nothing, the page.
fn looked_at(tree: &Tree) -> (String, String) {
    let line = setting_at(tree, tree.hovered()).or_else(|| setting_at(tree, tree.focused()));
    if let Some(line) = line
        && let Some(help) = help::of(tree.name(line))
    {
        return (title_of(tree, line), help.to_owned());
    }
    let open = tree.resource::<Open>().map_or(PAGES[0].0, |open| open.0);
    let page = PAGES.iter().find(|(name, ..)| *name == open);
    let title = line.map(|line| title_of(tree, line));
    let title = title.unwrap_or_else(|| page.map_or("", |page| page.1).to_owned());
    (title, intro(open).to_owned())
}

/// The one place where a setting is explained.
fn explanation() -> Element<Follow> {
    follow(looked_at, |_, (title, help)| {
        column()
            .gap(u(0.6))
            .expand()
            .child(
                label(title)
                    .style("Subheading")
                    .wrap(Wrap::WordSmart)
                    .expand_x(),
            )
            .child(
                scroll_down().expand().child(
                    label(help)
                        .name("help")
                        .style("Second")
                        .wrap(Wrap::WordSmart)
                        .expand_x(),
                ),
            )
    })
    .expand()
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
