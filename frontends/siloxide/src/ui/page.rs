// SPDX-License-Identifier: GPL-3.0-or-later
//! The frame of every page that covers the world: the lit display behind it, a strip at the top with the way to the other pages,
//! and one at the foot with the keys and what went wrong (section 6 of `specs/ui-design-language.md`).

use siloxide::prelude::*;

use super::bay::{Around, Frame, Put, Spot, around};
use super::kit::{self, u};
use super::{Page, Screens, Shown, backdrop, hints, map, open, shown};
use crate::menu::pad;

/// The pages that lead to each other, in the order of the strip. The last one is there only for the gamepad, which has no other
/// button for it.
pub(crate) const TABS: [(Page, &str); 8] = [
    (Page::Inventory, "Inventory"),
    (Page::Character, "Character"),
    (Page::Abilities, "Powers"),
    (Page::Party, "Party"),
    (Page::Journal, "Journal"),
    (Page::Map, "Map"),
    (Page::Log, "Messages"),
    (Page::Settings, "Settings"),
];
/// A strip narrower than this names only the page that is open, and the second is for the gamepad.
const ALL_FIT: f32 = 50.0;
const ALL_FIT_PAD: f32 = 78.0;

/// A strip along the top or the foot of the page.
fn strip(from: fn(&Frame) -> [f32; 2], broad: [bool; 4]) -> Spot {
    Spot::straight(move |frame| {
        let [top, bottom] = from(frame);
        Rect {
            min: Vec2::new(frame.left + frame.margin(), top),
            max: Vec2::new(frame.right - frame.margin(), bottom),
        }
    })
    .broad(broad)
}

/// From the edge of the window to a strip.
fn edge(frame: &Frame) -> f32 {
    if frame.is_tight() { 0.5 } else { 0.9 }
}

fn top() -> Spot {
    strip(
        |frame| [u(edge(frame)), frame.top() - u(1.1)],
        [false, false, true, true],
    )
}

fn foot() -> Spot {
    let range = |frame: &Frame| [frame.foot() + u(0.9), frame.height() - u(edge(frame))];
    strip(range, [true, true, false, false])
}

/// Everything between the two strips.
#[must_use]
pub fn between() -> Spot {
    Spot::straight(|frame| Rect {
        min: Vec2::new(frame.left + frame.margin(), frame.top()),
        max: Vec2::new(frame.right - frame.margin(), frame.foot()),
    })
}

/// What the way to the other pages depends on.
#[derive(Debug, Clone, PartialEq)]
struct Way {
    page: Option<Page>,
    /// The shoulder buttons turn the pages.
    is_pad: bool,
    is_tight: bool,
    has_room: bool,
}

impl Way {
    fn of(tree: &Tree) -> Self {
        let frame = Frame::of(tree.ui_size());
        let goes_through = pad::goes_through_pages(tree);
        let is_there = |page: &Page| {
            let tabs = TABS.iter().any(|(tab, _)| tab == page);
            tabs && (goes_through || *page != Page::Settings)
        };
        let page = match shown(tree) {
            Shown::Page(page) => Some(page).filter(is_there),
            _ => None,
        };
        let is_pad = goes_through && pad::uses_pad(tree);
        let need = if is_pad { ALL_FIT_PAD } else { ALL_FIT };
        Self {
            page,
            is_pad,
            is_tight: frame.is_tight(),
            has_room: frame.right - frame.left >= u(need),
        }
    }
}

/// The way to the other pages. Nothing for what is no page of the party, such as a store.
fn tabs(title: &str) -> Element<Follow> {
    let title = title.to_owned();
    follow(Way::of, move |_, way| {
        let Some(now) = way.page else {
            return Child::from(
                label(&title)
                    .style("Heading")
                    .name("title")
                    .align_y(Align::Center),
            );
        };
        let shown = TABS
            .iter()
            .filter(|(tab, _)| way.is_pad || now == Page::Settings || *tab != Page::Settings);
        let shown: Vec<_> = shown.collect();
        let at = shown.iter().position(|(tab, _)| *tab == now);
        let beside = |step: usize| shown[(at.unwrap_or(0) + step) % shown.len()].0;
        // The page before this and the one after it: buttons of the gamepad, or arrows where the names have no room.
        let turn = |button_name: &str, arrow: &str, page: Page| -> Option<Child> {
            if way.is_pad {
                return Some(kit::cap(button_name).into());
            }
            let arrow = button(arrow).style("Tab").name(button_name);
            (!way.has_room).then(|| arrow.on_press(move |tree, _| turn_to(tree, page)).into())
        };
        let before = turn("LB", "‹", beside(shown.len() - 1));
        let after = turn("RB", "›", beside(1));
        let names = shown
            .iter()
            .filter(|(tab, _)| way.has_room || *tab == now)
            .map(|(tab, name)| {
                let tab = *tab;
                button(name)
                    .style("Tab")
                    .toggle()
                    .on_if(tab == now)
                    .name(&format!("tab {name}"))
                    .on_press(move |tree, _| turn_to(tree, tab))
            });
        row()
            .gap(u(if way.is_tight { 0.0 } else { 0.3 }))
            .align_y(Align::Center)
            .children(before)
            .children(names)
            .children(after)
            .into()
    })
}

