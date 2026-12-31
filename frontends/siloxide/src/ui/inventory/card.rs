// SPDX-License-Identifier: GPL-3.0-or-later
//! The thing that is selected: what it does beside what is worn, where it goes and what can be done with it.

use siloxide::prelude::*;

use super::{Shelf, change, emptied, slot_title, take_off, use_up, wear};
use crate::play::Play;
use crate::ui::figures::{Turn, brief, dice_text};
use crate::ui::item_tip::About;
use crate::ui::kit::Ink;
use crate::ui::kit::u;
use crate::ui::theme::COLORS;
use crate::ui::{hud, icons};
use cotoroid_protocol::ItemId;

/// All that the card shows.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Shown {
    id: ItemId,
    about: About,
    icon: Option<String>,
    member: String,
    is_leader: bool,
    is_usable: bool,
    is_mine: bool,
    /// Where it is worn.
    worn: Option<u8>,
    /// Whether it is something to wear at all.
    is_gear: bool,
    legal: Vec<u8>,
    goes_to: Option<u8>,
    /// Whether the slot was chosen before the thing, so that there is nothing to choose.
    is_fixed: bool,
    takes_both_hands: bool,
    /// How heavy it is in the left hand.
    is_light: Option<bool>,
    returned: Vec<String>,
}

fn shown(tree: &Tree) -> Option<Shown> {
    let (shelf, play) = (tree.resource::<Shelf>()?, tree.resource::<Play>()?);
    let (id, member) = (shelf.selected?, shelf.member?);
    let worn = shelf.worn_as(id);
    let thing = worn.map(|(_, thing)| thing).or_else(|| shelf.in_pack(id))?;
    let slot = worn.map(|(slot, _)| slot).or(shelf.compared);
    let other = slot.filter(|_| worn.is_none());
    let other = other.and_then(|slot| shelf.worn_in(slot));
    let returned = shelf
        .goes_to
        .map(|slot| emptied(slot, thing.takes_both_hands));
    let returned = returned.iter().flatten();
    let returned = returned.filter_map(|slot| shelf.worn_in(*slot));
    Some(Shown {
        id,
        about: About::thing(play, Some(member), thing, slot, other),
        icon: thing.icon.clone(),
        member: hud::name_of(play, member),
        is_leader: shelf.is_leader,
        is_usable: thing.good.is_usable,
        is_mine: play.stepper.is_mine(id),
        worn: worn.map(|(slot, _)| slot),
        is_gear: thing.good.slots != 0,
        legal: shelf.legal.clone(),
        goes_to: shelf.goes_to,
        is_fixed: shelf
            .sieve
            .slot
            .is_some_and(|slot| shelf.legal.contains(&slot)),
        takes_both_hands: thing.takes_both_hands,
        is_light: play.stepper.light_off_hand(member, id),
        returned: returned.map(|thing| thing.good.name.clone()).collect(),
    })
}

/// The card, with everything side by side, or below each other if it is `narrow`.
pub fn card(narrow: bool) -> Element<Follow> {
    follow(shown, move |tree, shown| match shown {
        Some(shown) if narrow => Child::from(narrowly(shown)),
        Some(shown) => filled(tree, shown).into(),
        None => label("Choose something in the list to see it here.")
            .style("Second")
            .align_y(Align::Center)
            .text_align(Align::Center)
            .into(),
    })
}

fn text(words: &str) -> Element<Label> {
    label(words).wrap(Wrap::WordSmart).expand_x()
}

/// What it is and does, in words.
fn told(shown: &Shown) -> Element<Column> {
    let about = &shown.about;
    let mut words = column()
        .gap(u(0.25))
        .expand_x()
        .child(text(&about.title).style("Item").name("title"));
    let where_to = places(shown);
    if let Some(dice) = dice_text(&about.facts) {
        words = words.child(text(&dice).style("Second"));
    }
    if !where_to.is_empty() {
        words = words.child(text(&where_to).style("Faint"));
    }
    for property in &about.properties {
        words = words.child(text(&property.text).ink(match property.turn {
            Turn::Better => COLORS.better,
            Turn::Same => COLORS.text,
            Turn::Worse => COLORS.worse,
        }));
    }
    if !about.blocks.is_empty() {
        words = words.child(text(&about.blocks).ink(COLORS.worse));
    }
    if !about.text.is_empty() {
        words = words.child(text(&about.text).style("Second"));
    }
    words
}

fn buttons(shown: &Shown) -> Element<Column> {
    let mut buttons = column()
        .gap(u(0.4))
        .min_width(u(11.5))
        .align_y(Align::Center);
    for deed in deeds(shown) {
        buttons = buttons.child(deed);
    }
    buttons
}

fn narrowly(shown: &Shown) -> Element<Column> {
    let mut all = column()
        .gap(u(0.6))
        .child(scroll_down().expand().child(told(shown)));
    if !shown.about.facts.is_empty() {
        all = all.child(comparison(&shown.about));
    }
    all.child(buttons(shown).align_y(Align::End))
}

