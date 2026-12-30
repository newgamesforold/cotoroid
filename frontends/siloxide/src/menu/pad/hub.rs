// SPDX-License-Identifier: GPL-3.0-or-later
//! The way through all pages with a gamepad: Start opens the last one, the shoulder buttons go from one to the next, and a
//! strip above them says which there are. The rules of `pad_hub.gd`.

use siloxide::input::PadButton;
use siloxide::prelude::*;

use super::{Pad, uses_pad};
use crate::ui::theme::SIZE;
use crate::ui::{self, Page, Shown, shown};

/// The pages in their order, with their names on the strip.
const TABS: [(Page, &str); 8] = [
    (Page::Inventory, "Inventory"),
    (Page::Character, "Character"),
    (Page::Abilities, "Abilities"),
    (Page::Journal, "Journal"),
    (Page::Map, "Map"),
    (Page::Party, "Party"),
    (Page::Log, "Log"),
    (Page::Settings, "Options"),
];
/// Where the strip is from the top, and how high.
const TOP: f32 = 0.2 * SIZE;
const HEIGHT: f32 = 2.3 * SIZE;

/// Whether the pages are gone through, and where it was left. It is over as soon as no page is open.
#[derive(Debug, Default)]
pub struct Hub {
    is_open: bool,
    last: usize,
}

/// The strip above the pages.
pub fn spawn(tree: &mut Tree, parent: NodeId) {
    let strip = follow(
        |tree| {
            let hub = &tree.resource::<Pad>()?.hub;
            hub.is_open.then(|| (hub.last, uses_pad(tree)))
        },
        |_, open| {
            let Some((at, is_pad)) = *open else {
                return Child::from(plain().untouchable());
            };
            let side =
                |text: &str| is_pad.then(|| label(text).style("SmallGold").align_y(Align::Center));
            let tabs = TABS.iter().enumerate().map(|(place, (_, name))| {
                button(name)
                    .style("Choice")
                    .name(&format!("tab {name}"))
                    .focus(FocusMode::None)
                    .toggle()
                    .on_if(place == at)
                    .on_press(move |tree, _| show(tree, place))
            });
            let tabs = row()
                .gap(0.4 * SIZE)
                .children(side("LB"))
                .children(tabs)
                .children(side("RB"));
            panel().style("Small").child(tabs).name("hub").into()
        },
    );
    let place = column()
        .fill()
        .mouse(MouseFilter::Ignore)
        .child(plain().min_height(TOP).untouchable())
        .child(strip.align_x(Align::Center).min_height(HEIGHT))
        .control(|control| control.z = 1);
    tree.add(parent, place);
}

fn show(tree: &mut Tree, place: usize) {
    if let Some(pad) = tree.resource_mut::<Pad>() {
        pad.hub = Hub {
            is_open: true,
            last: place,
        };
        ui::open(tree, Some(TABS[place].0));
    }
}

/// Open the page that was looked at last.
pub fn open(tree: &mut Tree) {
    let last = tree.resource::<Pad>().map_or(0, |pad| pad.hub.last);
    show(tree, last);
}

/// The place of the page that is open, while the pages are gone through.
fn at(tree: &Tree) -> Option<usize> {
    let hub = &tree.resource::<Pad>()?.hub;
    let Shown::Page(page) = shown(tree) else {
        return None;
    };
    let place = TABS.iter().position(|(own, _)| *own == page);
    place.filter(|_| hub.is_open)
}

pub fn is_open(tree: &Tree) -> bool {
    at(tree).is_some()
}

/// Whether the button was for this.
pub fn press(tree: &mut Tree, button: PadButton) -> bool {
    let Some(at) = at(tree) else { return false };
    let count = TABS.len();
    match button {
        PadButton::Start => ui::open(tree, None),
        PadButton::LeftShoulder => show(tree, (at + count - 1) % count),
        PadButton::RightShoulder => show(tree, (at + 1) % count),
        _ => return false,
    }
    true
}

/// It ends with the last page. Something that belongs to a page, such as rising a level, is not a page of its own here.
pub fn update(tree: &mut Tree) {
    let is_over = !matches!(shown(tree), Shown::Page(page) if page != Page::Pause);
    if is_over && let Some(pad) = tree.resource_mut::<Pad>() {
        pad.hub.is_open = false;
    }
}
