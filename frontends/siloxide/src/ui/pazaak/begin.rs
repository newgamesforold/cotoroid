// SPDX-License-Identifier: GPL-3.0-or-later
//! Before a match of pazaak: the stake, and the ten cards of the side deck.

use cotoroid_frontend::stepper::{SIDE_DECK_SIZE, card_help};
use cotoroid_protocol::{PazaakCard, PazaakView};
use siloxide::prelude::*;

use super::cards::{Face, Kind, place};
use super::{Choices, choices, grouped, middle, send, sides};
use crate::ui::bay::{Around, Put, around};
use crate::ui::kit::Ink;
use crate::ui::kit::u;
use crate::ui::section_title;
use crate::ui::theme::COLORS;

/// The widths of the cards one holds, and of those beside a count.
const HELD: f32 = 3.6;
const COUNTED: f32 = 1.3;
const QUICK_STAKES: [u32; 6] = [10, 25, 50, 100, 250, 500];

/// The stakes that one click sets: the three largest that are allowed, and the most there can be.
fn quick_stakes(most: u32) -> Vec<u32> {
    let mut stakes: Vec<u32> = QUICK_STAKES
        .into_iter()
        .filter(|stake| *stake < most)
        .collect();
    stakes.drain(..stakes.len().saturating_sub(3));
    if most > 0 {
        stakes.push(most);
    }
    stakes
}

/// The stake at the left, the side deck in the middle, and the cards one holds at the right.
pub(super) fn beginning(
    view: &PazaakView,
    choices: &Choices,
    held: &[PazaakCard],
    is_tight: bool,
) -> Element<Around> {
    let [left, right] = sides(0.0, true);
    let pad = u(if is_tight { 0.6 } else { 1.0 });
    let middle = middle(1.0);
    around()
        .put(&left, left.panel("Sheet", pad, stake(view, choices, held)))
        .put(&middle, deck_of(choices, held, is_tight))
        .put(
            &right,
            right.panel("Sheet", pad, cards_held(choices, held, is_tight)),
        )
}

fn stake(view: &PazaakView, chosen: &Choices, held: &[PazaakCard]) -> Element<Column> {
    let (stake, most) = (chosen.stake, view.max_bet);
    let set = |to: u32| {
        move |tree: &mut Tree, _: NodeId| {
            if let Some(choices) = choices(tree) {
                choices.stake = to;
            }
        }
    };
    // The core wants at least one credit, unless nothing can be staked at all.
    let least = most.min(1);
    let mut all = column()
        .gap(u(0.5))
        .expand_x()
        .child(label("Before the match").style("Heading"))
        .child(section_title("Stake"));
    if most > 0 {
        let step = |sign: &str, to: u32| {
            button(sign)
                .name(if to > stake {
                    "stake more"
                } else {
                    "stake less"
                })
                .style("SmallButton")
                .min_size(u(2.0), u(2.0))
                .align_y(Align::Center)
                .disabled(to == stake)
                .on_press(set(to))
        };
        let number = label(&stake.to_string())
            .style("Heading")
            .align_x(Align::Center)
            .name("stake");
        let steps = row()
            .gap(u(0.8))
            .child(step("\u{2212}", stake.saturating_sub(1).max(least)))
            .child(center().min_size(u(5.0), 0.0).child(number))
            .child(step("+", stake.saturating_add(1).min(most)));
        let quick = quick_stakes(most).into_iter().map(|to| {
            let name = if to == most {
                format!("Max {to}")
            } else {
                to.to_string()
            };
            button(&name)
                .name(&format!("stake {to}"))
                .style("SmallButton")
                .toggle()
                .on_if(to == stake)
                .on_press(set(to))
        });
        all = all
            .child(steps)
            .child(flow().gap(u(0.4), u(0.4)).expand_x().children(quick));
    }
    let note = if most > 0 {
        format!(
            "From 1 to {most}. The call allows {} and you have {} credits.",
            grouped(view.max_wager),
            grouped(view.credits)
        )
    } else {
        "No stake on this match.".to_owned()
    };
    all = all
        .child(text(&note))
        .child(section_title("Your side deck"))
        .child(mix(chosen, held))
        .child(text(
            if held.iter().any(|card| Kind::of(*card).is_special()) {
                "Point at a special card to read what it does."
            } else {
                "A flip card plays as plus or minus: your pick."
            },
        ));
    let is_ready = chosen.deck.len() == SIDE_DECK_SIZE.min(held.len());
    column()
        .gap(u(0.6))
        .expand()
        .child(scroll_down().expand().child(all))
        .child(
            button("Start")
                .style("Primary")
                .min_size(0.0, u(2.8))
                .expand_x()
                .disabled(!is_ready)
                .tooltip(if is_ready {
                    ""
                } else {
                    "Choose ten cards for the side deck first."
                })
                .on_press(|tree, _| start(tree)),
        )
}

