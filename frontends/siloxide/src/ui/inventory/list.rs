// SPDX-License-Identifier: GPL-3.0-or-later
//! The pack as a list that can be searched, sorted by its columns and cut down to one kind of thing.

use cotoroid_core::items::WeaponFamily;
use siloxide::input::{InputEvent, Key, MouseButton};
use siloxide::prelude::*;
use siloxide::ui::{GuiInput, LineEdit};

use super::{Shelf, Thing, change, look_for, slot_title, wear};
use crate::play::Play;
use crate::ui::bay::Frame;
use crate::ui::goods::{Order, Sieve, TABS, Tab};
use crate::ui::item_tip::About;
use crate::ui::kit::u;
use crate::ui::wares::{self, Families, Fit, cell};
use crate::ui::{hud, member};

/// How wide the column is that says what came last.
const NEWEST: f32 = 5.4;

/// Whose things are compared, for a page on which nobody stands.
fn who() -> Element<Follow> {
    follow(
        |tree| {
            let play = tree.resource::<Play>()?;
            let frame = Frame::of(tree.ui_size());
            // Beside the bay the name is over the figure.
            let is_told = frame.is_tight() || super::is_whole(tree);
            is_told.then_some(hud::name_of(play, member(tree)?))
        },
        |_, name| match name {
            Some(name) => Child::from(label(name).style("Subheading").name("person beside")),
            None => plain().untouchable().into(),
        },
    )
}

fn back_button() -> Element<Button> {
    button("Back")
        .style("Choice")
        .name("< Equipment")
        .align_y(Align::Center)
        .on_press(|tree, _| _ = super::back(tree))
}

fn search(tree: &Tree, wide: f32) -> Element<LineEdit> {
    let shelf = tree.resource::<Shelf>();
    let words = shelf.map(|shelf| shelf.sieve.words.clone());
    line_edit()
        .placeholder("Search by name")
        .clear_button()
        .text(&words.unwrap_or_default())
        .name("search")
        .min_width(u(wide))
        .align_y(Align::Center)
        .on_change(|tree, _, words| {
            let words = words.to_owned();
            change(tree, |shelf| shelf.sieve.words = words);
        })
}

/// The way back, what is looked for and the search. For all of the pack there are the kinds of things as well.
pub fn head(tree: &mut Tree) -> Element<Column> {
    let slot = tree.resource::<Shelf>().and_then(|shelf| shelf.sieve.slot);
    let title = slot.map_or("Pack", slot_title);
    let mut line = row()
        .gap(u(0.8))
        .expand_x()
        .child(label(title).style("Heading").name("title"))
        .child(who().align_y(Align::Center));
    let has_families = has_families(tree);
    let is_under = has_families && is_high(tree);
    if is_under {
        // They have a line of their own.
    } else if has_families {
        line = line.child(choice_of_weapons().align_y(Align::Center).expand_x());
    } else if let Some(slot) = slot {
        line = line.child(
            button("Show everything")
                .style("SmallButton")
                .name("slot")
                .align_y(Align::Center)
                .on_press(move |tree, _| change(tree, |shelf| look_for(shelf, slot))),
        );
    }
    let first = row()
        .gap(u(0.9))
        .child(back_button())
        .child(line)
        .child(search(
            tree,
            if has_families && !is_under {
                10.0
            } else {
                14.0
            },
        ));
    let mut all = column().align_y(Align::Center).gap(u(0.6)).child(first);
    if slot.is_none() {
        all = all.child(parts(false).expand_x());
    } else if is_under {
        all = all.child(choice_of_weapons().expand_x());
    }
    all
}

/// Whether one looks for something for a hand, and there are families of weapons to choose from.
fn has_families(tree: &Tree) -> bool {
    let shelf = tree.resource::<Shelf>();
    shelf.is_some_and(|shelf| shelf.sieve.slot.is_some() && !weapons(shelf).0.is_empty())
}

