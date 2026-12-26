// SPDX-License-Identifier: GPL-3.0-or-later
//! The pack as a list that can be searched, sorted and cut down to one kind of thing.

use siloxide::input::MouseButton;
use siloxide::prelude::*;

use super::{Shelf, Thing, change, look_for, slot_title, wear};
use crate::play::Play;
use crate::ui::goods::{Good, ORDERS, Sieve, TABS};
use crate::ui::item_tip::About;
use crate::ui::kit::{Line, u};

/// How high a line is, with much room and with little.
const HEIGHTS: [f32; 2] = [2.9, 2.0];

pub fn pack(tree: &mut Tree) -> Child {
    let shelf = tree.resource::<Shelf>();
    let sieve = shelf.map(|shelf| shelf.sieve.clone()).unwrap_or_default();
    let order = ORDERS.iter().position(|(order, _)| *order == sieve.order);
    let tools = row()
        .gap(u(0.4))
        .child(
            line_edit()
                .placeholder("Search by name")
                .clear_button()
                .text(&sieve.words)
                .name("search")
                .expand_x()
                .on_change(|tree, _, words| {
                    let words = words.to_owned();
                    change(tree, |shelf| shelf.sieve.words = words);
                }),
        )
        .child(
            option_button(ORDERS.map(|(_, name)| format!("Sort: {name}")))
                .selected(order.unwrap_or(0))
                .style("Choice")
                .name("sort")
                .on_select(|tree, _, place| {
                    change(tree, |shelf| shelf.sieve.order = ORDERS[place].0);
                }),
        )
        .child(
            button("Reverse")
                .style("Line")
                .toggle()
                .on_if(sieve.is_reversed)
                .on_press(|tree, _| {
                    change(tree, |shelf| shelf.sieve.is_reversed ^= true);
                }),
        );
    column()
        .gap(u(0.5))
        .expand()
        .child(head())
        .child(parts().expand_x())
        .child(tools)
        .child(nothing())
        .child(scroll_down().name("pack").expand().child(lines()))
        .into()
}

fn head() -> Element<Follow> {
    let watch = |tree: &Tree| {
        let shelf = tree.resource::<Shelf>();
        shelf.map(|shelf| (shelf.sieve.slot, shelf.is_compact))
    };
    follow(watch, |_, shown| {
        let (slot, is_compact) = shown.unwrap_or_default();
        let mut line = row()
            .gap(u(0.7))
            .child(
                button("< Equipment")
                    .style("Choice")
                    .on_press(|tree, _| _ = super::back(tree)),
            )
            .child(label("Pack").style("Strong").align_y(Align::Center));
        if let Some(slot) = slot {
            let text = format!("SLOT: {}   x", slot_title(slot).to_uppercase());
            line = line.child(
                button(&text)
                    .style("Choice")
                    .name("slot")
                    .on_press(move |tree, _| change(tree, |shelf| look_for(shelf, slot))),
            );
        }
        let density = if is_compact { "Compact" } else { "Comfortable" };
        line.child(spacer()).child(
            button(density)
                .style("Choice")
                .on_press(|tree, _| change(tree, |shelf| shelf.is_compact ^= true)),
        )
    })
}

/// The kinds of things, with how many there are of each.
fn parts() -> Element<Follow> {
    let watch = |tree: &Tree| {
        let shelf = tree.resource::<Shelf>()?;
        let of = |sieve: &Sieve| {
            let goods = shelf.pack.iter().map(|thing| &thing.good);
            goods.filter(|good| sieve.keeps(good)).count()
        };
        let counts = TABS.map(|(tab, _)| {
            of(&Sieve {
                tab,
                // Where one looks for something for a slot, only that is counted.
                slot: shelf.sieve.slot.filter(|_| tab == shelf.sieve.tab),
                ..Sieve::default()
            })
        });
        Some((shelf.sieve.tab, counts))
    };
    follow(watch, |_, shown| {
        let (chosen, counts) = shown.unwrap_or_default();
        flow()
            .gap(u(0.25), u(0.25))
            .children(TABS.into_iter().zip(counts).map(|((tab, name), count)| {
                button(&format!("{name} ({count})"))
                    .style("Line")
                    .toggle()
                    .on_if(tab == chosen)
                    .name(name)
                    .on_press(move |tree, _| change(tree, |shelf| shelf.sieve.turn_to(tab)))
            }))
    })
}

