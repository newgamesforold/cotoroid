// SPDX-License-Identifier: GPL-3.0-or-later
//! A match of pazaak (`pazaak_panel.gd`). The core deals, counts, plays the other side and says what can be done; the side deck and the
//! stake are chosen here first.

use std::collections::BTreeSet;

use cotoroid_protocol::{CommandId, PazaakCard, PazaakMatchEnd, PazaakStage, PazaakView};
use siloxide::prelude::*;

use crate::ui::kit::Ink;

mod begin;
mod cards;
mod game;

use super::kit::u;
use super::theme::COLORS;
use super::{Screens, ask, hud, modal, with_play, workspace};
use crate::play::Play;

/// The total nobody may go beyond.
const TARGET: i32 = 20;
/// From here on another card is dangerous.
const CLOSE_AT: i32 = 18;
/// While one learns to play: a turn that ends with this much, or a side that stands with less than that, is asked about.
const END_TURN_AT: i32 = 16;
const STAND_BELOW: i32 = 14;

/// What is chosen so far.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Choices {
    /// Which match it is for.
    serial: u64,
    /// Places in the list of cards that the party holds.
    deck: BTreeSet<usize>,
    stake: u32,
    /// What the player is asked about once more, and why.
    doubt: Option<(Deed, String)>,
    /// The end of this match was not told yet.
    is_open: bool,
}

fn choices(tree: &mut Tree) -> Option<&mut Choices> {
    tree.resource_mut::<Screens>()
        .map(|screens| &mut screens.pazaak)
}

/// Which of the cards one holds are those of the deck. A card that is held twice counts twice.
fn places(held: &[PazaakCard], deck: &[PazaakCard]) -> BTreeSet<usize> {
    let mut places = BTreeSet::new();
    for card in deck {
        let place = (0..held.len()).find(|place| held[*place] == *card && !places.contains(place));
        places.extend(place);
    }
    places
}

/// Notice that a match began or ended.
pub fn watch(tree: &mut Tree) {
    let Some(play) = tree.resource::<Play>() else {
        return;
    };
    let stepper = &play.stepper;
    let (is_open, serial) = (stepper.pazaak_open(), stepper.pazaak_serial());
    let end = stepper.pazaak_last_end();
    let begun = is_open.then(|| {
        let deck = places(&stepper.pazaak_cards_held(), &stepper.pazaak_side_deck());
        let most = stepper.pazaak_view().map_or(0, |view| view.max_bet);
        (deck, most)
    });
    let Some(choices) = choices(tree) else {
        return;
    };
    if let Some((deck, most)) = begun {
        if !choices.is_open || choices.serial != serial {
            *choices = Choices {
                serial,
                deck,
                stake: most.min(1),
                doubt: None,
                is_open: true,
            };
        }
        return;
    }
    let was_open = std::mem::take(&mut choices.is_open);
    if let Some(end) = end.filter(|_| was_open) {
        let words = match end.end {
            PazaakMatchEnd::Won => "You won the match.",
            PazaakMatchEnd::Lost => "You lost the match.",
            PazaakMatchEnd::Quit => "You forfeited the match.",
            _ => "The match is over.",
        };
        let words = if end.wager > 0 {
            format!("{words} Stake {}, credits now {}.", end.wager, end.credits)
        } else {
            words.to_owned()
        };
        hud::tell(tree, &words);
    }
}

/// What the player does in a match.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Deed {
    Card { place: u8, minus: bool, two: bool },
    EndTurn,
    Stand,
    Quit,
}

/// Why something should not be done without another thought. Only a match in which one learns to play warns, besides
/// giving up.
fn warning(view: &PazaakView, deed: Deed) -> Option<String> {
    if deed == Deed::Quit {
        let mut words = "Forfeiting counts as a loss: you lose the match".to_owned();
        if view.wager > 0 {
            words += &format!(" and the stake of {} credits", view.wager);
        }
        return Some(words + ".");
    }
    if !view.tutorial {
        return None;
    }
    let total = view.player.total;
    match deed {
        Deed::EndTurn if total >= END_TURN_AT => Some(format!(
            "Your total is already {total}. Ending your turn means drawing another card, which may take you over 20. \
             End the turn anyway?"
        )),
        Deed::Card { .. } if view.card_warning_below.is_some_and(|below| total < below) => {
            Some(format!(
                "Your total is only {total}. Each side card can be played once in the whole match, so it may be better \
                 kept for later. Play it anyway?"
            ))
        }
        Deed::Stand if total < STAND_BELOW => Some(format!(
            "Your total is only {total}. Standing now leaves the opponent plenty of room to beat you. Stand anyway?"
        )),
        _ => None,
    }
}

/// Do it, or ask whether it is really meant.
fn want(tree: &mut Tree, deed: Deed) {
    let view = tree
        .resource::<Play>()
        .and_then(|play| play.stepper.pazaak_view());
    let why = view.and_then(|view| warning(&view, deed));
    match (why, choices(tree)) {
        (Some(why), Some(choices)) => choices.doubt = Some((deed, why)),
        _ => act(tree, deed),
    }
}