/// Whether what is above the list has two lines: all of the pack has its kinds there, and weapons their families where there
/// is no room for them beside the rest.
pub fn is_high(tree: &Tree) -> bool {
    let frame = Frame::of(tree.ui_size());
    let is_small = frame.is_tight() || frame.is_narrow();
    super::is_whole(tree) || (is_small && has_families(tree))
}

/// The families of the weapons that are listed for a slot, or that are in the pack.
fn weapons(shelf: &Shelf) -> Families {
    let goods = shelf.pack.iter().map(|thing| &thing.good);
    wares::families_of(&shelf.sieve, goods)
}

fn pick_family(tree: &mut Tree, family: Option<WeaponFamily>) {
    change(tree, |shelf| {
        shelf.sieve.family = family;
        // What was chosen for the slot is not in the list any more, perhaps.
        if shelf.row().is_none() {
            shelf.selected = None;
        }
        shelf.wants_focus = !shelf.listed.is_empty();
    });
}

/// The families of weapons, where one looks for something for a hand.
fn choice_of_weapons() -> Element<Follow> {
    follow(
        |tree| tree.resource::<Shelf>().map(weapons),
        |_, shown| match shown {
            Some(own) if !own.0.is_empty() => {
                Child::from(wares::families_beside(own, pick_family).name("families"))
            }
            _ => plain().untouchable().into(),
        },
    )
}

/// The same for the left side of a page: everything below each other.
pub fn beside(tree: &mut Tree) -> Element<Column> {
    let first = row()
        .gap(u(0.8))
        .child(back_button())
        .child(label("Pack").style("Heading").name("title"));
    column()
        .gap(u(0.9))
        .child(first)
        .child(search(tree, 6.0).expand_x())
        .child(scroll_down().expand().child(parts(true).expand_x()))
}

/// The kinds of things, with how many there are of each.
fn parts(is_below: bool) -> Element<Follow> {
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
        Some((shelf.sieve.tab, counts, weapons(shelf)))
    };
    follow(watch, move |_, shown| {
        let (chosen, counts, own) = shown.clone().unwrap_or_default();
        // The arrows go through what is listed from then on, and not through the kinds.
        let pick = |tree: &mut Tree, tab| {
            change(tree, |shelf| {
                shelf.sieve.turn_to(tab);
                shelf.wants_focus = !shelf.listed.is_empty();
            });
        };
        if is_below {
            Child::from(wares::kinds_below(counts, chosen, &own, pick, pick_family))
        } else if own.0.is_empty() {
            wares::kinds(counts, chosen, pick).into()
        } else {
            // There is one line for it. The families take the place of the other kinds, to which All leads back.
            let all = move |tree: &mut Tree| pick(tree, Tab::All);
            wares::families_in_kinds(counts[0], &own, all, pick_family).into()
        }
    })
}

/// The names of the columns, and the rows under them.
pub fn rows(fit: Fit) -> Element<Column> {
    let list = scroll_down().name("pack").expand().child(lines(fit));
    column()
        .gap(u(0.3))
        .child(titles(fit))
        .child(nothing())
        .child(list)
}

/// Pressing the name of a column sorts by it, and a second time the other way round.
fn titles(fit: Fit) -> Element<Follow> {
    let watch = move |tree: &Tree| {
        let sieve = &tree.resource::<Shelf>()?.sieve;
        let has_newest = tells_newest(sieve, fit);
        let has_bar = wares::has_bar(tree, "pack");
        let order = (sieve.order, sieve.is_reversed);
        Some((sieve.tab, order, has_newest, has_bar))
    };
    follow(watch, move |_, shown| {
        let (tab, (order, is_reversed), has_newest, has_bar) = shown.unwrap_or_default();
        let title = move |own: Order, name: &str| {
            wares::column_title(name, own == order, is_reversed, move |tree| {
                change(tree, |shelf| {
                    let sieve = &mut shelf.sieve;
                    sieve.is_reversed = sieve.order == own && !sieve.is_reversed;
                    sieve.order = own;
                });
            })
        };
        let mut titles = wares::column_titles(&wares::columns(tab, fit), title);
        if has_newest {
            titles.push((title(Order::Recent, "Newest").into(), NEWEST));
        }
        wares::titles(fit, has_bar, title(Order::Name, "Item"), titles)
    })
}

