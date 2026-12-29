// SPDX-License-Identifier: GPL-3.0-or-later
//! The thing that is selected: what it does beside what is worn, where it goes and what can be done with it.

use siloxide::prelude::*;

use super::{Shelf, change, emptied, slot_title, take_off, use_up, wear};
use crate::play::Play;
use crate::ui::item_tip::About;
use crate::ui::kit::Ink;
use crate::ui::kit::u;
use crate::ui::theme::WARN;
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

pub fn card(_: &mut Tree) -> Child {
    let content = follow(shown, |tree, shown| match shown {
        Some(shown) => filled(tree, shown),
        None => column()
            .gap(u(0.5))
            .child(label("Nothing selected").uppercase().style("Subheading"))
            .child(
                label(
                    "Select an item in the list, or a slot on the equipment page, to see it here.",
                )
                .wrap(Wrap::WordSmart)
                .expand_x(),
            ),
    });
    panel()
        .style("Card")
        .name("card")
        .expand()
        .child(content.expand())
        .into()
}

fn text(words: &str) -> Element<Label> {
    label(words).wrap(Wrap::WordSmart).expand_x()
}

fn filled(tree: &mut Tree, shown: &Shown) -> Element<Column> {
    let about = &shown.about;
    let mut head = row().gap(u(0.7));
    if let Some(icon) = icons::icon(tree, shown.icon.as_deref(), u(4.5)) {
        head = head.child(icon);
    }
    head = head.child(text(&about.title).style("Name").align_y(Align::Center));
    let mut words = column()
        .gap(u(0.4))
        .expand_x()
        .child(head)
        .child(label(&about.kind).uppercase().style("Subheading"));
    let where_to = places(shown);
    if !where_to.is_empty() {
        words = words.child(text(&where_to));
    }
    words = words.child(about.numbers());
    if !about.blocks.is_empty() {
        words = words.child(text(&about.blocks).ink(WARN));
    }
    let what = if about.text.is_empty() {
        "(no description)"
    } else {
        &about.text
    };
    words = words.child(text(what));
    // A long text never pushes the buttons out of the page.
    let mut all = column()
        .gap(u(0.4))
        .expand()
        .child(scroll_down().expand().child(words));
    for deed in deeds(shown) {
        all = all.child(deed);
    }
    all
}

/// Where the thing is worn or could be.
fn places(shown: &Shown) -> String {
    let who = &shown.member;
    if let Some(slot) = shown.worn {
        return format!("Worn by {who} in: {}", slot_title(slot));
    }
    if !shown.is_gear {
        return String::new();
    }
    if shown.legal.is_empty() {
        return format!("No legal slot for {who}.");
    }
    let names: Vec<_> = shown.legal.iter().map(|slot| slot_title(*slot)).collect();
    let mut lines = vec![format!("Fits for {who}: {}", names.join(", "))];
    if shown.takes_both_hands {
        lines.push("Uses both hands: the off hand is emptied.".to_owned());
    }
    match shown.is_light {
        Some(true) => lines.push(
            "Light in the off hand: main-hand penalty 2 lower when dual-wielding.".to_owned(),
        ),
        Some(false) => lines.push(
            "Not light in the off hand: full main-hand penalty when dual-wielding.".to_owned(),
        ),
        None => {}
    }
    lines.join("\n")
}

fn deeds(shown: &Shown) -> Vec<Child> {
    let mut deeds: Vec<Child> = Vec::new();
    if shown.worn.is_some() {
        deeds.push(
            button("Unequip (returns to the pack)")
                .style("Choice")
                .name("Unequip")
                .expand_x()
                .on_press(|tree, _| take_off(tree))
                .into(),
        );
    } else if shown.is_gear {
        if shown.legal.len() > 1 {
            let legal = shown.legal.clone();
            let place = legal.iter().position(|slot| Some(*slot) == shown.goes_to);
            let choice = option_button(legal.iter().map(|slot| slot_title(*slot)))
                .selected(place.unwrap_or(0))
                .style("Choice")
                .name("goes to")
                .disabled(shown.is_fixed)
                .expand_x()
                .on_select(move |tree, _, place| {
                    let slot = legal.get(place).copied();
                    change(tree, |shelf| shelf.chosen = slot);
                });
            let line = row()
                .gap(u(0.5))
                .child(label("Slot:").style("Faint").align_y(Align::Center));
            deeds.push(line.child(choice).into());
        }
        if !shown.returned.is_empty() {
            let line = format!("Returns to the pack: {}", shown.returned.join(", "));
            deeds.push(text(&line).ink(WARN).into());
        }
        let line = match shown.goes_to {
            Some(slot) => format!("Equip to: {}", slot_title(slot)),
            None => format!("{} cannot equip this", shown.member),
        };
        deeds.push(
            button(&line)
                .style("Primary")
                .name("Equip")
                .disabled(shown.goes_to.is_none())
                .expand_x()
                .on_press(|tree, _| wear(tree))
                .into(),
        );
    }
    if shown.is_usable {
        let id = shown.id;
        let words = if shown.is_mine { "Lay it here" } else { "Use" };
        let deed = button(words)
            .style("Primary")
            .disabled(!shown.is_leader || shown.worn.is_some())
            .expand_x()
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
