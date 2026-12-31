// SPDX-License-Identifier: GPL-3.0-or-later
//! The keys and buttons at the foot of the pages (`UI.key_hints`). They are the keys as they are bound, or the buttons if a
//! gamepad was used last, and only what works here.

use siloxide::prelude::*;

use super::kit::{key_hint, u};
use super::{Page, Shown, inventory, shown};
use crate::menu::{first_run, pad, title};

/// What a hint is about, before it is written for the keyboard or the gamepad.
#[derive(Debug, Clone, Copy)]
enum Keys {
    /// The arrows up and down.
    UpDown,
    LeftRight,
    /// From one thing to the next.
    Move,
    /// Press what has the focus.
    Accept,
    /// Escape and what stands for it.
    Back,
    /// The key of the page, or Escape.
    Close(&'static str),
    /// The next of the party.
    Member,
    /// The parts of the pack.
    Tabs,
    /// What is done to the save that has the focus.
    Rename,
    Delete,
    /// Closer to the map and further from it.
    Zoom,
    /// The button that a gamepad alone has for something.
    Swap,
    /// Empty the box that is open.
    TakeAll,
}

type Hints = Vec<(Keys, &'static str)>;

/// The key of an action as it is bound.
fn key(tree: &Tree, action: &str) -> String {
    let input = tree.resource::<Input>();
    input.map(|input| input.label(action)).unwrap_or_default()
}

fn text(tree: &Tree, keys: Keys) -> String {
    let is_pad = pad::uses_pad(tree);
    let either = |button: &str, key: &str| if is_pad { button } else { key }.to_owned();
    match keys {
        Keys::UpDown => either("D-pad", "Up / Down"),
        Keys::LeftRight => either("D-pad", "Left / Right"),
        Keys::Move => either("D-pad", "Tab"),
        Keys::Accept => either("A", "Enter"),
        Keys::Back if is_pad => "B".to_owned(),
        Keys::Back => key(tree, "close_panel"),
        // Start closes only the pages that are gone through with it.
        Keys::Close(_) if is_pad && pad::goes_through_pages(tree) => "Start / B".to_owned(),
        Keys::Close(_) if is_pad => "B".to_owned(),
        Keys::Close(page) => format!("{} / {}", key(tree, page), key(tree, "close_panel")),
        Keys::Member if is_pad => "Y".to_owned(),
        Keys::Member => key(tree, "next_party_member"),
        Keys::Tabs if is_pad => "LT / RT".to_owned(),
        Keys::Tabs => format!(
            "{} / {}",
            key(tree, "inventory_prev_tab"),
            key(tree, "inventory_next_tab")
        ),
        Keys::Rename => either("X", "F2"),
        Keys::Delete => either("Y", "Del"),
        Keys::Zoom => either("LT / RT", "PgUp / PgDn"),
        // With keys one gets there with the arrows.
        Keys::Swap => either("X", ""),
        Keys::TakeAll if is_pad => "X".to_owned(),
        Keys::TakeAll => key(tree, "loot_take_all"),
    }
}

/// What takes everything out of a box, for the button that does the same.
pub(super) fn take_all(tree: &Tree) -> String {
    text(tree, Keys::TakeAll)
}

/// What can be done where the player is.
fn of(tree: &Tree) -> Hints {
    use Keys::*;
    if let Some(page) = title::page(tree) {
        return match page {
            title::Page::Settings | title::Page::Mods => vec![(Back, "Back")],
            title::Page::FirstRun if first_run::can_quit(tree) => vec![(Back, "Quit")],
            _ => Vec::new(),
        };
    }
    let move_select = |back| vec![(UpDown, "Move"), (Accept, "Select"), (Back, back)];
    match shown(tree) {
        Shown::PartySelection => vec![(Move, "Move"), (Accept, "Choose or release")],
        Shown::GalaxyMap => vec![
            (LeftRight, "Choose a planet"),
            (Accept, "Travel"),
            (Back, "Cancel"),
        ],
        Shown::Pazaak => vec![
            (Move, "Move between cards"),
            (Accept, "Play or choose"),
            (Swap, "Other sign"),
        ],
        Shown::Workbench => vec![(UpDown, "Browse"), (Accept, "Select"), (Back, "Close")],
        Shown::Swoop => vec![(UpDown, "Browse"), (Accept, "Fit part"), (Back, "Close")],
        Shown::Store => vec![
            (UpDown, "Browse"),
            (Accept, "Select"),
            (Back, "Close"),
            (Swap, "Other list"),
        ],
        Shown::Page(page) => match page {
            Page::Inventory => {
                let mut hints = vec![(Member, "Member")];
                if inventory::is_pack(tree) {
                    if inventory::is_whole(tree) {
                        hints.push((Tabs, "Kind"));
                    }
                    hints.push((Accept, "Select"));
                    if inventory::can_clear_slot(tree) {
                        hints.push((Swap, "Take off"));
                    }
                } else {
                    hints.push((Accept, "Open slot"));
                }
                hints.push((Back, "Back"));
                hints
            }
            Page::Character => vec![
                (UpDown, "Move"),
                (Accept, "Select"),
                (Member, "Next member"),
                (Close("open_character"), "Close"),
            ],
            Page::Abilities => vec![
                (Move, "Move"),
                (Accept, "Use"),
                (Close("open_abilities"), "Close"),
            ],
            Page::Journal => vec![(UpDown, "Quests"), (Close("open_journal"), "Close")],
            Page::Log => vec![(UpDown, "Scroll"), (Close("open_log"), "Close")],
            Page::Map => vec![
                (UpDown, "Notes"),
                (Zoom, "Zoom"),
                (Close("open_map"), "Close"),
            ],
            Page::Party => vec![(Move, "Move"), (Close("open_party"), "Close")],
            Page::LevelUp => move_select("Cancel"),
            Page::Pause | Page::Settings => move_select("Back"),
            Page::Load | Page::Save => {
                let mut hints = move_select("Back");
                hints.extend([(Rename, "Rename"), (Delete, "Delete")]);
                hints
            }
            _ => Vec::new(),
        },
        _ => Vec::new(),
    }
}

/// The keys on their caps, each with what it does.
fn caps<'a>(hints: impl Iterator<Item = (&'a str, &'a str)>) -> Element<Flow> {
    flow()
        .gap(u(1.4), u(0.3))
        .name("key hints")
        .expand_x()
        .untouchable()
        .children(hints.map(|(key, what)| key_hint(key, what)))
}

/// The line of hints, or nothing where there is none.
fn line(wanted: impl Fn(&Tree) -> bool + 'static) -> Element<Follow> {
    follow(
        move |tree| {
            let hints = if wanted(tree) { of(tree) } else { Vec::new() };
            let written = hints.into_iter().filter_map(|(keys, what)| {
                let key = text(tree, keys);
                (!key.is_empty()).then_some((key, what))
            });
            written.collect::<Vec<_>>()
        },
        |_, hints| -> Child {
            if hints.is_empty() {
                return plain().untouchable().into();
            }
            caps(hints.iter().map(|(key, what)| (key.as_str(), *what))).into()
        },
    )
}

/// For the foot of a page.
pub(crate) fn foot() -> Element<Follow> {
    line(|_| true)
}

/// For a box in the middle, of which only some are pages of their own. The list of saves at the title has the hints of the
/// title around it already.
pub(super) fn in_box() -> Element<Follow> {
    follow(
        |tree| title::page(tree) == Some(title::Page::Load),
        |_, at_title| -> Child {
            if *at_title {
                saves_at_title().into()
            } else {
                line(|tree| {
                    matches!(
                        shown(tree),
                        Shown::Page(Page::Pause | Page::Load | Page::Save)
                    )
                })
                .into()
            }
        },
    )
}

fn saves_at_title() -> Element<Follow> {
    follow(
        |tree| {
            [(Keys::Rename, "Rename"), (Keys::Delete, "Delete")]
                .map(|(keys, what)| (text(tree, keys), what))
        },
        |_, hints| caps(hints.iter().map(|(key, what)| (key.as_str(), *what))),
    )
}