fn turn_to(tree: &mut Tree, page: Page) {
    if page == Page::Map {
        map::visit(tree);
    } else {
        open(tree, Some(page));
    }
}

/// A part of the room between the two strips. `range` is given the edges of all of it, and says where the part begins and ends.
pub(crate) fn column_of(
    range: impl Fn(&Frame, [f32; 2]) -> [f32; 2] + 'static,
    broad: [bool; 4],
) -> Spot {
    Spot::straight(move |frame| {
        let [left, right] = range(
            frame,
            [frame.left + frame.margin(), frame.right - frame.margin()],
        );
        Rect {
            min: Vec2::new(left, frame.top()),
            max: Vec2::new(right, frame.foot()),
        }
    })
    .broad(broad)
}

/// A page: what is behind it, the strips, and between them the parts of `body`, each at its [`Spot`]. `beside` is at the right of the
/// strip at the top.
pub(crate) fn page(
    title: &str,
    beside: impl Into<Child>,
    behind: Element<Plain>,
    body: Element<Around>,
) -> Element<Plain> {
    let head = row()
        .gap(u(1.0))
        .align_y(Align::Center)
        .child(tabs(title))
        .child(row().expand_x().align_y(Align::Center).child(beside));
    let below = row()
        .gap(u(2.0))
        .align_y(Align::Center)
        .child(hints::foot().expand_x())
        .child(message_line());
    between_strips(head, below, behind, body)
}

/// The frame of a page with strips of its own, such as that of the making of a character.
pub(crate) fn between_strips(
    head: Element<Row>,
    below: Element<Row>,
    behind: Element<Plain>,
    body: Element<Around>,
) -> Element<Plain> {
    let (top, foot) = (top(), foot());
    let strips = around()
        .put(&top, top.panel("Strip", 0.0, inset(head)).name("top strip"))
        .put(
            &foot,
            foot.panel("Strip", 0.0, inset(below)).name("foot strip"),
        );
    plain()
        .fill()
        .mouse(MouseFilter::Stop)
        .child(behind)
        .child(body.fill().name("sheet"))
        .child(strips.fill())
}

fn inset(content: Element<Row>) -> Element<Margin> {
    let mut sides = margin(0.0);
    sides = sides.with(|margin| (margin.0.left, margin.0.right) = (u(1.0), u(1.0)));
    sides.expand().child(content.expand())
}

/// A page without a bay whose content is one panel.
pub(crate) fn workspace(
    title: &str,
    beside: impl Into<Child>,
    content: impl Into<Child>,
) -> Element<Plain> {
    let spot = between().broad([true; 4]);
    let body = around().put(&spot, spot.panel("Sheet", u(1.2), content));
    page(title, beside, backdrop::plainly(), body)
}

/// The last thing that did not work, or that did, for the foot of a page.
pub(crate) fn message_line() -> Element<Follow> {
    follow(
        |tree| {
            let screens = tree.resource::<Screens>();
            screens.map(|screens| (screens.message.clone(), screens.is_praise))
        },
        |_, message| {
            let (message, is_praise) = message.clone().unwrap_or_default();
            if message.is_empty() {
                return Child::from(plain().untouchable());
            }
            label(&message)
                .style(if is_praise { "SmallGood" } else { "SmallError" })
                .wrap(Wrap::WordSmart)
                .max_lines(2)
                .min_width(u(24.0))
                .text_align(Align::End)
                .align_y(Align::Center)
                .into()
        },
    )
}