fn text(words: &str) -> Element<Label> {
    label(words).style("Faint").wrap(Wrap::WordSmart).expand_x()
}

impl Kind {
    fn is_special(self) -> bool {
        matches!(self, Self::Either | Self::Special)
    }
}

/// How many of each kind are in the deck.
fn mix(chosen: &Choices, held: &[PazaakCard]) -> Element<Flow> {
    let deck = chosen.deck.iter().filter_map(|place| held.get(*place));
    let kinds: Vec<Kind> = deck.map(|card| Kind::of(*card)).collect();
    let has_special = held.iter().any(|card| Kind::of(*card).is_special());
    let entry = |kind: Kind, sign: &str, name: &str, color: Color| {
        let count = kinds
            .iter()
            .filter(|own| **own == kind || kind == Kind::Special && own.is_special());
        let face = Face {
            kind,
            text: sign.to_owned(),
            is_small: true,
            is_faint: false,
            is_new: false,
        };
        let count = label(&format!("{} {name}", count.count()));
        row()
            .gap(u(0.4))
            .child(face.show(COUNTED))
            .child(count.ink(color).align_y(Align::Center))
    };
    let mut all = flow()
        .gap(u(0.9), u(0.4))
        .expand_x()
        .child(entry(Kind::Plus, "+", "plus", COLORS.force))
        .child(entry(Kind::Minus, "\u{2212}", "minus", COLORS.worse))
        .child(entry(Kind::Flip, "\u{b1}", "flip", COLORS.worse));
    if has_special {
        all = all.child(entry(Kind::Special, "x2", "special", COLORS.highlight));
    }
    all
}

/// The ten places of the side deck, in the bay.
fn deck_of(chosen: &Choices, held: &[PazaakCard], is_tight: bool) -> Element<Column> {
    let width = if is_tight { 2.6 } else { 3.8 };
    let deck = chosen.deck.iter().filter_map(|place| held.get(*place));
    let mut tray: Vec<Child> = deck
        .map(|card| Face::of(*card).small().show(width).into())
        .collect();
    while tray.len() < SIDE_DECK_SIZE {
        tray.push(place(width).into());
    }
    let title = format!("Side deck \u{b7} {} of {SIDE_DECK_SIZE}", chosen.deck.len());
    let line = |words: &str, style: &str| {
        label(words)
            .style(style)
            .wrap(Wrap::WordSmart)
            .text_align(Align::Center)
            .expand_x()
    };
    column()
        .gap(u(0.8))
        .align_y(Align::Center)
        .child(line(&title, "Subheading").name("side deck"))
        .child(center().child(grid(5).gap(u(0.35), u(0.35)).children(tray)))
        .child(line(
            "The match deals you four of these at random.",
            "Faint",
        ))
}

fn cards_held(chosen: &Choices, held: &[PazaakCard], is_tight: bool) -> Element<Column> {
    let width = if is_tight { 2.8 } else { HELD };
    let is_full = chosen.deck.len() >= SIDE_DECK_SIZE;
    let cards = held.iter().enumerate().map(|(place, card)| {
        let is_chosen = chosen.deck.contains(&place);
        Face::of(*card)
            .button(width)
            .toggle()
            .on_if(is_chosen)
            .disabled(is_full && !is_chosen)
            .tooltip(card_help(*card))
            .on_press(move |tree, _| {
                if let Some(choices) = choices(tree)
                    && !choices.deck.remove(&place)
                {
                    choices.deck.insert(place);
                }
            })
    });
    let note = if held.is_empty() {
        "No Pazaak cards are held: you play without a side deck."
    } else {
        "Click a held card to choose or release it."
    };
    column()
        .gap(u(0.6))
        .expand()
        .child(label("Cards held").style("Heading"))
        .child(text(note))
        .child(
            scroll_down()
                .expand()
                .child(flow().gap(u(0.45), u(0.45)).expand_x().children(cards)),
        )
}

fn start(tree: &mut Tree) {
    let Some(choices) = choices(tree).map(|choices| choices.clone()) else {
        return;
    };
    send(tree, |play| {
        let held = play.stepper.pazaak_cards_held();
        let deck: Vec<_> = choices
            .deck
            .iter()
            .filter_map(|place| held.get(*place).copied())
            .collect();
        if !deck.is_empty() {
            _ = play.stepper.set_pazaak_side_deck(Some(deck));
        }
        play.stepper.pazaak_wager(choices.stake)
    });
}

#[cfg(test)]
mod tests {
    use super::quick_stakes;

    #[test]
    fn the_quick_stakes_are_the_largest_that_are_allowed() {
        assert_eq!(quick_stakes(0), Vec::<u32>::new());
        assert_eq!(quick_stakes(5), [5]);
        assert_eq!(quick_stakes(50), [10, 25, 50]);
        assert_eq!(quick_stakes(400), [50, 100, 250, 400]);
    }
}