fn filled(tree: &mut Tree, shown: &Shown) -> Element<Row> {
    let mut all = row().gap(u(1.0));
    if let Some(icon) = icons::icon(tree, shown.icon.as_deref(), u(4.6)) {
        all = all.child(icon.align_y(Align::Center));
    }
    // A long text never pushes the buttons out of the page.
    all = all.child(scroll_down().expand().child(told(shown)));
    let about = &shown.about;
    if !about.facts.is_empty() {
        all = all.child(comparison(about).align_y(Align::Center));
    }
    all.child(buttons(shown))
}

/// The numbers of what is worn beside those with the thing, line by line.
fn comparison(about: &About) -> Element<Grid> {
    let has_worn = !about.now.is_empty();
    let head = |words: &str| label(words).style("Caption");
    let mut table = grid(if has_worn { 4 } else { 2 }).gap(u(1.0), u(0.15));
    if has_worn {
        table = table
            .child(plain())
            .child(head("Now"))
            .child(head("With this"))
            .child(plain());
    }
    for fact in brief(&about.facts) {
        table = table.child(label(fact.brief()).style("Second"));
        if has_worn {
            let now = about.now.iter().find(|now| now.name == fact.name);
            let now = now.map_or("", |now| now.short.as_str());
            table = table.child(label(now).style("Ordinary"));
        }
        table = table.child(label(&fact.short).style("Strong"));
        if has_worn {
            let sign = match fact.turn {
                Turn::Better => "▲ ",
                Turn::Same => "",
                Turn::Worse => "▼ ",
            };
            let change = label(&format!("{sign}{}", fact.change)).name("change");
            table = table.child(change.ink(match fact.turn {
                Turn::Better => COLORS.better,
                Turn::Same => COLORS.text_2,
                Turn::Worse => COLORS.worse,
            }));
        }
    }
    table
}

/// Where the thing is worn or could be.
fn places(shown: &Shown) -> String {
    let who = &shown.member;
    if let Some(slot) = shown.worn {
        return format!("Worn by {who}: {}", slot_title(slot).to_lowercase());
    }
    if !shown.is_gear {
        return String::new();
    }
    if shown.legal.is_empty() {
        return format!("{who} cannot wear this.");
    }
    let mut lines = Vec::new();
    if shown.takes_both_hands {
        lines.push("Needs both hands.");
    }
    match shown.is_light {
        Some(true) => lines.push("Light in the left hand: the right one hits as well as it can."),
        Some(false) => lines.push("Heavy in the left hand: the right one hits less often."),
        None => {}
    }
    lines.join(" ")
}

/// The main button, with what it does under its name.
fn main_button(name: &str, below: &str) -> Element<ButtonBox> {
    let ink = || Style::default().text(COLORS.on_highlight);
    let mut words = column().child(
        label(name)
            .style("Item")
            .look(ink())
            .text_align(Align::Center),
    );
    if !below.is_empty() {
        words = words.child(
            label(below)
                .style("Faint")
                .look(ink())
                .balanced()
                .max_lines(2)
                .text_align(Align::Center),
        );
    }
    button_box(words).style("Primary").name(name).label(name)
}

fn deeds(shown: &Shown) -> Vec<Child> {
    let mut deeds: Vec<Child> = Vec::new();
    if shown.worn.is_some() {
        deeds.push(
            button("Take off")
                .style("Choice")
                .name("Unequip")
                .on_press(|tree, _| take_off(tree))
                .into(),
        );
    } else if shown.is_gear {
        if shown.legal.len() > 1 && !shown.is_fixed {
            let legal = shown.legal.clone();
            let place = legal.iter().position(|slot| Some(*slot) == shown.goes_to);
            let choice = option_button(legal.iter().map(|slot| slot_title(*slot)))
                .selected(place.unwrap_or(0))
                .style("Choice")
                .name("goes to")
                .on_select(move |tree, _, place| {
                    let slot = legal.get(place).copied();
                    change(tree, |shelf| shelf.chosen = slot);
                });
            deeds.push(choice.into());
        }
        deeds.push(match shown.goes_to {
            Some(slot) => {
                let below = if shown.returned.is_empty() {
                    slot_title(slot).to_owned()
                } else {
                    format!("Replaces {}", shown.returned.join(" and "))
                };
                main_button("Equip", &below)
                    .on_press(|tree, _| wear(tree))
                    .into()
            }
            None => button("Equip")
                .style("Primary")
                .name("Equip")
                .disabled(true)
                .tooltip(&format!("{} cannot wear this.", shown.member))
                .into(),
        });
    }
    if shown.is_usable {
        let id = shown.id;
        let words = if shown.is_mine { "Lay it here" } else { "Use" };
        // What is mainly there to be used has the main button.
        let style = if shown.is_gear { "Choice" } else { "Primary" };
        let deed = button(words)
            .style(style)
            .disabled(!shown.is_leader || shown.worn.is_some())
            .on_press(move |tree, _| use_up(tree, id));
        deeds.push(
            if shown.is_leader {
                deed
            } else {
                deed.tooltip("Only the controlled character uses items.")
            }
            .into(),
        );
    }
    deeds
}
