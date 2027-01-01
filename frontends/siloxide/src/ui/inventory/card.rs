// SPDX-License-Identifier: GPL-3.0-or-later
//! The thing that is selected: what it does beside what is worn, where it goes and what can be done with it.

use siloxide::prelude::*;

use super::{Shelf, change, emptied, slot_title, take_off, use_up, wear};
use crate::play::Play;
use crate::ui::bay::Frame;
use crate::ui::item_tip::About;
use crate::ui::kit::u;
use crate::ui::thing_model::{self, Model};
use crate::ui::wares;
use crate::ui::wares::{comparison, main_button, told};
use crate::ui::{hud, icons};
use cotoroid_protocol::ItemId;

/// How wide the model of the thing is beside its words.
const PICTURE: f32 = 11.0;
/// The same where the page is not wide.
const SMALL_PICTURE: f32 = 6.0;

/// All that the card shows.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Shown {
    id: ItemId,
    about: About,
    icon: Option<String>,
    /// Its model, where there is room for one.
    model: Option<Model>,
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
        model: match worn {
            Some((slot, _)) => thing_model::of(play, member, slot, thing),
            None => thing_model::tried(play, member, thing, slot),
        },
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
        Some(shown) if narrow => Child::from(narrowly(tree, shown)),
        Some(shown) => filled(tree, shown).into(),
        None => label("Choose something in the list to see it here.")
            .style("Second")
            .align_y(Align::Center)
            .text_align(Align::Center)
            .into(),
    })
}

fn buttons(shown: &Shown) -> Element<Column> {
    let mut buttons = column()
        .gap(u(0.4))
        .min_width(u(11.5))
        .align_y(Align::Center);
    for deed in deeds(shown) {
        buttons = buttons.child(deed);
    }
    wares::deeds_of(buttons)
}

/// What the card is about: what is in use, or what was chosen in the list.
fn caption(shown: &Shown) -> Element<Label> {
    let words = if shown.worn.is_some() {
        "In use now"
    } else {
        "Chosen"
    };
    label(words).style("Subheading").name("card is about")
}

fn narrowly(tree: &mut Tree, shown: &Shown) -> Element<Column> {
    let mut all = column().gap(u(0.6)).child(caption(shown));
    let is_tight = Frame::of(tree.ui_size()).is_tight();
    if !is_tight {
        let picture: Option<Child> = match &shown.model {
            Some(model) => Some(thing_model::view(model).min_size(0.0, u(10.0)).into()),
            None => icons::icon(tree, shown.icon.as_deref(), u(6.0))
                .map(|icon| center().min_size(0.0, u(10.0)).child(icon).into()),
        };
        all = all.children(picture);
    }
    let has_facts = !shown.about.facts.is_empty();
    // Where the words would have no room beside the numbers, all of it is scrolled.
    if is_tight && has_facts {
        let title = label(&shown.about.title).style("Item").name("title");
        all = all.child(title.ellipsis());
        let mut rest = shown.about.clone();
        rest.title.clear();
        let both = column()
            .gap(u(0.6))
            .expand_x()
            .child(comparison(&shown.about))
            .child(told(&rest, &places(shown)));
        all = all.child(scroll_down().expand().child(both));
    } else {
        let words = told(&shown.about, &places(shown));
        all = all.child(scroll_down().expand().child(words));
        if has_facts {
            all = all.child(comparison(&shown.about));
        }
    }
    all.child(buttons(shown).align_y(Align::End))
}

fn filled(tree: &mut Tree, shown: &Shown) -> Element<Row> {
    let mut all = row().gap(u(1.0));
    let is_narrow = Frame::of(tree.ui_size()).is_narrow();
    let wide = u(if is_narrow { SMALL_PICTURE } else { PICTURE });
    let picture: Option<Child> = match &shown.model {
        Some(model) => Some(thing_model::view(model).min_size(wide, 0.0).into()),
        None => icons::icon(tree, shown.icon.as_deref(), u(4.6)).map(|icon| {
            let place = center().min_size(wide, 0.0);
            place.child(icon).into()
        }),
    };
    all = all.children(picture);
    // A long text never pushes the buttons out of the page.
    let words = column().expand().child(caption(shown)).child(
        scroll_down()
            .expand()
            .child(told(&shown.about, &places(shown))),
    );
    all = all.child(words);
    let about = &shown.about;
    if !about.facts.is_empty() {
        all = all.child(comparison(about).align_y(Align::Center));
    }
    all.child(buttons(shown))
}

/// Where the thing is worn or could be.
fn places(shown: &Shown) -> String {
    let who = &shown.member;
    // The title of the list says where it is worn, and the figure on whom.
    if !shown.is_gear || shown.worn.is_some() {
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
