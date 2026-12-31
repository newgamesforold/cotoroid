// SPDX-License-Identifier: GPL-3.0-or-later
//! The pack as a list that can be searched, sorted by its columns and cut down to one kind of thing.

use siloxide::input::MouseButton;
use siloxide::prelude::*;

use super::{Shelf, Thing, change, look_for, slot_title, wear};
use crate::play::Play;
use crate::ui::bay::Frame;
use crate::ui::goods::{Order, Sieve, TABS, Tab};
use crate::ui::item_tip::About;
use crate::ui::kit::u;
use crate::ui::wares::{self, HIGH, cell, change_cell};

/// How wide the columns after the name are.
const WIDE: [f32; 4] = [6.0, 7.4, 6.6, 5.4];

/// Which columns there are for a kind of things. The others have no numbers to compare.
fn columns(tab: Tab, is_tight: bool) -> Vec<(Order, &'static str, f32)> {
    let worth = match tab {
        Tab::Weapons => Some("Damage"),
        Tab::Armour => Some("Defence"),
        _ => None,
    };
    let mut all = Vec::new();
    if let Some(worth) = worth {
        all.push((Order::Worth, worth, WIDE[0]));
        all.push((Order::Gain, "Against now", WIDE[1]));
    } else {
        all.push((Order::Type, "Kind", WIDE[0] + WIDE[1]));
    }
    // Where there is little room, names are worth more.
    if !is_tight {
        all.push((Order::Recent, "Newest", WIDE[3]));
    }
    all
}

/// The way back, what is looked for, the search and the kinds of things.
pub fn head(tree: &mut Tree) -> Element<Column> {
    let shelf = tree.resource::<Shelf>();
    let words = shelf.map(|shelf| shelf.sieve.words.clone());
    let title = follow(
        |tree| tree.resource::<Shelf>().and_then(|shelf| shelf.sieve.slot),
        |_, slot| {
            let mut line = row().gap(u(0.8)).align_y(Align::Center);
            let title = slot.map_or("Pack", slot_title);
            line = line.child(label(title).style("Heading").name("title"));
            if let Some(slot) = *slot {
                line = line.child(
                    button("Show everything")
                        .style("SmallButton")
                        .name("slot")
                        .align_y(Align::Center)
                        .on_press(move |tree, _| change(tree, |shelf| look_for(shelf, slot))),
                );
            }
            line
        },
    );
    let first = row()
        .gap(u(0.9))
        .child(
            button("Back")
                .style("Choice")
                .name("< Equipment")
                .align_y(Align::Center)
                .on_press(|tree, _| _ = super::back(tree)),
        )
        .child(title.expand_x())
        .child(
            line_edit()
                .placeholder("Search by name")
                .clear_button()
                .text(&words.unwrap_or_default())
                .name("search")
                .min_width(u(14.0))
                .align_y(Align::Center)
                .on_change(|tree, _, words| {
                    let words = words.to_owned();
                    change(tree, |shelf| shelf.sieve.words = words);
                }),
        );
    column()
        .align_y(Align::Center)
        .gap(u(0.6))
        .child(first)
        .child(parts().expand_x())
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
        wares::kinds(counts, chosen, |tree, tab| {
            change(tree, |shelf| shelf.sieve.turn_to(tab));
        })
    })
}

/// The names of the columns, and the rows under them.
pub fn rows() -> Element<Column> {
    let list = scroll_down().name("pack").expand().child(lines());
    column()
        .gap(u(0.3))
        .child(titles())
        .child(nothing())
        .child(list)
}

/// Pressing the name of a column sorts by it, and a second time the other way round.
fn titles() -> Element<Follow> {
    let watch = |tree: &Tree| {
        let sieve = &tree.resource::<Shelf>()?.sieve;
        let shown = (sieve.tab, sieve.order, sieve.is_reversed);
        Some((shown, Frame::of(tree.ui_size()).is_tight()))
    };
    follow(watch, |_, shown| {
        let ((tab, order, is_reversed), is_tight) = shown.unwrap_or_default();
        let title = move |own: Order, name: &str| {
            wares::column_title(name, own == order, is_reversed, move |tree| {
                change(tree, |shelf| {
                    let sieve = &mut shelf.sieve;
                    sieve.is_reversed = sieve.order == own && !sieve.is_reversed;
                    sieve.order = own;
                });
            })
        };
        let columns = columns(tab, is_tight)
            .into_iter()
            .map(|(own, name, wide)| (title(own, name), wide));
        wares::titles(title(Order::Name, "Item"), columns)
    })
}

