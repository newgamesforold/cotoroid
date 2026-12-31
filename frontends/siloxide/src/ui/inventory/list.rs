// SPDX-License-Identifier: GPL-3.0-or-later
//! The pack as a list that can be searched, sorted by its columns and cut down to one kind of thing.

use siloxide::input::MouseButton;
use siloxide::prelude::*;

use super::{Shelf, Thing, Turn, change, look_for, slot_title, wear};
use crate::play::Play;
use crate::ui::goods::{Order, Sieve, TABS, Tab};
use crate::ui::icons;
use crate::ui::item_tip::About;
use crate::ui::kit::{Ink, row_box, u};
use crate::ui::theme::COLORS;

/// How high a row is.
const HIGH: f32 = 3.9;
/// How wide the picture and the columns after the name are.
const PICTURE: f32 = 3.5;
const WIDE: [f32; 4] = [6.0, 7.4, 6.6, 5.4];

/// Which columns there are for a kind of things. The others have no numbers to compare.
fn columns(tab: Tab) -> Vec<(Order, &'static str, f32)> {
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
    all.push((Order::Recent, "Newest", WIDE[3]));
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
        let kinds = TABS.into_iter().zip(counts);
        // A kind of which there is nothing leads nowhere.
        let kinds = kinds.filter(|((tab, _), count)| *count > 0 || *tab == chosen);
        flow()
            .gap(u(0.4), u(0.3))
            .children(kinds.map(|((tab, name), count)| {
                button(&format!("{name}  {count}"))
                    .style("SmallButton")
                    .toggle()
                    .on_if(tab == chosen)
                    .name(name)
                    .on_press(move |tree, _| change(tree, |shelf| shelf.sieve.turn_to(tab)))
            }))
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
        Some((sieve.tab, sieve.order, sieve.is_reversed))
    };
    follow(watch, |_, shown| {
        let (tab, order, is_reversed) = shown.unwrap_or_default();
        let title = move |own: Order, name: &str| {
            let is_on = own == order;
            let arrow = match (is_on, is_reversed) {
                (false, _) => "",
                (true, false) => "  ▼",
                (true, true) => "  ▲",
            };
            button(&format!("{name}{arrow}"))
                .style("ColumnTitle")
                .toggle()
                .on_if(is_on)
                .name(&format!("sort by {name}"))
                .on_press(move |tree, _| {
                    change(tree, |shelf| {
                        let sieve = &mut shelf.sieve;
                        sieve.is_reversed = sieve.order == own && !sieve.is_reversed;
                        sieve.order = own;
                    });
                })
        };
        let mut line = row()
            .gap(u(0.6))
            .child(plain().min_size(u(PICTURE), 0.0))
            .child(title(Order::Name, "Item").align_x(Align::Start).expand_x());
        for (own, name, wide) in columns(tab) {
            line = line.child(row().min_width(u(wide)).child(title(own, name)));
        }
        // The bar beside the rows.
        line.child(plain().min_size(u(0.35), 0.0))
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
    tab: Tab,
    is_new: bool,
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
            is_new: shelf.newest.contains(&thing.good.id),
            tab: shelf.sieve.tab,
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

/// By how much something is better than what is worn, with an arrow and in words.
pub(super) fn difference(gain: i32) -> (String, Turn) {
    let by = super::super::figures::number(f64::from(gain.abs()) / 10.0);
    match gain {
        0 => ("Same".to_owned(), Turn::Same),
        1.. => (format!("▲ {by} more"), Turn::Better),
        _ => (format!("▼ {by} less"), Turn::Worse),
    }
}

fn line(tree: &Tree, shown: &Shown) -> Element<ButtonBox> {
    let good = &shown.thing.good;
    let id = good.id;
    let is_on = shown.is_selected;
    let side = u(PICTURE - 0.3);
    let picture: Child = match icons::icon(tree, shown.thing.icon.as_deref(), side) {
        Some(picture) => center().min_size(u(PICTURE), 0.0).child(picture).into(),
        None => plain().min_size(u(PICTURE), 0.0).untouchable().into(),
    };
    let mut names = column().expand_x().align_y(Align::Center).child(
        label(&good.text())
            .style(if is_on { "GoldStrong" } else { "Strong" })
            .ellipsis(),
    );
    let about = about(shown);
    if !about.is_empty() {
        names = names.child(label(&about).style("Faint").ellipsis());
    }
    let mut content = row().gap(u(0.6)).child(picture).child(names);
    for (order, _, wide) in columns(shown.tab) {
        let cell = |text: &str, style: &str| {
            label(text)
                .style(style)
                .ellipsis()
                .min_width(u(wide))
                .align_y(Align::Center)
        };
        content = content.child(match order {
            Order::Worth => cell(&shown.thing.worth, "Strong"),
            Order::Gain => {
                let (text, turn) = good.gain.map(difference).unwrap_or_default();
                cell(&text, "Ordinary").ink(match turn {
                    Turn::Better => COLORS.better,
                    Turn::Same => COLORS.text_2,
                    Turn::Worse => COLORS.worse,
                })
            }
            Order::Type => cell(&good.kind(), "Second"),
            _ => cell(if shown.is_new { "New" } else { "" }, "Strong"),
        });
    }
    let (thing, can_wear) = (shown.thing.clone(), shown.can_wear);
    let faint = Color::WHITE.with_alpha(if can_wear { 255 } else { 150 });
    row_box(margin(u(0.2)).child(content), is_on, false)
        .min_height(u(HIGH))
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

/// What is told under the name of a thing: what its column does not say already.
fn about(shown: &Shown) -> String {
    let good = &shown.thing.good;
    if shown.tab == Tab::Weapons {
        let hands = if shown.thing.takes_both_hands {
            "Both hands"
        } else {
            "One hand"
        };
        return format!("{hands}, critical {}", shown.thing.critical);
    }
    if !shown.thing.worth.is_empty() {
        let what = if good.class() == crate::ui::goods::Class::Weapon {
            "damage"
        } else {
            "defence"
        };
        return format!("{} {what}", shown.thing.worth);
    }
    String::new()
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
