// SPDX-License-Identifier: GPL-3.0-or-later
//! The frame of every page that covers the world: the lit display behind it, a strip at the top with the way to the other pages,
//! and one at the foot with the keys and what went wrong (section 6 of `specs/ui-design-language.md`).

use siloxide::prelude::*;
use siloxide::ui::{Control, Grow, Widget};

use super::bay::{Around, Frame, Put, Spot, around};
use super::kit::u;
use super::{Page, Screens, Shown, backdrop, hints, map, open, shown};

/// The pages that lead to each other, in the order of the strip.
const TABS: [(Page, &str); 7] = [
    (Page::Inventory, "Inventory"),
    (Page::Character, "Character"),
    (Page::Abilities, "Powers"),
    (Page::Party, "Party"),
    (Page::Journal, "Journal"),
    (Page::Map, "Map"),
    (Page::Log, "Messages"),
];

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

/// The way to the other pages. Nothing for what is no page of the party, such as a store.
fn tabs(title: &str) -> Element<Follow> {
    let title = title.to_owned();
    follow(
        |tree| {
            let page = match shown(tree) {
                Shown::Page(page) => Some(page),
                _ => None,
            };
            (page, Frame::of(tree.ui_size()).is_tight())
        },
        move |_, (page, is_tight)| {
            let is_tab = |one: &Page| TABS.iter().any(|(tab, _)| tab == one);
            let Some(now) = page.filter(is_tab) else {
                return Child::from(
                    label(&title)
                        .style("Heading")
                        .name("title")
                        .align_y(Align::Center),
                );
            };
            row()
                .gap(u(if *is_tight { 0.0 } else { 0.3 }))
                .align_y(Align::Center)
                .children(TABS.map(|(tab, name)| {
                    button(name)
                        .style("Tab")
                        .toggle()
                        .on_if(tab == now)
                        .name(&format!("tab {name}"))
                        .on_press(move |tree, _| turn_to(tree, tab))
                }))
                .into()
        },
    )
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

/// Fill the window less a margin, but no wider than 16:9, in the middle: a wider window has room at the sides then, and no
/// stretched page.
pub(crate) fn framed<W: Widget>(page: Element<W>, margin: f32) -> Element<W> {
    page.place(Place::Full, margin)
        .grow(Grow::Both, Grow::End)
        // At once as well: the behaviour first runs in the next frame, and the page would be seen wide until then.
        .then(move |tree, node| Framed { margin }.keep(tree, node))
        .behavior(Framed { margin })
}

/// The widest that a page gets in a window of this height.
fn widest(height: f32, margin: f32) -> f32 {
    (height - 2.0 * margin).max(0.0) * 16.0 / 9.0
}

/// Keeps a page to its shape, also when the window or the size of the interface changes.
#[derive(Debug)]
struct Framed {
    margin: f32,
}

impl Framed {
    fn keep(&self, tree: &mut Tree, node: NodeId) {
        let most = widest(tree.ui_size().y, self.margin);
        let has = tree.get::<Control>(node).map(|control| control.max_size.x);
        // To change a control costs a new layout, even if it is as it was.
        if has != Some(most)
            && let Some(control) = tree.control(node)
        {
            control.max_size.x = most;
        }
    }
}

impl Behavior for Framed {
    fn process(&mut self, tree: &mut Tree, node: NodeId, _: f32) {
        self.keep(tree, node);
    }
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
