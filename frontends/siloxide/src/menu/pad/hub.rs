// SPDX-License-Identifier: GPL-3.0-or-later
//! The way through all pages with a gamepad: Start opens the last one, the shoulder buttons go from one to the next, and the
//! strip at the top of each says which there are. The rules of `pad_hub.gd`.

use siloxide::input::PadButton;
use siloxide::prelude::*;

use super::Pad;
use crate::ui::page::TABS;
use crate::ui::{self, Page, Shown, shown};

/// Whether the pages are gone through, and where it was left. It is over as soon as no page is open.
#[derive(Debug, Default)]
pub struct Hub {
    is_open: bool,
    last: usize,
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