/// Why the list is empty.
fn nothing() -> Element<Follow> {
    let watch = |tree: &Tree| {
        let shelf = tree.resource::<Shelf>()?;
        (shelf.listed.is_empty()).then_some(shelf.pack.is_empty())
    };
    follow(watch, |_, shown| match shown {
        Some(true) => Child::from(label("Nothing here").style("Faint")),
        Some(false) => label("Nothing matches").style("Faint").into(),
        None => plain().untouchable().into(),
    })
}

/// A line as it is shown.
#[derive(Debug, Clone, PartialEq)]
struct Shown {
    thing: Thing,
    can_wear: bool,
    is_selected: bool,
    height: f32,
}

fn lines() -> Element<LongList> {
    let count = |tree: &Tree| {
        tree.resource::<Shelf>()
            .map_or(0, |shelf| shelf.listed.len())
    };
    let watch = |tree: &Tree, place: usize| {
        let shelf = tree.resource::<Shelf>()?;
        let (place, can_wear) = *shelf.listed.get(place)?;
        let thing = shelf.pack.get(place)?.clone();
        Some(Shown {
            is_selected: shelf.selected == Some(thing.good.id),
            thing,
            can_wear,
            height: u(HEIGHTS[usize::from(shelf.is_compact)]),
        })
    };
    long_list(u(HEIGHTS[1]), count, watch, |tree, _, shown| match shown {
        Some(shown) => Child::from(line(tree, shown)),
        None => plain().into(),
    })
    .gap(0.0, u(0.2))
    .expand_x()
}

fn line(tree: &Tree, shown: &Shown) -> Element<ButtonBox> {
    let good: &Good = &shown.thing.good;
    let id = good.id;
    let line = Line {
        name: good.text(),
        icon: shown.thing.icon.clone(),
        side: good.kind(),
        is_on: shown.is_selected,
        is_disabled: false,
    };
    let (thing, can_wear) = (shown.thing.clone(), shown.can_wear);
    let faint = Color::WHITE.with_alpha(if can_wear { 255 } else { 128 });
    line.element(tree, shown.height)
        .name(&good.name)
        .label(&good.text())
        .tint(faint)
        .expand_x()
        .on::<FocusEntered>(move |tree, _, _| select(tree, id))
        .on_click(move |tree, _, click| {
            select(tree, id);
            if click.double && click.button == MouseButton::Left {
                wear(tree);
            }
        })
        .tooltip_with(move |tree, tip| tell(tree, tip, &thing, can_wear))
}

fn select(tree: &mut Tree, id: cotoroid_protocol::ItemId) {
    let shelf = tree.resource::<Shelf>();
    if shelf.is_some_and(|shelf| shelf.selected != Some(id)) {
        change(tree, |shelf| {
            shelf.selected = Some(id);
            shelf.chosen = None;
        });
    }
}

fn tell(tree: &mut Tree, tip: NodeId, thing: &Thing, can_wear: bool) {
    let (Some(shelf), Some(play)) = (tree.resource::<Shelf>(), tree.resource::<Play>()) else {
        return;
    };
    let goes_to = shelf.member.and_then(|member| {
        let legal = super::legal(play, member, thing.good.id);
        super::destination(&legal, shelf.sieve.slot, shelf.chosen)
    });
    let worn = goes_to.and_then(|slot| shelf.worn_in(slot));
    let mut about = About::thing(play, shelf.member, thing, goes_to, worn);
    if !can_wear {
        "This member cannot wear it in that slot.".clone_into(&mut about.note);
    }
    about.element().add(tree, tip);
}