fn act(tree: &mut Tree, deed: Deed) {
    if let Some(choices) = choices(tree) {
        choices.doubt = None;
    }
    send(tree, |play| {
        let stepper = &mut play.stepper;
        match deed {
            Deed::Card { place, minus, two } => stepper.pazaak_play_card_as(place, minus, two),
            Deed::EndTurn => stepper.pazaak_end_turn(),
            Deed::Stand => stepper.pazaak_stand(),
            Deed::Quit => stepper.pazaak_quit(),
        }
    });
}

/// From one sign of a card to the other, the size kept (`swap_sign`). The two stand side by side.
pub fn other_sign(tree: &mut Tree) {
    let Some(focused) = tree.focused() else {
        return;
    };
    let Some(row) = tree.parent(focused) else {
        return;
    };
    let in_card = tree
        .parent(row)
        .is_some_and(|card| tree.name(card).starts_with("card "));
    if !in_card {
        return;
    }
    let other = tree
        .children(row)
        .iter()
        .copied()
        .find(|one| *one != focused);
    let other = other.filter(|one| {
        let button = tree.get::<siloxide::ui::Control>(*one);
        button.is_some_and(|button| !button.disabled)
    });
    if let Some(other) = other {
        tree.grab_focus(other);
    }
}

/// Take back what was asked about, such as with Escape.
pub fn think_again(tree: &mut Tree) {
    if let Some(choices) = choices(tree) {
        choices.doubt = None;
    }
}

pub fn screen() -> Element<Plain> {
    let view = |tree: &Tree| tree.resource::<Play>()?.stepper.pazaak_view();
    let content = follow(
        move |tree| {
            let choices = tree.resource::<Screens>()?.pazaak.clone();
            let log = tree.resource::<Play>()?.stepper.pazaak_log();
            Some((view(tree)?, choices, log))
        },
        |tree, state| {
            let Some((view, choices, log)) = state else {
                return Child::from(plain());
            };
            if view.stage != PazaakStage::Wager {
                return game::game(view, log).into();
            }
            let held = tree.resource::<Play>();
            let held = held.map(|play| play.stepper.pazaak_cards_held());
            begin::beginning(view, choices, &held.unwrap_or_default()).into()
        },
    );
    let head = follow(view, |_, view| {
        let mut head = row().gap(u(1.6)).align_x(Align::End);
        let Some(view) = view else {
            return head;
        };
        if view.tutorial {
            let tutorial = label("Tutorial match").style("Faint");
            head = head.child(tutorial.align_y(Align::Center));
        }
        head.children(
            [
                ("Set", view.set.to_string(), COLORS.text),
                ("Stake", view.wager.to_string(), COLORS.highlight),
                ("Credits", view.credits.to_string(), COLORS.highlight),
                ("Opponent deck", view.opponent_deck.to_string(), COLORS.text),
            ]
            .map(|(name, value, color)| {
                let name_label = label(name).style("Caption");
                row()
                    .gap(u(0.4))
                    .name(name)
                    .child(name_label.align_y(Align::Center))
                    .child(label(&value).style("Name").ink(color))
            }),
        )
    });
    let doubt = follow(
        |tree| tree.resource::<Screens>()?.pazaak.doubt.clone(),
        |_, doubt| match doubt {
            Some((deed, why)) => {
                let question = asked(*deed, why);
                Child::from(plain().mouse(MouseFilter::Ignore).child(question))
            }
            None => plain().untouchable().into(),
        },
    );
    let head = row().expand_x().child(spacer()).child(head);
    let page = workspace("Pazaak", head, content.expand());
    plain()
        .fill()
        .name("pazaak")
        .child(page)
        .child(doubt.fill().mouse(MouseFilter::Ignore))
}

/// The question whether it is really meant.
fn asked(deed: Deed, why: &str) -> Element<Center> {
    let (title, yes) = if deed == Deed::Quit {
        ("Forfeit the match?", "Forfeit")
    } else {
        ("Are you sure?", "Continue")
    };
    let deeds = row()
        .gap(u(0.6))
        .align_x(Align::End)
        .child(
            button("Go back")
                .style("Primary")
                .on_press(|tree, _| think_again(tree)),
        )
        .child(
            button(yes)
                .style("Choice")
                .name("yes")
                .on_press(move |tree, _| act(tree, deed)),
        );
    let content = column()
        .gap(u(0.8))
        .child(label(title).style("Name"))
        .child(label(why).wrap(Wrap::WordSmart).expand_x())
        .child(deeds);
    modal("Frame", 420.0, content)
}

fn send(tree: &mut Tree, deed: impl FnOnce(&mut Play) -> CommandId) {
    let id = with_play(tree, |play| Some(deed(play)));
    ask(tree, id, |stepper, id| {
        stepper.pazaak_outcome(id).sentence()
    });
}

#[cfg(test)]
mod tests {
    use cotoroid_protocol::PazaakCardKind;

    use super::*;

    #[test]
    fn a_card_held_twice_is_chosen_twice() {
        let card = |value| PazaakCard {
            kind: PazaakCardKind::Plus,
            value,
        };
        let held = [card(1), card(2), card(1), card(1)];
        let chosen = places(&held, &[card(1), card(1), card(2), card(5)]);
        assert_eq!(chosen, BTreeSet::from([0, 1, 2]));
    }
}