/// Whether there is a column for what came last. The numbers of weapons need its room.
fn tells_newest(sieve: &Sieve, fit: Fit) -> bool {
    fit != Fit::Tight && sieve.slot.is_none() && sieve.tab != Tab::Weapons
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
    fit: Fit,
    tab: Tab,
    is_new: bool,
    has_newest: bool,
}

fn lines(fit: Fit) -> Element<LongList> {
    let count = |tree: &Tree| {
        tree.resource::<Shelf>()
            .map_or(0, |shelf| shelf.listed.len())
    };
    let watch = move |tree: &Tree, at: usize| {
        let shelf = tree.resource::<Shelf>()?;
        let (place, can_wear) = *shelf.listed.get(at)?;
        let thing = shelf.pack.get(place)?.clone();
        Some(Shown {
            is_selected: shelf.selected == Some(thing.good.id),
            takes_focus: shelf.wants_focus && shelf.row().unwrap_or(0) == at,
            is_new: shelf.newest.contains(&thing.good.id),
            tab: shelf.sieve.tab,
            has_newest: tells_newest(&shelf.sieve, fit),
            fit,
            thing,
            can_wear,
        })
    };
    long_list(u(fit.high()), count, watch, |tree, _, shown| match shown {
        Some(shown) => Child::from(line(tree, shown)),
        None => plain().into(),
    })
    .gap(0.0, u(wares::BETWEEN))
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
    let columns = wares::columns(shown.tab, shown.fit);
    let mut cells: Vec<_> = columns.iter().map(|one| one.cell(&shown.thing)).collect();
    if shown.has_newest {
        let words = if shown.is_new { "New" } else { "" };
        cells.push(cell(words, "Strong", NEWEST));
    }
    let (thing, can_wear) = (shown.thing.clone(), shown.can_wear);
    let faint = Color::WHITE.with_alpha(if can_wear { 255 } else { 150 });
    let icon = shown.thing.icon.as_deref();
    let text = good.text();
    let takes_focus = shown.takes_focus;
    wares::row_of(
        tree,
        shown.fit,
        icon,
        &text,
        &wares::below_name(&shown.thing, shown.tab, shown.fit),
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
    .on(|tree, node, input: &GuiInput| {
        if let InputEvent::Key {
            key, pressed: true, ..
        } = input.event
            && leap(tree, node, key)
        {
            input.accept();
        }
    })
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

/// Go a page up or down in the list, or to one of its ends. Returns whether the key does that.
fn leap(tree: &mut Tree, row: NodeId, key: Key) -> bool {
    let list = tree.resource::<Rows>().map(|rows| rows.0);
    let high = |node| tree.rect(node).map_or(0.0, |rect| rect.size().y);
    let scroll = list.and_then(|list| tree.parent(list));
    let page = scroll.map_or(1_usize, |scroll| {
        (high(scroll) / high(row).max(1.0)) as usize
    });
    let page = page.saturating_sub(1).max(1);
    let Some(shelf) = tree.resource::<Shelf>() else {
        return false;
    };
    let (from, last) = (
        shelf.row().unwrap_or(0),
        shelf.listed.len().saturating_sub(1),
    );
    let to = match key {
        Key::PageUp => from.saturating_sub(page),
        Key::PageDown => (from + page).min(last),
        Key::Home => 0,
        Key::End => last,
        _ => return false,
    };
    change(tree, |shelf| {
        if let Some((place, _)) = shelf.listed.get(to) {
            shelf.selected = Some(shelf.pack[*place].good.id);
            shelf.chosen = None;
            shelf.wants_focus = true;
        }
    });
    show(tree, to);
    true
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