/// Why the list is empty.
fn nothing() -> Element<Follow> {
    let watch = |tree: &Tree| {
        let shelf = tree.resource::<Shelf>()?;
        (shelf.listed.is_empty()).then_some(shelf.pack.is_empty())
    };
    follow(watch, |_, shown| match shown {
        Some(true) => Child::from(label("The pack is empty.").style("Second")),
        Some(false) => {
            let text = "Nothing in the pack matches. Clear the search or choose All.";
            label(text).style("Second").wrap(Wrap::WordSmart).into()
        }
        None => plain().untouchable().into(),
    })
}

/// A line as it is shown.
#[derive(Debug, Clone, PartialEq)]
struct Shown {
    thing: Thing,
    can_wear: bool,
    is_selected: bool,
    takes_focus: bool,
    is_tight: bool,
    tab: Tab,
    is_new: bool,
}

fn lines() -> Element<LongList> {
    let count = |tree: &Tree| {
        tree.resource::<Shelf>()
            .map_or(0, |shelf| shelf.listed.len())
    };
    let watch = |tree: &Tree, at: usize| {
        let shelf = tree.resource::<Shelf>()?;
        let (place, can_wear) = *shelf.listed.get(at)?;
        let thing = shelf.pack.get(place)?.clone();
        Some(Shown {
            is_selected: shelf.selected == Some(thing.good.id),
            takes_focus: shelf.wants_focus && shelf.row().unwrap_or(0) == at,
            is_new: shelf.newest.contains(&thing.good.id),
            tab: shelf.sieve.tab,
            is_tight: Frame::of(tree.ui_size()).is_tight(),
            thing,
            can_wear,
        })
    };
    long_list(u(HIGH), count, watch, |tree, _, shown| match shown {
        Some(shown) => Child::from(line(tree, shown)),
        None => plain().into(),
    })
    .gap(0.0, u(0.25))
    .expand_x()
    .then(|tree, list| _ = tree.insert_resource(Rows(list)))
}

/// The list. A resource of the tree.
#[derive(Debug)]
struct Rows(NodeId);

/// Scroll to a row, once the list has it.
pub(super) fn show(tree: &mut Tree, row: usize) {
    tree.defer(move |tree| {
        let list = tree.resource::<Rows>().map(|rows| rows.0);
        if let Some(list) = list.and_then(|list| tree.get_mut::<LongList>(list)) {
            list.show(row);
        }
    });
}

fn line(tree: &Tree, shown: &Shown) -> Element<ButtonBox> {
    let good = &shown.thing.good;
    let id = good.id;
    let cells = columns(shown.tab, shown.is_tight)
        .into_iter()
        .map(|(order, _, wide)| match order {
            Order::Worth => cell(&shown.thing.worth, "Strong", wide),
            Order::Gain => change_cell(good.gain, wide),
            Order::Type => cell(&good.kind(), "Second", wide),
            _ => cell(if shown.is_new { "New" } else { "" }, "Strong", wide),
        })
        .collect();
    let (thing, can_wear) = (shown.thing.clone(), shown.can_wear);
    let faint = Color::WHITE.with_alpha(if can_wear { 255 } else { 150 });
    let icon = shown.thing.icon.as_deref();
    let text = good.text();
    let takes_focus = shown.takes_focus;
    wares::row_of(
        tree,
        icon,
        &text,
        &wares::below_name(&shown.thing, shown.tab),
        cells,
        shown.is_selected,
    )
    .name(&good.name)
    .tint(faint)
    .on::<FocusEntered>(move |tree, _, _| select(tree, id))
    .on_click(move |tree, _, click| {
        select(tree, id);
        if click.double && click.button == MouseButton::Left {
            wear(tree);
        }
    })
    .on_press(|tree, _| wares::to_deeds(tree))
    .tooltip_with(move |tree, tip| tell(tree, tip, &thing, can_wear))
    .then(move |tree, node| {
        if takes_focus {
            tree.defer(move |tree| {
                tree.grab_focus(node);
                if let Some(shelf) = tree.resource_mut::<Shelf>() {
                    shelf.wants_focus = false;
                }
            });
        }
    })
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
